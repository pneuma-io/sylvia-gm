//! Using a feature (`character_features`, `uses`): whether the holder has it and may use it again,
//! the count of its uses, and what is in effect on whom.
//!
//! What a use needs, costs and does is written into the tool that uses features when the Ruleset is
//! read (`ruleset/feature_uses.rs`); this module decides what only the engine can: who holds a
//! feature, how often it was used in its period, and until when it lasts. Both records are the
//! holder's own saved fields, and an entity without them has used nothing and has nothing in
//! effect:
//!
//! - [`FEATURE_USES`]: each limited feature's uses since its period began, by its id. A `period`
//!   step begins one and takes its features' counts away.
//! - [`FEATURES_IN_EFFECT`]: a row for each feature in effect, `{feature, from, until}` on the
//!   Ruleset's clock or `{feature, from, turn_of, until_turn}`, to the start of that turn or, with
//!   `through`, to its end. A row past its end counts as gone, so nothing has to sweep, and it is
//!   dropped when the field is next written; a row of turns is taken away when turns stop. `kept` holds
//!   what the use's `keeps` names, as picked.

use super::bridge::StateBridge;
use super::context::ExecutionContext;
use super::error::ExecError;
use super::moments::{as_holder, level_held, not_worked_out, Features, HeldBySource};
use super::snapshots::refresh_entity_snapshots;
use super::spending;
use super::template::{resolve_template, resolve_value};
use crate::expr::value::{Dict, Value};
use crate::ruleset::character_features::{
    CharacterFeatures, Count, Feature, Lasts, FEATURES_IN_EFFECT, FEATURE_USES, KEPT, LEVEL, USED,
};
use crate::ruleset::resources::ENTITY_ROOT;

const FEATURE_STEP: &str = "feature";
const PERIOD_STEP: &str = "period";
const FEATURE: &str = "feature";
const FROM: &str = "from";
const UNTIL: &str = "until";
const TURN_OF: &str = "turn_of";
const UNTIL_TURN: &str = "until_turn";
const THROUGH: &str = "through";

/// Why a feature can't be used: the Game Master's words and the player's.
pub(crate) struct Refused {
    pub error: String,
    pub reason: String,
}

/// The feature this run of the tool uses and by whom, when the tool is the one that uses features
/// and both are named.
fn chosen(tool: &str, declared: &CharacterFeatures, ctx: &ExecutionContext<'_>) -> Option<(String, String)> {
    let uses = declared.uses.as_ref().filter(|uses| uses.tool == tool)?;
    let named = |input: &str| match ctx.params.get(input) {
        Some(Value::Str(name)) if !name.is_empty() => Some(name.to_string()),
        _ => None,
    };
    Some((named(&uses.holder)?, named(&uses.feature)?))
}

/// Whether the holder has the feature the tool is to use and has a use of it left. Keeps the
/// feature in [`USED`] for the tool.
pub(crate) fn check(
    tool: &str,
    features: Option<&Features>,
    ctx: &mut ExecutionContext<'_>,
) -> Result<Option<Refused>, ExecError> {
    let Some(declared) = features.map(Features::declared) else { return Ok(None) };
    let Some((holder, id)) = chosen(tool, declared, ctx) else { return Ok(None) };
    let refuse = |error: String, reason: String| Ok(Some(Refused { error, reason }));
    let Some((feature, used)) =
        declared.features.get(&id).and_then(|feature| Some((feature, feature.used.as_ref()?)))
    else {
        return refuse(format!("'{id}' is no feature that can be used."), "That can't be used.".into());
    };
    let label = &feature.label;
    let (level, times, spent) = as_holder(&holder, Dict::new(), ctx, |ctx| {
        let level = level_held(declared, feature, &mut HeldBySource::new(), ctx)?;
        let Some(held) = level else { return Ok((None, None, 0)) };
        ctx.give(LEVEL, Value::Int(held));
        let times = used.limit.as_ref().map(|limit| count(&limit.times, ctx)).transpose()?;
        Ok((level, times, uses_of(&id, ctx)))
    })?;
    let Some(level) = level else {
        return refuse(format!("{holder} doesn't have {label}."), format!("You don't have {label}."));
    };
    if let (Some(times), Some(limit)) = (times, &used.limit) {
        if spent >= times {
            let back = declared.periods.get(&limit.per).map_or("later", |period| period.back.as_str());
            let text = if times > 1 {
                format!("Every use of {label} is spent. They come back {back}.")
            } else {
                format!("{label} is spent. It comes back {back}.")
            };
            return refuse(text.clone(), text);
        }
    }
    let of = [("id", Value::str(id)), ("label", Value::str(label.as_str())), (LEVEL, Value::Int(level))];
    ctx.give(USED, Value::dict(of.map(|(key, value)| (key.to_owned(), value)).into_iter().collect()));
    Ok(None)
}

