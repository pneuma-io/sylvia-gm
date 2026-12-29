//! SRD Lite's package claims, regenerated from its sources.
//!
//!     cargo xtask srd-lite record [--check]
//!     cargo xtask srd-lite tools NAME... | --all
//!     cargo xtask srd-lite version X.Y.Z
//!     cargo xtask srd-lite rebind [--check]
//!     cargo xtask srd-lite check
//!     cargo xtask srd-lite inventory [--check]
//!     cargo xtask srd-lite contracts [--check]
//!     cargo xtask srd-lite creatures [--check]
//!
//! A package bump is: edit the runtime, `tools` for every tool whose parameters changed,
//! `version X.Y.Z` (which also runs `record`), then `rebind`. After that come the steps no tool
//! can do: the test vectors that legitimately change, the recordings
//! (docs/rust-port/comparison-tool.md), and the versioned docs.
//!
//! `record` writes `rulesets/srd-lite/package-record.json` and `reference-package-record.json`
//! It materializes the two SRD drafts
//! (`BundledPackages::srd_source_drafts`, the authored record with every payload file) through the
//! package materializer, and keeps each package's entry of the archive's `manifest.json`. The
//! materializer recomputes the `files` list and `content_sha256`; everything else in a record
//! (tools, surfaces, capabilities) is carried from the authored record, apart from the parts two
//! content files hold ([`CHARACTER_STATE`], [`CAMPAIGN_STATE`]): those are filled from the file,
//! and the character's `schema_sha256` is recomputed over them. The files are sorted JSON
//! indented by two, with a final newline. `--check` writes nothing and fails when either file
//! would change, naming the parts of the record that would.
//!
//! `record` also writes the owner's pin of the bundled SRD archive
//! (`crates/sylvia-owner/bundled-srd-validated.json`, `sylvia_owner::preinstall::SrdPin`): after
//! the records, it builds the archive as the owner does (`bundled_srd_archive`), runs the full
//! runtime validation a launch skips for a pinned archive, and writes the pin only if that
//! passes. The pin names the archive and the SHA-256 of its SRD runtime, which a launch trusts
//! for execution parses. `--check` fails on a stale pin too, and names a runtime hash that is
//! missing or isn't the bundled runtime's.
//!
//! `tools` rebuilds the named public tools' `input_schema` from their runtime parameters, then
//! runs `record`. Authored
//! schema keys the runtime doesn't own (descriptions the runtime lacks, argument contracts,
//! exposure, constraints) are kept. Run it for every tool whose parameters a change touches.
//!
//! `version` sets SRD Lite's version in `package-identity.json`, the record and the spell
//! catalogue's `variant_version`, then runs `record`.
//!
//! `rebind` makes the shipped characters name the record's character schema ([`characters`]), then
//! rebinds the bundled Lite Plans to the current SRD Lite ([`plans`]) and re-pins what quotes them
//! ([`pin`]). `--check` writes nothing and fails when a character, a Plan or a Builder reference is
//! stale.
//!
//! `check` runs `record --check` and `rebind --check`, and fails when the ruleset check
//! (`sylvia_app::ruleset_check`) finds anything in SRD Lite under the rules this command held it to
//! before that check existed ([`ABSORBED_RULES`]: dot-less writes, unparsed expressions, refusals
//! and contracts naming unknown inputs, ids on result cards, schema drift apart from
//! [`KNOWN_DRIFT`], a missing `action_guarantees`), or when the input inventory ([`inventory`]) is
//! stale.
//!
//! `inventory` writes `docs/design/engine-actions-inventory.md` from the record's input
//! annotations; `--check` fails when it would change.
//!
//! `contracts` writes the argument contracts of the spell tools that take theirs from the two
//! hand-kept casting contracts ([`DERIVED_CONTRACTS`]), then runs `record`; `--check` (also part
//! of `check`) fails when one would change.
//!
//! `creatures` writes what the book's creatures can do into the runtime ([`creatures`]), then the
//! list of what isn't built; run `record` after it.

mod characters;
mod creatures;
mod inventory;
mod pin;
mod plans;

use crate::fail;
use crate::util::{error, parse_json, read, read_json, read_text, write, Result};
use serde_json::Value;
use std::path::Path;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::validate_admitted_package_runtimes;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::ruleset_check::{check_package, input_schema, resolved_runtime_tools};
use sylvia_base::json::{dumps, Dump};
use sylvia_base::yaml::Data;
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_owner::preinstall::{srd_runtime, SrdPin, SRD_PIN_PATH};

