//! Tests only: a tiny program in place of the maker's app. It opens a window off the screen that never takes the
//! keyboard, and closes the way the app does: on a `quit` command file in its data folder, or when its window is told
//! to close. A file `close-after.txt` beside it (milliseconds) makes it take its time, as if it were still saving.
//! With `-parentHWND` its window is made inside that one, as a Unity program's; `never-inside.txt` beside it makes it end
//! instead, `slow-start.txt` (milliseconds) wait before it has a window, `own-window.txt` open one of its own all the same. A file `hang.txt` in its data folder (milliseconds): it
//! answers nothing for so long. As the app, it has a window mode of its own (src/windowed.rs), which it reads at the start and
//! writes when it closes: in full screen it soon takes the screen's size and keeps it. A file `full.txt` in its data folder
//! switches to it.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use mirrorsea::{win, windowed};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

/// In full screen it keeps the screen's size, whatever anybody says.
static FULL: AtomicBool = AtomicBool::new(false);

unsafe fn full(hwnd: HWND) {
    unsafe { SetWindowPos(hwnd, null_mut(), 0, 0, 3840, 2160, SWP_NOACTIVATE | SWP_NOZORDER) };
    FULL.store(true, Relaxed);
}

unsafe extern "system" fn on(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_LBUTTONDOWN {
            SetFocus(hwnd);
        }
        if msg == WM_CLOSE {
            PostQuitMessage(0);
            return 0;
        }
        if msg == WM_WINDOWPOSCHANGING && FULL.load(Relaxed) {
            (*(l as *mut WINDOWPOS)).flags |= SWP_NOSIZE | SWP_NOMOVE;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let beside = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let data = after("--data").map(PathBuf::from);
    let ms = |name: &str| std::fs::read_to_string(beside.join(name)).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    let slow = ms("close-after.txt");
    let mut parent = after("-parentHWND").and_then(|h| h.parse::<isize>().ok()).unwrap_or(0) as HWND;
    if !parent.is_null() && beside.join("never-inside.txt").exists() {
        return;
    }
    if beside.join("own-window.txt").exists() {
        parent = null_mut();
    }
    std::thread::sleep(Duration::from_millis(ms("slow-start.txt")));
    let mut mode;
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let (class, title) = (wide("UnityWndClass"), wide("Mirrorsea Studio (stand-in)"));
        let wc = WNDCLASSW { lpfnWndProc: Some(on), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let (extra, style, at) = if parent.is_null() { (WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP, -30000) } else { (0, WS_CHILD, 0) };
        let hwnd = CreateWindowExW(extra, class.as_ptr(), title.as_ptr(), style, at, at, 200, 100, parent, null_mut(), wc.hInstance, null());
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 100, None);
        mode = win::number(windowed::KEY, windowed::MODE).unwrap_or(0);
        let mut ticks = 0;
        // only now: whoever sees this file can tell its window to close
        let into = data.as_ref().unwrap_or(&beside);
        std::fs::create_dir_all(into).unwrap();
        std::fs::write(into.join("started.tmp"), args.join("\n")).unwrap();
        std::fs::rename(into.join("started.tmp"), into.join("started.txt")).unwrap();
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER {
                ticks += 1;
                let switch = data.as_ref().unwrap_or(&beside).join("full.txt");
                if !parent.is_null() && (ticks == 3 && mode != 1 || switch.exists()) {
                    let _ = std::fs::remove_file(switch);
                    mode = 0;
                    full(hwnd);
                }
                let hang = data.as_ref().unwrap_or(&beside).join("hang.txt");
                if let Some(ms) = std::fs::read_to_string(&hang).ok().and_then(|t| t.trim().parse().ok()) {
                    let _ = std::fs::remove_file(hang);
                    std::thread::sleep(Duration::from_millis(ms));
                }
                for f in std::fs::read_dir(data.as_ref().map_or(beside.clone(), |d| d.join("hosted"))).into_iter().flatten().flatten() {
                    if f.file_name().to_string_lossy().starts_with("cmd-") && std::fs::remove_file(f.path()).is_ok() {
                        PostQuitMessage(0);
                    }
                }
            }
            DispatchMessageW(&msg);
        }
    }
    std::thread::sleep(Duration::from_millis(slow));
    if !parent.is_null() {
        win::set_number(windowed::KEY, windowed::MODE, Some(mode));
    }
    let _ = std::fs::write(data.unwrap_or(beside).join("saved.txt"), "saved");
}
