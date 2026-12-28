//! Effects and conditions: each effect of a tool or procedure, a request for a choice, and the
//! procedures.

use crate::error::EngineResult;
use crate::ruleset::data_ops::{
    contains, declared, get, has_keys, keys_equal, keys_except, repr, sorted, to_str,
};
use sylvia_base::yaml::Data;

use super::common::*;
use super::spatial::{validate_spatial_mutation_effect, validate_spatial_query_effect};

/// Each effect, recursively.
pub fn validate_effects(tool_name: &str, effects: &[Data]) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    for (i, effect) in effects.iter().enumerate() {
        let Data::Dict(_) = effect else {
            errors.push(format!("Tool '{tool_name}': effect {i} must be a mapping"));
            continue;
        };
        errors.extend(validate_single_effect(tool_name, effect, &format!("effect {i}"))?);
    }
    Ok(errors)
}

fn validate_single_effect(tool_name: &str, effect: &Data, path: &str) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    let Data::Dict(effect_pairs) = effect else { unreachable!("callers pass dicts") };
    let condition = effect.get_str("condition");
    let condition_text = text(condition);
    let mut handler_keys: Vec<String> = effect_pairs
        .iter()
        .filter(|(key, _)| is_effect_key(key))
        .filter_map(|(key, _)| text(Some(key)).map(str::to_owned))
        .collect();
    let flat_conditional = condition_text.is_some()
        && (contains(effect_pairs, "on_true") || contains(effect_pairs, "on_false"))
        && handler_keys.iter().all(|key| key == "condition");
    let body: Option<Data> = if flat_conditional {
        handler_keys = vec!["condition".into()];
        Some(Data::Dict(vec![
            (Data::Str("condition".into()), condition.cloned().expect("text condition")),
            (
                Data::Str("on_true".into()),
                effect.get_str("on_true").cloned().unwrap_or(Data::List(Vec::new())),
            ),
            (
                Data::Str("on_false".into()),
                effect.get_str("on_false").cloned().unwrap_or(Data::List(Vec::new())),
            ),
        ]))
    } else {
        if condition_text.is_some() {
            handler_keys.retain(|key| key != "condition");
        }
        (handler_keys.len() == 1).then(|| effect.get_str(&handler_keys[0]).cloned().expect("handler present"))
    };
    if handler_keys.len() != 1 {
        let mut found = handler_keys.clone();
        found.sort_unstable();
        let listed = repr(&Data::List(found.into_iter().map(Data::Str).collect()));
        errors.push(format!(
            "Tool '{tool_name}': {path} must contain exactly one effect handler; found {listed}"
        ));
        return Ok(errors);
    }
    let handler = handler_keys[0].as_str();
    if let Some(expression) = condition_text {
        if let Some(error) = expression_error(expression) {
            errors.push(format!("Tool '{tool_name}': {path} condition invalid expression: {error}"));
        }
    }
    if handler == "call" {
        if let Some(exports) = effect.get_str("export_context").filter(|v| !matches!(v, Data::None)) {
            if !matches!(exports, Data::Str(star) if star == "*") {
                match exports {
                    Data::Dict(export_pairs) => {
                        let private = |value: &Data| text(Some(value)).is_some_and(|t| t.starts_with('_'));
                        if export_pairs
                            .iter()
                            .any(|(destination, source)| !private(destination) || !private(source))
                        {
                            errors.push(format!(
                                "Tool '{tool_name}': {path} context exports require private variable names"
                            ));
                        }
                    }
                    _ => errors
                        .push(format!("Tool '{tool_name}': {path} context exports must be an object or '*'")),
                }
            }
        }
    }
    for branch in BRANCHES {
        if let Some(Data::List(nested)) = effect.get_str(branch).or(Some(&Data::List(Vec::new()))) {
            errors.extend(validate_effects(tool_name, nested)?);
        }
    }
    let body = body.expect("one handler");
    if matches!(handler, "shot_effect" | "play_effect" | "moment" | "feature" | "period")
        && !matches!(body, Data::Dict(_))
    {
        errors.push(format!("Tool '{tool_name}': {path} {handler} must be an object"));
    }
    if let Data::Dict(body_pairs) = &body {
        match handler {
            "for_each"
                if contains(body_pairs, "along_route")
                    && !matches!(body.get_str("along_route"), Some(Data::Bool(_))) =>
            {
                errors.push(format!("Tool '{tool_name}': {path} for_each along_route must be true or false"));
            }
            "request_choice" => {
                errors.extend(validate_request_choice_effect(tool_name, effect, &body, path)?)
            }
            "spatial_query" => errors.extend(validate_spatial_query_effect(tool_name, effect, &body, path)?),
            "spatial_mutation" => {
                errors.extend(validate_spatial_mutation_effect(tool_name, effect, &body, path)?)
            }
            "shot_effect" => {
                let required = [
                    "scene",
                    "snapshot",
                    "source_id",
                    "target_id",
                    "origin",
                    "destination",
                    "delay_ms",
                    "miss",
                    "contacts",
                ];
                let mut allowed = required.to_vec();
                allowed.extend(["style", "target_kind"]);
                if !keys_except(effect_pairs, &["shot_effect", "condition"]).is_empty()
                    || !has_keys(body_pairs, &required)
                    || !keys_except(body_pairs, &allowed).is_empty()
                    || !text(body.get_str("scene")).is_some_and(|scene| scene.starts_with("state."))
                {
                    errors.push(format!("Tool '{tool_name}': {path} invalid shot_effect declaration"));
                }
            }
            "play_effect"
                if !keys_except(effect_pairs, &["play_effect", "condition"]).is_empty()
                    || !valid_play_effect(&body) =>
            {
                errors.push(format!("Tool '{tool_name}': {path} invalid play_effect declaration"));
            }
            "moment"
                if !keys_except(effect_pairs, &["moment", "store_as", "condition"]).is_empty()
                    || !text(effect.get_str("store_as")).is_some_and(is_private_identifier)
                    || !valid_moment(&body) =>
            {
                errors.push(format!(
                    "Tool '{tool_name}': {path} invalid moment declaration: it takes name (the moment), holder (an \
                     input of the tool), gives (a mapping) and a private store_as"
                ));
            }
            "feature" if !valid_feature_step(&body) => {
                errors.push(format!(
                    "Tool '{tool_name}': {path} invalid feature step: it takes action (start, end or give_back), \
                     holder and feature, with from for start and end or uses for give_back"
                ));
            }
            "period" if !named_only(&body, &["name", "holder"], &[]) => {
                errors.push(format!(
                    "Tool '{tool_name}': {path} invalid period step: it takes name and holder"
                ));
            }
            _ => {}
        }
        for branch in BRANCHES {
            // The flat form's body holds the effect's own `on_true`/`on_false` lists, which the
            // recorded rules skip here by identity. `Data` has no identity, so a YAML alias between a
            // handler body and its effect is not skipped (`differences.md` row 24).
            if flat_conditional && matches!(branch, "on_true" | "on_false") && contains(effect_pairs, branch)
            {
                continue;
            }
            if let Some(Data::List(nested)) = body.get_str(branch).or(Some(&Data::List(Vec::new()))) {
                errors.extend(validate_effects(tool_name, nested)?);
            }
        }
    }
    Ok(errors)
}

