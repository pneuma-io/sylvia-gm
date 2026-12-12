//! `cargo xtask audit`: the RustSec advisories that apply to the locked dependencies, as a report.
//!
//! It runs `cargo audit` over `Cargo.lock` (the workspace) and `src-tauri/Cargo.lock` (the desktop
//! host) and prints each advisory: vulnerabilities, and the unmaintained, unsound and yanked
//! warnings. Findings never fail it. It fails only when cargo-audit can't run: missing, another
//! version than `CARGO_AUDIT_VERSION`, or no readable report (it could not fetch the advisory
//! database, for example).
//!
//! check.sh doesn't run it: the advisory database changes daily, and a check must give the same
//! answer for the same commit. The Linux release checklist runs it for each release candidate, as
//! its own boat.dev job (xtask/README.md), and each finding becomes a GitHub issue.

use std::path::Path;
use std::process::{Command, Stdio};

use serde_json::Value;

/// The cargo-audit release whose JSON report this reads (`cargo install --locked --version`).
const CARGO_AUDIT_VERSION: &str = "0.22.2";
const LOCKFILES: [&str; 2] = ["Cargo.lock", "src-tauri/Cargo.lock"];

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask audit");
        return 2;
    }
    if let Err(message) = installed_version() {
        eprintln!("audit: {message}");
        eprintln!(
            "audit: install it with `cargo install --locked --version {CARGO_AUDIT_VERSION} cargo-audit`"
        );
        return 1;
    }
    let mut total = 0;
    for lockfile in LOCKFILES {
        let report = match report(root, lockfile) {
            Ok(report) => report,
            Err(message) => {
                eprintln!("audit: {lockfile}: {message}");
                return 1;
            }
        };
        let findings = findings(&report);
        let packages = report["lockfile"]["dependency-count"].as_u64().unwrap_or(0);
        println!("{lockfile}: {} findings in {packages} locked packages", findings.len());
        for finding in &findings {
            println!("  {finding}");
        }
        total += findings.len();
    }
    println!("audit: {total} findings (cargo-audit {CARGO_AUDIT_VERSION}); a report, not a check");
    0
}

fn installed_version() -> Result<(), String> {
    let output = Command::new("cargo")
        .args(["audit", "--version"])
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cargo could not start: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let version = text.split_whitespace().last().unwrap_or_default();
    if !output.status.success() || version.is_empty() {
        return Err("cargo-audit is not installed".into());
    }
    if version != CARGO_AUDIT_VERSION {
        return Err(format!("cargo-audit is {version}, not {CARGO_AUDIT_VERSION}"));
    }
    Ok(())
}

/// cargo-audit's JSON report for one lockfile. It exits 1 when it finds a vulnerability, so the
/// exit status says nothing about whether it ran; the report does.
fn report(root: &Path, lockfile: &str) -> Result<Value, String> {
    let output = Command::new("cargo")
        .args(["audit", "--json", "--file", lockfile])
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .map_err(|error| format!("cargo audit could not start: {error}"))?;
    let report: Value = serde_json::from_slice(&output.stdout).map_err(|_| {
        format!(
            "cargo audit wrote no report ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )
    })?;
    if !report["vulnerabilities"]["list"].is_array() {
        return Err("cargo audit's report has no vulnerability list".into());
    }
    Ok(report)
}

/// One line per finding: the kind, the advisory, the locked package, the title and the fix.
fn findings(report: &Value) -> Vec<String> {
    let mut lines = Vec::new();
    for entry in report["vulnerabilities"]["list"].as_array().into_iter().flatten() {
        lines.push(finding("vulnerability", entry));
    }
    let warnings = report["warnings"].as_object().into_iter().flatten();
    for (kind, entries) in warnings {
        for entry in entries.as_array().into_iter().flatten() {
            lines.push(finding(kind, entry));
        }
    }
    lines
}

fn finding(kind: &str, entry: &Value) -> String {
    let text = |value: &Value| value.as_str().unwrap_or("?").to_owned();
    let package = format!("{} {}", text(&entry["package"]["name"]), text(&entry["package"]["version"]));
    let advisory = &entry["advisory"];
    if advisory.is_null() {
        return format!("{kind}: {package}");
    }
    let patched: Vec<String> =
        entry["versions"]["patched"].as_array().into_iter().flatten().map(text).collect();
    let fix = if patched.is_empty() {
        "no fixed release".to_owned()
    } else {
        format!("fixed in {}", patched.join(", "))
    };
    format!(
        "{kind}: {} {package}: {} ({fix}; {})",
        text(&advisory["id"]),
        text(&advisory["title"]),
        format_args!("https://rustsec.org/advisories/{}", text(&advisory["id"])),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_vulnerability_and_warning_is_a_line() {
        let report = json!({
            "vulnerabilities": {"list": [{
                "advisory": {"id": "RUSTSEC-2026-0001", "title": "A bug"},
                "package": {"name": "crate-a", "version": "1.0.0"},
                "versions": {"patched": [">=1.0.1"]},
            }]},
            "warnings": {
                "unmaintained": [{
                    "advisory": {"id": "RUSTSEC-2026-0002", "title": "Unmaintained"},
                    "package": {"name": "crate-b", "version": "0.1.0"},
                    "versions": {"patched": []},
                }],
                "yanked": [{"advisory": null, "package": {"name": "crate-c", "version": "2.0.0"}}],
            },
        });
        assert_eq!(
            findings(&report),
            [
                "vulnerability: RUSTSEC-2026-0001 crate-a 1.0.0: A bug (fixed in >=1.0.1; \
                 https://rustsec.org/advisories/RUSTSEC-2026-0001)",
                "unmaintained: RUSTSEC-2026-0002 crate-b 0.1.0: Unmaintained (no fixed release; \
                 https://rustsec.org/advisories/RUSTSEC-2026-0002)",
                "yanked: crate-c 2.0.0",
            ]
        );
    }
}
