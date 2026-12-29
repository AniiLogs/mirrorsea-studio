//! What the page can offer, from what is there.

use crate::app_info::{AppInfo, newer};
use crate::places::{Place, Version};

/// The one thing the page offers beside "Open": "install", "update", "repair" (files are missing), "own_update" (the
/// player installed the app; a newer one is out) or nothing.
pub fn offer(place: &Place, found: bool, installed: &Version, damaged: bool, app: &AppInfo) -> Option<&'static str> {
    if !found {
        return Some("install");
    }
    if !place.ours {
        return (!installed.version.is_empty() && newer(&app.version, &installed.version)).then_some("own_update");
    }
    // ("plugin": a copy in the plug-in's own folder came with it and is never written to)
    if place.name == "plugin" {
        return None;
    }
    if newer(&app.version, &installed.version) {
        return Some("update");
    }
    damaged.then_some("repair")
}

/// Whether an install may start. A copy the player installed stays theirs: a second one beside it only when they said so
/// (`beside`), and never when it couldn't be used (the folder in the settings comes first).
pub fn may_install(place: &Place, found: bool, beside: bool) -> bool {
    !found || (place.ours && place.name != "plugin") || (beside && !place.ours && place.name != "settings")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &'static str) -> Place {
        Place { name, exe: "x".into(), ours: matches!(name, "data" | "plugin") }
    }

    #[test]
    fn what_is_offered() {
        let app = AppInfo { version: "1.0.20".into(), file: String::new(), url: String::new(), size: 0, sha256: String::new(), files: Default::default() };
        let v = |s: &str| Version { version: s.into(), build: 0 };
        for (place, found, version, damaged, want) in [
            ("data", false, "", false, Some("install")),
            ("data", true, "1.0.9", false, Some("update")),
            ("data", true, "1.0.9", true, Some("update")),
            ("data", true, "1.0.20", false, None),
            ("data", true, "1.0.20", true, Some("repair")),
            ("data", true, "", false, Some("update")),
            ("data", true, "1.0.21", false, None),
            ("setup", true, "1.0.9", false, Some("own_update")),
            ("installed", true, "1.0.20", false, None),
            ("settings", true, "", false, None),
            ("plugin", true, "1.0.9", false, None),
        ] {
            assert_eq!(offer(&at(place), found, &v(version), damaged, &app), want, "{place} {version}");
        }
    }

    #[test]
    fn a_second_copy_only_when_asked() {
        assert!(may_install(&at("data"), false, false) && may_install(&at("data"), true, false));
        assert!(!may_install(&at("setup"), true, false) && may_install(&at("setup"), true, true));
        assert!(!may_install(&at("settings"), true, true) && !may_install(&at("plugin"), true, true));
    }
}