fn validate_request_choice_effect(
    tool_name: &str,
    effect: &Data,
    body: &Data,
    path: &str,
) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    let Data::Dict(body_pairs) = body else { unreachable!() };
    let unknown = keys_except(body_pairs, &["choice_id", "prompt", "options", "decline"]);
    if !unknown.is_empty() {
        errors.push(format!(
            "Tool '{tool_name}': {path} request_choice contains unknown field '{}'",
            to_str(&sorted(&unknown)[0])
        ));
    }
    if !text(body.get_str("choice_id")).is_some_and(is_choice_identity) {
        errors.push(format!("Tool '{tool_name}': {path} choice_id is invalid"));
    }
    if !text(body.get_str("prompt")).is_some_and(|prompt| !prompt.is_empty() && prompt.len() <= 4096) {
        errors.push(format!("Tool '{tool_name}': {path} choice prompt is invalid"));
    }
    if !text(effect.get_str("store_as")).is_some_and(|store| store.starts_with('_')) {
        errors.push(format!("Tool '{tool_name}': {path} request_choice requires private store_as"));
    }
    let decline = body.get_str("decline");
    if decline.is_some() && !text(decline).is_some_and(is_choice_identity) {
        errors.push(format!("Tool '{tool_name}': {path} choice decline must name an option"));
    }
    let options = body.get_str("options");
    if text(options).is_some_and(is_private_identifier) {
        return Ok(errors);
    }
    let Some(Data::List(options)) =
        options.filter(|o| matches!(o, Data::List(items) if (2..=16).contains(&items.len())))
    else {
        errors.push(format!("Tool '{tool_name}': {path} choice options must contain 2 to 16 items"));
        return Ok(errors);
    };
    let mut option_ids: Vec<String> = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let shape_ok = matches!(option, Data::Dict(pairs) if keys_equal(pairs, &["id", "label"]));
        if !shape_ok {
            errors.push(format!("Tool '{tool_name}': {path} option {index} is invalid"));
            continue;
        }
        match text(option.get_str("id")) {
            Some(id) if is_choice_identity(id) && !option_ids.iter().any(|known| known == id) => {
                option_ids.push(id.to_owned())
            }
            _ => errors.push(format!("Tool '{tool_name}': {path} option {index} identity is invalid")),
        }
        if !text(option.get_str("label")).is_some_and(|label| !label.is_empty() && label.len() <= 1024) {
            errors.push(format!("Tool '{tool_name}': {path} option {index} label is invalid"));
        }
    }
    if let Some(decline) = text(decline).filter(|id| is_choice_identity(id)) {
        if !option_ids.iter().any(|id| id == decline) {
            errors.push(format!("Tool '{tool_name}': {path} choice decline '{decline}' is not an option"));
        }
    }
    Ok(errors)
}

