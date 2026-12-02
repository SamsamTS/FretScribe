//! The Windows side: a named mutex and a named pipe, per user.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null;

use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, PIPE_TYPE_BYTE, PIPE_WAIT};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};

const PIPE_ACCESS_INBOUND: u32 = 1;

/// Held while this process is the app.
pub struct Lock(HANDLE);

// SAFETY: a mutex handle is only closed on drop.
unsafe impl Send for Lock {}

impl Drop for Lock {
    fn drop(&mut self) {
        // SAFETY: the handle came from `CreateMutexW` and is closed once.
        unsafe { CloseHandle(self.0) };
    }
}

pub struct Listener(Vec<u16>);

impl Listener {
    /// Waits for the next client; each one gets a new pipe instance, so the client's close ends the read.
    pub fn accept(&mut self) -> Option<File> {
        // SAFETY: plain calls with a NUL-terminated name; the handle is handed to `File`, which closes it.
        unsafe {
            let pipe = CreateNamedPipeW(self.0.as_ptr(), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_WAIT, 4, 4096, 4096, 0, null());
            if pipe == INVALID_HANDLE_VALUE {
                return None;
            }
            let file = File::from_raw_handle(pipe);
            (ConnectNamedPipe(pipe, std::ptr::null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED).then_some(file)
        }
    }
}

pub fn default_dir() -> PathBuf {
    PathBuf::new()
}

fn user() -> String {
    std::env::var("USERNAME").unwrap_or_default()
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn pipe_name() -> String {
    format!(r"\\.\pipe\FretScribe-{}", user())
}

/// `Some` when this process created the mutex; `None` when another app has it.
pub fn claim(_dir: &Path) -> Result<Option<(Lock, Listener)>, String> {
    // SAFETY: a named mutex, owned by nobody; `GetLastError` is read right after the call.
    let (mutex, exists) = unsafe {
        let mutex = CreateMutexW(null(), 0, wide(&format!(r"Local\FretScribe-{}", user())).as_ptr());
        (mutex, GetLastError() == ERROR_ALREADY_EXISTS)
    };
    if mutex.is_null() {
        return Err("could not create the instance mutex".into());
    }
    let lock = Lock(mutex);
    Ok((!exists).then(|| (lock, Listener(wide(&pipe_name())))))
}

pub fn send(_dir: &Path, line: &str) -> std::io::Result<()> {
    // The app being started may take the focus: allow it.
    // SAFETY: a plain call.
    unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    OpenOptions::new().write(true).open(pipe_name())?.write_all(line.as_bytes())
}
