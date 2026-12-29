//! Installing and updating from a made-up release on this PC. Needs `--features trial`.
#![cfg(all(windows, feature = "trial"))]

mod common;
use common::*;
use mirrorsea::app_info::STUDIO_EXE;
use mirrorsea::install::{Install, Shared, downloaded, recover, wrong_files};
use mirrorsea::places::read_version;
use mirrorsea::problem::Problem;
use std::fs;
use std::path::Path;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

const BIG: usize = 1_000_000;

fn release(version: &str) -> Release {
    Release::new(version, version.as_bytes(), &[("MirrorseaStudio_Data/Plugins/a b.dll", b"dll")], BIG)
}

fn install(data: &Path, r: &Release) -> Result<(), &'static str> {
    with(data, r, &Shared::default()).map_err(|p| p.code)
}

fn with(data: &Path, r: &Release, shared: &Shared) -> Result<(), Problem> {
    Install { data, app: &r.app, shared, ask_to_close: &|_| {}, patience: Duration::from_secs(1), log: &|_| {} }.run()
}

/// The version that is there and whole, and nothing left over beside it.
fn has(data: &Path, r: &Release) {
    assert_eq!(read_version(&data.join("app").join(STUDIO_EXE)).version, r.app.version);
    assert_eq!(wrong_files(&data.join("app"), &r.app), 0);
    assert_eq!(everything(&data.join("app")).len(), r.app.files.len());
    assert!(!data.join("app.old").exists() && !data.join("app.new").exists());
}

#[test]
fn installs_then_updates_and_leaves_what_the_player_made() {
    let dir = Folder::new("update");
    let data = &dir.0;
    fs::create_dir_all(data.join("studio/poses")).unwrap();
    fs::write(data.join("studio/poses/mine.json"), "my pose").unwrap();
    let made = everything(&data.join("studio"));
    let (old, new) = (release("1.0.9"), release("1.0.10"));
    install(data, &old).unwrap();
    has(data, &old);
    fs::write(data.join("app/left-over.txt"), "of the old version").unwrap();
    install(data, &new).unwrap();
    has(data, &new);
    assert!(!data.join("download").exists());
    assert_eq!(everything(&data.join("studio")), made);
}

#[test]
fn a_connection_that_breaks_off_goes_on_where_it_was() {
    let (dir, r) = (Folder::new("cut"), release("1.0.1"));
    r.way(Way::Cut(BIG / 3));
    install(&dir.0, &r).unwrap(); // three pieces and a rest
    has(&dir.0, &r);
    assert_eq!(r.asked.load(Relaxed), 8, "four answers, each after a redirect");
}

#[test]
fn stopped_and_continued_later() {
    let (dir, r) = (Folder::new("stop"), release("1.0.1"));
    r.way(Way::Slow(BIG));
    let shared = Shared::default();
    std::thread::scope(|s| {
        s.spawn(|| {
            while shared.progress().done < 200_000 {
                std::thread::sleep(Duration::from_millis(10));
            }
            shared.stop();
        });
        assert_eq!(with(&dir.0, &r, &shared).unwrap_err().code, "stopped");
    });
    let kept = downloaded(&dir.0, &r.app);
    assert!(kept >= 200_000 && kept < r.app.size && !dir.0.join("app").exists());
    r.way(Way::NoRange); // even when the server starts again from the beginning
    install(&dir.0, &r).unwrap();
    has(&dir.0, &r);
}

#[test]
fn a_part_of_another_file_is_loaded_again() {
    let (dir, r) = (Folder::new("mixed"), release("1.0.1"));
    fs::create_dir_all(dir.0.join("download")).unwrap();
    fs::write(dir.0.join("download").join(format!("{}.part", &r.app.sha256[..16])), vec![7; 5000]).unwrap();
    fs::write(dir.0.join("download/other.part"), "of an older version").unwrap();
    install(&dir.0, &r).unwrap();
    has(&dir.0, &r);
}

/// Everything that can go wrong with a download leaves the version that was there, as it was.
#[test]
fn a_failed_update_keeps_the_old_version() {
    let (dir, old) = (Folder::new("failed"), release("1.0.1"));
    install(&dir.0, &old).unwrap();
    let new = || release("1.0.2");
    let zip = |files: &[(&str, &[u8])]| new().with_zip(zip_of(files));
    let gone = new();
    gone.way(Way::NotFound);
    let wrong = new();
    wrong.way(Way::Wrong);
    let mut offline = new();
    offline.app.url = "http://127.0.0.1:9/x.zip".into();
    let mut huge = new();
    huge.app.files.get_mut(STUDIO_EXE).unwrap().size = 1 << 50;
    for (what, r, code) in [
        ("404", gone, "server"),
        ("other bytes", wrong, "checksum"),
        ("offline", offline, "offline"),
        ("no room", huge, "disk_full"),
        ("no zip", new().with_zip(b"not a zip".to_vec()), "bad_download"),
        ("files missing", zip(&[(STUDIO_EXE, b"1.0.2")]), "bad_download"),
        ("one more file", zip(&[(STUDIO_EXE, b"1.0.2"), ("extra.dll", b"x")]), "bad_download"),
        ("another program", zip(&[(STUDIO_EXE, b"other")]), "bad_download"),
        ("a way out", zip(&[("../out.txt", b"x")]), "bad_download"),
        ("a way out, Windows' way", zip(&[("..\\out.txt", b"x")]), "bad_download"),
        ("a drive", zip(&[("C:/out.txt", b"x")]), "bad_download"),
    ] {
        assert_eq!(install(&dir.0, &r), Err(code), "{what}");
        has(&dir.0, &old);
        assert!(!dir.0.join("out.txt").exists());
    }
}

/// A file of the old version is still open: it waits a while, then says so, and the old version stays.
#[test]
fn a_folder_in_use_is_not_replaced() {
    use std::os::windows::fs::OpenOptionsExt;
    let (dir, old, new) = (Folder::new("in-use"), release("1.0.1"), release("1.0.2"));
    install(&dir.0, &old).unwrap();
    let held = fs::OpenOptions::new().read(true).share_mode(1).open(dir.0.join("app").join(STUDIO_EXE)).unwrap();
    assert_eq!(install(&dir.0, &new), Err("in_use"));
    has(&dir.0, &old);
    drop(held);
    let asked = new.asked.load(Relaxed);
    install(&dir.0, &new).unwrap();
    has(&dir.0, &new);
    assert_eq!(new.asked.load(Relaxed), asked, "the checked download is still there: not loaded twice");
}

#[test]
fn a_start_after_a_break_between_the_two_renames() {
    let (dir, old) = (Folder::new("recover"), release("1.0.1"));
    install(&dir.0, &old).unwrap();
    fs::rename(dir.0.join("app"), dir.0.join("app.old")).unwrap();
    fs::create_dir_all(dir.0.join("app.new")).unwrap();
    recover(&dir.0);
    has(&dir.0, &old);
}