// ── Dry runs ───────────────────────────────────────────────────────────────────

/// Each step of `effects` and of the steps inside them: its kind and what it says.
fn each_step<'a>(effects: &'a Data, visit: &mut dyn FnMut(EffectKind, &'a Data)) {
    let Data::List(steps) = effects else { return };
    for step in steps {
        let Data::Dict(pairs) = step else { continue };
        for branch in BRANCHES {
            if let Some(inner) = step.get_str(branch) {
                each_step(inner, visit);
            }
        }
        for (key, body) in pairs {
            let Some(kind) = text(Some(key)).and_then(EffectKind::parse) else { continue };
            visit(kind, body);
            for branch in BRANCHES {
                if let Some(inner) = get(body, branch) {
                    each_step(inner, visit);
                }
            }
        }
    }
}

/// The tool a `call` step names, when it is written out.
fn called(body: &Data) -> Option<&str> {
    text(Some(body)).or_else(|| text(get(body, "call").or_else(|| get(body, "name"))))
}

/// The first step that does more than look among those `tool` runs whatever happens, and the tool that
/// has it.
fn always_does<'a>(
    tool: &'a str,
    tools: &'a [(Data, Data)],
    seen: &mut Vec<&'a str>,
) -> Option<(&'a str, EffectKind)> {
    if seen.contains(&tool) {
        return None;
    }
    seen.push(tool);
    let (_, definition) = tools.iter().find(|(name, _)| text(Some(name)) == Some(tool))?;
    let Some(Data::List(steps)) = get(definition, "effects") else { return None };
    for step in steps {
        let Data::Dict(pairs) = step else { continue };
        if get(step, "condition").is_some() {
            continue;
        }
        for (key, body) in pairs {
            match text(Some(key)).and_then(EffectKind::parse) {
                Some(EffectKind::Call) => {
                    if let Some(found) = called(body).and_then(|name| always_does(name, tools, seen)) {
                        return Some(found);
                    }
                }
                Some(kind) if !kind.only_looks() => return Some((tool, kind)),
                _ => {}
            }
        }
    }
    None
}

/// The `do` steps of each `dry_run` in `effects` that do more than look. One that a called tool only
/// sometimes runs is refused as it runs.
pub(super) fn validate_dry_runs(owner: &str, effects: &Data, tools: &[(Data, Data)]) -> Errors {
    let mut errors = Errors::new();
    each_step(effects, &mut |kind, body| {
        let Some(tried) = get(body, "do").filter(|_| kind == EffectKind::DryRun) else { return };
        each_step(tried, &mut |kind, body| {
            if !kind.only_looks() {
                errors.push(format!(
                    "{owner}: a dry run can't run '{}'. Its 'do' steps may only look; do it after the dry run",
                    kind.name()
                ));
            } else if kind == EffectKind::Call {
                if let Some((tool, found)) =
                    called(body).and_then(|name| always_does(name, tools, &mut Vec::new()))
                {
                    errors.push(format!(
                        "{owner}: a dry run can't call '{}', because '{tool}' always runs '{}'. Its 'do' \
                         steps may only look; call it after the dry run",
                        called(body).unwrap_or_default(),
                        found.name()
                    ));
                }
            }
        });
    });
    errors
}

