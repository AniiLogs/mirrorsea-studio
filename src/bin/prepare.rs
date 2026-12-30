//! Makes a new version of the plug-in from a new version of the app, and checks what goes out. Run in this repository's
//! folder, by .github/workflows (or by hand):
//!
//! - `prepare write <mirrorsea-studio.json> <the maker's CHANGELOG.md>`: app.json, plugin.json's version and
//!   CHANGELOG.md for that version. Prints the plug-in's new version, or nothing when app.json has it already;
//! - `prepare check [--release]`: whether app.json, plugin.json and CHANGELOG.md belong together; with `--release` also
//!   whether players could install the app with them (app.json's list of files is there);
//! - `prepare zip <the app's zip>`: whether that is the zip app.json names, by unpacking it as the launcher does;
//! - `prepare notes`: the patch notes of plugin.json's version.

use mirrorsea::app_info::{AppInfo, FileInfo, RELEASES, newer, numbers};
use mirrorsea::install::{hex, unpack};
use serde_json::Value;
use sha2::Digest;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["write", theirs, notes] => write(Path::new(theirs), Path::new(notes)),
        ["check"] => check(false),
        ["check", "--release"] => check(true),
        ["zip", zip] => check_zip(Path::new(zip)),
        ["notes"] => read("plugin.json").and_then(|p| version_of(&p)).and_then(|v| Ok(section(&read("CHANGELOG.md")?, &v).ok_or(format!("CHANGELOG.md has no patch notes for {v}"))?.into())),
        _ => Err("prepare write <mirrorsea-studio.json> <CHANGELOG.md> | check [--release] | zip <file> | notes".into()),
    };
    match done {
        Ok(say) => {
            println!("{say}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn read(path: impl AsRef<Path>) -> Result<String, String> {
    let path = path.as_ref();
    fs::read_to_string(path).map(|t| t.trim_start_matches('\u{feff}').replace("\r\n", "\n")).map_err(|e| format!("{}: {e}", path.display()))
}

fn app_json() -> Result<AppInfo, String> {
    serde_json::from_str(&read("app.json")?).map_err(|e| format!("app.json: {e}"))
}

fn version_of(plugin: &str) -> Result<String, String> {
    let v: Value = serde_json::from_str(plugin).map_err(|e| format!("plugin.json: {e}"))?;
    v["version"].as_str().filter(|v| numbers(v).is_some()).map(String::from).ok_or("plugin.json: version".into())
}

fn write(theirs: &Path, notes: &Path) -> Result<String, String> {
    let new = app_info(&read(theirs)?)?;
    let (old, plugin) = (app_json()?, read("plugin.json")?);
    if newer(&old.version, &new.version) {
        return Err(format!("{} is older than app.json's {}", new.version, old.version));
    }
    if new == old {
        return Ok(String::new());
    }
    if new.version == old.version && (&new.sha256, new.size) != (&old.sha256, old.size) {
        return Err(format!("the maker's {} is another file than app.json's of the same version: look at it before anything goes out", new.version));
    }
    let was = version_of(&plugin)?;
    // the list for a version whose zip app.json named already: the same version of the plug-in
    let version = if new.version == old.version { was.clone() } else { plugin_version(&new.version, &was)? };
    let log = changelog(&read("CHANGELOG.md")?, &read(notes)?, &old.version, &new.version, &version)?;
    fs::write("app.json", format!("{}\n", serde_json::to_string_pretty(&new).unwrap())).map_err(|e| e.to_string())?;
    fs::write("plugin.json", plugin.replacen(&format!("\"version\": \"{was}\""), &format!("\"version\": \"{version}\""), 1)).map_err(|e| e.to_string())?;
    fs::write("CHANGELOG.md", log).map_err(|e| e.to_string())?;
    check(true)?;
    Ok(version)
}

/// The app's own number, so both are the same to a player. Only when the plug-in had a release of its own in between
/// (a repair of the launcher), and the app's number isn't above it, the next one after that.
fn plugin_version(app: &str, was: &str) -> Result<String, String> {
    if newer(app, was) {
        return Ok(app.into());
    }
    let [a, b, c] = numbers(was).ok_or("plugin.json: version")?;
    Ok(format!("{a}.{b}.{}", c + 1))
}

/// The maker's mirrorsea-studio.json (`version`, `file`, `size`, `sha256`, `files`: each with its path, size and sha256)
/// as our app.json.
fn app_info(text: &str) -> Result<AppInfo, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("mirrorsea-studio.json: {e}"))?;
    let text = |v: &Value, k: &str| v[k].as_str().map(String::from).ok_or(format!("mirrorsea-studio.json: no {k}"));
    let size = |v: &Value| v["size"].as_u64().ok_or("mirrorsea-studio.json: no size".to_string());
    let one = |name: &str, f: &Value| Ok::<_, String>((name.replace('\\', "/"), FileInfo { size: size(f)?, sha256: text(f, "sha256")?.to_lowercase() }));
    let files: BTreeMap<String, FileInfo> = match &v["files"] {
        Value::Array(list) => {
            let name = |f: &Value| ["path", "name", "file"].iter().find_map(|k| f[*k].as_str().map(String::from)).ok_or("mirrorsea-studio.json: a file without a name".to_string());
            list.iter().map(|f| one(&name(f)?, f)).collect::<Result<_, _>>()?
        }
        Value::Object(map) => map.iter().map(|(n, f)| one(n, f)).collect::<Result<_, _>>()?,
        _ => return Err("mirrorsea-studio.json: no files".into()),
    };
    let (version, file) = (text(&v, "version")?, text(&v, "file")?);
    let info = AppInfo { url: format!("{RELEASES}v{version}/{file}"), version, file, size: size(&v)?, sha256: text(&v, "sha256")?.to_lowercase(), files };
    info.check().map(|()| info).map_err(|e| format!("mirrorsea-studio.json: {e}"))
}

