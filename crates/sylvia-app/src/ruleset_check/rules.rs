//! The rules of [`super::check_package`], one function each.

use super::PACKAGE_RECORD_PATH;
use crate::action_guarantees::package_problems_at;
use crate::package_library::validate_admitted_package_runtimes;
use crate::package_runtime::{
    load_authored_runtime_yaml, runtime_dot_less_write_diagnostics, runtime_unparsed_expression_diagnostics,
    PACKAGE_RUNTIME_PATH,
};
use serde_json::json;
use sylvia_base::yaml::Data;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::error::{named_inputs, RulesetDiagnostic};
use sylvia_domain::package_archive::AdmittedPackageArchive;
use sylvia_domain::package_library::{PackageManifest, ToolDeclaration};
use sylvia_engine::ruleset::authoring_shape::runtime_effect_field_errors;
use sylvia_engine::ruleset::model::{check_ruleset_file, ModelRefusal};
use sylvia_engine::ruleset::{resolve_parameter_declarations, validate_ruleset_data};

/// The schema key of a tool's argument contract.
const CONTRACT_KEY: &str = "x-sylvia-gm-argument-contracts";

/// A finding about `file`.
fn finding(
    code: &str,
    package_id: &str,
    file: &str,
    path: Option<String>,
    message: String,
    guidance: &str,
) -> RulesetDiagnostic {
    RulesetDiagnostic {
        code: code.into(),
        phase: if file == PACKAGE_RECORD_PATH { "package_record" } else { "runtime" }.into(),
        message,
        file: Some(file.into()),
        path,
        package_id: Some(package_id.into()),
        guidance: Some(guidance.into()),
        ..Default::default()
    }
}

/// What package admission refuses: its own diagnostics when it gives some, else its message.
/// A diagnostic that names no package is given the archive's one ruleset package, when there is
/// exactly one, so it can be matched with the same finding from its own rule.
pub(super) fn admission(admitted: &AdmittedPackageArchive) -> Vec<RulesetDiagnostic> {
    let Err(error) = validate_admitted_package_runtimes(admitted) else { return Vec::new() };
    let with_runtime: Vec<&str> = admitted
        .manifests
        .iter()
        .enumerate()
        .filter(|(index, _)| {
            admitted
                .files
                .iter()
                .any(|file| file.manifest == *index && file.file.path() == PACKAGE_RUNTIME_PATH)
        })
        .map(|(_, manifest)| manifest.package_id.as_str())
        .collect();
    let only = match with_runtime.as_slice() {
        [only] => Some((*only).to_owned()),
        _ => None,
    };
    if error.diagnostics().is_empty() {
        return vec![RulesetDiagnostic {
            code: "package_runtime_invalid".into(),
            phase: "admission".into(),
            message: error.message().to_owned(),
            package_id: only,
            guidance: Some(
                "Correct the package so that it installs; the message says what admission refused.".into(),
            ),
            ..Default::default()
        }];
    }
    error
        .diagnostics()
        .iter()
        .cloned()
        .map(|mut diagnostic| {
            if diagnostic.package_id.is_none() {
                diagnostic.package_id.clone_from(&only);
            }
            diagnostic
        })
        .collect()
}

/// One package of the archive and its runtime's bytes, if it has a runtime.
pub(super) struct Package<'a> {
    pub manifest: &'a PackageManifest,
    pub runtime: Option<&'a [u8]>,
}

