//! The effect dispatcher and the handlers for state and context writes, requirements,
//! branches, logs, narration, the public result, entities, participants, nested calls and
//! spatial effects.

use super::context::{Combat, ExecutionContext, NestedMode};
use super::error::{float_to_int, ExecError};
use super::handlers;
use super::template::{resolve_params, resolve_template, resolve_wording};
use super::time;
use super::tool::{execute_tool, ToolHost};
use crate::expr::eval::Limit;
use crate::expr::value::{Dict, Value};
use crate::expr::{EvalError, ExecutionBudget};
use crate::ruleset::authoring_shape::UNSET_NAMES;
use crate::ruleset::schema_validator::EffectKind;

/// Whether a deterministic preflight may run the effect.
fn runs_in_preflight(kind: EffectKind) -> bool {
    use EffectKind as E;
    matches!(
        kind,
        E::Set
            | E::Require
            | E::Call
            | E::Condition
            | E::ForEach
            | E::Sort
            | E::ListPush
            | E::ListPop
            | E::TableLookup
            | E::SpatialQuery
    )
}

/// Runs each effect in turn.
pub fn execute_effects(
    effects: &Value,
    ctx: &mut ExecutionContext<'_>,
    host: &dyn ToolHost,
) -> Result<(), ExecError> {
    for effect in iterate(effects)? {
        execute_effect(&effect, ctx, host)?;
    }
    Ok(())
}

/// The items of a body list value, as iteration yields them.
pub(crate) fn iterate(value: &Value) -> Result<Vec<Value>, ExecError> {
    match value {
        Value::List(items) | Value::Tuple(items) => Ok((**items).clone()),
        Value::Dict(map) => Ok(map.keys().map(|key| Value::str(key.as_str())).collect()),
        Value::Str(text) => Ok(text.chars().map(|c| Value::str(c.to_string())).collect()),
        other => Err(ExecError::type_error(format!("'{}' object is not iterable", other.type_name()))),
    }
}

fn get<'v>(map: &'v Dict, key: &str) -> Option<&'v Value> {
    map.get(key)
}

/// Runs one effect. An action that looked for a route and has gone past a limit, before an effect or
/// inside one, is refused in plain words.
pub(crate) fn execute_effect(
    effect: &Value,
    ctx: &mut ExecutionContext<'_>,
    host: &dyn ToolHost,
) -> Result<(), ExecError> {
    let result = run_effect(effect, ctx, host);
    if ctx.budget.ran_out.get() && ctx.budget.route.is_sought() {
        return Err(ExecError::no_way());
    }
    result
}

