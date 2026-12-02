//! Background file writing: autosaves, the per-project state and the settings all go through one
//! queue, so no disk sync stalls the UI.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use fretscribe_core::{discard_autosave, save_autosave, write_atomic, ProjectFile};
use serde::Serialize;

enum Job {
    Autosave(Box<ProjectFile>),
    DiscardAutosave,
    Write(Vec<u8>),
    Remove,
}

enum Message {
    Job(PathBuf, Job),
    /// Answered once everything sent before it is on disk.
    Sync(Sender<()>),
}

fn run(path: &Path, job: &Job) -> Result<(), String> {
    if let (Some(dir), Job::Autosave(_) | Job::Write(_)) = (path.parent(), job) {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    match job {
        Job::Autosave(file) => save_autosave(file, path).map_err(|e| e.to_string()),
        Job::DiscardAutosave => discard_autosave(path).map_err(|e| e.to_string()),
        Job::Write(bytes) => write_atomic(path, bytes).map_err(|e| e.to_string()),
        Job::Remove => match std::fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        },
    }
}

/// Jobs waiting for the same path collapse to the newest; those of different paths all run.
fn serve(messages: &Receiver<Message>, errors: &Sender<String>) {
    while let Ok(first) = messages.recv() {
        let mut queue: Vec<(PathBuf, Job)> = Vec::new();
        let mut next = Some(first);
        let mut done = None;
        while let Some(message) = next.take() {
            match message {
                Message::Job(path, job) => {
                    queue.retain(|(p, _)| *p != path);
                    queue.push((path, job));
                    next = messages.try_recv().ok();
                }
                Message::Sync(ack) => done = Some(ack),
            }
        }
        for (path, job) in &queue {
            if let Err(e) = run(path, job) {
                let _ = errors.send(format!("Could not write {}: {e}", path.display()));
            }
        }
        if let Some(ack) = done {
            let _ = ack.send(());
        }
    }
}

/// Dropping it finishes the queued jobs.
pub struct Writer {
    tx: Option<Sender<Message>>,
    errors: Receiver<String>,
    thread: Option<JoinHandle<()>>,
}

impl Writer {
    pub fn spawn() -> Self {
        let (tx, rx) = channel();
        let (err_tx, errors) = channel();
        let thread = std::thread::spawn(move || serve(&rx, &err_tx));
        Self { tx: Some(tx), errors, thread: Some(thread) }
    }

    fn send(&self, message: Message) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(message);
        }
    }

    fn queue(&self, path: PathBuf, job: Job) {
        self.send(Message::Job(path, job));
    }

    pub fn autosave(&self, path: PathBuf, file: ProjectFile) {
        self.queue(path, Job::Autosave(Box::new(file)));
    }

    /// Removes a recovery copy (all its generations) and the note of where it came from.
    pub fn discard_recovery(&self, path: PathBuf) {
        self.remove(crate::autosave::origin_path(&path));
        self.discard_autosave(path);
    }

    /// Removes an autosave with all its generations.
    pub fn discard_autosave(&self, path: PathBuf) {
        self.queue(path, Job::DiscardAutosave);
    }

    /// An atomic write.
    pub fn write(&self, path: PathBuf, bytes: Vec<u8>) {
        self.queue(path, Job::Write(bytes));
    }

    /// Writes what a `Throttle` handed out; returns how long a held back change still has to wait.
    pub fn write_due(&self, due: Result<Option<Vec<u8>>, Duration>, path: impl FnOnce() -> PathBuf) -> Option<Duration> {
        match due {
            Ok(bytes) => {
                if let Some(bytes) = bytes {
                    self.write(path(), bytes);
                }
                None
            }
            Err(wait) => Some(wait),
        }
    }

    pub fn remove(&self, path: PathBuf) {
        self.queue(path, Job::Remove);
    }

    /// Blocks until every job sent so far has run: before reading a file this queue writes.
    pub fn sync(&self) {
        let (ack, done) = channel();
        self.send(Message::Sync(ack));
        let _ = done.recv();
    }

    pub fn try_recv_error(&self) -> Option<String> {
        self.errors.try_recv().ok()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        self.tx.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

pub const SAVE_INTERVAL: Duration = Duration::from_secs(1);

/// When to write one JSON file kept up to date with a value: only after a change, and at most once
/// per `SAVE_INTERVAL` unless flushed.
pub struct Throttle<T> {
    /// What the file holds; `None` forces the next write.
    saved: Option<T>,
    written_at: Option<Instant>,
}

impl<T: Clone + PartialEq + Serialize> Throttle<T> {
    pub fn new(saved: T) -> Self {
        Self { saved: Some(saved), written_at: None }
    }

    /// The next check writes whatever the value is: the file is no longer the one that held it.
    pub fn invalidate(&mut self) {
        *self = Self { saved: None, written_at: None };
    }

    /// The bytes to write now, if any; `Err` is how long a pending change still has to wait.
    pub fn due(&mut self, value: &T, now: Instant, flush: bool) -> Result<Option<Vec<u8>>, Duration> {
        if self.saved.as_ref() == Some(value) {
            return Ok(None);
        }
        let since = self.written_at.map(|at| now.saturating_duration_since(at));
        if let Some(wait) = since.filter(|_| !flush).and_then(|s| SAVE_INTERVAL.checked_sub(s)).filter(|w| !w.is_zero()) {
            return Err(wait);
        }
        (self.saved, self.written_at) = (Some(value.clone()), Some(now));
        Ok(serde_json::to_vec_pretty(value).ok())
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/writer.rs"]
mod tests;
