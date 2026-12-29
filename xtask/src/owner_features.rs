//! `cargo xtask owner-features`: the shipped owner carries no test tooling.
//!
//! The owner's dependency graph without dev-dependencies must not enable any feature that exists
//! only for tests, nor depend on the release-signing crate (the shipped owner verifies update
//! signatures but never signs).

use std::path::Path;
use std::process::Command;

use crate::util::{capture, Result};

/// `(crate, feature)`: test-only features of the owner's dependencies.
const DEPENDENCY_TEST_FEATURES: [(&str, &str); 5] = [
    ("sylvia-engine", "vector-hooks"),
    ("sylvia-store", "read-meter"),
    ("sylvia-provider", "test-trust"),
    ("sylvia-agent", "replay-041"),
    ("ed25519-dalek", "pkcs8"),
];

/// Test-only features of the owner itself.
const OWNER_TEST_FEATURES: [&str; 5] =
    ["browser-hooks", "fault-plan", "fixed-ids", "reference-version", "session-updates"];

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask owner-features");
        return 2;
    }
    match check(root) {
        Ok(problems) if problems.is_empty() => {
            println!("owner-features: the shipped owner enables no test tooling");
            0
        }
        Ok(problems) => {
            for problem in problems {
                println!("{problem}");
            }
            1
        }
        Err(error) => {
            eprintln!("owner-features: {error}");
            1
        }
    }
}

fn tree(root: &Path, arguments: &[&str]) -> Result<String> {
    capture(Command::new("cargo").current_dir(root).arg("tree").args(["-p", "sylvia-owner"]).args(arguments))
}

fn check(root: &Path) -> Result<Vec<String>> {
    let mut problems = Vec::new();
    let graph = tree(root, &["-e", "normal,build", "--prefix", "none"])?;
    if graph.lines().any(|line| line.starts_with("sylvia-update-signing ")) {
        problems.push("the shipped sylvia-owner depends on sylvia-update-signing".to_owned());
    }
    for (dependency, feature) in DEPENDENCY_TEST_FEATURES {
        if !graph.lines().any(|line| line.starts_with(&format!("{dependency} "))) {
            continue;
        }
        let features = tree(root, &["-e", "features,no-dev", "-i", dependency])?;
        if features.contains(&format!("feature \"{feature}\"")) {
            problems.push(format!("the shipped sylvia-owner enables {dependency}'s {feature} feature"));
        }
    }
    // `-i sylvia-owner` prints the root crate's own features, which a plain `-p` tree leaves out.
    let own = tree(root, &["-i", "sylvia-owner", "-e", "features,no-dev"])?;
    for feature in OWNER_TEST_FEATURES {
        if own.contains(&format!("feature \"{feature}\"")) {
            problems.push(format!("the shipped sylvia-owner enables its {feature} feature"));
        }
    }
    Ok(problems)
}
