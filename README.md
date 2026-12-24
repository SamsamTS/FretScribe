# FretScribe

Guitar transcription from audio: spectrogram, note editing, staff and tab, multi-track sync.

## Build and run

```
cargo run --release -p fretscribe
```

On Linux the audio backend needs the ALSA development files (`apt-get install libasound2-dev pkg-config`). File dialogs use the XDG desktop portal, loading `libdbus-1` at run time (`zenity` is the fallback).
`cargo run -p fretscribe-demos --example demo_project -- <dir>` writes a small synthetic project to try the editor with.

## Tests and demos

`cargo run --release -p fretscribe-demos --example synth_lab` tunes the synth by ear (sound sets in `dev/demos/soundsets/`).

Everything for development lives in `dev/` (see `docs/CONVENTIONS.md`): `cargo test --release --workspace`, `cargo run --release -p fretscribe-demos --example <name>` (the examples are in `dev/demos/examples/`).

## The `LUT/` folder

Spectrogram palettes are SVG images, named after the file stem: a horizontal gradient filling the whole image,
weakest on the left (any size). `Heat` (the default), `Cool`, `Amber`, `Aurora`, `Ice` and `Nebula` are built in and
always listed first. The files in `LUT/` are templates: once their colours are changed they are also listed as
`<name> (Custom)`, e.g. `Heat (Custom)`. The app uses `<exe dir>/LUT`; when running through `cargo run` the one in
the workspace is used. If there is no folder, the app offers at startup to create it with the built-in files.

## Export

The Export button writes the guitar transcription (not the audio tracks) as MusicXML 4.0 or Guitar Pro: the form chooses GP (`.gp`, Guitar Pro 7 and later, the default) or GP5 (`.gp5`). Files carry a "Made with FretScribe" credit with the repository link (clickable in MusicXML). What a file cannot hold:

- A reference pitch other than 440 Hz is not stored in either format (the export says so).
- Notes without a string/fret are written without tab numbers in MusicXML and left out of Guitar Pro.
- Ghost notes are written as parenthesised noteheads in MusicXML and as ghost notes in GP5 (a ghost grace note is written plain there, the export says how many) and `.gp`.
- A bend chain is written as one bent note followed by ties (bend and release included); a pre-bend note (the fretted pitch under its main note) and a chain that first goes down both come out as a pre-bend, written at the fretted pitch. A bend whose target does not directly follow is written as plain notes.
- Guitar Pro has no 8vb clef, one grace note per note (more become regular notes of the length they have in the editor, keeping their hammer-on/pull-off/slide: on the beat they take their time from the main note, before it from the previous event), and one flag for hammer-on and pull-off. MusicXML carries palm mute as text and vibrato as a wavy line.
- A brush stroke is written as one chord at its notated time with an arpeggio mark (MusicXML `arpeggiate` on every note; Guitar Pro stroke direction and the speed nearest to the step between strings). Guitar Pro 5 has no "ends on the beat" setting: those strokes play on the beat there (the export says how many).
- GP (`.gp`) keeps what GP5 cannot: several grace notes per note (each with the length it has in the editor) and brush strokes that end on the beat. Legato slides (flags 2) and shift slides (flags 1) are both written; the in/out marks of dead notes are written as the flags 4 (out down), 8 (out up), 16 (in from below) and 32 (in from above), added up with the slide flag of the same note. TODO: chord names are written as a text over the beat, not as Guitar Pro chords. A chord (diagram of the notes played, root and bass) written like Guitar Pro's own did not show in Guitar Pro 7 and the cause is unknown; the chord window of Guitar Pro 7 builds the actual chord shape, which may be needed. Alternate endings and a double dot are written as the layout gives them (a note of one and three quarter beats is a dotted note tied to a sixteenth).
- Consecutive measures whose tempos are within the form's tolerance (10 % by default) of the first one share their rounded average tempo.
- The empty measures after the last note are skipped unless the form says otherwise; other empty measures are written as measure rests.
- Not checked in MuseScore, Guitar Pro or TuxGuitar yet.

