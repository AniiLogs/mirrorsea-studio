//! Installing and updating the app: `<data>\download\<sha>.part`, checked, unpacked to `<data>\app.new`, each file
//! compared with app.json's list, the running app asked to close, then `app` -> `app.old` and `app.new` -> `app`.
//! Whatever goes wrong, the version that was there is there again. What the player made (`<data>\studio`) and copies the
//! player installed are never touched.

use crate::app_info::{AppInfo, FileInfo, STUDIO_EXE, inside};
use crate::places::read_version;
use crate::problem::{Problem, STOPPED, file_problem, problem};
use crate::{net, win};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const BUF: usize = 64 * 1024;
/// Free space asked for beyond the files themselves.
const SPARE: u64 = 50 << 20;

/// What it is doing now, for the page.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// "download", "check", "unpack", "close" (waiting for the app to close) or "swap"
    pub step: &'static str,
    pub done: u64,
    pub total: u64,
}

/// Between the install (its own thread) and the launcher.
#[derive(Default)]
pub struct Shared {
    progress: Mutex<Progress>,
    stop: AtomicBool,
    /// Held while the folders are renamed: never leave in between.
    swapping: Mutex<()>,
}

/// A panic while a lock was held says nothing about what it guards here.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Shared {
    pub fn progress(&self) -> Progress {
        *lock(&self.progress)
    }

    /// Asks it to stop: what is downloaded stays, so it can go on later.
    pub fn stop(&self) {
        self.stop.store(true, Relaxed);
    }

    /// Whether it was asked to stop: a connection that hangs notices it only after some seconds.
    pub fn stopping(&self) -> bool {
        self.stop.load(Relaxed)
    }

    /// Waits (at most `limit`) until no folder is being renamed, and keeps the next rename from starting.
    pub fn stop_between_renames(&self, limit: Duration) {
        self.stop();
        let start = Instant::now();
        while self.swapping.try_lock().is_err() && start.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn at(&self, step: &'static str, done: u64, total: u64) -> Result<(), Problem> {
        *lock(&self.progress) = Progress { step, done, total };
        if self.stop.load(Relaxed) { Err(problem(STOPPED, step)) } else { Ok(()) }
    }
}

pub struct Install<'a> {
    pub data: &'a Path,
    pub app: &'a AppInfo,
    pub shared: &'a Shared,
    /// Asks the app that runs from `<data>\app` to close (it saves first).
    pub ask_to_close: &'a dyn Fn(u32),
    /// How long a folder in use is tried again; a fifth of it is the pause before a broken download is tried again.
    pub patience: Duration,
    pub log: &'a dyn Fn(&str),
}

fn part_file(data: &Path, app: &AppInfo) -> PathBuf {
    data.join("download").join(format!("{}.part", &app.sha256[..16]))
}

/// How much of this version is downloaded already.
pub fn downloaded(data: &Path, app: &AppInfo) -> u64 {
    fs::metadata(part_file(data, app)).map(|m| m.len()).unwrap_or(0)
}

/// Lies in the data folder from just before `app` becomes `app.old` until the new version is checked in its place: with
/// it, `app.old` is the version that worked; without it, `app.old` is only left over.
const UNPROVEN: &str = "app.unproven";