/// The SRD Lite primary package and its exact SRD 5.2.1 reference dependency.
const PRIMARY_ID: &str = "sylvia.srd-lite.bg3";
const REFERENCE_ID: &str = "pneuma.srd.5.2.1.reference";
const PRIMARY_RECORD: &str = "rulesets/srd-lite/package-record.json";
const REFERENCE_RECORD: &str = "rulesets/srd-lite/reference-package-record.json";
const RUNTIME: &str = "rulesets/srd-lite/runtime/ruleset.yaml";
const SPELL_CATALOGUE: &str = "rulesets/srd-lite/content/spell-catalogue.json";

/// The package file a character's state is written in: each of its members fills the member of the
/// same name in the record's one participant declaration.
const CHARACTER_STATE: &str = "content/character-creation-state.json";
/// The package file the campaign's own state is written in, whole: the `state_schemas` entry of
/// the same `key`.
const CAMPAIGN_STATE: &str = "content/advancement-policy.schema.json";

/// Tools whose checked-in schema already differs from their runtime parameters in SRD Lite
/// 0.3.29: the record still shows the model `lasting_state` (the runtime hides it), and one
/// description is missing. The 0.3.30 bump refreshes them and empties this list (part E1
/// refreshed `cast_spell` for its typed boxes).
const KNOWN_DRIFT: &[&str] = &[
    "end_combat_turn",
    "move_srd_scene_creature",
    "prepare_srd_coordinate_opportunity",
    "resolve_combat_attack",
];

/// The schema key of a tool's argument contract.
const CONTRACT_KEY: &str = "x-sylvia-gm-argument-contracts";

/// The spell tools whose argument contracts are kept by hand: in combat and outside it.
const CONTRACT_SOURCES: &[&str] = &["begin_srd_spell_action", "cast_spell_outside_combat"];

/// The spell tools whose argument contract is derived from [`CONTRACT_SOURCES`], so no copy can
/// drift: a spell's inputs are every input a source lists for it that this tool has, over the
/// spells this tool offers, and `common` likewise.
const DERIVED_CONTRACTS: &[&str] = &["cast_spell", "cast_srd_reaction_spell"];

/// One regenerated record: where it lives and the bytes it should hold.
pub(crate) struct Regenerated {
    pub path: &'static str,
    pub bytes: Vec<u8>,
}

/// Sorted JSON indented by two, as the committed records are written, with a final newline.
fn record_bytes(value: &Value) -> Vec<u8> {
    let mut text = dumps(value, Dump::INDENT2.sorted(true));
    text.push('\n');
    text.into_bytes()
}

/// The `manifest.json` member of a materialized archive.
fn manifest_packages(archive: &[u8]) -> Result<Vec<Value>> {
    let zip =
        ZipArchive::open(archive).map_err(|e| error(format!("materialized archive: {}", e.message())))?;
    let info = zip
        .infos()
        .iter()
        .find(|info| info.filename == "manifest.json")
        .ok_or_else(|| error("the materialized archive has no manifest.json"))?;
    let mut raw = Vec::new();
    zip.read_chunks(info, 1 << 20, |chunk| {
        raw.extend_from_slice(chunk);
        Ok::<(), ()>(())
    })
    .map_err(|_| error("the materialized manifest.json could not be read"))?;
    let manifest: Value = serde_json::from_slice(&raw).map_err(|e| error(format!("manifest.json: {e}")))?;
    match manifest.get("packages") {
        Some(Value::Array(packages)) => Ok(packages.clone()),
        _ => Err(error("manifest.json has no packages list")),
    }
}

/// Write what [`CHARACTER_STATE`] and [`CAMPAIGN_STATE`] hold into the draft's record, and leave
/// the character's schema hash to the materializer, which computes a missing one.
fn fill_from_content(draft: &mut NormalizedPackageDraft) -> Result<()> {
    let content = |path: &str| -> Result<Value> {
        let (_, raw) = draft
            .payloads
            .iter()
            .find(|(name, _)| name == path)
            .ok_or_else(|| error(format!("SRD Lite has no {path}")))?;
        parse_json(raw, path)
    };
    let (character, campaign) = (content(CHARACTER_STATE)?, content(CAMPAIGN_STATE)?);
    let Some([Value::Object(participant)]) =
        draft.record.get_mut("participant_artifacts").and_then(Value::as_array_mut).map(Vec::as_mut_slice)
    else {
        fail!("SRD Lite's record doesn't declare exactly one participant for {CHARACTER_STATE} to describe");
    };
    let blocks = character.as_object().ok_or_else(|| error(format!("{CHARACTER_STATE} isn't an object")))?;
    participant.extend(blocks.clone());
    participant.remove("schema_sha256");
    let entry = draft
        .record
        .get_mut("state_schemas")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
        .find(|entry| entry["key"] == campaign["key"])
        .ok_or_else(|| error(format!("SRD Lite's record has no state schema for {CAMPAIGN_STATE}'s key")))?;
    *entry = campaign;
    Ok(())
}