/// The sections `## x.y.z` of patch notes, as (version, its text with the heading).
fn sections(log: &str) -> Vec<(&str, &str)> {
    let mut at: Vec<usize> = log.match_indices("\n## ").map(|(i, _)| i + 1).collect();
    at.extend(log.starts_with("## ").then_some(0));
    at.sort();
    at.iter().enumerate().map(|(n, &i)| {
        let part = &log[i..at.get(n + 1).copied().unwrap_or(log.len())];
        (part[3..].lines().next().unwrap_or("").trim(), part)
    }).collect()
}

/// A version's patch notes without the heading; none when there is nothing in them.
fn section<'a>(log: &'a str, version: &str) -> Option<&'a str> {
    let (_, part) = sections(log).into_iter().find(|(v, _)| *v == version)?;
    let text = part.split_once('\n')?.1.trim();
    (!text.is_empty()).then_some(text)
}

/// Our patch notes with the maker's of every version after `from`, up to `to`, on top; the newest under the plug-in's
/// own number. A number of theirs that a release of ours has already (a repair of the plug-in) can't head a second
/// section: those notes go under the newest.
fn changelog(ours: &str, theirs: &str, from: &str, to: &str, plugin: &str) -> Result<String, String> {
    if from == to {
        return Ok(ours.into());
    }
    if section(theirs, to).is_none() {
        return Err(format!("the maker's CHANGELOG.md has no patch notes for {to}"));
    }
    let (mut new, mut taken) = (String::new(), String::new());
    let mine: Vec<&str> = sections(ours).into_iter().map(|(v, _)| v).collect();
    for (v, part) in sections(theirs) {
        if v != to && newer(v, from) && !newer(v, to) {
            if mine.contains(&v) {
                taken += &format!("{}\n\n", part.split_once('\n').map_or("", |(_, text)| text).trim());
            } else {
                new += &format!("{}\n\n", part.trim_end());
            }
        }
    }
    let newest = sections(theirs).into_iter().find(|(v, _)| *v == to).map_or("", |(_, part)| part);
    new = format!("{}\n\n{taken}{new}", newest.replacen(to, plugin, 1).trim_end());
    let at = sections(ours).first().map_or(ours.len(), |(_, first)| first.as_ptr() as usize - ours.as_ptr() as usize);
    Ok(format!("{}{new}{}", &ours[..at], &ours[at..]))
}

fn check(release: bool) -> Result<String, String> {
    let (app, version) = (app_json()?, version_of(&read("plugin.json")?)?);
    app.check_zip().map_err(|e| format!("app.json: {e}"))?;
    if newer(&app.version, &version) {
        return Err(format!("plugin.json's version {version} is older than app.json's {}", app.version));
    }
    if section(&read("CHANGELOG.md")?, &version).is_none() {
        return Err(format!("CHANGELOG.md has no patch notes for {version}: a '## {version}' section that says what changed for players"));
    }
    match app.check() {
        Err(e) if release => Err(format!("app.json: {e}")),
        Err(e) => Ok(format!("plug-in {version}, app {}. NOT ready for a release: app.json: {e}", app.version)),
        Ok(()) => Ok(format!("plug-in {version}, app {} ({} files)", app.version, app.files.len())),
    }
}