fn run_effect(effect: &Value, ctx: &mut ExecutionContext<'_>, host: &dyn ToolHost) -> Result<(), ExecError> {
    ctx.budget.consume_operation().map_err(|error| ExecError::effect("budget", error.message))?;
    let Value::Dict(effect_map) = effect else {
        return Err(ExecError::Python {
            class: "AttributeError",
            message: format!("'{}' object has no attribute 'get'", effect.type_name()),
        });
    };
    let condition_value = get(effect_map, "condition").cloned().unwrap_or(Value::None);
    let mut handler_keys: Vec<EffectKind> =
        effect_map.keys().filter_map(|key| EffectKind::parse(key)).collect();
    let flat_conditional = matches!(condition_value, Value::Str(_))
        && (effect_map.contains_key("on_true") || effect_map.contains_key("on_false"))
        && handler_keys.iter().all(|key| *key == EffectKind::Condition);
    let empty = || Value::list(Vec::new());
    let (effect_type, body) = if flat_conditional {
        let mut body = Dict::new();
        body.insert("condition".into(), condition_value.clone());
        body.insert("on_true".into(), get(effect_map, "on_true").cloned().unwrap_or_else(empty));
        body.insert("on_false".into(), get(effect_map, "on_false").cloned().unwrap_or_else(empty));
        (EffectKind::Condition, Value::dict(body))
    } else {
        if matches!(condition_value, Value::Str(_)) {
            handler_keys.retain(|key| *key != EffectKind::Condition);
        }
        if handler_keys.len() != 1 {
            return Err(ExecError::effect(
                "unknown",
                "Effect declaration must contain exactly one recognized handler",
            ));
        }
        (handler_keys[0], effect_map[handler_keys[0].name()].clone())
    };
    let name = effect_type.name();
    if effect_type != EffectKind::Condition && condition_value.truthy() {
        let expression = condition_value.to_str();
        match ctx.with_eval(|eval| crate::expr::evaluate_condition(&expression, eval)) {
            Ok(true) => {}
            Ok(false) => return Ok(()),
            Err(EvalError::Expression(error)) => return Err(ExecError::effect(name, error.message)),
            Err(error) => return Err(ExecError::from(error).in_effect(name)),
        }
    }
    if ctx.budget.preflight_only && !runs_in_preflight(effect_type) {
        return Err(ExecError::effect(name, "This effect is unavailable during a deterministic preflight"));
    }
    let failed_before = ctx.budget.failed_values.borrow().len();
    use EffectKind as E;
    let result = match effect_type {
        E::Set => handle_set(&body, ctx),
        E::Increment => handle_modify_field(&body, ctx, 1),
        E::Decrement => handle_modify_field(&body, ctx, -1),
        E::Require => handle_require(&body, ctx),
        E::Condition => handle_conditional(&body, ctx, host),
        E::Log => handle_log(&body, ctx),
        E::Narrate => handle_narrate(&body, effect_map, ctx),
        E::Publish => handle_publish(&body, ctx),
        E::CreateEntity => handle_create_entity(&body, ctx),
        E::SetParticipant => handle_set_participant(&body, ctx),
        E::Call => handle_nested_call(&body, effect_map, ctx, host),
        E::Dice => handlers::handle_dice(&body, effect_map, ctx),
        E::SaveThrow => handlers::handle_save_throw(&body, effect_map, ctx),
        E::ApplyDamage => handlers::handle_apply_damage(&body, ctx),
        E::Heal => handlers::handle_heal(&body, ctx),
        E::ApplyCondition => handlers::handle_condition_change(&body, ctx, true),
        E::RemoveCondition => handlers::handle_condition_change(&body, ctx, false),
        E::ApplyAbilityDamage => handlers::handle_apply_ability_damage(&body, ctx),
        E::CountSuccesses => handlers::handle_count_successes(&body, effect_map, ctx),
        E::Reroll => handlers::handle_reroll(&body, effect_map, ctx, host),
        E::HungerDice => handlers::handle_hunger_dice(&body, effect_map, ctx),
        E::TableLookup => handlers::handle_table_lookup(&body, effect_map, ctx),
        E::RandomTable => handlers::handle_random_table(&body, effect_map, ctx),
        E::ForEach => handlers::handle_for_each(&body, ctx, host),
        E::Sort => handlers::handle_sort(&body, ctx),
        E::ListPush => handlers::handle_list_push(&body, effect_map, ctx),
        E::ListPop => handlers::handle_list_pop(&body, effect_map, ctx),
        E::Shuffle => handlers::handle_shuffle(&body, effect_map, ctx),
        E::RequestChoice => handlers::handle_request_choice(&body, effect_map, ctx),
        E::Trigger => time::handle_trigger(&body, effect_map, ctx, host),
        E::SetFlag => time::handle_set_flag(&body, effect_map, ctx),
        E::AdvanceTime => time::handle_advance_time(&body, ctx),
        E::Initiative => time::handle_initiative(&body, effect_map, ctx),
        E::AdvanceInitiative => time::handle_advance_initiative(&body, effect_map, ctx),
        E::TransitionScene => time::handle_transition_scene(&body, ctx),
        E::Defer => time::handle_defer(&body, effect_map, ctx),
        E::RegisterInitiativeTrigger => time::handle_register_initiative_trigger(&body, ctx),
        E::ClockCreate => time::handle_clock_create(&body, ctx),
        E::ClockTick => time::handle_clock_tick(&body, ctx),
        E::SpatialQuery => handle_spatial_query(&body, effect_map, ctx),
        E::SpatialMutation => handle_spatial_mutation(&body, effect_map, ctx),
        E::ShotEffect => handle_shot_effect(&body, ctx),
        E::PlayEffect => handle_play_effect(&body, ctx),
        E::Aoe => super::aoe::handle_aoe(&body, effect_map, ctx, host),
    };
    if writes_own_name(effect_type, &body) {
        ctx.budget.failed_values.borrow_mut()[failed_before..]
            .iter_mut()
            .for_each(|failed| failed.felt = false);
    }
    result.map_err(|error| error.in_effect(name))
}

/// Whether all a step writes is one of the action's own `_` names.
fn writes_own_name(kind: EffectKind, body: &Value) -> bool {
    use EffectKind as E;
    let target = match kind {
        E::Set => "field",
        E::ListPush | E::ListPop | E::Shuffle => "list",
        _ => return false,
    };
    let Value::Dict(map) = body else { return false };
    matches!(map.get(target), Some(Value::Str(name)) if name.starts_with('_'))
}

// ── Value resolution ──────────────────────────────────────────────────────────────────────

/// Mappings and lists recursively, `"true"`/`"false"`/`"null"`, other text evaluated, and typed
/// YAML literals as they are. Text that isn't a formula ([`ExecutionContext::is_plain_text`])
/// is its own text. A formula that fails, or that names something never set, is `None` and is recorded.
pub fn resolve_value(expr: &Value, ctx: &ExecutionContext<'_>) -> Result<Value, ExecError> {
    resolve_saying(expr, ctx, false)
}