/// The parts of a record that differ, as paths such as `participant_artifacts[0].entity_state_schema`:
/// no deeper than one declaration's member.
fn differing(on_disk: &Value, expected: &Value) -> Vec<String> {
    fn walk(path: &str, depth: usize, on_disk: &Value, expected: &Value, out: &mut Vec<String>) {
        match (on_disk, expected) {
            _ if on_disk == expected => {}
            (Value::Object(old), Value::Object(new)) if depth < 3 => {
                let keys: std::collections::BTreeSet<&String> = old.keys().chain(new.keys()).collect();
                for key in keys {
                    let path = if path.is_empty() { key.clone() } else { format!("{path}.{key}") };
                    walk(&path, depth + 1, &on_disk[key], &expected[key], out);
                }
            }
            (Value::Array(old), Value::Array(new)) if depth < 3 && old.len() == new.len() => {
                for (index, (old, new)) in old.iter().zip(new).enumerate() {
                    walk(&format!("{path}[{index}]"), depth + 1, old, new, out);
                }
            }
            _ => out.push(path.to_owned()),
        }
    }
    let mut out = Vec::new();
    walk("", 0, on_disk, expected, &mut out);
    out
}

/// Both SRD records as the materializer completes them from the current sources.
pub(crate) fn regenerate(root: &Path) -> Result<Vec<Regenerated>> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let (primary, reference) =
        bundled.srd_source_drafts().map_err(|e| error(format!("SRD drafts: {}", e.message())))?;
    regenerate_from(primary, reference)
}

fn regenerate_from(
    mut primary: NormalizedPackageDraft,
    reference: NormalizedPackageDraft,
) -> Result<Vec<Regenerated>> {
    fill_from_content(&mut primary)?;
    let archive = materialize_package_archive(&[primary, reference])
        .map_err(|e| error(format!("materializing SRD Lite: {}", e.message())))?;
    let packages = manifest_packages(&archive.archive)?;
    let find = |id: &str| -> Result<Value> {
        packages
            .iter()
            .find(|package| package.get("id").and_then(Value::as_str) == Some(id))
            .cloned()
            .ok_or_else(|| error(format!("the materialized manifest has no {id}")))
    };
    Ok(vec![
        Regenerated { path: PRIMARY_RECORD, bytes: record_bytes(&find(PRIMARY_ID)?) },
        Regenerated { path: REFERENCE_RECORD, bytes: record_bytes(&find(REFERENCE_ID)?) },
    ])
}

/// The records that differ from what is on disk, each with the parts of it that do.
pub(crate) fn stale(root: &Path) -> Result<Vec<String>> {
    let mut differ = Vec::new();
    for record in regenerate(root)? {
        let on_disk = read(&root.join(record.path))?;
        if on_disk != record.bytes {
            let parts =
                differing(&parse_json(&on_disk, record.path)?, &parse_json(&record.bytes, record.path)?);
            // The same values written another way differ in no part.
            let parts = if parts.is_empty() { "its formatting".to_owned() } else { parts.join(", ") };
            differ.push(format!("{} ({parts})", record.path));
        }
    }
    // The pin follows the records, so it can only be judged once they are current.
    if differ.is_empty() {
        let on_disk = read(&root.join(SRD_PIN_PATH))?;
        let expected = pin(root)?;
        let runtime =
            expected.runtime_sha256.as_deref().ok_or_else(|| error("SRD archive: no runtime hash"))?;
        if let Some(problem) = runtime_pin_problem(&String::from_utf8_lossy(&on_disk), runtime) {
            fail!("{problem} (run `cargo xtask srd-lite record`)");
        }
        if on_disk != expected.to_json().into_bytes() {
            differ.push(SRD_PIN_PATH.to_owned());
        }
    }
    Ok(differ)
}

/// What is wrong with a pin file's runtime hash, given the SHA-256 of the bundled SRD runtime
/// that passed the full validation: missing, or another runtime's. A launch trusts that hash for
/// execution parses, so either fails the check on its own.
fn runtime_pin_problem(pin_text: &str, runtime_sha256: &str) -> Option<String> {
    match SrdPin::from_json(pin_text).and_then(|pin| pin.runtime_sha256) {
        None => Some(format!("{SRD_PIN_PATH} has no runtime_sha256")),
        Some(pinned) if pinned != runtime_sha256 => Some(format!(
            "{SRD_PIN_PATH}'s runtime_sha256 {pinned} is not the bundled runtime's {runtime_sha256}"
        )),
        Some(_) => None,
    }
}