fn check_zip(zip: &Path) -> Result<String, String> {
    let app = app_json()?;
    app.check().map_err(|e| format!("app.json: {e}"))?;
    let bytes = fs::read(zip).map_err(|e| format!("{}: {e}", zip.display()))?;
    let sha = hex(&sha2::Sha256::digest(&bytes));
    if (bytes.len() as u64, &sha) != (app.size, &app.sha256) {
        return Err(format!("{} bytes, sha256 {sha}: not the zip app.json names", bytes.len()));
    }
    let dir = std::env::temp_dir().join(format!("mirrorsea-check-{}", std::process::id()));
    let done = unpack(zip, &dir, &app, &|_, _| Ok(()));
    let version = mirrorsea::places::read_version(&dir.join(mirrorsea::app_info::STUDIO_EXE)).version;
    let _ = fs::remove_dir_all(&dir);
    done.map_err(|p| format!("{}: {}", p.code, p.detail))?;
    if version != app.version {
        return Err(format!("its version.json says {version:?}"));
    }
    Ok(format!("{}: {} files, as listed", app.file, app.files.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_go_with_the_app() {
        assert_eq!(plugin_version("1.0.1960", "1.0.1955").unwrap(), "1.0.1960");
        assert_eq!(plugin_version("1.0.1956", "1.0.1956").unwrap(), "1.0.1957", "a repair of ours took the number");
    }

    #[test]
    fn the_makers_list_in_either_shape() {
        let sha = "A".repeat(64);
        let json = |files: String| format!(r#"{{"version": "1.0.2", "build": 2, "file": "a-1.0.2.zip", "size": 5, "sha256": "{sha}", "exe": "MirrorseaStudio.exe", "files": {files}}}"#);
        let list = app_info(&json(format!(r#"[{{"path": "MirrorseaStudio.exe", "size": 3, "sha256": "{sha}"}}, {{"path": "D\\a", "size": 4, "sha256": "{sha}"}}]"#))).unwrap();
        let map = app_info(&json(format!(r#"{{"MirrorseaStudio.exe": {{"size": 3, "sha256": "{sha}"}}, "D/a": {{"size": 4, "sha256": "{sha}"}}}}"#))).unwrap();
        assert_eq!(list, map);
        assert_eq!((list.unpacked(), list.url.as_str()), (7, "https://github.com/FishboyAbzu/mirrorsea-studio/releases/download/v1.0.2/a-1.0.2.zip"));
        assert!(app_info(&json("[]".into())).is_err() && app_info(&json("3".into())).is_err());
        assert!(app_info(&json(format!(r#"[{{"path": "../MirrorseaStudio.exe", "size": 3, "sha256": "{sha}"}}]"#))).is_err());
    }

    #[test]
    fn patch_notes_of_every_version_in_between() {
        let ours = "# Notes\n\nHead.\n\n## 1.0.5\n\n- ours\n\n## 1.0.1\n\n- old\n";
        let theirs = "# Theirs\n\n## 1.0.9\n\n- nine\n\n## 1.0.7\n- seven\n\n## 1.0.5\n\n- five\n";
        let new = changelog(ours, theirs, "1.0.5", "1.0.9", "1.0.10").unwrap();
        assert_eq!(new, "# Notes\n\nHead.\n\n## 1.0.10\n\n- nine\n\n## 1.0.7\n- seven\n\n## 1.0.5\n\n- ours\n\n## 1.0.1\n\n- old\n");
        assert_eq!(section(&new, "1.0.7"), Some("- seven"));
        let new = changelog(&ours.replace("1.0.5", "1.0.7"), theirs, "1.0.5", "1.0.9", "1.0.9").unwrap();
        assert_eq!((section(&new, "1.0.9"), new.matches("## 1.0.7").count(), section(&new, "1.0.7")), (Some("- nine\n\n- seven"), 1, Some("- ours")));
        assert!(section(&new, "1.0").is_none() && changelog(ours, theirs, "1.0.5", "1.0.8", "1.0.8").is_err());
    }
}
