//! SRD Lite's package claims, regenerated from its sources.
//!
//!     cargo xtask srd-lite record [--check]
//!     cargo xtask srd-lite tools NAME... | --all
//!     cargo xtask srd-lite version X.Y.Z
//!     cargo xtask srd-lite rebind [--check]
//!     cargo xtask srd-lite check
//!     cargo xtask srd-lite inventory [--check]
//!     cargo xtask srd-lite contracts [--check]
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
//! (tools, surfaces, capabilities) is carried from the authored record. The files are sorted JSON
//! indented by two, with a final newline. `--check` writes nothing and
//! fails when either file would change.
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
//! `rebind` rebinds the bundled Lite Plans to the current SRD Lite ([`plans`]) and re-pins what
//! quotes them ([`pin`]). `--check` writes nothing and fails when a Plan or a Builder reference
//! is stale.
//!
//! `check` runs `record --check` and `rebind --check`, and fails when a tool's schema has drifted
//! from its runtime parameters, apart from the drifts [`KNOWN_DRIFT`] lists, or when the input
//! inventory ([`inventory`]) is stale.
//!
//! `inventory` writes `docs/design/engine-actions-inventory.md` from the record's input
//! annotations; `--check` fails when it would change.
//!
//! `contracts` writes the argument contracts of the spell tools that take theirs from the two
//! hand-kept casting contracts ([`DERIVED_CONTRACTS`]), then runs `record`; `--check` (also part
//! of `check`) fails when one would change.

mod inventory;
mod pin;
mod plans;

use crate::fail;
use crate::util::{error, read, read_json, read_text, write, Result};
use serde_json::{json, Map, Value};
use std::path::Path;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::validate_admitted_package_runtimes;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_base::json::{dumps, Dump};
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

/// Both SRD records as the materializer completes them from the current sources.
pub(crate) fn regenerate(root: &Path) -> Result<Vec<Regenerated>> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let (primary, reference) =
        bundled.srd_source_drafts().map_err(|e| error(format!("SRD drafts: {}", e.message())))?;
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