/// The owner's pin of the bundled SRD archive and its runtime, once the archive this checkout
/// builds has passed the full runtime validation the pin lets a launch skip.
fn pin(root: &Path) -> Result<SrdPin> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let version =
        bundled.bundled_srd_version().map_err(|e| error(format!("SRD version: {}", e.message())))?;
    let archive =
        bundled.bundled_srd_archive().map_err(|e| error(format!("SRD archive: {}", e.message())))?;
    let admitted =
        admit_package_archive(&archive).map_err(|e| error(format!("SRD archive: {}", e.message())))?;
    validate_admitted_package_runtimes(&admitted).map_err(|e| {
        // Each diagnostic on its own line: the summary alone does not say what to fix.
        let details: String = e
            .diagnostics()
            .iter()
            .map(|d| {
                let at = d.path.as_deref().or(d.item_id.as_deref()).unwrap_or("");
                format!("\n  {} [{}] {at}: {}", d.code, d.phase, d.message)
            })
            .collect();
        error(format!("the bundled SRD fails its full validation: {}{details}", e.message()))
    })?;
    let runtime = srd_runtime(&admitted).ok_or_else(|| error("SRD archive: no SRD runtime"))?;
    Ok(SrdPin::of(&version, &archive).with_runtime(&runtime))
}

/// The runtime parses as YAML, or the failure names the file, line and column. Package admission
/// refuses an unparsable runtime as just "invalid", so every `srd-lite` command checks this first.
fn runtime_parses(root: &Path) -> Result<()> {
    match runtime_yaml_error(&read_text(&root.join(RUNTIME))?) {
        Some(message) => fail!("{message}"),
        None => Ok(()),
    }
}

/// Why `text` is not YAML, with the runtime's path and the position.
fn runtime_yaml_error(text: &str) -> Option<String> {
    sylvia_base::yaml::safe_load_stream(text, RUNTIME).err().map(|e| e.to_string())
}

/// The runtime's tools, each with its parameter IDs expanded into copies of their pooled
/// descriptors (`resolve_parameter_declarations`), as the ruleset check reads them.
pub(crate) fn runtime_tools(root: &Path) -> Result<Vec<(String, Data)>> {
    let text = read_text(&root.join(RUNTIME))?;
    let loaded = sylvia_base::yaml::safe_load(&text).map_err(|e| error(format!("{RUNTIME}: {e}")))?;
    let runtime = loaded.to_data().map_err(|e| error(format!("{RUNTIME}: {e:?}")))?.unwrap_or(Data::None);
    resolved_runtime_tools(&runtime).map_err(|message| error(format!("{RUNTIME}: {message}")))
}

/// A public tool's runtime definition, or an error naming it.
fn runtime_tool<'t>(tools: &'t [(String, Data)], name: &str) -> Result<&'t Data> {
    tools
        .iter()
        .find(|(known, _)| known == name)
        .map(|(_, tool)| tool)
        .ok_or_else(|| error(format!("{name} is not in the runtime")))
}

/// Public tools whose checked-in schema differs from the one their runtime parameters give.
/// The check reports drift through `tool_schema_drift`; this list holds `KNOWN_DRIFT` to the truth.
#[cfg(test)]
pub(crate) fn drifted(root: &Path) -> Result<Vec<String>> {
    let tools = runtime_tools(root)?;
    let record = read_json(&root.join(PRIMARY_RECORD))?;
    let mut differ = Vec::new();
    for tool in record["tools"].as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        let existing = &tool["input_schema"];
        if input_schema(runtime_tool(&tools, name)?, existing) != *existing {
            differ.push(name.to_owned());
        }
    }
    Ok(differ)
}

/// Rebuild the named tools' schemas (every public tool for `--all`), then the records.
fn refresh_tools(root: &Path, names: &[&str]) -> Result<()> {
    let tools = runtime_tools(root)?;
    let path = root.join(PRIMARY_RECORD);
    let mut record = read_json(&path)?;
    let all = names == ["--all"];
    let mut found = Vec::new();
    for tool in record["tools"].as_array_mut().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default().to_owned();
        if !all && !names.contains(&name.as_str()) {
            continue;
        }
        tool["input_schema"] = input_schema(runtime_tool(&tools, &name)?, &tool["input_schema"]);
        found.push(name);
    }
    if !all {
        if let Some(missing) = names.iter().find(|name| !found.iter().any(|found| found == *name)) {
            fail!("{missing} is not a public SRD Lite tool");
        }
    }
    write(&path, record_bytes(&record))?;
    println!("refreshed {} tool schema(s)", found.len());
    record_files(root, false)
}