## Import

The Import button of an open project (or the Import tile / a dropped file on the home page) reads MusicXML (`.musicxml`, `.xml`, `.mxl`) and Guitar Pro 3, 4, 5 and 7 (`.gp3`, `.gp4`, `.gp5`, `.gp`; slide in/out marks and chord names of `.gp` are not read). In an open project the form replaces the notes or adds them after the last one; on the home page it extends the new-project form (a main audio track is still required). Choices: the track, tempo from the file or not, and what to do with bars that do not add up (match the file / overflow / truncate).

What an import cannot recover:
- Repeats: MusicXML and Guitar Pro files with repeat bars and endings become repeats (first pass real, later passes copies; nested repeats are kept as written with a warning, D.C./segno/coda are not followed). Export writes repeat bars and endings when a section has one written order (no endings, or two plays), otherwise, or with "Write repeats out as measures", every pass as measures with one warning. Lyrics, dynamics, chords, fingerings, text and rhythm feel are ignored.
- A bend that starts already bent (pre-bend) comes back as a one-tick pre-bend note under the main note, at the fretted pitch; older files with the chain-down form still open as they were.
- Tap, slap and pop: MusicXML `<tap/>` / `<other-technical>slap|pop`, GP5 beat slap effect; GPIF note property `Tapped`, beat properties `Slapped` / `Popped`.
- Slides: a legato slide is a `<slide>` with a `<slur>` in MusicXML, a shift slide the `<slide>` alone (read back the same way; a bare `<slide>` is a shift slide). A dead note joined by a slide is not written: the real note carries a slide in/out mark (GP5 slide types; MusicXML `<scoop/>`, `<plop/>`, `<falloff/>`, `<doit/>`), and these marks are not read back.
- Ghost notes come back from GP5 and from MusicXML noteheads with `parentheses="yes"`.
- Ties are merged into one note. A note carries one technique: a palm mute on a note with another technique is dropped.
- Notes get the fret of the file only when the tuning is the same, otherwise they are placed again (pitches never change).
- A dead note has no pitch in a file: it comes back as what its string and fret sound like. Bend chains come back with the same notes and pitches, but their step times are rounded to twelfths of the chain in Guitar Pro. Grace notes lose their string in Guitar Pro files; `.gp` / `.gpx` (Guitar Pro 6 and 7) and percussion tracks are not read.
- A chord with an arpeggio mark (MusicXML) or a stroke on its beat (Guitar Pro) becomes a brush stroke starting on the beat at the default length (a sixteenth, shorter for short notes): the file's speed and any "before the beat" timing are not kept (Guitar Pro reports how many).
- Not checked with files saved by MuseScore, Guitar Pro or TuxGuitar yet.

## Settings, state and recovery

The app keeps its files in `%APPDATA%\fretscribe` (`$XDG_CONFIG_HOME/fretscribe`, or `~/.config/fretscribe`, on Linux).
A `.fretscribe` file holds only the music and what is needed to load it.

- `settings.json`: app-wide preferences and recent projects. There is no settings screen: edit it while the app is closed
  (the app rewrites it). A bad value only resets itself and unknown keys are kept. If the file is not a JSON object, it is
  copied to `settings.json.bad` and the defaults are used.
- `state/<project id>.json`: how a project was being viewed and listened to (zoom, loop, mixer, synth...). Deleting it
  only resets that. It is removed when a never-saved project is discarded; a copy of a project file made outside the app
  shares it.
- `keymap.json`: keyboard shortcuts of the note editor, if you create it.
- `autosave/` and `session.marker`: recovery. The editor writes a recovery copy of unsaved work every 30 seconds and every
  20 edits (configurable in the settings); after an unclean exit it offers to restore it.
