//! Project files: a versioned JSON envelope, written atomically, plus rolling autosaves.

use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use uuid::Uuid;

use crate::error::CoreError;
use crate::model::{GraceNote, Project, Technique};
use crate::undo::SavedHistory;
use crate::wire;

/// Changes only when an older app cannot safely read the file; stays 1 until the first release.
pub const CURRENT_VERSION: u32 = 1;
/// Goes up with every compatible addition (a new field or enum value); stays 0 until the first release.
pub const CURRENT_REVISION: u32 = 0;
pub const AUTOSAVE_GENERATIONS: usize = 3;

/// `MIGRATIONS[n]` upgrades a version `n + 1` document to version `n + 2`.
type Migration = fn(&mut Value) -> Result<(), String>;
const MIGRATIONS: &[Migration] = &[];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ProjectFile {
    pub version: u32,
    #[serde(default, deserialize_with = "wire::lenient")]
    pub revision: u32,
    pub project_id: Uuid,
    pub project: Project,
    /// Set by the app before saving (if it keeps history with the project) and taken after loading.
    #[serde(default, skip_serializing_if = "no_history")]
    pub history: Option<SavedHistory>,
    /// The loaded file holds content this app does not support: it was ignored, the history with it,
    /// and saving over the file would lose it.
    #[serde(skip)]
    pub lossy: bool,
}

fn no_history(history: &Option<SavedHistory>) -> bool {
    history.as_ref().is_none_or(SavedHistory::is_empty)
}

impl ProjectFile {
    pub fn new(project: Project) -> Self {
        Self {
            version: CURRENT_VERSION,
            revision: CURRENT_REVISION,
            project_id: Uuid::new_v4(),
            project,
            history: None,
            lossy: false,
        }
    }
}

pub fn to_json(file: &ProjectFile) -> Result<String, CoreError> {
    let mut out = String::new();
    layout(&serde_json::to_value(file)?, 0, &mut out)?;
    out.push('\n');
    Ok(out)
}

/// Pretty layout, except that arrays are written one entry per line, each entry on a single line
/// (a note, a measure or an undo step per line), which halves the file and keeps it diffable.
fn layout(value: &Value, depth: usize, out: &mut String) -> Result<(), CoreError> {
    let (open, close, items): (_, _, Vec<(Option<&String>, &Value)>) = match value {
        Value::Object(map) if !map.is_empty() => {
            ('{', '}', map.iter().map(|(k, v)| (Some(k), v)).collect())
        }
        Value::Array(list) if list.iter().any(|v| v.is_object()) => {
            ('[', ']', list.iter().map(|v| (None, v)).collect())
        }
        _ => {
            out.push_str(&serde_json::to_string(value)?);
            return Ok(());
        }
    };
    let inside = open == '{';
    out.push(open);
    for (i, (key, v)) in items.iter().enumerate() {
        out.push_str(if i == 0 { "\n" } else { ",\n" });
        out.push_str(&"  ".repeat(depth + 1));
        if let Some(k) = key {
            out.push_str(&serde_json::to_string(k)?);
            out.push_str(": ");
        }
        if inside {
            layout(v, depth + 1, out)?;
        } else {
            out.push_str(&serde_json::to_string(v)?);
        }
    }
    out.push('\n');
    out.push_str(&"  ".repeat(depth));
    out.push(close);
    Ok(())
}

pub fn from_json(text: &str) -> Result<ProjectFile, CoreError> {
    let mut value: Value = serde_json::from_str(text)?;
    let version = value
        .get("version")
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v >= 1)
        .ok_or(CoreError::MissingVersion)?;
    if version > CURRENT_VERSION {
        return Err(CoreError::UnsupportedVersion {
            found: version,
            supported: CURRENT_VERSION,
        });
    }
    migrate(&mut value, version, CURRENT_VERSION, MIGRATIONS)?;
    let (loaded, dropped) = wire::tracking(|| read(value));
    let (mut file, doomed) = loaded?;
    file.lossy = dropped || file.revision > CURRENT_REVISION;
    if file.lossy {
        file.history = None;
        remove_dangling(&mut file.project, doomed);
    }
    file.project.repair_counters();
    file.project.notes.sort_by_key(|n| n.id);
    file.project.validate()?;
    Ok(file)
}

/// The file as read, and the notes that have to go because of what was dropped.
fn read(mut value: Value) -> Result<(ProjectFile, Vec<u64>), CoreError> {
    let history = value.as_object_mut().and_then(|o| o.remove("history"));
    let doomed = value.pointer_mut("/project/notes").and_then(Value::as_array_mut).map_or_else(Vec::new, |notes| drop_dependents(notes));
    let mut file: ProjectFile = serde_json::from_value(value)?;
    file.history = history.and_then(|h| match serde_json::from_value(h) {
        Ok(history) => Some(history),
        Err(e) => {
            log::warn!("dropping unreadable undo history: {e}");
            wire::record_drop();
            None
        }
    });
    Ok((file, doomed))
}

