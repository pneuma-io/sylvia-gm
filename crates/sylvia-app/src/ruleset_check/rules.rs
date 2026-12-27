//! The rules of [`super::check_package`], one function each.

use super::finding::finding;
use super::PACKAGE_RECORD_PATH;
use crate::action_guarantees::package_problems_at;
use crate::package_library::validate_admitted_package_runtimes;
use crate::package_runtime::{
    load_authored_runtime_yaml, runtime_dot_less_write_diagnostics, runtime_unparsed_expression_diagnostics,
    with_feature_uses, PACKAGE_RUNTIME_PATH,
};
use serde_json::json;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::{named_inputs, RulesetDiagnostic};
use sylvia_domain::package_archive::AdmittedPackageArchive;
use sylvia_domain::package_library::{PackageManifest, ToolDeclaration, ENGINE_FEATURE_CHARACTER_BUILDING};
use sylvia_engine::ruleset::authoring_shape::runtime_effect_field_errors;
use sylvia_engine::ruleset::character_features;
use sylvia_engine::ruleset::expression_names::{exports, missing_inputs, unknown_names};
use sylvia_engine::ruleset::model::{check_ruleset_file, ModelRefusal};
use sylvia_engine::ruleset::state_draft::Access;
use sylvia_engine::ruleset::state_kinds::Declarations;
use sylvia_engine::ruleset::{resolve_parameter_declarations, validate_ruleset_problems, RulesetProblem};

/// The schema key of a tool's argument contract.
const CONTRACT_KEY: &str = "x-sylvia-gm-argument-contracts";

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
        // Every rule about tools reads the features' uses in the tool that uses them; what it finds
        // is given at the author's own words.
        let (raw, origins) = with_feature_uses(&raw);
        let raw = &*raw;
        let mut found = Vec::new();
        found.extend(effect_fields(id, raw));
        let resolved = match raw {
            Data::Dict(pairs) => resolve_parameter_declarations(pairs).ok().map(Data::Dict),
            _ => None,
        };
        found.extend(configuration(id, resolved.as_ref()));
        found.extend(executable(id, raw));
        found.extend(runtime_dot_less_write_diagnostics(id, bytes));
        found.extend(runtime_unparsed_expression_diagnostics(id, bytes));
        found.extend(resolved.as_ref().map(|resolved| names(id, resolved)).unwrap_or_default());
        found.extend(resolved.as_ref().map(|resolved| export_names(id, resolved)).unwrap_or_default());
        found.extend(resolved.as_ref().map(|resolved| call_inputs(id, resolved)).unwrap_or_default());
        found.extend(
            resolved.as_ref().and_then(|resolved| character_building_feature(self.manifest, resolved)),
        );
        found.extend(resolved.as_ref().map(|resolved| character_building(id, resolved)).unwrap_or_default());
        found
            .extend(resolved.iter().flat_map(|resolved| private_actions(id, &self.manifest.tools, resolved)));
        found.extend(resolved.iter().flat_map(|resolved| opens_nothing(id, resolved)));
        found.extend(guarantees_missing(id, raw));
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
        let (state_found, writes) =
            resolved.as_ref().map(|resolved| state(id, raw, resolved, self.manifest)).unwrap_or_default();
        found.extend(state_found);
        let record: Json = serde_json::from_str(&self.manifest.canonical_json).unwrap_or(Json::Null);
        let declarations = Declarations::read(raw, &super::state_draft::declared(&record));
        let features = character_features::declared(raw);
        found.extend(super::rules_controls::controls(
            id,
            self.manifest,
            &record,
            declarations.as_ref(),
            &runtime_tools,
            features.as_ref(),
        ));
        found.extend(super::rules_character_lines::character_lines(
            id,
            self.manifest,
            &record,
            declarations.as_ref(),
        ));
        found.extend(super::rules_map_sides::map_sides(id, self.manifest, &runtime_tools));
        found.extend(super::rules_item_names::placeholders(id, self.manifest));
        found.extend(super::rules_resources::resources(
            id,
            self.manifest,
            raw,
            declarations.as_ref(),
            &writes,
            &runtime_tools,
        ));
        found.extend(super::rules_features::features(
            self.manifest,
            raw,
            declarations.as_ref(),
            &runtime_tools,
        ));
        for finding in &mut found {
            finding.path = finding.path.take().map(|path| origins.restored(&path));
        }
        found
    }
}

