//! The plug-in Mirrorsea Studio of aLogs: installs, updates and opens Abzu's app (ALOGS.md). The app itself is never in
//! this repository; it comes from its maker's releases, and app.json names the one version this plug-in may install.

pub mod app_info;
pub mod frame;
pub mod install;
pub mod net;
pub mod places;
pub mod problem;
pub mod status;
pub mod win;
#[cfg(windows)]
pub mod windowed;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// A line in the plug-in's `launcher.log`.
pub fn log(data: &Path, line: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(data.join("launcher.log")) {
        let _ = writeln!(f, "{} {line}", now_ms() / 1000);
    }
}

/// Lets the app save and close by itself: one that lies with aLogs picks up a command file in its data folder, any other
/// gets what a click on the X of its window sends.
pub fn ask_to_close(data: &Path, pid: u32, ours: bool) {
    log(data, &format!("asked the app to close (pid {pid})"));
    if ours {
        let dir = places::studio_data(data).join("hosted");
        let _ = std::fs::create_dir_all(&dir);
        if write_whole(&dir.join(format!("cmd-{}.json", now_ms())), br#"{"command": "quit", "from": "launcher"}"#).is_ok() {
            return;
        }
    }
    win::close_windows(pid);
}

/// Writes a file whole: to `<file>.tmp`, then renamed over it, so nobody reads half a file.
pub fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

/// A JSON file, or nothing when it isn't there or doesn't read.
pub fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(text.trim_start_matches('\u{feff}')).ok()
}
