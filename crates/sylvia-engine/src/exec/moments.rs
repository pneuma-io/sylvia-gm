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

use std::collections::{BTreeMap, BTreeSet};

use super::bridge::StateBridge;
use super::context::ExecutionContext;
use super::error::ExecError;
use super::template::resolve_value;
use crate::expr::value::{numeric, numeric_cmp, Dict, Value};
use crate::expr::{ops, EvalError};
use crate::ruleset::character_features::{
    self, Answer, CharacterFeatures, Combine, HeldBy, Moment, Source, LEVEL, MOMENT_STEP, RECORD_ROOT, ROW,
    SAID, SECTION,
};
use crate::ruleset::resources::ENTITY_ROOT;
use crate::ruleset::runtime_tables::RuntimeTables;
use crate::ruleset::state_kinds::STATE_KIND;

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
        Some(Self::new(character_features::read(runtime.section(SECTION)?).ok()?))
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
}

/// What a holder has through one source: each row's id and level.
type Held = Vec<(String, Option<i64>)>;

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
    let mut gaps = BTreeSet::new();
    let answers = features.at.get(&name).map(Vec::as_slice).unwrap_or_default();
    if let (Some(holder), false) = (holder, answers.is_empty()) {
        let mut given = Dict::new();
        let mut empty = Vec::new();
        let gives = match body.get("gives") {
            Some(Value::Dict(gives)) => Some(gives),
            _ => None,
        };
        for name in moment.gives.keys() {
            let failures = ctx.budget.failures.get();
            let value = match gives.and_then(|gives| gives.get(name)) {
                Some(value) => resolve_value(value, ctx)?,
                None => Value::None,
            };
            if ctx.budget.puts_off(failures) {
                empty.push(name.clone());
            }
            given.insert(name.clone(), value);
        }
        let vars = holder_roots(&holder, ctx.state_bridge.as_deref())?;
        // A text of an answer is a formula by the names an answer has, which the context then holds.
        let shared = ctx.entities.get(STATE_KIND).map(|state| (STATE_KIND.to_owned(), state.clone()));
        let own = (
            std::mem::replace(&mut ctx.params, given),
            std::mem::replace(&mut ctx.vars, vars),
            std::mem::replace(&mut ctx.entities, shared.into_iter().collect()),
            ctx.names.take(),
            ctx.current_tool.clone(),
        );
        let budget = ctx.budget;
        let (answered, _) = budget.with_own_names(|| {
            ctx.mark_empty(empty);
            answer(features, answers, ctx, &mut result)
        });
        (ctx.params, ctx.vars, ctx.entities, ctx.names, ctx.current_tool) = own;
        gaps = answered?;
    }
    // A gap is told at once, because a feature is silent. A tool that refuses gaps is refused when it
    // reads a change that a feature it couldn't work out might have made.
    ctx.give(store_as.as_str(), result.into_value());
    ctx.mark_empty(gaps.iter().map(|change| format!("{store_as}.{change}")));
    Ok(())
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

/// Each of `answers` whose feature the holder has and whose condition holds, into `result`. The
/// context holds only the holder and what the moment gives. Returns the changes that lack a word from
/// a feature that couldn't be worked out.
///
/// An answer that can't be worked out says nothing, the others speak, and the action goes on. It is
/// recorded like any value a rule can't work out (`failed_values.rs`), under the feature's name.
fn answer(
    features: &Features,
    answers: &[(usize, usize)],
    ctx: &mut ExecutionContext<'_>,
    result: &mut Combined<'_>,
) -> Result<BTreeSet<String>, ExecError> {
    let tool = ctx.current_tool.clone();
    let mut gaps = BTreeSet::new();
    // What the holder has through each source, and whether that couldn't all be worked out.
    let mut held: BTreeMap<&str, (Held, bool)> = BTreeMap::new();
    for (feature, answer) in answers {
        let (name, feature) = features.declared.features.get_index(*feature).expect("a declared feature");
        let answer = &feature.answers[*answer];
        let mut level = None;
        let mut unknown = false;
        for by in &feature.held_by {
            let Some(source) = features.declared.sources.get(&by.source) else { continue };
            if !held.contains_key(by.source.as_str()) {
                ctx.current_tool = format!("{tool}, source {}", by.source);
                let failures = ctx.budget.failures.get();
                let rows = rows_held(source, ctx)?;
                held.insert(&by.source, (rows, ctx.budget.puts_off(failures)));
            }
            let (rows, failed) = &held[by.source.as_str()];
            level = meets(by, rows);
            unknown |= failed;
            if level.is_some() {
                break;
            }
        }
        let Some(level) = level else {
            if unknown {
                gaps.extend(answer.changes.keys().cloned());
            }
            continue;
        };
        ctx.vars.insert(LEVEL.into(), Value::Int(level));
        ctx.current_tool = format!("{tool}, feature {name}");
        let failures = ctx.budget.failures.get();
        let changes = worked_out(answer, result.moment, ctx)?;
        if ctx.budget.puts_off(failures) {
            gaps.extend(answer.changes.keys().cloned());
        }
        let mut spoke = false;
        for (change, value) in changes {
            spoke |= result.add(change, value)?;
        }
        if spoke {
            result.said(&feature.label);
        }
    }
    Ok(gaps)
}

