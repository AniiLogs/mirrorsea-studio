//! Mirrorsea Studio's launcher in aLogs. aLogs starts it while the plug-in's page is open, as
//! `mirrorsea-launcher.exe --parent <aLogs' process id> --data <the plug-in's data folder>`. It does what the maker's
//! launcher does (launcher/main.go: the same commands, status file, places and switches), and installs and updates the
//! app from the maker's releases (install.rs), only when the player presses the button.
//!
//! The app shows inside aLogs' window (frame.rs), or in a window of its own when the player wants that or it can't be
//! shown inside.
//!
//! It never ends the app: it asks it to close. The app stays open when this program stops, unless the settings say
//! otherwise.
#![cfg_attr(not(test), windows_subsystem = "windows")]

use mirrorsea::app_info::{AppInfo, RELEASES};
use mirrorsea::frame::{self, Order, Tell};
use mirrorsea::install::{self, Install, Shared};
use mirrorsea::places::{self, Place, Settings};
use mirrorsea::problem::{Problem, STOPPED, code_of, problem};
use mirrorsea::{ask_to_close, log, now_ms, read_json, status, win, windowed, write_whole};
use serde_json::{Value, json};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, NORMAL_PRIORITY_CLASS};

const VERSION: &str = env!("PLUGIN_VERSION");

struct Launcher {
    data: PathBuf,
    plugin: PathBuf,
    alogs: Option<u32>,
    app: Result<Arc<AppInfo>, Problem>,
    /// The app this program opened.
    opened: Option<Place>,
    /// The program that shows it inside aLogs (this one, as `--frame`), when this launcher started it.
    frame: Option<win::Other>,
    /// Where the page says the studio belongs, and whether the frame knows it.
    page: frame::Place,
    told: bool,
    /// It was asked to close (an update does, too): nothing is opened in its place.
    closed: Arc<AtomicBool>,
    in_job: bool,
    installing: Option<(Arc<Shared>, JoinHandle<Result<(), Problem>>)>,
    damaged: bool,
    last: String,
    problem: Option<Problem>,
}

/// `--start <program> <folder> <arguments…>`: starts it and ends, with its number, or Windows' error below zero.
const START: &str = "--start";

fn start_and_go(mut args: impl Iterator<Item = std::ffi::OsString>) -> i32 {
    let (Some(exe), Some(dir)) = (args.next(), args.next()) else { return -87 };
    let mut c = Command::new(exe);
    c.args(args).current_dir(dir).creation_flags(CREATE_NEW_PROCESS_GROUP | NORMAL_PRIORITY_CLASS);
    match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() {
        Ok(child) => child.id() as i32,
        Err(e) => -e.raw_os_error().unwrap_or(1),
    }
}