/// [`resolve_value`]; with `may_be_unset`, a name that was never set is empty on purpose.
fn resolve_saying(expr: &Value, ctx: &ExecutionContext<'_>, may_be_unset: bool) -> Result<Value, ExecError> {
    match expr {
        Value::Dict(map) => {
            let mut out = Dict::new();
            for (key, item) in map.iter() {
                out.insert(key.clone(), resolve_saying(item, ctx, may_be_unset)?);
            }
            Ok(Value::dict(out))
        }
        Value::List(items) => {
            let items = items.iter().map(|item| resolve_saying(item, ctx, may_be_unset));
            Ok(Value::list(items.collect::<Result<_, _>>()?))
        }
        Value::Str(text) => {
            match &**text {
                "true" => return Ok(Value::Bool(true)),
                "false" => return Ok(Value::Bool(false)),
                "null" => return Ok(Value::None),
                _ => {}
            }
            // Text that is no expression is text too.
            let Ok(node) = crate::expr::eval::parsed(text) else { return Ok(expr.clone()) };
            if ctx.is_plain_text(text, &node) {
                return Ok(expr.clone());
            }
            match ctx.with_eval(|eval| crate::expr::evaluate(&node, eval)) {
                Err(EvalError::Expression(error)) => {
                    ctx.record_failed_value(text, error.message);
                    Ok(ctx.stands_as(text))
                }
                Err(error) => Err(error.into()),
                Ok(value) => {
                    // A formula may give null; a name by itself that was never set is a mistake.
                    if let (false, Value::None, Some(name)) = (may_be_unset, &value, ctx.unset_name(&node)) {
                        ctx.record_failed_value(text, format!("'{name}' was never set"));
                    }
                    Ok(value)
                }
            }
        }
        other => Ok(super::context::deep_copy(other)),
    }
}

/// A resolved amount truncated to an integer.
pub(crate) fn to_int(value: &Value) -> Result<i64, ExecError> {
    match value {
        Value::Int(number) => Ok(*number),
        Value::Bool(flag) => Ok(i64::from(*flag)),
        Value::Float(number) => float_to_int(*number),
        Value::Str(text) => sylvia_base::text::parse_int(text)
            .map_err(|error| ExecError::value_error(error.refusal().message)),
        other => Err(ExecError::type_error(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            other.type_name()
        ))),
    }
}

pub(crate) fn resolve_int(expr: &Value, ctx: &ExecutionContext<'_>) -> Result<i64, ExecError> {
    match expr {
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => to_int(expr),
        other => {
            let text = other.to_str();
            match ctx.with_eval(|eval| crate::expr::evaluate_expression(&text, eval))? {
                Value::None => {
                    ctx.record_failed_value(&text, "the amount has no value, so it counts as 0");
                    Ok(0)
                }
                value => to_int(&value),
            }
        }
    }
}

pub(crate) fn resolve_entity_ref(reference: &str, ctx: &ExecutionContext<'_>) -> Option<String> {
    let clean = reference.trim_matches(|c| c == '{' || c == '}');
    if let Some(param) = ctx.params.get(clean) {
        match param {
            Value::Str(id) => return Some(id.to_string()),
            Value::Dict(map) if map.contains_key("id") => {
                return match &map["id"] {
                    Value::Str(id) => Some(id.to_string()),
                    _ => None,
                };
            }
            _ => {}
        }
    }
    if ctx.entities.contains_key(clean) {
        return Some(clean.to_owned());
    }
    if let Some(Value::Str(id)) = ctx.params.get(reference) {
        return Some(id.to_string());
    }
    Some(reference.to_owned())
}

pub(crate) fn refresh_entity_snapshots(ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let Some(bridge) = ctx.state_bridge.as_deref() else {
        return Ok(());
    };
    let ids: Vec<String> = ctx.entities.keys().cloned().collect();
    for id in ids {
        if !bridge.entity_exists(&id) {
            continue;
        }
        let snapshot = bridge.get_entity(&id)?;
        ctx.budget.given(&id);
        ctx.entities.insert(id.clone(), snapshot.clone());
        let names: Vec<String> = ctx
            .params
            .iter()
            .filter(|(name, value)| {
                ctx.extras.entity_parameter_names.contains(*name)
                    && matches!(value, Value::Str(v) if **v == *id)
                    && ctx.vars.contains_key(*name)
            })
            .map(|(name, _)| name.clone())
            .collect();
        for name in names {
            ctx.budget.given(&name);
            ctx.vars.insert(name, snapshot.clone());
        }
    }
    refresh_participant_snapshots(ctx)
}

