//! The gesture state machine: pointer samples, `Draw*` events, keys and actions in; effects out.
//! Edits are applied to the project right away and handed back as undo steps.

use egui::Pos2;
use fretscribe_core::repeat::Expanded;
use fretscribe_core::{snap_edge, Edge, LinkType, Project, ProjectEdit, SnapGrid, TempoMap};

use crate::repeats::source_id;

use super::action::{apply, type_name, ActionError, Applied, NoteAction};
use super::clip::Clipboard;
use super::draw::{
    commit_creation, feedback, ghost_of, plan_aim, plan_chain, plan_draw, plan_draw_onto, plan_extend, plan_slide_end, plan_slide_target, retype, valid_kinds, Creation, DrawFeedback, DrawPlan,
    LinkAim, LinkStart, Pt, Sticky,
};
use super::grace_entry::{EntryKey, EntryStep, GraceEntry};
use super::modify::{apply_changes, ghost_of_changes, is_noop, plan_move, plan_resize, preview_changes, resized, NoteChange};
use super::select::{marquee_hits, time_order, Selection};
use super::EditCtx;
use crate::spectro::{GhostShape, HitZone, SpectroEvent};

const DRAG_PX: f32 = 4.0;
const NO_STICKY: Sticky = (None, None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub ctrl: bool,
}

/// The pointer on the source lane: screen position, project time, raw and refined pitch, and what
/// `hit_test` found under it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    pub pos: Pos2,
    pub sec: f64,
    pub midi: f32,
    pub refined: f32,
    pub hit: Option<(u64, HitZone)>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Input {
    Press {
        button: Button,
        at: Sample,
        mods: Mods,
    },
    Move {
        at: Sample,
        mods: Mods,
    },
    Release {
        button: Button,
        at: Sample,
        mods: Mods,
    },
    /// From the spectrogram: seek on a click, `Draw*` for a left drag from empty space. The pitches
    /// of `Draw*` are expected to be refined already.
    Spectro(SpectroEvent, Mods),
    Escape,
    Action(NoteAction),
    /// Text from the system clipboard: notes to place when it holds some.
    PasteText(String),
    /// A key of the grace entry (only meaningful while `in_entry`).
    Entry(EntryKey),
}

/// A cycling action and the notes it works on.
pub type Cycle = (NoteAction, Vec<u64>);

#[derive(Debug)]
pub enum Effect {
    Seek(f64),
    /// Consecutive steps of the same `cycle` undo as one.
    Edit {
        edit: Box<ProjectEdit>,
        cycle: Option<Cycle>,
        affected: Vec<u64>,
    },
    Message(String),
    OpenExact(u64),
    /// Text for the system clipboard.
    CopyText(String),
    /// Ask the system for its clipboard text; it comes back as `Input::PasteText`.
    RequestPaste,
}

impl Effect {
    /// An edit that is its own undo step.
    fn edit(edit: ProjectEdit, affected: Vec<u64>) -> Self {
        Effect::Edit { edit: Box::new(edit), cycle: None, affected }
    }
}

pub struct Env<'a> {
    pub project: &'a mut Project,
    /// The repeat-expanded project when `project` has repeats: its copies can be marquee-selected.
    pub shown: Option<&'a Expanded>,
    pub grid: &'a SnapGrid,
    /// The grid of `project`, built once per frame by the caller (note edits never change it).
    pub tempo: &'a TempoMap,
    pub px_per_sec: f64,
    pub threshold_px: f64,
    pub hovered: Option<u64>,
    /// Where a paste starts when the pointer is not over the source lane.
    pub playhead_sec: f64,
}

/// A link being drawn: aiming (the first point follows the pointer, fixed by the right button's
/// release, or by a left click when started with L), then extending (the far end follows the
/// pointer, a left click finishes).
#[derive(Clone, Debug, PartialEq)]
struct LinkState {
    src: u64,
    hover: bool,
    pressed: bool,
    start: Option<LinkStart>,
    sticky: Sticky,
    /// The link kind picked with L, instead of the inferred one.
    kind: Option<LinkType>,
    /// The kinds the previewed link accepts (L cycles through them).
    valid: Vec<LinkType>,
}

impl LinkState {
    fn new(src: u64, hover: bool) -> Self {
        Self { src, hover, pressed: false, start: None, sticky: NO_STICKY, kind: None, valid: Vec::new() }
    }

