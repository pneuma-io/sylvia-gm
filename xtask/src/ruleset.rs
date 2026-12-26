//! `cargo xtask ruleset check [PACKAGE...] [--counts]`: the ruleset check's findings for package
//! archives (`.sylvia-gm-package`) or Builder ruleset sources (`ruleset-source.yaml`), or, with no
//! package named, for every ruleset the app bundles.
//!
//! Each finding is printed as `file:line path: message`, then what to change. A bundled ruleset's
//! findings name its files in the repository: the runtime under the folder whose
//! `package-record.json` (or `*-package-record.json`) has the package's id, and that record.
//! They include what the characters shipped with the app carry (`app-data/campaign`,
//! `campaign-plans`), under the ruleset each is a character of.
//! `--counts` prints only each package's count per rule. The command fails when there is any
//! finding.
//!
//! The bundled rulesets' counts per rule are held in `xtask/ratchet.txt` as the `ruleset-check`
//! measure of `cargo xtask ratchet` ([`bundled_counts`], [`bundled_findings`]).

use crate::util::{error, files_under, Context, Result};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::package_runtime::PACKAGE_RUNTIME_PATH;
use sylvia_app::ruleset_check::{
    check_package, check_shipped_names, check_shipped_pack, counts_by_rule, is_character_of, locate_lines,
    locate_record_lines, names_by_package, undecided_exports, PACKAGE_RECORD_PATH,
};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_archive::{admit_package_archive, AdmittedPackageArchive};

const USAGE: &str =
    "usage: cargo xtask ruleset check [PACKAGE...] [--counts]\n       cargo xtask ruleset draft-state OUT_DIR";

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if arguments.first().map(String::as_str) == Some("draft-state") {
        return crate::state_draft::main(root, &arguments[1..]);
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
    /// The calls of each package the export rule can't decide.
    pub undecided_exports: Vec<(String, usize)>,
}

impl Checked {
    fn new(source: String, admitted: &AdmittedPackageArchive, findings: Vec<RulesetDiagnostic>) -> Self {
        let packages = admitted.manifests.iter().map(|manifest| manifest.package_id.clone()).collect();
        Checked { source, packages, findings, undecided_exports: undecided_exports(admitted) }
    }
}