fn refresh_participant_snapshots(ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let Some(bridge) = ctx.state_bridge.as_deref() else {
        return Ok(());
    };
    let names: Vec<String> = ctx.extras.participant_parameter_names.iter().cloned().collect();
    for name in names {
        let id = match ctx.params.get(&name) {
            None | Some(Value::None) => continue,
            Some(Value::Str(id)) => id.to_string(),
            Some(other) => {
                return Err(ExecError::type_error(format!("unhashable type: '{}'", other.type_name())))
            }
        };
        let snapshot = bridge.get_participant(&id)?;
        ctx.budget.given(&name);
        ctx.vars.insert(name, snapshot.clone());
        if !bridge.entity_exists(&id) {
            ctx.entities.insert(id, snapshot);
        }
    }
    Ok(())
}

// ── Handlers ──────────────────────────────────────────────────────────────────────────────

fn body_dict<'v>(body: &'v Value, effect_type: &str, message: &str) -> Result<&'v Dict, ExecError> {
    match body {
        Value::Dict(map) => Ok(map),
        _ => Err(ExecError::effect(effect_type, message)),
    }
}

fn field_text(map: &Dict, ctx: &ExecutionContext<'_>) -> String {
    let field = map.get("field").map_or_else(String::new, Value::to_str);
    resolve_template(&field, ctx)
}

/// The value a step keeps in the action's own `name`, and the parts of it that couldn't be worked out.
fn resolve_kept(
    expr: &Value,
    ctx: &ExecutionContext<'_>,
    may_be_unset: bool,
    name: &str,
    empty: &mut Vec<String>,
) -> Result<Value, ExecError> {
    if let Value::Dict(map) = expr {
        let mut out = Dict::new();
        for (key, item) in map.iter() {
            let value = resolve_kept(item, ctx, may_be_unset, &format!("{name}.{key}"), empty)?;
            out.insert(key.clone(), value);
        }
        return Ok(Value::dict(out));
    }
    let failures = ctx.budget.failures.get();
    let value = resolve_saying(expr, ctx, may_be_unset)?;
    if ctx.budget.puts_off(failures) {
        empty.push(name.to_owned());
    }
    Ok(value)
}

/// A context variable (`_name`), an entity field, or a combat field.
fn handle_set(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let map = body_dict(body, "set", "set effect body must be a dict")?;
    let field = field_text(map, ctx);
    if field.is_empty() {
        return Ok(());
    }
    let source = map.get("value").cloned().unwrap_or(Value::None);
    let may_be_unset = map.contains_key(UNSET_NAMES);
    if field.starts_with('_') {
        let mut empty = Vec::new();
        let value = resolve_kept(&source, ctx, may_be_unset, &field, &mut empty)?;
        protect_spatial_aggregate(&field, &source, &value, ctx);
        ctx.give(field, value);
        ctx.mark_empty(empty);
        return Ok(());
    }
    let value = resolve_saying(&source, ctx, may_be_unset)?;
    assign_field(ctx, &field, value)
}

/// `set`'s write of a saved field: an entity's field (`actor_state.items`), or else a combat field.
pub(crate) fn assign_field(
    ctx: &mut ExecutionContext<'_>,
    field: &str,
    value: Value,
) -> Result<(), ExecError> {
    let (head, path) = field.split_once('.').unwrap_or((field, ""));
    let entity_id = resolve_entity_ref(head, ctx);
    let exists = entity_id
        .as_deref()
        .is_some_and(|id| ctx.state_bridge.as_deref().is_some_and(|b| b.entity_exists(id)));
    if exists {
        let bridge = ctx.state_bridge.as_deref_mut().expect("checked above");
        bridge.write_field(entity_id.as_deref().unwrap(), path, value)?;
        refresh_entity_snapshots(ctx)
    } else {
        ctx.set_combat(path, value);
        Ok(())
    }
}

/// Increment and decrement.
fn handle_modify_field(
    body: &Value,
    ctx: &mut ExecutionContext<'_>,
    multiplier: i64,
) -> Result<(), ExecError> {
    let map = body_dict(body, "modify_field", "body must be a dict")?;
    let field = field_text(map, ctx);
    let amount = resolve_int(map.get("amount").unwrap_or(&Value::Int(1)), ctx)?;
    let amount = amount
        .checked_mul(multiplier)
        .ok_or_else(|| ExecError::value_error(sylvia_base::text::INT_RANGE_MESSAGE))?;
    if field.is_empty() {
        return Ok(());
    }
    let (head, path) = field.split_once('.').map_or((field.as_str(), ""), |(a, b)| (a, b));
    let entity_id = resolve_entity_ref(head, ctx);
    let exists = entity_id
        .as_deref()
        .is_some_and(|id| ctx.state_bridge.as_deref().is_some_and(|b| b.entity_exists(id)));
    if exists {
        let bridge = ctx.state_bridge.as_deref_mut().expect("checked above");
        bridge.modify_field(entity_id.as_deref().unwrap(), path, amount)?;
        refresh_entity_snapshots(ctx)?;
    }
    Ok(())
}