/// After an install, and before anything else when one was interrupted: keeps the new version when it is whole, puts the
/// old one back when it isn't, and clears what is left over. `app.old` is only deleted when `app` is good.
pub fn settle(data: &Path, info: Option<&AppInfo>, patience: Duration) -> Result<(), Problem> {
    let (app, old, new, mark) = (data.join("app"), data.join("app.old"), data.join("app.new"), data.join(UNPROVEN));
    let whole = info.is_some_and(|i| wrong_files(&app, i) == 0 && read_version(&app.join(STUDIO_EXE)).version == i.version);
    if old.exists() && !(app.exists() && (whole || !mark.exists())) {
        // an antivirus program may hold a file for a moment
        let start = Instant::now();
        while let Err(p) = put_back(&app, &old, &new) {
            if start.elapsed() >= patience {
                return Err(p);
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    // the mark first: `app.old` must never lie there half deleted and count as the good one
    match fs::remove_file(&mark) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Ok(()),
        _ => {}
    }
    let _ = fs::remove_dir_all(&old);
    let _ = fs::remove_dir_all(&new);
    Ok(())
}

fn put_back(app: &Path, old: &Path, new: &Path) -> Result<(), Problem> {
    if app.exists() {
        remove(new)?;
        fs::rename(app, new).map_err(|e| busy("app", &e))?;
    }
    fs::rename(old, app).map_err(|e| busy("app.old", &e))
}

/// How many of the version's files are missing or have another size in `dir`.
pub fn wrong_files(dir: &Path, app: &AppInfo) -> usize {
    app.files.iter().filter(|(name, f)| !fs::metadata(dir.join(name)).is_ok_and(|m| m.is_file() && m.len() == f.size)).count()
}

impl Install<'_> {
    pub fn run(&self) -> Result<(), Problem> {
        let new = self.data.join("app.new");
        settle(self.data, Some(self.app), self.patience)?;
        self.room()?;
        let zip = self.fetch()?;
        remove(&new)?;
        let ready = unpack(&zip, &new, self.app, &|done, total| self.shared.at("unpack", done, total));
        let out = ready.and_then(|()| self.wait_until_closed()).and_then(|()| self.swap(&new));
        if let Err(p) = &out {
            let _ = fs::remove_dir_all(&new);
            // a checked zip that doesn't unpack never will
            if p.code == "bad_download" {
                let _ = fs::remove_file(&zip);
            }
            return out;
        }
        let _ = fs::remove_dir_all(self.data.join("download"));
        Ok(())
    }

    /// Room for the rest of the zip and for the unpacked files, beside the old version.
    fn room(&self) -> Result<(), Problem> {
        fs::create_dir_all(self.data.join("download")).map_err(|e| file_problem("download folder", &e))?;
        let need = self.app.size.saturating_sub(downloaded(self.data, self.app)) + self.app.unpacked() + SPARE;
        match win::free_space(self.data) {
            Some(free) if free < need => Err(problem("disk_full", format!("{} MB free, {} MB needed", free >> 20, need >> 20))),
            _ => Ok(()),
        }
    }

    /// The zip, whole and checked.
    fn fetch(&self) -> Result<PathBuf, Problem> {
        let part = part_file(self.data, self.app);
        // what is left of other versions
        for e in fs::read_dir(self.data.join("download")).into_iter().flatten().flatten() {
            if e.path() != part {
                let _ = fs::remove_file(e.path());
            }
        }
        // one that went on from an earlier try may have joined two different files: then once more from the start
        for from_start in [false, true] {
            if from_start {
                fs::remove_file(&part).map_err(|e| file_problem("download", &e))?;
            }
            let resumed = downloaded(self.data, self.app) > 0;
            self.download(&part)?;
            let sha = self.sha256(&part)?;
            if sha == self.app.sha256 {
                return Ok(part);
            }
            (self.log)(&format!("the download's sha256 is {sha}, not {}", self.app.sha256));
            if !resumed {
                break;
            }
        }
        let _ = fs::remove_file(&part);
        Err(problem("checksum", self.app.file.clone()))
    }

    fn download(&self, part: &Path) -> Result<(), Problem> {
        let total = self.app.size;
        let mut out = OpenOptions::new().create(true).write(true).truncate(false).open(part).map_err(|e| file_problem("download", &e))?;
        let restart = |out: &mut File| out.set_len(0).and_then(|()| out.rewind()).map_err(|e| file_problem("download", &e));
        let mut done = out.seek(io::SeekFrom::End(0)).map_err(|e| file_problem("download", &e))?;
        if done > total {
            restart(&mut out)?;
            done = 0;
        }
        let mut buf = vec![0u8; BUF];
        let mut failed = 0;
        while done < total {
            self.shared.at("download", done, total)?;
            let before = done;
            let tried = (|| {
                let mut answer = net::get(&self.app.url, done)?;
                if done > 0 && !answer.resumed {
                    restart(&mut out)?;
                    done = 0;
                }
                loop {
                    let n = answer.read(&mut buf)?;
                    if n == 0 {
                        return if done < total { Err(problem("offline", "the download ended early")) } else { Ok(()) };
                    }
                    if done + n as u64 > total {
                        return Err(problem("checksum", "more came than the file's size"));
                    }
                    out.write_all(&buf[..n]).map_err(|e| file_problem("download", &e))?;
                    done += n as u64;
                    self.shared.at("download", done, total)?;
                }
            })();
            let Err(p) = tried else { break };
            if p.code == "checksum" {
                restart(&mut out)?;
            }
            // a connection that breaks off goes on where it was, a few times
            failed = if done > before { 1 } else { failed + 1 };
            if p.code != "offline" || failed >= 3 {
                return Err(p);
            }
            (self.log)(&format!("download at {done} of {total}: {}; trying again", p.detail));
            for _ in 0..20 {
                self.shared.at("download", done, total)?;
                std::thread::sleep(self.patience / 100);
            }
        }
        out.sync_all().map_err(|e| file_problem("download", &e))
    }

    fn sha256(&self, path: &Path) -> Result<String, Problem> {
        let mut file = File::open(path).map_err(|e| file_problem("download", &e))?;
        let (mut hash, mut buf, mut done) = (Sha256::new(), vec![0u8; BUF], 0);
        loop {
            self.shared.at("check", done, self.app.size)?;
            let n = file.read(&mut buf).map_err(|e| file_problem("download", &e))?;
            if n == 0 {
                return Ok(hex(&hash.finalize()));
            }
            hash.update(&buf[..n]);
            done += n as u64;
        }
    }

    /// Asks the running app once, then waits as long as it takes: the player may still want to save something.
    fn wait_until_closed(&self) -> Result<(), Problem> {
        let exe = self.data.join("app").join(STUDIO_EXE);
        let mut asked = None;
        loop {
            self.shared.at("close", 0, 0)?;
            let Some(r) = win::find_studio(&exe).filter(|r| r.here) else { return Ok(()) };
            if asked != Some(r.pid) {
                (self.ask_to_close)(r.pid);
                asked = Some(r.pid);
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn swap(&self, new: &Path) -> Result<(), Problem> {
        let app = self.data.join("app");
        // files of a program that has just ended stay locked for a moment (antivirus programs look at them)
        let start = Instant::now();
        loop {
            let between = lock(&self.shared.swapping);
            let tried = self.shared.at("swap", 0, 0).and_then(|()| rename_both(self.data, new));
            drop(between);
            match tried {
                Ok(()) => break,
                Err(p) if p.code == STOPPED || start.elapsed() > self.patience => {
                    settle(self.data, None, self.patience)?;
                    return Err(p);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
            }
        }
        // an antivirus program may take a file away the moment it lies in its place
        std::thread::sleep(Duration::from_millis(300));
        let wrong = wrong_files(&app, self.app);
        let good = wrong == 0 && read_version(&app.join(STUDIO_EXE)).version == self.app.version;
        if !good {
            (self.log)(&format!("{wrong} files are gone after the swap: back to the old version"));
            if !self.data.join("app.old").exists() {
                let _ = fs::rename(&app, new); // a first install: back to none
            }
        }
        settle(self.data, Some(self.app), self.patience)?;
        if good { Ok(()) } else { Err(problem("blocked", format!("{wrong} files were taken away"))) }
    }
}

/// `app` -> `app.old`, `new` -> `app`; the first one undone when the second fails.
fn rename_both(data: &Path, new: &Path) -> Result<(), Problem> {
    let (app, old) = (data.join("app"), data.join("app.old"));
    if app.exists() {
        remove(&old)?;
        fs::write(data.join(UNPROVEN), "").map_err(|e| file_problem(UNPROVEN, &e))?;
        fs::rename(&app, &old).map_err(|e| busy("app", &e))?;
    }
    fs::rename(new, &app).map_err(|e| {
        let _ = fs::rename(&old, &app); // (not possible: the next try goes on from here, or `settle` puts it back)
        busy("app.new", &e)
    })
}

/// Windows says "access denied" when a folder can't be renamed because something in it is open.
fn busy(what: &str, e: &io::Error) -> Problem {
    let p = file_problem(what, e);
    if p.code == "no_access" { problem("in_use", p.detail) } else { p }
}

fn remove(dir: &Path) -> Result<(), Problem> {
    match fs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(busy(&dir.file_name().unwrap_or_default().to_string_lossy(), &e)),
        _ => Ok(()),
    }
}

/// Unpacks the zip to `dest` (which must not be there): exactly the files of app.json's list, each with its size and
/// sha256, and nothing outside `dest`.
pub fn unpack(zip: &Path, dest: &Path, app: &AppInfo, at: &dyn Fn(u64, u64) -> Result<(), Problem>) -> Result<(), Problem> {
    let bad = |why: String| problem("bad_download", why);
    let file = File::open(zip).map_err(|e| file_problem("download", &e))?;
    let mut archive = zip::ZipArchive::new(io::BufReader::new(file)).map_err(|e| bad(e.to_string()))?;
    // every name first: nothing is written when one of them is wrong
    let mut wanted = Vec::new();
    let mut names = std::collections::HashSet::new();
    for i in 0..archive.len() {
        let entry = archive.by_index_raw(i).map_err(|e| bad(e.to_string()))?;
        let name = entry.name().to_string();
        if entry.is_dir() {
            inside(name.trim_end_matches(['/', '\\'])).map_err(bad)?;
            continue;
        }
        inside(&name).map_err(bad)?;
        if entry.is_symlink() {
            return Err(bad(format!("{name:?} is a link")));
        }
        let info = app.files.get(&name).ok_or_else(|| bad(format!("{name:?} isn't in the list")))?;
        if !names.insert(name.clone()) {
            return Err(bad(format!("{name:?} twice")));
        }
        wanted.push((i, name, info));
    }
    if let Some(missing) = app.files.keys().find(|n| !names.contains(*n)) {
        return Err(bad(format!("{missing:?} is missing")));
    }
    let (total, mut done) = (app.unpacked(), 0);
    let mut buf = vec![0u8; BUF];
    fs::create_dir_all(dest).map_err(|e| file_problem("app.new", &e))?;
    for (i, name, info) in wanted {
        let path = dest.join(&name);
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|e| file_problem(&name, &e))?;
        }
        let mut entry = archive.by_index(i).map_err(|e| bad(format!("{name}: {e}")))?;
        let mut out = OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| file_problem(&name, &e))?;
        let (mut hash, mut size) = (Sha256::new(), 0);
        loop {
            at(done, total)?;
            let n = entry.read(&mut buf).map_err(|e| bad(format!("{name}: {e}")))?;
            if n == 0 {
                break;
            }
            size += n as u64;
            if size > info.size {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| file_problem(&name, &e))?;
            done += n as u64;
        }
        let FileInfo { size: wants, sha256 } = info;
        if size != *wants || hex(&hash.finalize()) != *sha256 {
            return Err(bad(format!("{name} isn't the file in the list")));
        }
        // on the drive for good before it counts as whole: after a power cut only its size would be right
        out.sync_all().map_err(|e| file_problem(&name, &e))?;
    }
    // written whole, and gone or cut again: that is an antivirus program
    match wrong_files(dest, app) {
        0 => Ok(()),
        n => Err(problem("blocked", format!("{n} files were taken away while unpacking"))),
    }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn sha256(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
