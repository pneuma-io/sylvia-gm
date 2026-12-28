//! Tools and their parameters: the tool table, model-facing availability, campaign preparation,
//! the model decision boundary and scope, parameter declarations and preconditions.

use crate::error::{EngineResult, ErrorKind};
use crate::ruleset::character_building::PICKS;
use crate::ruleset::data_ops::{
    self, contains, declared, has_keys, in_str_set, keys_equal, keys_except, to_str,
};
use sylvia_base::text::strip;
use sylvia_base::yaml::Data;

use super::common::*;
use super::definitions::validate_definition_schema;
use super::effects::validate_effects;

// ── Tools ──────────────────────────────────────────────────────────────────────

/// `checked_actions` are the tools whose `picks` the engine checks (a `character_building` flow's `action`).
pub(super) fn validate_tools(
    tools: &[(Data, Data)],
    checked_actions: &[&str],
) -> EngineResult<Vec<RulesetProblem>> {
    let mut problems = Vec::new();
    for (tool_name, tool_def) in tools {
        // Its answers are checked against the choices on offer, so they may be an open object.
        let is_action = matches!(tool_name, Data::Str(name) if checked_actions.contains(&name.as_str()));
        let checked_input = is_action.then_some(PICKS);
        problems.extend(at(
            format!("$.tools.{}", to_str(tool_name)),
            validate_tool(tool_name, tool_def, checked_input)?,
        ));
    }
    Ok(problems)
}

/// One tool's problems.
fn validate_tool(tool_name: &Data, tool_def: &Data, checked_input: Option<&str>) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    {
        let name = to_str(tool_name);
        let Data::Dict(_) = tool_def else {
            errors.push(format!("Tool '{name}': must be a mapping"));
            return Ok(errors);
        };
        // A name that is not text is not snake_case either (VE1).
        if !matches!(tool_name, Data::Str(tool_text) if is_snake_tool_name(tool_text)) {
            errors.push(format!("Tool '{name}': invalid name (must be snake_case)"));
        }
        match tool_def.get_str("parameters").cloned().unwrap_or(Data::List(Vec::new())) {
            Data::List(params) => errors.extend(validate_tool_params(&name, &params, checked_input)?),
            Data::None => {}
            _ => errors.push(format!("Tool '{name}': 'parameters' must be a list")),
        }
        if let Data::List(pre_conditions) =
            tool_def.get_str("pre_conditions").cloned().unwrap_or(Data::List(Vec::new()))
        {
            errors.extend(validate_pre_conditions(&name, &pre_conditions));
        }
        match tool_def.get_str("effects").cloned().unwrap_or(Data::List(Vec::new())) {
            Data::List(effects) => errors.extend(validate_effects(&name, &effects)?),
            Data::None => {}
            _ => errors.push(format!("Tool '{name}': 'effects' must be a list")),
        }
        if let Some(metadata @ Data::Dict(_)) = tool_def.get_str("metadata").or(Some(&Data::Dict(Vec::new())))
        {
            if let Some(category) = metadata.get_str("category") {
                if !matches!(category, Data::None | Data::Str(_)) {
                    errors.push(format!("Tool '{name}': metadata.category must be a string"));
                }
            }
            let model_behavior = metadata.get_str("model_behavior").cloned().unwrap_or(Data::None);
            let behavior_kind = match &model_behavior {
                Data::Dict(_) => model_behavior.get_str("kind").cloned().unwrap_or(Data::None),
                other => other.clone(),
            };
            let known = matches!(&behavior_kind, Data::None)
                || matches!(&behavior_kind, Data::Str(kind) if [
                    "optional",
                    "required_engine_transition",
                    "required_ruleset_decision",
                    "leaves_player_intent_pending",
                    "resolves_player_intent",
                    "supports_player_intent",
                ].contains(&kind.as_str()));
            if !known {
                errors.push(format!("Tool '{name}': metadata.model_behavior is unsupported"));
            }
            if let Data::Dict(behavior_pairs) = &model_behavior {
                if keys_equal(behavior_pairs, &["kind", "state_predicates"]) {
                    let predicates =
                        model_behavior.get_str("state_predicates").cloned().unwrap_or(Data::None);
                    let declaration = Data::Dict(vec![(Data::Str("state_predicates".into()), predicates)]);
                    let availability = Data::Dict(vec![(tool_name.clone(), declaration)]);
                    let prefix = format!("Model tool '{name}'");
                    let replacement = format!("Tool '{name}' metadata.model_behavior");
                    errors.extend(
                        validate_model_tool_availability(&availability, std::slice::from_ref(tool_name))
                            .into_iter()
                            .map(|error| error.replace(&prefix, &replacement)),
                    );
                } else {
                    errors.push(format!("Tool '{name}': metadata.model_behavior fields are invalid"));
                }
            }
        }
    }
    Ok(errors)
}