/// Refuses the mechanic when the condition is false. The error is a template, so a refusal can
/// name the values that decided it.
fn handle_require(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let condition = match body {
        Value::Dict(map) => match map.get("condition") {
            Some(Value::Str(text)) => text.to_string(),
            _ => return Err(ExecError::effect("require", "A condition is required")),
        },
        _ => return Err(ExecError::effect("require", "A condition is required")),
    };
    if !ctx.with_eval(|eval| crate::expr::evaluate_condition(&condition, eval))? {
        let Value::Dict(map) = body else { unreachable!() };
        let message = map
            .get("error")
            .map_or_else(|| "Requirement not met".to_owned(), |error| resolve_wording(&error.to_str(), ctx));
        return Err(ExecError::precondition(condition, message));
    }
    Ok(())
}

/// Runs `on_true` or `on_false`.
fn handle_conditional(
    body: &Value,
    ctx: &mut ExecutionContext<'_>,
    host: &dyn ToolHost,
) -> Result<(), ExecError> {
    let map = body_dict(body, "condition", "body must be a dict")?;
    let expression = map.get("condition").map_or_else(|| "true".to_owned(), Value::to_str);
    let passed = match ctx.with_eval(|eval| crate::expr::evaluate_condition(&expression, eval)) {
        Ok(passed) => passed,
        Err(EvalError::Expression(error)) => return Err(ExecError::effect("condition", error.message)),
        Err(error) => return Err(error.into()),
    };
    let branch = if passed { "on_true" } else { "on_false" };
    let effects = map.get(branch).cloned().unwrap_or_else(|| Value::list(Vec::new()));
    for effect in iterate(&effects)? {
        execute_effect(&effect, ctx, host)?;
    }
    Ok(())
}

/// Appends to a context list variable in place, creating it when absent: every alias of
/// that list sees the new item.
pub(crate) fn append_var(ctx: &mut ExecutionContext<'_>, name: &str, item: Value) -> Result<(), ExecError> {
    let slot = ctx.vars.entry(name.to_owned()).or_insert_with(|| Value::list(Vec::new()));
    match slot.clone() {
        Value::List(items) => {
            let mut grown = (*items).clone();
            grown.push(item);
            ctx.replace_list(&items, grown);
            Ok(())
        }
        other => Err(ExecError::Python {
            class: "AttributeError",
            message: format!("'{}' object has no attribute 'append'", other.type_name()),
        }),
    }
}

/// Records a log entry.
fn handle_log(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let Value::Dict(map) = body else {
        return Ok(());
    };
    let message = map.get("message").map_or_else(String::new, Value::to_str);
    let level = map.get("level").cloned().unwrap_or_else(|| Value::str("combat"));
    let resolved = resolve_wording(&message, ctx);
    let mut entry = Dict::new();
    entry.insert("message".into(), Value::str(resolved));
    entry.insert("level".into(), level);
    append_var(ctx, "_logs", Value::dict(entry))
}

/// Where a tool's narrative directives are kept while it runs.
pub(super) const NARRATIVE_DIRECTIVES: &str = "_narrative_directives";

/// Emits a narrative directive.
fn handle_narrate(body: &Value, effect: &Dict, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let (text, style, priority) = match body {
        Value::Str(_) => (
            body.clone(),
            effect.get("style").cloned().unwrap_or_else(|| Value::str("combat")),
            effect.get("priority").cloned().unwrap_or_else(|| Value::str("normal")),
        ),
        Value::Dict(map) => (
            map.get("text").or_else(|| map.get("narrate")).cloned().unwrap_or_else(|| Value::str("")),
            map.get("style").cloned().unwrap_or_else(|| Value::str("combat")),
            map.get("priority").cloned().unwrap_or_else(|| Value::str("normal")),
        ),
        _ => return Err(ExecError::effect("narrate", "Invalid narrate format")),
    };
    let text = resolve_wording(&text.to_str(), ctx);
    let tool = if ctx.current_tool.is_empty() { "unknown".to_owned() } else { ctx.current_tool.clone() };
    let mut directive = Dict::new();
    directive.insert("text".into(), Value::str(text));
    directive.insert("style".into(), Value::str(style.to_str()));
    directive.insert("priority".into(), Value::str(priority.to_str()));
    directive.insert("source".into(), Value::str(format!("tool:{tool}")));
    append_var(ctx, NARRATIVE_DIRECTIVES, Value::dict(directive))
}

/// The public result fields.
fn handle_publish(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let fields = match body {
        Value::Dict(map) if map.len() == 1 => match map.get("fields") {
            Some(fields @ Value::Dict(_)) => fields,
            _ => return Err(ExecError::effect("publish", "Published fields must be an object")),
        },
        _ => return Err(ExecError::effect("publish", "Published fields must be an object")),
    };
    if matches!(fields, Value::Dict(map) if map.len() > 32) {
        return Err(ExecError::effect("publish", "Too many published fields"));
    }
    ctx.extras.published_result = Some(resolve_value(fields, ctx)?);
    Ok(())
}

