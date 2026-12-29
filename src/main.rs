//! Mirrorsea Studio's launcher in aLogs. aLogs starts it while the plug-in's page is open, as
//! `mirrorsea-launcher.exe --parent <aLogs' process id> --data <the plug-in's data folder>`. It does what the maker's
//! launcher does (launcher/main.go: the same commands, status file, places and switches), and installs and updates the
//! app from the maker's releases (install.rs), only when the player presses the button.
//!
//! It never ends the app: it asks it to close. The app stays open when this program stops, unless the settings say
//! otherwise.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use mirrorsea::app_info::{AppInfo, RELEASES};
use mirrorsea::install::{self, Install, Shared};
use mirrorsea::places::{self, Place, Settings};
use mirrorsea::problem::{Problem, STOPPED, code_of, problem};
use mirrorsea::{now_ms, read_json, status, win, write_whole};
use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, NORMAL_PRIORITY_CLASS};

const VERSION: &str = env!("PLUGIN_VERSION");

struct Launcher {
    data: PathBuf,
    plugin: PathBuf,
    alogs: Option<u32>,
    app: Result<Arc<AppInfo>, Problem>,
    /// The app this program opened, and where it lies.
    opened: Option<(u32, Place)>,
    in_job: bool,
    installing: Option<(Arc<Shared>, JoinHandle<Result<(), Problem>>)>,
    damaged: bool,
    last: String,
    problem: Option<Problem>,
}

fn log(data: &Path, line: &str) {
    if let Ok(mut f) = fs::OpenOptions::new().create(true).append(true).open(data.join("launcher.log")) {
        let _ = writeln!(f, "{} {line}", now_ms() / 1000);
    }
}

