//! The mutable context one tool invocation carries.

use super::bridge::StateBridge;
use crate::dice::Dice;
use crate::expr::eval::traverse;
use crate::expr::value::{Dict, Value};
use crate::expr::{EvalContext, ExecutionBudget};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

/// A list value's shared storage (its identity).
pub type ListRef = Arc<Vec<Value>>;
use sylvia_domain::authority::MechanicsChoiceRequest;

/// Where the context's combat state lives. A tool is handed the bridge's own combat dict, so
/// writes through the context change state; a caller without a bridge passes its own dict.
///
/// Cloning a `Combat` shares the dict: a procedure whose combat state is its own dict passes
/// that same dict to the procedures it triggers, and their writes reach it. [`Combat::own`]
/// makes a new dict.
#[derive(Debug, Clone)]
pub enum Combat {
    /// The bridge's combat dict.
    Bridge,
    /// A dict of the caller's, shared by every clone.
    Own(Arc<Mutex<Dict>>),
}

impl Combat {
    /// A new combat dict holding `map`.
    pub fn own(map: Dict) -> Self {
        Self::Own(Arc::new(Mutex::new(map)))
    }
}

fn locked(map: &Mutex<Dict>) -> std::sync::MutexGuard<'_, Dict> {
    map.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The runtime's per-call bookkeeping.
#[derive(Debug, Clone, Default)]
pub struct Extras {
    pub published_result: Option<Value>,
    pub entity_parameter_names: BTreeSet<String>,
    pub participant_parameter_names: BTreeSet<String>,
    /// A decided run's cost, planned with its preconditions and taken before its effects.
    pub charges: Vec<super::charges::Charge>,
    /// That cost as the player is told it.
    pub cost: Vec<super::charges::Cost>,
}

/// How a nested `call` runs: as the package runtime's nested executor (the bridge's combat
/// state, the choice control, prepared parameters), as a procedure's nested executor (a copy
/// of the combat state, no choice control), or as a player preflight's nested executor (the
/// parent's combat state itself, parameters as passed, no choice control or procedures).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NestedMode {
    Package,
    Procedure,
    Preflight,
}

/// What an expression that fails at run time gives: its own text, as the engine always did, or a
/// refusal of the call. A ruleset's package chooses; a saved campaign on an older package keeps
/// `KeepText` (compatibility mode) so it still plays.
///
/// A failure is a value field's expression that doesn't parse, one whose name is nothing in
/// scope, or a `{path}` placeholder in text that has no value. In `Refuse` the call fails with
/// a [`super::error::ExecError`] of class `RulesetExpressionError`, before anything is committed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExpressionFailure {
    #[default]
    KeepText,
    Refuse,
}

/// A trigger's depth and the combat state its procedures run against.
#[derive(Debug, Clone)]
pub struct ProcedureExecutor {
    pub depth: usize,
    pub combat: Combat,
}

/// The owner's authorized answer for one suspended package choice, and the answers already
/// given earlier in the same action. Shared by every nested call.
#[derive(Debug)]
pub struct ChoiceControl {
    pub choice_id: String,
    pub option_id: String,
    pub expected_request: MechanicsChoiceRequest,
    pub consumed: Cell<bool>,
    pub prior_answers: Vec<(MechanicsChoiceRequest, String)>,
    pub replayed_answers: Cell<usize>,
}

pub struct ExecutionContext<'a> {
    pub params: Dict,
    pub vars: Dict,
    pub entities: Dict,
    pub ruleset_config: Value,
    pub definitions: Value,
    pub combat: Combat,
    pub state_bridge: Option<&'a mut (dyn StateBridge + 'static)>,
    pub current_tool: String,
    pub extras: Extras,
    pub budget: &'a ExecutionBudget,
    /// The seeded roll stream.
    pub dice: &'a mut Dice,
    /// The owner's answers to suspended package choices.
    pub choice: Option<&'a ChoiceControl>,
    /// Lists changed in place so far, each old list with the one that replaced it (kept alive so
    /// their addresses stay unique while the call runs).
    pub list_history: Vec<(ListRef, ListRef)>,
    pub procedure_executor: Option<ProcedureExecutor>,
    /// How nested calls run.
    pub nested_mode: NestedMode,
    /// What a failed expression gives.
    pub expression_failure: ExpressionFailure,
    /// The `{path}` placeholders text was rendered with that had no value, under
    /// [`ExpressionFailure::Refuse`]; the effect that rendered them fails.
    pub unfilled_placeholders: RefCell<Vec<String>>,
}

/// A deep copy of an execution value: every container rebuilt, so nothing aliases the
/// original.
pub fn deep_copy(value: &Value) -> Value {
    match value {
        Value::List(items) => Value::list(items.iter().map(deep_copy).collect()),
        Value::Tuple(items) => Value::tuple(items.iter().map(deep_copy).collect()),
        Value::Dict(map) => {
            Value::dict(map.iter().map(|(key, item)| (key.clone(), deep_copy(item))).collect())
        }
        other => other.clone(),
    }
}

