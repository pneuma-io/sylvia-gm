//! Structural and cross-reference validation of a Ruleset's executable layer (tools,
//! procedures, definitions, model-facing declarations).
//!
//! Every function returns the recorded list of messages, in the recorded order, or the
//! `TypeError` the recorded rules raise on the same data (an unhashable value where a set
//! lookup happens, keys that cannot be sorted together, a non-text value given to a pattern
//! match). Messages are copied byte for byte. Two places depended on per-process string
//! hashing and are fixed here (`differences.md`): the "Did you mean" suggestion breaks ties by
//! sorted order, and the effect walk visits handler bodies in sorted handler order.
//!
//! This file holds the entry points and the document's top-level shape. Each section's
//! validation is a child module: `tools` (tools and parameters), `effects` (effects,
//! conditions and procedures), `spatial` (the spatial effects), `definitions` (definition tables
//! and the lookups into them), and `common`, the helpers they share.

mod common;
mod definitions;
mod effects;
mod spatial;
mod tools;

pub use common::{
    levenshtein, suggest, EffectKind, RulesetProblem, VALID_EFFECT_KEYS, VALID_PARAM_TYPES, VALID_TRIGGERS,
};
pub use effects::validate_effects;
pub use tools::validate_parameter_declarations;

use super::data_ops::{contains, keys, to_str};
use super::parameter_declarations::{resolve_parameter_declarations, ParameterDeclarationError};
use crate::error::{EngineError, EngineResult};
use sylvia_base::yaml::{self, Data, YamlError};

use common::*;
use definitions::{validate_definition_lookups, validate_definition_row_schemas};
use effects::{validate_dry_runs, validate_procedures};
use tools::{
    validate_model_decision_boundary, validate_model_decision_scope, validate_model_tool_availability,
    validate_tools,
};

// ── Top level ──────────────────────────────────────────────────────────────────

/// What [`validate_ruleset`] raises instead of returning findings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RulesetTextError {
    /// A `TypeError` from validation itself.
    Validation(EngineError),
    /// Aliases that make the document contain itself (`differences.md` row 25).
    Recursive,
}

/// Loads the YAML, reporting a YAML error as the one finding (`"YAML syntax error: …"` or
/// `"YAML value error: …"`), then runs [`validate_ruleset_data`].
pub fn validate_ruleset(yaml_content: &str) -> Result<Errors, RulesetTextError> {
    let loaded = match yaml::safe_load(yaml_content) {
        Ok(loaded) => loaded,
        Err(YamlError::Syntax(message)) => return Ok(vec![format!("YAML syntax error: {message}")]),
        Err(error) => return Ok(vec![format!("YAML value error: {error}")]),
    };
    let data = loaded.to_data().map_err(|_| RulesetTextError::Recursive)?.unwrap_or(Data::None);
    validate_ruleset_data(&data).map_err(RulesetTextError::Validation)
}

pub fn validate_ruleset_data(data: &Data) -> EngineResult<Errors> {
    Ok(validate_ruleset_problems(data)?.into_iter().map(|problem| problem.message).collect())
}

