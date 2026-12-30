//! Mirrorsea Studio inside aLogs' window: a borderless window of our own that lies exactly over the plug-in's page, with
//! the app's window in it (`-parentHWND`, a switch every Unity program has).
//!
//! The app must never hang on aLogs' own window: Windows then lets one wait for the other, so an app that hangs would
//! freeze aLogs, and closing aLogs would destroy the app's window before it can save. Here it hangs on ours. This program
//! (`mirrorsea-launcher.exe --frame <Order>`) stays as long as the app runs, also when the launcher stops, and has two
//! threads: one owns the window and may have to wait for the app; the other follows aLogs' window and never waits for
//! anybody (it only asks Windows, and posts).
//!
//! When aLogs ends, the app is asked to close and saves. Does it still have a question for the player after that, the
//! frame becomes an ordinary window, so it can be answered.

use crate::{ask_to_close, read_json, win, windowed};
use serde::{Deserialize, Serialize};
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::{ClientToScreen, CreateSolidBrush};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::{CREATE_NEW_PROCESS_GROUP, NORMAL_PRIORITY_CLASS};
use windows_sys::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetActiveWindow, SetFocus};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const SWITCH: &str = "--frame";

/// How it ended, when the app never showed inside (the launcher then opens it in a window of its own).
pub const NOT_STARTED: i32 = 3;
pub const NEVER_INSIDE: i32 = 4;
/// It runs, but opened a window of its own all the same.
pub const OWN_WINDOW: i32 = 5;

/// What the launcher starts it with.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Order {
    /// aLogs' process
    pub alogs: u32,
    pub exe: PathBuf,
    pub args: Vec<String>,
    /// The plug-in's data folder, and whether the app is the one aLogs installed: how it is asked to close.
    pub data: PathBuf,
    pub ours: bool,
}

/// What the launcher tells it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tell {
    Place(Place),
    /// To the front, when it is an ordinary window by now.
    Front,
    /// The launcher stops while the plug-in's page is open: the plug-in was switched off, or is being updated.
    Gone,
    Close,
}

/// Where the plug-in's page lies, in pixels of the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Place {
    /// The page is open and shows the studio.
    pub shown: bool,
    /// The mouse, when the page has just seen it: in aLogs' window as Windows counts (without its scaling, and without
    /// aLogs' own zoom), and in the page. The two together say where the page lies.
    pub mouse: Option<[f64; 2]>,
    pub on_page: [f64; 2],
    /// How large aLogs' window was then, counted as the mouse is. (It may have another size by now.)
    pub window: [f64; 2],
    pub size: [i32; 2],
    /// The bar above the studio, when it shows.
    pub top: i32,
    /// Windows' scaling times aLogs' zoom: how many pixels one of the page's units has.
    pub scale: f64,
}

/// Where the studio belongs in aLogs' window: how far from its left, top, right and bottom edge. So it stays right while
/// the player drags aLogs larger, before the page says anything.
type Edges = [i32; 4];

/// The new edges for what the page says, in a window whose inside is `now` large and has Windows' scaling `dpi` (96:
/// none). `was`: the last ones, and the page's scale then.
pub fn edges(place: &Place, now: [i32; 2], dpi: u32, was: Option<(Edges, f64)>) -> Option<Edges> {
    let [w, h] = place.size;
    if w <= 0 || h <= place.top || !(0.1..=20.0).contains(&place.scale) {
        return was.map(|(e, _)| e);
    }
    let then = place.window.map(|v| (v * f64::from(dpi) / 96.0).round() as i32);
    let inside = if then.iter().all(|v| *v > 0) && (0..2).any(|i| (then[i] - now[i]).abs() > 2) { then } else { now };
    // not measured again: the page keeps its distance to the left and to the bottom (aLogs' layout), in its own units
    let kept = was.map(|(e, scale)| {
        let same = |v: i32| (f64::from(v) * place.scale / scale).round() as i32;
        [same(e[0]), inside[1] - same(e[3]) - h]
    });
    let seen = place.mouse.map(|m| [0, 1].map(|i| (m[i] * f64::from(dpi) / 96.0 - place.on_page[i]).round() as i32));
    // as high as the window: the page has everything right of the sidebar ("full_page"), so no mouse has to say where
    let full = ((inside[1] - h).abs() <= 3).then(|| [inside[0] - w, 0]);
    let [x, y] = match (seen, kept.or(full)) {
        // (whole units, so a few pixels up and down are the same place)
        (Some(s), Some(k)) if (0..2).all(|i| (s[i] - k[i]).abs() <= 3) => k,
        (Some(s), _) => s,
        (None, k) => k?,
    };
    // (aLogs gives the page everything to its window's right and lower edge: no sliver of it in between)
    let flush = |v: i32| if v.abs() <= 3 { 0 } else { v };
    Some([x, flush(y) + place.top, flush(inside[0] - x - w), flush(inside[1] - y - h)])
}

