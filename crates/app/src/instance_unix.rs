//! The Unix side: a lock file and a socket beside it.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};

/// Held while this process is the app.
pub struct Lock(#[allow(dead_code)] File);

pub struct Listener(UnixListener);

impl Listener {
    pub fn accept(&mut self) -> Option<UnixStream> {
        self.0.accept().ok().map(|s| s.0)
    }
}

pub fn default_dir() -> PathBuf {
    let user = std::env::var("USER").unwrap_or_default();
    std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| std::env::temp_dir().join(format!("fretscribe-{user}")), |d| PathBuf::from(d).join("fretscribe"))
}

fn socket(dir: &Path) -> PathBuf {
    dir.join("instance.sock")
}

/// `Some` when this process took the lock (a socket left by a crashed app is replaced); `None` when another holds it.
pub fn claim(dir: &Path) -> Result<Option<(Lock, Listener)>, String> {
    let io = |e: std::io::Error| format!("{}: {e}", dir.display());
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(io)?;
    let file = OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("instance.lock")).map_err(io)?;
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return Ok(None),
        Err(TryLockError::Error(e)) => return Err(io(e)),
    }
    let _ = std::fs::remove_file(socket(dir));
    let listener = UnixListener::bind(socket(dir)).map_err(io)?;
    Ok(Some((Lock(file), Listener(listener))))
}

pub fn send(dir: &Path, line: &str) -> std::io::Result<()> {
    UnixStream::connect(socket(dir))?.write_all(line.as_bytes())
}