/// [`validate_ruleset_data`]'s messages in the same order, each with the runtime path of the
/// part it is about: the tool or procedure for theirs, otherwise the section.
pub fn validate_ruleset_problems(data: &Data) -> EngineResult<Vec<RulesetProblem>> {
    let section = |key: &str| if key.is_empty() { "$".to_owned() } else { format!("$.{key}") };
    let mut problems: Vec<RulesetProblem> = Vec::new();
    let mut add = |key: &str, errors: Errors| problems.extend(at(section(key), errors));
    let Data::Dict(pairs) = data else {
        add("", vec!["Ruleset YAML must be a mapping (dict) at top level".into()]);
        return Ok(problems);
    };
    add("parameter_declarations", validate_parameter_declarations(pairs)?);
    let resolved = match resolve_parameter_declarations(pairs) {
        Ok(resolved) => resolved,
        Err(ParameterDeclarationError { message }) => {
            add("parameter_declarations", vec![message]);
            return Ok(problems);
        }
    };
    let data = Data::Dict(resolved);
    let Data::Dict(pairs) = &data else { unreachable!() };
    let is_package_runtime = contains(pairs, "sylvia_gm_runtime");
    if is_package_runtime {
        if contains(pairs, "meta") {
            add("meta", vec!["'meta' is manifest-owned and is not allowed in package runtime YAML".into()]);
        }
    } else {
        match get(&data, "meta") {
            Some(meta @ Data::Dict(meta_pairs)) => match meta.get_str("id") {
                None if !contains(meta_pairs, "id") => {
                    add("meta", vec!["meta.id is required (canonical ruleset identifier)".into()]);
                }
                Some(id) if !is_kebab(&to_str(id)) => {
                    add("meta", vec![format!("meta.id '{}' must be lowercase kebab-case", to_str(id))]);
                }
                _ => {}
            },
            _ => add("", vec!["Missing required section: 'meta'".into()]),
        }
    }
    drop(add);

    let empty = Data::Dict(Vec::new());
    let tools = get(&data, "tools").unwrap_or(&empty);
    let mut all_tool_names: Vec<Data> = Vec::new();
    match tools {
        Data::Dict(tool_pairs) => {
            all_tool_names = keys(tool_pairs);
            let actions = super::character_building::action_tools(&data);
            let actions: Vec<&str> = actions.iter().map(|(_, action)| action.as_str()).collect();
            problems.extend(validate_tools(tool_pairs, &actions)?);
        }
        _ => problems.extend(at(section("tools"), vec!["'tools' section must be a mapping".into()])),
    }
    let mut add = |key: &str, errors: Errors| problems.extend(at(section(key), errors));

    if is_package_runtime && contains(pairs, "model_tool_availability") {
        add(
            "model_tool_availability",
            vec!["'model_tool_availability' is manifest-owned and is not allowed in runtime YAML".into()],
        );
    } else if !is_package_runtime {
        add(
            "model_tool_availability",
            validate_model_tool_availability(
                get(&data, "model_tool_availability").unwrap_or(&empty),
                &all_tool_names,
            ),
        );
    }
    let boundary = get(&data, "model_decision_boundary");
    let scope = get(&data, "model_decision_scope");
    let present = |value: Option<&Data>| value.is_some_and(|v| !matches!(v, Data::None));
    if present(boundary) && present(scope) {
        add(
            "model_decision_boundary",
            vec!["Ruleset may declare only one model decision boundary form".into()],
        );
    }
    add("model_decision_boundary", validate_model_decision_boundary(boundary.unwrap_or(&Data::None))?);
    add("model_decision_scope", validate_model_decision_scope(scope.unwrap_or(&Data::None)));
    drop(add);

    let procedures = get(&data, "procedures").unwrap_or(&empty);
    match procedures {
        Data::Dict(procedure_pairs) => {
            problems.extend(validate_procedures(procedure_pairs, &all_tool_names)?)
        }
        _ => {
            problems.extend(at(section("procedures"), vec!["'procedures' section must be a mapping".into()]))
        }
    }

    if let Data::Dict(tool_pairs) = tools {
        for (part, label, steps, owners) in
            [("tools", "Tool", "effects", tools), ("procedures", "Procedure", "steps", procedures)]
        {
            let Data::Dict(owners) = owners else { continue };
            for (name, definition) in owners {
                let name = to_str(name);
                if let Some(effects) = get(definition, steps) {
                    let errors = validate_dry_runs(&format!("{label} '{name}'"), effects, tool_pairs);
                    problems.extend(at(format!("$.{part}.{name}"), errors));
                }
            }
        }
    }

    let definitions = match get(&data, "definitions") {
        None | Some(Data::None) => Vec::new(),
        Some(Data::Dict(definition_pairs)) => definition_pairs.clone(),
        Some(_) => {
            problems.extend(at(
                section("definitions"),
                vec!["'definitions' section must be a mapping or null".into()],
            ));
            Vec::new()
        }
    };
    match get(&data, "definition_row_schemas").unwrap_or(&empty) {
        Data::Dict(schemas) => {
            problems.extend(at(
                section("definition_row_schemas"),
                validate_definition_row_schemas(&definitions, schemas)?,
            ));
            let mut owners: Vec<(String, String, Data, Data)> = Vec::new();
            if let Data::Dict(tool_pairs) = tools {
                for (name, definition) in tool_pairs {
                    if matches!(definition, Data::Dict(_)) {
                        let effects =
                            definition.get_str("effects").cloned().unwrap_or(Data::List(Vec::new()));
                        let name = to_str(name);
                        owners.push((
                            format!("$.tools.{name}"),
                            format!("Tool '{name}'"),
                            definition.clone(),
                            effects,
                        ));
                    }
                }
            }
            if let Data::Dict(procedure_pairs) = procedures {
                for (name, definition) in procedure_pairs {
                    if matches!(definition, Data::Dict(_)) {
                        let steps = definition.get_str("steps").cloned().unwrap_or(Data::List(Vec::new()));
                        let name = to_str(name);
                        owners.push((
                            format!("$.procedures.{name}"),
                            format!("Procedure '{name}'"),
                            Data::Dict(Vec::new()),
                            steps,
                        ));
                    }
                }
            }
            problems.extend(validate_definition_lookups(&owners, &definitions, schemas)?);
        }
        _ => problems.extend(at(
            section("definition_row_schemas"),
            vec!["'definition_row_schemas' section must be a mapping".into()],
        )),
    }

    if let (Some(guarantees), Data::Dict(tool_pairs)) = (get(&data, "action_guarantees"), tools) {
        problems.extend(at(
            section("action_guarantees"),
            super::action_guarantees::validate(guarantees, tool_pairs),
        ));
    }

    if let Some(narrative) = get(&data, "narrative") {
        if !matches!(narrative, Data::None | Data::Dict(_)) {
            problems.extend(at(
                section("narrative"),
                vec!["'narrative' section must be a mapping or null".into()],
            ));
        }
    }
    Ok(problems)
}

