//! The ruleset-name measure of `cargo xtask ratchet`, and the one data file of undeclared roles.
//!
//! No code and no test may name a campaign or a ruleset's content. What a check needs to know
//! about a ruleset is declared by its package or, until the format can declare it, written in the
//! one data file `rulesets/undeclared-roles.json`, where every entry is counted and names what
//! retires it. A second file of that kind fails the lint.
//!
//! The names are derived here, never listed:
//! - for each ruleset the data file names, the compound names (with `_`, `-` or `.`) its package
//!   declares (tool names, state keys, schema property names and enum values, surface and action
//!   ids), and the compound keys its runtime writes into data (`value`, `definitions` and the
//!   like), less the runtime keys the host's own crates also use (the host's contract);
//! - less every name another bundled ruleset uses, the package format's own definitions use (the
//!   definitions folder, and the keys the engine accepts for a section it defines in code, such as
//!   `character_building`), or JSON Schema itself uses;
//! - each package's id and short label, and each bundled campaign's id, file name and title.
//!
//! Packages are read from their bundled archives. Where the bundled descriptor and the sources
//! differ (data changed on a branch that isn't bumped yet), the package is read from its sources
//! and the ratchet says so; `srd-lite check` still fails there, as it should.
//!
//! Single words are left out: a measure can't tell a ruleset's "subclass" from the host's own
//! words, so those are counted by review, not here. (Tried: single words a ruleset declares,
//! matched only as keys and quoted strings, added about 950 lines, many of them host words such
//! as "temperature" and "focus", and still missed most single-word ruleset knowledge.)
//!
//! How it can be fooled, and what stops it:
//! - A name built at run time (`format!("{a}_{b}")`, a string split across a join) or a single
//!   word isn't seen. Review only.
//! - A name moved into a second data file isn't counted as a line. Any other file shaped like the
//!   data file fails the lint, and the data file's entries are counted per package and may only
//!   fall.
//! - A name could be removed from the vocabulary by a package declaring it elsewhere, or by the
//!   host's own crates starting to use it. The vocabulary is derived each run from the bundled
//!   packages, so a change that hides names shows as a falling count in a reviewed diff.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::Value as Json;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_runtime::load_bounded_runtime_yaml;
use sylvia_base::yaml::Data;
use sylvia_domain::package_archive::admit_package_archive;

use crate::util::{files_under, read_json, Context, Result};

/// The one data file of roles the format doesn't declare yet.
pub(crate) const DATA_FILE: &str = "rulesets/undeclared-roles.json";
const FORMAT_DEFINITIONS: &str = "crates/sylvia-domain/src/content/definitions";
/// Package-format sections the engine defines in code rather than in the definitions folder (the
/// folder admits them as open objects). The keys each accepts are the format's own words.
const ENGINE_FORMAT_FILES: [&str; 2] = [
    "crates/sylvia-engine/src/ruleset/character_building.rs",
    "crates/sylvia-engine/src/ruleset/state_kinds.rs",
];
const HOST_CRATES: [&str; 3] =
    ["crates/sylvia-domain/src", "crates/sylvia-engine/src", "crates/sylvia-store/src"];
const CAMPAIGNS: &str = "app-data/campaign";
/// Folders searched for a second data file of the kind.
const DATA_FOLDERS: [&str; 6] = ["rulesets", "app-data", "crates", "tests", "docs", "xtask"];
/// Keys under which a runtime writes data rather than calls an operation.
const DATA_KEYS: [&str; 7] = ["value", "values", "definitions", "fields", "result", "returns", "output"];
const SCHEMA_WORDS: [&str; 24] = [
    "type",
    "properties",
    "required",
    "items",
    "enum",
    "const",
    "minimum",
    "maximum",
    "minItems",
    "maxItems",
    "additionalProperties",
    "description",
    "title",
    "default",
    "format",
    "pattern",
    "oneOf",
    "anyOf",
    "allOf",
    "minLength",
    "maxLength",
    "uniqueItems",
    "if",
    "then",
];