fn handle_create_entity(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let map = match (body, ctx.state_bridge.is_some()) {
        (Value::Dict(map), true) => map,
        _ => return Err(ExecError::effect("create_entity", "Entity creation is unavailable")),
    };
    let id = resolve_value(map.get("id").unwrap_or(&Value::None), ctx)?;
    let value = resolve_value(map.get("value").unwrap_or(&Value::None), ctx)?;
    let bridge = ctx.state_bridge.as_deref_mut().expect("checked above");
    bridge.create_entity(&id, &value)?;
    let Value::Str(id) = id else { unreachable!("create_entity refuses a non-text identity") };
    let snapshot = bridge.get_entity(&id)?;
    ctx.entities.insert(id.to_string(), snapshot);
    Ok(())
}

fn handle_set_participant(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    let map = match (body, ctx.state_bridge.is_some()) {
        (Value::Dict(map), true) => map,
        _ => return Err(ExecError::effect("set_participant", "Participant writes are unavailable")),
    };
    let participant = resolve_value(map.get("participant").unwrap_or(&Value::None), ctx)?;
    let field = field_text(map, ctx);
    let Value::Str(participant) = participant else {
        return Err(ExecError::effect("set_participant", "Participant identity and field are required"));
    };
    if field.is_empty() {
        return Err(ExecError::effect("set_participant", "Participant identity and field are required"));
    }
    let value = resolve_value(map.get("value").unwrap_or(&Value::None), ctx)?;
    ctx.state_bridge.as_deref_mut().expect("checked above").write_participant_field(
        &participant,
        &field,
        value,
    )?;
    refresh_participant_snapshots(ctx)
}

/// A copied query object or list stays private, through the bridge's aggregate sources; a
/// scalar result value does not.
pub(crate) fn protect_spatial_aggregate(
    name: &str,
    source: &Value,
    value: &Value,
    ctx: &mut ExecutionContext<'_>,
) {
    if matches!(value, Value::Dict(_) | Value::List(_) | Value::Tuple(_)) {
        if let Some(bridge) = ctx.state_bridge.as_deref_mut() {
            bridge.register_spatial_aggregate(name, source);
        }
    }
}

/// Nested declarative query inputs, text resolved as a parameter is, without accepting
/// executable values.
pub fn resolve_spatial_input(value: &Value, ctx: &ExecutionContext<'_>) -> Value {
    match value {
        Value::Dict(map) => Value::dict(
            map.iter().map(|(key, item)| (key.clone(), resolve_spatial_input(item, ctx))).collect(),
        ),
        Value::List(items) | Value::Tuple(items) => {
            Value::list(items.iter().map(|item| resolve_spatial_input(item, ctx)).collect())
        }
        Value::Str(_) => {
            let mut single = Dict::new();
            single.insert("value".into(), value.clone());
            super::template::resolve_params(&single, ctx).shift_remove("value").unwrap_or(Value::None)
        }
        other => super::context::deep_copy(other),
    }
}

/// `store_as`, which must name a private context variable (starting with `_`).
fn private_store_as(effect: &Dict, handler: &str) -> Result<String, ExecError> {
    match effect.get("store_as") {
        Some(Value::Str(name)) if name.starts_with('_') => Ok(name.to_string()),
        _ => Err(ExecError::effect(handler, "store_as must be private")),
    }
}

/// A failure in a spatial handler becomes its effect's error; its own refusals pass.
fn in_spatial_handler(error: ExecError, handler: &str, budget: &ExecutionBudget) -> ExecError {
    if error == ExecError::too_many_map_records() {
        budget.runs_out(Limit::MapRecords);
    }
    match error {
        ExecError::Effect { .. } | ExecError::PreCondition { .. } => error,
        error if error.passes_through() => error,
        other => ExecError::effect(handler, other.message()),
    }
}