fn main() {
    let (mut alogs, mut data) = (None, std::env::var_os("ALOGS_PLUGIN_DATA").map(PathBuf::from));
    let mut args = std::env::args_os().skip(1);
    while let Some(a) = args.next() {
        match a.to_str() {
            Some("--parent") => alogs = args.next().and_then(|p| p.to_str()?.parse().ok()),
            Some("--data") => data = args.next().map(PathBuf::from),
            _ => {}
        }
    }
    let Some(data) = data.or_else(|| Some(Path::new(&std::env::var_os("LOCALAPPDATA")?).join(r"aLogs\plugin-data\mirrorsea"))) else { return };
    let plugin = std::env::current_exe().ok().and_then(|e| Some(e.parent()?.to_path_buf())).unwrap_or_default();
    let hosted = data.join("hosted");
    let _ = fs::create_dir_all(&hosted);
    if fs::metadata(data.join("launcher.log")).is_ok_and(|m| m.len() > 512 * 1024) {
        let _ = fs::rename(data.join("launcher.log"), data.join("launcher.old.log"));
    }
    log(&data, &format!("launcher {VERSION} started"));

    let parent = match alogs.map(win::Parent::watch) {
        Some(Err(())) => return log(&data, "aLogs is gone already"),
        Some(Ok(p)) => p,
        None => None,
    };
    let app = AppInfo::load(&plugin.join("app.json")).map(Arc::new);
    if let Err(p) = install::settle(&data, app.as_deref().ok(), Duration::from_secs(1)) {
        log(&data, &format!("the old version isn't back yet: {}: {}", p.code, p.detail)); // the next install or start tries again
    }
    let mut it = Launcher { data, plugin, alogs, problem: app.as_ref().err().cloned(), app, opened: None, in_job: false, installing: None, damaged: false, last: String::new() };
    if it.studio().1 {
        it.problem = None; // nothing to install, so it doesn't matter yet that this version can't
    }
    it.look_for_damage();
    if it.settings().open_on_start {
        it.open();
    }

    // commands at once; the status twice a second (each one looks through the running programs)
    let mut wrote: Option<Instant> = None;
    loop {
        let (some, quit) = it.commands(&hosted);
        it.finish_install();
        if quit || parent.as_ref().is_some_and(win::Parent::gone) {
            break;
        }
        if some || wrote.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            wrote = Some(Instant::now());
            let _ = write_whole(&hosted.join("status.json"), it.status().to_string().as_bytes());
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    // aLogs ends a plug-in that takes more than 3 s, and every program it started with it: so go at once. A download goes
    // on where it was the next time; only two renames that belong together are waited for
    if let Some((shared, _)) = &it.installing {
        shared.stop_between_renames(Duration::from_secs(2));
    }
    if it.settings().close_on_leave {
        it.close_opened();
    }
    let _ = fs::remove_file(hosted.join("status.json"));
    log(&it.data, "launcher stopped");
}

impl Launcher {
    fn log(&self, line: &str) {
        log(&self.data, line);
    }

    fn settings(&self) -> Settings {
        read_json(&self.data.join("settings.json")).unwrap_or_default()
    }

    /// The app this launcher opens, and whether it is there.
    fn studio(&self) -> (Place, bool) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        let list = places::places(&self.settings(), &self.data, &self.plugin, win::setup_folder().as_deref(), local.as_deref());
        places::pick(list, |p| p.is_file())
    }

    /// Picks up what the page and aLogs asked for: whether there was anything, and whether to quit.
    fn commands(&mut self, hosted: &Path) -> (bool, bool) {
        let mut files: Vec<PathBuf> = fs::read_dir(hosted).into_iter().flatten().flatten().map(|e| e.path()).collect();
        files.retain(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("cmd-") && n.ends_with(".json")));
        files.sort();
        let (some, mut quit) = (!files.is_empty(), false);
        for f in files {
            let command: Value = read_json(&f).unwrap_or_default();
            let _ = fs::remove_file(&f);
            let name = command["command"].as_str().unwrap_or("");
            self.log(&format!("command: {name}"));
            match name {
                "open" => self.open(),
                "close" => self.close(),
                "install" => self.install(command["beside"] == true),
                "stop" => {
                    if let Some((shared, _)) = &self.installing {
                        shared.stop();
                    }
                }
                "maker" => win::open_web(RELEASES.trim_end_matches("/download/")),
                "quit" => quit = true,
                _ => {} // a newer page may send more than this program knows
            }
        }
        (some, quit)
    }

    fn failed(&mut self, p: Problem) {
        self.log(&format!("{}: {}", p.code, p.detail));
        self.problem = Some(p);
    }

    fn open(&mut self) {
        let (place, found) = self.studio();
        if let Some(r) = win::find_studio(&place.exe) {
            win::focus(r.pid);
            self.last = "brought Mirrorsea Studio to the front".into();
            self.problem = None;
            return;
        }
        if !found {
            return self.failed(problem("not_found", place.exe.to_string_lossy()));
        }
        if let Some((shared, _)) = &self.installing {
            // its folder is about to be replaced: the old one must not start now
            if place.ours && matches!(shared.progress().step, "close" | "swap") {
                return;
            }
        }
        self.look_for_damage();
        if self.damaged {
            return self.failed(problem("damaged", place.exe.parent().unwrap_or(&place.exe).to_string_lossy()));
        }
        if place.ours {
            let studio = places::studio_data(&self.data);
            let _ = fs::create_dir_all(&studio); // Unity opens its log there before the app itself runs
            // a "close" the last run never picked up would close this one
            for f in fs::read_dir(studio.join("hosted")).into_iter().flatten().flatten() {
                if f.file_name().to_string_lossy().starts_with("cmd-") {
                    let _ = fs::remove_file(f.path());
                }
            }
        }
        let args = places::studio_args(&place, &self.settings(), &self.data, self.alogs);
        // its own priority: Windows would hand on the lower one aLogs may give this program. And out of aLogs' job, if it
        // has one, so the app stays open when this program stops
        let start = |flags: u32| {
            let mut c = Command::new(&place.exe);
            c.args(&args).current_dir(place.exe.parent().unwrap_or(Path::new("."))).creation_flags(flags | CREATE_NEW_PROCESS_GROUP | NORMAL_PRIORITY_CLASS);
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        };
        let started = start(CREATE_BREAKAWAY_FROM_JOB).or_else(|e| {
            let child = start(0).map_err(|_| e)?;
            self.in_job = true;
            Ok::<_, std::io::Error>(child)
        });
        match started {
            Ok(child) => {
                self.log(&format!("started {} {args:?} (pid {})", place.exe.display(), child.id()));
                self.opened = Some((child.id(), place));
                self.last = "opened Mirrorsea Studio".into();
                self.problem = None;
            }
            Err(e) => {
                let blocked = e.raw_os_error().and_then(code_of) == Some("blocked");
                self.failed(problem(if blocked { "start_blocked" } else { "start_failed" }, e.to_string()));
            }
        }
    }

    /// Closes the app that lies where this program would open it; any other copy is left alone.
    fn close(&mut self) {
        let place = self.studio().0;
        match win::find_studio(&place.exe).filter(|r| r.here) {
            Some(r) => {
                ask_to_close(&self.data, r.pid, place.ours);
                self.last = "asked Mirrorsea Studio to close".into();
            }
            None => self.last = "Mirrorsea Studio was not open".into(),
        }
    }

    /// Closes the app only when this program opened it (also after it started itself again: another number, the same place).
    fn close_opened(&self) {
        if let Some((_, place)) = &self.opened {
            if let Some(r) = win::find_studio(&place.exe).filter(|r| r.here) {
                ask_to_close(&self.data, r.pid, place.ours);
            }
        }
    }

    fn install(&mut self, beside: bool) {
        if self.installing.is_some() {
            return;
        }
        let app = match &self.app {
            Ok(app) => app.clone(),
            Err(p) => return self.failed(p.clone()),
        };
        let (place, found) = self.studio();
        if !status::may_install(&place, found, beside) {
            return self.log("not installed: the player has a copy of their own");
        }
        self.problem = None;
        let shared = Arc::new(Shared::default());
        let (data, theirs) = (self.data.clone(), shared.clone());
        let thread = std::thread::spawn(move || {
            let (say, ask) = (|line: &str| log(&data, line), |pid| ask_to_close(&data, pid, true));
            Install { data: &data, app: &app, shared: &theirs, ask_to_close: &ask, patience: Duration::from_secs(10), log: &say }.run()
        });
        self.installing = Some((shared, thread));
    }

    fn finish_install(&mut self) {
        if !self.installing.as_ref().is_some_and(|(_, t)| t.is_finished()) {
            return;
        }
        let Some((_, thread)) = self.installing.take() else { return };
        match thread.join() {
            Ok(Ok(())) => {
                self.last = "installed Mirrorsea Studio".into();
                self.problem = None; // of an "open" while it was under way
                self.log("installed");
            }
            Ok(Err(p)) if p.code == STOPPED => self.log(&format!("install stopped ({})", p.detail)),
            Ok(Err(p)) => self.failed(p),
            Err(_) => self.failed(problem("disk", "the install ended unexpectedly")),
        }
        self.look_for_damage();
    }

    /// Whether files of the version app.json names are missing where aLogs installed it.
    fn look_for_damage(&mut self) {
        let (place, found) = self.studio();
        self.damaged = found
            && place.ours
            && self.app.as_ref().is_ok_and(|app| {
                places::read_version(&place.exe).version == app.version && place.exe.parent().is_some_and(|dir| install::wrong_files(dir, app) > 0)
            });
    }

    fn status(&self) -> Value {
        let (place, found) = self.studio();
        let running = win::find_studio(&place.exe);
        let version = places::read_version(&place.exe);
        let app = self.app.as_ref().ok();
        json!({
            "time": now_ms(),
            "launcher": VERSION,
            // as the maker's launcher writes it
            "studio": {
                "path": place.exe.to_string_lossy(),
                "place": place.name,
                "version": version.version,
                "build": version.build,
                "found": found,
                "running": running.is_some(),
                "pid": running.map_or(0, |r| r.pid),
                "ours": running.is_some_and(|r| self.opened.as_ref().is_some_and(|(pid, _)| *pid == r.pid)),
            },
            "last": self.last,
            "error": self.problem.as_ref().map_or(String::new(), |p| format!("{}: {}", p.code, p.detail)),
            "in_job": self.in_job,
            // the version this plug-in installs, what the page can offer, and an install under way
            "app": app.map(|a| json!({"version": a.version, "size": a.size, "unpacked": a.unpacked(), "downloaded": install::downloaded(&self.data, a)})),
            "offer": app.and_then(|a| status::offer(&place, found, &version, self.damaged, a)),
            "job": self.installing.as_ref().map(|(shared, _)| {
                let p = shared.progress();
                json!({"step": p.step, "done": p.done, "total": p.total, "stopping": shared.stopping()})
            }),
            "problem": self.problem.as_ref().map(|p| json!({"code": p.code, "detail": p.detail})),
            "data": self.data.to_string_lossy(),
        })
    }
}

/// Lets the app save and close by itself: one that lies with aLogs picks up a command file in its data folder, any other
/// gets what a click on the X of its window sends.
fn ask_to_close(data: &Path, pid: u32, ours: bool) {
    log(data, &format!("asked the app to close (pid {pid})"));
    if ours {
        let dir = places::studio_data(data).join("hosted");
        let _ = fs::create_dir_all(&dir);
        if write_whole(&dir.join(format!("cmd-{}.json", now_ms())), br#"{"command": "quit", "from": "launcher"}"#).is_ok() {
            return;
        }
    }
    win::close_windows(pid);
}