/// The names no code or test may use, and the data file's entries by package.
pub(crate) struct Names {
    words: BTreeSet<String>,
    phrases: Vec<String>,
    token: Regex,
    pub(crate) entries: BTreeMap<String, usize>,
}

impl Names {
    /// Whether a source line names a campaign or a ruleset's content.
    pub(crate) fn names_any(&self, line: &str) -> bool {
        self.phrases.iter().any(|phrase| line.contains(phrase.as_str()))
            || self.token.find_iter(line).any(|token| {
                let token = token.as_str();
                self.words.contains(token) || token.split('.').any(|piece| self.words.contains(piece))
            })
    }
}

fn is_id(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.'))
        && !text.ends_with(['_', '-', '.'])
        && text.len() <= 64
}

fn compound(text: &str) -> bool {
    is_id(text) && text.contains(['_', '-', '.'])
}

/// Every key and id-like value.
fn all_ids(value: &Json, out: &mut BTreeSet<String>) {
    if let Some(map) = value.as_object() {
        for (key, item) in map {
            if is_id(key) {
                out.insert(key.clone());
            }
            all_ids(item, out);
        }
    } else if let Some(items) = value.as_array() {
        items.iter().for_each(|item| all_ids(item, out));
    } else if let Some(text) = value.as_str().filter(|text| is_id(text)) {
        out.insert(text.to_owned());
    }
}

/// Property names, enum values and constants a JSON Schema declares.
fn schema_names(schema: &Json, out: &mut BTreeSet<String>) {
    if let Some(items) = schema.as_array() {
        items.iter().for_each(|item| schema_names(item, out));
        return;
    }
    let Some(map) = schema.as_object() else { return };
    for (key, item) in map {
        match key.as_str() {
            "properties" if item.is_object() => {
                for (name, sub) in item.as_object().into_iter().flatten() {
                    if is_id(name) {
                        out.insert(name.clone());
                    }
                    schema_names(sub, out);
                }
            }
            "enum" if item.is_array() => {
                item.as_array().into_iter().flatten().filter_map(Json::as_str).filter(|v| is_id(v)).for_each(
                    |v| {
                        out.insert(v.to_owned());
                    },
                )
            }
            "const" if item.as_str().is_some_and(is_id) => {
                out.extend(item.as_str().map(str::to_owned));
            }
            _ => schema_names(item, out),
        }
    }
}

/// What a package record declares.
fn declared(record: &Json) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let list = |key: &str| record[key].as_array().cloned().unwrap_or_default();
    for tool in list("tools") {
        if let Some(name) = tool["name"].as_str() {
            out.insert(name.to_owned());
        }
        schema_names(&tool["input_schema"], &mut out);
    }
    for state in list("state_schemas") {
        if let Some(key) = state["key"].as_str() {
            out.insert(key.to_owned());
        }
        schema_names(&state["schema"], &mut out);
    }
    for participant in list("participant_artifacts") {
        schema_names(&participant["schema"], &mut out);
        schema_names(&participant["entity_state_schema"], &mut out);
    }
    for surface in list("ui_surfaces") {
        all_ids(&surface, &mut out);
    }
    if let Some(id) = record["id"].as_str() {
        out.insert(id.to_owned());
    }
    out
}

/// Every key and id-like string in a runtime document (`all`), and the keys it writes into data.
fn runtime_names(data: &Data, under_data: bool, all: &mut BTreeSet<String>, written: &mut BTreeSet<String>) {
    match data {
        Data::Dict(pairs) => {
            for (key, value) in pairs {
                let key = match key {
                    Data::Str(key) => key.as_str(),
                    _ => "",
                };
                if is_id(key) {
                    all.insert(key.to_owned());
                    if under_data {
                        written.insert(key.to_owned());
                    }
                }
                runtime_names(value, under_data || DATA_KEYS.contains(&key), all, written);
            }
        }
        Data::List(items) | Data::Tuple(items) | Data::Set(items) => {
            items.iter().for_each(|item| runtime_names(item, under_data, all, written))
        }
        Data::Str(text) if is_id(text) => {
            all.insert(text.clone());
            if under_data && compound(text) {
                written.insert(text.clone());
            }
        }
        _ => {}
    }
}

