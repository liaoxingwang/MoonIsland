//! Debug / error logging to the debugger output and to a local file in
//! the app's `data` folder (`data/moonisland.log`). Never panics, and never
//! depends on config or i18n so it works from the very first line of `main`.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::core::HSTRING;

const MAX_BYTES: u64 = 2 * 1024 * 1024;

static FILE: Mutex<Option<File>> = Mutex::new(None);

fn log_path() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.join("data");
    std::fs::create_dir_all(&dir).ok()?;
    Some(dir.join("moonisland.log"))
}

fn now() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string()
}

fn write_line(level: &str, msg: &str) {
    let line = format!("[{}] [{}] {}\n", now(), level, msg);
    unsafe { OutputDebugStringW(&HSTRING::from(format!("[moonisland] {line}"))) };
    let guard = match FILE.lock() {
        Ok(g) => g,
        Err(poisoned) => poisoned.into_inner(),
    };
    let mut slot = guard;
    if slot.is_none() {
        let Some(path) = log_path() else { return };
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > MAX_BYTES {
                let _ = std::fs::rename(&path, path.with_extension("log.1"));
            }
        }
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path) {
            *slot = Some(file);
        }
    }
    if let Some(file) = slot.as_mut() {
        let _ = file.write_all(line.as_bytes());
        let _ = file.flush();
    }
}

/// Routine diagnostic message (also written to the local log file).
pub fn debug(msg: &str) {
    write_line("DEBUG", msg);
}

/// An error worth reporting (also written to the local log file).
pub fn error(msg: &str) {
    write_line("ERROR", msg);
}

/// Records panics to the local log before the process aborts.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let location = info.location().map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column())).unwrap_or_default();
        let message = if let Some(s) = info.payload().downcast_ref::<&str>() {
            (*s).to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "unknown panic".to_string()
        };
        write_line("PANIC", &format!("{location} {message}"));
        previous(info);
    }));
}
