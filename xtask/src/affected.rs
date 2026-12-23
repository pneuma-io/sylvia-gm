//! `cargo xtask affected [BASE]`: the `docs/rust-port/check.sh` parts a change needs.
//!
//! The change is every file that differs between BASE (default `origin/main`) and the working
//! tree: the branch's commits since it left BASE, then staged, unstaged and untracked files. A file
//! in a workspace crate marks that crate; the crates built on it (normal and build dependencies,
//! from `cargo metadata`) are marked too, and a crate that only tests with a marked one (a dev
//! dependency) has its tests run. The parts follow from the marked crates and the other folders
//! touched. A file this mapping doesn't know selects every part.
//!
//! It prints the parts on one line, for `docs/rust-port/check.sh --part $(cargo xtask affected)`,
//! and what it marked on standard error.

use std::collections::BTreeSet;
use std::path::Path;

use crate::deps::{workspace, Edge, Kind, Workspace};
use crate::util::{git, Result};

/// check.sh's parts, in the order it runs them.
const PARTS: [&str; 29] = [
    "lint",
    "release-inputs",
    "tests-sylvia-base",
    "tests-sylvia-domain",
    "tests-sylvia-engine",
    "tests-sylvia-store",
    "tests-sylvia-app",
    "tests-sylvia-commands",
    "tests-sylvia-provider",
    "tests-sylvia-agent",
    "tests-sylvia-owner",
    "tests-sylvia-lab",
    "tests-sylvia-compare",
    "tests-sylvia-update-signing",
    "tests-xtask",
    "srd-scenarios-1",
    "srd-scenarios-2",
    "srd-scenarios-3",
    "action-guarantee-1",
    "action-guarantee-2",
    "action-guarantee-3",
    "try-everything-sample",
    "try-everything-complete",
    "update-vectors",
    "desktop",
    "sessions",
    "browser",
    "frontend",
    "lab",
];

/// The owner's own tests beyond `cargo test`: they run whenever its tests would.
const OWNER_TESTS: [&str; 8] = [
    "srd-scenarios-1",
    "srd-scenarios-2",
    "srd-scenarios-3",
    "action-guarantee-1",
    "action-guarantee-2",
    "action-guarantee-3",
    "try-everything-sample",
    "update-vectors",
];

/// Parts only the whole run (or a hand) asks for: no change selects them, but for the Lab's own
/// files, which select `lab`. That part needs a C compiler for the browser, so a change to a crate
/// the page runs doesn't select it.
const WHOLE_RUN_ONLY: [&str; 2] = ["try-everything-complete", "lab"];

/// The Combat Lab's own files.
const LAB_FILES: [&str; 4] = ["lab/", "crates/sylvia-lab/", "xtask/src/lab.rs", "tests/lab_"];

/// The parts that run the built owner, host or comparison tool.
const RUNS_BINARIES: [&str; 4] = ["release-inputs", "desktop", "sessions", "browser"];

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let base = match arguments {
        [] => "origin/main",
        [base] if !base.starts_with('-') => base.as_str(),
        _ => {
            eprintln!("usage: cargo xtask affected [BASE]");
            return 2;
        }
    };
    let result = changed_files(root, base).and_then(|files| Ok((workspace(root)?, files)));
    let (workspace, files) = match result {
        Ok(found) => found,
        Err(problem) => {
            eprintln!("affected: {problem}");
            return 1;
        }
    };
    let selection = select(&workspace, &files);
    eprintln!("affected: {} changed files since {base}", files.len());
    if !selection.built.is_empty() {
        eprintln!("affected: crates built on the change: {}", join(&selection.built));
    }
    if let Some(file) = &selection.unknown {
        eprintln!("affected: {file} is outside the mapping, so every part runs");
    }
    println!("{}", join(&selection.parts));
    0
}

fn join<'a>(items: impl IntoIterator<Item = &'a String>) -> String {
    items.into_iter().map(String::as_str).collect::<Vec<_>>().join(" ")
}

