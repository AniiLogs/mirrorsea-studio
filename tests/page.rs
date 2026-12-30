//! The page has words for everything the launcher can say, and brings along everything it shows.

use mirrorsea::problem::CODES;
use std::fs;
use std::path::Path;

fn read(f: &str) -> String {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(f)).unwrap()
}

#[test]
fn words_for_every_problem_and_step() {
    let js = read("page/alogs.js");
    let part = |name: &str| js.split_once(&format!("const {name} = {{")).unwrap().1.split_once("\n  };").unwrap().0.to_string();
    let (problems, steps) = (part("PROBLEMS"), part("STEPS"));
    for code in CODES {
        assert!(problems.contains(&format!("\n    {code}: [")), "{code}");
    }
    for step in ["download", "check", "unpack", "close", "swap"] {
        assert!(steps.contains(&format!("\n    {step}: ")), "{step}");
    }
    for offer in ["install", "update", "repair", "own_update"] {
        assert!(js.contains(&format!("case \"{offer}\"")), "{offer}");
    }
}

#[test]
fn every_part_the_script_uses_is_on_the_page() {
    let (js, html) = (read("page/alogs.js"), read("page/index.html"));
    for call in ["$(\"", "button(\""] {
        for id in js.split(call).skip(1).map(|t| t.split('"').next().unwrap()) {
            assert!(html.contains(&format!("id=\"{id}\"")), "{id}");
        }
    }
}

#[test]
fn nothing_from_the_internet_and_nothing_missing() {
    let plugin: serde_json::Value = serde_json::from_str(&read("plugin.json")).unwrap();
    for page in ["page", "settings"] {
        let page = Path::new(env!("CARGO_MANIFEST_DIR")).join(plugin[page].as_str().unwrap());
        let html = fs::read_to_string(&page).unwrap();
        for what in ["src=\"", "href=\""] {
            for file in html.split(what).skip(1).map(|t| t.split('"').next().unwrap()) {
                assert!(page.with_file_name(file).is_file(), "{file}");
            }
        }
    }
    assert_eq!(plugin["exe"], "mirrorsea-launcher.exe");
}