/// The runtime's state declarations against what its tools read and write, and each write to a
/// declared kind's field.
fn state(
    id: &str,
    raw: &Data,
    resolved: &Data,
    manifest: &PackageManifest,
) -> (Vec<RulesetDiagnostic>, Vec<(String, Access)>) {
    let record: Json = serde_json::from_str(&manifest.canonical_json).unwrap_or(Json::Null);
    let declared = super::state_draft::declared(&record);
    let (found, writes) = sylvia_engine::ruleset::state_kinds::check_with_writes(raw, resolved, &declared);
    let found = found
        .into_iter()
        .map(|found| {
            let guidance = match found.code {
                "state_kinds_missing" => {
                    "Declare each kind of state the tools hold under state_kinds; `cargo xtask ruleset draft-state` \
                     drafts them from the tools."
                }
                "state_field_undeclared" => {
                    "Declare the field in its kind, or correct the name. A declaration with properties and no \
                     additionalProperties is closed here, unlike JSON Schema's default: give a map \
                     additionalProperties."
                }
                "state_field_never_written" => {
                    "Write the field where the state is made, or remove the declaration and what reads it."
                }
                "state_field_type_undeclared" => "Write a value of the declared type, or widen the declaration.",
                "state_holder_kind_missing" => "Give the parameter or the create_entity step a 'kind:'.",
                "state_participant_kind_missing" => {
                    "Give the participant artifact an 'entity_kind': the kind in state_kinds its entity is."
                }
                "state_kind_unknown" => "Declare the kind under state_kinds, or correct its name.",
                "state_engine_field_declared" => "Remove the declaration: the engine declares the field.",
                "state_kind_schema_outside_kind" => {
                    "Declare in the kind every field, element, type and value the schema allows, or narrow the \
                     schema; \
                     the kind may require only what the schema requires or a starting calculation sets."
                }
                _ => {
                    "Write the declaration with type, properties, items, additionalProperties, required and the \
                     limits enum, minimum, maximum, minLength, maxLength, minItems, maxItems and uniqueItems only."
                }
            };
            // Findings about a participant artifact are the record's.
            let file = if found.path.starts_with("$.participant_artifacts") {
                PACKAGE_RECORD_PATH
            } else {
                PACKAGE_RUNTIME_PATH
            };
            finding(found.code, id, file, Some(found.path), found.message, guidance)
        })
        .collect();
    (found, writes)
}

/// Names expressions and placeholders read that nothing in their tool's scope provides.
fn names(id: &str, resolved: &Data) -> Vec<RulesetDiagnostic> {
    unknown_names(resolved)
        .into_iter()
        .map(|unknown| {
            let guidance = match unknown.code {
                "runtime_expression_name_unknown" => {
                    "Write literal text as a quoted string ('text'); otherwise declare the name as a parameter, set \
                     it earlier in the tool, or correct it."
                }
                "runtime_hyphenated_word_reads_names" => {
                    "Put quotes round the word ('some-word'); for a subtraction, put spaces round the minus sign."
                }
                _ => {
                    "Declare the name as a parameter, set it earlier in the tool, or correct it; a placeholder with \
                     no value leaves a gap in the text."
                }
            };
            finding(unknown.code, id, PACKAGE_RUNTIME_PATH, Some(unknown.path), unknown.message, guidance)
        })
        .collect()
}

/// Names a call asks the tool it calls for, which that tool never sets.
fn export_names(id: &str, resolved: &Data) -> Vec<RulesetDiagnostic> {
    exports(resolved)
        .unknown
        .into_iter()
        .map(|unknown| {
            finding(
                unknown.code,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(unknown.path),
                unknown.message,
                "Set the name in the called tool, before any step that may skip it, or correct or remove it here.",
            )
        })
        .collect()
}

/// Inputs a call leaves out that the tool it calls requires.
fn call_inputs(id: &str, resolved: &Data) -> Vec<RulesetDiagnostic> {
    missing_inputs(resolved)
        .into_iter()
        .map(|missing| {
            finding(
                missing.code,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(missing.path),
                missing.message,
                "Pass the input here, or give it a default or make it optional in the called tool.",
            )
        })
        .collect()
}

/// The calls [`export_names`] can't decide. A runtime that doesn't load has none.
pub(super) fn undecided_exports(bytes: &[u8]) -> usize {
    match load_authored_runtime_yaml(bytes) {
        Some(Data::Dict(pairs)) => resolve_parameter_declarations(&pairs)
            .map_or(0, |resolved| exports(&Data::Dict(resolved)).undecided),
        _ => 0,
    }
}