/// One bundled archive's packages: (id, short label, declared names, written names, every name).
struct Package {
    id: String,
    label: Option<String>,
    declared: BTreeSet<String>,
    written: BTreeSet<String>,
    all: BTreeSet<String>,
}

/// A package's names, from its bundled archive; or, when the bundled archive's descriptor and the
/// sources differ (data changed on a branch that isn't bumped yet), from the sources, with a note
/// saying so.
fn archive_packages(bundled: &BundledPackages, id: &str) -> Result<(Vec<Package>, Option<String>)> {
    let archive = match bundled.bundled_ruleset_update_archive(id) {
        Ok(Some(archive)) => archive,
        Ok(None) => crate::fail!("{DATA_FILE}: no bundled archive holds {id}"),
        Err(error) if error.message().contains("descriptor") => {
            let (primary, reference) =
                bundled.srd_source_drafts().map_err(|e| crate::util::error(e.message()))?;
            if primary.record.get("id").and_then(Json::as_str) != Some(id) {
                return Err(crate::util::error(error.message()));
            }
            let note = format!(
                "{id}: bundled descriptor doesn't match the sources ({}); reading the package from its sources",
                error.message()
            );
            let mut packages = Vec::new();
            for draft in [primary, reference] {
                let record = serde_json::to_value(&draft.record).context("a package record")?;
                let yaml: Vec<(String, Vec<u8>)> =
                    draft.payloads.iter().filter(|(path, _)| path.ends_with(".yaml")).cloned().collect();
                packages.push(package_from(&record, &yaml)?);
            }
            return Ok((packages, Some(note)));
        }
        Err(error) => return Err(crate::util::error(error.message())),
    };
    let admitted = admit_package_archive(&archive).map_err(|e| crate::util::error(e.message()))?;
    let mut packages = Vec::new();
    for (index, manifest) in admitted.manifests.iter().enumerate() {
        let record: Json = serde_json::from_str(&manifest.canonical_json).context(&manifest.package_id)?;
        let mut yaml = Vec::new();
        for file in admitted.files.iter().filter(|file| file.manifest == index) {
            if file.file.path().ends_with(".yaml") {
                let bytes = admitted.read_file(file).map_err(|e| crate::util::error(e.message()))?;
                yaml.push((file.file.path().to_owned(), bytes));
            }
        }
        packages.push(package_from(&record, &yaml)?);
    }
    Ok((packages, None))
}

/// One package's names from its record and its runtime files.
fn package_from(record: &Json, yaml: &[(String, Vec<u8>)]) -> Result<Package> {
    let mut all = BTreeSet::new();
    all_ids(record, &mut all);
    let mut written = BTreeSet::new();
    for (path, bytes) in yaml {
        let runtime = load_bounded_runtime_yaml(bytes)
            .map_err(|_| crate::util::error(format!("{path}: unreadable runtime")))?;
        runtime_names(&runtime, false, &mut all, &mut written);
    }
    let label = record["metadata"]["label"].as_str().map(|label| {
        label.split(" - ").next().unwrap_or(label).split(" (").next().unwrap_or(label).trim().to_owned()
    });
    Ok(Package {
        id: record["id"].as_str().unwrap_or_default().to_owned(),
        label,
        declared: declared(record),
        written,
        all,
    })
}

