//! `cargo xtask ruleset check [PACKAGE...] [--counts]`: the ruleset check's findings for package
//! archives (`.sylvia-gm-package`) or Builder ruleset sources (`ruleset-source.yaml`), or, with no
//! package named, for every ruleset the app bundles.
//!
//! Each finding is printed as `file:line path: message`, then what to change. A bundled ruleset's
//! findings name its files in the repository: the runtime under the folder whose
//! `package-record.json` (or `*-package-record.json`) has the package's id, and that record.
//! `--counts` prints only each package's count per rule. The command fails when there is any
//! finding.
//!
//! `cargo xtask ruleset check --ratchet [--update]` holds the bundled rulesets' findings to their
//! `ruleset-check <package>:<rule> <count>` lines in `xtask/ratchet.txt` (part `lint` runs it). A
//! count above its line fails. So does one below it, until `--update` records it, so the lines
//! always say what the check finds and a count can never rise back.

use crate::ratchet::{read_ratchet, record_computed, RATCHET};
use crate::util::{error, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::package_runtime::PACKAGE_RUNTIME_PATH;
use sylvia_app::ruleset_check::{check_package, counts_by_rule, locate_record_lines, PACKAGE_RECORD_PATH};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_archive::{admit_package_archive, AdmittedPackageArchive};

const USAGE: &str =
    "usage: cargo xtask ruleset check [PACKAGE...] [--counts]\n       cargo xtask ruleset check --ratchet [--update]";

/// The ratchet measure of the bundled rulesets' findings.
const MEASURE: &str = "ruleset-check";

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if arguments.iter().any(|argument| argument == "--ratchet") {
        let update = match arguments {
            [check, ratchet] if check == "check" && ratchet == "--ratchet" => false,
            [check, a, b]
                if check == "check"
                    && [a.as_str(), b.as_str()].contains(&"--ratchet")
                    && [a.as_str(), b.as_str()].contains(&"--update") =>
            {
                true
            }
            _ => {
                eprintln!("{USAGE}");
                return 2;
            }
        };
        return match ratchet(root, update) {
            Ok(true) => 0,
            Ok(false) => 1,
            Err(failure) => {
                eprintln!("ruleset check: {failure}");
                1
            }
        };
    }
    let (counts, packages): (Vec<&String>, Vec<&String>) =
        arguments.iter().skip(1).partition(|argument| *argument == "--counts");
    if arguments.first().map(String::as_str) != Some("check") || packages.iter().any(|p| p.starts_with("--"))
    {
        eprintln!("{USAGE}");
        return 2;
    }
    match run(root, &packages, !counts.is_empty()) {
        Ok(0) => 0,
        Ok(_) => 1,
        Err(failure) => {
            eprintln!("ruleset check: {failure}");
            1
        }
    }
}

/// One checked archive: what it was read from, and its findings.
pub(crate) struct Checked {
    pub source: String,
    /// Every package of the archive, those without findings included.
    pub packages: Vec<String>,
    pub findings: Vec<RulesetDiagnostic>,
}

impl Checked {
    fn new(source: String, admitted: &AdmittedPackageArchive, findings: Vec<RulesetDiagnostic>) -> Self {
        let packages = admitted.manifests.iter().map(|manifest| manifest.package_id.clone()).collect();
        Checked { source, packages, findings }
    }
}

fn run(root: &Path, packages: &[&String], counts_only: bool) -> Result<usize> {
    let checked = if packages.is_empty() {
        bundled(root)?
    } else {
        packages.iter().map(|path| named(Path::new(path.as_str()))).collect::<Result<Vec<_>>>()?
    };
    let mut total = 0;
    for Checked { source, packages, findings } in &checked {
        total += findings.len();
        println!("{source}: {} finding(s)", findings.len());
        let mut by_package: BTreeMap<String, Vec<&RulesetDiagnostic>> =
            packages.iter().map(|package| (package.clone(), Vec::new())).collect();
        for finding in findings {
            by_package.entry(finding.package_id.clone().unwrap_or_default()).or_default().push(finding);
        }
        for (package, found) in &by_package {
            println!("  package {}", if package.is_empty() { "(archive)" } else { package });
            if found.is_empty() {
                println!("    no findings");
                continue;
            }
            let owned: Vec<RulesetDiagnostic> = found.iter().map(|f| (*f).clone()).collect();
            for (rule, count) in counts_by_rule(&owned).into_iter().filter(|(_, count)| *count > 0) {
                println!("    {rule}: {count}");
            }
            if counts_only {
                continue;
            }
            for finding in found {
                println!("    {}", describe(finding));
            }
        }
    }
    Ok(total)
}