pub(super) fn validate_model_tool_availability(value: &Data, tool_names: &[Data]) -> Errors {
    let Data::Dict(pairs) = value else {
        return vec!["'model_tool_availability' section must be a mapping".into()];
    };
    let mut errors = Errors::new();
    for (tool_name, declaration) in pairs {
        let name = to_str(tool_name);
        if !tool_names.iter().any(|known| sylvia_base::yaml::data_key_eq(known, tool_name)) {
            errors.push(format!("Model tool availability references unknown runtime tool '{name}'"));
            continue;
        }
        let Data::Dict(declaration_pairs) = declaration else {
            errors.push(format!("Model tool '{name}' availability must contain only state_predicates"));
            continue;
        };
        if !keys_equal(declaration_pairs, &["state_predicates"]) {
            errors.push(format!("Model tool '{name}' availability must contain only state_predicates"));
            continue;
        }
        let Some(Data::List(predicates)) = declaration.get_str("state_predicates") else {
            errors.push(format!("Model tool '{name}' state_predicates must be a list"));
            continue;
        };
        for (index, predicate) in predicates.iter().enumerate() {
            let shape_ok = match predicate {
                Data::Dict(predicate_pairs) => {
                    keys_equal(predicate_pairs, &["namespace", "key", "equals"])
                        || keys_equal(predicate_pairs, &["namespace", "key", "equals", "negated"])
                }
                _ => false,
            };
            if !shape_ok {
                errors.push(format!("Model tool '{name}' state predicate {index} has invalid fields"));
                continue;
            }
            if !nonblank(predicate.get_str("namespace")) {
                errors.push(format!("Model tool '{name}' state predicate {index} requires a namespace"));
            }
            if !nonblank(predicate.get_str("key")) {
                errors.push(format!("Model tool '{name}' state predicate {index} requires a key"));
            }
            if let Some(negated) = predicate.get_str("negated") {
                if !matches!(negated, Data::Bool(_)) {
                    errors
                        .push(format!("Model tool '{name}' state predicate {index} negated must be boolean"));
                }
            }
        }
    }
    errors
}

fn validate_campaign_preparation(value: Option<&Data>) -> Errors {
    let Some(value) = value.filter(|v| !matches!(v, Data::None)) else { return Vec::new() };
    let fields = ["queue_field", "intent", "actor_parameter", "prompt"];
    let valid_shape = match value {
        Data::Dict(pairs) => {
            keys_equal(pairs, &fields)
                && fields.iter().all(|name| {
                    text(value.get_str(name)).is_some_and(|t| (1..=2000).contains(&t.chars().count()))
                })
        }
        _ => false,
    };
    if !valid_shape {
        return vec!["Model decision preparation fields are invalid".into()];
    }
    if ["queue_field", "intent", "actor_parameter"]
        .iter()
        .any(|name| !data_ops::str_is_alnum(&text(value.get_str(name)).unwrap_or("").replace('_', "")))
    {
        return vec!["Model decision preparation identifiers are invalid".into()];
    }
    Vec::new()
}

/// The level-up card's declaration: the internal tool that reads a character's next-level
/// choices (`options`) and the tool that applies a level (`intent`), whose `actor_parameter`
/// names the character. Absent when the Ruleset offers no card.
fn validate_campaign_advancement(value: Option<&Data>) -> Errors {
    let Some(value) = value.filter(|v| !matches!(v, Data::None)) else { return Vec::new() };
    let fields = ["options", "intent", "actor_parameter", "actor_state_parameter"];
    let valid = match value {
        Data::Dict(pairs) => {
            keys_equal(pairs, &fields)
                && fields.iter().all(|name| {
                    text(value.get_str(name)).is_some_and(|t| {
                        (1..=64).contains(&t.chars().count()) && data_ops::str_is_alnum(&t.replace('_', ""))
                    })
                })
        }
        _ => false,
    };
    if valid {
        Vec::new()
    } else {
        vec!["Model decision advancement fields are invalid".into()]
    }
}

fn is_state_reference(reference: &Data) -> Option<bool> {
    let Data::Dict(pairs) = reference else { return None };
    if !keys_equal(pairs, &["namespace", "key"]) {
        return None;
    }
    Some(nonblank(reference.get_str("namespace")) && nonblank(reference.get_str("key")))
}