/// What depends on an unreadable value goes with it: a technique takes its link (which would read
/// as a slide), a link its technique, a placement its lock, and a grace note itself (as a normal
/// note it would change the music).
fn drop_dependents(notes: &mut [Value]) -> Vec<u64> {
    fn unreadable<'a, T: Deserialize<'a>>(note: &'a Map<String, Value>, key: &str) -> bool {
        note.get(key).is_some_and(|v| !v.is_null() && T::deserialize(v).is_err())
    }
    let mut doomed = Vec::new();
    for note in notes.iter_mut().filter_map(Value::as_object_mut) {
        let mut gone: Vec<&str> = Vec::new();
        if unreadable::<Technique>(note, "technique") {
            gone.extend(["technique", "link_to"]);
        }
        if unreadable::<u64>(note, "link_to") {
            gone.push("link_to");
            if note.get("technique").is_some_and(|t| Technique::deserialize(t).is_ok_and(Technique::is_link)) {
                gone.push("technique");
            }
        }
        if unreadable::<(u8, u8)>(note, "string_fret") {
            gone.extend(["string_fret", "locked_fret"]);
        }
        if unreadable::<GraceNote>(note, "grace_of") {
            gone.push("grace_of");
            doomed.extend(note.get("id").and_then(Value::as_u64));
        }
        for key in gone {
            if note.remove(key).is_some() {
                wire::record_drop();
            }
        }
    }
    doomed
}

/// Removes `doomed` with their grace notes, and every link to a note that is not there.
fn remove_dangling(project: &mut Project, mut doomed: Vec<u64>) {
    let ids: HashSet<u64> = project.notes.iter().map(|n| n.id).collect();
    let missing = |id: &u64| !ids.contains(id);
    doomed.extend(project.notes.iter().filter(|n| n.grace_of.is_some_and(|g| missing(&g.main))).map(|n| n.id));
    let mut doomed = project.with_grace_notes(&doomed);
    doomed.extend(project.notes.iter().flat_map(|n| n.link_to.into_iter().chain(n.legato.map(|l| l.from))).filter(missing));
    project.remove_note_set(&doomed);
}

fn migrate(value: &mut Value, from: u32, to: u32, steps: &[Migration]) -> Result<(), CoreError> {
    for version in from..to {
        let step = steps
            .get(version as usize - 1)
            .ok_or_else(|| CoreError::Migration {
                from: version,
                reason: "no migration registered".to_owned(),
            })?;
        step(value).map_err(|reason| CoreError::Migration {
            from: version,
            reason,
        })?;
        value["version"] = Value::from(version + 1);
    }
    Ok(())
}

/// Writes to a temporary file next to the target, flushes it to disk, then renames over the target.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "path has no file name"))?;
    let mut tmp_name = std::ffi::OsString::from(".");
    tmp_name.push(name);
    tmp_name.push(format!(".{}.tmp", std::process::id()));
    let tmp = path.with_file_name(tmp_name);

    let result = (|| {
        let mut file = File::create(&tmp)?;
        file.write_all(bytes)?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn save_project(path: &Path, file: &ProjectFile) -> Result<(), CoreError> {
    write_atomic(path, to_json(file)?.as_bytes())?;
    Ok(())
}

pub fn load_project(path: &Path) -> Result<ProjectFile, CoreError> {
    from_json(&fs::read_to_string(path)?)
}

fn generation_path(path: &Path, generation: usize) -> PathBuf {
    if generation == 0 {
        return path.to_path_buf();
    }
    let mut name = path.file_name().map(ToOwned::to_owned).unwrap_or_default();
    name.push(format!(".{generation}"));
    path.with_file_name(name)
}

/// Keeps the newest `AUTOSAVE_GENERATIONS` saves: `path` (newest), `path.1`, `path.2`.
pub fn save_autosave(file: &ProjectFile, path: &Path) -> Result<(), CoreError> {
    let json = to_json(file)?;
    for generation in (1..AUTOSAVE_GENERATIONS).rev() {
        let newer = generation_path(path, generation - 1);
        if newer.exists() {
            fs::rename(&newer, generation_path(path, generation))?;
        }
    }
    write_atomic(path, json.as_bytes())?;
    Ok(())
}

/// The newest generation that parses; `Ok(None)` if no autosave exists at all.
pub fn load_autosave(path: &Path) -> Result<Option<ProjectFile>, CoreError> {
    let mut last_error = None;
    for generation in 0..AUTOSAVE_GENERATIONS {
        let candidate = generation_path(path, generation);
        if !candidate.exists() {
            continue;
        }
        match load_project(&candidate) {
            Ok(file) => return Ok(Some(file)),
            Err(e) => last_error = Some(e),
        }
    }
    last_error.map_or(Ok(None), Err)
}

pub fn discard_autosave(path: &Path) -> io::Result<()> {
    for generation in 0..AUTOSAVE_GENERATIONS {
        match fs::remove_file(generation_path(path, generation)) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/persist.rs"]
mod tests;

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/core/format.rs"]
mod format_tests;
