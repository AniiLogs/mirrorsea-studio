//! One download over Windows' own HTTP (WinHTTP): its certificates and the proxy the player set, nothing brought along.

use crate::problem::{Problem, problem};
use std::ffi::c_void;
use std::io;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Networking::WinHttp::*;

struct Handle(*mut c_void);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn handle(h: *mut c_void) -> Result<Handle, Problem> {
    if h.is_null() { Err(offline()) } else { Ok(Handle(h)) }
}

/// The last WinHTTP call failed: no name found, no connection, no secure one, or no answer in time.
fn offline() -> Problem {
    let e = io::Error::last_os_error();
    problem("offline", format!("WinHTTP error {}", e.raw_os_error().unwrap_or(0)))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// An answer that is being read. (Fields close in this order: the request, its connection, the session.)
pub struct Answer {
    request: Handle,
    _connection: Handle,
    _session: Handle,
    /// Whether it goes on where we asked it to (206), or starts at the beginning (200).
    pub resumed: bool,
}

/// Asks for `url`, from byte `from` on. GitHub sends every download on to another host: followed, but never from https
/// to http (WinHTTP's own rule).
pub fn get(url: &str, from: u64) -> Result<Answer, Problem> {
    let address = || problem("app_info", format!("address {url:?}"));
    let (secure, rest) = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => (true, rest),
        (_, Some(rest)) => (false, rest),
        _ => return Err(address()),
    };
    let (host, path) = rest.split_once('/').ok_or_else(address)?;
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().map_err(|_| address())?),
        None => (host, if secure { 443 } else { 80 }),
    };
    unsafe {
        let session = handle(WinHttpOpen(wide("mirrorsea-launcher").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
        WinHttpSetTimeouts(session.0, 10_000, 15_000, 15_000, 20_000);
        let connection = handle(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let (verb, path) = (wide("GET"), wide(&format!("/{path}")));
        let request = handle(WinHttpOpenRequest(connection.0, verb.as_ptr(), path.as_ptr(), null(), null(), null(), flags))?;
        let range = wide(&if from > 0 { format!("Range: bytes={from}-\r\n") } else { String::new() });
        let headers = if from > 0 { range.as_ptr() } else { null() };
        if WinHttpSendRequest(request.0, headers, if from > 0 { u32::MAX } else { 0 }, null(), 0, 0, 0) == 0
            || WinHttpReceiveResponse(request.0, null_mut()) == 0
        {
            return Err(offline());
        }
        let (mut status, mut size) = (0u32, 4u32);
        let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
        if WinHttpQueryHeaders(request.0, what, null(), (&raw mut status).cast(), &mut size, null_mut()) == 0 {
            return Err(offline());
        }
        match status {
            200 | 206 => Ok(Answer { request, _connection: connection, _session: session, resumed: status == 206 }),
            _ => Err(problem("server", format!("HTTP {status}"))),
        }
    }
}

impl Answer {
    /// The next bytes; 0 at the end. A connection that breaks off is a problem, never an end.
    pub fn read(&mut self, buf: &mut [u8]) -> Result<usize, Problem> {
        let mut n = 0u32;
        if unsafe { WinHttpReadData(self.request.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n) } == 0 {
            return Err(offline());
        }
        Ok(n as usize)
    }
}
