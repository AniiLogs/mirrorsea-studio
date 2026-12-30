//! What can go wrong, as a code: the page has the words for each (page/alogs.js), `detail` is for the log and for the
//! page's small print.

use std::io;

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub code: &'static str,
    pub detail: String,
}

/// Every code there is; page/alogs.js must have words for each (tests/page.rs looks).
pub const CODES: [&str; 15] = [
    "offline",       // no connection, or it broke off
    "server",        // GitHub answered, but not with the file
    "checksum",      // what came isn't what app.json names
    "disk_full",
    "blocked",       // an antivirus program or Windows holds or took away a file
    "no_access",     // Windows doesn't let us write there
    "in_use",        // a file of the old version is still open somewhere
    "bad_download",  // the zip can't be read, or isn't the list's files
    "disk",          // any other trouble with a file
    "damaged",       // files of the installed app are missing or changed
    "not_found",     // no app to open
    "start_failed",
    "start_blocked", // Windows or an antivirus program refused to start it
    "inside_failed", // it couldn't be shown inside aLogs' window
    "app_info",      // the plug-in's own app.json can't be used
];

pub fn problem(code: &'static str, detail: impl Into<String>) -> Problem {
    debug_assert!(CODES.contains(&code) || code == STOPPED);
    Problem { code, detail: detail.into() }
}

/// Not a problem: the player pressed Stop, or aLogs quits.
pub const STOPPED: &str = "stopped";

/// The code for a Windows error number, where it says more than "something with a file".
pub fn code_of(os: i32) -> Option<&'static str> {
    Some(match os {
        39 | 112 => "disk_full",
        225 | 226 => "blocked",          // "the file contains a virus or potentially unwanted software"
        1260 | 4550..=4556 => "blocked", // a policy; Smart App Control
        5 | 19 => "no_access",
        32 | 33 => "in_use",
        _ => return None,
    })
}

/// `what` was being done to a file when this came back.
pub fn file_problem(what: &str, e: &io::Error) -> Problem {
    problem(e.raw_os_error().and_then(code_of).unwrap_or("disk"), format!("{what}: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_numbers() {
        for (os, code) in [(112, "disk_full"), (225, "blocked"), (4551, "blocked"), (5, "no_access"), (32, "in_use"), (87, "disk")] {
            assert_eq!(file_problem("x", &io::Error::from_raw_os_error(os)).code, code);
        }
    }
}