fn run(root: &Path, packages: &[&String], counts_only: bool) -> Result<usize> {
    let checked = if packages.is_empty() {
        bundled(root)?
    } else {
        packages.iter().map(|path| named(Path::new(path.as_str()))).collect::<Result<Vec<_>>>()?
    };
    let mut total = 0;
    for Checked { source, packages, findings, undecided_exports } in &checked {
        total += findings.len();
        println!("{source}: {} finding(s)", findings.len());
        let mut by_package: BTreeMap<String, Vec<&RulesetDiagnostic>> =
            packages.iter().map(|package| (package.clone(), Vec::new())).collect();
        for finding in findings {
            by_package.entry(finding.package_id.clone().unwrap_or_default()).or_default().push(finding);
        }
        for (package, found) in &by_package {
            println!("  package {}", if package.is_empty() { "(archive)" } else { package });
            if let Some((_, calls)) = undecided_exports.iter().find(|(id, _)| id == package) {
                println!(
                    "    runtime_export_name_unknown can't decide {calls} call(s): the called tool picks the \
                     names it writes as it runs"
                );
            }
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

/// Every bundled package's count per rule, keyed `<package>:<rule>`, only those above zero.
pub(crate) fn bundled_counts(root: &Path) -> Result<BTreeMap<String, usize>> {
    let mut counts = BTreeMap::new();
    for Checked { findings, .. } in bundled(root)? {
        let mut by_package: BTreeMap<String, Vec<RulesetDiagnostic>> = BTreeMap::new();
        for finding in findings {
            by_package.entry(package_of(&finding)).or_default().push(finding);
        }
        for (package, found) in by_package {
            for (rule, count) in counts_by_rule(&found).into_iter().filter(|(_, count)| *count > 0) {
                counts.insert(format!("{package}:{rule}"), count);
            }
        }
    }
    Ok(counts)
}

/// The bundled findings of one `<package>:<rule>`, each as [`describe`] writes it.
pub(crate) fn bundled_findings(root: &Path, key: &str) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for Checked { findings, .. } in bundled(root)? {
        for finding in findings {
            if format!("{}:{}", package_of(&finding), finding.code) == key {
                found.push(describe(&finding));
            }
        }
    }
    Ok(found)
}

fn package_of(finding: &RulesetDiagnostic) -> String {
    finding.package_id.clone().unwrap_or_else(|| "(archive)".into())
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
    let sources = record_sources(root)?;
    let archives = bundled_archives(root)?;
    let mut checked = Vec::new();
    for (name, admitted) in &archives {
        let mut findings = check_package(admitted);
        point_at_sources(root, &sources, &mut findings)?;
        checked.push(Checked::new((*name).to_owned(), admitted, findings));
    }
    let names: BTreeMap<_, _> =
        archives.iter().flat_map(|(_, admitted)| names_by_package(admitted)).collect();
    let none = BTreeMap::new();
    for character in shipped_characters(root)? {
        let mut of = archives.iter().zip(&mut checked).filter_map(|((_, admitted), checked)| {
            let is_ruleset = |manifest: &&_| is_character_of(manifest, &character.value["participant"]);
            admitted.manifests.iter().find(is_ruleset).map(|ruleset| (ruleset, checked))
        });
        let Some((ruleset, checked)) = of.next() else {
            crate::fail!("{} {}: a character of no bundled ruleset", character.file, character.path);
        };
        let state = format!("{}.entity_state", character.path);
        let mut found =
            check_shipped_pack(ruleset, &character.file, &state, &character.value["entity_state"]);
        let names = names.get(ruleset.package_id.as_str()).unwrap_or(&none);
        found.extend(check_shipped_names(ruleset, names, &character.file, &character.path, &character.value));
        if !found.is_empty() {
            let text = std::fs::read_to_string(root.join(&character.file)).context(&character.file)?;
            locate_lines(&mut found, &character.file, &text);
        }
        checked.findings.extend(found);
    }
    Ok(checked)
}

/// Where the app ships ready-made characters: the starters and ready campaigns, and the Plans'
/// own files. The packages beside the Plans are built from these.
const CHARACTER_FOLDERS: [&str; 2] = ["app-data/campaign", "campaign-plans"];

/// A shipped character as its file has it: the object with a participant and its starting state.
struct ShippedCharacter {
    file: String,
    path: String,
    value: serde_json::Value,
}

fn shipped_characters(root: &Path) -> Result<Vec<ShippedCharacter>> {
    let mut found = Vec::new();
    for folder in CHARACTER_FOLDERS {
        let mut files = files_under(&root.join(folder))?;
        files.sort();
        for file in files.into_iter().filter(|file| file.ends_with(".json")) {
            let file = format!("{folder}/{file}");
            let text = std::fs::read_to_string(root.join(&file)).context(&file)?;
            let value = serde_json::from_str(&text).context(&file)?;
            characters_in(&file, "$", value, &mut found);
        }
    }
    Ok(found)
}

fn characters_in(file: &str, path: &str, value: serde_json::Value, found: &mut Vec<ShippedCharacter>) {
    use serde_json::Value;
    match value {
        value @ Value::Object(_) if value["participant"].is_object() && value["entity_state"].is_object() => {
            found.push(ShippedCharacter { file: file.to_owned(), path: path.to_owned(), value });
        }
        Value::Object(fields) => {
            for (name, value) in fields {
                characters_in(file, &format!("{path}.{name}"), value, found);
            }
        }
        Value::Array(items) => {
            for (index, value) in items.into_iter().enumerate() {
                characters_in(file, &format!("{path}[{index}]"), value, found);
            }
        }
        _ => {}
    }
}

/// Every archive the app bundles, admitted, with its name.
pub(crate) fn bundled_archives(root: &Path) -> Result<Vec<(&'static str, AdmittedPackageArchive)>> {
    let packages = BundledPackages::new(BundledSources::from_repository_root(root));
    let archives = [
        ("bundled SRD archive", packages.bundled_srd_archive()),
        ("bundled Riichi archive", packages.bundled_riichi_archive()),
    ];
    let mut admitted = Vec::new();
    for (name, archive) in archives {
        let archive = archive.map_err(|e| error(format!("{name}: {}", e.message())))?;
        admitted.push((
            name,
            admit_package_archive(&archive).map_err(|e| error(format!("{name}: {}", e.message())))?,
        ));
    }
    Ok(admitted)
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