/// Left, top, width, height in the window's inside; `None` when nothing is left of it.
pub fn area(e: &Edges, inside: [i32; 2]) -> Option<[i32; 4]> {
    let (left, top) = (e[0].max(0), e[1].max(0));
    let (w, h) = (inside[0] - e[2].max(0) - left, inside[1] - e[3].max(0) - top);
    (w > 0 && h > 0).then_some([left, top, w, h])
}

// ---------------------------------------------------------------- the launcher's side

// (tests have names of their own: a studio the player has open meanwhile never hears them)
const EAR: &str = if cfg!(feature = "trial") { "AniiLogsMirrorseaEarTrial" } else { "AniiLogsMirrorseaEar" };
const FRAME_CLASS: &str = if cfg!(feature = "trial") { "AniiLogsMirrorseaFrameTrial" } else { "AniiLogsMirrorseaFrame" };
const ASK: u32 = WM_APP + 1;

fn ear() -> HWND {
    unsafe { FindWindowExW(HWND_MESSAGE, null_mut(), win::wide(EAR).as_ptr(), null()) }
}

fn send(msg: u32, l: LPARAM) -> Option<usize> {
    let mut answer = 0;
    let h = ear();
    let ok = !h.is_null() && unsafe { SendMessageTimeoutW(h, msg, 0, l, SMTO_ABORTIFHUNG, 200, &mut answer) } != 0;
    ok.then_some(answer)
}

/// Tells the frame, if there is one: whether it heard.
pub fn tell(what: &Tell) -> bool {
    let text = serde_json::to_vec(what).unwrap_or_default();
    let data = COPYDATASTRUCT { dwData: std::process::id() as usize, cbData: text.len() as u32, lpData: text.as_ptr() as *mut _ };
    send(WM_COPYDATA, &raw const data as LPARAM) == Some(1)
}

/// What the page shows: "starting", "inside", "hangs", "closing"; "full": it was switched to full screen and doesn't fit; "alone": the frame is an ordinary window by now. `None`
/// without a frame.
pub fn state() -> Option<&'static str> {
    match send(ASK, 0)? {
        1 => Some("starting"),
        2 => Some("inside"),
        3 => Some("hangs"),
        4 => Some("closing"),
        5 => Some("alone"),
        6 => Some("full"),
        _ => None,
    }
}

// ---------------------------------------------------------------- the frame's window

const ALONE: u32 = WM_APP + 2;
const FIT: u32 = WM_APP + 3;
const HIDE: u32 = WM_APP + 4;
const LAY: u32 = WM_APP + 5;
const FRONT: u32 = WM_APP + 6;
const FOCUS: u32 = WM_APP + 7;
/// For LAY: behind which window, left, top, width, height, and SetWindowPos' flags.
static LIES: Mutex<(isize, [i32; 4], u32)> = Mutex::new((0, [0; 4], 0));
static EAR_WINDOW: AtomicIsize = AtomicIsize::new(0);
static FRAME: AtomicIsize = AtomicIsize::new(0);
static CODE: AtomicI32 = AtomicI32::new(0);

fn frame() -> HWND {
    FRAME.load(Relaxed) as HWND
}

/// The app's window in ours.
fn child() -> HWND {
    unsafe { GetWindow(frame(), GW_CHILD) }
}