/// What an answer changes: nothing when its condition doesn't hold, or when the condition or one of its
/// changes can't be worked out or isn't something the moment takes, which is recorded.
fn worked_out<'a>(
    answer: &'a Answer,
    moment: &Moment,
    ctx: &ExecutionContext<'_>,
) -> Result<Vec<(&'a str, Value)>, ExecError> {
    let before = ctx.budget.failures.get();
    if let Some(when) = &answer.when {
        match ctx.with_eval(|eval| crate::expr::evaluate_condition(when, eval)) {
            Ok(true) => {}
            Ok(false) => return Ok(Vec::new()),
            Err(error) => return not_worked_out(when, error, ctx).map(|()| Vec::new()),
        }
    }
    let mut changes = Vec::with_capacity(answer.changes.len());
    for (change, declared) in &answer.changes {
        let value = resolve_value(&Value::from_json(declared), ctx)?;
        if let Some(reason) = unfit(moment, change, &value) {
            let written = declared.as_str().map_or_else(|| declared.to_string(), str::to_owned);
            ctx.record_failed_value(&written, reason);
        }
        changes.push((change.as_str(), value));
    }
    if ctx.budget.failures.get() != before {
        changes.clear();
    }
    Ok(changes)
}

/// Why the moment can't take `value` for `change`. Null is no change, whatever the moment takes.
fn unfit(moment: &Moment, change: &str, value: &Value) -> Option<String> {
    let Some(combine) = moment.changes.get(change) else {
        return Some(format!("the moment has no change called '{change}'"));
    };
    let wanted = match combine {
        Combine::Any if !matches!(value, Value::Bool(_)) => "true or false",
        Combine::Sum | Combine::Highest | Combine::Lowest if !value.is_number() => "a number",
        _ => return None,
    };
    (*value != Value::None)
        .then(|| format!("the change '{change}' is {wanted}, and the feature gave {}", value.type_name()))
}

/// Records an expression that failed; any other error ends the run.
fn not_worked_out(text: &str, error: EvalError, ctx: &ExecutionContext<'_>) -> Result<(), ExecError> {
    match error {
        EvalError::Expression(error) => {
            ctx.record_failed_value(text, error.message);
            Ok(())
        }
        other => Err(other.into()),
    }
}

/// The level at which the holder meets `by`: 0 when the source has none. `None` when they don't.
fn meets(by: &HeldBy, held: &Held) -> Option<i64> {
    held.iter()
        .filter(|(id, _)| *id == by.id)
        .map(|(_, level)| level.unwrap_or(0))
        .find(|level| by.level.is_none_or(|least| *level >= least))
}

/// The rows of one source. One that can't be worked out, or that is neither a list nor null, has
/// none, and is recorded.
fn rows_held(source: &Source, ctx: &mut ExecutionContext<'_>) -> Result<Held, ExecError> {
    // A lookup by the row (`actor.data.guilds[row.id]`) finds nothing for a holder who has no such
    // entry: they don't have it, and nothing is wrong.
    let evaluate = |expression: &str, ctx: &ExecutionContext<'_>| match ctx
        .with_eval(|eval| crate::expr::evaluate_expression(expression, eval))
    {
        Ok(value) => Ok(value),
        Err(EvalError::Expression(error)) if error.says_nothing_is_there() => Ok(Value::None),
        Err(error) => not_worked_out(expression, error, ctx).map(|()| Value::None),
    };
    let rows = match evaluate(&source.from, ctx)? {
        Value::None => return Ok(Vec::new()),
        Value::List(rows) | Value::Tuple(rows) => rows,
        other => {
            ctx.record_failed_value(&source.from, format!("it is no list but {}", other.type_name()));
            return Ok(Vec::new());
        }
    };
    let mut held = Vec::with_capacity(rows.len());
    for row in rows.iter() {
        ctx.vars.insert(ROW.into(), row.clone());
        let id = match evaluate(&source.id, ctx)? {
            Value::Str(id) => id,
            Value::None => continue,
            other => {
                ctx.record_failed_value(&source.id, format!("the id is no text but {}", other.type_name()));
                continue;
            }
        };
        let level = match &source.level {
            Some(level) => match evaluate(level, ctx)? {
                Value::None => None,
                given => {
                    let whole = whole_number(&given);
                    if whole.is_none() {
                        let reason = format!("the level is no whole number but {}", given.type_name());
                        ctx.record_failed_value(level, reason);
                    }
                    whole
                }
            },
            None => None,
        };
        held.push((id.to_string(), level));
    }
    ctx.vars.shift_remove(ROW);
    Ok(held)
}

/// A level as a whole number; a sheet may have saved 3 as 3.0.
fn whole_number(value: &Value) -> Option<i64> {
    match value {
        Value::Int(whole) => Some(*whole),
        Value::Float(number) => format!("{number:.0}").parse().ok().filter(|_| number.fract() == 0.0),
        _ => None,
    }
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

    /// Combines one feature's value for `change`, which the moment takes ([`unfit`]). Whether it says
    /// anything: null, false for an `any`, 0 for a `sum` and an empty list say nothing.
    fn add(&mut self, change: &str, value: Value) -> Result<bool, ExecError> {
        let (Some(combine), Some(current)) = (self.moment.changes.get(change), self.values.get_mut(change))
        else {
            return Ok(false);
        };
        if value == Value::None {
            return Ok(false);
        }
        match combine {
            Combine::Any => {
                let says = value.truthy();
                if says {
                    *current = Value::Bool(true);
                }
                Ok(says)
            }
            Combine::Sum => {
                *current = ops::add(current, &value)?;
                Ok(value.truthy())
            }
            Combine::Highest | Combine::Lowest => {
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