fn changed_files(root: &Path, base: &str) -> Result<BTreeSet<String>> {
    let range = format!("{base}...HEAD");
    let mut files = BTreeSet::new();
    for listing in [
        git(root, &["diff", "--name-only", "--no-renames", &range])?,
        git(root, &["diff", "--name-only", "--no-renames", "HEAD"])?,
        git(root, &["ls-files", "--others", "--exclude-standard"])?,
    ] {
        files.extend(listing.lines().filter(|line| !line.is_empty()).map(str::to_owned));
    }
    Ok(files)
}

struct Selection {
    /// The crates whose build changes, in name order.
    built: BTreeSet<String>,
    /// The first file the mapping doesn't know, if any.
    unknown: Option<String>,
    /// The parts to run, in check.sh's order.
    parts: Vec<String>,
}

fn select(workspace: &Workspace, files: &BTreeSet<String>) -> Selection {
    let mut changed = BTreeSet::new();
    let mut parts: BTreeSet<&str> = BTreeSet::new();
    let mut unknown = None;
    for file in files {
        if let Some(name) = crate_of(workspace, file) {
            changed.insert(name.to_owned());
        } else if let Some(file_parts) = outside_crates(file) {
            parts.extend(file_parts);
        } else if unknown.is_none() {
            unknown = Some(file.clone());
        }
    }
    let built = built_on(&workspace.edges, &changed);
    let tested: BTreeSet<String> = workspace
        .edges
        .iter()
        .filter(|edge| edge.kind == Kind::Dev && built.contains(&edge.to))
        .map(|edge| edge.from.clone())
        .collect();
    for name in built.iter().chain(&tested) {
        parts.insert(
            PARTS.iter().find(|part| part.strip_prefix("tests-") == Some(name)).copied().unwrap_or("lint"),
        );
    }
    if tested.contains("sylvia-owner") || built.contains("sylvia-owner") {
        parts.extend(OWNER_TESTS);
    }
    if built.contains("sylvia-owner") {
        parts.extend(RUNS_BINARIES);
    }
    if built.contains("sylvia-compare") {
        parts.extend(["sessions", "browser"]);
    }
    if built.contains("xtask") {
        parts.insert("release-inputs");
    }
    if !files.is_empty() {
        parts.insert("lint");
    }
    if unknown.is_some() {
        parts.extend(PARTS);
    }
    parts.retain(|part| !WHOLE_RUN_ONLY.contains(part));
    if files.iter().any(|file| LAB_FILES.iter().any(|place| file.starts_with(place))) {
        parts.extend(["lab", "frontend"]);
    }
    let parts = PARTS.iter().filter(|part| parts.contains(*part)).map(|part| (*part).to_owned()).collect();
    Selection { built, unknown, parts }
}

/// The workspace crate whose folder holds `file`; the deepest one wins.
fn crate_of<'a>(workspace: &'a Workspace, file: &str) -> Option<&'a str> {
    workspace
        .crates
        .iter()
        .filter(|(_, folder)| file.strip_prefix(folder.as_str()).is_some_and(|rest| rest.starts_with('/')))
        .max_by_key(|(_, folder)| folder.len())
        .map(|(name, _)| name.as_str())
}

/// The parts a file outside the workspace crates needs, or `None` when the mapping doesn't know it.
fn outside_crates(file: &str) -> Option<Vec<&'static str>> {
    let (top, rest) = file.split_once('/').unwrap_or((file, ""));
    match top {
        "src-tauri" if rest.starts_with("frontend/") => {
            Some(vec!["release-inputs", "desktop", "sessions", "browser", "frontend"])
        }
        "lab" => Some(vec![]),
        "src-tauri" => Some(vec!["release-inputs", "desktop", "sessions", "browser"]),
        // Node tests and their packages; the fixtures under tests/ feed crate tests and are unknown.
        "tests" if !rest.contains('/') => Some(vec!["browser", "frontend"]),
        // The ratchet reads docs; check.sh itself is unknown.
        "docs" if file != "docs/rust-port/check.sh" => Some(vec![]),
        "COPYRIGHT" | "LICENSE" | "dependency-notices.txt" | "licenses" => Some(vec!["release-inputs"]),
        _ if !file.contains('/') && file.ends_with(".md") => Some(vec![]),
        _ => None,
    }
}