    /// No button is held: left clicks drive it.
    fn waiting(&self) -> bool {
        self.hover || self.start.is_some()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
enum State {
    #[default]
    Idle,
    Pending {
        button: Button,
        at: Sample,
        mods: Mods,
    },
    Draw {
        press: Pt,
        was_slide: bool,
        sticky: Sticky,
    },
    Move {
        grab: u64,
        offset_sec: f64,
        sticky: Sticky,
    },
    Resize {
        note: u64,
        edge: Edge,
        sticky: Sticky,
    },
    Chain {
        last: u64,
        sticky: Sticky,
    },
    Link(LinkState),
    /// A drawn slide whose second note waits for its end: a left click places it.
    SlideEnd {
        creation: Creation,
        pressed: bool,
        sticky: Sticky,
    },
    Marquee {
        from: Sample,
        add: bool,
    },
    Paste {
        pressed: bool,
    },
    /// The grace entry: the pointer places the note, a left click confirms.
    Grace {
        entry: GraceEntry,
        pressed: bool,
    },
}

/// What the keys chose during a draw.
#[derive(Clone, Copy, Default)]
struct DrawOpts {
    /// X: the gesture yields one dead note.
    dead: bool,
    /// B, S, H, L: the type of the drawn note's link, applied once the draw spans two rows.
    kind: Option<LinkType>,
}

#[derive(Default)]
pub struct NoteEditor {
    pub selection: Selection,
    pub clipboard: Option<Clipboard>,
    state: State,
    down: [bool; 2],
    swallow: bool,
    ignore_seek: bool,
    draw_opts: DrawOpts,
    last: Option<Sample>,
    pub ghost: Option<GhostShape>,
    pub feedback: Option<DrawFeedback>,
    /// Marquee corners in screen space.
    pub marquee: Option<(Pos2, Pos2)>,
    /// The notes a release would select now (sources, for copies).
    pub marquee_hits: Vec<u64>,
}

fn with_ctx<R>(env: &Env, f: impl FnOnce(&EditCtx) -> R) -> R {
    let project: &Project = env.project;
    f(&EditCtx { project, tempo: env.tempo, grid: env.grid, px_per_sec: env.px_per_sec, threshold_px: env.threshold_px, no_snap: false })
}

type Preview = (GhostShape, DrawFeedback);

fn preview(c: &Creation, ctx: &EditCtx) -> Preview {
    (ghost_of(c, ctx.project, ctx.tempo), feedback(c, ctx.project, ctx.tempo))
}

/// The preview of moved or resized notes, with what they do to the notes they land on.
fn changes_ghost(changes: &[NoteChange], ctx: &EditCtx) -> GhostShape {
    ghost_of_changes(ctx.project, ctx.tempo, &preview_changes(ctx.project, changes))
}

/// The link kind a key asks for, `shown` being the current one.
fn picked_kind(action: NoteAction, shown: LinkType) -> Option<LinkType> {
    match action {
        NoteAction::Bend => Some(LinkType::Bend),
        NoteAction::ForceLegato => Some(LinkType::Legato),
        NoteAction::CycleSlide => Some(if shown == LinkType::Slide { LinkType::ShiftSlide } else { LinkType::Slide }),
        _ => None,
    }
}

fn pt(at: &Sample) -> Pt {
    Pt { sec: at.sec, midi: at.refined }
}

/// The source of the link on the side of `id` that `sec` is on: its incoming one left of the note's centre, else
/// its outgoing one.
fn link_on_side(env: &Env, id: u64, sec: f64) -> Option<u64> {
    let note = env.project.note(id)?;
    let centre = (env.tempo.pos_to_sec(note.start) + env.tempo.pos_to_sec(note.end)) / 2.0;
    if sec < centre {
        env.project.incoming(id).map(|l| l.0)
    } else {
        env.project.outgoing(id).map(|_| id)
    }
}

/// The notes a marquee from `from` to `to` selects.
fn marquee_ids(env: &Env, from: &Sample, to: &Sample) -> Vec<u64> {
    let notes = &env.shown.map_or(&*env.project, |e| &e.project).notes;
    let times = fretscribe_core::NoteTimes::build(notes, env.tempo);
    marquee_hits(notes, &times, (from.sec, to.sec), (from.midi, to.midi)).into_iter().map(|id| source_id(env.shown, id)).collect()
}

/// Third step of a drawn slide: a valid existing note under the pointer is linked to, else the end follows the pointer.
fn slide_end(env: &Env, creation: &Creation, at: &Sample, sticky: Sticky) -> (Creation, Sticky) {
    with_ctx(env, |ctx| match at.hit.map(|h| h.0).and_then(|t| plan_slide_target(creation, t, ctx)) {
        Some(c) => (c, NO_STICKY),
        None => plan_slide_end(creation, at.sec, sticky, ctx),
    })
}

impl NoteEditor {
    pub fn is_resizing(&self) -> bool {
        matches!(self.state, State::Resize { .. })
    }

    /// The grace entry is on and consumes the keys.
    pub fn in_entry(&self) -> bool {
        matches!(self.state, State::Grace { .. })
    }

    /// Whether `input` belongs to a gesture that may cross a copy boundary (drawing, resizing, right-drag
    /// links): it acts on the expanded notes, not on the sources.
    pub fn crosses(&self, input: &Input) -> bool {
        match (&self.state, input) {
            (State::Idle, Input::Press { button, at, mods }) => at.hit.is_some_and(|(_, zone)| match button {
                Button::Left => zone != HitZone::Body || mods.shift,
                Button::Right => !mods.ctrl,
            }),
            (State::Idle, Input::Spectro(event, _)) => matches!(event, SpectroEvent::DrawBegan { .. }),
            _ => self.is_crossing(),
        }
    }

    pub fn is_crossing(&self) -> bool {
        match &self.state {
            State::Pending { button, at, mods } => at.hit.is_some_and(|(_, zone)| match button {
                Button::Left => zone != HitZone::Body || mods.shift,
                Button::Right => !mods.ctrl,
            }),
            State::Link(l) => !l.hover,
            state => matches!(state, State::Draw { .. } | State::Resize { .. } | State::Chain { .. } | State::SlideEnd { .. }),
        }
    }

    /// While Alt is held the lanes hide the notes and nothing starts: true when no gesture other than a draw
    /// has begun (Move, resize, marquee, links, pastes... ignore Alt once started).
    pub fn alt_hides(&self) -> bool {
        matches!(self.state, State::Idle | State::Draw { .. })
    }

    pub fn is_busy(&self) -> bool {
        self.state != State::Idle
    }

    /// Whether a mode that wants the next click (paste preview, link drawing) is on.
    pub fn in_mode(&self) -> bool {
        match &self.state {
            State::Paste { .. } | State::SlideEnd { .. } | State::Grace { .. } => true,
            State::Link(l) => l.waiting(),
            _ => false,
        }
    }

    fn reset(&mut self) {
        self.state = State::Idle;
        self.draw_opts = DrawOpts::default();
        self.ghost = None;
        self.feedback = None;
        self.marquee = None;
        self.marquee_hits.clear();
    }

    fn cancel(&mut self) {
        self.reset();
        self.swallow = self.down.iter().any(|d| *d);
    }

    fn commit(&mut self, env: &mut Env, creation: &Creation, label: &str, select: bool) -> Vec<Effect> {
        match commit_creation(env.project, creation, label) {
            Ok((edit, ids)) => {
                if select && !ids.is_empty() {
                    self.selection.set(ids.clone());
                }
                vec![Effect::edit(edit, ids)]
            }
            Err(e) => vec![Effect::Message(e.to_string())],
        }
    }

    pub fn handle(&mut self, env: &mut Env, input: Input) -> Vec<Effect> {
        match input {
            Input::Press { button, at, mods } => self.press(button, at, mods),
            Input::Move { at, mods } => self.moved(env, at, mods),
            Input::Release { button, at, mods } => self.release(env, button, at, mods),
            Input::Spectro(event, mods) => self.spectro(env, event, mods),
            Input::Escape => {
                if self.is_busy() {
                    self.cancel();
                } else {
                    self.selection.clear();
                }
                Vec::new()
            }
            Input::Action(action) => self.action(env, action),
            Input::PasteText(text) => self.paste_text(env, &text),
            Input::Entry(key) => self.entry_key(env, key),
        }
    }

    fn press(&mut self, button: Button, at: Sample, mods: Mods) -> Vec<Effect> {
        let idx = usize::from(button == Button::Right);
        self.down[idx] = true;
        self.last = Some(at);
        self.ignore_seek = false;
        if self.swallow {
            return Vec::new();
        }
        match (&mut self.state, button) {
            (State::Idle, _) => {
                if button == Button::Right || at.hit.is_some() {
                    self.state = State::Pending { button, at, mods };
                }
            }
            (State::Paste { .. } | State::SlideEnd { .. } | State::Grace { .. }, Button::Right) => self.cancel(),
            (State::Paste { pressed } | State::SlideEnd { pressed, .. } | State::Grace { pressed, .. }, Button::Left) => *pressed = true,
            (State::Link(l), Button::Left) if l.waiting() => l.pressed = true,
            _ => self.cancel(),
        }
        Vec::new()
    }

    fn moved(&mut self, env: &mut Env, at: Sample, mods: Mods) -> Vec<Effect> {
        self.last = Some(at);
        if self.swallow {
            return Vec::new();
        }
        if let State::Pending { button, at: first, mods: first_mods } = self.state {
            if first.pos.distance(at.pos) < DRAG_PX {
                return Vec::new();
            }
            self.start_drag(env, button, first, first_mods);
        }
        self.update(env, &at, mods);
        Vec::new()
    }

    fn start_drag(&mut self, env: &Env, button: Button, first: Sample, mods: Mods) {
        let project: &Project = env.project;
        let hit = first.hit;
        self.state = match (button, hit) {
            (Button::Left, Some((id, zone @ (HitZone::LeftEdge | HitZone::RightEdge)))) => {
                State::Resize { note: id, edge: if zone == HitZone::LeftEdge { Edge::Start } else { Edge::End }, sticky: NO_STICKY }
            }
            (Button::Left, Some((id, HitZone::Body))) if mods.shift && project.outgoing(id).is_none() => State::Chain { last: id, sticky: NO_STICKY },
            (Button::Left, Some((id, HitZone::Body))) => {
                let tempo = env.tempo;
                let start = project.note(id).map_or(first.sec, |n| tempo.pos_to_sec(n.start));
                if !self.selection.contains(id) {
                    self.selection.set(vec![id]);
                }
                State::Move { grab: id, offset_sec: first.sec - start, sticky: NO_STICKY }
            }
            (Button::Right, _) if mods.ctrl => State::Marquee { from: first, add: true },
            (Button::Right, None) => State::Marquee { from: first, add: false },
            (Button::Right, Some((id, _))) => State::Link(LinkState::new(id, false)),
            _ => State::Idle,
        };
    }

    fn update(&mut self, env: &Env, at: &Sample, mods: Mods) {
        let state = self.state.clone();
        match state {
            State::Move { grab, offset_sec, sticky } => {
                let planned =
                    with_ctx(env, |ctx| plan_move(grab, &self.selection.ids, Pt { sec: at.sec, midi: at.midi }, offset_sec, mods.shift, sticky, ctx).map(|(c, s)| (changes_ghost(&c, ctx), s)));
                if let Some((ghost, next)) = planned {
                    self.ghost = Some(ghost);
                    self.state = State::Move { grab, offset_sec, sticky: next };
                }
            }
            State::Resize { note, edge, sticky } => {
                let planned = with_ctx(env, |ctx| {
                    plan_resize(note, edge, at.sec, sticky, ctx).map(|(c, s)| {
                        let changes = resized(ctx.project, c);
                        ((!changes.is_empty()).then(|| changes_ghost(&changes, ctx)), s)
                    })
                });
                if let Some((ghost, next)) = planned {
                    self.ghost = ghost.or(self.ghost.take());
                    self.state = State::Resize { note, edge, sticky: next };
                }
            }
            State::Chain { last, sticky } => {
                let plan = with_ctx(env, |ctx| {
                    plan_chain(last, pt(at), sticky, ctx).map(|mut p| {
                        retype(&mut p.creation, ctx.project, self.draw_opts.kind);
                        (preview(&p.creation, ctx), p.snapped)
                    })
                });
                if let Some(&(_, sticky)) = plan.as_ref() {
                    self.state = State::Chain { last, sticky };
                }
                self.show_preview(plan.map(|p| p.0));
            }
            State::Link(l) => {
                let plan = with_ctx(env, |ctx| {
                    let extend = |start: &LinkStart, sec, sticky| {
                        let p = plan_extend(start, sec, sticky, ctx);
                        (preview(&p.creation, ctx), p.snapped, valid_kinds(&p.creation, ctx.project))
                    };
                    match &l.start {
                        Some(start) => Some(extend(start, Some(at.sec), l.sticky)),
                        None => match plan_aim(l.src, pt(at), at.hit.map(|h| h.0), l.sticky, l.kind, ctx) {
                            LinkAim::Hidden => None,
                            LinkAim::Join(c) => Some((preview(&c, ctx), NO_STICKY, valid_kinds(&c, ctx.project))),
                            LinkAim::Start { start, snapped } => {
                                let (shown, _, valid) = extend(&start, None, NO_STICKY);
                                Some((shown, snapped, valid))
                            }
                        },
                    }
                });
                if let State::Link(l) = &mut self.state {
                    l.valid.clear();
                    if let Some((_, sticky, valid)) = &plan {
                        (l.sticky, l.valid) = (*sticky, valid.clone());
                    }
                }
                self.show_preview(plan.map(|p| p.0));
            }
            State::Draw { press, was_slide, sticky } => {
                let (shown, snapped, slide) = with_ctx(env, |ctx| {
                    let mut p = match self.draw_onto(press, at, ctx) {
                        Some(creation) => DrawPlan { creation, snapped: NO_STICKY, slide: false },
                        None => plan_draw(press, pt(at), was_slide, self.draw_opts.dead, sticky, ctx),
                    };
                    retype(&mut p.creation, ctx.project, self.draw_opts.kind);
                    (preview(&p.creation, ctx), p.snapped, p.slide)
                });
                self.show_preview(Some(shown));
                self.state = State::Draw { press, was_slide: slide, sticky: snapped };
            }
            State::SlideEnd { creation, sticky, .. } => {
                let (mut c, next) = slide_end(env, &creation, at, sticky);
                retype(&mut c, env.project, self.draw_opts.kind);
                self.show_preview(Some(with_ctx(env, |ctx| preview(&c, ctx))));
                if let State::SlideEnd { sticky, .. } = &mut self.state {
                    *sticky = next;
                }
            }
            State::Marquee { from, .. } => {
                self.marquee = Some((from.pos, at.pos));
                self.marquee_hits = marquee_ids(env, &from, at);
            }
            State::Paste { .. } => self.update_paste(env, at.sec),
            State::Idle | State::Pending { .. } => {}
            State::Grace { mut entry, pressed } => {
                entry.pointer(env.project, at.sec, at.refined);
                self.show_entry(env, &entry);
                self.state = State::Grace { entry, pressed };
            }
        }
    }

    fn show_preview(&mut self, preview: Option<Preview>) {
        (self.ghost, self.feedback) = preview.unzip();
    }

    fn paste_anchor(env: &Env, sec: f64) -> fretscribe_core::TimePos {
        with_ctx(env, |ctx| snap_edge(ctx.tempo.sec_to_pos(sec), Edge::Start, ctx.tempo, &[], &ctx.opts(NO_STICKY)))
    }

    fn update_paste(&mut self, env: &Env, sec: f64) {
        let anchor = Self::paste_anchor(env, sec);
        let tempo = env.tempo;
        self.ghost = self.clipboard.as_ref().map(|c| c.ghost(tempo, anchor, (&env.project.tuning, env.project.capo)));
    }

    fn release(&mut self, env: &mut Env, button: Button, at: Sample, mods: Mods) -> Vec<Effect> {
        self.down[usize::from(button == Button::Right)] = false;
        self.last = Some(at);
        if self.swallow {
            self.swallow = self.down.iter().any(|d| *d);
            // The click that cancelled a gesture must not move the playhead.
            self.ignore_seek |= button == Button::Left;
            return Vec::new();
        }
        let state = std::mem::take(&mut self.state);
        let effects = match (state, button) {
            (State::Pending { button: b, at: first, mods: m }, _) if b == button => self.click(env, button, first, m),
            (State::Pending { .. }, _) => Vec::new(),
            (State::Move { grab, offset_sec, sticky }, Button::Left) => {
                let changes = with_ctx(env, |ctx| plan_move(grab, &self.selection.ids, Pt { sec: at.sec, midi: at.midi }, offset_sec, mods.shift, sticky, ctx).map(|p| p.0));
                self.finish_changes(env, changes.unwrap_or_default(), "Move notes")
            }
            (State::Resize { note, edge, sticky }, Button::Left) => {
                let change = with_ctx(env, |ctx| plan_resize(note, edge, at.sec, sticky, ctx).map(|p| p.0));
                let Some(c) = change else { return Vec::new() };
                if env.project.stroke_group(note).is_none() {
                    self.finish_changes(env, vec![c], "Resize note")
                } else {
                    let mut refused = None;
                    let edit = env.project.edit_notes("Resize stroke", |p| {
                        refused = p.resize_stroke(note, c.end).err();
                        Ok(())
                    });
                    match (edit, refused) {
                        (Ok(edit), None) => vec![Effect::edit(edit, vec![note])],
                        (Ok(edit), Some(e)) => {
                            edit.undo(env.project);
                            vec![Effect::Message(e.to_string())]
                        }
                        (Err(e), _) => vec![Effect::Message(e.to_string())],
                    }
                }
            }
            (State::Chain { last, sticky }, Button::Left) => {
                let plan = with_ctx(env, |ctx| plan_chain(last, pt(&at), sticky, ctx));
                plan.map_or_else(Vec::new, |mut p| {
                    retype(&mut p.creation, env.project, self.draw_opts.kind);
                    self.commit(env, &p.creation, "Extend chain", true)
                })
            }
            (State::Grace { entry, pressed: true }, Button::Left) => {
                self.ignore_seek = true;
                self.confirm_entry(env, entry)
            }
            (State::Grace { entry, .. }, _) => {
                self.state = State::Grace { entry, pressed: false };
                Vec::new()
            }
            (State::Link(l), _) => self.release_link(env, l, button, &at, mods),
            (State::Marquee { from, add }, Button::Right) => {
                self.selection.marquee(&marquee_ids(env, &from, &at), add);
                Vec::new()
            }
            (State::Draw { press, was_slide, sticky }, Button::Left) => self.finish_draw(env, press, was_slide, sticky, &at, mods),
            (State::SlideEnd { creation, pressed: true, sticky }, Button::Left) => {
                self.ignore_seek = true;
                let (mut c, _) = slide_end(env, &creation, &at, sticky);
                retype(&mut c, env.project, self.draw_opts.kind);
                self.commit(env, &c, "Draw slide", true)
            }
            (State::Paste { pressed: true }, Button::Left) => {
                self.ignore_seek = true;
                let anchor = Self::paste_anchor(env, at.sec);
                let tempo = env.tempo;
                match self.clipboard.clone().map(|c| c.commit(env.project, tempo, anchor, "Paste notes")) {
                    Some(Ok((edit, ids))) => {
                        self.selection.set(ids.clone());
                        vec![Effect::edit(edit, ids)]
                    }
                    Some(Err(e)) => vec![Effect::Message(e.to_string())],
                    None => Vec::new(),
                }
            }
            (other @ (State::Paste { .. } | State::SlideEnd { .. }), _) => {
                self.state = other;
                return Vec::new();
            }
            _ => Vec::new(),
        };
        if !self.in_mode() {
            self.reset_preview_only();
            self.draw_opts = DrawOpts::default();
        }
        effects
    }

    fn reset_preview_only(&mut self) {
        self.ghost = None;
        self.feedback = None;
        self.marquee = None;
        self.marquee_hits.clear();
    }

    fn finish_changes(&mut self, env: &mut Env, changes: Vec<NoteChange>, label: &str) -> Vec<Effect> {
        if changes.is_empty() || is_noop(env.project, &changes) {
            return Vec::new();
        }
        let affected = changes.iter().map(|c| c.id).collect();
        match apply_changes(env.project, &changes, label) {
            Ok(edit) => vec![Effect::edit(edit, affected)],
            Err(e) => vec![Effect::Message(e.to_string())],
        }
    }

    /// End of a left drag from empty space: a note is created at once, a slide waits for the click
    /// that sets the end of its second note.
    /// The linked note a draw makes when the pointer is on an existing note.
    fn draw_onto(&self, press: Pt, at: &Sample, ctx: &EditCtx) -> Option<Creation> {
        at.hit.map(|h| h.0).filter(|_| !self.draw_opts.dead).and_then(|t| plan_draw_onto(press, t, ctx))
    }

    fn finish_draw(&mut self, env: &mut Env, press: Pt, was_slide: bool, sticky: Sticky, at: &Sample, mods: Mods) -> Vec<Effect> {
        let cur = pt(at);
        let kind = self.draw_opts.kind;
        if let Some(mut c) = with_ctx(env, |ctx| self.draw_onto(press, at, ctx)) {
            retype(&mut c, env.project, kind);
            return self.commit(env, &c, "Draw linked note", true);
        }
        let mut plan = with_ctx(env, |ctx| plan_draw(press, cur, was_slide, self.draw_opts.dead, sticky, ctx));
        retype(&mut plan.creation, env.project, kind);
        if !plan.slide {
            return self.commit(env, &plan.creation, "Draw note", true);
        }
        self.state = State::SlideEnd { creation: plan.creation, pressed: false, sticky: (None, None) };
        let at = Sample { pos: Pos2::ZERO, sec: cur.sec, midi: cur.midi, refined: cur.midi, hit: None };
        self.update(env, &at, mods);
        Vec::new()
    }

    /// A button went up while linking: the right one (or a left click when waiting) fixes the first
    /// point, or finishes the link.
    fn release_link(&mut self, env: &mut Env, mut l: LinkState, button: Button, at: &Sample, mods: Mods) -> Vec<Effect> {
        let places = if l.waiting() { button == Button::Left && l.pressed } else { button == Button::Right };
        if !places {
            l.pressed = false;
            self.state = State::Link(l);
            return Vec::new();
        }
        self.ignore_seek |= l.waiting();
        if let Some(from) = Some(at).filter(|at| !l.waiting() && at.hit.is_none()).and_then(|at| link_on_side(env, l.src, at.sec)) {
            return self.remove_link(env, from);
        }
        if let Some(start) = &l.start {
            let plan = with_ctx(env, |ctx| plan_extend(start, Some(at.sec), l.sticky, ctx));
            return self.commit(env, &plan.creation, "Draw linked note", true);
        }
        match with_ctx(env, |ctx| plan_aim(l.src, pt(at), at.hit.map(|h| h.0), l.sticky, l.kind, ctx)) {
            LinkAim::Hidden => Vec::new(),
            LinkAim::Join(c) => self.commit(env, &c, "Link notes", false),
            LinkAim::Start { start, .. } => {
                self.state = State::Link(LinkState { start: Some(start), pressed: false, sticky: NO_STICKY, ..l });
                self.update(env, at, mods);
                Vec::new()
            }
        }
    }

    fn click(&mut self, env: &mut Env, button: Button, first: Sample, mods: Mods) -> Vec<Effect> {
        let tempo = env.tempo;
        let order = time_order(&env.project.notes, tempo);
        match (button, first.hit) {
            (Button::Left, Some((id, _))) => {
                self.selection.click(id, mods.ctrl, mods.shift, &order);
                Vec::new()
            }
            (Button::Right, None) => {
                self.selection.clear();
                Vec::new()
            }
            (Button::Right, Some((id, _))) => self.cycle_note(env, id),
            (Button::Left, None) => Vec::new(),
        }
    }

    /// Right click: next valid link type of the note.
    fn cycle_note(&mut self, env: &mut Env, id: u64) -> Vec<Effect> {
        let mut one = Selection::default();
        one.set(vec![id]);
        match apply(env.project, &one, NoteAction::CycleLinkType, env.grid) {
            Ok(done) => {
                let Some(edit) = done.edit else { return Vec::new() };
                let mut out = vec![Effect::Edit { edit: Box::new(edit), cycle: Some((NoteAction::CycleLinkType, vec![id])), affected: done.affected }];
                out.extend(done.message.map(Effect::Message));
                out
            }
            Err(e) => vec![Effect::Message(e.to_string())],
        }
    }

    fn remove_link(&mut self, env: &mut Env, from: u64) -> Vec<Effect> {
        match env.project.edit_notes("Remove link", |p| {
            p.unlink(from);
            Ok(())
        }) {
            Ok(edit) => vec![Effect::edit(edit, vec![from])],
            Err(e) => vec![Effect::Message(e.to_string())],
        }
    }

    fn spectro(&mut self, env: &mut Env, event: SpectroEvent, mods: Mods) -> Vec<Effect> {
        match event {
            SpectroEvent::SeekRequested(sec) => {
                if std::mem::take(&mut self.ignore_seek) || self.in_mode() {
                    return Vec::new();
                }
                vec![Effect::Seek(sec)]
            }
            SpectroEvent::DrawBegan { exact_midi_float, time_sec, .. } => {
                if self.state == State::Idle && !self.swallow {
                    self.state = State::Draw { press: Pt { sec: time_sec, midi: exact_midi_float }, was_slide: false, sticky: NO_STICKY };
                }
                Vec::new()
            }
            SpectroEvent::DrawMoved { exact_midi_float, time_sec, .. } => {
                if matches!(self.state, State::Draw { .. }) {
                    let at = Sample { pos: Pos2::ZERO, sec: time_sec, midi: exact_midi_float, refined: exact_midi_float, hit: self.last.and_then(|l| l.hit) };
                    self.update(env, &at, mods);
                }
                Vec::new()
            }
            SpectroEvent::DrawEnded { exact_midi_float, time_sec, .. } => {
                let State::Draw { press, was_slide, sticky } = self.state.clone() else { return Vec::new() };
                let opts = self.draw_opts;
                self.reset();
                self.draw_opts = opts;
                let at = Sample { pos: Pos2::ZERO, sec: time_sec, midi: exact_midi_float, refined: exact_midi_float, hit: self.last.and_then(|l| l.hit) };
                let effects = self.finish_draw(env, press, was_slide, sticky, &at, mods);
                self.draw_opts = DrawOpts::default();
                effects
            }
            SpectroEvent::DrawCancelled => {
                self.cancel();
                Vec::new()
            }
        }
    }

    fn show_entry(&mut self, env: &Env, entry: &GraceEntry) {
        (self.ghost, self.feedback) = match entry.preview(env.project) {
            Some((ghost, feedback)) => (Some(ghost), Some(feedback)),
            None => (None, Some(DrawFeedback { warning: Some("no room for a grace note".into()), ..DrawFeedback::default() })),
        };
    }

    fn entry_key(&mut self, env: &mut Env, key: EntryKey) -> Vec<Effect> {
        let State::Grace { mut entry, pressed } = std::mem::take(&mut self.state) else { return Vec::new() };
        if entry.key(env.project, key) == EntryStep::Continue {
            self.show_entry(env, &entry);
            self.state = State::Grace { entry, pressed };
            return Vec::new();
        }
        self.confirm_entry(env, entry)
    }

    /// Adds the grace note; a failure keeps the entry open.
    fn confirm_entry(&mut self, env: &mut Env, entry: GraceEntry) -> Vec<Effect> {
        match entry.commit(env.project) {
            Ok((edit, affected)) => {
                self.reset();
                self.selection.set(affected[..1].to_vec());
                vec![Effect::edit(edit, affected)]
            }
            Err(message) => {
                self.state = State::Grace { entry, pressed: false };
                vec![Effect::Message(message)]
            }
        }
    }

    pub fn is_marquee(&self) -> bool {
        matches!(self.state, State::Marquee { .. })
    }

    pub fn is_pasting(&self) -> bool {
        matches!(self.state, State::Paste { .. })
    }

    fn copy(&self, env: &Env) -> Vec<Effect> {
        Clipboard::copy(env.project, env.tempo, &self.selection.ids).map(|c| Effect::CopyText(c.to_text())).into_iter().collect()
    }

    /// Takes the system clipboard's notes, if it holds some, to be placed by a click.
    fn paste_text(&mut self, env: &Env, text: &str) -> Vec<Effect> {
        if let Some(clip) = Clipboard::from_text(text).filter(|_| !self.is_busy()) {
            self.clipboard = Some(clip);
            self.state = State::Paste { pressed: false };
            self.update_paste(env, env.playhead_sec);
        }
        Vec::new()
    }

    /// Targets: the measures of the selected notes, else the one under the pointer, else the one at the playhead.
    fn toggle_let_ring(&mut self, env: &mut Env, propagate: bool) -> Vec<Effect> {
        let index = |measure| env.tempo.index_of(measure);
        let mut targets: Vec<usize> = self.selection.ids.iter().filter_map(|&id| env.project.note(id)).filter_map(|n| index(n.start.measure)).collect();
        if targets.is_empty() {
            let sec = self.last.map_or(env.playhead_sec, |l| l.sec);
            targets.extend(index(env.tempo.sec_to_pos(sec).measure));
        }
        targets.sort_unstable();
        targets.dedup();
        let (Some(&last), measures) = (targets.last(), &env.project.measures) else { return Vec::new() };
        let on = targets.iter().any(|&i| !measures[i].let_ring);
        let edit = env.project.edit_notes("Let ring", |p| {
            if propagate {
                fretscribe_core::measures::set_let_ring(&mut p.measures, last, on)?;
            }
            targets.iter().for_each(|&i| p.measures[i].let_ring = on);
            Ok(())
        });
        edit.map(|edit| vec![Effect::edit(edit, Vec::new())]).unwrap_or_default()
    }

    fn action(&mut self, env: &mut Env, action: NoteAction) -> Vec<Effect> {
        if self.is_busy() {
            return self.gesture_key(env, action);
        }
        match action {
            NoteAction::Copy => return self.copy(env),
            NoteAction::Cut => {
                let mut effects = self.copy(env);
                effects.extend(self.action(env, NoteAction::Delete));
                return effects;
            }
            NoteAction::ToggleLetRing { propagate } => return self.toggle_let_ring(env, propagate),
            NoteAction::Paste => return vec![Effect::RequestPaste],
            _ => {}
        }
        if action == NoteAction::Bend && self.selection.ids.is_empty() {
            // B acts on the selection, or draws from the hovered note.
            if let Some(src) = env.hovered {
                self.selection.set(vec![src]);
            }
        }
        if action == NoteAction::LinkHover {
            // L on a linked note cycles the kind of its link.
            let lone = match self.selection.ids[..] {
                [id] => Some(id).filter(|&id| env.project.link_of(id).is_none() && env.project.incoming(id).is_none()),
                _ => None,
            };
            if self.selection.ids.is_empty() || lone.is_some() {
                if let Some(src) = lone.or(env.hovered) {
                    let linked = env.project.link_of(src).map(|_| src).or_else(|| env.project.incoming(src).map(|(from, _)| from));
                    match linked {
                        Some(from) => return self.cycle_note(env, from),
                        None => self.state = State::Link(LinkState::new(src, true)),
                    }
                }
                return Vec::new();
            }
        }
        let mut action = action;
        let mut result = apply(env.project, &self.selection, action, env.grid);
        if action == NoteAction::LinkHover && result.as_ref().is_ok_and(|d| d.edit.is_none()) {
            // Nothing to link (already linked notes): L cycles their link type.
            if let Some(cycled) = apply(env.project, &self.selection, NoteAction::CycleLinkType, env.grid).ok().filter(|d| d.edit.is_some()) {
                (action, result) = (NoteAction::CycleLinkType, Ok(cycled));
            }
        }
        self.finish(env, action, result)
    }

    /// Trades the bend being drawn from `main` for the placement of its pre-bend.
    fn start_pre_bend(&mut self, env: &Env, main: u64) -> Vec<Effect> {
        if let Err(e) = env.project.clone().add_pre_bend(main, None) {
            return vec![Effect::Message(format!("Pre-bend: {e}"))];
        }
        let Some(entry) = GraceEntry::pre_bend(env.project, main) else { return Vec::new() };
        self.show_entry(env, &entry);
        self.state = State::Grace { entry, pressed: false };
        Vec::new()
    }

    /// During a gesture the keys act on what is being made, never on the selection.
    fn gesture_key(&mut self, env: &Env, action: NoteAction) -> Vec<Effect> {
        const KINDS: [LinkType; 3] = [LinkType::Slide, LinkType::Bend, LinkType::Legato];
        match &self.state {
            State::Link(l) => return self.link_key(env, l.clone(), action),
            State::Draw { .. } | State::Chain { .. } | State::SlideEnd { .. } => {}
            _ => return Vec::new(),
        }
        // A drawn link is a slide until a key says otherwise.
        let shown = self.feedback.as_ref().and_then(|f| f.link).or(self.draw_opts.kind).unwrap_or(LinkType::Slide);
        match action {
            NoteAction::ToggleDead if matches!(self.state, State::Draw { .. }) => self.draw_opts.dead = !self.draw_opts.dead,
            NoteAction::LinkHover => {
                let next = KINDS.iter().position(|k| *k == shown).map_or(0, |i| (i + 1) % KINDS.len());
                // With two notes on screen only the types they accept are offered.
                let made = with_ctx(env, |ctx| match (&self.state, self.last) {
                    (State::Draw { press, .. }, Some(at)) => Some(plan_draw(*press, pt(&at), true, false, NO_STICKY, ctx).creation),
                    (State::Chain { last, .. }, Some(at)) => plan_chain(*last, pt(&at), NO_STICKY, ctx).map(|p| p.creation),
                    (State::SlideEnd { creation, .. }, _) => Some(creation.clone()),
                    _ => None,
                });
                let accepts = |k: LinkType| {
                    made.clone().is_none_or(|mut c| {
                        retype(&mut c, env.project, Some(k));
                        c.links.first().is_none_or(|l| l.2 == k)
                    })
                };
                self.draw_opts.kind = (0..KINDS.len()).map(|i| KINDS[(next + i) % KINDS.len()]).find(|&k| accepts(k));
            }
            _ => match picked_kind(action, shown) {
                Some(kind) => self.draw_opts.kind = Some(kind),
                None => return Vec::new(),
            },
        }
        if let Some(at) = self.last {
            self.update(env, &at, Mods::default());
        }
        let applied = self.feedback.as_ref().and_then(|f| f.link);
        let message = self.draw_opts.kind.filter(|k| applied != Some(*k)).map(|k| {
            let why = if applied.is_none() { "once the pointer leaves the row" } else { "not possible here" };
            Effect::Message(format!("{}: {why}", type_name(k)))
        });
        message.into_iter().collect()
    }

    /// The link keys pick the kind of the link being drawn from a note; B on a bend places its pre-bend.
    fn link_key(&mut self, env: &Env, mut l: LinkState, action: NoteAction) -> Vec<Effect> {
        let shown = l.kind.or(self.feedback.as_ref().and_then(|f| f.link));
        let kind = match action {
            NoteAction::Bend if shown == Some(LinkType::Bend) => return self.start_pre_bend(env, l.src),
            NoteAction::LinkHover => {
                let at = l.valid.iter().position(|k| Some(*k) == shown);
                at.map_or(l.valid.first(), |i| l.valid.get((i + 1) % l.valid.len())).copied()
            }
            _ => picked_kind(action, shown.unwrap_or(LinkType::Slide)),
        };
        let Some(kind) = kind else { return Vec::new() };
        // Nothing previewed yet: the choice waits. A shift slide goes wherever a slide does.
        let listed = if kind == LinkType::ShiftSlide { LinkType::Slide } else { kind };
        if !l.valid.is_empty() && !l.valid.contains(&listed) {
            return vec![Effect::Message(format!("{}: not possible here", type_name(kind)))];
        }
        l.kind = Some(kind);
        if let Some(s) = &mut l.start {
            s.kind = kind;
        }
        self.state = State::Link(l);
        if let Some(at) = self.last {
            self.update(env, &at, Mods::default());
        }
        Vec::new()
    }

    /// The effects of an applied action.
    fn finish(&mut self, env: &mut Env, action: NoteAction, result: Result<Applied, ActionError>) -> Vec<Effect> {
        match result {
            Ok(done) => {
                if let Some(selection) = done.selection {
                    self.selection = selection;
                }
                let mut out = Vec::new();
                if let Some(edit) = done.edit {
                    use NoteAction as A;
                    let cycles = matches!(action, A::CycleLinkType | A::CycleSlide | A::CycleBrush | A::CycleHarmonic | A::CycleSlap | A::Bend);
                    let cycle = cycles.then(|| (action, self.selection.ids.clone()));
                    out.push(Effect::Edit { edit: Box::new(edit), cycle, affected: done.affected });
                }
                out.extend(done.message.map(Effect::Message));
                out.extend(done.open_exact.map(Effect::OpenExact));
                if let Some(src) = done.bend_draw {
                    self.state = State::Link(LinkState { kind: Some(LinkType::Bend), ..LinkState::new(src, true) });
                    // The preview is there before the pointer moves.
                    if let Some(at) = self.last {
                        self.update(env, &at, Mods::default());
                    }
                }
                if let Some(entry) = done.grace_entry.and_then(|main| GraceEntry::new(env.project, main)) {
                    self.show_entry(env, &entry);
                    self.state = State::Grace { entry, pressed: false };
                }
                out
            }
            Err(ActionError::EmptySelection) => Vec::new(),
            Err(e) => vec![Effect::Message(e.to_string())],
        }
    }
}