pub(super) fn validate_model_decision_boundary(value: &Data) -> EngineResult<Errors> {
    if matches!(value, Data::None) {
        return Ok(Vec::new());
    }
    let required = ["active_actor", "actor_entities", "participant_control", "default_owner"];
    let shape_ok = match value {
        Data::Dict(pairs) => {
            has_keys(pairs, &required)
                && keys_except(
                    pairs,
                    &[
                        "active_actor",
                        "actor_entities",
                        "participant_control",
                        "default_owner",
                        "preparation",
                        "advancement",
                        "isolated_participant",
                        "out_of_play",
                    ],
                )
                .is_empty()
        }
        _ => false,
    };
    if !shape_ok {
        return Ok(vec!["'model_decision_boundary' fields are invalid".into()]);
    }
    let field = |name: &str| value.get_str(name).expect("required field present");
    let mut errors = Errors::new();
    for name in ["active_actor", "actor_entities"] {
        match is_state_reference(field(name)) {
            None => errors.push(format!("Model decision boundary {name} must be a state reference")),
            Some(false) => errors.push(format!("Model decision boundary {name} reference is invalid")),
            Some(true) => {}
        }
    }
    let control = field("participant_control");
    let control_ok = match control {
        Data::Dict(pairs) => {
            has_keys(pairs, &["field", "player_values"])
                && keys_except(pairs, &["field", "player_values", "actor_participant_field"]).is_empty()
        }
        _ => false,
    };
    if control_ok {
        let Data::Dict(control_pairs) = control else { unreachable!() };
        if contains(control_pairs, "actor_participant_field")
            && !text(control.get_str("actor_participant_field")).is_some_and(is_short_identifier)
        {
            errors.push("Model decision boundary actor participant field is invalid".into());
        }
        if !nonblank(control.get_str("field")) {
            errors.push("Model decision boundary participant control field is invalid".into());
        }
        let values_ok = match control.get_str("player_values") {
            Some(Data::List(items)) if !items.is_empty() => {
                let texts: Option<Vec<&str>> =
                    items.iter().map(|item| text(Some(item)).filter(|t| !strip(t).is_empty())).collect();
                texts.is_some_and(|texts| {
                    let mut unique = texts.clone();
                    unique.sort_unstable();
                    unique.dedup();
                    unique.len() == texts.len()
                })
            }
            _ => false,
        };
        if !values_ok {
            errors.push("Model decision boundary player values are invalid".into());
        }
    } else {
        errors.push("Model decision boundary participant_control fields are invalid".into());
    }
    if !in_str_set(field("default_owner"), &["player", "gm"]) {
        errors.push("Model decision boundary default owner is invalid".into());
    }
    if let Some(out) = value.get_str("out_of_play") {
        let ok = matches!(out, Data::Dict(pairs) if keys_equal(pairs, &["field", "equals", "says"]))
            && text(out.get_str("field")).is_some_and(is_short_identifier)
            && !matches!(out.get_str("equals"), Some(Data::None | Data::List(_) | Data::Dict(_)));
        if !ok {
            errors.push("Model decision boundary out_of_play must be {field, equals, says}: a field of the character's state, the value it has once the character is out of play, and the words for it".into());
        }
        // The page shows them after the names and ends the sentence itself.
        let says = out.get_str("says");
        let words_ok = matches!(says, Some(Data::Dict(pairs)) if keys_equal(pairs, &["one", "several"]))
            && ["one", "several"].iter().all(|form| {
                text(says.and_then(|says| says.get_str(form))).is_some_and(|words| {
                    !words.is_empty()
                        && strip(words) == words
                        && words.chars().count() <= 80
                        && !words.chars().any(char::is_control)
                        && !words.ends_with(['.', '!', '?'])
                })
            });
        if !words_ok {
            errors.push("Model decision boundary out_of_play says must be {one, several}: what the page says after one name and after several, such as 'has died' and 'have died', each one line of at most 80 characters with no full stop at its end".into());
        }
    }
    errors.extend(validate_campaign_preparation(value.get_str("preparation")));
    errors.extend(validate_campaign_advancement(value.get_str("advancement")));
    let Data::Dict(pairs) = value else { unreachable!() };
    if contains(pairs, "isolated_participant") {
        let isolated = value.get_str("isolated_participant").expect("present");
        let fields = ["instructions", "observation_path", "actions_path", "public_observation"];
        let shape_ok = match isolated {
            Data::Dict(isolated_pairs) => {
                has_keys(isolated_pairs, &fields)
                    && keys_except(
                        isolated_pairs,
                        &[
                            "instructions",
                            "observation_path",
                            "actions_path",
                            "public_observation",
                            "persona_path",
                        ],
                    )
                    .is_empty()
            }
            _ => false,
        };
        if shape_ok {
            let Data::Dict(isolated_pairs) = isolated else { unreachable!() };
            let instructions_ok = text(isolated.get_str("instructions"))
                .is_some_and(|text| !strip(text).is_empty() && text.len() <= 8192);
            if !instructions_ok {
                errors.push("Isolated participant instructions are invalid".into());
            }
            for key in ["observation_path", "actions_path", "persona_path"] {
                if !contains(isolated_pairs, key) {
                    continue;
                }
                let path_ok = match isolated.get_str(key) {
                    Some(Data::List(parts)) => {
                        parts.len() <= 8
                            && parts.iter().all(|part| text(Some(part)).is_some_and(is_short_identifier))
                    }
                    _ => false,
                };
                if !path_ok {
                    errors.push("Isolated participant path is invalid".into());
                }
            }
            if is_state_reference(isolated.get_str("public_observation").expect("present")) != Some(true) {
                errors.push("Isolated participant public observation is invalid".into());
            }
        } else {
            errors.push("Isolated participant fields are invalid".into());
        }
    }
    Ok(errors)
}

