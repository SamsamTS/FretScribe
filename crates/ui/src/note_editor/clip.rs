//! App-side clipboard: notes with positions relative to the earliest one.

use std::collections::HashMap;

use fretscribe_core::{strict_from_json, EditError, LegatoLink, Note, Project, ProjectEdit, Technique, TempoMap, TimePos, Tuning, MAX_FRET};
use serde::{Deserialize, Serialize};

use super::modify::with_graces;
use crate::spectro::{GhostGlyph, GhostShape, LinkKind};

/// The text on the system clipboard starts with this marker and version.
const FORMAT: &str = "fretscribe-notes";
const VERSION: u32 = 1;
const MAX_NOTES: usize = 100_000;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ClipNote {
    note: Note,
    start_off: f64,
    end_off: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clipboard {
    notes: Vec<ClipNote>,
    origin_beats: f64,
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    #[serde(flatten)]
    clip: Clipboard,
}

impl Clipboard {
    /// Links between copied notes are kept, links to other notes dropped; grace notes travel with
    /// their main note.
    pub fn copy(project: &Project, tempo: &TempoMap, ids: &[u64]) -> Option<Self> {
        let mut all = with_graces(&project.notes, ids);
        all.extend(ids.iter().filter_map(|&id| project.stroke_group(id)).flatten());
        let chosen: Vec<&Note> = project.notes.iter().filter(|n| all.contains(&n.id) && n.grace_of.is_none_or(|g| all.contains(&g.main))).collect();
        let beats = |p: TimePos| tempo.pos_to_beats(p);
        let origin = chosen.iter().filter_map(|n| beats(n.start)).min_by(f64::total_cmp)?;
        let notes = chosen
            .iter()
            .map(|n| Some(ClipNote { note: (*n).clone(), start_off: beats(n.start)? - origin, end_off: beats(n.end)? - origin }))
            .collect::<Option<Vec<_>>>()?;
        Some(Self { notes, origin_beats: origin })
    }

    /// The system clipboard's text.
    pub fn to_text(&self) -> String {
        serde_json::to_string(&Envelope { format: FORMAT.into(), version: VERSION, clip: self.clone() }).unwrap_or_default()
    }

    /// Notes from clipboard text; `None` for anything else, or text with anything this version does not recognise.
    pub fn from_text(text: &str) -> Option<Self> {
        if !text.trim_start().starts_with('{') {
            return None;
        }
        let Envelope { format, version, clip } = strict_from_json(text)?;
        let finite = |c: &ClipNote| c.start_off.is_finite() && c.end_off.is_finite() && 0.0 <= c.start_off && c.start_off <= c.end_off;
        let mut ids: Vec<u64> = clip.notes.iter().map(|c| c.note.id).collect();
        ids.sort_unstable();
        ids.dedup();
        let valid = format == FORMAT && version == VERSION && clip.origin_beats.is_finite() && (1..=MAX_NOTES).contains(&clip.notes.len()) && ids.len() == clip.notes.len();
        (valid && clip.notes.iter().all(|c| finite(c) && c.note.midi <= 127)).then_some(clip)
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Where a duplicate lands: right after the latest copied end.
    pub fn end_pos(&self, tempo: &TempoMap) -> TimePos {
        let end = self.notes.iter().map(|c| c.end_off).fold(0.0, f64::max);
        tempo.beats_to_pos(self.origin_beats + end)
    }

    /// Notes with fresh ids from `first_id`, the earliest one at `anchor`.
    /// A locked string and fret stays only when it gives the note's pitch on `dest`'s tuning and capo; otherwise the
    /// note is left for tab inference.
    pub fn paste_notes(&self, tempo: &TempoMap, anchor: TimePos, first_id: u64, dest: (&Tuning, u8)) -> Vec<Note> {
        let fits = |n: &Note| {
            n.string_fret.is_some_and(|(s, f)| dest.0.open_strings.get(usize::from(s)).is_some_and(|&o| u16::from(o) + u16::from(f) == u16::from(n.midi)) && (dest.1..=MAX_FRET).contains(&f))
        };
        let base = tempo.pos_to_beats(anchor).unwrap_or(self.origin_beats);
        let fresh: HashMap<u64, u64> = self.notes.iter().zip(first_id..).map(|(c, id)| (c.note.id, id)).collect();
        self.notes
            .iter()
            .map(|c| {
                let mut n = c.note.clone();
                n.id = fresh[&c.note.id];
                if !(n.locked_fret && fits(&n)) {
                    n.locked_fret = false;
                    n.string_fret = None;
                }
                n.start = tempo.beats_to_pos(base + c.start_off);
                n.end = tempo.beats_to_pos(base + c.end_off);
                n.link_to = n.link_to.and_then(|to| fresh.get(&to).copied());
                if n.link_to.is_none() && n.technique.is_some_and(Technique::is_link) {
                    n.technique = None;
                }
                n.legato = n.legato.and_then(|l| fresh.get(&l.from).map(|&from| LegatoLink { from, ..l }));
                n.grace_of = n.grace_of.and_then(|g| fresh.get(&g.main).map(|&main| fretscribe_core::GraceNote { main, ..g }));
                n
            })
            .collect()
    }

    pub fn ghost(&self, tempo: &TempoMap, anchor: TimePos, dest: (&Tuning, u8)) -> GhostShape {
        let notes = self.paste_notes(tempo, anchor, 0, dest);
        let index: HashMap<u64, usize> = notes.iter().enumerate().map(|(i, n)| (n.id, i)).collect();
        let glyphs = notes
            .iter()
            .map(|n| GhostGlyph {
                midi: n.midi,
                start_sec: tempo.pos_to_sec(n.start),
                end_sec: tempo.pos_to_sec(n.end),
                link_to: n.link_to.and_then(|to| index.get(&to)).map(|&i| (i, if n.technique == Some(Technique::Bend) { LinkKind::Bend } else { LinkKind::Slide })),
                legato_from: n.legato.and_then(|l| index.get(&l.from).copied()),
                grace: n.grace().is_some(),
                technique: n.technique,
                vibrato: n.vibrato,
            })
            .collect();
        GhostShape { glyphs }
    }

    /// Pastes as one undoable edit; returns the new ids.
    pub fn commit(&self, project: &mut Project, tempo: &TempoMap, anchor: TimePos, label: &str) -> Result<(ProjectEdit, Vec<u64>), EditError> {
        let first = fretscribe_core::next_note_id(project);
        let notes = self.paste_notes(tempo, anchor, first, (&project.tuning, project.capo));
        let ids: Vec<u64> = notes.iter().map(|n| n.id).collect();
        let edit = project.edit_notes(label, |p| {
            p.notes.extend(notes);
            p.resolve_overlaps(&ids);
            Ok(())
        })?;
        Ok((edit, ids))
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../../dev/tests/unit/ui/note_editor/clip.rs"]
mod tests;