#[cfg(test)]
mod tests {
    #[test]
    fn recursive_yaml_is_refused() {
        assert_eq!(super::validate_ruleset("&a {x: *a}"), Err(super::RulesetTextError::Recursive));
        assert_eq!(
            super::validate_ruleset("&a [*a]"),
            Err(super::RulesetTextError::Recursive),
            "refused before the top-level type check"
        );
    }

    use super::*;

    /// The level-up card's declaration: exactly its four tool and parameter names.
    #[test]
    fn the_advancement_declaration_names_its_tools_and_parameters() {
        let ruleset = |advancement: &str| {
            format!(
                "meta:\n  id: ok\nmodel_decision_boundary:\n  active_actor:\n    namespace: s\n    key: a\n  \
                 actor_entities:\n    namespace: s\n    key: e\n  participant_control:\n    field: control\n    \
                 player_values: [player]\n  default_owner: gm\n  advancement:\n{advancement}"
            )
        };
        let invalid = |advancement: &str| {
            super::validate_ruleset(&ruleset(advancement))
                .unwrap()
                .iter()
                .any(|error| error == "Model decision advancement fields are invalid")
        };
        let good = "    options: read_options\n    intent: level_up\n    actor_parameter: character\n    \
                    actor_state_parameter: character_state\n";
        assert!(!invalid(good));
        assert!(invalid("    options: read_options\n    intent: level_up\n    actor_parameter: character\n"));
        assert!(invalid(&format!("{good}    prompt: hi\n")));
        assert!(invalid(&good.replace("read_options", "read options")));
        assert!(invalid(&good.replace("level_up", "")));
    }