fn main() {
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_deref() == Some(START.as_ref()) {
        std::process::exit(start_and_go(args));
    }
    if first.as_deref() == Some(frame::SWITCH.as_ref()) {
        let Some(order) = args.next().and_then(|a| serde_json::from_str::<Order>(a.to_str()?).ok()) else { return };
        let data = order.data.clone();
        let code = frame::run(order);
        log(&data, &format!("the frame inside aLogs ended ({code})"));
        std::process::exit(code);
    }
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
    let mut it = Launcher { data, plugin, alogs, problem: app.as_ref().err().cloned(), app, opened: None, frame: None, page: frame::Place::default(), told: true, closed: Arc::default(), in_job: false, installing: None, damaged: false, last: String::new() };
    if frame::state().is_none() && win::find_studio(&it.studio().0.exe).is_none() {
        windowed::put_back(&it.data); // the PC went off while the studio was inside aLogs
    }
    if it.studio().1 {
        it.problem = None; // nothing to install, so it doesn't matter yet that this version can't
    }
    it.look_for_damage();
    if it.settings().open_on_start {
        it.open();
    }

    // commands at once; the status twice a second (each one looks through the running programs)
    let mut wrote: Option<Instant> = None;
    let mut light = None;
    loop {
        let (some, quit) = it.commands(&hosted);
        it.finish_install();
        it.watch_frame();
        if quit || parent.as_ref().is_some_and(win::Parent::gone) {
            break;
        }
        if some || wrote.is_none_or(|t| t.elapsed() >= Duration::from_millis(500)) {
            wrote = Some(Instant::now());
            let status = it.status();
            let _ = write_whole(&hosted.join("status.json"), status.to_string().as_bytes());
            // the light in aLogs' sidebar follows the program named here, also when this one has stopped: so it stays
            let pid = status["studio"]["pid"].as_u64().unwrap_or(0) as u32;
            if light != Some(pid) {
                let exe = win::image_path(pid).unwrap_or_default();
                if write_whole(&hosted.join("app.json"), json!({"pid": pid, "exe": exe.to_string_lossy()}).to_string().as_bytes()).is_ok() {
                    light = Some(pid);
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50)); // the studio follows the page
    }

    // aLogs ends a plug-in that takes more than 3 s, and every program it started with it: so go at once. A download goes
    // on where it was the next time; only two renames that belong together are waited for
    if let Some((shared, _)) = &it.installing {
        shared.stop_between_renames(Duration::from_secs(2));
    }
    if it.settings().close_on_leave {
        it.close_opened();
    }
    if it.page.shown {
        let _ = frame::tell(&Tell::Gone);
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
        let (mut some, mut quit) = (false, false);
        for f in files {
            let command: Value = read_json(&f).unwrap_or_default();
            let _ = fs::remove_file(&f);
            let name = command["command"].as_str().unwrap_or("");
            if name == "place" {
                // many while a window is dragged: no line in the log, no new status
                if let Ok(page) = serde_json::from_value(command) {
                    (self.page, self.told) = (page, false);
                }
                continue;
            }
            some = true;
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
        match frame::state() {
            Some("closing") => {} // a new one waits until it is gone
            Some("alone") => {
                let _ = frame::tell(&Tell::Front);
                return;
            }
            None if self.frame_ended() => {}
            _ => return, // the page shows it
        }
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
        let settings = self.settings();
        let args = places::studio_args(&place, &settings, &self.data, self.alogs);
        self.closed.store(false, Relaxed);
        if let (false, Some(alogs)) = (settings.own_window, self.alogs) {
            let order = Order { alogs, exe: place.exe.clone(), args: args.clone(), data: self.data.clone(), ours: place.ours };
            let me = std::env::current_exe().unwrap_or_default();
            let started = self.start(&me, &[frame::SWITCH.into(), serde_json::to_string(&order).unwrap_or_default()], &self.plugin.clone());
            if let Some(child) = started.ok().and_then(win::Other::open) {
                self.log(&format!("starting {} inside aLogs {args:?}", place.exe.display()));
                (self.frame, self.told, self.opened) = (Some(child), false, Some(place));
                self.last = "opened Mirrorsea Studio inside aLogs".into();
                self.problem = None;
                return;
            }
        }
        self.open_alone(place, args);
    }

    /// Starts a program that nothing ends together with this one: its number. aLogs (after 3 s) and its installer end a
    /// plug-in with every program it started, which would end the app before it can save. So a second copy of this program
    /// starts it and is gone at once: Windows then doesn't count it as ours any more. Out of aLogs' job too, if it has one,
    /// and with its own priority: Windows would hand on the lower one aLogs may give this program.
    fn start(&mut self, exe: &Path, args: &[String], dir: &Path) -> std::io::Result<u32> {
        let me = std::env::current_exe()?;
        let start = |flags: u32| {
            let mut c = Command::new(&me);
            c.arg(START).arg(exe).arg(dir).args(args).creation_flags(flags | NORMAL_PRIORITY_CLASS);
            c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()
        };
        let mut between = start(CREATE_BREAKAWAY_FROM_JOB).or_else(|e| {
            let child = start(0).map_err(|_| e)?;
            self.in_job = true;
            Ok::<_, std::io::Error>(child)
        })?;
        match between.wait()?.code().unwrap_or(-1) {
            code if code < 0 => Err(std::io::Error::from_raw_os_error(-code)),
            pid => Ok(pid as u32),
        }
    }

    /// No frame, or it has just ended (its window goes a moment before its program does).
    fn frame_ended(&self) -> bool {
        let Some(frame) = &self.frame else { return true };
        let start = Instant::now();
        while frame.ended().is_none() {
            if start.elapsed() > Duration::from_millis(300) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        true
    }

    /// In a window of its own.
    fn open_alone(&mut self, place: Place, args: Vec<String>) {
        windowed::put_back(&self.data);
        match self.start(&place.exe, &args, place.exe.parent().unwrap_or(Path::new("."))) {
            Ok(pid) => {
                self.log(&format!("started {} {args:?} (pid {pid})", place.exe.display()));
                self.opened = Some(place);
                self.last = "opened Mirrorsea Studio".into();
                self.problem = None;
            }
            Err(e) => {
                let blocked = e.raw_os_error().and_then(code_of) == Some("blocked");
                self.failed(problem(if blocked { "start_blocked" } else { "start_failed" }, e.to_string()));
            }
        }
    }

    /// A new frame hears where the page is; and when the app didn't show inside, it opens in a window of its own.
    fn watch_frame(&mut self) {
        // (also one an earlier launcher started; and again until it heard)
        if !self.told {
            self.told = frame::tell(&Tell::Place(self.page)) || self.frame.is_none() && frame::state().is_none();
        }
        let Some(code) = self.frame.as_ref().and_then(win::Other::ended) else { return };
        self.frame = None;
        if self.closed.load(Relaxed) || !matches!(code, frame::NOT_STARTED | frame::NEVER_INSIDE | frame::OWN_WINDOW) {
            return;
        }
        if code != frame::OWN_WINDOW {
            let Some(place) = self.opened.clone() else { return };
            let args = places::studio_args(&place, &self.settings(), &self.data, self.alogs);
            self.open_alone(place, args);
        }
        if self.problem.is_none() {
            self.failed(problem("inside_failed", format!("frame {code}")));
        }
    }

    /// Closes the app that lies where this program would open it; any other copy is left alone.
    fn close(&mut self) {
        let place = self.studio().0;
        self.closed.store(true, Relaxed);
        if frame::state().is_some() {
            // it knows which copy it holds, and its window
            let _ = frame::tell(&Tell::Close);
            self.last = "asked Mirrorsea Studio to close".into();
            return;
        }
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
        let Some(place) = &self.opened else { return };
        if frame::state().is_some() {
            let _ = frame::tell(&Tell::Close);
        } else if let Some(r) = win::find_studio(&place.exe).filter(|r| r.here) {
            ask_to_close(&self.data, r.pid, place.ours);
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
        let (data, theirs, closed) = (self.data.clone(), shared.clone(), self.closed.clone());
        let thread = std::thread::spawn(move || {
            let (say, ask) = (|line: &str| log(&data, line), |pid| {
                closed.store(true, Relaxed);
                ask_to_close(&data, pid, true);
            });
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
                "ours": running.is_some_and(|r| r.here && self.opened.as_ref().is_some_and(|p| p.exe == place.exe)),
            },
            // inside aLogs: "starting", "inside", "hangs", "closing", "full"; "alone" or null in a window of its own, or not running
            "inside": frame::state().or(self.frame.as_ref().map(|_| "starting")),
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
