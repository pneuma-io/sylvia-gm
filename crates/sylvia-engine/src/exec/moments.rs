//! Raising a moment (`ruleset/character_features.rs`): which of the declared features the holder
//! has, what each answers, and the one result the tool that raised the moment reads.
//!
//! An answer reads what the moment gives, the holder's record (`actor`) and entity
//! (`actor_state`), the level the holder has the feature at (`level`), and what every expression
//! can read (`definitions`, `state`, `combat`). It never sees the raising tool's own variables, so
//! a feature works the same from every tool that raises its moment.
//!
//! Raising a moment changes nothing and rolls nothing, so a check of an action the player hasn't
//! taken yet raises the same moments as the action.

use std::collections::BTreeMap;

use super::bridge::StateBridge;
use super::context::ExecutionContext;
use super::error::ExecError;
use crate::expr::value::{numeric, numeric_cmp, Dict, Value};
use crate::expr::{ops, EvalError};
use crate::ruleset::character_features::{
    self, CharacterFeatures, Combine, Feature, HeldRow, Moment, Source, LEVEL, MOMENT_STEP, RECORD_ROOT, ROW,
    SAID, SECTION,
};
use crate::ruleset::resources::ENTITY_ROOT;
use crate::ruleset::runtime_tables::RuntimeTables;

/// A runtime's features, with each moment's answers found once.
#[derive(Debug, Clone, PartialEq)]
pub struct Features {
    declared: CharacterFeatures,
    /// Each moment's answers: the feature's and the answer's place, in the author's order.
    at: BTreeMap<String, Vec<(usize, usize)>>,
}

impl Features {
    /// The features of a resolved runtime, or `None` when it declares none.
    pub fn read(runtime: &RuntimeTables) -> Option<Self> {
        Some(Self::new(character_features::declared_in(runtime.section(SECTION)?)?))
    }

    pub fn new(declared: CharacterFeatures) -> Self {
        let mut at: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
        for (feature, declaration) in declared.features.values().enumerate() {
            for (answer, declaration) in declaration.answers.iter().enumerate() {
                at.entry(declaration.at.clone()).or_default().push((feature, answer));
            }
        }
        Self { declared, at }
    }

    pub fn declared(&self) -> &CharacterFeatures {
        &self.declared
    }
}

/// What a holder has through one source: each row's id and level.
type Held = Vec<(String, Option<i64>)>;

/// What a holder has through each source read so far.
pub(crate) type HeldBySource<'a> = BTreeMap<&'a str, Held>;

/// The `moment` step: `{name, holder, gives}`, its result kept in the step's private `store_as`.
pub(crate) fn handle_moment(
    body: &Value,
    effect: &Dict,
    ctx: &mut ExecutionContext<'_>,
    features: Option<&Features>,
) -> Result<(), ExecError> {
    let refused = |message: String| ExecError::effect(MOMENT_STEP, message);
    let Value::Dict(body) = body else { return Err(refused("body must be an object".into())) };
    let store_as = match effect.get("store_as") {
        Some(Value::Str(name)) if name.starts_with('_') => name.to_string(),
        _ => return Err(refused("store_as must be private".into())),
    };
    let features = features.ok_or_else(|| refused(format!("the runtime declares no {SECTION}")))?;
    let name = body.get("name").map_or_else(String::new, Value::to_str);
    let Some(moment) = features.declared.moments.get(&name) else {
        return Err(refused(format!("no moment is called '{name}'")));
    };
    let holder = match body.get("holder") {
        Some(Value::Str(input)) => match ctx.params.get(&**input) {
            Some(Value::Str(id)) if !id.is_empty() => Some(id.to_string()),
            None | Some(Value::None | Value::Str(_)) => None,
            Some(_) => return Err(refused(format!("the holder '{input}' is no entity"))),
        },
        _ => return Err(refused("holder names the tool's input".into())),
    };
    let mut result = Combined::new(moment);
    let answers = features.at.get(&name).map(Vec::as_slice).unwrap_or_default();
    if let (Some(holder), false) = (holder, answers.is_empty()) {
        let mut given = Dict::new();
        let gives = match body.get("gives") {
            Some(Value::Dict(gives)) => Some(gives),
            _ => None,
        };
        for name in moment.gives.keys() {
            let value = match gives.and_then(|gives| gives.get(name)) {
                Some(expression) => evaluated(expression, ctx)?,
                None => Value::None,
            };
            given.insert(name.clone(), value);
        }
        as_holder(&holder, given, ctx, |ctx| answer(features, answers, ctx, &mut result))?;
    }
    ctx.vars.insert(store_as, result.into_value());
    Ok(())
}

