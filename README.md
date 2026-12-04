# FretScribe

Guitar transcription from audio: spectrogram, note editing, staff and tab, multi-track sync.

## Build and run

```
cargo run --release -p fretscribe
```

On Linux the audio backend needs the ALSA development files (`apt-get install libasound2-dev pkg-config`). File dialogs use the XDG desktop portal, loading `libdbus-1` at run time (`zenity` is the fallback).
`cargo run -p fretscribe-demos --example demo_project -- <dir>` writes a small synthetic project to try the editor with.

## Tests and demos

Everything for development lives in `dev/` (see `docs/CONVENTIONS.md`): `cargo test --release --workspace`, `cargo run --release -p fretscribe-demos --example <name>` (`beatfit_bench`, `pitchref`, `sync_offset`, `waveform_peaks`, `demo_project`, `ui_preview`, `play`).

## The `LUT/` folder

Spectrogram palettes are SVG images, named after the file stem: a horizontal gradient filling the whole image,
weakest on the left (any size). `Heat` (the default), `Cool`, `Amber`, `Aurora`, `Ice` and `Nebula` are built in and
always listed first. The files in `LUT/` are templates: once their colours are changed they are also listed as
`<name> (Custom)`, e.g. `Heat (Custom)`. The app uses `<exe dir>/LUT`; when running through `cargo run` the one in
the workspace is used. If there is no folder, the app offers at startup to create it with the built-in files.

## Export

The Export button writes the guitar transcription (not the audio tracks) as MusicXML 4.0, Guitar Pro 5 or Guitar Pro 7+ (.gp). Files carry a "Made with FretScribe" credit with the repository link (clickable in MusicXML). Guitar Pro 7+ files leave bends out, the library writing them only as flat pre-bends. What a file cannot hold:

- A reference pitch other than 440 Hz is not stored in either format (the export says so).
- Notes without a string/fret are written without tab numbers in MusicXML and left out of Guitar Pro.
- A bend chain is written as one bent note followed by ties (bend and release included); a chain that first goes down is a pre-bend. A bend whose target does not directly follow is written as plain notes.
- Guitar Pro has no 8vb clef, one grace note per note (more become regular notes of the length they have in the editor, keeping their hammer-on/pull-off/slide: on the beat they take their time from the main note, before it from the previous event), and one flag for hammer-on and pull-off. MusicXML carries palm mute as text and vibrato as a wavy line.
- Consecutive measures whose tempos are within the form's tolerance (10 % by default) of the first one share their rounded average tempo.
- The empty measures after the last note are skipped unless the form says otherwise; other empty measures are written as measure rests.
- Not checked in MuseScore, Guitar Pro or TuxGuitar yet.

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