/// Whether a value is a map's scene, by its shape: `format` 1 and the five parts a scene has.
pub fn is_scene(map: &Dict) -> bool {
    let format_is_one = match map.get("format") {
        Some(Value::Int(1) | Value::Bool(true)) => true,
        Some(Value::Float(number)) => *number == 1.0,
        _ => false,
    };
    format_is_one
        && ["map", "entities", "geometry", "zones", "terrain"].iter().all(|key| map.contains_key(*key))
}

/// Whether every list and dict inside is held from inside only, so that nothing outside could
/// change one of them in place.
fn held_whole(map: &Dict) -> bool {
    map.values().all(plain_or_held)
}

fn plain_or_held(value: &Value) -> bool {
    match value {
        Value::List(items) | Value::Tuple(items) => {
            Arc::strong_count(items) == 1 && items.iter().all(plain_or_held)
        }
        Value::Dict(map) => Arc::strong_count(map) == 1 && map.values().all(plain_or_held),
        Value::Object(_) | Value::Method(_) => false,
        _ => true,
    }
}

fn holds(value: &Value, old: &Arc<Vec<Value>>) -> bool {
    match value {
        Value::List(items) => Arc::ptr_eq(items, old) || items.iter().any(|item| holds(item, old)),
        Value::Tuple(items) => items.iter().any(|item| holds(item, old)),
        Value::Dict(map) => map.values().any(|item| holds(item, old)),
        Value::Object(object) => object.fields.iter().any(|(_, item)| holds(item, old)),
        _ => false,
    }
}

fn holds_dict(value: &Value, old: &Arc<Dict>) -> bool {
    match value {
        Value::Dict(map) => Arc::ptr_eq(map, old) || map.values().any(|item| holds_dict(item, old)),
        Value::List(items) | Value::Tuple(items) => items.iter().any(|item| holds_dict(item, old)),
        Value::Object(object) => object.fields.iter().any(|(_, item)| holds_dict(item, old)),
        _ => false,
    }
}

/// Point every reference to the dict `old` at `new`.
fn repoint_dict(value: &mut Value, old: &Arc<Dict>, new: &Arc<Dict>) {
    if !holds_dict(value, old) {
        return;
    }
    match value {
        Value::Dict(map) if Arc::ptr_eq(map, old) => *value = Value::Dict(new.clone()),
        Value::Dict(map) => Arc::make_mut(map).values_mut().for_each(|item| repoint_dict(item, old, new)),
        Value::List(items) | Value::Tuple(items) => {
            Arc::make_mut(items).iter_mut().for_each(|item| repoint_dict(item, old, new))
        }
        Value::Object(object) => {
            Arc::make_mut(object).fields.iter_mut().for_each(|(_, item)| repoint_dict(item, old, new))
        }
        _ => {}
    }
}

/// Point every reference to `old` at `new` (every alias of a list changed in place).
fn repoint(value: &mut Value, old: &Arc<Vec<Value>>, new: &Arc<Vec<Value>>) {
    if !holds(value, old) {
        return;
    }
    match value {
        Value::List(items) if Arc::ptr_eq(items, old) => *value = Value::List(new.clone()),
        Value::List(items) | Value::Tuple(items) => {
            Arc::make_mut(items).iter_mut().for_each(|item| repoint(item, old, new))
        }
        Value::Dict(map) => Arc::make_mut(map).values_mut().for_each(|item| repoint(item, old, new)),
        Value::Object(object) => {
            Arc::make_mut(object).fields.iter_mut().for_each(|(_, item)| repoint(item, old, new))
        }
        _ => {}
    }
}

impl<'a> ExecutionContext<'a> {
    /// The context's own snapshot of a saved entity: a copy, except that a map's scene in it is
    /// shared when no one can tell. A scene is by far the largest thing a campaign keeps, and
    /// every rule inside a rule takes a snapshot of the state it is in.
    ///
    /// Sharing would show only through a change made in place ([`Self::replace_list`],
    /// [`Self::replace_dict`]): it reaches every holder of the changed list or dict, and two
    /// snapshots taken apart are two holders. So a scene is copied when this context already holds
    /// it from an earlier snapshot, or when anyone holds a part of it.
    pub fn own_snapshot(&self, entity_id: &str, saved: &Value) -> Value {
        let Value::Dict(saved) = saved else { return deep_copy(saved) };
        let copy = |value: &Value| match value {
            Value::Dict(scene) if is_scene(scene) && held_whole(scene) => {
                let others = self.entities.iter().filter(|(id, _)| *id != entity_id).map(|(_, value)| value);
                let held = |value: &Value| holds_dict(value, scene);
                let taken = self.params.values().chain(self.vars.values()).chain(others).any(held)
                    || self.extras.published_result.as_ref().is_some_and(held);
                if taken {
                    deep_copy(value)
                } else {
                    value.clone()
                }
            }
            other => deep_copy(other),
        };
        Value::dict(saved.iter().map(|(key, value)| (key.clone(), copy(value))).collect())
    }

