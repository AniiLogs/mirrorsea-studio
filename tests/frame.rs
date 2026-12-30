//! The studio inside aLogs' window (src/frame.rs): the launcher as aLogs runs it, a window in place of aLogs', and the
//! stand-in for the app. Everything is on a Windows desktop of its own: nothing shows, and nothing takes the keyboard
//! from whoever works on this PC. Needs `--features trial`.
#![cfg(all(windows, feature = "trial"))]

mod common;
use common::*;
use mirrorsea::frame::{self, Place, Tell};
use mirrorsea::{win, windowed};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::StationsAndDesktops::CreateDesktopW;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Runs one of the tests below (they are ignored by themselves) on a desktop of its own.
fn elsewhere(test: &str) {
    // one at a time: a launcher finds every running copy of the app
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    unsafe {
        let name = format!("mirrorsea-{test}-{}", std::process::id());
        let desktop = CreateDesktopW(wide(&name).as_ptr(), null(), null(), 0, GENERIC_ALL, null());
        assert!(!desktop.is_null());
        let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp").join(format!("{name}.txt"));
        fs::create_dir_all(out.parent().unwrap()).unwrap();
        let mut at = wide(&format!("winsta0\\{name}"));
        let mut start: STARTUPINFOW = std::mem::zeroed();
        (start.cb, start.lpDesktop) = (size_of::<STARTUPINFOW>() as u32, at.as_mut_ptr());
        let me = std::env::current_exe().unwrap();
        let mut line = wide(&format!("cmd /c \"\"{}\" --ignored --exact {test} --nocapture > \"{}\" 2>&1\"", me.display(), out.display()));
        let mut p: PROCESS_INFORMATION = std::mem::zeroed();
        assert!(CreateProcessW(null(), line.as_mut_ptr(), null(), null(), 0, CREATE_NO_WINDOW, null(), null(), &start, &mut p) != 0);
        let done = WaitForSingleObject(p.hProcess, 90_000) == WAIT_OBJECT_0;
        let mut code = 1;
        GetExitCodeProcess(p.hProcess, &mut code);
        let said = fs::read_to_string(&out).unwrap_or_default();
        let _ = fs::remove_file(out);
        assert!(done && code == 0 && said.contains("1 passed"), "{said}");
        println!("{said}");
    }
}

#[test]
fn inside() {
    elsewhere("on_a_desktop_inside");
}
#[test]
fn not_inside() {
    elsewhere("on_a_desktop_not_inside");
}

#[test]
fn other_ends() {
    elsewhere("on_a_desktop_other_ends");
}

/// A window in place of aLogs', on a thread of its own that says how long it was held up.
struct Alogs {
    dir: Folder,
    data: PathBuf,
    window: HWND,
    launcher: Option<Child>,
    /// aLogs' process: the window is this test's, so for its end the launcher is told another one
    number: u32,
}

const PAGE: [i32; 2] = [372, 96];

unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

fn window() -> HWND {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let name = wide("aLogs stand-in");
        let mut c: WNDCLASSW = std::mem::zeroed();
        c.lpfnWndProc = Some(plain);
        (c.hInstance, c.lpszClassName) = (GetModuleHandleW(null()), name.as_ptr());
        RegisterClassW(&c);
        let h = CreateWindowExW(0, name.as_ptr(), name.as_ptr(), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 60, 50, 1200, 800, null_mut(), null_mut(), c.hInstance, null());
        tx.send(h as isize).unwrap();
        let mut m = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&m);
        }
    });
    rx.recv().unwrap() as HWND
}

fn rect(h: HWND) -> [i32; 4] {
    unsafe {
        let mut r = std::mem::zeroed::<RECT>();
        GetWindowRect(h, &mut r);
        [r.left, r.top, r.right, r.bottom]
    }
}

