//! The plug-in Mirrorsea Studio of aLogs: installs, updates and opens Abzu's app (ALOGS.md). The app itself is never in
//! this repository; it comes from its maker's releases, and app.json names the one version this plug-in may install.

pub mod app_info;
pub mod install;
pub mod net;
pub mod places;
pub mod problem;
pub mod status;
pub mod win;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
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