unsafe extern "system" fn on_frame(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            // The app's window is a child of this one, so this thread and the app's share their input. What another thread
            // asks of either "asynchronously" waits in that one line: behind something the app hasn't done yet, hiding
            // would wait as long as the app hangs. So this thread moves and hides its window itself, and the other one,
            // which shares nothing, asks the app to fill it.
            WM_SIZE => {
                PostMessageW(EAR_WINDOW.load(Relaxed) as HWND, FIT, 0, 0);
            }
            HIDE => {
                ShowWindow(h, SW_HIDE);
                return 0;
            }
            LAY => {
                let (after, [x, y, cx, cy], flags) = *LIES.lock().unwrap_or_else(|e| e.into_inner());
                SetWindowPos(h, after as HWND, x, y, cx, cy, flags);
                return 0;
            }
            FRONT => {
                ShowWindow(h, if IsIconic(h) != 0 { SW_RESTORE } else { SW_SHOW });
                SetForegroundWindow(h);
                return 0;
            }
            // Windows shuts down. It asks only windows of the first level, and the app has none
            WM_QUERYENDSESSION => {
                close();
                let start = Instant::now();
                while running().is_some() && start.elapsed() < Duration::from_millis(4500) {
                    // (what the app's window tells this one while it closes must be answered)
                    let mut m: MSG = std::mem::zeroed();
                    PeekMessageW(&mut m, null_mut(), 0, 0, PM_NOREMOVE | PM_QS_SENDMESSAGE);
                    std::thread::sleep(Duration::from_millis(20));
                }
                return 1;
            }
            // the keyboard goes on to the app, and it hears that it is in front, as a window of its own would. (Not at once:
            // this waits for the app, and Windows gives this window the keyboard when aLogs is minimised. So the other
            // thread asks first whether the app answers)
            WM_SETFOCUS if !child().is_null() => {
                PostMessageW(EAR_WINDOW.load(Relaxed) as HWND, FOCUS, 0, 0);
                return 0;
            }
            FOCUS => {
                if GetActiveWindow() == h {
                    SetFocus(child());
                }
                return 0;
            }
            WM_ACTIVATE if !child().is_null() => {
                PostMessageW(child(), WM_ACTIVATE, w & 0xffff, 0);
            }
            WM_CLOSE => {
                close();
                return 0;
            }
            ALONE => {
                let title = win::wide("Mirrorsea Studio");
                SetWindowTextW(h, title.as_ptr());
                SetWindowLongPtrW(h, GWL_EXSTYLE, WS_EX_APPWINDOW as isize);
                SetWindowLongPtrW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN) as isize);
                SetWindowPos(h, HWND_TOP, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW);
                return 0;
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => {}
        }
        DefWindowProcW(h, msg, w, l)
    }
}

/// The app, when it runs.
fn running() -> Option<win::Running> {
    win::find_studio(&ORDER.get()?.exe).filter(|r| r.here)
}

/// The app's window fills ours. Posted, so an app that hangs holds nobody up.
fn fit(child: HWND, [w, h]: [i32; 2]) {
    if !child.is_null() && w > 0 && h > 0 {
        unsafe { SetWindowPos(child, null_mut(), 0, 0, w, h, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOZORDER) };
    }
}

fn inside(h: HWND) -> [i32; 2] {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetClientRect(h, &mut r) };
    [r.right, r.bottom]
}

// ---------------------------------------------------------------- the thread that follows aLogs

static ORDER: OnceLock<Order> = OnceLock::new();
static ALOGS_WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Only the following thread has it.
struct Follow {
    alogs: Option<win::Parent>,
    /// Who told it last. It may be ended before it can say `Gone`.
    launcher: Option<(u32, Option<win::Other>)>,
    place: Place,
    edges: Option<Edges>,
    /// The page's when the edges were worked out.
    scale: f64,
    /// The app's window was in ours once.
    was_inside: bool,
    /// The app wasn't there at the last looks; its window wasn't.
    missing: u32,
    empty: u32,
    /// Its window kept another size than ours at the last looks.
    refused: u32,
    /// The app gets the keyboard as soon as it answers.
    focus: bool,
    looks: u32,
    /// The launcher went while the page was open.
    gone: Option<Instant>,
    /// The app was asked to close because there is no place for it any more.
    closing: Option<Instant>,
    alone: bool,
}