pub(super) fn validate_model_decision_scope(value: &Data) -> Errors {
    if matches!(value, Data::None) {
        return Vec::new();
    }
    let fields = ["decision_owner", "active_side", "eligible_actors", "focused_actor", "actor_entities"];
    let shape_ok = match value {
        Data::Dict(pairs) => {
            has_keys(pairs, &fields)
                && keys_except(
                    pairs,
                    &[
                        "decision_owner",
                        "active_side",
                        "eligible_actors",
                        "focused_actor",
                        "actor_entities",
                        "preparation",
                    ],
                )
                .is_empty()
        }
        _ => false,
    };
    if !shape_ok {
        return vec!["'model_decision_scope' fields are invalid".into()];
    }
    let mut errors = Errors::new();
    let mut names = fields;
    names.sort_unstable();
    for name in names {
        match is_state_reference(value.get_str(name).expect("present")) {
            None => errors.push(format!("Model decision scope {name} must be a state reference")),
            Some(false) => errors.push(format!("Model decision scope {name} reference is invalid")),
            Some(true) => {}
        }
    }
    errors.extend(validate_campaign_preparation(value.get_str("preparation")));
    errors
}

/// Every pooled descriptor through the tool-parameter checks, a `TypeError` or `ValueError`
/// there becoming one "is invalid" message.
pub fn validate_parameter_declarations(data: &[(Data, Data)]) -> EngineResult<Errors> {
    let empty = Data::Dict(Vec::new());
    let pool = data
        .iter()
        .find(|(key, _)| matches!(key, Data::Str(k) if k == "parameter_declarations"))
        .map_or(&empty, |(_, value)| value);
    let Data::Dict(pool) = pool else {
        return Ok(vec!["parameter_declarations must be a mapping".into()]);
    };
    let mut errors = Errors::new();
    for (name, descriptor) in pool {
        match validate_tool_params(
            &format!("parameter_declarations.{}", to_str(name)),
            std::slice::from_ref(descriptor),
            None,
        ) {
            Ok(found) => errors.extend(found),
            Err(error) if matches!(error.kind, ErrorKind::TypeError | ErrorKind::ValueError) => {
                errors.push(format!("Parameter declaration '{}' is invalid", to_str(name)));
            }
            Err(error) => return Err(error),
        }
    }
    Ok(errors)
}