/// A `character_building` section in a package that doesn't require the feature: a Sylvia without
/// it would install the package and play on as if the section weren't there.
fn character_building_feature(manifest: &PackageManifest, resolved: &Data) -> Option<RulesetDiagnostic> {
    use sylvia_engine::ruleset::character_building::SECTION;
    let feature = Json::from(ENGINE_FEATURE_CHARACTER_BUILDING);
    let required =
        manifest.compatibility["requires"].as_array().is_some_and(|requires| requires.contains(&feature));
    let declared = resolved.get_str(SECTION).is_some_and(|section| !matches!(section, Data::None));
    (declared && !required).then(|| {
        finding(
            "character_building_feature",
            &manifest.package_id,
            PACKAGE_RUNTIME_PATH,
            Some(format!("$.{SECTION}")),
            format!(
                "The Ruleset builds characters by its rules, but the package doesn't require \
                 '{ENGINE_FEATURE_CHARACTER_BUILDING}'. A Sylvia too old to read this section would \
                 play the Ruleset without it and say nothing."
            ),
            "Add \"character_building.v1\" to the package's compatibility.requires.",
        )
    })
}

/// The `character_building` section and its apply tools.
fn character_building(id: &str, resolved: &Data) -> Vec<RulesetDiagnostic> {
    sylvia_engine::ruleset::character_building::check(resolved)
        .into_iter()
        .map(|found| {
            finding(
                found.code,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(format!("$.{}", found.path)),
                found.message,
                &found.guidance,
            )
        })
        .collect()
}

/// Each flow's `action` that the package doesn't declare as a public tool: a card runs only public
/// tools, and so does the Game Master, who may take a level too.
fn private_actions(id: &str, tools: &[ToolDeclaration], resolved: &Data) -> Vec<RulesetDiagnostic> {
    let private = |(flow, action): (&str, String)| {
        if tools.iter().any(|tool| tool.name == action) {
            return None;
        }
        Some(finding(
            "character_building_action",
            id,
            PACKAGE_RUNTIME_PATH,
            Some(format!("$.character_building.{flow}.action")),
            format!("The tool '{action}' isn't one of the package's public tools, so the player's card can't use it."),
            "Declare it among the package record's tools, or name a tool that is.",
        ))
    };
    let actions = sylvia_engine::ruleset::character_building::action_tools(resolved);
    actions.into_iter().filter_map(private).collect()
}

/// Each precondition whose `opens` can't work: the Ruleset has no choices outside a level, or the
/// control would have nothing to say when it is off.
fn opens_nothing(id: &str, resolved: &Data) -> Vec<RulesetDiagnostic> {
    let building = resolved.get_str("character_building");
    let offered = building.is_some_and(|building| building.get_str("between_levels").is_some());
    let Some(Data::Dict(tools)) = resolved.get_str("tools") else { return Vec::new() };
    let mut found = Vec::new();
    for (name, tool) in tools {
        let (Data::Str(name), Some(Data::List(conditions))) = (name, tool.get_str("pre_conditions")) else {
            continue;
        };
        for (index, condition) in conditions.iter().enumerate() {
            let said =
                matches!(condition.get_str("reason"), Some(Data::Str(reason)) if !reason.trim().is_empty());
            let (message, guidance) = match condition.get_str("opens") {
                Some(_) if !offered => (
                    "the Ruleset has no character_building.between_levels, so there is no card to open",
                    "Declare the choices in character_building.between_levels, or take opens out.",
                ),
                Some(_) if !said => (
                    "it has no reason, so the player isn't told what to choose",
                    "Add reason: what the player has to choose first, in the game's own terms.",
                ),
                _ => continue,
            };
            found.push(finding(
                "precondition_opens",
                id,
                PACKAGE_RUNTIME_PATH,
                Some(format!("$.tools.{name}.pre_conditions[{index}].opens")),
                format!("tool '{name}': {message}"),
                guidance,
            ));
        }
    }
    found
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
    let problems = match validate_ruleset_problems(raw) {
        Ok(problems) => problems,
        Err(error) => vec![RulesetProblem { path: "$".into(), message: error.to_string() }],
    };
    problems
        .into_iter()
        .map(|problem| {
            finding(
                "ruleset_executable_invalid",
                id,
                PACKAGE_RUNTIME_PATH,
                Some(problem.path),
                problem.message,
                "Correct the named tool, procedure or declaration as the message says.",
            )
        })
        .collect()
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

/// The runtime's tools, by name, each parameter ID replaced by its pooled descriptor.
fn runtime_tools(resolved: &Data) -> Vec<(String, &Data)> {
    match resolved.get_str("tools") {
        Some(Data::Dict(tools)) => tools
            .iter()
            .filter_map(|(name, tool)| match name {
                Data::Str(name) => Some((name.clone(), tool)),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
}

pub(super) fn runtime_tool<'a>(runtime: &[(String, &'a Data)], name: &str) -> Option<&'a Data> {
    runtime.iter().find(|(known, _)| known == name).map(|(_, tool)| *tool)
}

