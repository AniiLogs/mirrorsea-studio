//! Tests only: a tiny program in place of the maker's app. It opens a window off the screen that never takes the
//! keyboard, and closes the way the app does: on a `quit` command file in its data folder, or when its window is told
//! to close. A file `close-after.txt` beside it (milliseconds) makes it take its time, as if it were still saving.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

unsafe extern "system" fn on(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_CLOSE {
            PostQuitMessage(0);
            return 0;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let after = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let beside = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
    let data = after("--data").map(PathBuf::from);
    let slow = std::fs::read_to_string(beside.join("close-after.txt")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0);
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    unsafe {
        let (class, title) = (wide("StandIn"), wide("Mirrorsea Studio (stand-in)"));
        let wc = WNDCLASSW { lpfnWndProc: Some(on), hInstance: GetModuleHandleW(null()), lpszClassName: class.as_ptr(), ..std::mem::zeroed() };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, class.as_ptr(), title.as_ptr(), WS_POPUP, -30000, -30000, 200, 100, null_mut(), null_mut(), wc.hInstance, null());
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(hwnd, 1, 100, None);
        // only now: whoever sees this file can tell its window to close
        let into = data.as_ref().unwrap_or(&beside);
        std::fs::create_dir_all(into).unwrap();
        std::fs::write(into.join("started.tmp"), args.join("\n")).unwrap();
        std::fs::rename(into.join("started.tmp"), into.join("started.txt")).unwrap();
        let mut msg = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_TIMER {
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
    let _ = std::fs::write(data.unwrap_or(beside).join("saved.txt"), "saved");
}
