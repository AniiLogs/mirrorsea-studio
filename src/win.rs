//! What Windows is asked for: running copies of the app, their windows, the installer's entry, free space.

use crate::app_info::STUDIO_EXE;
use crate::places::same_path;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub(crate) fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

fn text(buf: &[u16]) -> std::ffi::OsString {
    std::ffi::OsString::from_wide(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())])
}

/// A running app: the one that lies at `exe` if there is one, else any other copy of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Running {
    pub pid: u32,
    /// It is the one at `exe`.
    pub here: bool,
}

pub fn find_studio(exe: &Path) -> Option<Running> {
    let mut other = None;
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..std::mem::zeroed() };
        let mut more = Process32FirstW(snapshot, &mut e);
        while more != 0 {
            if text(&e.szExeFile).eq_ignore_ascii_case(STUDIO_EXE) {
                let pid = e.th32ProcessID;
                if image_path(pid).is_some_and(|p| same_path(&p, exe)) {
                    CloseHandle(snapshot);
                    return Some(Running { pid, here: true });
                }
                other = Some(Running { pid, here: false });
            }
            more = Process32NextW(snapshot, &mut e);
        }
        CloseHandle(snapshot);
    }
    other
}

pub fn image_path(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32 * 1024];
        let mut n = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut n);
        CloseHandle(h);
        (ok != 0).then(|| text(&buf[..n as usize]).into())
    }
}

/// aLogs' process, opened once: the handle stays its own even if Windows gives the number to another program later.
pub struct Parent(HANDLE);

impl Parent {
    /// `Err`: it is gone already.
    pub fn watch(pid: u32) -> Result<Option<Parent>, ()> {
        let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        if !h.is_null() {
            return Ok(Some(Parent(h)));
        }
        if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER { Err(()) } else { Ok(None) }
    }

    pub fn gone(&self) -> bool {
        unsafe { WaitForSingleObject(self.0, 0) == WAIT_OBJECT_0 }
    }
}

/// A program that isn't our child (`main.rs`, `start`), and how it ended.
pub struct Other(HANDLE);

impl Other {
    pub fn open(pid: u32) -> Option<Other> {
        let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!h.is_null()).then_some(Other(h))
    }

    pub fn ended(&self) -> Option<i32> {
        let mut code = 0;
        (unsafe { WaitForSingleObject(self.0, 0) } == WAIT_OBJECT_0 && unsafe { GetExitCodeProcess(self.0, &mut code) } != 0).then_some(code as i32)
    }
}

impl Drop for Other {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The visible windows of a process, topmost first.
fn windows_of(pid: u32) -> Vec<HWND> {
    struct Look {
        pid: u32,
        found: Vec<HWND>,
    }
    unsafe extern "system" fn each(hwnd: HWND, look: LPARAM) -> i32 {
        let look = unsafe { &mut *(look as *mut Look) };
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid == look.pid && unsafe { IsWindowVisible(hwnd) } != 0 {
            look.found.push(hwnd);
        }
        1
    }
    let mut look = Look { pid, found: Vec::new() };
    unsafe { EnumWindows(Some(each), &raw mut look as LPARAM) };
    look.found
}

/// Brings a running app to the front.
pub fn focus(pid: u32) {
    if let Some(&hwnd) = windows_of(pid).first() {
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
            SetForegroundWindow(hwnd);
        }
    }
}

/// The window of aLogs: the largest visible one of its process that belongs to no other.
pub fn main_window(pid: u32) -> HWND {
    let own = windows_of(pid).into_iter().filter(|&h| unsafe { GetWindow(h, GW_OWNER) }.is_null());
    let area = |h: HWND| {
        // (a minimised one says nothing of its size)
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..unsafe { std::mem::zeroed() } };
        unsafe { GetWindowPlacement(h, &mut p) };
        let r = p.rcNormalPosition;
        i64::from(r.right - r.left) * i64::from(r.bottom - r.top)
    };
    own.max_by_key(|&h| area(h)).unwrap_or(null_mut())
}