/// A runtime value as JSON, as the record writes it.
fn json_of(value: &Data) -> Json {
    value.to_loaded().to_json().unwrap_or(Json::Null)
}

fn text_of(value: Option<&Data>) -> Option<&str> {
    match value {
        Some(Data::Str(text)) => Some(text),
        _ => None,
    }
}

/// Whether a runtime value counts as set: not null, false, zero or empty.
fn truthy(value: &Data) -> bool {
    match value {
        Data::None => false,
        Data::Bool(flag) => *flag,
        Data::Int(number) => *number != 0,
        Data::Float(number) => *number != 0.0,
        Data::Str(text) => !text.is_empty(),
        Data::List(items) | Data::Tuple(items) => !items.is_empty(),
        Data::Dict(pairs) => !pairs.is_empty(),
        _ => true,
    }
}

/// The schema a public input has from its runtime parameter: the authored property (what the
/// runtime doesn't own, such as a description the runtime lacks or a role annotation) with the
/// keys the parameter owns set over it, in the order `cargo xtask srd-lite` writes them. `None`
/// for a parameter bound from state, which is no public input.
fn parameter_property(parameter: &Data, authored: Option<&Json>) -> Option<(String, Json, bool)> {
    if parameter.get_str("from_state").is_some_and(|value| !matches!(value, Data::None)) {
        return None;
    }
    let name = text_of(parameter.get_str("name")).unwrap_or_default().to_owned();
    let kind = text_of(parameter.get_str("type")).unwrap_or("string");
    let base = match kind {
        "enum" => {
            json!({"type": "string", "enum": parameter.get_str("enum_values").map_or(Json::Null, json_of)})
        }
        "string" | "entity_id" => json!({"type": "string"}),
        "entity_id_list" => json!({"type": "array", "items": {"type": "string"}}),
        other => json!({"type": other}),
    };
    let mut property = authored.filter(|value| value.is_object()).cloned().unwrap_or_else(|| json!({}));
    for (key, value) in base.as_object().into_iter().flatten() {
        property[key] = value.clone();
    }
    match text_of(parameter.get_str("resolve")) {
        Some(reference @ ("participant" | "entity")) => property["x-sylvia-gm-reference"] = json!(reference),
        Some("entity_list") if property["items"].is_object() => {
            property["items"]["x-sylvia-gm-reference"] = json!("entity");
        }
        _ => {}
    }
    if let Some(description) = parameter.get_str("description").filter(|value| truthy(value)) {
        property["description"] = json_of(description);
    }
    if let Some(derive) = parameter.get_str("model_derive") {
        property["x-sylvia-gm-derived"] = json_of(derive);
    }
    if kind == "array" {
        if let Some(items) = parameter.get_str("items") {
            property["items"] = json_of(items);
        }
    }
    if matches!(parameter.get_str("model_hidden"), Some(Data::Bool(true))) {
        property["x-sylvia-gm-model-hidden"] = json!(true);
    }
    if matches!(parameter.get_str("model_required"), Some(Data::Bool(true))) {
        property["x-sylvia-gm-model-required"] = json!(true);
    }
    for (source, target) in [
        ("minimum", "minimum"),
        ("maximum", "maximum"),
        ("min_items", "minItems"),
        ("max_items", "maxItems"),
        ("unique_items", "uniqueItems"),
    ] {
        if let Some(value) = parameter.get_str(source) {
            property[target] = json_of(value);
        }
    }
    // The runtime treats an omitted `required` as required.
    let required = parameter.get_str("required").is_none_or(truthy);
    Some((name, property, required))
}

/// A public tool's whole input schema as its runtime parameters give it, the one derivation the
/// check compares against and `cargo xtask srd-lite` writes. It is `existing` (the authored
/// schema) with the keys the runtime owns set over it: `type` (an object), `properties` (one per
/// parameter not bound from state, the last of a twice-declared name winning, built on the
/// authored property of that name), `required` (the parameters the runtime requires, in order)
/// and `additionalProperties` (false). A tool with no parameters gets empty `properties`.
pub fn input_schema(runtime_tool: &Data, existing: &Json) -> Json {
    let authored = existing.get("properties");
    let parameters = match runtime_tool.get_str("parameters") {
        Some(Data::List(parameters)) => parameters.as_slice(),
        _ => &[],
    };
    let mut properties = json!({});
    let mut required = Vec::new();
    for parameter in parameters {
        let name = text_of(parameter.get_str("name")).unwrap_or_default();
        let existing = authored.and_then(|properties| properties.get(name));
        let Some((name, property, is_required)) = parameter_property(parameter, existing) else { continue };
        if is_required {
            required.push(json!(name));
        }
        properties[name.as_str()] = property;
    }
    let mut schema = if existing.is_object() { existing.clone() } else { json!({}) };
    schema["type"] = json!("object");
    schema["properties"] = properties;
    schema["required"] = Json::Array(required);
    schema["additionalProperties"] = json!(false);
    schema
}