/// Every bundled package's count per rule (`<package>:<rule>`), only those above zero.
fn bundled_counts(root: &Path) -> Result<BTreeMap<String, usize>> {
    let mut counts = BTreeMap::new();
    for Checked { findings, .. } in bundled(root)? {
        let mut by_package: BTreeMap<String, Vec<RulesetDiagnostic>> = BTreeMap::new();
        for finding in findings {
            let package = finding.package_id.clone().unwrap_or_else(|| "(archive)".into());
            by_package.entry(package).or_default().push(finding);
        }
        for (package, found) in by_package {
            for (rule, count) in counts_by_rule(&found).into_iter().filter(|(_, count)| *count > 0) {
                counts.insert(format!("{package}:{rule}"), count);
            }
        }
    }
    Ok(counts)
}

/// The `ruleset-check` lines of `xtask/ratchet.txt`, by area.
fn recorded(root: &Path) -> Result<BTreeMap<String, usize>> {
    Ok(read_ratchet(&root.join(RATCHET))?
        .into_iter()
        .filter(|((measure, _), _)| measure == MEASURE)
        .map(|((_, area), count)| (area, count))
        .collect())
}

/// Compares the bundled counts with their lines, after recording the falls with `update`.
fn ratchet(root: &Path, update: bool) -> Result<bool> {
    let counts = bundled_counts(root)?;
    if update {
        // Only falls are recorded; a rise or a new line is a hand edit a reviewer sees. With no
        // line yet, the first recording takes every count.
        let lines = recorded(root)?;
        let next: BTreeMap<String, usize> = if lines.is_empty() {
            counts.clone()
        } else {
            lines
                .iter()
                .map(|(area, &limit)| (area.clone(), limit.min(counts.get(area).copied().unwrap_or(0))))
                .collect()
        };
        record_computed(root, MEASURE, &next)?;
    }
    let lines = recorded(root)?;
    let mut passed = true;
    let areas: BTreeSet<&String> = lines.keys().chain(counts.keys()).collect();
    for area in areas {
        let found = counts.get(area).copied().unwrap_or(0);
        match lines.get(area).copied() {
            Some(limit) if found > limit => {
                passed = false;
                println!("{area}: rose from {limit} to {found}; `cargo xtask ruleset check` lists them.");
            }
            Some(limit) if found < limit => {
                passed = false;
                println!(
                    "{area}: fell from {limit} to {found}; `cargo xtask ruleset check --ratchet --update` records it."
                );
            }
            None if found > 0 => {
                passed = false;
                println!(
                    "{area}: {found} finding(s) and no `{MEASURE}` line in {RATCHET}; fix them, or add the line \
                     by hand and say why in the pull request."
                );
            }
            _ => {}
        }
    }
    if passed {
        println!("ruleset check: every bundled package's findings per rule match {RATCHET}");
    }
    Ok(passed)
}

/// `file:line path: message (code)`, then the guidance.
pub(crate) fn describe(finding: &RulesetDiagnostic) -> String {
    let mut at = finding.file.clone().unwrap_or_default();
    if let Some(line) = finding.line {
        at.push_str(&format!(":{line}"));
    }
    if let Some(path) = &finding.path {
        at.push_str(&format!(" {path}"));
    }
    let guidance = finding.guidance.as_deref().map(|text| format!("\n      -> {text}")).unwrap_or_default();
    format!("[{}] {at}: {}{guidance}", finding.code, finding.message)
}