/// Set SRD Lite's version in its identity source and record, then regenerate the records.
fn set_version(root: &Path, version: &str) -> Result<()> {
    let valid = version.split('.').count() == 3
        && version.split('.').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if !valid {
        fail!("a version is X.Y.Z");
    }
    let identity_path = root.join("rulesets/srd-lite/package-identity.json");
    let mut identity = read_json(&identity_path)?;
    identity["primary"]["version"] = Value::from(version);
    write(&identity_path, record_bytes(&identity))?;
    let record_path = root.join(PRIMARY_RECORD);
    let mut record = read_json(&record_path)?;
    let previous = record["version"].as_str().unwrap_or_default().to_owned();
    record["version"] = Value::from(version);
    write(&record_path, record_bytes(&record))?;
    // The catalogue keeps its own bytes (CRLF, authored order): only the value changes.
    let catalogue_path = root.join(SPELL_CATALOGUE);
    let catalogue =
        String::from_utf8(read(&catalogue_path)?).map_err(|_| error("the spell catalogue is not UTF-8"))?;
    let (old, new) =
        (format!("\"variant_version\": \"{previous}\""), format!("\"variant_version\": \"{version}\""));
    if catalogue.matches(old.as_str()).count() != 1 {
        fail!("{SPELL_CATALOGUE} does not name SRD Lite {previous} exactly once");
    }
    write(&catalogue_path, catalogue.replace(old.as_str(), &new))?;
    println!("SRD Lite is now {version}");
    record_files(root, false)
}

/// Rebind the Lite Plans and re-pin what quotes them; `check` only reports staleness.
fn rebind(root: &Path, check: bool) -> Result<()> {
    let version = pin::srd_version(root)?;
    // Before the Plans: a Plan's own character is part of its Setting.
    let characters = characters::follow_record(root, check)?;
    if check {
        if !characters.is_empty() {
            fail!(
                "shipped characters that name another character schema than SRD Lite's (run `cargo xtask srd-lite rebind`): {}",
                characters.join(", ")
            );
        }
        let stale = plans::refresh(root, true)?;
        if !stale.is_empty() {
            let ids: Vec<&str> = stale.iter().map(|plan| plan.id.as_str()).collect();
            fail!("Plans bound to an older SRD Lite, or whose Setting is behind its sources (run `cargo xtask srd-lite rebind`): {}", ids.join(", "));
        }
        if pin::references_stale(root)? {
            fail!(
                "the Builder's worked examples differ from their Plans (run `cargo xtask srd-lite rebind`)"
            );
        }
        println!("the bundled Plans and the Builder references follow SRD Lite {version}");
        return Ok(());
    }
    for name in &characters {
        println!("moved the character schema hash in {name}");
    }
    let rebound = plans::refresh(root, false)?;
    let changed = pin::pin(root, &rebound, &version)?;
    println!("rebound {} Plan(s); re-pinned {changed} file(s)", rebound.len());
    Ok(())
}

/// Everything `srd-lite check` checks; `check-release source` runs it too.
pub(crate) fn check(root: &Path) -> Result<()> {
    // First, as it names the part that differs: the ruleset check reads the record's archive, which
    // refuses a record that doesn't match its sources without saying where.
    record_files(root, true)?;
    absorbed_rules(root)?;
    println!(
        "the ruleset check finds nothing in SRD Lite under the rules srd-lite check held it to: {}",
        ABSORBED_RULES.join(", ")
    );
    rebind(root, true)?;
    derive_contracts(root, true)?;
    let catalogue = read_json(&root.join(SPELL_CATALOGUE))?;
    let version = pin::srd_version(root)?;
    if catalogue["variant_version"] != version.as_str() {
        fail!(
            "{SPELL_CATALOGUE} names SRD Lite {}, the record {version} (run `cargo xtask srd-lite version {version}`)",
            catalogue["variant_version"]
        );
    }
    println!("the spell catalogue names SRD Lite {version}");
    inventory::inventory(root, true)?;
    Ok(())
}

/// The ruleset check's rules that `srd-lite check` held SRD Lite to before the check existed: SRD
/// Lite has no finding under any of them, apart from the schema drifts [`KNOWN_DRIFT`] lists.
const ABSORBED_RULES: &[&str] = &[
    "runtime_write_field_dot_less",
    "runtime_expression_unparsed",
    "refusal_input_unknown",
    "result_card_engine_field",
    "tool_schema_drift",
    "contract_input_unknown",
    "action_guarantees_missing",
];

/// SRD Lite's findings under [`ABSORBED_RULES`], each as `cargo xtask ruleset check` prints it.
fn absorbed_findings(root: &Path) -> Result<Vec<String>> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let archive =
        bundled.bundled_srd_archive().map_err(|e| error(format!("SRD archive: {}", e.message())))?;
    let admitted =
        admit_package_archive(&archive).map_err(|e| error(format!("SRD archive: {}", e.message())))?;
    let known_drift = |finding: &sylvia_domain::error::RulesetDiagnostic| {
        finding.code == "tool_schema_drift"
            && KNOWN_DRIFT.iter().any(|name| finding.message.starts_with(&format!("tool '{name}':")))
    };
    Ok(check_package(&admitted)
        .into_iter()
        .filter(|finding| finding.package_id.as_deref() == Some(PRIMARY_ID))
        .filter(|finding| ABSORBED_RULES.contains(&finding.code.as_str()) && !known_drift(finding))
        .map(|finding| crate::ruleset::describe(&finding))
        .collect())
}