/// `checked_input` names the one input whose fields the engine checks itself, so its object may
/// leave `from_state` out.
fn validate_tool_params(
    tool_name: &str,
    params: &[Data],
    checked_input: Option<&str>,
) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    for (i, param) in params.iter().enumerate() {
        let Data::Dict(pairs) = param else {
            errors.push(format!("Tool '{tool_name}': parameter {i} must be a mapping"));
            continue;
        };
        let name_value = param.get_str("name").cloned().unwrap_or(Data::None);
        if !declared(&name_value) {
            errors.push(format!("Tool '{tool_name}': parameter {i} missing 'name'"));
        } else if !matches!(name_value, Data::Str(_)) {
            errors.push(format!("Tool '{tool_name}': parameter {i} name must be a string"));
        }
        let name = to_str(&name_value);
        let ptype = param.get_str("type").cloned().unwrap_or(Data::Str("string".into()));
        if !declared(&ptype) {
            errors.push(format!("Tool '{tool_name}': parameter '{name}' missing 'type'"));
        } else if !in_str_set(&ptype, VALID_PARAM_TYPES) {
            let mut valid = VALID_PARAM_TYPES.to_vec();
            valid.sort_unstable();
            errors.push(format!(
                "Tool '{tool_name}': parameter '{name}' has invalid type '{}'. Valid: {}",
                to_str(&ptype),
                valid.join(", ")
            ));
        }
        let ptype_is = |kind: &str| matches!(&ptype, Data::Str(t) if t == kind);
        if ptype_is("enum") && !contains(pairs, "enum_values") {
            errors.push(format!(
                "Tool '{tool_name}': parameter '{name}' is enum type but missing 'enum_values'"
            ));
        }
        if ptype_is("array") {
            match param.get_str("items") {
                Some(Data::Dict(items)) => errors.extend(validate_definition_schema(
                    items,
                    &format!("Tool '{tool_name}' parameter '{name}' items"),
                )?),
                _ => errors
                    .push(format!("Tool '{tool_name}': array parameter '{name}' requires an items schema")),
            }
        } else if contains(pairs, "items") {
            errors.push(format!("Tool '{tool_name}': parameter '{name}' items are only valid for array"));
        }
        let from_state = param.get_str("from_state").filter(|v| !matches!(v, Data::None));
        if ptype_is("object") && from_state.is_none() && checked_input != Some(name.as_str()) {
            errors.push(format!("Tool '{tool_name}': object parameter '{name}' requires from_state"));
        }
        if let Some(from_state) = from_state {
            let ok = text(Some(from_state)).is_some_and(|t| {
                !strip(t).is_empty() && (t.starts_with("state.") || t.starts_with("combat."))
            });
            if !ok {
                errors.push(format!(
                    "Tool '{tool_name}': parameter '{name}' from_state must name a package state.* or combat.* field"
                ));
            }
            if contains(pairs, "default") {
                errors.push(format!(
                    "Tool '{tool_name}': parameter '{name}' cannot define both from_state and default"
                ));
            }
        }
        let list_constraints = ["min_items", "max_items", "unique_items"];
        let list_type = in_str_set(&ptype, &["array", "entity_id_list"]);
        if !list_type && list_constraints.iter().any(|field| contains(pairs, field)) {
            errors.push(format!(
                "Tool '{tool_name}': list constraints on parameter '{name}' are only valid for entity_id_list or array parameters"
            ));
            continue;
        }
        if list_type {
            if ptype_is("entity_id_list")
                && !matches!(param.get_str("resolve"), Some(Data::Str(r)) if r == "entity_list")
            {
                errors.push(format!(
                    "Tool '{tool_name}': parameter '{name}' entity_id_list requires resolve: entity_list"
                ));
            }
            for field in ["min_items", "max_items"] {
                if !contains(pairs, field) {
                    continue;
                }
                if !matches!(param.get_str(field), Some(Data::Int(n)) if *n >= 0) {
                    errors.push(format!(
                        "Tool '{tool_name}': parameter '{name}' {field} must be an integer at least zero"
                    ));
                }
            }
            if contains(pairs, "unique_items")
                && !matches!(param.get_str("unique_items"), Some(Data::Bool(_)))
            {
                errors.push(format!("Tool '{tool_name}': parameter '{name}' unique_items must be a boolean"));
            }
            if let (Some(Data::Int(low)), Some(Data::Int(high))) =
                (param.get_str("min_items"), param.get_str("max_items"))
            {
                if low > high {
                    errors.push(format!(
                        "Tool '{tool_name}': parameter '{name}' min_items cannot exceed max_items"
                    ));
                }
            }
        }
    }
    Ok(errors)
}

fn validate_pre_conditions(tool_name: &str, pre_conditions: &[Data]) -> Errors {
    let mut errors = Errors::new();
    for (i, pre_condition) in pre_conditions.iter().enumerate() {
        if !matches!(pre_condition, Data::Dict(_)) {
            errors.push(format!("Tool '{tool_name}': pre_condition {i} must be a mapping"));
            continue;
        }
        let condition = pre_condition.get_str("condition").cloned().unwrap_or(Data::None);
        if !declared(&condition) {
            errors.push(format!("Tool '{tool_name}': pre_condition {i} missing 'condition'"));
        } else if let Data::Str(expression) = &condition {
            if let Some(error) = expression_error(expression) {
                errors.push(format!(
                    "Tool '{tool_name}': pre_condition {i} invalid expression '{expression}': {error}"
                ));
            }
        }
    }
    errors
}