thread_local!(static FOLLOW: std::cell::RefCell<Option<Follow>> = const { std::cell::RefCell::new(None) });

fn follow<T>(f: impl FnOnce(&mut Follow) -> T) -> Option<T> {
    FOLLOW.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}

/// How long the plug-in may be without its launcher (an update takes seconds) before the app is asked to close.
const WITHOUT_LAUNCHER: Duration = Duration::from_secs(if cfg!(feature = "trial") { 2 } else { 60 });
/// How long the app may take to close by itself before its window is shown on its own.
const SAVING: Duration = Duration::from_secs(4);

/// A copy of the player's own was asked to close before it had a window to tell it to.
static CLOSE_LATER: AtomicBool = AtomicBool::new(false);

fn close() {
    if let Some(o) = ORDER.get() {
        ask_to_close(&o.data, running().map_or(0, |r| r.pid), o.ours);
        if !o.ours {
            CLOSE_LATER.store(child().is_null(), Relaxed);
            unsafe { PostMessageW(child(), WM_CLOSE, 0, 0) };
        }
    }
}

/// Whether the player switched the plug-in off, or unloaded it (aLogs' meter/settings.json, beside the plug-ins' data):
/// then nothing shows the studio any more.
fn switched_off(data: &std::path::Path) -> bool {
    let Some(settings) = data.ancestors().nth(2).and_then(|d| read_json::<serde_json::Value>(&d.join("meter/settings.json"))) else { return false };
    let of = |what: &str| settings.pointer(&format!("/plugins/mirrorsea/{what}")).and_then(serde_json::Value::as_bool);
    of("enabled") == Some(false) || of("loaded") == Some(false)
}

impl Follow {
    fn hear(&mut self, what: Tell, from: u32) {
        if self.launcher.as_ref().is_none_or(|l| l.0 != from) {
            self.launcher = Some((from, win::Other::open(from)));
        }
        match what {
            Tell::Place(p) => {
                self.gone = None;
                self.place = p;
                let alogs = ALOGS_WINDOW.load(Relaxed) as HWND;
                if p.shown && unsafe { IsIconic(alogs) } == 0 {
                    self.edges = edges(&p, inside(alogs), unsafe { GetDpiForWindow(alogs) }, self.edges.map(|e| (e, self.scale)));
                    self.scale = p.scale;
                }
                self.lay();
            }
            Tell::Gone => {
                self.place.shown = false;
                self.gone = Some(Instant::now());
                self.lay();
            }
            Tell::Close => close(),
            Tell::Front => {
                unsafe { PostMessageW(frame(), FRONT, 0, 0) };
            }
        }
    }

    fn give_focus(&mut self) {
        let mut answer = 0;
        let answers = unsafe { SendMessageTimeoutW(child(), WM_NULL, 0, 0, SMTO_ABORTIFHUNG, 50, &mut answer) } != 0;
        if answers {
            unsafe { PostMessageW(frame(), FOCUS, 0, 0) };
        }
        self.focus = !answers;
    }

    /// Puts our window where the page is, right above aLogs' and not above everything, or hides it.
    fn lay(&mut self) {
        if self.alone {
            return;
        }
        let alogs = ALOGS_WINDOW.load(Relaxed) as HWND;
        unsafe {
            let there = self.place.shown && !child().is_null() && IsWindowVisible(alogs) != 0 && IsIconic(alogs) == 0 && !win::cloaked(alogs);
            let area = self.edges.filter(|_| there).and_then(|e| area(&e, inside(alogs)));
            let Some([x, y, w, h]) = area else {
                PostMessageW(frame(), HIDE, 0, 0);
                return;
            };
            let mut p = POINT { x, y };
            ClientToScreen(alogs, &mut p);
            let above = GetWindow(alogs, GW_HWNDPREV);
            let on_top = |h: HWND| GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST != 0;
            let (after, same) = match above {
                a if a == frame() => (null_mut(), SWP_NOZORDER),
                // behind one that is always on top, ours would become one as well
                a if a.is_null() || on_top(a) && !on_top(alogs) => (HWND_TOP, 0),
                a => (a, 0),
            };
            *LIES.lock().unwrap_or_else(|e| e.into_inner()) = (after as isize, [p.x, p.y, w, h], SWP_NOACTIVATE | SWP_SHOWWINDOW | same);
            PostMessageW(frame(), LAY, 0, 0);
        }
    }

