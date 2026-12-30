//! Where the app may be, and how it is started: the same order and the same switches as the maker's launcher
//! (launcher/places.go).

use crate::app_info::STUDIO_EXE;
use crate::read_json;
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The plug-in's settings.json, as page/settings.html saves it.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub studio_path: String,
    pub open_on_start: bool,
    pub close_on_leave: bool,
    pub close_with_alogs: bool,
    /// Not inside aLogs' window (frame.rs), as the maker's launcher opens it.
    pub own_window: bool,
}

/// A folder that may hold the app. Ours: one of the two that belong to aLogs. An app there is told to keep everything it
/// writes in this plug-in's data folder; one the player installed keeps its own places.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// "settings", "data", "plugin", "setup" or "installed"
    pub name: &'static str,
    pub exe: PathBuf,
    pub ours: bool,
}

pub fn same_or_inside(p: &Path, dir: &Path) -> bool {
    let parts = |p: &Path| p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect::<Vec<_>>();
    parts(p).starts_with(&parts(dir))
}

/// The same file, also when one path goes through a link to its folder (programs moved to another drive): Windows names a
/// running program by its real folder.
pub fn same_path(a: &Path, b: &Path) -> bool {
    same_or_inside(a, b) && same_or_inside(b, a) || matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

/// In the order they are tried: the folder from the settings, `<data>\app`, `<plug-in>\app`, the folder the player told
/// the maker's installer, and that installer's usual one.
pub fn places(s: &Settings, data: &Path, plugin: &Path, setup: Option<&Path>, local: Option<&Path>) -> Vec<Place> {
    let (data_app, plugin_app) = (data.join("app"), plugin.join("app"));
    let mut out = Vec::new();
    let set = s.studio_path.trim().trim_matches('"');
    if !set.is_empty() {
        let mut exe = PathBuf::from(set);
        if !exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) {
            exe = exe.join(STUDIO_EXE);
        }
        let ours = same_or_inside(&exe, &data_app) || same_or_inside(&exe, &plugin_app);
        out.push(Place { name: "settings", exe, ours });
    }
    out.push(Place { name: "data", exe: data_app.join(STUDIO_EXE), ours: true });
    out.push(Place { name: "plugin", exe: plugin_app.join(STUDIO_EXE), ours: true });
    if let Some(dir) = setup {
        out.push(Place { name: "setup", exe: dir.join(STUDIO_EXE), ours: false });
    }
    if let Some(dir) = local {
        out.push(Place { name: "installed", exe: dir.join("Programs").join("Mirrorsea Studio").join(STUDIO_EXE), ours: false });
    }
    out
}

/// The first place that holds the app; when none does, the first of the list and false.
pub fn pick(list: Vec<Place>, exists: impl Fn(&Path) -> bool) -> (Place, bool) {
    let at = list.iter().position(|p| exists(&p.exe));
    (list[at.unwrap_or(0)].clone(), at.is_some())
}

/// Where the app writes when it is ours: what the player made is there, and no install or update ever touches it.
pub fn studio_data(data: &Path) -> PathBuf {
    data.join("studio")
}

/// The app's switches: `--data` where it writes, `--parent` close when that process is gone, `--launcher` aLogs doesn't
/// start it itself. `-logFile` is Unity's own: without it Player.log goes to AppData\LocalLow.
pub fn studio_args(p: &Place, s: &Settings, data: &Path, alogs: Option<u32>) -> Vec<String> {
    let mut a = vec!["--launcher".to_string()];
    if p.ours {
        let dir = studio_data(data);
        let text = |p: PathBuf| p.to_string_lossy().into_owned();
        a.extend(["--data".into(), text(dir.clone()), "-logFile".into(), text(dir.join("player.log"))]);
    }
    if let (true, Some(pid)) = (s.close_with_alogs, alogs) {
        a.extend(["--parent".into(), pid.to_string()]);
    }
    a
}

/// version.json beside the app's exe.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Version {
    pub version: String,
    pub build: u64,
}

pub fn read_version(exe: &Path) -> Version {
    exe.parent().and_then(|d| read_json(&d.join("version.json"))).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(path: &str) -> Settings {
        Settings { studio_path: path.into(), ..Settings::default() }
    }

    fn list(path: &str, setup: Option<&str>) -> Vec<Place> {
        places(&set(path), Path::new(r"C:\x\data"), Path::new(r"C:\x\plug"), setup.map(Path::new), Some(Path::new(r"C:\x\local")))
    }

    /// The maker's own test of the order (launcher/places_test.go), on Windows' paths.
    #[test]
    fn order() {
        let l = list(r#" "D:\my\studio" "#, Some(r"D:\Games"));
        let want = [
            ("settings", r"D:\my\studio\MirrorseaStudio.exe", false),
            ("data", r"C:\x\data\app\MirrorseaStudio.exe", true),
            ("plugin", r"C:\x\plug\app\MirrorseaStudio.exe", true),
            ("setup", r"D:\Games\MirrorseaStudio.exe", false),
            ("installed", r"C:\x\local\Programs\Mirrorsea Studio\MirrorseaStudio.exe", false),
        ]
        .map(|(name, exe, ours)| Place { name, exe: exe.into(), ours });
        assert_eq!(l, want);
        for w in &want {
            assert_eq!(pick(l.clone(), |p| p == w.exe), (w.clone(), true));
        }
        assert_eq!(pick(l.clone(), |_| false), (want[0].clone(), false));
        assert_eq!(list("", None).iter().map(|p| p.name).collect::<Vec<_>>(), ["data", "plugin", "installed"]);
        assert!(list(r"c:\X\Data/app/", None)[0].ours, "a settings folder inside aLogs belongs to it");
        assert!(!list(r"C:\x\data\application", None)[0].ours);
        assert_eq!(list(r"D:\other\Mirror.EXE", None)[0].exe, Path::new(r"D:\other\Mirror.EXE"));
    }

    #[test]
    fn switches() {
        let (data, exe) = (Path::new(r"C:\d"), PathBuf::from("e"));
        let ours = Place { name: "data", exe: exe.clone(), ours: true };
        let own = Place { name: "installed", exe, ours: false };
        let with = Settings { close_with_alogs: true, ..Settings::default() };
        let all = ["--launcher", "--data", r"C:\d\studio", "-logFile", r"C:\d\studio\player.log", "--parent", "77"];
        assert_eq!(studio_args(&ours, &Settings::default(), data, Some(77)), all[..5]);
        assert_eq!(studio_args(&ours, &with, data, Some(77)), all);
        assert_eq!(studio_args(&own, &Settings::default(), data, Some(77)), ["--launcher"]);
        assert_eq!(studio_args(&own, &with, data, Some(77)), ["--launcher", "--parent", "77"]);
        assert_eq!(studio_args(&own, &with, data, None), ["--launcher"]);
    }
}
