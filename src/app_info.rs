//! app.json, beside this program: the one version of the app this version of the plug-in installs. aLogs checks the
//! plug-in's files against its approved release, so what app.json names is approved with it; nothing else is ever
//! downloaded. `prepare` (src/bin/prepare.rs) makes it from the maker's mirrorsea-studio.json.

use crate::problem::{Problem, problem};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// Where the app comes from, whatever app.json says.
pub const RELEASES: &str = "https://github.com/FishboyAbzu/mirrorsea-studio/releases/download/";
pub const STUDIO_EXE: &str = "MirrorseaStudio.exe";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppInfo {
    pub version: String,
    /// The zip's name, its address, size and sha256.
    pub file: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
    /// Every file in it, by its path with `/`.
    pub files: BTreeMap<String, FileInfo>,
}

impl AppInfo {
    pub fn load(path: &Path) -> Result<AppInfo, Problem> {
        let text = std::fs::read_to_string(path).map_err(|e| problem("app_info", format!("app.json: {e}")))?;
        let info: AppInfo = serde_json::from_str(&text).map_err(|e| problem("app_info", format!("app.json: {e}")))?;
        info.check().map_err(|e| problem("app_info", format!("app.json: {e}")))?;
        Ok(info)
    }

    pub fn unpacked(&self) -> u64 {
        self.files.values().map(|f| f.size).sum()
    }

    /// Whether everything in it can be used, its list of files included.
    pub fn check(&self) -> Result<(), String> {
        self.check_zip()?;
        if !self.files.contains_key(STUDIO_EXE) {
            return Err(format!("no {STUDIO_EXE} in its list of files"));
        }
        let mut seen = std::collections::HashSet::new();
        for (name, file) in &self.files {
            inside(name)?;
            if !seen.insert(name.to_lowercase()) {
                return Err(format!("{name:?} twice"));
            }
            if !is_sha256(&file.sha256) {
                return Err(format!("{name}: no sha256"));
            }
        }
        Ok(())
    }

    /// What it says about the zip alone.
    pub fn check_zip(&self) -> Result<(), String> {
        if numbers(&self.version).is_none() {
            return Err(format!("version {:?}", self.version));
        }
        if !self.file.ends_with(".zip") || !self.file.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) {
            return Err(format!("file {:?}", self.file));
        }
        if self.url != format!("{RELEASES}v{}/{}", self.version, self.file) && !(cfg!(feature = "trial") && self.url.starts_with("http://127.0.0.1:")) {
            return Err(format!("url {:?} isn't this version in the maker's releases", self.url));
        }
        if self.size == 0 || !is_sha256(&self.sha256) {
            return Err("no size or sha256".into());
        }
        Ok(())
    }
}

fn is_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Whether a path of a zip stays inside the folder it is unpacked to, on Windows: relative, no `..`, no drive or stream
/// (`:`), no name Windows changes or keeps for a device.
pub fn inside(name: &str) -> Result<(), String> {
    let bad = |part: &str| {
        let stem = part.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || ((stem.starts_with("COM") || stem.starts_with("LPT")) && stem.chars().count() == 4);
        part.is_empty() || part.ends_with(['.', ' ']) || device || part.chars().any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
    };
    if name.split('/').any(bad) { Err(format!("{name:?} isn't a file inside its folder")) } else { Ok(()) }
}

/// "1.0.1955" as numbers, to compare.
pub fn numbers(version: &str) -> Option<[u64; 3]> {
    let mut it = version.split('.').map(|p| if p.bytes().all(|b| b.is_ascii_digit()) { p.parse::<u64>().ok() } else { None });
    let out = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(out)
}

/// Whether version `a` is newer than `b`. One that doesn't read is older than any that does.
pub fn newer(a: &str, b: &str) -> bool {
    numbers(a) > numbers(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> AppInfo {
        let file = |n: &str| (n.to_string(), FileInfo { size: 3, sha256: "a".repeat(64) });
        AppInfo {
            version: "1.0.1955".into(),
            file: "mirrorsea-studio-1.0.1955-win64.zip".into(),
            url: format!("{RELEASES}v1.0.1955/mirrorsea-studio-1.0.1955-win64.zip"),
            size: 9,
            sha256: "b".repeat(64),
            files: [file(STUDIO_EXE), file("Data/level 0")].into(),
        }
    }

    #[test]
    fn only_the_makers_release_of_that_version() {
        assert_eq!(info().check(), Ok(()));
        for url in [
            "https://github.com/someone/mirrorsea-studio/releases/download/v1.0.1955/mirrorsea-studio-1.0.1955-win64.zip",
            "https://github.com/FishboyAbzu/mirrorsea-studio/releases/download/v1.0.1956/mirrorsea-studio-1.0.1955-win64.zip",
            "http://example.com/a.zip",
        ] {
            assert!(AppInfo { url: url.into(), ..info() }.check().is_err(), "{url}");
        }
        assert!(AppInfo { file: "../a.zip".into(), ..info() }.check().is_err());
        assert!(AppInfo { files: BTreeMap::new(), ..info() }.check().is_err());
        assert!(AppInfo { files: BTreeMap::new(), ..info() }.check_zip().is_ok());
    }

    /// The program players get never takes a release from anywhere but the maker's.
    #[test]
    fn a_release_on_this_pc_only_in_tests() {
        let here = AppInfo { url: "http://127.0.0.1:8000/a.zip".into(), ..info() };
        assert_eq!(here.check().is_ok(), cfg!(feature = "trial"));
    }

    #[test]
    fn paths_that_leave_the_folder() {
        for good in ["a", "a/b.dll", "Mirror Data/x.y.z", "company/com.dll", "command/lpt"] {
            assert!(inside(good).is_ok(), "{good}");
        }
        for bad in ["", "/a", "../a", "a/../../b", "a//b", "a/", "C:/a", "a:b", "a\\..\\b", "\\\\x\\y", "a/.", "a. ", "nul", "a/COM1.txt", "a/con .x", "a\nb", "LPT¹"] {
            assert!(inside(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn versions() {
        assert!(newer("1.0.1955", "1.0.999") && newer("1.1.0", "1.0.1955") && !newer("1.0.1955", "1.0.1955"));
        assert!(newer("1.0.1", "") && !newer("x", "1.0.0") && numbers("1.0") == None && numbers("1.0.0.1") == None && numbers("1.0.+1") == None);
    }
}