fn absorbed_rules(root: &Path) -> Result<()> {
    let found = absorbed_findings(root)?;
    if !found.is_empty() {
        fail!("SRD Lite has ruleset check findings:\n  {}", found.join("\n  "));
    }
    Ok(())
}

/// The names in a contract list, sorted.
fn names_of(value: &Value) -> std::collections::BTreeSet<String> {
    value.as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
}

/// The contract [`DERIVED_CONTRACTS`] gives a tool with `schema`, from the record's sources.
fn derived_contract(tools: &[Value], schema: &Value) -> Result<Value> {
    let sources: Vec<&Value> = CONTRACT_SOURCES
        .iter()
        .map(|name| {
            tools
                .iter()
                .find(|tool| tool["name"] == *name)
                .map(|tool| &tool["input_schema"][CONTRACT_KEY])
                .filter(|contract| contract.is_object())
                .ok_or_else(|| error(format!("{name} declares no argument contract")))
        })
        .collect::<Result<_>>()?;
    let mut contract = sources[0].as_object().cloned().unwrap_or_default();
    for key in ["version", "selector", "field", "derived_from_sha256"] {
        if sources.iter().any(|source| source.get(key) != contract.get(key)) {
            fail!("the argument contracts of {} differ in {key}", CONTRACT_SOURCES.join(" and "));
        }
    }
    let inputs = schema["properties"].as_object().cloned().unwrap_or_default();
    let selector = contract.get("selector").and_then(Value::as_str).unwrap_or_default().to_owned();
    // A selector with choices offers only those values; one without offers every listed value.
    let offered = inputs.get(&selector).and_then(|input| input.get("enum")).map(names_of);
    let restrict = |names: std::collections::BTreeSet<String>| -> Value {
        names.into_iter().filter(|name| inputs.contains_key(name)).collect::<Vec<_>>().into()
    };
    let mut common = std::collections::BTreeSet::new();
    let mut by_value: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for source in &sources {
        common.extend(names_of(&source["common"]));
        for (value, names) in source["by_value"].as_object().into_iter().flatten() {
            if offered.as_ref().is_none_or(|offered| offered.contains(value)) {
                by_value.entry(value.clone()).or_default().extend(names_of(names));
            }
        }
    }
    contract.insert("common".into(), restrict(common));
    contract.insert(
        "by_value".into(),
        Value::Object(by_value.into_iter().map(|(value, names)| (value, restrict(names))).collect()),
    );
    Ok(Value::Object(contract))
}

/// Write (or with `check`, compare) the contracts of [`DERIVED_CONTRACTS`].
fn derive_contracts(root: &Path, check: bool) -> Result<()> {
    let path = root.join(PRIMARY_RECORD);
    let mut record = read_json(&path)?;
    let tools = record["tools"].as_array().cloned().unwrap_or_default();
    let mut differ = Vec::new();
    for name in DERIVED_CONTRACTS {
        let index = tools
            .iter()
            .position(|tool| tool["name"] == *name)
            .ok_or_else(|| error(format!("{name} is not a public SRD Lite tool")))?;
        let derived = derived_contract(&tools, &tools[index]["input_schema"])?;
        if tools[index]["input_schema"][CONTRACT_KEY] != derived {
            differ.push(*name);
            record["tools"][index]["input_schema"][CONTRACT_KEY] = derived;
        }
    }
    if check {
        if !differ.is_empty() {
            fail!(
                "argument contracts differ from the casting tools' (run `cargo xtask srd-lite contracts`): {}",
                differ.join(", ")
            );
        }
        println!("SRD Lite's derived argument contracts follow the casting tools'");
        return Ok(());
    }
    if differ.is_empty() {
        println!("derived argument contracts unchanged");
        return Ok(());
    }
    write(&path, record_bytes(&record))?;
    println!("wrote the argument contracts of {}", differ.join(", "));
    record_files(root, false)
}