    /// What says a character is out of play: one field of its state, the plain value it then has, and
    /// the Ruleset's own words for it.
    #[test]
    fn out_of_play_names_a_field_a_value_and_its_words() {
        let invalid = |out: &str| {
            super::validate_ruleset(&format!(
                "meta:\n  id: ok\nmodel_decision_boundary:\n  active_actor: {{namespace: s, key: a}}\n  \
                 actor_entities: {{namespace: s, key: e}}\n  participant_control: {{field: control, player_values: \
                 [player]}}\n  default_owner: gm\n  out_of_play: {out}\n"
            ))
            .unwrap()
            .iter()
            .any(|error| error.contains("out_of_play"))
        };
        let says = "says: {one: is ashore, several: are ashore}";
        assert!(!invalid(&format!("{{field: afloat, equals: false, {says}}}")));
        assert!(!invalid(&format!("{{field: place, equals: ashore, {says}}}")));
        for out in [
            "field: afloat",
            "field: '', equals: false",
            "field: a.b, equals: 1",
            "field: afloat, equals: null",
            "field: afloat, equals: [false]",
        ] {
            assert!(invalid(&format!("{{{out}, {says}}}")), "{out}");
        }
        assert!(invalid("afloat") && invalid("{field: afloat, equals: false}"), "no words");
        let long = "x".repeat(81);
        for one in ["''", "' is ashore'", "is ashore.", "\"is\\nashore\"", "[ashore]", long.as_str()] {
            let out = format!("{{field: afloat, equals: false, says: {{one: {one}, several: are ashore}}}}");
            assert!(invalid(&out), "{out}");
        }
        assert!(invalid("{field: afloat, equals: false, says: {one: is ashore}}"), "no words for several");
    }

    /// Each problem names the part it is about as data, in the same order as the messages.
    #[test]
    fn problems_carry_the_path_of_the_tool_procedure_or_section() {
        let text = "meta:\n  id: ok\ntools:\n  Bad_Name:\n    effects: []\nprocedures:\n  tidy:\n    steps: []\nnarrative: 5\n";
        let data = yaml::safe_load(text).unwrap().to_data().unwrap().unwrap();
        let problems = validate_ruleset_problems(&data).unwrap();
        let mut paths: Vec<&str> = problems.iter().map(|problem| problem.path.as_str()).collect();
        paths.dedup();
        assert_eq!(paths, ["$.tools.Bad_Name", "$.procedures.tidy", "$.narrative"]);
        let messages: Vec<String> = problems.into_iter().map(|problem| problem.message).collect();
        assert_eq!(messages, validate_ruleset_data(&data).unwrap());
    }

    #[test]
    fn patterns_follow_python_re() {
        assert!(
            is_snake_tool_name("roll_check") && is_snake_tool_name("roll\n") && !is_snake_tool_name("Roll")
        );
        assert!(is_kebab("srd-lite") && is_kebab("a1-b2\n") && !is_kebab("a--b") && !is_kebab("1a"));
        assert!(is_trigger_name("on_turn_start") && !is_trigger_name("on_turn_start\n"));
        assert!(is_spatial_template("{a.b}") && !is_spatial_template("{a.}") && !is_spatial_template("{}"));
        assert!(is_state_path("state.map.grid") && !is_state_path("state."));
        assert!(is_choice_identity("a.b:c-d_1") && !is_choice_identity(".a"));
        assert!(is_short_identifier(&"a".repeat(64)) && !is_short_identifier(&"a".repeat(65)));
    }

    #[test]
    fn levenshtein_matches_python() {
        assert_eq!(levenshtein("kitten", "sitting"), 3);
        assert_eq!(levenshtein("", "abc"), 3);
        let triggers: Vec<Data> = VALID_TRIGGERS.iter().map(|t| Data::Str((*t).into())).collect();
        let near = suggest(&Data::Str("on_turn_strat".into()), &triggers).unwrap();
        assert_eq!(near.as_deref(), Some("on_turn_start"));
        // Only names are suggested: a non-text option or target has no suggestion (VE1).
        assert_eq!(suggest(&Data::Str("x".into()), &[Data::Int(1)]).unwrap(), None);
        assert_eq!(suggest(&Data::Int(1), &triggers).unwrap(), None);
    }
}
