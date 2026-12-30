//! Installing and updating from a made-up release on this PC. Needs `--features trial`.
#![cfg(all(windows, feature = "trial"))]

mod common;
use common::*;
use mirrorsea::app_info::STUDIO_EXE;
use mirrorsea::install::{Install, Shared, downloaded, settle, wrong_files};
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
    assert!(["app.old", "app.new", "app.unproven"].iter().all(|n| !data.join(n).exists()));
}

/// Open so that others may only read it.
fn hold(file: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new().read(true).share_mode(1).open(file).unwrap()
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
    let (dir, old, new) = (Folder::new("in-use"), release("1.0.1"), release("1.0.2"));
    install(&dir.0, &old).unwrap();
    let held = hold(&dir.0.join("app").join(STUDIO_EXE));
    assert_eq!(install(&dir.0, &new), Err("in_use"));
    has(&dir.0, &old);
    drop(held);
    let asked = new.asked.load(Relaxed);
    install(&dir.0, &new).unwrap();
    has(&dir.0, &new);
    assert_eq!(new.asked.load(Relaxed), asked, "the checked download is still there: not loaded twice");
}

/// The launcher ended somewhere in the swap (a crash, a power cut, aLogs closed): the next start leaves one whole version.
#[test]
fn a_start_after_a_break_in_the_swap() {
    let (dir, old, new) = (Folder::new("settle"), release("1.0.1"), release("1.0.2"));
    let (app, was, mark) = (dir.0.join("app"), dir.0.join("app.old"), dir.0.join("app.unproven"));
    let start = |knows: Option<&Release>| settle(&dir.0, knows.map(|r| &r.app), Duration::from_millis(300)).map_err(|p| p.code);
    // the state just after both renames
    let swapped = || {
        let _ = fs::remove_dir_all(&app);
        install(&dir.0, &old).unwrap();
        fs::rename(&app, &was).unwrap();
        install(&dir.0, &new).unwrap(); // (puts the old one back first, then updates)
        has(&dir.0, &new);
        let other = Folder::new("settle-old");
        install(&other.0, &old).unwrap();
        fs::rename(other.0.join("app"), &was).unwrap();
        fs::write(&mark, "").unwrap();
    };

    // between the two renames
    swapped();
    fs::rename(&app, dir.0.join("app.new")).unwrap();
    start(Some(&new)).unwrap();
    has(&dir.0, &old);
    // after them: whole, so it stays
    swapped();
    start(Some(&new)).unwrap();
    has(&dir.0, &new);
    // after them, with a file taken away, or with nothing to compare it with
    swapped();
    fs::remove_file(app.join(STUDIO_EXE)).unwrap();
    start(Some(&new)).unwrap();
    has(&dir.0, &old);
    swapped();
    start(None).unwrap();
    has(&dir.0, &old);
    // a file held open: nothing is deleted, the next start or install goes on
    swapped();
    fs::remove_file(app.join("version.json")).unwrap();
    let held = hold(&app.join(STUDIO_EXE));
    assert_eq!(start(Some(&new)), Err("in_use"));
    assert_eq!(install(&dir.0, &new), Err("in_use"));
    assert_eq!(wrong_files(&was, &old.app), 0);
    drop(held);
    start(Some(&new)).unwrap();
    has(&dir.0, &old);
    // checked, only the old one not deleted yet: it stays gone although the plug-in names another version by now
    swapped();
    fs::remove_file(&mark).unwrap();
    fs::remove_file(was.join(STUDIO_EXE)).unwrap();
    start(Some(&release("1.0.3"))).unwrap();
    has(&dir.0, &new);
}

/// An antivirus program takes a file of the new version away right after the swap, and holds another one for a while.
#[test]
fn a_file_taken_away_after_the_swap() {
    let (dir, old, new) = (Folder::new("taken"), release("1.0.1"), release("1.0.2"));
    install(&dir.0, &old).unwrap();
    let app = dir.0.join("app");
    std::thread::scope(|s| {
        s.spawn(|| {
            while read_version(&app.join(STUDIO_EXE)).version != new.app.version {
                std::thread::sleep(Duration::from_millis(1));
            }
            let held = hold(&app.join("MirrorseaStudio_Data/level0"));
            fs::remove_file(app.join(STUDIO_EXE)).unwrap();
            std::thread::sleep(Duration::from_millis(700));
            drop(held);
        });
        assert_eq!(install(&dir.0, &new), Err("blocked"));
    });
    has(&dir.0, &old);
}