/// One neutral physical query through the package-local bridge.
fn handle_spatial_query(
    body: &Value,
    effect: &Dict,
    ctx: &mut ExecutionContext<'_>,
) -> Result<(), ExecError> {
    let Value::Dict(map) = body else {
        return Err(ExecError::effect("spatial_query", "body must be an object"));
    };
    let store_as = private_store_as(effect, "spatial_query")?;
    let (Some(Value::Str(scene)), Some(Value::Str(operation))) = (map.get("scene"), map.get("operation"))
    else {
        return Err(ExecError::effect("spatial_query", "scene and operation are required"));
    };
    if !ctx.state_bridge.as_deref().is_some_and(|bridge| bridge.supports_spatial()) {
        return Err(ExecError::effect("spatial_query", "authoritative spatial bridge is unavailable"));
    }
    let result = if &**operation == "snapshot" {
        ctx.state_bridge.as_deref_mut().expect("checked above").spatial_snapshot(scene)
    } else {
        let query = resolve_spatial_input(map.get("query").unwrap_or(&Value::None), ctx);
        let snapshot = match map.get("snapshot") {
            None => Value::None,
            Some(reference) => match resolve_spatial_input(reference, ctx) {
                Value::None => {
                    return Err(ExecError::effect("spatial_query", "spatial snapshot context is unavailable"))
                }
                resolved => resolved,
            },
        };
        ctx.state_bridge
            .as_deref_mut()
            .expect("checked above")
            .spatial_query(scene, operation, &query, &snapshot)
    }
    .map_err(|error| in_spatial_handler(error, "spatial_query", ctx.budget))?;
    if &**operation == "circle_route" {
        ctx.budget.route.seek();
        if let Value::Dict(route) = &result {
            if let Some(points) =
                route.get("points").filter(|_| route.get("found") == Some(&Value::Bool(true)))
            {
                let zones = ctx.state_bridge.as_deref_mut().expect("checked above").spatial_zones(scene);
                ctx.budget.route.found(points, zones);
            }
        }
    }
    ctx.give(store_as.clone(), result);
    ctx.state_bridge.as_deref_mut().expect("checked above").register_spatial_private_variable(&store_as);
    Ok(())
}

/// A cosmetic shot, which never undoes mechanics when its presentation fails.
fn handle_shot_effect(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    if !ctx.state_bridge.as_deref().is_some_and(|bridge| bridge.supports_spatial()) {
        return Ok(());
    }
    let resolved = resolve_spatial_input(body, ctx);
    ctx.state_bridge.as_deref_mut().expect("checked above").record_shot_effect(&resolved)
}

