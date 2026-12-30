//! The launcher itself, run the way aLogs runs it, with a stand-in for the app. Needs `--features trial`.
#![cfg(all(windows, feature = "trial"))]

mod common;
use common::*;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// One at a time: each test starts and closes programs called MirrorseaStudio.exe.
static ONE: Mutex<()> = Mutex::new(());

fn stand_in() -> Vec<u8> {
    fs::read(Path::new(env!("CARGO_BIN_EXE_mirrorsea-launcher")).with_file_name("examples").join("stand_in.exe")).expect("cargo test builds examples")
}

struct Alogs {
    data: PathBuf,
    child: Child,
    number: u32,
}

impl Alogs {
    /// Starts the launcher with `app` as its app.json; `parent` as aLogs' process.
    fn start(dir: &Path, r: &Release, parent: u32) -> Alogs {
        let (plugin, data) = (dir.join("plugin"), dir.join("data"));
        fs::create_dir_all(&plugin).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(plugin.join("app.json"), serde_json::to_string(&r.app).unwrap()).unwrap();
        // (inside aLogs: tests/frame.rs)
        if !data.join("settings.json").exists() {
            fs::write(data.join("settings.json"), r#"{"own_window": true}"#).unwrap();
        }
        fs::copy(env!("CARGO_BIN_EXE_mirrorsea-launcher"), plugin.join("mirrorsea-launcher.exe")).unwrap();
        let mut c = Command::new(plugin.join("mirrorsea-launcher.exe"));
        c.arg("--parent").arg(parent.to_string()).arg("--data").arg(&data).env("LOCALAPPDATA", dir.join("local")).env("TRIAL_SETUP_FOLDER", dir.join("own"));
        Alogs { data, child: c.spawn().unwrap(), number: 0 }
    }

    fn command(&mut self, body: Value) {
        self.number += 1;
        let hosted = self.data.join("hosted");
        fs::write(hosted.join("x.tmp"), body.to_string()).unwrap();
        fs::rename(hosted.join("x.tmp"), hosted.join(format!("cmd-{}.json", self.number))).unwrap();
    }

    fn status(&self) -> Option<Value> {
        serde_json::from_str(&fs::read_to_string(self.data.join("hosted/status.json")).ok()?).ok()
    }

    /// Waits until the status says so, at most 20 s.
    fn until(&self, what: &str, says: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let s = self.status();
            if let Some(s) = s.as_ref().filter(|s| says(s)) {
                return s.clone();
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{what}: {s:?}\n{}", fs::read_to_string(self.data.join("launcher.log")).unwrap_or_default());
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn quit(&mut self) -> Duration {
        self.command(json!({"command": "quit"}));
        let start = Instant::now();
        self.child.wait().unwrap();
        start.elapsed()
    }
}

impl Drop for Alogs {
    fn drop(&mut self) {
        if std::thread::panicking() {
            // a stand-in left open would make the other tests fail too
            for place in [self.data.join("studio/hosted"), self.data.with_file_name("own")] {
                let _ = fs::create_dir_all(&place);
                let _ = fs::write(place.join("cmd-0.json"), "{}");
            }
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn running(s: &Value) -> bool {
    s["studio"]["running"] == true
}

/// What the stand-in was started with, once its window is there.
fn started(dir: &Path) -> String {
    let start = Instant::now();
    loop {
        if let Ok(args) = fs::read_to_string(dir.join("started.txt")) {
            return args;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "the stand-in didn't start");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn ended(pid: u32) {
    let start = Instant::now();
    while let Ok(Some(p)) = mirrorsea::win::Parent::watch(pid) {
        if p.gone() {
            break;
        }
        assert!(start.elapsed() < Duration::from_secs(5), "{pid} still runs");
        std::thread::sleep(Duration::from_millis(30));
    }
}

#[test]
fn install_open_update_while_open_close() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("e2e");
    let exe = stand_in();
    // it takes a second to save when it is asked to close
    let old = Release::new("1.0.1", &exe, &[("close-after.txt", b"1000")], 300_000);
    let mut a = Alogs::start(&dir.0, &old, std::process::id());
    let s = a.until("offered", |s| s["offer"] == "install");
    assert_eq!((&s["studio"]["found"], &s["app"]["version"], &s["app"]["size"]), (&json!(false), &json!("1.0.1"), &json!(old.app.size)));
    a.command(json!({"command": "open"}));
    a.until("nothing to open", |s| s["problem"]["code"] == "not_found");
    a.command(json!({"command": "install"}));
    let s = a.until("installed", |s| s["studio"]["found"] == true && s["job"].is_null());
    assert_eq!((&s["offer"], &s["problem"], &s["studio"]["place"], &s["studio"]["version"]), (&Value::Null, &Value::Null, &json!("data"), &json!("1.0.1")));
    a.command(json!({"command": "open"}));
    let first = a.until("open", running)["studio"]["pid"].as_u64().unwrap() as u32;
    let args = started(&a.data.join("studio"));
    assert_eq!(args.lines().take(2).collect::<Vec<_>>(), ["--launcher", "--data"]);
    assert!(!args.contains("--parent"));

    // aLogs puts in a new version of the plug-in: the app stays open meanwhile
    assert!(a.quit() < Duration::from_secs(2));
    let new = Release::new("1.0.2", &exe, &[], 300_000);
    let mut a = Alogs::start(&dir.0, &new, std::process::id());
    let s = a.until("update offered", |s| s["offer"] == "update");
    assert!(running(&s) && s["studio"]["pid"] == first);
    a.command(json!({"command": "install"}));
    a.until("waits for it to close", |s| s["job"]["step"] == "close");
    let s = a.until("updated", |s| s["studio"]["version"] == "1.0.2" && s["job"].is_null());
    assert_eq!((&s["offer"], &s["problem"], running(&s)), (&Value::Null, &Value::Null, false));
    assert_eq!(fs::read_to_string(a.data.join("studio/saved.txt")).unwrap(), "saved", "it saved before it closed");
    ended(first);

    // files taken away by something: said, and put back
    fs::remove_file(a.data.join("app/MirrorseaStudio_Data/level0")).unwrap();
    a.command(json!({"command": "open"}));
    a.until("damaged", |s| s["problem"]["code"] == "damaged" && s["offer"] == "repair");
    new.way(Way::Slow(200_000));
    a.command(json!({"command": "install"}));
    a.until("loading", |s| s["job"]["step"] == "download");
    a.command(json!({"command": "open"})); // too early: said, and forgotten once it is repaired
    a.until("still damaged", |s| s["problem"]["code"] == "damaged" && !s["job"].is_null());
    let s = a.until("repaired", |s| s["offer"].is_null() && s["job"].is_null());
    assert_eq!(s["problem"], Value::Null);
    a.command(json!({"command": "open"}));
    a.until("open again", running);
    a.command(json!({"command": "close"}));
    a.until("closed", |s| !running(s));
}

/// The player installed the app themselves: used as it is, closed by its window, and no second copy without asking.
#[test]
fn a_copy_of_the_players_own() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("own");
    let own = dir.0.join("own");
    fs::create_dir_all(&own).unwrap();
    fs::write(own.join("MirrorseaStudio.exe"), stand_in()).unwrap();
    fs::write(own.join("version.json"), r#"{"version": "1.0.1", "build": 1}"#).unwrap();
    let r = Release::new("1.0.2", &stand_in(), &[], 1000);
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    let s = a.until("found", |s| s["studio"]["found"] == true);
    assert_eq!((&s["studio"]["place"], &s["offer"]), (&json!("setup"), &json!("own_update")));
    a.command(json!({"command": "install"}));
    a.command(json!({"command": "open"}));
    let pid = a.until("open", running)["studio"]["pid"].as_u64().unwrap() as u32;
    started(&own);
    assert!(!a.data.join("app").exists() && r.asked.load(std::sync::atomic::Ordering::Relaxed) == 0);
    a.command(json!({"command": "close"}));
    a.until("closed", |s| !running(s));
    ended(pid);
    assert!(own.join("saved.txt").exists() && !a.data.join("studio").exists());
    a.command(json!({"command": "install", "beside": true}));
    let s = a.until("beside", |s| s["studio"]["place"] == "data" && s["job"].is_null());
    assert_eq!(s["offer"], Value::Null);
    assert!(own.join("MirrorseaStudio.exe").exists());
}

/// A plug-in whose app.json isn't complete can't install, and says so; a copy of the player's own opens all the same.
#[test]
fn an_own_copy_opens_though_nothing_can_be_installed() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("incomplete");
    let mut r = Release::new("1.0.2", &stand_in(), &[], 1000);
    r.app.files.clear();
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    a.until("said", |s| s["problem"]["code"] == "app_info" && s["studio"]["found"] == false);
    a.quit();
    drop(a);
    // reached through a link to its folder, as when somebody moved it to another drive: Windows names the running
    // program by the real folder. (mklink takes a / for a switch)
    let (own, real) = (dir.0.join("own"), dir.0.join("moved"));
    fs::create_dir_all(&real).unwrap();
    assert!(std::process::Command::new("cmd.exe").args(["/c", "mklink", "/J"]).args([&own, &real].map(|p| p.components().collect::<std::path::PathBuf>())).output().unwrap().status.success());
    fs::write(own.join("MirrorseaStudio.exe"), stand_in()).unwrap();
    fs::write(own.join("version.json"), r#"{"version": "1.0.1", "build": 1}"#).unwrap();
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    let s = a.until("found", |s| s["studio"]["found"] == true);
    assert_eq!((&s["problem"], &s["offer"], &s["studio"]["version"]), (&Value::Null, &Value::Null, &json!("1.0.1")));
    a.command(json!({"command": "open"}));
    let pid = a.until("open", running)["studio"]["pid"].as_u64().unwrap() as u32;
    started(&own);
    // the light in aLogs' sidebar: which program it follows, also after the launcher has stopped
    let light = |a: &Alogs, pid: u32, exe: &Path| {
        let start = Instant::now();
        let read = || serde_json::from_str::<Value>(&fs::read_to_string(a.data.join("hosted/app.json")).unwrap_or_default()).unwrap_or_default();
        while read()["pid"] != pid {
            assert!(start.elapsed() < Duration::from_secs(5), "{pid}: {}", read());
            std::thread::sleep(Duration::from_millis(30));
        }
        assert!(mirrorsea::places::same_path(Path::new(read()["exe"].as_str().unwrap()), exe), "{}", read());
    };
    light(&a, pid, &own.join("MirrorseaStudio.exe"));
    a.quit();
    light(&a, pid, &own.join("MirrorseaStudio.exe"));
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    a.until("still open", running);
    a.command(json!({"command": "close"}));
    a.until("closed", |s| !running(s));
    ended(pid);
    light(&a, 0, Path::new(""));
}

/// aLogs goes, or stops the plug-in in the middle of a download: the launcher is gone at once, the app stays open (unless
/// the settings say otherwise), and the download goes on the next time.
#[test]
fn stopping() {
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let dir = Folder::new("stopping");
    let r = Release::new("1.0.1", &stand_in(), &[], 400_000);
    r.way(Way::Slow(200_000));
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    a.until("up", |_| true);
    a.command(json!({"command": "install"}));
    a.until("loading", |s| s["job"]["step"] == "download" && s["job"]["done"].as_u64() > Some(50_000));
    assert!(a.quit() < Duration::from_secs(1));
    assert!(!a.data.join("hosted/status.json").exists());

    r.way(Way::Fine);
    let mut alogs = Command::new("cmd").args(["/c", "pause"]).stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).spawn().unwrap();
    let mut a = Alogs::start(&dir.0, &r, alogs.id());
    let s = a.until("a part is there", |s| s["app"]["downloaded"].as_u64() > Some(50_000));
    assert_eq!((&s["offer"], &s["job"]), (&json!("install"), &Value::Null), "it goes on only when the player says so");
    a.command(json!({"command": "install"}));
    a.until("installed", |s| s["studio"]["found"] == true && s["job"].is_null());
    a.command(json!({"command": "open"}));
    let pid = a.until("open", running)["studio"]["pid"].as_u64().unwrap() as u32;
    alogs.kill().unwrap();
    alogs.wait().unwrap();
    assert!(a.child.wait().unwrap().success());

    // the app is still there; with the setting on, it is asked to close when the launcher stops
    fs::write(dir.0.join("data/settings.json"), "\u{feff}{\"close_on_leave\": true, \"own_window\": true}").unwrap();
    let mut a = Alogs::start(&dir.0, &r, std::process::id());
    assert_eq!(a.until("still open", running)["studio"]["pid"], pid);
    a.command(json!({"command": "close"}));
    a.until("closed", |s| !running(s));
    a.command(json!({"command": "open"}));
    let pid = a.until("open", running)["studio"]["pid"].as_u64().unwrap() as u32;
    a.quit();
    ended(pid);
}