/// Runs `reads` with the names an answer has: what it is given, and the holder.
pub(crate) fn as_holder<'c, T>(
    holder: &str,
    given: Dict,
    ctx: &mut ExecutionContext<'c>,
    reads: impl FnOnce(&mut ExecutionContext<'c>) -> Result<T, ExecError>,
) -> Result<T, ExecError> {
    let vars = holder_roots(holder, ctx.state_bridge.as_deref())?;
    let params = std::mem::replace(&mut ctx.params, given);
    let own = std::mem::replace(&mut ctx.vars, vars);
    let read = reads(ctx);
    ctx.params = params;
    ctx.vars = own;
    read
}

/// The holder as an answer reads them: their entity, and their record when they have one.
fn holder_roots(holder: &str, bridge: Option<&(dyn StateBridge + 'static)>) -> Result<Dict, ExecError> {
    let mut roots = Dict::new();
    let Some(bridge) = bridge else { return Ok(roots) };
    let record =
        if bridge.participant_exists(holder) { bridge.get_participant(holder)? } else { Value::None };
    roots.insert(RECORD_ROOT.into(), record);
    roots.insert(ENTITY_ROOT.into(), bridge.get_entity(holder)?);
    Ok(roots)
}

/// Each of `answers` whose feature the holder has, or is under when it is one that lasts, and whose
/// condition holds, into `result`. The context holds only the holder and what the moment gives.
fn answer(
    features: &Features,
    answers: &[(usize, usize)],
    ctx: &mut ExecutionContext<'_>,
    result: &mut Combined<'_>,
) -> Result<(), ExecError> {
    let mut held = HeldBySource::new();
    for (feature, answer) in answers {
        let (id, feature) = features.declared.features.get_index(*feature).expect("a declared feature");
        let answer = &feature.answers[*answer];
        let level = level_held(&features.declared, feature, &mut held, ctx)?;
        // One that lasts speaks for whoever it is in effect on, whether or not it is their own.
        let level = match &feature.used {
            Some(used) if used.lasts.is_some() => {
                super::feature_use::in_effect(&features.declared, id, ctx)?.then(|| level.unwrap_or(0))
            }
            _ => level,
        };
        let Some(level) = level else { continue };
        ctx.vars.insert(LEVEL.into(), Value::Int(level));
        if let Some(when) = &answer.when {
            if !ctx.with_eval(|eval| crate::expr::evaluate_condition(when, eval))? {
                continue;
            }
        }
        let mut spoke = false;
        for (change, value) in &answer.changes {
            let value = evaluated(&Value::from_json(value), ctx)?;
            spoke |= result.add(change, value)?;
        }
        if spoke {
            result.said(&feature.label);
        }
    }
    Ok(())
}

/// The level at which the holder has `feature`, by the first of its ways they meet; `None` when they
/// don't have it. The context holds the holder ([`as_holder`]).
pub(crate) fn level_held<'a>(
    declared: &'a CharacterFeatures,
    feature: &'a Feature,
    held: &mut HeldBySource<'a>,
    ctx: &mut ExecutionContext<'_>,
) -> Result<Option<i64>, ExecError> {
    for by in &feature.held_by {
        if let Some(during) = &by.during {
            if !super::feature_use::in_effect(declared, during, ctx)? {
                continue;
            }
        }
        let Some(row) = &by.row else { return Ok(Some(0)) };
        let Some(source) = declared.sources.get(&row.source) else { continue };
        if !held.contains_key(row.source.as_str()) {
            let rows = rows_held(source, ctx)?;
            held.insert(&row.source, rows);
        }
        let level = meets(row, &held[row.source.as_str()]);
        if level.is_some() {
            return Ok(level);
        }
    }
    Ok(None)
}

/// A declared value: each text in it is an expression, and one that works out to nothing is null. A
/// step's own values (`effects::resolve_value`) give such a text back as it was written, which here
/// would hand the tool the author's words where a feature said nothing.
fn evaluated(declared: &Value, ctx: &ExecutionContext<'_>) -> Result<Value, ExecError> {
    match declared {
        Value::Str(text) => Ok(ctx.with_eval(|eval| crate::expr::evaluate_expression(text, eval))?),
        Value::List(items) => {
            Ok(Value::list(items.iter().map(|item| evaluated(item, ctx)).collect::<Result<_, _>>()?))
        }
        Value::Dict(map) => {
            let mut fields = Dict::new();
            for (name, item) in map.iter() {
                fields.insert(name.clone(), evaluated(item, ctx)?);
            }
            Ok(Value::dict(fields))
        }
        other => Ok(other.clone()),
    }
}