fn record_files(root: &Path, check: bool) -> Result<()> {
    if check {
        let differ = stale(root)?;
        if !differ.is_empty() {
            fail!("stale SRD Lite records (run `cargo xtask srd-lite record`): {}", differ.join(", "));
        }
        println!("SRD Lite records and the owner's SRD pin match their sources");
        return Ok(());
    }
    for record in regenerate(root)? {
        let path = root.join(record.path);
        if read(&path)? == record.bytes {
            println!("unchanged {}", record.path);
        } else {
            write(&path, &record.bytes)?;
            println!("wrote {}", record.path);
        }
    }
    let pin = pin(root)?.to_json().into_bytes();
    if read(&root.join(SRD_PIN_PATH))? == pin {
        println!("unchanged {SRD_PIN_PATH}");
    } else {
        write(&root.join(SRD_PIN_PATH), &pin)?;
        println!("wrote {SRD_PIN_PATH}");
    }
    Ok(())
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if let Err(failure) = runtime_parses(root) {
        eprintln!("srd-lite: {failure}");
        return 1;
    }
    let result = match arguments.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["record"] => record_files(root, false),
        ["record", "--check"] => record_files(root, true),
        ["check"] => check(root),
        ["version", version] => set_version(root, version),
        ["rebind"] => rebind(root, false),
        ["rebind", "--check"] => rebind(root, true),
        ["tools", names @ ..] if !names.is_empty() => refresh_tools(root, names),
        ["inventory"] => inventory::inventory(root, false),
        ["inventory", "--check"] => inventory::inventory(root, true),
        ["contracts"] => derive_contracts(root, false),
        ["contracts", "--check"] => derive_contracts(root, true),
        ["creatures"] => creatures::creatures(root, false),
        ["creatures", "--check"] => creatures::creatures(root, true),
        _ => {
            eprintln!(
                "usage: cargo xtask srd-lite record [--check] | tools NAME... | tools --all | version X.Y.Z                  | rebind [--check] | check | inventory [--check] | contracts [--check] | creatures [--check]"
            );
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(failure) => {
            eprintln!("srd-lite: {failure}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{BundledPackages, BundledSources, NormalizedPackageDraft, Value};

    /// A runtime that is not YAML is named with its line before any command runs: a plain
    /// scalar with ": " inside it, as a hand-written expression can have.
    #[test]
    fn a_runtime_that_is_not_yaml_names_its_line() {
        let broken = "tools:\n  t:\n    - set:\n        value: _a + '; new spell: ' + _b\n";
        let message = super::runtime_yaml_error(broken).unwrap();
        assert!(message.contains(super::RUNTIME), "{message}");
        assert!(message.contains("line 4"), "{message}");
        let root = crate::util::root();
        assert_eq!(
            super::runtime_yaml_error(&crate::util::read_text(&root.join(super::RUNTIME)).unwrap()),
            None
        );
    }

    /// A pin without a runtime hash (as an older `record` wrote it) or with another runtime's
    /// fails the check by itself, naming the hash; the bundled runtime's passes.
    #[test]
    fn the_check_names_a_missing_or_wrong_runtime_hash() {
        let runtime = "a".repeat(64);
        let old = "{\n  \"package_id\": \"sylvia.srd-lite.bg3\",\n  \"version\": \"0.3.40\",\n  \"archive_sha256\": \"00\"\n}\n";
        let missing = super::runtime_pin_problem(old, &runtime).unwrap();
        assert!(missing.contains("has no runtime_sha256"), "{missing}");
        let pin = |hash: &str| {
            sylvia_owner::preinstall::SrdPin {
                runtime_sha256: Some(hash.to_owned()),
                ..sylvia_owner::preinstall::SrdPin::from_json(old).unwrap()
            }
            .to_json()
        };
        let wrong = super::runtime_pin_problem(&pin(&"b".repeat(64)), &runtime).unwrap();
        assert!(wrong.contains("is not the bundled runtime's"), "{wrong}");
        assert_eq!(super::runtime_pin_problem(&pin(&runtime), &runtime), None);
        assert!(super::runtime_pin_problem("not a pin", &runtime).is_some());
    }

    /// The checked-in records are exactly what the sources regenerate.
    #[test]
    fn the_checked_in_srd_records_match_their_sources() {
        let root = crate::util::root();
        assert_eq!(super::stale(&root).unwrap(), Vec::<String>::new());
    }

    /// A part of the record that a content file holds comes from that file, whichever of the two
    /// was edited by hand, and the difference names the part.
    #[test]
    fn a_hand_edit_to_a_part_the_content_holds_is_named_and_put_right() {
        let sources = BundledSources::from_repository_root(&crate::util::root());
        let (primary, reference) = BundledPackages::new(sources).srd_source_drafts().unwrap();
        let record = |primary: &NormalizedPackageDraft| {
            let records = super::regenerate_from(primary.clone(), reference.clone()).unwrap();
            serde_json::from_slice::<Value>(&records[0].bytes).unwrap()
        };
        let current = record(&primary);
        let parts = [
            (super::CHARACTER_STATE, "participant_artifacts", "entity_state_schema"),
            (super::CHARACTER_STATE, "participant_artifacts", "initial_state_calculations"),
            (super::CHARACTER_STATE, "participant_artifacts", "initial_state_validation"),
            (super::CAMPAIGN_STATE, "state_schemas", "schema"),
        ];
        for (file, list, part) in parts {
            let named = format!("{list}[0].{part}");

            // The record edited by hand.
            let mut edited = primary.clone();
            edited.record[list][0][part] = Value::Null;
            assert_eq!(record(&edited), current, "{named}");
            let on_disk = Value::Object(edited.record);
            assert!(super::differing(&on_disk, &current).contains(&named), "{named}");

            // The content file edited, and the record not regenerated.
            let mut edited = primary.clone();
            let (_, raw) = edited.payloads.iter_mut().find(|(path, _)| path == file).unwrap();
            let mut content: Value = serde_json::from_slice(raw).unwrap();
            match &mut content[part] {
                Value::Array(calculations) => drop(calculations.pop().unwrap()),
                block => block["description"] = "Edited by hand.".into(),
            }
            *raw = serde_json::to_vec(&content).unwrap();
            let expected = record(&edited);
            assert_eq!(expected[list][0][part], content[part]);
            let mut differing = super::differing(&current, &expected);
            assert!(differing.contains(&named), "{differing:?}");
            // Besides the part: its hash, and the file's own entry and the package's.
            differing.retain(|path| *path != named && !path.starts_with("files["));
            let hash = "participant_artifacts[0].schema_sha256";
            let others = if list == "participant_artifacts" {
                vec!["content_sha256", hash]
            } else {
                vec!["content_sha256"]
            };
            assert_eq!(differing, others, "{named}");
        }
        let mut edited = primary.clone();
        edited.record["participant_artifacts"][0]["schema_sha256"] = "0".repeat(64).into();
        assert_eq!(record(&edited), current);
    }

    /// The checked-in input inventory is what the record's annotations generate.
    #[test]
    fn the_checked_in_inventory_matches_the_record() {
        let root = crate::util::root();
        let record = crate::util::read_json(&root.join(super::PRIMARY_RECORD)).unwrap();
        let text = super::inventory::inventory_text(&record).unwrap();
        assert_eq!(crate::util::read_text(&root.join(super::inventory::INVENTORY)).unwrap(), text);
    }

    /// SRD Lite has no finding under the ruleset check's rules `srd-lite check` held it to. Each
    /// rule's own cases are in `sylvia_app::ruleset_check`'s tests.
    #[test]
    fn srd_lite_has_no_findings_under_the_absorbed_rules() {
        assert_eq!(super::absorbed_findings(&crate::util::root()).unwrap(), Vec::<String>::new());
    }

    /// Only the known drifts differ from their runtime parameters.
    #[test]
    fn tool_schemas_drift_only_where_known() {
        let root = crate::util::root();
        let mut drifted = super::drifted(&root).unwrap();
        drifted.sort();
        assert_eq!(drifted, super::KNOWN_DRIFT.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>());
    }

    /// The checked-in derived contracts are what the casting tools' contracts give.
    #[test]
    fn the_derived_contracts_follow_the_casting_tools() {
        super::derive_contracts(&crate::util::root(), true).unwrap();
    }

    /// A derived contract unites the sources' lists, keeps only the tool's own inputs and, where
    /// its selector has choices, only those values.
    #[test]
    fn a_derived_contract_keeps_the_tools_inputs_and_spells() {
        use serde_json::json;
        let source = |name: &str, common: serde_json::Value, by_value: serde_json::Value| {
            json!({"name": name, "input_schema": {"x-sylvia-gm-argument-contracts": {
                "version": 1, "selector": "spell", "field": "spell_arguments",
                "derived_from_sha256": "s", "common": common, "by_value": by_value,
            }}})
        };
        let tools = vec![
            source(
                "begin_srd_spell_action",
                json!(["caster", "known_area"]),
                json!({"bless": ["material"], "fireball": ["known_area", "origin"]}),
            ),
            source(
                "cast_spell_outside_combat",
                json!(["caster"]),
                json!({"bless": ["material"], "fireball": ["origin", "far"]}),
            ),
        ];
        let reaction = json!({"properties": {
            "spell": {"type": "string", "enum": ["fireball"]},
            "caster": {}, "origin": {}, "far": {},
        }});
        assert_eq!(
            super::derived_contract(&tools, &reaction).unwrap(),
            json!({"version": 1, "selector": "spell", "field": "spell_arguments", "derived_from_sha256": "s",
                   "common": ["caster"], "by_value": {"fireball": ["far", "origin"]}})
        );
        let open = json!({"properties": {"spell": {"type": "string"}, "caster": {}, "known_area": {}, "material": {}}});
        assert_eq!(
            super::derived_contract(&tools, &open).unwrap()["by_value"],
            json!({"bless": ["material"], "fireball": ["known_area"]})
        );
        let mut differing = tools.clone();
        differing[1]["input_schema"]["x-sylvia-gm-argument-contracts"]["field"] = json!("other");
        assert!(super::derived_contract(&differing, &open).is_err());
    }
}