fn until(what: &str, ok: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !ok() {
        if start.elapsed() > Duration::from_secs(15) {
            let logs = fs::read_dir("target/tmp").unwrap().flatten().filter_map(|d| fs::read_to_string(d.path().join("plugin-data/mirrorsea/launcher.log")).ok()).collect::<String>();
            panic!("{what}: {logs}");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    start.elapsed()
}

impl Alogs {
    /// With a copy of the player's own (`own`) that has these files beside it.
    fn new(name: &str, beside: &[(&str, &str)]) -> Alogs {
        unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        let dir = Folder::new(name);
        let (app, plugin, data) = (dir.0.join("plugin-data/mirrorsea/app"), dir.0.join("plugin"), dir.0.join("plugin-data/mirrorsea"));
        fs::create_dir_all(&app).unwrap();
        fs::create_dir_all(&plugin).unwrap();
        let exe = Path::new(env!("CARGO_BIN_EXE_mirrorsea-launcher"));
        fs::copy(exe.with_file_name("examples").join("stand_in.exe"), app.join("MirrorseaStudio.exe")).unwrap();
        fs::write(app.join("version.json"), r#"{"version": "1.0.1", "build": 1}"#).unwrap();
        for (name, text) in beside {
            fs::write(app.join(name), text).unwrap();
        }
        win::set_number(windowed::KEY, windowed::MODE, Some(0)); // the player's: full screen
        fs::copy("app.json", plugin.join("app.json")).unwrap();
        fs::copy(exe, plugin.join("mirrorsea-launcher.exe")).unwrap();
        let mut a = Alogs { dir, data, window: window(), launcher: None, number: 0 };
        a.start();
        a
    }

    fn start(&mut self) {
        let mut c = Command::new(self.dir.0.join("plugin/mirrorsea-launcher.exe"));
        c.arg("--parent").arg(std::process::id().to_string()).arg("--data").arg(&self.data);
        c.env("LOCALAPPDATA", self.dir.0.join("local")).env("TRIAL_SETUP_FOLDER", self.dir.0.join("own"));
        self.launcher = Some(c.spawn().unwrap());
    }

    fn command(&mut self, body: Value) {
        self.number += 1;
        let hosted = self.data.join("hosted");
        fs::create_dir_all(&hosted).unwrap();
        fs::write(hosted.join("x.tmp"), body.to_string()).unwrap();
        fs::rename(hosted.join("x.tmp"), hosted.join(format!("cmd-{:04}.json", self.number))).unwrap();
    }

    fn quit(&mut self) {
        self.command(json!({"command": "quit"}));
        self.launcher.take().unwrap().wait().unwrap();
    }

    /// What the page says: its corner when it measured it, and its size as aLogs lays it out.
    fn page(&mut self, shown: bool, measured: bool) {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetClientRect(self.window, &mut r) };
        let dpi = f64::from(unsafe { GetDpiForWindow(self.window) }) / 96.0;
        let mouse = PAGE.map(|v| (f64::from(v) + 90.0) / dpi);
        let size = [r.right - PAGE[0] - 42, r.bottom - PAGE[1]];
        let place = Place { shown, mouse: measured.then_some(mouse), on_page: [90.0, 90.0], window: [f64::from(r.right) / dpi, f64::from(r.bottom) / dpi], size, top: 60, scale: dpi };
        let mut body = serde_json::to_value(place).unwrap();
        body["command"] = "place".into();
        self.command(body);
    }

    fn says(&self) -> Value {
        fs::read_to_string(self.data.join("hosted/status.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
    }

    fn until(&self, what: &str, ok: impl Fn(&Value) -> bool) -> Value {
        let start = Instant::now();
        loop {
            let s = self.says();
            if ok(&s) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(15), "{what}: {s}\n{}", self.log());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn log(&self) -> String {
        fs::read_to_string(self.data.join("launcher.log")).unwrap_or_default()
    }

    /// What the app was started with, once its window is there.
    fn started(&self) -> String {
        let file = self.data.join("studio/started.txt");
        until("started", || file.exists());
        fs::read_to_string(file).unwrap()
    }

    /// Where the studio belongs on the screen.
    fn right(&self) -> [i32; 4] {
        unsafe {
            let (mut r, mut p) = (std::mem::zeroed::<RECT>(), POINT { x: 0, y: 0 });
            GetClientRect(self.window, &mut r);
            ClientToScreen(self.window, &mut p);
            [p.x + PAGE[0], p.y + PAGE[1] + 60, p.x + r.right - 42, p.y + r.bottom]
        }
    }

    fn frame_resized(&self) {
        let start = Instant::now();
        while rect(frame_window()) != self.right() {
            let (is, app) = (rect(frame_window()), rect(app_window()));
            assert!(start.elapsed() < Duration::from_secs(5), "frame {is:?}, should {:?}, app {app:?}, seen {}: {}\n{}", self.right(), seen(), self.says(), self.log());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Does something to aLogs' window, on its own thread as aLogs does: it must not be held up.
    fn does(&self, what: &str, f: impl FnOnce(HWND)) {
        let start = Instant::now();
        f(self.window); // (another thread's window: this waits until its thread has done it)
        let mut n = 0;
        let ok = unsafe { SendMessageTimeoutW(self.window, WM_NULL, 0, 0, SMTO_NORMAL, 3000, &mut n) };
        assert!(ok != 0 && start.elapsed() < Duration::from_millis(400), "{what}: aLogs was held up for {:?}", start.elapsed());
    }
}

impl Drop for Alogs {
    fn drop(&mut self) {
        let _ = fs::create_dir_all(self.data.join("studio/hosted"));
        let _ = fs::write(self.data.join("studio/hosted/cmd-0.json"), "{}");
        if let Some(mut l) = self.launcher.take() {
            let _ = l.kill();
            let _ = l.wait();
        }
        let exe = self.data.join("app/MirrorseaStudio.exe");
        for _ in 0..100 {
            if win::find_studio(&exe).is_none_or(|r| !r.here) && frame::state().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        win::set_number(windowed::KEY, windowed::MODE, None);
    }
}

fn mode() -> Option<u32> {
    win::number(windowed::KEY, windowed::MODE)
}

/// The frame, and the app's window in it.
fn frame_window() -> HWND {
    unsafe { FindWindowW(wide("AniiLogsMirrorseaFrameTrial").as_ptr(), null()) }
}
fn app_window() -> HWND {
    unsafe { GetWindow(frame_window(), GW_CHILD) }
}
fn seen() -> bool {
    unsafe { IsWindowVisible(frame_window()) != 0 }
}

#[test]
#[ignore = "run by `inside`, on a desktop of its own"]
fn on_a_desktop_inside() {
    let mut a = Alogs::new("frame", &[("close-after.txt", "300")]);
    a.until("up", |s| s["studio"]["found"] == true);
    // aLogs' page is measured by the click on Open
    a.command(json!({"command": "open"}));
    a.page(true, true);
    a.until("inside", |s| s["inside"] == "inside" && s["studio"]["running"] == true);
    let fits = |a: &Alogs| seen() && rect(frame_window()) == a.right() && rect(app_window()) == a.right();
    until("in its place", || fits(&a));
    let above = |a: &Alogs| unsafe { GetWindow(a.window, GW_HWNDPREV) } == frame_window();
    assert!(above(&a), "right above aLogs");
    assert!(a.started().contains("-parentHWND"));

    let hang = |a: &Alogs, ms: u32| {
        fs::write(a.data.join("studio/hang.txt"), ms.to_string()).unwrap();
        until("hangs", || !a.data.join("studio/hang.txt").exists());
        mirrorsea::log(&a.data, &format!("HANG {ms}"));
    };
    for hangs in [false, true] {
        let hang = |a: &Alogs| if hangs { hang(a, 1200) };
        // what aLogs' window does, and what the studio's must do; it catches up when the app answers again
        hang(&a);
        a.does("move", |h| unsafe { SetWindowPos(h, null_mut(), 110, 90, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE); });
        until("moved along", || fits(&a));
        hang(&a);
        a.does("resize", |h| unsafe { SetWindowPos(h, null_mut(), 0, 0, 1300, 700, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); });
        a.frame_resized();
        a.page(true, false);
        until("resized along", || fits(&a));
        hang(&a);
        a.does("to the front", |h| unsafe { SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE); });
        until("above", || above(&a));
        hang(&a);
        a.does("minimise", |h| unsafe { ShowWindow(h, SW_MINIMIZE); });
        { let d = until("gone with it", || !seen()); assert!(d < Duration::from_millis(700), "{d:?} {}", a.log()); }
        a.does("restore", |h| unsafe { ShowWindow(h, SW_RESTORE); });
        until("back with it", || fits(&a) && above(&a));
        hang(&a);
        a.does("to the tray", |h| unsafe { ShowWindow(h, SW_HIDE); });
        { let d = until("gone with it", || !seen()); assert!(d < Duration::from_millis(700), "{d:?} {}", a.log()); }
        a.does("from the tray", |h| unsafe { ShowWindow(h, SW_SHOW); });
        until("back with it", || fits(&a) && above(&a));
        // another page of aLogs, and back
        hang(&a);
        a.page(false, false);
        assert!(until("hidden", || !seen()) < Duration::from_millis(700));
        a.page(true, false);
        until("shown again", || fits(&a));
        a.does("resize back", |h| unsafe { SetWindowPos(h, null_mut(), 0, 0, 1200, 800, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); });
        a.page(true, true);
        until("resized back", || fits(&a));
    }

    // the player switches the studio to full screen: it doesn't fit, and the page hears it
    fs::write(a.data.join("studio/full.txt"), "").unwrap();
    a.until("full", |s| s["inside"] == "full");
    assert!(rect(frame_window()) == a.right(), "the frame stays in its place");
    a.command(json!({"command": "close"}));
    until("the frame is gone", || frame_window().is_null());
    assert_eq!(mode(), Some(0), "the player's choice");
    let _ = fs::remove_file(a.data.join("studio/saved.txt"));
    a.command(json!({"command": "open"}));
    a.until("inside again", |s| s["inside"] == "inside");
    a.page(true, true);
    until("in its place again", || fits(&a));

    // everything at once: it hangs, aLogs changes its size, and another page is opened. Hidden while it still hangs
    hang(&a, 3000);
    a.does("resize", |h| unsafe { SetWindowPos(h, null_mut(), 0, 0, 1300, 700, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE); });
    a.page(true, false);
    a.frame_resized();
    a.page(false, false);
    assert!(until("hidden", || !seen()) < Duration::from_millis(700));
    a.page(true, true);
    until("shown again", || fits(&a));

    // a click gives the studio the keyboard
    let keyboard = || unsafe {
        let mut g: GUITHREADINFO = std::mem::zeroed();
        g.cbSize = size_of::<GUITHREADINFO>() as u32;
        GetGUIThreadInfo(GetWindowThreadProcessId(app_window(), null_mut()), &mut g);
        g.hwndFocus
    };
    unsafe { PostMessageW(app_window(), WM_LBUTTONDOWN, 0, 0) };
    until("the keyboard", || keyboard() == app_window());

    // the page is left and the launcher stops a minute later: the studio stays, and a new launcher finds it
    a.page(false, false);
    until("hidden", || !seen());
    let pid = a.says()["studio"]["pid"].clone();
    a.quit();
    std::thread::sleep(Duration::from_millis(2600));
    a.start();
    let s = a.until("found again", |s| s["inside"] == "inside");
    assert_eq!(s["studio"]["pid"], pid);
    a.page(true, true);
    until("shown again", || fits(&a));
    a.command(json!({"command": "close"}));
    a.until("closed", |s| s["studio"]["running"] == false && s["inside"].is_null());
    assert!(fs::remove_file(a.data.join("studio/saved.txt")).is_ok(), "it saved");
    until("the frame is gone", || frame_window().is_null());
    assert_eq!(a.says()["problem"], Value::Null);
    assert_eq!(mode(), Some(0), "the player's window mode is put back");
    assert!(!a.data.join("window-mode.json").exists());

    // opened again; then the plug-in is switched off while its page is open: no place for it any more
    a.command(json!({"command": "open"}));
    a.until("inside again", |s| s["inside"] == "inside");
    a.page(true, true);
    until("in its place", || fits(&a));
    a.quit();
    until("hidden", || !seen());
    until("asked to close, and saved", || a.data.join("studio/saved.txt").exists());
    until("the frame is gone", || frame_window().is_null());
}

#[test]
#[ignore = "run by `not_inside`, on a desktop of its own"]
fn on_a_desktop_not_inside() {
    // it ends when it should show inside: then in a window of its own, and the page says so
    let mut a = Alogs::new("never", &[("never-inside.txt", "")]);
    a.command(json!({"command": "open"}));
    a.page(true, true);
    let s = a.until("in its own", |s| s["studio"]["running"] == true && s["problem"]["code"] == "inside_failed");
    assert_eq!(s["inside"], Value::Null);
    assert!(frame_window().is_null() && !a.started().contains("-parentHWND"));
    assert_eq!(mode(), Some(0), "in its own window as the player wants it");
    drop(a);
    // it doesn't care for the switch: left as it is
    let mut a = Alogs::new("own", &[("own-window.txt", "")]);
    a.command(json!({"command": "open"}));
    a.page(true, true);
    a.until("in its own", |s| s["studio"]["running"] == true && s["problem"]["code"] == "inside_failed" && s["inside"].is_null());
    assert!(!a.log().contains("started ") || !a.log().contains("(pid"), "not started once more: {}", a.log());
    drop(a);

    // aLogs ends hard, in the middle of a hang: the studio saves all the same. Then one that still asks something
    for slow in [500, 9000] {
        let mut a = Alogs::new("end", &[("close-after.txt", &slow.to_string())]);
        a.quit();
        // (a program that can be ended in place of aLogs, with a window: this test's own second process)
        let me = std::env::current_exe().unwrap();
        let mut other = Command::new(me).args(["--ignored", "--exact", "on_a_desktop_window", "--nocapture"]).stdout(std::process::Stdio::null()).spawn().unwrap();
        until("its window", || !win::main_window(other.id()).is_null());
        let order = frame::Order {
            alogs: other.id(),
            exe: a.data.join("app/MirrorseaStudio.exe"),
            args: vec!["--data".into(), a.data.join("studio").to_string_lossy().into_owned()],
            data: a.data.clone(),
            ours: true,
        };
        let mut f = Command::new(env!("CARGO_BIN_EXE_mirrorsea-launcher")).arg(frame::SWITCH).arg(serde_json::to_string(&order).unwrap()).spawn().unwrap();
        until("inside", || frame::state() == Some("inside"));
        frame::tell(&Tell::Place(Place { shown: true, mouse: Some([100.0, 50.0]), on_page: [0.0, 0.0], size: [600, 400], top: 40, scale: 1.0, ..Place::default() }));
        until("shown", seen);
        fs::write(a.data.join("studio/hang.txt"), "1000").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        other.kill().unwrap();
        other.wait().unwrap();
        if slow > 4000 {
            until("a window by itself", || unsafe { !frame_window().is_null() && seen() && GetWindowLongPtrW(frame_window(), GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION });
        }
        until("saved", || a.data.join("studio/saved.txt").exists());
        assert_eq!(f.wait().unwrap().code(), Some(0));
    }
}

#[test]
#[ignore = "run by `other_ends`, on a desktop of its own"]
fn on_a_desktop_other_ends() {
    let mut a = Alogs::new("ends", &[("close-after.txt", "300")]);
    let (exe, saved) = (a.data.join("app/MirrorseaStudio.exe"), a.data.join("studio/saved.txt"));
    let running = |exe: &Path| win::find_studio(exe).is_some_and(|r| r.here);
    let open = |a: &mut Alogs| {
        until("no frame", || frame_window().is_null());
        let _ = fs::remove_file(a.data.join("studio/saved.txt"));
        a.command(json!({"command": "open"}));
        a.page(true, true);
        a.until("inside", |s| s["inside"] == "inside");
        until("shown", seen);
    };

    // aLogs' installer ends the launcher with everything it started: the studio isn't among it, and saves
    open(&mut a);
    let mut launcher = a.launcher.take().unwrap();
    Command::new("taskkill").args(["/PID", &launcher.id().to_string(), "/T", "/F"]).output().unwrap();
    launcher.wait().unwrap();
    assert!(running(&exe) && !frame_window().is_null());
    until("saved", || saved.exists());

    // the plug-in is switched off on another page of aLogs: nothing would show the studio any more
    a.start();
    open(&mut a);
    a.page(false, false);
    until("hidden", || !seen());
    a.quit();
    std::thread::sleep(Duration::from_millis(5500));
    assert!(running(&exe), "still switched on");
    fs::create_dir_all(a.dir.0.join("meter")).unwrap();
    fs::write(a.dir.0.join("meter/settings.json"), r#"{"plugins": {"mirrorsea": {"enabled": false}}}"#).unwrap();
    until("saved", || saved.exists());
    fs::remove_file(a.dir.0.join("meter/settings.json")).unwrap();

    // it starts itself again, without the switch: a window of its own, and no frame that waits for it
    a.start();
    open(&mut a);
    fs::create_dir_all(a.data.join("studio/hosted")).unwrap();
    fs::write(a.data.join("studio/hosted/cmd-1.json"), "{}").unwrap();
    until("ended", || !running(&exe));
    let mut again = Command::new(&exe).arg("--data").arg(a.data.join("studio")).spawn().unwrap();
    until("no frame", || frame_window().is_null());
    let s = a.until("in its own", |s| s["studio"]["running"] == true && s["inside"].is_null());
    assert_eq!(s["problem"], Value::Null);
    a.command(json!({"command": "close"}));
    again.wait().unwrap();

    // closed while it still starts: not opened a second time
    until("no frame", || frame_window().is_null());
    let started = a.data.join("studio/started.txt");
    let _ = fs::remove_file(&started);
    fs::write(a.data.join("app/slow-start.txt"), "1500").unwrap();
    a.command(json!({"command": "open"}));
    a.until("starting", |s| s["inside"] == "starting" && s["studio"]["running"] == true);
    a.command(json!({"command": "close"}));
    until("the frame is gone", || started.exists() && !running(&exe) && frame_window().is_null());
    let _ = fs::remove_file(&started);
    std::thread::sleep(Duration::from_millis(2500));
    assert!(!started.exists() && !running(&exe));
    assert_eq!(a.says()["problem"], Value::Null);
}

#[test]
#[ignore = "only a window that can be ended"]
fn on_a_desktop_window() {
    window();
    std::thread::sleep(Duration::from_secs(60));
}
