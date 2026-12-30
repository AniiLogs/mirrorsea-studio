//! To look at the page without aLogs and without the maker's app: this program plays aLogs (its page at
//! http://127.0.0.1:47700/, `?theme=meadow`, `?page=settings`), runs the real launcher, and hands out a made-up release
//! as large as the real one, with the stand-in as its program.
//!
//! `cargo run --features trial --example alogs`, then open /do/<what>:
//! fine, slow, missing, wrong, offline: how the release server behaves from now on; version-1.0.1956: aLogs puts in the
//! plug-in for that version; own-1.0.1950: the player has installed that version themselves; fresh: nothing is there.
//! The studio opens in a window of its own: this program has none to show it in. TRIAL_PARENT names the process that has.

#[path = "../tests/common/mod.rs"]
mod common;

use common::{Release, Way};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};

struct Trial {
    dir: PathBuf,
    release: Release,
    child: Option<Child>,
    number: u32,
}

fn stand_in() -> Vec<u8> {
    fs::read(std::env::current_exe().unwrap().with_file_name("stand_in.exe")).expect("cargo build --features trial --examples")
}

fn release(version: &str) -> Release {
    Release::new(version, &stand_in(), &[("close-after.txt", b"3000"), ("MirrorseaStudio_Data/tables", &vec![0; 70_000_000])], 35_500_000)
}

impl Trial {
    fn data(&self) -> PathBuf {
        self.dir.join("data")
    }

    fn command(&mut self, body: &Value) {
        self.number += 1;
        let _ = mirrorsea::write_whole(&self.data().join(format!("hosted/cmd-{:06}.json", self.number)), body.to_string().as_bytes());
    }

    fn stop(&mut self) {
        self.command(&json!({"command": "quit"}));
        if let Some(mut c) = self.child.take() {
            let _ = c.wait();
        }
    }

    fn start(&mut self) {
        let plugin = self.dir.join("plugin");
        fs::create_dir_all(&plugin).unwrap();
        fs::create_dir_all(self.data().join("hosted")).unwrap();
        fs::write(plugin.join("app.json"), serde_json::to_string(&self.release.app).unwrap()).unwrap();
        let exe = plugin.join("mirrorsea-launcher.exe");
        fs::copy(std::env::current_exe().unwrap().parent().unwrap().with_file_name("mirrorsea-launcher.exe"), &exe).expect("cargo build --features trial");
        let mut c = Command::new(exe);
        let alogs = std::env::var("TRIAL_PARENT").unwrap_or(std::process::id().to_string());
        c.arg("--parent").arg(alogs).arg("--data").arg(self.data());
        c.env("LOCALAPPDATA", self.dir.join("local")).env("TRIAL_SETUP_FOLDER", self.dir.join("own"));
        self.child = Some(c.spawn().unwrap());
    }

    fn act(&mut self, what: &str) {
        match what {
            "fine" => self.release.way(Way::Fine),
            "slow" => self.release.way(Way::Slow(3_000_000)),
            "missing" => self.release.way(Way::NotFound),
            "wrong" => self.release.way(Way::Wrong),
            "offline" => self.release.way(Way::Cut(0)),
            "fresh" => {
                self.stop();
                let _ = fs::remove_dir_all(self.data());
                let _ = fs::remove_dir_all(self.dir.join("own"));
                self.start();
            }
            _ => match what.split_once('-') {
                Some(("version", v)) => {
                    self.stop();
                    self.release = release(v);
                    self.start();
                }
                Some(("own", v)) => {
                    let own = self.dir.join("own");
                    fs::create_dir_all(&own).unwrap();
                    fs::write(own.join("MirrorseaStudio.exe"), stand_in()).unwrap();
                    fs::write(own.join("version.json"), json!({"version": v}).to_string()).unwrap();
                }
                _ => {}
            },
        }
    }

    fn answer(&mut self, mut s: TcpStream) -> Option<()> {
        // (a browser opens connections ahead that say nothing)
        s.set_read_timeout(Some(std::time::Duration::from_millis(300))).ok()?;
        let mut r = BufReader::new(s.try_clone().ok()?);
        let mut first = String::new();
        r.read_line(&mut first).ok()?;
        let path = first.split(' ').nth(1)?.split('?').next()?.to_string();
        let mut length = 0;
        loop {
            let mut line = String::new();
            r.read_line(&mut line).ok()?;
            if line.trim().is_empty() {
                break;
            }
            if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                length = n.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        r.read_exact(&mut body).ok()?;
        let body: Value = serde_json::from_slice(&body).unwrap_or_default();
        let settings: Value = mirrorsea::read_json(&self.data().join("settings.json")).unwrap_or(json!({}));
        let (kind, out) = match path.as_str() {
            "/" => ("text/html", fs::read("examples/alogs.html").ok()?),
            "/state" => {
                let status: Option<Value> = mirrorsea::read_json(&self.data().join("hosted/status.json"));
                let version = self.release.app.version.clone();
                ("application/json", json!({"id": "mirrorsea", "version": version, "running": true, "status": status, "settings": settings}).to_string().into_bytes())
            }
            "/command" => {
                self.command(&body);
                ("application/json", b"{}".to_vec())
            }
            "/save" => {
                let mut all = settings.as_object().cloned().unwrap_or_default();
                all.extend(body.as_object().cloned().unwrap_or_default());
                fs::write(self.data().join("settings.json"), Value::Object(all.clone()).to_string()).ok()?;
                ("application/json", Value::Object(all).to_string().into_bytes())
            }
            p => {
                if let Some(what) = p.strip_prefix("/do/") {
                    self.act(what);
                    ("text/plain", format!("{what}\n").into_bytes())
                } else {
                    let file = p.strip_prefix("/plugin/").filter(|f| !f.contains(".."))?;
                    let kind = match Path::new(file).extension()?.to_str()? { "html" => "text/html", "js" => "text/javascript", "css" => "text/css", "json" => "application/json", "jpg" => "image/jpeg", _ => "image/png" };
                    (kind, fs::read(file).ok()?)
                }
            }
        };
        write!(s, "HTTP/1.1 200 OK\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", out.len()).ok()?;
        s.write_all(&out).ok()
    }
}

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("target").join("trial");
    let mut t = Trial { dir, release: release("1.0.1955"), child: None, number: 0 };
    t.start();
    let server = TcpListener::bind("127.0.0.1:47700").unwrap();
    println!("http://127.0.0.1:47700/");
    for s in server.incoming().flatten() {
        t.answer(s);
    }
}