/// Hidden by Windows although it counts as visible: it is on another virtual desktop.
pub(crate) fn cloaked(h: HWND) -> bool {
    let mut cloaked = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) == 0 && cloaked != 0 }
}

pub(crate) fn size(h: HWND) -> [i32; 2] {
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(h, &mut r) };
    [r.right - r.left, r.bottom - r.top]
}

/// Whether the app shows a window of its own (a Unity program's main window has this class).
pub fn has_unity_window(pid: u32) -> bool {
    windows_of(pid).into_iter().any(|h| {
        let mut name = [0u16; 32];
        unsafe { GetClassNameW(h, name.as_mut_ptr(), name.len() as i32) };
        text(&name) == "UnityWndClass"
    })
}

/// What a click on the X of its windows sends. Posted: a window that hangs can't hold us up.
pub fn close_windows(pid: u32) {
    for hwnd in windows_of(pid) {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
}

/// Where the player let the maker's installer put the app: its entry in Windows' list of installed programs.
pub fn setup_folder() -> Option<PathBuf> {
    // (tests must not find what is installed on the PC they run on)
    if cfg!(feature = "trial") {
        return std::env::var_os("TRIAL_SETUP_FOLDER").map(PathBuf::from);
    }
    install_location(r"Software\Microsoft\Windows\CurrentVersion\Uninstall\MirrorseaStudio")
}

fn install_location(key: &str) -> Option<PathBuf> {
    let mut buf = [0u16; 1024];
    let mut size = size_of_val(&buf) as u32;
    let (key, value) = (wide(key), wide("InstallLocation"));
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_SZ, null_mut(), buf.as_mut_ptr().cast(), &mut size) };
    let dir = text(&buf);
    (ok == 0 && !dir.is_empty()).then(|| dir.into())
}

/// A number in this player's part of the registry.
pub fn number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut size) = (0u32, 4u32);
    let ok = unsafe { RegGetValueW(HKEY_CURRENT_USER, wide(key).as_ptr(), wide(name).as_ptr(), RRF_RT_REG_DWORD, null_mut(), (&raw mut value).cast(), &mut size) };
    (ok == 0).then_some(value)
}

/// `None`: takes it away.
pub fn set_number(key: &str, name: &str, value: Option<u32>) {
    let (key, name) = (wide(key), wide(name));
    unsafe {
        match value {
            Some(v) => RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_DWORD, (&raw const v).cast(), 4),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()),
        }
    };
}

/// Bytes free for this player where `dir` lies; `None` when Windows doesn't say.
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut free = 0u64;
    (unsafe { GetDiskFreeSpaceExW(wide(dir).as_ptr(), &mut free, null_mut(), null_mut()) } != 0).then_some(free)
}

/// Opens a web address in the player's browser.
pub fn open_web(url: &str) {
    unsafe { ShellExecuteW(null_mut(), wide("open").as_ptr(), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Registry::{REG_SZ, RegDeleteTreeW, RegSetKeyValueW};

    /// An entry as the maker's installer writes it, under a key of this test's own.
    #[test]
    fn the_folder_from_the_installers_entry() {
        let key = format!(r"Software\mirrorsea-launcher-test-{}", std::process::id());
        assert_eq!(install_location(&key), None);
        let (name, value, dir) = (wide(&key), wide("InstallLocation"), wide(r"D:\Spiele & Größe\Mirrorsea Studio"));
        let set = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, name.as_ptr(), value.as_ptr(), REG_SZ, dir.as_ptr().cast(), size_of_val(&dir[..]) as u32) };
        let found = install_location(&key);
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, name.as_ptr()) };
        assert_eq!((set, found), (0, Some(PathBuf::from(r"D:\Spiele & Größe\Mirrorsea Studio"))));
    }
}
