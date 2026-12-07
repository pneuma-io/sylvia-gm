//! Compare sylvia_app::path_guardrail with the frozen Python's `PathGuardrail`, on this platform.
//!
//! Regenerate with `tests/vectors/generate_guardrail_vectors.py` on each platform (needs the
//! snapshot's Python): Windows writes `guardrail_vectors.windows.json`, Linux
//! `guardrail_vectors.linux.json`.

use std::path::{Path, PathBuf};
use sylvia_app::path_guardrail::PathGuardrail;
use sylvia_base::{json, Json};

#[cfg(windows)]
const VECTORS: &str = include_str!("vectors/guardrail_vectors.windows.json");
#[cfg(not(windows))]
const VECTORS: &str = include_str!("vectors/guardrail_vectors.linux.json");

/// A symbolic link, as the generator's `os.symlink` makes one where the platform allows it.
#[cfg(unix)]
fn link(target: &str, path: &Path) {
    std::os::unix::fs::symlink(target, path).unwrap();
}

#[cfg(not(unix))]
fn link(target: &str, path: &Path) {
    panic!("the Windows vectors record no links, but asked for {} -> {target}", path.display());
}

/// The generator's `build(base)`: the project tree, the outside folder and any links.
fn build(base: &Path, vectors: &Json) -> PathBuf {
    let root = base.join("project");
    for dir in vectors["dirs"].as_array().unwrap() {
        std::fs::create_dir_all(root.join(dir.as_str().unwrap())).unwrap();
    }
    for file in vectors["files"].as_array().unwrap() {
        std::fs::write(root.join(file.as_str().unwrap()), "x").unwrap();
    }
    std::fs::create_dir_all(base.join("outside")).unwrap();
    std::fs::write(base.join("outside").join("x.txt"), "x").unwrap();
    for name in vectors["links"].as_array().unwrap() {
        let name = name.as_str().unwrap();
        link(vectors["link_targets"][name].as_str().unwrap(), &root.join(name));
    }
    root
}

#[test]
fn guardrail_matches_python_on_this_platform() {
    let vectors = json::loads(VECTORS).unwrap();
    let base = std::env::temp_dir().join(format!("sylvia-guardrail-rust-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let root = build(&base, &vectors);
    let guardrail = PathGuardrail::new(&root);
    let root_text = guardrail.allowed_root().to_owned();
    let separator = if cfg!(windows) { '\\' } else { '/' };
    let parent_text = root_text[..root_text.rfind(separator).unwrap()].to_owned();
    let mask = |text: &str| {
        text.replace(&root_text, "<ROOT>")
            .replace(&root_text.to_uppercase(), "<ROOT-UPPER>")
            .replace(&parent_text, "<PARENT>")
            .replace(&parent_text.to_uppercase(), "<PARENT-UPPER>")
    };
    let expand = |raw: &str| {
        raw.replace("<ABSROOT-UPPER>", &root_text.to_uppercase())
            .replace("<ABSROOT>", &root_text)
            .replace("<ABSPARENT>", &parent_text)
    };
    // The Windows vectors were recorded with the temp folder on C:, and four cases name that
    // drive (`C:relative.md`, and `/absolute.md` resolving to `C:bsolute.md`). Map it to the
    // drive this tree was built on, so the test holds wherever TEMP is (#763).
    let drive = match root_text.as_bytes() {
        [letter, b':', ..] if cfg!(windows) && letter.is_ascii_alphabetic() => root_text[..2].to_uppercase(),
        _ => String::new(),
    };
    let on_drive = |text: &str| {
        if drive.is_empty() || drive == "C:" {
            text.to_owned()
        } else {
            text.replace("C:", &drive)
        }
    };
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    for case in cases {
        let raw = on_drive(case["raw"].as_str().unwrap());
        let raw = raw.as_str();
        let expected = json::loads(&on_drive(&json::dumps(&case["outcome"], json::Dump::DEFAULT))).unwrap();
        let for_write = case["for_write"].as_bool().unwrap();
        let actual = match guardrail.validate(&expand(raw), for_write) {
            Ok(resolved) => Json::from(vec![Json::from("ok"), Json::from(mask(&resolved.to_string_lossy()))]),
            Err(error) => Json::from(vec![
                Json::from("blocked"),
                Json::from(mask(&error.to_string())),
                Json::from(mask(&error.resolved)),
                Json::from(error.reason.as_str()),
            ]),
        };
        if actual != expected {
            failures.push(format!("{raw:?} write={for_write}: python {expected}, rust {actual}"));
        }
    }
    let _ = std::fs::remove_dir_all(&base);
    assert!(
        failures.is_empty(),
        "{} of {} differ: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(8)]
    );
}