    /// A list changed in place: the new contents replace `old` everywhere the context holds it,
    /// so every alias of that list sees the change.
    pub fn replace_list(&mut self, old: &Arc<Vec<Value>>, items: Vec<Value>) -> Arc<Vec<Value>> {
        let new = Arc::new(items);
        for map in [&mut self.params, &mut self.vars, &mut self.entities] {
            map.values_mut().for_each(|value| repoint(value, old, &new));
        }
        if let Some(published) = self.extras.published_result.as_mut() {
            repoint(published, old, &new);
        }
        self.list_history.push((old.clone(), new.clone()));
        new
    }

    /// A dict changed in place (`clock_tick`): the new contents replace `old` wherever the
    /// context holds it, as for lists.
    pub fn replace_dict(&mut self, old: &Arc<Dict>, contents: Dict) -> Arc<Dict> {
        let new = Arc::new(contents);
        for map in [&mut self.params, &mut self.vars, &mut self.entities] {
            map.values_mut().for_each(|value| repoint_dict(value, old, &new));
        }
        if let Some(published) = self.extras.published_result.as_mut() {
            repoint_dict(published, old, &new);
        }
        new
    }

    /// The list object `list` is now (following its in-place changes).
    pub fn current_list(&self, list: &Arc<Vec<Value>>) -> Arc<Vec<Value>> {
        let mut current = list.clone();
        while let Some((_, next)) = self.list_history.iter().rev().find(|(old, _)| Arc::ptr_eq(old, &current))
        {
            current = next.clone();
        }
        current
    }

    /// The combat state.
    pub fn combat_state(&self) -> Dict {
        match (&self.combat, &self.state_bridge) {
            (Combat::Own(map), _) => locked(map).clone(),
            (Combat::Bridge, Some(bridge)) => bridge.combat().clone(),
            (Combat::Bridge, None) => Dict::new(),
        }
    }

    /// Sets one combat state field.
    pub fn set_combat(&mut self, key: &str, value: Value) {
        match (&mut self.combat, &mut self.state_bridge) {
            (Combat::Own(map), _) => {
                locked(map).insert(key.to_owned(), value);
            }
            (Combat::Bridge, Some(bridge)) => {
                bridge.combat_mut().insert(key.to_owned(), value);
            }
            (Combat::Bridge, None) => {}
        }
    }

    /// Run `f` with the expression evaluator's view of this context.
    pub fn with_eval<T>(&self, f: impl FnOnce(&EvalContext<'_>) -> T) -> T {
        let combat = Value::dict(self.combat_state());
        let eval = EvalContext {
            params: &self.params,
            vars: &self.vars,
            entities: &self.entities,
            combat_state: &combat,
            ruleset_config: &self.ruleset_config,
            definitions: &self.definitions,
            budget: Some(self.budget),
            required_inputs: false,
        };
        f(&eval)
    }

    /// Under [`ExpressionFailure::Refuse`], a refusal naming the `{path}` placeholders rendered
    /// since the last call that had no value; nothing otherwise. Clears them.
    pub fn take_unfilled_placeholders(&self) -> Result<(), super::error::ExecError> {
        let unfilled = std::mem::take(&mut *self.unfilled_placeholders.borrow_mut());
        if unfilled.is_empty() {
            return Ok(());
        }
        let shown: Vec<String> = unfilled.iter().map(|path| format!("{{{path}}}")).collect();
        Err(super::error::ExecError::ruleset_expression(format!(
            "the text's placeholder {} has no value",
            shown.join(", ")
        )))
    }

    /// Parameters (a context variable of the same name wins), context variables, `combat.*`,
    /// `combatants` and `party_members` (through the parameters), entity snapshots, `ruleset.*`
    /// and `definitions.*`.
    pub fn resolve_field(&self, path: &str) -> Value {
        let parts: Vec<&str> = path.split('.').collect();
        let root = parts[0];
        let walk =
            |start: Value, rest: &[&str]| rest.iter().fold(start, |current, part| traverse(&current, part));
        if self.params.contains_key(root) {
            let start = self.vars.get(root).or_else(|| self.params.get(root)).cloned().unwrap_or(Value::None);
            return walk(start, &parts[1..]);
        }
        if let Some(value) = self.vars.get(root) {
            return walk(value.clone(), &parts[1..]);
        }
        if root == "combat" && parts.len() > 1 {
            return walk(Value::dict(self.combat_state()), &parts[1..]);
        }
        if root == "combatants" || root == "party_members" {
            return walk(Value::dict(self.params.clone()), &parts);
        }
        if let Some(entity) = self.entities.get(root) {
            return walk(entity.clone(), &parts[1..]);
        }
        if root == "ruleset" {
            return walk(self.ruleset_config.clone(), &parts[1..]);
        }
        if root == "definitions" {
            return walk(self.definitions.clone(), &parts[1..]);
        }
        Value::None
    }
}