impl Package<'_> {
    pub(super) fn findings(&self) -> Vec<RulesetDiagnostic> {
        let Some(bytes) = self.runtime else { return Vec::new() };
        let id = self.manifest.package_id.as_str();
        // A runtime admission can't read has admission's finding alone.
        let Some(raw) = load_authored_runtime_yaml(bytes) else { return Vec::new() };
        let mut found = Vec::new();
        found.extend(effect_fields(id, &raw));
        let resolved = match &raw {
            Data::Dict(pairs) => resolve_parameter_declarations(pairs).ok().map(Data::Dict),
            _ => None,
        };
        found.extend(configuration(id, resolved.as_ref()));
        found.extend(executable(id, &raw));
        found.extend(runtime_dot_less_write_diagnostics(id, bytes));
        found.extend(runtime_unparsed_expression_diagnostics(id, bytes));
        found.extend(guarantees_missing(id, &raw));
        found.extend(package_problems_at(id, &self.manifest.tools, bytes).into_iter().map(|problem| {
            finding(
                "action_guarantees_invalid",
                id,
                problem.file,
                Some(problem.path),
                problem.message,
                "Annotate the public action inputs the action guarantees need.",
            )
        }));
        let runtime_tools = resolved.as_ref().map(runtime_tools).unwrap_or_default();
        let tools = &self.manifest.tools;
        found.extend(schema_drift(id, tools, &runtime_tools));
        found.extend(refusal_inputs(id, tools, &runtime_tools));
        found.extend(contract_inputs(id, tools));
        found.extend(card_engine_fields(id, &runtime_tools));
        found
    }
}

fn effect_fields(id: &str, raw: &Data) -> Vec<RulesetDiagnostic> {
    runtime_effect_field_errors(raw)
        .unwrap_or_default()
        .into_iter()
        .map(|(path, message)| {
            finding(
                "runtime_effect_field_invalid",
                id,
                PACKAGE_RUNTIME_PATH,
                Some(path),
                message,
                "Read the package_runtime executable definition for this field.",
            )
        })
        .collect()
}

fn configuration(id: &str, resolved: Option<&Data>) -> Vec<RulesetDiagnostic> {
    let Some(json) = resolved.and_then(|data| data.to_loaded().to_json().ok()) else { return Vec::new() };
    let message = match check_ruleset_file(&json) {
        Ok(()) => return Vec::new(),
        Err(ModelRefusal::Invalid) => "a configuration section (abilities, skills, conditions, modes, magic and the rest) doesn't have the shape the format defines",
        Err(ModelRefusal::CrossReference) => {
            "a skill names an ability that isn't defined, or two skills or two conditions share a name"
        }
    };
    vec![finding(
        "ruleset_configuration_invalid",
        id,
        PACKAGE_RUNTIME_PATH,
        None,
        message.into(),
        "Correct the configuration section so it matches the ruleset format.",
    )]
}

fn executable(id: &str, raw: &Data) -> Vec<RulesetDiagnostic> {
    let messages = match validate_ruleset_data(raw) {
        Ok(messages) => messages,
        Err(error) => vec![error.to_string()],
    };
    messages
        .into_iter()
        .map(|message| {
            let path = quoted_after(&message, "Tool '")
                .map(|name| format!("$.tools.{name}"))
                .or_else(|| quoted_after(&message, "Procedure '").map(|name| format!("$.procedures.{name}")))
                .or_else(|| quoted_after(&message, "'").map(|section| format!("$.{section}")));
            finding(
                "ruleset_executable_invalid",
                id,
                PACKAGE_RUNTIME_PATH,
                path,
                message,
                "Correct the named tool, procedure or declaration as the message says.",
            )
        })
        .collect()
}

/// The text between `prefix` and the next `'`, when `message` starts with `prefix`.
fn quoted_after<'m>(message: &'m str, prefix: &str) -> Option<&'m str> {
    let rest = message.strip_prefix(prefix)?;
    rest.split_once('\'').map(|(name, _)| name)
}

fn guarantees_missing(id: &str, raw: &Data) -> Vec<RulesetDiagnostic> {
    let declared = raw.get_str("action_guarantees").is_some_and(|section| !matches!(section, Data::None));
    if declared {
        return Vec::new();
    }
    vec![finding(
        "action_guarantees_missing",
        id,
        PACKAGE_RUNTIME_PATH,
        Some("$".into()),
        "the runtime declares no action_guarantees section, so no action is checked before it is committed".into(),
        "Add an action_guarantees section: the measured facts, the turn and fight boundaries, and each pending state with its exits.",
    )]
}