/// The records that differ from what is on disk.
pub(crate) fn stale(root: &Path) -> Result<Vec<&'static str>> {
    let mut differ = Vec::new();
    for record in regenerate(root)? {
        if read(&root.join(record.path))? != record.bytes {
            differ.push(record.path);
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
            differ.push(SRD_PIN_PATH);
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
/// descriptors (`resolve_parameter_declarations`).
pub(crate) fn runtime_tools(root: &Path) -> Result<Map<String, Value>> {
    let text = read_text(&root.join(RUNTIME))?;
    let loaded = sylvia_base::yaml::safe_load(&text).map_err(|e| error(format!("{RUNTIME}: {e}")))?;
    let runtime = loaded.to_json().map_err(|e| error(format!("{RUNTIME}: {e:?}")))?;
    let pool = runtime.get("parameter_declarations").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut tools = runtime.get("tools").and_then(Value::as_object).cloned().unwrap_or_default();
    for (name, tool) in &mut tools {
        let Some(Value::Array(parameters)) = tool.get_mut("parameters") else { continue };
        for parameter in parameters {
            if let Value::String(id) = parameter {
                *parameter = pool
                    .get(id.as_str())
                    .cloned()
                    .ok_or_else(|| error(format!("{name}: undeclared parameter {id}")))?;
            }
        }
    }
    Ok(tools)
}

/// `_tool_schema(tool, existing_schema)`: a public tool's input schema from its runtime
/// parameters, keeping the authored keys of `existing` that the runtime doesn't own.
pub(crate) fn tool_schema(tool: &Value, existing: &Map<String, Value>) -> Map<String, Value> {
    let empty = Map::new();
    let existing_properties = existing.get("properties").and_then(Value::as_object).unwrap_or(&empty);
    let mut properties = Map::new();
    let mut required = Vec::new();
    for parameter in tool.get("parameters").and_then(Value::as_array).into_iter().flatten() {
        if parameter.get("from_state").is_some_and(|value| !value.is_null()) {
            continue;
        }
        let name = parameter["name"].as_str().unwrap_or_default().to_owned();
        let kind = parameter.get("type").and_then(Value::as_str).unwrap_or("string");
        let base = match kind {
            "enum" => json!({"type": "string", "enum": parameter["enum_values"].clone()}),
            "string" | "entity_id" => json!({"type": "string"}),
            "entity_id_list" => json!({"type": "array", "items": {"type": "string"}}),
            other => json!({"type": other}),
        };
        let mut child = match existing_properties.get(&name) {
            Some(Value::Object(authored)) => authored.clone(),
            _ => Map::new(),
        };
        child.extend(base.as_object().cloned().unwrap_or_default());
        match parameter.get("resolve").and_then(Value::as_str) {
            Some("participant") => {
                child.insert("x-sylvia-gm-reference".into(), "participant".into());
            }
            Some("entity") => {
                child.insert("x-sylvia-gm-reference".into(), "entity".into());
            }
            Some("entity_list") => {
                if let Some(Value::Object(items)) = child.get_mut("items") {
                    items.insert("x-sylvia-gm-reference".into(), "entity".into());
                }
            }
            _ => {}
        }
        if let Some(description) = parameter.get("description").filter(|value| truthy(value)) {
            child.insert("description".into(), description.clone());
        }
        if let Some(derive) = parameter.get("model_derive") {
            child.insert("x-sylvia-gm-derived".into(), derive.clone());
        }
        if kind == "array" {
            if let Some(items) = parameter.get("items") {
                child.insert("items".into(), items.clone());
            }
        }
        if parameter.get("model_hidden") == Some(&Value::Bool(true)) {
            child.insert("x-sylvia-gm-model-hidden".into(), true.into());
        }
        if parameter.get("model_required") == Some(&Value::Bool(true)) {
            child.insert("x-sylvia-gm-model-required".into(), true.into());
        }
        for (source, target) in [
            ("minimum", "minimum"),
            ("maximum", "maximum"),
            ("min_items", "minItems"),
            ("max_items", "maxItems"),
            ("unique_items", "uniqueItems"),
        ] {
            if let Some(value) = parameter.get(source) {
                child.insert(target.into(), value.clone());
            }
        }
        // The runtime treats an omitted `required` as required.
        if parameter.get("required").is_none_or(truthy) {
            required.push(Value::String(name.clone()));
        }
        properties.insert(name, Value::Object(child));
    }
    let mut schema = existing.clone();
    schema.insert("type".into(), "object".into());
    schema.insert("properties".into(), Value::Object(properties));
    schema.insert("required".into(), Value::Array(required));
    schema.insert("additionalProperties".into(), false.into());
    schema
}

/// Whether a JSON value counts as set: not null, false, zero or empty.
fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64() != Some(0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// Public tools whose checked-in schema differs from the one their runtime parameters give.
pub(crate) fn drifted(root: &Path) -> Result<Vec<String>> {
    let tools = runtime_tools(root)?;
    let record = read_json(&root.join(PRIMARY_RECORD))?;
    let mut differ = Vec::new();
    for tool in record["tools"].as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        let runtime = tools.get(name).ok_or_else(|| error(format!("{name} is not in the runtime")))?;
        let existing = tool["input_schema"].as_object().cloned().unwrap_or_default();
        if Value::Object(tool_schema(runtime, &existing)) != Value::Object(existing) {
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
        let runtime = tools.get(&name).ok_or_else(|| error(format!("{name} is not in the runtime")))?;
        let existing = tool["input_schema"].as_object().cloned().unwrap_or_default();
        tool["input_schema"] = Value::Object(tool_schema(runtime, &existing));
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
    if check {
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
    let rebound = plans::refresh(root, false)?;
    let changed = pin::pin(root, &rebound, &version)?;
    println!("rebound {} Plan(s); re-pinned {changed} file(s)", rebound.len());
    Ok(())
}

/// Everything `srd-lite check` checks; `check-release source` runs it too.
pub(crate) fn check(root: &Path) -> Result<()> {
    no_dot_less_writes(root)?;
    println!("SRD Lite's runtime writes no field without a '.' outside a '_' variable");
    no_unparsed_expressions(root)?;
    println!("SRD Lite's runtime expressions all parse");
    refusal_inputs(root)?;
    println!("SRD Lite refusals name only inputs their tools declare");
    let shown = engine_fields_on_cards(&runtime_tools(root)?);
    if !shown.is_empty() {
        fail!("SRD Lite result cards show engine fields players can't read:\n  {}", shown.join("\n  "));
    }
    println!("SRD Lite result cards show no ids or coordinates");
    record_files(root, true)?;
    rebind(root, true)?;
    let unexpected: Vec<String> =
        drifted(root)?.into_iter().filter(|name| !KNOWN_DRIFT.contains(&name.as_str())).collect();
    if !unexpected.is_empty() {
        fail!(
            "tool schemas differ from their runtime parameters (run `cargo xtask srd-lite tools NAME`): {}",
            unexpected.join(", ")
        );
    }
    println!("SRD Lite tool schemas match their runtime parameters");
    contract_inputs(root)?;
    println!("SRD Lite argument contracts name only inputs their tools declare");
    derive_contracts(root, true)?;
    guarantees_declared(root)?;
    println!("SRD Lite's runtime declares action_guarantees");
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

/// SRD Lite's runtime has no `set`, `increment` or `decrement` whose field has no `.` and isn't a
/// `_` variable: such a write lands in the combat state under an empty key and changes nothing.
/// The finding is the one the Builder's draft check corrects (`validate_admitted_package_authoring`);
/// package admission doesn't refuse it.
fn no_dot_less_writes(root: &Path) -> Result<()> {
    let found = dot_less_writes(&read(&root.join(RUNTIME))?);
    if !found.is_empty() {
        fail!("{RUNTIME} writes fields the rules never read:\n  {}", found.join("\n  "));
    }
    Ok(())
}

/// Each dot-less write's path and message.
fn dot_less_writes(runtime: &[u8]) -> Vec<String> {
    sylvia_app::package_runtime::runtime_dot_less_write_diagnostics(PRIMARY_ID, runtime)
        .into_iter()
        .map(|diagnostic| format!("{}: {}", diagnostic.path.unwrap_or_default(), diagnostic.message))
        .collect()
}

/// Each result-card row that would show players an engine field: a value read from an id or a
/// position, or a label that says it is one. Cards name creatures and say what happened; ids and
/// coordinates stay in the campaign state and the activity log.
fn engine_fields_on_cards(tools: &Map<String, Value>) -> Vec<String> {
    let path_shown = regex::Regex::new(r"(?:_ids?|position)$").expect("a valid pattern");
    let label_shown = regex::Regex::new(r"(?i)\bids?\b|\bposition\b").expect("a valid pattern");
    let mut found = Vec::new();
    for (name, tool) in tools {
        let Some(card) = tool.pointer("/metadata/result_card") else { continue };
        for part in ["summary", "details"] {
            for row in card.get(part).and_then(Value::as_array).into_iter().flatten() {
                let label = row.get("label").and_then(Value::as_str).unwrap_or_default();
                let path = row.pointer("/value/path").and_then(Value::as_str).unwrap_or_default();
                if path_shown.is_match(path) || label_shown.is_match(label) {
                    found.push(format!("{name}: {part} row '{label}' ({path})"));
                }
            }
        }
    }
    found
}

/// Every expression in SRD Lite's runtime parses: each string in a field the executor evaluates
/// (a `set` or `list_push` value, `publish` fields and the rest of `EVALUATED_VALUE_FIELDS`), which
/// it would otherwise keep as its own text so that a broken expression plays on as a string, and
/// each condition, which would otherwise fail the call wherever it's reached.
fn no_unparsed_expressions(root: &Path) -> Result<()> {
    let found = unparsed_expressions(&read(&root.join(RUNTIME))?);
    if !found.is_empty() {
        fail!("{RUNTIME} has expressions that don't parse:\n  {}", found.join("\n  "));
    }
    Ok(())
}

/// Each unparsed expression's path and message.
fn unparsed_expressions(runtime: &[u8]) -> Vec<String> {
    sylvia_app::package_runtime::runtime_unparsed_expression_diagnostics(PRIMARY_ID, runtime)
        .into_iter()
        .map(|diagnostic| format!("{}: {}", diagnostic.path.unwrap_or_default(), diagnostic.message))
        .collect()
}

/// Every input a public tool's own refusal texts name ("input 'x'", which the refusal turns into
/// `validation.field_paths`) is an input of that tool, so a misspelt or renamed input fails here
/// instead of pointing the Game Master at a field the tool doesn't have.
fn refusal_inputs(root: &Path) -> Result<()> {
    let record = read_json(&root.join(PRIMARY_RECORD))?;
    let unknown = unknown_refusal_inputs(&runtime_tools(root)?, &record);
    if !unknown.is_empty() {
        fail!("SRD Lite refusals name inputs their tools don't have:\n  {}", unknown.join("\n  "));
    }
    Ok(())
}

/// Each "tool: input 'x'" a public tool's refusal names that isn't in its input schema.
fn unknown_refusal_inputs(tools: &Map<String, Value>, record: &Value) -> Vec<String> {
    let mut unknown = Vec::new();
    for tool in record["tools"].as_array().into_iter().flatten() {
        let name = tool["name"].as_str().unwrap_or_default();
        let Some(runtime) = tools.get(name) else { continue };
        let properties = tool["input_schema"]["properties"].as_object();
        let mut texts = Vec::new();
        refusal_texts(runtime.get("pre_conditions"), &mut texts);
        refusal_texts(runtime.get("effects"), &mut texts);
        for text in texts {
            for input in sylvia_domain::error::named_inputs(&text) {
                if !properties.is_some_and(|properties| properties.contains_key(&input)) {
                    unknown.push(format!("{name}: input '{input}' in \"{text}\""));
                }
            }
        }
    }
    unknown
}

/// The refusal texts (`error`) anywhere under `node`.
fn refusal_texts(node: Option<&Value>, texts: &mut Vec<String>) {
    match node {
        Some(Value::Object(map)) => {
            for (key, value) in map {
                match (key.as_str(), value) {
                    ("error", Value::String(text)) => texts.push(text.clone()),
                    _ => refusal_texts(Some(value), texts),
                }
            }
        }
        Some(Value::Array(items)) => items.iter().for_each(|item| refusal_texts(Some(item), texts)),
        _ => {}
    }
}

/// SRD Lite's runtime declares `action_guarantees` (docs/design/engine-actions.md, section 8).
/// The section is optional for a Ruleset, and the Ruleset check validates it when present; this
/// makes sure a later edit of SRD Lite can't drop it and silently switch the host's guarantees
/// off.
fn guarantees_declared(root: &Path) -> Result<()> {
    let text = read_text(&root.join(RUNTIME))?;
    if !text.lines().any(|line| line == "action_guarantees:" || line.starts_with("action_guarantees: ")) {
        fail!("{RUNTIME} declares no action_guarantees section; the host's action guarantees would be off");
    }
    Ok(())
}

/// Every input a tool's argument contract names (`x-sylvia-gm-argument-contracts`: `common`
/// and each value's list) is an input of that tool, as the retired
/// `update_srd_argument_contracts.annotate` required. The contracts themselves came from an
/// analysis of the runtime that was not ported; a change to a spell's inputs must update its
/// contract by hand or port that analysis.
fn contract_inputs(root: &Path) -> Result<()> {
    let record = read_json(&root.join(PRIMARY_RECORD))?;
    for tool in record["tools"].as_array().into_iter().flatten() {
        let schema = &tool["input_schema"];
        let Some(contract) = schema.get("x-sylvia-gm-argument-contracts").filter(|value| !value.is_null())
        else {
            continue;
        };
        let properties = schema["properties"].as_object().cloned().unwrap_or_default();
        let mut named: Vec<&str> =
            contract["common"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        for names in contract["by_value"].as_object().into_iter().flat_map(|map| map.values()) {
            named.extend(names.as_array().into_iter().flatten().filter_map(Value::as_str));
        }
        let unknown: Vec<&str> = named.into_iter().filter(|name| !properties.contains_key(*name)).collect();
        if !unknown.is_empty() {
            fail!("{}: its argument contract names unknown inputs: {}", tool["name"], unknown.join(", "));
        }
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
        _ => {
            eprintln!(
                "usage: cargo xtask srd-lite record [--check] | tools NAME... | tools --all | version X.Y.Z                  | rebind [--check] | check | inventory [--check] | contracts [--check]"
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
        assert_eq!(super::stale(&root).unwrap(), Vec::<&str>::new());
    }

    /// The checked-in input inventory is what the record's annotations generate.
    #[test]
    fn the_checked_in_inventory_matches_the_record() {
        let root = crate::util::root();
        let record = crate::util::read_json(&root.join(super::PRIMARY_RECORD)).unwrap();
        let text = super::inventory::inventory_text(&record).unwrap();
        assert_eq!(crate::util::read_text(&root.join(super::inventory::INVENTORY)).unwrap(), text);
    }

    /// The shipped runtime has no dot-less write, and the check finds one where there is.
    #[test]
    fn dot_less_writes_are_found_and_the_shipped_runtime_has_none() {
        let root = crate::util::root();
        assert_eq!(
            super::dot_less_writes(&crate::util::read(&root.join(super::RUNTIME)).unwrap()),
            Vec::<String>::new()
        );
        let runtime = b"tools:\n  t:\n    effects:\n    - set: {field: spell, value: 1}\n    - set: {field: _spell, value: 1}\n    - condition: x\n      on_true:\n      - increment: {field: hp, amount: 1}\n      - decrement: {field: actor_state.hp, amount: 1}\n      - set: {field: '{target}', value: 1}\n";
        let found = super::dot_less_writes(runtime);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].starts_with("$.tools.t.effects[0].set.field: "), "{found:?}");
        assert!(found[1].starts_with("$.tools.t.effects[2].on_true[0].increment.field: "), "{found:?}");
    }

    /// The shipped runtime's expressions all parse, and the check finds each one that doesn't: in
    /// an evaluated value at any depth, and in a pre-condition, a `require`, an `aoe` filter and an
    /// effect's condition. Quoted text, bare words, `true`/`false`/`null` and log text are left alone.
    #[test]
    fn unparsed_expressions_are_found_and_the_shipped_runtime_has_none() {
        let root = crate::util::root();
        assert_eq!(
            super::unparsed_expressions(&crate::util::read(&root.join(super::RUNTIME)).unwrap()),
            Vec::<String>::new()
        );
        let runtime = b"tools:\n  t:\n    pre_conditions:\n    - {condition: 'actor.hp >', error: Hurt.}\n    - {condition: actor.hp > 0, error: Down.}\n    effects:\n    - set: {field: _a, value: '''Rage ended'''}\n    - set: {field: _b, value: Rage ended}\n    - set: {field: _c, value: fire}\n    - condition: x\n      on_true:\n      - list_push: {list: _d, value: [a.b, 'c[', 'null']}\n      - publish:\n          fields: {summary: {label: x +, value: 1}}\n      - require: {condition: 'a ==', error: Too far.}\n      - aoe: {aoe: {shape: sphere, size: 10, filter: 'hp >'}, do: []}\n    - set: {field: _e, value: 1}\n      condition: y and\n    - log: {level: combat, message: Rage ended}\n";
        let found = super::unparsed_expressions(runtime);
        let paths: Vec<&str> = found.iter().map(|line| line.split(": ").next().unwrap()).collect();
        assert_eq!(
            paths,
            [
                "$.tools.t.pre_conditions[0].condition",
                "$.tools.t.effects[1].set.value",
                "$.tools.t.effects[3].on_true[0].list_push.value[1]",
                "$.tools.t.effects[3].on_true[1].publish.fields.summary.label",
                "$.tools.t.effects[3].on_true[2].require.condition",
                "$.tools.t.effects[3].on_true[3].aoe.aoe.filter",
                "$.tools.t.effects[4].condition",
            ],
            "{found:?}"
        );
        assert!(found[1].contains("\"Rage ended\" doesn't parse as an expression"), "{found:?}");
        assert!(found[1].contains("the rules would use the text itself"), "{found:?}");
        assert!(found[5].contains("the area would leave out every creature"), "{found:?}");
        assert!(found[6].contains("the call fails wherever this condition is reached"), "{found:?}");
    }

    /// A refusal naming an input its tool lacks is found; the shipped package's refusals name
    /// only inputs their tools have.
    #[test]
    fn refusals_name_only_their_tools_inputs() {
        let root = crate::util::root();
        let record = super::read_json(&root.join(super::PRIMARY_RECORD)).unwrap();
        assert_eq!(
            super::unknown_refusal_inputs(&super::runtime_tools(&root).unwrap(), &record),
            Vec::<String>::new()
        );
        let tools = serde_json::json!({"t": {
            "pre_conditions": [{"condition": "x", "error": "Too far. Check input 'distance'."}],
            "effects": [{"condition": "y", "on_true": [
                {"require": {"condition": "z", "error": "Missing input 'distnace'."}}]}]}});
        let record = serde_json::json!({"tools": [
            {"name": "t", "input_schema": {"properties": {"distance": {"type": "number"}}}}]});
        assert_eq!(
            super::unknown_refusal_inputs(tools.as_object().unwrap(), &record),
            vec!["t: input 'distnace' in \"Missing input 'distnace'.\"".to_owned()]
        );
    }

    /// The shipped cards show no ids or coordinates, and a row that would is found.
    #[test]
    fn result_cards_show_no_engine_fields() {
        let root = crate::util::root();
        assert_eq!(
            super::engine_fields_on_cards(&super::runtime_tools(&root).unwrap()),
            Vec::<String>::new()
        );
        let tools = serde_json::json!({"t": {"metadata": {"result_card": {
            "summary": [
                {"label": "Creature", "value": {"path": "context.actor_state.name"}},
                {"label": "Actor", "value": {"path": "context._actor_state_id"}},
                {"label": "Summon ID", "value": {"path": "context.summon_state.name"}}],
            "details": [{"label": "Where", "value": {"path": "context._scene_actor_position"}}]}}}});
        assert_eq!(
            super::engine_fields_on_cards(tools.as_object().unwrap()),
            vec![
                "t: summary row 'Actor' (context._actor_state_id)".to_owned(),
                "t: summary row 'Summon ID' (context.summon_state.name)".to_owned(),
                "t: details row 'Where' (context._scene_actor_position)".to_owned(),
            ]
        );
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