/// The runtime's tools by name, each parameter ID expanded into a copy of its pooled descriptor,
/// for a caller that derives input schemas with [`input_schema`]; or why the pool doesn't resolve.
pub fn resolved_runtime_tools(runtime: &Data) -> Result<Vec<(String, Data)>, String> {
    let Data::Dict(pairs) = runtime else { return Ok(Vec::new()) };
    let resolved = Data::Dict(resolve_parameter_declarations(pairs).map_err(|error| error.message)?);
    Ok(runtime_tools(&resolved).into_iter().map(|(name, tool)| (name, tool.clone())).collect())
}

/// The keys of a public tool's input schema that differ from [`input_schema`]'s, alphabetically.
fn drifted_keys(declared: &ToolDeclaration, runtime_tool: &Data) -> Vec<&'static str> {
    let schema = json!(declared.input_schema);
    let expected = input_schema(runtime_tool, &schema);
    ["additionalProperties", "properties", "required", "type"]
        .into_iter()
        .filter(|key| schema.get(key) != expected.get(key))
        .collect()
}

pub(super) fn schema_drift(
    id: &str,
    tools: &[ToolDeclaration],
    runtime: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for (index, tool) in tools.iter().enumerate() {
        let Some(runtime_tool) = runtime_tool(runtime, &tool.name) else { continue };
        let differ = drifted_keys(tool, runtime_tool);
        if !differ.is_empty() {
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
    runtime: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let mut found = Vec::new();
    for tool in tools {
        let Some(runtime_tool) = runtime_tool(runtime, &tool.name) else { continue };
        let properties = tool.input_schema.get("properties");
        let mut texts = Vec::new();
        for part in ["pre_conditions", "effects"] {
            refusal_texts(runtime_tool.get_str(part), &format!("$.tools.{}.{part}", tool.name), &mut texts);
        }
        for (path, text) in texts {
            for input in named_inputs(&text) {
                if !properties.is_some_and(|properties| properties.get(&input).is_some()) {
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
fn refusal_texts(node: Option<&Data>, path: &str, texts: &mut Vec<(String, String)>) {
    match node {
        Some(Data::Dict(pairs)) => {
            for (key, value) in pairs {
                let Data::Str(key) = key else { continue };
                let here = format!("{path}.{key}");
                match (key.as_str(), value) {
                    ("error", Data::Str(text)) => texts.push((here, text.clone())),
                    _ => refusal_texts(Some(value), &here, texts),
                }
            }
        }
        Some(Data::List(items) | Data::Tuple(items)) => {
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
        let properties = tool.input_schema.get("properties");
        let mut named: Vec<&str> =
            contract["common"].as_array().into_iter().flatten().filter_map(Json::as_str).collect();
        for names in contract["by_value"].as_object().into_iter().flat_map(|map| map.values()) {
            named.extend(names.as_array().into_iter().flatten().filter_map(Json::as_str));
        }
        let mut unknown: Vec<&str> = named
            .into_iter()
            .filter(|name| !properties.is_some_and(|properties| properties.get(*name).is_some()))
            .collect();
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

pub(super) fn card_engine_fields(id: &str, runtime: &[(String, &Data)]) -> Vec<RulesetDiagnostic> {
    let path_shown = |path: &str| ["_id", "_ids", "position"].iter().any(|end| path.ends_with(end));
    let label_shown = |label: &str| {
        label
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .any(|word| matches!(word.to_lowercase().as_str(), "id" | "ids" | "position"))
    };
    let mut found = Vec::new();
    for (name, tool) in runtime {
        let Some(card) = tool.get_str("metadata").and_then(|metadata| metadata.get_str("result_card")) else {
            continue;
        };
        for part in ["summary", "details"] {
            let rows = match card.get_str(part) {
                Some(Data::List(rows)) => rows.as_slice(),
                _ => &[],
            };
            for (index, row) in rows.iter().enumerate() {
                let label = text_of(row.get_str("label")).unwrap_or_default();
                let shown =
                    text_of(row.get_str("value").and_then(|value| value.get_str("path"))).unwrap_or_default();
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