    /// Twice a second.
    fn look(&mut self) {
        let order = ORDER.get().expect("set before this thread");
        let app = running();
        self.looks += 1;
        self.missing = if app.is_some() { 0 } else { self.missing + 1 };
        // (it may start itself again, so once isn't enough)
        if self.missing >= if self.was_inside { 6 } else { 2 } {
            return end(if self.was_inside { 0 } else { NEVER_INSIDE });
        }
        let child = child();
        self.empty = if child.is_null() { self.empty + 1 } else { 0 };
        if !child.is_null() {
            self.was_inside = true;
            if CLOSE_LATER.swap(false, Relaxed) {
                unsafe { PostMessageW(child, WM_CLOSE, 0, 0) };
            }
            if self.focus {
                self.give_focus();
            }
            // a new window of the app, or one that chose its own size
            let (is, should) = (win::size(child), inside(frame()));
            self.refused = if is == should { 0 } else { self.refused + 1 };
            if is != should {
                fit(child, should);
            }
        } else if let Some(app) = app {
            // (also one that was inside and started itself again without the switch)
            if self.empty > 4 && win::has_unity_window(app.pid) {
                return end(if self.was_inside { 0 } else { OWN_WINDOW });
            }
        }

        // aLogs makes its window anew now and then
        let alogs = ALOGS_WINDOW.load(Relaxed) as HWND;
        if unsafe { IsWindow(alogs) } == 0 {
            ALOGS_WINDOW.store(win::main_window(order.alogs) as isize, Relaxed);
        }
        let ended = |l: &(u32, Option<win::Other>)| l.1.as_ref().is_none_or(|p| p.ended().is_some());
        if self.place.shown && self.launcher.as_ref().is_some_and(ended) {
            self.place.shown = false;
            self.gone = Some(Instant::now());
        }
        let off = self.looks % 10 == 0 && switched_off(&order.data);
        let no_place = off || self.alogs.as_ref().is_none_or(win::Parent::gone) || self.gone.is_some_and(|t| t.elapsed() > WITHOUT_LAUNCHER);
        match self.closing {
            None if no_place => {
                close();
                self.closing = Some(Instant::now());
            }
            Some(t) if t.elapsed() > SAVING && !self.alone && !child.is_null() => {
                self.alone = true;
                unsafe { PostMessageW(frame(), ALONE, 0, 0) };
            }
            _ => {}
        }
        self.lay();
    }
}

fn end(code: i32) {
    if let (Some(o), None) = (ORDER.get(), running()) {
        windowed::put_back(&o.data);
    }
    CODE.store(code, Relaxed);
    std::process::exit(code);
}

unsafe extern "system" fn on_ear(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER => {
            follow(Follow::look);
            0
        }
        ASK => {
            let child = child();
            let (alone, was_inside) = follow(|f| (f.alone, f.was_inside)).unwrap_or_default();
            if alone {
                5
            } else if child.is_null() {
                if was_inside { 4 } else { 1 }
            } else if unsafe { IsHungAppWindow(child) } != 0 {
                3
            } else if follow(|f| f.refused > 4) == Some(true) {
                6
            } else {
                2
            }
        }
        FIT => {
            fit(child(), inside(frame()));
            0
        }
        FOCUS => {
            follow(Follow::give_focus);
            0
        }
        WM_COPYDATA => {
            let data = unsafe { &*(l as *const COPYDATASTRUCT) };
            if !data.lpData.is_null() && data.cbData < 4096 {
                let text = unsafe { std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize) };
                if let Ok(what) = serde_json::from_slice(text) {
                    return follow(|f| f.hear(what, data.dwData as u32)).is_some() as LRESULT;
                }
            }
            0
        }
        _ => unsafe { DefWindowProcW(h, msg, w, l) },
    }
}

