//! Startup logging and visible failures.
//!
//! The release build has no console and aborts on panic, so a startup problem used to end in
//! Windows' "has stopped working" box with no hint. This module
//!
//! * appends progress lines to `sturm.log` in the data folder (the last line shows how far the
//!   start got),
//! * shows panics and fatal errors in a message box (Windows) and writes them to the log.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Instant;

static LOG: OnceLock<PathBuf> = OnceLock::new();
static START: OnceLock<Instant> = OnceLock::new();

/// Start a fresh log file in `dir` and note the program and OS.
pub fn init(dir: &std::path::Path) {
    let _ = fs::create_dir_all(dir);
    let path = dir.join("sturm.log");
    let _ = fs::write(&path, "");
    let _ = LOG.set(path);
    let _ = START.set(Instant::now());
    log(&format!(
        "sturm {} ({} {})",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    if let Some(v) = std::env::var_os("WEBVIEW2_BROWSER_EXECUTABLE_FOLDER") {
        log(&format!(
            "WEBVIEW2_BROWSER_EXECUTABLE_FOLDER={}",
            v.to_string_lossy()
        ));
    }
}

/// Append one line to the log (best effort).
pub fn log(line: &str) {
    let ms = START.get().map_or(0, |s| s.elapsed().as_millis());
    if let Some(path) = LOG.get() {
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "[{ms:>6} ms] {line}");
        }
    }
}

/// Where the log is, for messages.
pub fn log_path() -> String {
    LOG.get()
        .map_or_else(String::new, |p| p.display().to_string())
}

#[cfg(windows)]
fn message_box(title: &str, text: &str) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn MessageBoxW(hwnd: *mut c_void, text: *const u16, caption: *const u16, kind: u32) -> i32;
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }
    let (text, title) = (wide(text), wide(title));
    // SAFETY: both buffers are NUL-terminated and outlive the call; 0x10 is MB_ICONERROR.
    unsafe {
        MessageBoxW(std::ptr::null_mut(), text.as_ptr(), title.as_ptr(), 0x10);
    }
}

#[cfg(not(windows))]
fn message_box(title: &str, text: &str) {
    eprintln!("{title}: {text}");
}

/// Report an unrecoverable error to the user and exit.
pub fn fail(message: &str) -> ! {
    log(&format!("FATAL: {message}"));
    let path = log_path();
    let text = if path.is_empty() {
        message.to_string()
    } else {
        format!("{message}\n\n詳細: {path}")
    };
    message_box("Sturm を起動できません", &text);
    std::process::exit(1);
}

/// Show panics (message, location, backtrace) instead of silently aborting.
pub fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let backtrace = std::backtrace::Backtrace::force_capture();
        log(&format!("PANIC: {info}\n{backtrace}"));
        let path = log_path();
        let text = format!("予期しないエラーが起きました。\n\n{info}\n\n詳細: {path}");
        message_box("Sturm が停止しました", &text);
    }));
}
