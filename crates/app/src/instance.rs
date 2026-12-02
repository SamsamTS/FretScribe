//! One app for all projects: a second launch hands its file to the first, which opens it, and exits.
//! The first instance owns a lock (a file lock, or a named mutex on Windows) and listens on a local endpoint
//! (a Unix socket, or a named pipe); the lock is what decides a race, so there is exactly one app.

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};

#[cfg(unix)]
#[path = "instance_unix.rs"]
mod platform;
#[cfg(windows)]
#[path = "instance_windows.rs"]
mod platform;

/// How long a second launch keeps trying to reach a first one that holds the lock but is not listening yet.
const REACH_FOR: Duration = Duration::from_secs(5);

/// What a request names: a file to open, or nothing (just show the window).
pub type Open = Option<PathBuf>;

pub enum Launch {
    /// This process is the app.
    First(Server),
    /// The request went to the running app: exit.
    Handed,
}

/// The first instance's end: requests from later launches.
pub struct Server {
    requests: mpsc::Receiver<Open>,
    waker: Arc<OnceLock<egui::Context>>,
    _lock: platform::Lock,
}

impl Server {
    /// Lets the listener wake the UI when a request comes in, even when the window is minimised.
    pub fn wake_with(&self, ctx: &egui::Context) {
        let _ = self.waker.set(ctx.clone());
    }

    pub fn next(&self) -> Option<Open> {
        self.requests.try_recv().ok()
    }
}

fn encode(open: Option<&Path>) -> String {
    format!("{}\n", open.map(|p| p.display().to_string()).unwrap_or_default())
}

fn decode(line: &str) -> Open {
    Some(line.trim_end_matches(['\r', '\n'])).filter(|l| !l.is_empty()).map(PathBuf::from)
}

/// Decides, before anything else is touched, whether this process is the app; `open` must be absolute.
pub fn launch(open: Option<&Path>) -> Result<Launch, String> {
    launch_in(&platform::default_dir(), open)
}

pub fn launch_in(dir: &Path, open: Option<&Path>) -> Result<Launch, String> {
    let Some((lock, mut listener)) = platform::claim(dir)? else {
        return hand_over(dir, open, REACH_FOR).map(|()| Launch::Handed);
    };
    let (tx, requests) = mpsc::channel();
    let waker: Arc<OnceLock<egui::Context>> = Arc::default();
    let wake = Arc::clone(&waker);
    std::thread::spawn(move || {
        while let Some(stream) = listener.accept() {
            let mut line = String::new();
            if BufReader::new(stream).read_line(&mut line).is_ok() && tx.send(decode(&line)).is_ok() {
                if let Some(ctx) = wake.get() {
                    ctx.request_repaint();
                }
            }
        }
    });
    Ok(Launch::First(Server { requests, waker, _lock: lock }))
}

/// Sends the request to the first instance, trying again for a while: it may be starting, or still replacing a stale endpoint.
fn hand_over(dir: &Path, open: Option<&Path>, patience: Duration) -> Result<(), String> {
    let start = Instant::now();
    loop {
        match platform::send(dir, &encode(open)) {
            Ok(()) => return Ok(()),
            Err(e) if start.elapsed() > patience => return Err(format!("FretScribe is running but does not answer: {e}")),
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(all(test, dev_tests))]
#[path = "../../../dev/tests/unit/app/instance.rs"]
mod tests;
