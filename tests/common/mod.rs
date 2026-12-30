//! A made-up release of the app, and a server on this PC that hands it out the way GitHub does (or goes wrong).
#![allow(dead_code)]

use mirrorsea::app_info::{AppInfo, FileInfo, STUDIO_EXE};
use mirrorsea::install::sha256;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// A folder of its own under target/, gone afterwards.
pub struct Folder(pub PathBuf);

impl Folder {
    pub fn new(name: &str) -> Folder {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/tmp").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Folder(dir)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        // (a program that has just ended may still hold its files)
        for _ in 0..20 {
            if std::fs::remove_dir_all(&self.0).is_ok() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// What the server does with the next requests.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Way {
    Fine,
    /// Breaks the connection off after so many bytes.
    Cut(usize),
    /// So many bytes a second.
    Slow(usize),
    /// Knows nothing of ranges: every answer is the whole file.
    NoRange,
    NotFound,
    /// Other bytes, of the same length.
    Wrong,
}

pub struct Release {
    pub app: AppInfo,
    pub zip: Vec<u8>,
    way: Arc<Mutex<Way>>,
    pub asked: Arc<AtomicU32>,
}

pub fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(*name, zip::write::SimpleFileOptions::default()).unwrap();
        zip.write_all(bytes).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// Bytes that don't get smaller in a zip, always the same ones.
pub fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    std::iter::repeat_with(|| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x as u8 }).take(n).collect()
}

impl Release {
    /// Version `version` with the stand-in as its program, `more` beside it, and `big` bytes of data.
    pub fn new(version: &str, exe: &[u8], more: &[(&str, &[u8])], big: usize) -> Release {
        let (json, noise) = (format!(r#"{{"version": "{version}", "build": {}}}"#, version.rsplit('.').next().unwrap()), noise(big));
        let mut files = vec![(STUDIO_EXE, exe), ("version.json", json.as_bytes()), ("MirrorseaStudio_Data/level0", noise.as_slice())];
        files.extend(more);
        let zip = zip_of(&files);
        let list = files.iter().map(|(n, b)| (n.to_string(), FileInfo { size: b.len() as u64, sha256: sha256(b) })).collect();
        let file = format!("mirrorsea-studio-{version}-win64.zip");
        Release::serve(AppInfo { version: version.into(), url: file.clone(), file, size: zip.len() as u64, sha256: sha256(&zip), files: list }, zip)
    }

    /// The release with another zip, its size and sha256 right.
    pub fn with_zip(self, zip: Vec<u8>) -> Release {
        Release::serve(AppInfo { size: zip.len() as u64, sha256: sha256(&zip), url: self.app.file.clone(), ..self.app }, zip)
    }

    fn serve(mut app: AppInfo, zip: Vec<u8>) -> Release {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        app.url = format!("http://{}/{}", server.local_addr().unwrap(), app.url);
        let (way, asked) = (Arc::new(Mutex::new(Way::Fine)), Arc::new(AtomicU32::new(0)));
        let (bytes, how, count) = (zip.clone(), way.clone(), asked.clone());
        std::thread::spawn(move || {
            for stream in server.incoming().flatten() {
                count.fetch_add(1, Relaxed);
                let (bytes, how) = (bytes.clone(), how.clone());
                std::thread::spawn(move || answer(stream, &bytes, &how));
            }
        });
        Release { app, zip, way, asked }
    }

    pub fn way(&self, way: Way) {
        *self.way.lock().unwrap() = way;
    }
}

fn answer(mut stream: TcpStream, bytes: &[u8], how: &Mutex<Way>) -> Option<()> {
    let mut lines = BufReader::new(stream.try_clone().ok()?).lines();
    let path = lines.next()?.ok()?.split(' ').nth(1)?.to_string();
    let mut from = 0;
    for line in lines {
        let line = line.ok()?.to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(r) = line.strip_prefix("range: bytes=") {
            from = r.trim_end_matches('-').parse().ok()?;
        }
    }
    // GitHub sends every download on to another address
    if !path.starts_with("/there/") {
        return write!(stream, "HTTP/1.1 302 Found\r\nLocation: /there{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok();
    }
    let way = *how.lock().unwrap();
    if way == Way::NotFound {
        return write!(stream, "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").ok();
    }
    if way == Way::NoRange {
        from = 0;
    }
    let mut body = bytes[from..].to_vec();
    if way == Way::Wrong {
        body.iter_mut().for_each(|b| *b ^= 1);
    }
    let status = if from > 0 { "206 Partial Content" } else { "200 OK" };
    write!(stream, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).ok()?;
    match way {
        Way::Cut(n) => stream.write_all(&body[..n.min(body.len())]).ok(),
        Way::Slow(rate) => {
            for part in body.chunks((rate / 20).max(1)) {
                stream.write_all(part).ok()?;
                std::thread::sleep(Duration::from_millis(50));
            }
            Some(())
        }
        _ => stream.write_all(&body).ok(),
    }
}

/// Every file under `dir` with its bytes.
pub fn everything(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().is_dir() { out.extend(everything(&e.path())) } else { out.push((e.path(), std::fs::read(e.path()).unwrap())) }
    }
    out.sort();
    out
}