/// Counts the use and puts the feature in effect, before the tool's effects run.
pub(crate) fn begin(
    tool: &str,
    features: Option<&Features>,
    ctx: &mut ExecutionContext<'_>,
) -> Result<(), ExecError> {
    let Some(declared) = features.map(Features::declared) else { return Ok(()) };
    let Some((holder, id)) = chosen(tool, declared, ctx) else { return Ok(()) };
    let Some(used) = declared.features.get(&id).and_then(|feature| feature.used.as_ref()) else {
        return Ok(());
    };
    if used.limit.is_some() {
        let bridge = bridge(ctx)?;
        let mut uses = uses(bridge, &holder)?;
        let spent = match uses.get(&id) {
            Some(Value::Int(spent)) => *spent,
            _ => 0,
        };
        uses.insert(id.clone(), Value::Int(spent + 1));
        bridge.write_field(&holder, FEATURE_USES, Value::dict(uses))?;
        refresh_entity_snapshots(ctx)?;
    }
    if used.lasts.is_some() {
        // An input left out has nothing to remember.
        let picked = |input: &String| Some((input.clone(), ctx.params.get(input)?.clone()));
        let kept = used.keeps.iter().filter_map(picked).filter(|(_, value)| *value != Value::None).collect();
        start(declared, &id, &holder, &holder, kept, ctx)?;
    }
    Ok(())
}

/// What the use a tool is ready to make will leave saved on its holder: the holder, and the two
/// records as they will be. `None` when the tool uses no feature. The effects are left to the run.
pub fn recorded(
    tool: &str,
    features: Option<&Features>,
    ctx: &mut ExecutionContext<'_>,
) -> Result<Option<(String, Dict)>, ExecError> {
    let Some(declared) = features.map(Features::declared) else { return Ok(None) };
    let Some((holder, _)) = chosen(tool, declared, ctx) else { return Ok(None) };
    begin(tool, features, ctx)?;
    let Value::Dict(entity) = bridge(ctx)?.get_entity(&holder)? else { return Ok(None) };
    let of = |field: &str| Some((field.to_owned(), entity.get(field)?.clone()));
    let saved = [FEATURE_USES, FEATURES_IN_EFFECT].into_iter().filter_map(of).collect();
    Ok(Some((holder, saved)))
}

/// The row by which `feature` is in effect on the holder the context reads as `actor_state`, the
/// newest of several.
pub(crate) fn in_effect(
    declared: &CharacterFeatures,
    feature: &str,
    ctx: &ExecutionContext<'_>,
) -> Result<Option<Dict>, ExecError> {
    let held = ctx.vars.get(ENTITY_ROOT).cloned().unwrap_or(Value::None);
    for row in rows(&held).into_iter().rev() {
        if row_is(&row, feature, None) && lasts_still(declared, &row, ctx)? {
            return Ok(Some(row));
        }
    }
    Ok(None)
}