/// The runtime's tools as JSON, each parameter ID replaced by its pooled descriptor.
fn runtime_tools(resolved: &Data) -> JsonMap {
    match resolved.get_str("tools").and_then(|tools| tools.to_loaded().to_json().ok()) {
        Some(Json::Object(tools)) => tools,
        _ => JsonMap::new(),
    }
}

pub(super) fn schema_drift(id: &str, tools: &[ToolDeclaration], runtime: &JsonMap) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let Some(runtime_tool) = runtime.get(&tool.name) else { continue };
        let expected = tool_schema(runtime_tool, &tool.input_schema);
        if expected != tool.input_schema {
            let differ: Vec<String> = expected
                .keys()
                .chain(tool.input_schema.keys())
                .filter(|key| expected.get(*key) != tool.input_schema.get(*key))
                .cloned()
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            found.push(finding(
                "tool_schema_drift",
                id,
                PACKAGE_RECORD_PATH,
                Some(format!("$.tools[{index}].input_schema")),
                format!(
                    "tool '{}': its input schema differs from the one its runtime parameters give, in {}",
                    tool.name,
                    differ.join(", ")
                ),
                "Rebuild the tool's input schema from its runtime parameters.",
            ));
        }
    }
    found
}

pub(super) fn refusal_inputs(
    id: &str,
    tools: &[ToolDeclaration],
    runtime: &JsonMap,
) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for tool in tools {
        let Some(runtime_tool) = runtime.get(&tool.name) else { continue };
        let properties = tool.input_schema.get("properties").and_then(Json::as_object);
        let mut texts = Vec::new();
        for part in ["pre_conditions", "effects"] {
            refusal_texts(runtime_tool.get(part), &format!("$.tools.{}.{part}", tool.name), &mut texts);
        }
        for (path, text) in texts {
            for input in named_inputs(&text) {
                if !properties.is_some_and(|properties| properties.contains_key(&input)) {
                    found.push(finding(
                        "refusal_input_unknown",
                        id,
                        PACKAGE_RUNTIME_PATH,
                        Some(path.clone()),
                        format!("tool '{}': the refusal \"{text}\" names input '{input}', which the tool doesn't have", tool.name),
                        "Name one of the tool's own inputs in the refusal, or add the input to the tool.",
                    ));
                }
            }
        }
    }
    found
}

/// Each refusal text (`error`) under `node`, with its path.
fn refusal_texts(node: Option<&Json>, path: &str, texts: &mut Vec<(String, String)>) {
    match node {
        Some(Json::Object(map)) => {
            for (key, value) in map {
                let here = format!("{path}.{key}");
                match (key.as_str(), value) {
                    ("error", Json::String(text)) => texts.push((here, text.clone())),
                    _ => refusal_texts(Some(value), &here, texts),
                }
            }
        }
        Some(Json::Array(items)) => {
            for (index, item) in items.iter().enumerate() {
                refusal_texts(Some(item), &format!("{path}[{index}]"), texts);
            }
        }
        _ => {}
    }
}

pub(super) fn contract_inputs(id: &str, tools: &[ToolDeclaration]) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let Some(contract) = tool.input_schema.get(CONTRACT_KEY).filter(|value| !value.is_null()) else {
            continue;
        };
        let properties = tool.input_schema.get("properties").and_then(Json::as_object);
        let mut named: Vec<&str> =
            contract["common"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        for names in contract["by_value"].as_object().into_iter().flat_map(|map| map.values()) {
            named.extend(names.as_array().into_iter().flatten().filter_map(Json::as_str));
        }
        let mut unknown: Vec<&str> =
            named.into_iter().filter(|name| !properties.is_some_and(|p| p.contains_key(*name))).collect();
        unknown.sort_unstable();
        unknown.dedup();
        if !unknown.is_empty() {
            found.push(finding(
                "contract_input_unknown",
                id,
                PACKAGE_RECORD_PATH,
                Some(format!("$.tools[{index}].input_schema.{CONTRACT_KEY}")),
                format!(
                    "tool '{}': its argument contract names inputs it doesn't have: {}",
                    tool.name,
                    unknown.join(", ")
                ),
                "Name only the tool's own inputs in its argument contract.",
            ));
        }
    }
    found
}

