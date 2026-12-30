//! The studio's own window mode (Settings, Display in it): 0 is full screen, 1 windowed. In full screen it makes itself as
//! large as the screen some seconds after it started and refuses any other size, so inside aLogs only its corner would
//! show. It has no switch for it, so inside aLogs it is windowed, and what the player chose is put back when it has closed.
//! It is kept in a file meanwhile: this program may be ended before that.

use crate::{read_json, win, write_whole};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Where Unity keeps it. (Tests don't touch the player's.)
pub const KEY: &str = if cfg!(feature = "trial") { r"Software\AniiLogs\Mirrorsea Studio trial" } else { r"Software\Abzu\Mirrorsea Studio" };
pub const MODE: &str = "windowMode_h2569352074";
const WINDOWED: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Was {
    /// `None`: it had none yet.
    mode: Option<u32>,
}

fn note(data: &Path) -> PathBuf {
    data.join("window-mode.json")
}

/// Before the studio is started inside aLogs.
pub fn set(data: &Path) {
    let mode = win::number(KEY, MODE);
    if mode == Some(WINDOWED) {
        return;
    }
    // (an older note is what the player chose; what is there now may be ours)
    let kept = note(data).exists() || serde_json::to_vec(&Was { mode }).is_ok_and(|t| write_whole(&note(data), &t).is_ok());
    if kept {
        win::set_number(KEY, MODE, Some(WINDOWED));
    }
}

/// When it has closed: it writes its settings then, too. Another mode than ours was chosen by the player meanwhile.
pub fn put_back(data: &Path) {
    let Some(was) = read_json::<Was>(&note(data)) else { return };
    if win::number(KEY, MODE) == Some(WINDOWED) {
        win::set_number(KEY, MODE, was.mode);
    }
    let _ = std::fs::remove_file(note(data));
}