/// What a feature in effect by `row` remembers: each input its use keeps, null where a step started
/// it or nothing was picked. `None` for one that keeps nothing.
pub(crate) fn kept(feature: &Feature, row: &Dict) -> Option<Value> {
    let saved = row.get(KEPT);
    let keeps = feature.used.as_ref().map(|used| &used.keeps).filter(|keeps| !keeps.is_empty())?;
    let value = |input: &String| match saved {
        Some(Value::Dict(saved)) => saved.get(input).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    Some(Value::dict(keeps.iter().map(|input| (input.clone(), value(input))).collect()))
}

/// The `feature` step: `{action: start|end|give_back, holder, feature}`, with `from` (the creature
/// whose feature it is; left out, `start` takes the holder's own and `end` ends everyone's) or `uses`
/// (how many to give back, 1).
pub(crate) fn handle_feature(
    body: &Value,
    ctx: &mut ExecutionContext<'_>,
    features: Option<&Features>,
) -> Result<(), ExecError> {
    let refused = |message: String| ExecError::effect(FEATURE_STEP, message);
    let (declared, Value::Dict(body)) = (declared(features, FEATURE_STEP)?, body) else {
        return Err(refused("body must be an object".into()));
    };
    let holder = creature(body, "holder", ctx).ok_or_else(|| refused("holder names no entity".into()))?;
    let id = text(body, FEATURE, ctx);
    let Some(feature) = declared.features.get(&id) else {
        return Err(refused(format!("no feature is called '{id}'")));
    };
    let from = match body.contains_key(FROM) {
        true => Some(creature(body, FROM, ctx).ok_or_else(|| refused("from names no entity".into()))?),
        false => None,
    };
    match text(body, "action", ctx).as_str() {
        "start" => start(declared, &id, from.as_deref().unwrap_or(&holder), &holder, Dict::new(), ctx),
        "end" => {
            let kept = kept_rows(declared, &holder, ctx, |row| !row_is(row, &id, from.as_deref()))?;
            write_rows(&holder, kept, ctx)
        }
        "give_back" => {
            let back = match body.get("uses") {
                None => 1,
                Some(uses) => match resolve_value(uses, ctx)? {
                    Value::Int(uses) if uses > 0 => uses,
                    _ => return Err(refused("uses is a whole number above 0".into())),
                },
            };
            let bridge = bridge(ctx)?;
            let mut uses = uses(bridge, &holder)?;
            let spent = match uses.get(&id) {
                Some(Value::Int(spent)) => *spent,
                _ => 0,
            };
            if back > spent {
                return Err(refused(format!("{} has {spent} spent, not {back}", feature.label)));
            }
            if back == spent {
                uses.shift_remove(&id);
            } else {
                uses.insert(id, Value::Int(spent - back));
            }
            bridge.write_field(&holder, FEATURE_USES, Value::dict(uses))?;
            refresh_entity_snapshots(ctx)
        }
        other => Err(refused(format!("action is start, end or give_back, not '{other}'"))),
    }
}

/// The `period` step: `{name, holder}` begins one of the Ruleset's periods for the holder, whose
/// uses limited to it come back.
pub(crate) fn handle_period(
    body: &Value,
    ctx: &mut ExecutionContext<'_>,
    features: Option<&Features>,
) -> Result<(), ExecError> {
    let refused = |message: String| ExecError::effect(PERIOD_STEP, message);
    let (declared, Value::Dict(body)) = (declared(features, PERIOD_STEP)?, body) else {
        return Err(refused("body must be an object".into()));
    };
    let holder = creature(body, "holder", ctx).ok_or_else(|| refused("holder names no entity".into()))?;
    let name = text(body, "name", ctx);
    if !declared.periods.contains_key(&name) {
        return Err(refused(format!("no period is called '{name}'")));
    }
    let bridge = bridge(ctx)?;
    let before = uses(bridge, &holder)?;
    let limited_to = |id: &str| {
        let limit = declared.features.get(id)?.used.as_ref()?.limit.as_ref()?;
        Some(limit.per.as_str())
    };
    let after: Dict = before
        .iter()
        .filter(|(id, _)| limited_to(id) != Some(name.as_str()))
        .map(|(id, spent)| (id.clone(), spent.clone()))
        .collect();
    if after.len() != before.len() {
        bridge.write_field(&holder, FEATURE_USES, Value::dict(after))?;
        refresh_entity_snapshots(ctx)?;
    }
    Ok(())
}

/// Puts `feature`, which `from` has, in effect on `holder` for as long as it lasts, with what it
/// `remembers`. A row it
/// already has is replaced: a creature is under one use of a creature's feature at a time.
fn start(
    declared: &CharacterFeatures,
    id: &str,
    from: &str,
    holder: &str,
    remembers: Dict,
    ctx: &mut ExecutionContext<'_>,
) -> Result<(), ExecError> {
    let refused = |message: String| ExecError::effect(FEATURE_STEP, message);
    let feature = &declared.features[id];
    let Some(lasts) = feature.lasts() else {
        return Err(refused(format!("{} says nothing of how long it lasts", feature.label)));
    };
    let clock = declared.clock.as_ref();
    let mut row = Dict::new();
    row.insert(FEATURE.into(), Value::str(id));
    row.insert(FROM.into(), Value::str(from));
    let amount = as_holder(from, Dict::new(), ctx, |ctx| {
        let level = level_held(declared, feature, &mut HeldBySource::new(), ctx)?.unwrap_or(0);
        ctx.give(LEVEL, Value::Int(level));
        match lasts {
            Lasts::Minutes(amount) | Lasts::Turns(amount) | Lasts::TurnEnds(amount) => count(amount, ctx),
            Lasts::ThisTurn(_) => Ok(0),
        }
    })?;
    // How long one of what it lasts is on the clock: a minute, or a round when nobody takes turns.
    let on_the_clock = match lasts {
        Lasts::Minutes(_) => {
            let minute = clock.and_then(|clock| clock.minute);
            Some(minute.ok_or_else(|| refused("the clock doesn't say how long a minute is".into()))?)
        }
        Lasts::Turns(_) | Lasts::TurnEnds(_) if !turns_running(ctx) => clock.and_then(|clock| clock.round),
        Lasts::Turns(_) | Lasts::TurnEnds(_) | Lasts::ThisTurn(_) => None,
    };
    match (lasts, on_the_clock) {
        (_, Some(each)) => {
            let now = now(declared, ctx)?.ok_or_else(|| refused("the clock doesn't say the time".into()))?;
            let until = amount.checked_mul(each).and_then(|lasts| now.checked_add(lasts));
            let until = until.ok_or_else(|| refused("it lasts longer than the clock can say".into()))?;
            row.insert(UNTIL.into(), Value::Int(until));
        }
        (_, None) => {
            let of = match lasts {
                Lasts::ThisTurn(_) => {
                    turn_of(declared, ctx)?.ok_or_else(|| refused("it is nobody's turn".into()))?
                }
                _ => from.to_owned(),
            };
            let Some(turns) = turns_of(declared, &of, ctx)? else {
                return Err(refused("the clock names no count of turns".into()));
            };
            row.insert(TURN_OF.into(), Value::str(of));
            row.insert(UNTIL_TURN.into(), Value::Int(turns.saturating_add(amount)));
            if !matches!(lasts, Lasts::Turns(_)) {
                row.insert(THROUGH.into(), Value::Bool(true));
            }
        }
    }
    if !remembers.is_empty() {
        row.insert(KEPT.into(), Value::dict(remembers));
    }
    let mut kept = kept_rows(declared, holder, ctx, |row| !row_is(row, id, Some(from)))?;
    kept.push(Value::dict(row));
    write_rows(holder, kept, ctx)
}

/// Whether a row's end hasn't come. A row of turns ends when turns stop.
fn lasts_still(
    declared: &CharacterFeatures,
    row: &Dict,
    ctx: &ExecutionContext<'_>,
) -> Result<bool, ExecError> {
    if let Some(Value::Int(until)) = row.get(UNTIL) {
        return Ok(now(declared, ctx)?.is_some_and(|now| now < *until));
    }
    let (Some(Value::Str(of)), Some(Value::Int(until))) = (row.get(TURN_OF), row.get(UNTIL_TURN)) else {
        return Ok(false);
    };
    let Some(turns) = turns_of(declared, of, ctx)?.filter(|_| turns_running(ctx)) else { return Ok(false) };
    let through = matches!(row.get(THROUGH), Some(Value::Bool(true)));
    Ok(turns < *until || through && turns == *until && turn_of(declared, ctx)?.as_deref() == Some(&**of))
}

/// Takes away the rows of `holder` that were to last some turns, as turns stop: the count of turns goes
/// on from here when they start again, and would find them in effect. Says whether there were any.
pub(crate) fn turns_stopped(bridge: &mut dyn StateBridge, holder: &str) -> Result<bool, ExecError> {
    let held = rows(&bridge.get_entity(holder)?);
    let kept: Vec<Value> =
        held.iter().filter(|row| !row.contains_key(TURN_OF)).cloned().map(Value::dict).collect();
    if kept.len() == held.len() {
        return Ok(false);
    }
    bridge.write_field(holder, FEATURES_IN_EFFECT, Value::list(kept))?;
    Ok(true)
}

/// Whether anybody takes turns now.
fn turns_running(ctx: &ExecutionContext<'_>) -> bool {
    ctx.state_bridge.as_deref().is_some_and(|bridge| spending::turns_running(bridge.combat()))
}

/// Whose turn it is; `None` between turns.
fn turn_of(declared: &CharacterFeatures, ctx: &ExecutionContext<'_>) -> Result<Option<String>, ExecError> {
    let Some(expression) = declared.clock.as_ref().and_then(|clock| clock.turn_of.as_deref()) else {
        return Ok(None);
    };
    Ok(match clock_reads(expression, ctx)? {
        Value::Str(id) if !id.is_empty() => Some(id.to_string()),
        _ => None,
    })
}

/// The time on the Ruleset's clock.
fn now(declared: &CharacterFeatures, ctx: &ExecutionContext<'_>) -> Result<Option<i64>, ExecError> {
    let Some(expression) = declared.clock.as_ref().and_then(|clock| clock.now.as_deref()) else {
        return Ok(None);
    };
    let before = ctx.budget.failures.get();
    match clock_reads(expression, ctx)? {
        Value::Int(now) => Ok(Some(now)),
        // A clock nothing has moved yet.
        Value::None => Ok((ctx.budget.failures.get() == before).then_some(0)),
        other => {
            let reason = format!("the clock is no whole number but {}", other.type_name());
            ctx.record_failed_value(expression, reason);
            Ok(None)
        }
    }
}

/// What one of the clock's expressions gives. One that can't be worked out is recorded and says no
/// time, so nothing timed by it is in effect, and an attack that asks goes on.
fn clock_reads(expression: &str, ctx: &ExecutionContext<'_>) -> Result<Value, ExecError> {
    match ctx.with_eval(|eval| crate::expr::evaluate_expression(expression, eval)) {
        Ok(value) => Ok(value),
        Err(error) => not_worked_out(expression, error, ctx).map(|()| Value::None),
    }
}

/// How many turns a creature has started; `None` when the clock doesn't count them, or the creature
/// is gone.
fn turns_of(
    declared: &CharacterFeatures,
    creature: &str,
    ctx: &ExecutionContext<'_>,
) -> Result<Option<i64>, ExecError> {
    let field = declared.clock.as_ref().and_then(|clock| clock.turns.as_deref());
    let (Some(field), Some(bridge)) = (field, ctx.state_bridge.as_deref()) else { return Ok(None) };
    if !bridge.entity_exists(creature) {
        return Ok(None);
    }
    Ok(Some(match field_of(&bridge.get_entity(creature)?, field) {
        Value::Int(turns) => turns,
        _ => 0,
    }))
}

/// A count an author declared, over the holder the context reads.
fn count(declared: &Count, ctx: &ExecutionContext<'_>) -> Result<i64, ExecError> {
    match declared {
        Count::Number(number) => Ok(*number),
        Count::Expression(expression) => {
            match ctx.with_eval(|eval| crate::expr::evaluate_expression(expression, eval))? {
                Value::Int(number) => Ok(number),
                other => Err(ExecError::effect(
                    FEATURE_STEP,
                    format!("'{expression}' is no whole number but {}", other.type_name()),
                )),
            }
        }
    }
}

/// How often the holder the context reads has used the feature in its period.
fn uses_of(id: &str, ctx: &ExecutionContext<'_>) -> i64 {
    let held = ctx.vars.get(ENTITY_ROOT).cloned().unwrap_or(Value::None);
    match field_of(&held, FEATURE_USES) {
        Value::Dict(uses) => match uses.get(id) {
            Some(Value::Int(spent)) => *spent,
            _ => 0,
        },
        _ => 0,
    }
}

/// An entity's saved counts.
fn uses(bridge: &dyn StateBridge, holder: &str) -> Result<Dict, ExecError> {
    Ok(match field_of(&bridge.get_entity(holder)?, FEATURE_USES) {
        Value::Dict(uses) => (*uses).clone(),
        _ => Dict::new(),
    })
}

/// An entity's saved rows.
fn rows(entity: &Value) -> Vec<Dict> {
    let rows = field_of(entity, FEATURES_IN_EFFECT);
    let rows = rows.sequence().unwrap_or_default();
    rows.iter()
        .filter_map(|row| if let Value::Dict(row) = row { Some((**row).clone()) } else { None })
        .collect()
}

/// The holder's rows still in effect that `keep` keeps.
fn kept_rows(
    declared: &CharacterFeatures,
    holder: &str,
    ctx: &mut ExecutionContext<'_>,
    keep: impl Fn(&Dict) -> bool,
) -> Result<Vec<Value>, ExecError> {
    let held = rows(&bridge(ctx)?.get_entity(holder)?);
    let mut kept = Vec::new();
    for row in held {
        if keep(&row) && lasts_still(declared, &row, ctx)? {
            kept.push(Value::dict(row));
        }
    }
    Ok(kept)
}

fn write_rows(holder: &str, rows: Vec<Value>, ctx: &mut ExecutionContext<'_>) -> Result<(), ExecError> {
    bridge(ctx)?.write_field(holder, FEATURES_IN_EFFECT, Value::list(rows))?;
    refresh_entity_snapshots(ctx)
}

/// Whether a row is of `feature`, and `from`'s when one is named.
fn row_is(row: &Dict, feature: &str, from: Option<&str>) -> bool {
    let is = |key: &str, name: &str| matches!(row.get(key), Some(Value::Str(held)) if **held == *name);
    is(FEATURE, feature) && from.is_none_or(|from| is(FROM, from))
}

fn field_of(entity: &Value, field: &str) -> Value {
    match entity {
        Value::Dict(fields) => fields.get(field).cloned().unwrap_or(Value::None),
        _ => Value::None,
    }
}

fn declared<'a>(
    features: Option<&'a Features>,
    step: &'static str,
) -> Result<&'a CharacterFeatures, ExecError> {
    features
        .map(Features::declared)
        .ok_or_else(|| ExecError::effect(step, "the runtime declares no character_features".to_owned()))
}

fn bridge<'a>(ctx: &'a mut ExecutionContext<'_>) -> Result<&'a mut (dyn StateBridge + 'static), ExecError> {
    ctx.state_bridge
        .as_deref_mut()
        .ok_or_else(|| ExecError::effect(FEATURE_STEP, "there is no campaign state".to_owned()))
}

/// A text of a step's body, its placeholders filled.
fn text(body: &Dict, key: &str, ctx: &ExecutionContext<'_>) -> String {
    body.get(key).map_or_else(String::new, |value| resolve_template(&value.to_str(), ctx))
}

/// The entity a step's body names: by one of the tool's inputs, or by its id.
fn creature(body: &Dict, key: &str, ctx: &ExecutionContext<'_>) -> Option<String> {
    let named = text(body, key, ctx);
    let id = match ctx.params.get(&named) {
        Some(Value::Str(id)) => id.to_string(),
        _ => named,
    };
    let exists = ctx.state_bridge.as_deref().is_some_and(|bridge| bridge.entity_exists(&id));
    (!id.is_empty() && exists).then_some(id)
}