pub(super) fn card_engine_fields(id: &str, runtime: &JsonMap) -> Vec<RulesetDiagnostic> {
    let path_shown = |path: &str| ["_id", "_ids", "position"].iter().any(|end| path.ends_with(end));
    let label_shown = |label: &str| {
        label
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| matches!(word.to_lowercase().as_str(), "id" | "ids" | "position"))
    };
    let mut found = Vec::new();
    for (name, tool) in runtime {
        let Some(card) = tool.pointer("/metadata/result_card") else { continue };
        for part in ["summary", "details"] {
            for (index, row) in card.get(part).and_then(Json::as_array).into_iter().flatten().enumerate() {
                let label = row.get("label").and_then(Json::as_str).unwrap_or_default();
                let shown = row.pointer("/value/path").and_then(Json::as_str).unwrap_or_default();
                if path_shown(shown) || label_shown(label) {
                    found.push(finding(
                        "result_card_engine_field",
                        id,
                        PACKAGE_RUNTIME_PATH,
                        Some(format!("$.tools.{name}.metadata.result_card.{part}[{index}]")),
                        format!("tool '{name}': the result card's {part} row '{label}' shows {shown}, an id or a position players can't read"),
                        "Show the creature's name or what happened; leave ids and coordinates to the campaign state.",
                    ));
                }
            }
        }
    }
    found
}

/// A public tool's input schema from its runtime parameters, keeping the authored keys of
/// `existing` that the runtime doesn't own (descriptions the runtime lacks, argument contracts,
/// exposure, constraints).
pub fn tool_schema(tool: &Json, existing: &JsonMap) -> JsonMap {
    let empty = JsonMap::new();
    let existing_properties = existing.get("properties").and_then(Json::as_object).unwrap_or(&empty);
    let mut properties = JsonMap::new();
    let mut required = Vec::new();
    for parameter in tool.get("parameters").and_then(Json::as_array).into_iter().flatten() {
        if parameter.get("from_state").is_some_and(|value| !value.is_null()) {
            continue;
        }
        let name = parameter["name"].as_str().unwrap_or_default().to_owned();
        let kind = parameter.get("type").and_then(Json::as_str).unwrap_or("string");
        let base = match kind {
            "enum" => json!({"type": "string", "enum": parameter["enum_values"].clone()}),
            "string" | "entity_id" => json!({"type": "string"}),
            "entity_id_list" => json!({"type": "array", "items": {"type": "string"}}),
            other => json!({"type": other}),
        };
        let mut child = match existing_properties.get(&name) {
            Some(Json::Object(authored)) => authored.clone(),
            _ => JsonMap::new(),
        };
        child.extend(base.as_object().cloned().unwrap_or_default());
        match parameter.get("resolve").and_then(Json::as_str) {
            Some("participant") => {
                child.insert("x-sylvia-gm-reference".into(), "participant".into());
            }
            Some("entity") => {
                child.insert("x-sylvia-gm-reference".into(), "entity".into());
            }
            Some("entity_list") => {
                if let Some(Json::Object(items)) = child.get_mut("items") {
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
        if parameter.get("model_hidden") == Some(&Json::Bool(true)) {
            child.insert("x-sylvia-gm-model-hidden".into(), true.into());
        }
        if parameter.get("model_required") == Some(&Json::Bool(true)) {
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
            required.push(Json::String(name.clone()));
        }
        properties.insert(name, Json::Object(child));
    }
    let mut schema = existing.clone();
    schema.insert("type".into(), "object".into());
    schema.insert("properties".into(), Json::Object(properties));
    schema.insert("required".into(), Json::Array(required));
    schema.insert("additionalProperties".into(), false.into());
    schema
}

/// Whether a JSON value counts as set: not null, false, zero or empty.
fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(number) => number.as_f64() != Some(0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}