// ── Procedures ─────────────────────────────────────────────────────────────────

pub(super) fn validate_procedures(
    procedures: &[(Data, Data)],
    all_tool_names: &[Data],
) -> EngineResult<Vec<RulesetProblem>> {
    let mut problems = Vec::new();
    for (proc_name, proc_def) in procedures {
        let path = format!("$.procedures.{}", to_str(proc_name));
        problems.extend(at(path, validate_procedure(proc_name, proc_def, all_tool_names)?));
    }
    Ok(problems)
}

/// One procedure's problems.
fn validate_procedure(proc_name: &Data, proc_def: &Data, all_tool_names: &[Data]) -> EngineResult<Errors> {
    let mut errors = Errors::new();
    let triggers: Vec<Data> = VALID_TRIGGERS.iter().map(|name| Data::Str((*name).to_owned())).collect();
    {
        let name = to_str(proc_name);
        let Data::Dict(_) = proc_def else {
            errors.push(format!("Procedure '{name}': must be a mapping"));
            return Ok(errors);
        };
        let trigger = proc_def.get_str("trigger").cloned().unwrap_or(Data::None);
        if !declared(&trigger) {
            errors.push(format!("Procedure '{name}': missing 'trigger'"));
        } else if !text(Some(&trigger)).is_some_and(is_trigger_name) {
            let target = Data::Str(to_str(&trigger));
            let hint =
                suggest(&target, &triggers)?.map_or(String::new(), |near| format!(" Did you mean '{near}'?"));
            errors.push(format!(
                "Procedure '{name}': unknown trigger '{}'.{hint} Triggers must use neutral on_* snake_case identity.",
                to_str(&trigger)
            ));
        }
        if let Some(Data::Str(condition)) = proc_def.get_str("condition") {
            if let Some(error) = expression_error(condition) {
                errors
                    .push(format!("Procedure '{name}': invalid condition expression '{condition}': {error}"));
            }
        }
        if let Some(Data::List(steps)) = proc_def.get_str("steps").or(Some(&Data::List(Vec::new()))) {
            for (index, step) in steps.iter().enumerate() {
                if !matches!(step, Data::Dict(_)) {
                    continue;
                }
                let mut found = Vec::new();
                iter_effects(&Data::List(vec![step.clone()]), &mut found);
                let spatial = found.iter().any(|effect| {
                    [
                        "spatial_query",
                        "spatial_mutation",
                        "shot_effect",
                        "play_effect",
                        "moment",
                        "feature",
                        "period",
                    ]
                    .iter()
                    .any(|key| effect.get_str(key).is_some())
                });
                if spatial {
                    errors.extend(validate_single_effect(
                        &format!("procedure {name}"),
                        step,
                        &format!("step {index}"),
                    )?);
                }
                if let Some(call @ Data::Str(call_name)) = step.get_str("call") {
                    if declared(call)
                        && !all_tool_names.iter().any(|known| sylvia_base::yaml::data_key_eq(known, call))
                    {
                        let hint = suggest(call, all_tool_names)?
                            .map_or(String::new(), |near| format!(" Did you mean '{near}'?"));
                        errors.push(format!("Procedure '{name}': calls undefined tool '{call_name}'.{hint}"));
                    }
                }
            }
        }
    }
    Ok(errors)
}

/// A `moment` body: the moment's name, the input that holds the features, and what it gives them.
/// Whether they exist is the Ruleset check's.
fn valid_moment(body: &Data) -> bool {
    let Data::Dict(pairs) = body else { return false };
    let named =
        |key: &str| text(body.get_str(key)).is_some_and(|name| !name.is_empty() && !name.contains('{'));
    keys_except(pairs, &["name", "holder", "gives"]).is_empty()
        && named("name")
        && named("holder")
        && matches!(body.get_str("gives"), None | Some(Data::Dict(_)))
}

/// Whether a body holds text at each of `needed` and no key besides those and `optional`.
fn named_only(body: &Data, needed: &[&str], optional: &[&str]) -> bool {
    let Data::Dict(pairs) = body else { return false };
    needed.iter().all(|key| text(body.get_str(key)).is_some_and(|name| !name.is_empty()))
        && keys_except(pairs, &[needed, optional].concat()).is_empty()
}