/// A cosmetic effect event, which never undoes mechanics when its presentation fails. Its
/// `params` name published fields and are read at commit, so they are taken unresolved.
fn handle_play_effect(body: &Value, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    if !ctx.state_bridge.as_deref().is_some_and(|bridge| bridge.supports_spatial()) {
        return Ok(());
    }
    let Value::Dict(map) = body else {
        return Err(ExecError::effect("play_effect", "body must be an object"));
    };
    let params: Vec<(String, String)> = match map.get("params") {
        Some(Value::Dict(params)) => params
            .iter()
            .filter_map(|(name, field)| match field {
                Value::Str(field) => Some((name.clone(), field.to_string())),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    };
    let request = Value::dict(
        map.iter().filter(|(key, _)| *key != "params").map(|(k, v)| (k.clone(), v.clone())).collect(),
    );
    let resolved = resolve_spatial_input(&request, ctx);
    ctx.state_bridge.as_deref_mut().expect("checked above").record_effect(&resolved, &params)
}

/// One neutral exact-object patch through the package-local bridge.
fn handle_spatial_mutation(
    body: &Value,
    effect: &Dict,
    ctx: &mut ExecutionContext<'_>,
) -> Result<(), ExecError> {
    let Value::Dict(map) = body else {
        return Err(ExecError::effect("spatial_mutation", "body must be an object"));
    };
    let store_as = private_store_as(effect, "spatial_mutation")?;
    let Some(Value::Str(scene)) = map.get("scene") else {
        return Err(ExecError::effect("spatial_mutation", "scene is required"));
    };
    if !ctx.state_bridge.as_deref().is_some_and(|bridge| bridge.supports_spatial()) {
        return Err(ExecError::effect("spatial_mutation", "authoritative spatial bridge is unavailable"));
    }
    let request: Dict =
        map.iter().filter(|(key, _)| *key != "scene").map(|(k, v)| (k.clone(), v.clone())).collect();
    let request = resolve_spatial_input(&Value::dict(request), ctx);
    let result = ctx
        .state_bridge
        .as_deref_mut()
        .expect("checked above")
        .spatial_mutation(scene, &request)
        .map_err(|error| in_spatial_handler(error, "spatial_mutation", ctx.budget))?;
    ctx.budget.route.moves();
    // The bridge wrote the advanced scene to package state itself; the context's entity
    // snapshots are not refreshed.
    ctx.give(store_as.clone(), result);
    ctx.state_bridge.as_deref_mut().expect("checked above").register_spatial_private_variable(&store_as);
    Ok(())
}

/// Runs another tool under the same budget, then optionally exports its private context and
/// stores its result.
fn handle_nested_call(
    body: &Value,
    effect: &Dict,
    ctx: &mut ExecutionContext<'_>,
    host: &dyn ToolHost,
) -> Result<(), ExecError> {
    let empty = Value::dict(Dict::new());
    let (tool_name, params) = match body {
        Value::Str(name) => (name.to_string(), effect.get("params").cloned().unwrap_or(empty)),
        Value::Dict(map) => {
            let raw = map.get("call").or_else(|| map.get("name")).cloned().unwrap_or_else(|| Value::str(""));
            let Value::Str(name) = raw else {
                return Err(ExecError::effect("call", "Nested tool name must be text"));
            };
            (name.to_string(), map.get("params").cloned().unwrap_or(empty))
        }
        _ => return Err(ExecError::effect("call", "Invalid call effect format")),
    };
    let Value::Dict(params) = params else {
        return Err(ExecError::effect("call", "Nested tool parameters must be an object"));
    };
    if tool_name.is_empty() {
        return Err(ExecError::effect("call", "Nested tool name is required"));
    }
    let resolved = resolve_params(&params, ctx);
    let store_as = effect.get("store_as").cloned().unwrap_or(Value::None);
    ctx.budget.enter_call().map_err(|error| ExecError::effect("call", error.message))?;
    // The package's nested executor binds state parameters inside the call, after `enter_call`.
    let resolved = match ctx.nested_mode {
        NestedMode::Package => {
            match host.nested_parameters(&tool_name, resolved, ctx.state_bridge.as_deref()) {
                Ok(resolved) => resolved,
                Err(error) => {
                    ctx.budget.leave_call().map_err(ExecError::from)?;
                    return Err(error);
                }
            }
        }
        NestedMode::Procedure | NestedMode::Preflight => resolved,
    };
    // The package's nested executor passes the bridge's combat state, a preflight's passes its
    // parent's own, and a procedure's passes a copy.
    let combat = match (ctx.nested_mode, &ctx.combat) {
        (NestedMode::Package, Combat::Bridge) => Combat::Bridge,
        (NestedMode::Preflight, combat) => combat.clone(),
        (_, _) => Combat::own(ctx.combat_state()),
    };
    let budget = ctx.budget;
    // The package's `extras` (its choice control) pass on; a procedure's context never holds one.
    let choice = ctx.choice;
    let procedure = ctx.procedure_executor.clone();
    let mode = ctx.nested_mode;
    let (result, left_empty) = budget.with_own_names(|| {
        execute_tool(
            &tool_name,
            &resolved,
            host,
            ctx.state_bridge.as_deref_mut(),
            combat,
            Some(budget),
            &mut *ctx.dice,
            choice,
            procedure,
            mode,
        )
    });
    budget.leave_call().map_err(ExecError::from)?;
    let result = result?;
    if !result.success {
        let kind = result.failure_kind.as_deref();
        if matches!(kind, Some("precondition" | "parameter_validation"))
            && result.error.as_deref().is_some_and(|e| !e.is_empty())
        {
            return Err(ExecError::precondition(tool_name, result.error.unwrap()));
        }
        let message = result
            .error
            .filter(|e| !e.is_empty())
            .unwrap_or_else(|| format!("Nested tool '{tool_name}' failed"));
        return Err(ExecError::effect("call", message));
    }
    refresh_entity_snapshots(ctx)?;
    if let Some(export) = effect.get("export_context").filter(|value| **value != Value::None) {
        let all = matches!(export, Value::Str(text) if &**text == "*");
        if !all && !matches!(export, Value::Dict(_)) {
            return Err(ExecError::effect("call", "Nested context exports must be an object or '*'"));
        }
        if all {
            for (name, value) in &result.context {
                if name.starts_with('_') && name != NARRATIVE_DIRECTIVES {
                    ctx.give(name.clone(), super::context::deep_copy(value));
                    ctx.hand_over(&left_empty, name, name);
                }
            }
        } else if let Value::Dict(pairs) = export {
            for (destination, source) in pairs.iter() {
                let Value::Str(source) = source else {
                    return Err(ExecError::effect(
                        "call",
                        "Nested context exports require private context-variable names",
                    ));
                };
                if !destination.starts_with('_') || !source.starts_with('_') {
                    return Err(ExecError::effect(
                        "call",
                        "Nested context exports require private context-variable names",
                    ));
                }
                // The called tool's words are added below: the caller keeps its own.
                if destination == NARRATIVE_DIRECTIVES {
                    continue;
                }
                let Some(value) = result.context.get(&**source) else {
                    return Err(ExecError::effect(
                        "call",
                        format!("Nested tool context does not contain '{source}'"),
                    ));
                };
                ctx.give(destination.clone(), super::context::deep_copy(value));
                ctx.hand_over(&left_empty, source, destination);
            }
        }
    }
    // What the called tool narrates belongs to the action, whichever tool of it says it.
    for directive in &result.narrative_directives {
        append_var(ctx, NARRATIVE_DIRECTIVES, directive.clone())?;
    }
    if store_as.truthy() {
        let store_as = store_as.to_str();
        ctx.give(store_as.as_str(), result.to_value());
        ctx.mark_empty(left_empty.iter().map(|empty| format!("{store_as}.context.{empty}")));
        ctx.hand_over_narrative(&left_empty, &store_as);
    }
    Ok(())
}