/// The keys a format section defined in engine code accepts: the quoted words in its
/// `known_keys(..., &[...])` lists and in its string constants.
fn engine_format_words(text: &str) -> BTreeSet<String> {
    let lists = Regex::new(
        r"(?s)known_keys\([^;]*?&\[([^\]]*)\]|pub const [A-Z_]+: (?:\[&str; \d+\]|&str) = ([^;]*);",
    )
    .expect("a valid pattern");
    let quoted = Regex::new(r#""([a-z][a-z0-9_.\-]*)""#).expect("a valid pattern");
    let mut out = BTreeSet::new();
    for found in lists.captures_iter(text) {
        let list = found.get(1).or_else(|| found.get(2)).map_or("", |list| list.as_str());
        out.extend(quoted.captures_iter(list).map(|word| word[1].to_owned()));
    }
    out
}

/// Compound names the host's own crates use.
fn host_words(root: &Path, token: &Regex) -> Result<BTreeSet<String>> {
    let mut out = BTreeSet::new();
    for base in HOST_CRATES {
        for relative in files_under(&root.join(base))? {
            if relative.ends_with(".rs") {
                let text = fs::read_to_string(root.join(base).join(&relative)).context(&relative)?;
                out.extend(token.find_iter(&text).map(|found| found.as_str().to_owned()));
            }
        }
    }
    Ok(out)
}

/// Campaign ids, file names and titles.
fn campaign_names(root: &Path) -> Result<(BTreeSet<String>, Vec<String>)> {
    let mut words = BTreeSet::new();
    let mut phrases = Vec::new();
    let ready = read_json(&root.join(CAMPAIGNS).join("ready-campaigns.json"))?;
    for campaign in ready["campaigns"].as_array().into_iter().flatten() {
        if let Some(id) = campaign["id"].as_str() {
            words.insert(id.to_owned());
        }
    }
    for relative in files_under(&root.join(CAMPAIGNS))? {
        let Some(stem) = relative.strip_suffix(".json") else { continue };
        let file = read_json(&root.join(CAMPAIGNS).join(&relative))?;
        // A campaign file has a title; the lists beside them don't.
        if let Some(title) = file.get("title").and_then(Json::as_str) {
            words.insert(stem.to_owned());
            phrases.push(title.to_owned());
        }
    }
    Ok((words, phrases))
}

/// The data file's entry count by package, refusing a malformed file.
fn data_file_entries(root: &Path) -> Result<(Vec<String>, BTreeMap<String, usize>)> {
    let file = read_json(&root.join(DATA_FILE))?;
    if file["format"] != 1 {
        crate::fail!("{DATA_FILE}: unknown format");
    }
    let packages: Vec<String> = file["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| p["id"].as_str())
        .map(str::to_owned)
        .collect();
    let mut entries: BTreeMap<String, usize> = packages.iter().map(|id| (id.clone(), 0)).collect();
    for entry in file["entries"].as_array().into_iter().flatten() {
        for key in ["id", "package", "role", "needed_by", "declare_as", "retired_by"] {
            if entry[key].as_str().is_none_or(str::is_empty) {
                crate::fail!("{DATA_FILE}: an entry has no {key}: {entry}");
            }
        }
        let package = entry["package"].as_str().unwrap_or_default();
        let Some(count) = entries.get_mut(package) else {
            crate::fail!("{DATA_FILE}: entry {} is for {package}, which the file doesn't list", entry["id"]);
        };
        *count += 1;
    }
    Ok((packages, entries))
}

/// Every name, derived from the bundled packages and campaigns.
pub(crate) fn names(root: &Path) -> Result<Names> {
    let token = Regex::new(r"[a-z][a-z0-9]*(?:[_.\-][a-z0-9]+)+").expect("a valid pattern");
    let (ids, entries) = data_file_entries(root)?;
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let mut packages = Vec::new();
    for id in &ids {
        let (found, note) = archive_packages(&bundled, id)?;
        if let Some(note) = note {
            eprintln!("ratchet: {note}");
        }
        packages.extend(found);
    }
    let mut format = BTreeSet::new();
    for relative in files_under(&root.join(FORMAT_DEFINITIONS))? {
        if relative.ends_with(".json") {
            all_ids(&read_json(&root.join(FORMAT_DEFINITIONS).join(&relative))?, &mut format);
        }
    }
    for relative in ENGINE_FORMAT_FILES {
        let text = fs::read_to_string(root.join(relative)).context(relative)?;
        format.extend(engine_format_words(&text));
    }
    let host = host_words(root, &token)?;
    let (mut words, mut phrases) = campaign_names(root)?;
    for (index, package) in packages.iter().enumerate() {
        let others: BTreeSet<&String> = packages
            .iter()
            .enumerate()
            .filter(|(other, _)| *other != index)
            .flat_map(|(_, p)| &p.all)
            .collect();
        let own = package.declared.iter().chain(package.written.iter().filter(|name| !host.contains(*name)));
        words.extend(
            own.filter(|name| {
                compound(name)
                    && !others.contains(name)
                    && !format.contains(*name)
                    && !SCHEMA_WORDS.contains(&name.as_str())
            })
            .cloned(),
        );
        words.insert(package.id.clone());
        phrases.extend(package.label.clone());
    }
    phrases.sort();
    phrases.dedup();
    Ok(Names { words, phrases, token, entries })
}

/// Data files of the undeclared-roles kind other than [`DATA_FILE`].
pub(crate) fn second_data_files(root: &Path) -> Result<Vec<String>> {
    let mut found = Vec::new();
    for folder in DATA_FOLDERS {
        let base = root.join(folder);
        if !base.is_dir() {
            continue;
        }
        for relative in files_under(&base)? {
            if relative.split('/').any(|part| part == "node_modules" || part == "target") {
                continue;
            }
            let path = format!("{folder}/{relative}");
            if path == DATA_FILE
                || !(path.ends_with(".json") || path.ends_with(".yaml") || path.ends_with(".yml"))
            {
                continue;
            }
            let Ok(text) = fs::read_to_string(root.join(&path)) else { continue };
            if text.contains("\"retired_by\"") && text.contains("\"declare_as\"")
                || text.contains("retired_by:") && text.contains("declare_as:")
            {
                found.push(path);
            }
        }
    }
    Ok(found)
}

/// The try-everything check's ratchet, which its complete run writes.
pub(crate) const CHECK_RATCHET: &str = "crates/sylvia-owner/tests/try_everything/ratchet.json";

/// What's wrong with the check's ratchet file: a package the data file names with no record, or a
/// record whose owed character-levels aren't the allowed ones less the checked ones.
pub(crate) fn check_ratchet_problems(root: &Path) -> Result<Vec<String>> {
    let path = root.join(CHECK_RATCHET);
    if !path.is_file() {
        return Ok(vec![format!(
            "{CHECK_RATCHET} is missing; the check's complete run with TRY_EVERYTHING_UPDATE=1 writes it"
        )]);
    }
    let file = read_json(&path)?;
    let (packages, _) = data_file_entries(root)?;
    let mut problems = Vec::new();
    for package in packages {
        let Some(record) = file["packages"].get(&package) else {
            problems.push(format!("{CHECK_RATCHET}: no record for {package}, which {DATA_FILE} names"));
            continue;
        };
        let number = |value: &Json| value.as_u64().unwrap_or(0);
        let (possible, owed) = (number(&record["possible"]), number(&record["owed"]));
        let checked = number(&record["coverage"]["character_levels_checked"]);
        if owed != possible.saturating_sub(checked) {
            problems.push(format!(
                "{CHECK_RATCHET}: {package} owes {owed} character-levels, but {possible} allowed less {checked} checked is {}",
                possible.saturating_sub(checked)
            ));
        }
        let names: Vec<&str> =
            file["failure_names"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        for kind in record["failures"].as_object().into_iter().flatten().map(|(kind, _)| kind) {
            if !names.contains(&kind.as_str()) {
                problems.push(format!("{CHECK_RATCHET}: {package} counts an unknown failure name {kind}"));
            }
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_names_read_properties_enums_and_constants() {
        let schema = serde_json::json!({"type": "object", "properties": {"a_b": {"enum": ["c_d", "E"]}, "f": {"const": "g-h"}}});
        let mut out = BTreeSet::new();
        schema_names(&schema, &mut out);
        assert_eq!(out.into_iter().collect::<Vec<_>>(), ["a_b", "c_d", "f", "g-h"]);
    }

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let target = to.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), &target).unwrap();
            }
        }
    }

    /// Data changed on a branch that isn't bumped: the bundled descriptor and the sources differ,
    /// and the names still come, from the sources, with a note saying so.
    #[test]
    fn sources_changed_without_a_bump_still_give_names_from_the_sources() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
        let shipped = BundledPackages::new(BundledSources::from_repository_root(&repository));
        let (primary_draft, _) = shipped.srd_source_drafts().map_err(|e| e.message().to_owned()).unwrap();
        let id = primary_draft.record["id"].as_str().unwrap().to_owned();
        // One of the package's own JSON files, changed by a trailing newline.
        let (changed, _) = primary_draft
            .payloads
            .iter()
            .find(|(path, _)| path.ends_with(".json") && path.contains('/'))
            .expect("a JSON payload")
            .clone();
        let source = BundledSources::from_repository_root(&repository).srd_root;
        let relative = source.strip_prefix(&repository).unwrap().to_path_buf();
        let root = std::env::temp_dir().join(format!("xtask-ruleset-names-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        copy_tree(&source, &root.join(&relative));
        let changed = root.join(&relative).join(&changed);
        let mut text = fs::read_to_string(&changed).unwrap();
        text.push('\n');
        fs::write(&changed, text).unwrap();
        let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
        let result = archive_packages(&bundled, &id);
        let _ = fs::remove_dir_all(&root);
        let (packages, note) = result.unwrap();
        let note = note.expect("the fallback says so");
        assert!(note.contains("bundled descriptor doesn't match the sources"), "{note}");
        // A trailing newline changes no name: the sources give what the bundled archive gives.
        let (archived, none) = archive_packages(&shipped, &id).unwrap();
        assert!(none.is_none());
        assert_eq!(packages.len(), archived.len());
        for from_archive in &archived {
            let from_sources =
                packages.iter().find(|package| package.id == from_archive.id).expect("same packages");
            assert_eq!(from_sources.label, from_archive.label);
            assert_eq!(from_sources.declared, from_archive.declared);
            assert_eq!(from_sources.written, from_archive.written);
            assert_eq!(from_sources.all, from_archive.all);
        }
        let primary = packages.iter().find(|package| package.id == id).expect("the package");
        assert!(!primary.declared.is_empty() && !primary.written.is_empty());
    }

    #[test]
    fn engine_format_words_read_key_lists_and_string_constants() {
        let text = "pub const SECTION: &str = \"a_section\";\npub const ROOTS: [&str; 2] = [\"x\", \"next_level\"];\n\
                    reader.known_keys(\n    map,\n    \".path\",\n    &[\"level\", \"maximum_level\"],\n);\nlet other = \"not_a_key\";";
        let words = engine_format_words(text);
        assert_eq!(
            words.into_iter().collect::<Vec<_>>(),
            ["a_section", "level", "maximum_level", "next_level", "x"]
        );
    }

    #[test]
    fn a_line_names_a_word_whole_or_as_a_dotted_piece() {
        let names = Names {
            words: ["a_b".to_owned()].into_iter().collect(),
            phrases: vec!["Some Title".into()],
            token: Regex::new(r"[a-z][a-z0-9]*(?:[_.\-][a-z0-9]+)+").unwrap(),
            entries: BTreeMap::new(),
        };
        assert!(names.names_any("x.a_b"));
        assert!(names.names_any("let y = \"a_b\";"));
        assert!(!names.names_any("a_bc"));
        assert!(names.names_any("// Some Title"));
    }
}