/// A `feature` body. Whether the feature exists is the Ruleset check's.
fn valid_feature_step(body: &Data) -> bool {
    let needed = ["action", "holder", "feature"];
    match text(body.get_str("action")) {
        Some("start" | "end") => named_only(body, &needed, &["from"]),
        Some("give_back") => named_only(body, &needed, &["uses"]),
        _ => false,
    }
}

/// A `play_effect` body: its scene and snapshot, a recipe, optional anchors, and at most eight
/// params that each name a published field. A path holds what a shot's projection reads.
fn valid_play_effect(body: &Data) -> bool {
    let Data::Dict(pairs) = body else { return false };
    let allowed =
        ["scene", "snapshot", "recipe", "source", "targets", "point", "area", "path", "params", "delay_ms"];
    let identifier = |value: &Data| {
        text(Some(value)).is_some_and(|name| {
            (1..=32).contains(&name.len())
                && name.bytes().next().is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
                && name.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
        })
    };
    let params = match body.get_str("params") {
        None => true,
        Some(Data::Dict(params)) => {
            params.len() <= 8 && params.iter().all(|(name, field)| identifier(name) && identifier(field))
        }
        Some(_) => false,
    };
    let path = match body.get_str("path") {
        None => true,
        Some(path @ Data::Dict(path_pairs)) => {
            has_keys(path_pairs, &["origin", "target", "destination", "contacts", "miss"])
                && keys_except(
                    path_pairs,
                    &["origin", "target", "target_kind", "destination", "contacts", "miss"],
                )
                .is_empty()
                && matches!(path.get_str("target_kind"), None | Some(Data::Str(_)))
        }
        Some(_) => false,
    };
    has_keys(pairs, &["scene", "snapshot", "recipe"])
        && keys_except(pairs, &allowed).is_empty()
        && text(body.get_str("scene")).is_some_and(|scene| scene.starts_with("state."))
        && text(body.get_str("recipe")).is_some_and(|recipe| !recipe.is_empty())
        && params
        && path
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The errors of one step written as YAML.
    fn errors(step: &str) -> Vec<String> {
        let step =
            sylvia_base::yaml::safe_load(step).expect("YAML").to_data().expect("data").expect("a step");
        validate_single_effect("ring_bell", &step, "effects[0]").expect("the step is read")
    }

    #[test]
    fn a_step_about_features_names_what_it_needs() {
        assert_eq!(errors("{moment: {name: rung, holder: ringer}, store_as: _heard}"), Vec::<String>::new());
        assert_eq!(
            errors("{moment: {name: rung, holder: ringer, gives: {loud: 'true'}}, store_as: _heard, condition: loud}"),
            Vec::<String>::new()
        );
        for right in [
            "{feature: {action: start, holder: ringer, feature: peal, from: helper}}",
            "{feature: {action: end, holder: ringer, feature: peal}}",
            "{feature: {action: give_back, holder: ringer, feature: peal, uses: 2}}",
            "{period: {name: night, holder: ringer}}",
        ] {
            assert_eq!(errors(right), Vec::<String>::new(), "{right}");
        }
        for wrong in [
            "{feature: {action: stop, holder: ringer, feature: peal}}",
            "{feature: {action: end, feature: peal}}",
            "{feature: {action: end, holder: ringer, feature: peal, uses: 2}}",
            "{feature: peal}",
            "{period: {name: night}}",
            "{period: night}",
        ] {
            assert!(!errors(wrong).is_empty(), "{wrong}");
        }
        for wrong in [
            "{moment: {name: rung, holder: ringer}}",
            "{moment: {name: rung, holder: ringer}, store_as: heard}",
            "{moment: {name: rung}, store_as: _heard}",
            "{moment: {holder: ringer}, store_as: _heard}",
            "{moment: {name: rung, holder: '{ringer}'}, store_as: _heard}",
            "{moment: {name: rung, holder: ringer, gives: loud}, store_as: _heard}",
            "{moment: {name: rung, holder: ringer, given: {}}, store_as: _heard}",
        ] {
            let found = errors(wrong);
            assert!(
                found.iter().any(|error| error.contains("invalid moment declaration")),
                "{wrong}: {found:?}"
            );
        }
    }
}