/// The level at which the holder has the row `by` names: 0 when the source has none. `None` when they don't.
fn meets(by: &HeldRow, held: &Held) -> Option<i64> {
    held.iter()
        .filter(|(id, _)| *id == by.id)
        .map(|(_, level)| level.unwrap_or(0))
        .find(|level| by.level.is_none_or(|least| *level >= least))
}

/// The rows of one source. Anything but a list or null is the declaration's mistake.
fn rows_held(source: &Source, ctx: &mut ExecutionContext<'_>) -> Result<Held, ExecError> {
    // A lookup by the row (`actor.data.guilds[row.id]`) finds nothing for a holder who has no such
    // entry: they don't have it, and no tool may fail over it.
    let evaluate = |expression: &str, ctx: &ExecutionContext<'_>| match ctx
        .with_eval(|eval| crate::expr::evaluate_expression(expression, eval))
    {
        Err(EvalError::Expression(error)) if error.found_nothing() => Ok(Value::None),
        other => other,
    };
    let rows = match evaluate(&source.from, ctx)? {
        Value::None => return Ok(Vec::new()),
        Value::List(rows) | Value::Tuple(rows) => rows,
        other => {
            return Err(ExecError::effect(
                MOMENT_STEP,
                format!("the source '{}' is no list but {}", source.from, other.type_name()),
            ))
        }
    };
    let mut held = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        ctx.vars.insert(ROW.into(), row.clone());
        let Value::Str(id) = evaluate(&source.id, ctx)? else { continue };
        let level = match &source.level {
            Some(level) => match evaluate(level, ctx)? {
                Value::Int(level) => Some(level),
                _ => None,
            },
            None => None,
        };
        held.push((id.to_string(), level));
    }
    ctx.vars.shift_remove(ROW);
    Ok(held)
}

/// A moment's result while the features speak.
struct Combined<'a> {
    moment: &'a Moment,
    values: Dict,
    said: Vec<Value>,
}

impl<'a> Combined<'a> {
    /// The result when no feature speaks.
    fn new(moment: &'a Moment) -> Self {
        let values = moment
            .changes
            .iter()
            .map(|(name, combine)| {
                let none = match combine {
                    Combine::Any => Value::Bool(false),
                    Combine::Sum => Value::Int(0),
                    Combine::Highest | Combine::Lowest => Value::None,
                    Combine::List => Value::list(Vec::new()),
                };
                (name.clone(), none)
            })
            .collect();
        Self { moment, values, said: Vec::new() }
    }

    /// Combines one feature's value for `change`. Whether it says anything: null, false for an
    /// `any`, 0 for a `sum` and an empty list say nothing.
    fn add(&mut self, change: &str, value: Value) -> Result<bool, ExecError> {
        let refused = |message: String| ExecError::effect(MOMENT_STEP, message);
        let (Some(combine), Some(current)) = (self.moment.changes.get(change), self.values.get_mut(change))
        else {
            return Err(refused(format!("the moment has no change called '{change}'")));
        };
        if value == Value::None {
            return Ok(false);
        }
        let wrong = |wanted: &str| {
            refused(format!("the change '{change}' is {wanted}, and a feature gave {}", value.type_name()))
        };
        match combine {
            Combine::Any => {
                let Value::Bool(says) = value else { return Err(wrong("true or false")) };
                if says {
                    *current = Value::Bool(true);
                }
                Ok(says)
            }
            Combine::Sum => {
                if !value.is_number() {
                    return Err(wrong("a number"));
                }
                *current = ops::add(current, &value)?;
                Ok(value.truthy())
            }
            Combine::Highest | Combine::Lowest => {
                if !value.is_number() {
                    return Err(wrong("a number"));
                }
                let better = if *combine == Combine::Highest {
                    std::cmp::Ordering::Greater
                } else {
                    std::cmp::Ordering::Less
                };
                let replaces = match (numeric(&value), numeric(current)) {
                    (Some(new), Some(old)) => numeric_cmp(new, old) == Some(better),
                    _ => true,
                };
                if replaces {
                    *current = value;
                }
                Ok(true)
            }
            Combine::List => {
                let mut items = current.sequence().map(<[Value]>::to_vec).unwrap_or_default();
                let before = items.len();
                match value.sequence() {
                    Some(more) => items.extend(more.iter().cloned()),
                    None => items.push(value),
                }
                let grew = items.len() > before;
                *current = Value::list(items);
                Ok(grew)
            }
        }
    }

    /// Names a feature that spoke, once.
    fn said(&mut self, label: &str) {
        let label = Value::str(label);
        if !self.said.contains(&label) {
            self.said.push(label);
        }
    }

    fn into_value(mut self) -> Value {
        self.values.insert(SAID.into(), Value::list(self.said));
        Value::dict(self.values)
    }
}