thread_local!(static LAST_FIT: std::cell::Cell<Instant> = std::cell::Cell::new(Instant::now()));

/// Something happened to a window of aLogs or the app, or ours came to the front.
unsafe extern "system" fn on_event(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    let alogs = ALOGS_WINDOW.load(Relaxed) as HWND;
    if object != OBJID_WINDOW || h.is_null() {
        return;
    }
    if h == alogs {
        follow(Follow::lay);
    } else if event == EVENT_OBJECT_LOCATIONCHANGE && h == child() {
        // the app chose a size itself. (Not at every one: it may refuse ours)
        if win::size(h) != inside(frame()) && LAST_FIT.with(|t| t.replace(Instant::now()).elapsed()) > Duration::from_millis(100) {
            fit(h, inside(frame()));
        }
    } else if h == frame() && event == EVENT_SYSTEM_FOREGROUND && follow(|f| !f.alone) == Some(true) {
        // a click in the studio: aLogs comes along, else another window may lie between the two
        unsafe { SetWindowPos(alogs, frame(), 0, 0, 0, 0, SWP_ASYNCWINDOWPOS | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
    }
}

fn class(name: &str, on: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT) -> Vec<u16> {
    let wide = win::wide(name);
    unsafe {
        let mut c: WNDCLASSW = std::mem::zeroed();
        (c.lpfnWndProc, c.hInstance, c.lpszClassName) = (Some(on), GetModuleHandleW(null()), wide.as_ptr());
        c.hbrBackground = CreateSolidBrush(0x0015_120b); // aLogs' Night, until the app draws
        c.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
        RegisterClassW(&c);
    }
    wide
}

fn messages() {
    unsafe {
        let mut m: MSG = std::mem::zeroed();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

/// The program `--frame`: how it ended, for the launcher.
pub fn run(order: Order) -> i32 {
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // the last one may still be looking whether its app comes back
    let start = Instant::now();
    while !ear().is_null() {
        if start.elapsed() > Duration::from_secs(6) {
            return NOT_STARTED;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let alogs = win::main_window(order.alogs);
    if alogs.is_null() {
        return NOT_STARTED;
    }
    ALOGS_WINDOW.store(alogs as isize, Relaxed);
    let name = class(FRAME_CLASS, on_frame);
    let h = unsafe {
        CreateWindowExW(WS_EX_TOOLWINDOW, name.as_ptr(), null(), WS_POPUP | WS_CLIPCHILDREN, 0, 0, 1280, 720, null_mut(), null_mut(), GetModuleHandleW(null()), null())
    };
    if h.is_null() {
        return NOT_STARTED;
    }
    FRAME.store(h as isize, Relaxed);
    let (exe, mut args) = (order.exe.clone(), order.args.clone());
    args.extend(["-parentHWND".into(), (h as isize).to_string()]);
    let pid = order.alogs;
    windowed::set(&order.data);
    let _ = ORDER.set(order);

    let mut c = Command::new(&exe);
    c.args(&args).current_dir(exe.parent().unwrap_or(&exe)).creation_flags(CREATE_NEW_PROCESS_GROUP | NORMAL_PRIORITY_CLASS);
    let Ok(app) = c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() else {
        windowed::put_back(&ORDER.get().expect("set above").data);
        return NOT_STARTED;
    };
    let app = app.id();

    std::thread::spawn(move || {
        FOLLOW.set(Some(Follow {
            alogs: win::Parent::watch(pid).ok().flatten(),
            place: Place::default(),
            launcher: None,
            edges: None,
            scale: 1.0,
            was_inside: false,
            missing: 0,
            empty: 0,
            refused: 0,
            focus: false,
            looks: 0,
            gone: None,
            closing: None,
            alone: false,
        }));
        let name = class(EAR, on_ear);
        unsafe {
            let ear = CreateWindowExW(0, name.as_ptr(), null(), 0, 0, 0, 0, 0, HWND_MESSAGE, null_mut(), GetModuleHandleW(null()), null());
            EAR_WINDOW.store(ear as isize, Relaxed);
            SetTimer(ear, 1, 500, None);
            for (from, to, of) in [
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, pid),
                (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, std::process::id()),
                (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND, pid),
                (EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER, pid),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, pid),
                (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED, pid),
                (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE, app),
            ] {
                SetWinEventHook(from, to, null_mut(), Some(on_event), of, 0, WINEVENT_OUTOFCONTEXT);
            }
        }
        messages();
    });
    messages();
    CODE.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_the_studio_belongs() {
        // 150 % scaling, no zoom of aLogs' own: the page's corner is at 372, 96
        let (inside, dpi) = ([1470, 1050], 144);
        let mut p = Place { shown: true, size: [1056, 954], top: 60, scale: 1.5, ..Place::default() };
        assert_eq!(edges(&p, inside, dpi, None), None, "not measured yet");
        (p.mouse, p.on_page) = (Some([348.0, 164.0]), [150.0, 150.0]);
        let e = edges(&p, inside, dpi, None).unwrap();
        assert_eq!(area(&e, inside), Some([372, 156, 1056, 894]));
        // another place of the mouse, a pixel off by rounding: the same
        (p.mouse, p.on_page) = (Some([448.0, 265.0]), [301.0, 300.0]);
        assert_eq!(edges(&p, inside, dpi, Some((e, 1.5))), Some(e));
        // aLogs is dragged larger: right at once, and still right when the page says its new size
        let larger = [1600, 1200];
        assert_eq!(area(&e, larger), Some([372, 156, 1186, 1044]));
        (p.mouse, p.size) = (None, [1186, 1104]);
        assert_eq!(edges(&p, larger, dpi, Some((e, 1.5))), Some(e));
        // the text above the page takes one more line: the page is lower and less high
        p.size = [1186, 1080];
        assert_eq!(area(&edges(&p, larger, dpi, Some((e, 1.5))).unwrap(), larger), Some([372, 180, 1186, 1020]));
        // maximised, so aLogs zooms by 1.2: its sidebar is wider, before and after the mouse says so
        let full = [2880, 1560];
        (p.size, p.scale, p.top) = ([2384, 1445], 1.8, 72);
        let z = edges(&p, full, dpi, Some((e, 1.5))).unwrap();
        assert_eq!(area(&z, full), Some([446, 187, 2384, 1373]));
        (p.mouse, p.on_page) = (Some([537.6, 316.8]), [360.0, 360.0]);
        assert_eq!(edges(&p, full, dpi, Some((z, 1.8))), Some(z));
        // aLogs has changed its size again since the page said this: what counts is the size it saw
        (p.window, p.mouse) = ([1920.0, 1040.0], Some([537.6, 316.8]));
        assert_eq!(edges(&p, [2700, 1400], dpi, Some((z, 1.8))), Some(z));
        // everything right of the sidebar: right at once, and no sliver when the numbers are rounded
        let whole = Place { shown: true, size: [2442, 1559], scale: 1.8, ..Place::default() };
        assert_eq!(edges(&whole, full, dpi, None), Some([438, 0, 0, 0]));
        assert_eq!(edges(&Place { size: [2442, 1400], ..whole }, full, dpi, None), None);
        // nonsense
        (p.size, p.window) = ([0, 0], [0.0, 0.0]);
        assert_eq!(edges(&p, full, dpi, Some((z, 1.8))), Some(z));
        assert_eq!(area(&z, [300, 100]), None);
    }

    #[test]
    fn what_is_told_reads_again() {
        for t in [Tell::Place(Place { shown: true, mouse: Some([1.5, 2.0]), on_page: [0.5, 1.0], window: [6.5, 7.0], size: [3, 4], top: 5, scale: 1.8 }), Tell::Gone, Tell::Close, Tell::Front] {
            assert_eq!(serde_json::from_slice::<Tell>(&serde_json::to_vec(&t).unwrap()).unwrap(), t);
        }
    }
}