/// `start` and every crate built on one of them (a normal or build dependency), then on those, and
/// so on.
fn built_on(edges: &BTreeSet<Edge>, start: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = start.clone();
    let mut pending: Vec<String> = start.iter().cloned().collect();
    while let Some(name) = pending.pop() {
        for edge in edges.iter().filter(|edge| edge.to == name && edge.kind != Kind::Dev) {
            if found.insert(edge.from.clone()) {
                pending.push(edge.from.clone());
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn workspace() -> Workspace {
        let crates: BTreeMap<String, String> = [
            ("sylvia-base", "crates/sylvia-base"),
            ("sylvia-update-signing", "crates/sylvia-update-signing"),
            ("sylvia-owner", "crates/sylvia-owner"),
            ("sylvia-compare", "crates/sylvia-compare"),
            ("xtask", "xtask"),
        ]
        .into_iter()
        .map(|(name, folder)| (name.to_owned(), folder.to_owned()))
        .collect();
        let edge = |from: &str, to: &str, kind| Edge { from: from.to_owned(), to: to.to_owned(), kind };
        let edges = [
            edge("sylvia-update-signing", "sylvia-base", Kind::Normal),
            edge("sylvia-owner", "sylvia-base", Kind::Normal),
            edge("sylvia-owner", "sylvia-update-signing", Kind::Dev),
            edge("sylvia-compare", "sylvia-base", Kind::Normal),
            edge("xtask", "sylvia-owner", Kind::Normal),
            edge("xtask", "sylvia-update-signing", Kind::Normal),
        ]
        .into();
        Workspace { crates, edges }
    }

    fn parts(files: &[&str]) -> Vec<String> {
        select(&workspace(), &files.iter().map(|file| (*file).to_owned()).collect()).parts
    }

    #[test]
    fn nothing_changed_runs_nothing() {
        assert!(parts(&[]).is_empty());
    }

    #[test]
    fn a_dev_dependency_runs_its_dependents_tests_only() {
        assert_eq!(
            parts(&["crates/sylvia-update-signing/src/lib.rs"]),
            [
                "lint",
                "release-inputs",
                "tests-sylvia-owner",
                "tests-sylvia-update-signing",
                "tests-xtask",
                "srd-scenarios-1",
                "srd-scenarios-2",
                "srd-scenarios-3",
                "action-guarantee-1",
                "action-guarantee-2",
                "action-guarantee-3",
                "try-everything-sample",
                "update-vectors",
            ]
        );
    }

    #[test]
    fn a_base_change_reaches_everything_built_on_it() {
        let selected = parts(&["crates/sylvia-base/src/lib.rs"]);
        for part in
            ["tests-sylvia-base", "tests-sylvia-owner", "tests-xtask", "sessions", "desktop", "browser"]
        {
            assert!(selected.iter().any(|name| name == part), "{part} missing from {selected:?}");
        }
        assert!(!selected.iter().any(|name| name == "frontend"));
    }

    #[test]
    fn folders_outside_the_crates() {
        assert_eq!(parts(&["docs/design/engine-actions.md", "AGENTS.md"]), ["lint"]);
        assert_eq!(
            parts(&["src-tauri/frontend/app.js"]),
            ["lint", "release-inputs", "desktop", "sessions", "browser", "frontend"]
        );
        assert_eq!(parts(&["tests/frontend_settings.test.cjs"]), ["lint", "browser", "frontend"]);
        assert_eq!(parts(&["lab/page/lab.js"]), ["lint", "frontend", "lab"]);
        let selectable: Vec<&str> = PARTS.into_iter().filter(|part| !WHOLE_RUN_ONLY.contains(part)).collect();
        assert_eq!(parts(&["tests/fixtures/one.json"]), selectable);
        assert_eq!(parts(&["docs/rust-port/check.sh"]), selectable);
        assert_eq!(parts(&["Cargo.lock"]), selectable);
    }

    /// Every part check.sh weighs is one this mapping can name, and no other.
    #[test]
    fn the_parts_are_check_sh_parts() {
        let script = std::fs::read_to_string(crate::util::root().join("docs/rust-port/check.sh")).unwrap();
        let weights = script.split("declare -A WEIGHT=(").nth(1).unwrap().split("\n)").next().unwrap();
        let names: BTreeSet<&str> =
            weights.split('[').skip(1).map(|item| item.split(']').next().unwrap()).collect();
        assert_eq!(names, PARTS.into_iter().collect());
    }
}