/// An archive, or a Builder ruleset source compiled and materialized as Builder's draft check
/// does.
fn named(path: &Path) -> Result<Checked> {
    let bytes = std::fs::read(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
    let archive = if path.extension().is_some_and(|extension| extension == "yaml") {
        let compiled = compile_ruleset_source(&bytes)
            .map_err(|e| error(format!("{}: {}", path.display(), e.message())))?;
        materialize_package_archive(&[compiled.draft])
            .map_err(|e| error(format!("{}: {}", path.display(), e.message())))?
            .archive
    } else {
        bytes
    };
    let admitted =
        admit_package_archive(&archive).map_err(|e| error(format!("{}: {}", path.display(), e.message())))?;
    let findings = check_package(&admitted);
    Ok(Checked::new(path.display().to_string(), &admitted, findings))
}

/// Every archive the app bundles, built as the owner builds them, its findings pointed at the
/// repository's source files.
pub(crate) fn bundled(root: &Path) -> Result<Vec<Checked>> {
    let packages = BundledPackages::new(BundledSources::from_repository_root(root));
    let archives = [
        ("bundled SRD archive", packages.bundled_srd_archive()),
        ("bundled Riichi archive", packages.bundled_riichi_archive()),
    ];
    let sources = record_sources(root)?;
    let mut checked = Vec::new();
    for (name, archive) in archives {
        let archive = archive.map_err(|e| error(format!("{name}: {}", e.message())))?;
        let admitted =
            admit_package_archive(&archive).map_err(|e| error(format!("{name}: {}", e.message())))?;
        let mut findings = check_package(&admitted);
        point_at_sources(root, &sources, &mut findings)?;
        checked.push(Checked::new(name.to_owned(), &admitted, findings));
    }
    Ok(checked)
}

/// Each package id that has a record in the repository, with that record's path.
fn record_sources(root: &Path) -> Result<BTreeMap<String, PathBuf>> {
    let mut sources = BTreeMap::new();
    let rulesets = root.join("rulesets");
    for folder in std::fs::read_dir(&rulesets).map_err(|e| error(format!("rulesets: {e}")))?.flatten() {
        for file in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
            let name = file.file_name().to_string_lossy().into_owned();
            if name != PACKAGE_RECORD_PATH && !name.ends_with(&format!("-{PACKAGE_RECORD_PATH}")) {
                continue;
            }
            let text = std::fs::read_to_string(file.path()).map_err(|e| error(format!("{name}: {e}")))?;
            let record: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| error(format!("{name}: {e}")))?;
            if let Some(id) = record["id"].as_str() {
                sources.insert(id.to_owned(), file.path());
            }
        }
    }
    Ok(sources)
}

/// Point record and runtime findings at the repository files they came from: the bundled
/// runtime is the repository's file byte for byte, so its lines are already right; the record's
/// lines come from the repository's record.
fn point_at_sources(
    root: &Path,
    sources: &BTreeMap<String, PathBuf>,
    findings: &mut [RulesetDiagnostic],
) -> Result<()> {
    for (id, record) in sources {
        let text =
            std::fs::read_to_string(record).map_err(|e| error(format!("{}: {e}", record.display())))?;
        locate_record_lines(findings, id, &text);
        let folder = record.parent().unwrap_or(root);
        let runtime = folder.join(PACKAGE_RUNTIME_PATH);
        let mine = |finding: &RulesetDiagnostic| finding.package_id.as_deref() == Some(id.as_str());
        let relative =
            |path: &Path| path.strip_prefix(root).unwrap_or(path).to_string_lossy().replace('\\', "/");
        for finding in findings.iter_mut().filter(|finding| mine(finding)) {
            match finding.file.as_deref() {
                Some(PACKAGE_RECORD_PATH) => finding.file = Some(relative(record)),
                Some(PACKAGE_RUNTIME_PATH) if runtime.is_file() => finding.file = Some(relative(&runtime)),
                _ => {}
            }
        }
    }
    Ok(())
}
