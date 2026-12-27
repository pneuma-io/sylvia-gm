//! The expression evaluator and its functions.
//!
//! An evaluation reads the execution context (tool parameters, context variables, entity
//! snapshots, combat state, ruleset config and definitions) and gives a value or an error. The
//! error is either an [`ExpressionError`] or an engine error that escapes the evaluator (a
//! `TypeError` from `[1] - [2]`, the budget's `RuntimeError`), because callers that resolve
//! values catch only the former.

use super::collections as coll;
use super::compare::{py_order, Order};
use super::error::ExpressionError;
use super::ops::{self, PowError};
use super::parser::{parse_expression, BinaryOp, Function, Literal, Node, UnaryOp};
use super::text_cache::TextCache;
use super::value::{numeric, py_eq, Dict, Method, Numeric, Value};
use crate::error::{int_range_error, EngineError, ErrorKind};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

// Generated; kept exactly as the generator writes it.
#[rustfmt::skip]
#[path = "attribute_table.rs"]
mod attributes;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum EvalError {
    #[error("{0}")]
    Expression(ExpressionError),
    /// An engine error that escapes the evaluator.
    #[error("{0}")]
    Py(EngineError),
}

impl EvalError {
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::Expression(error) => error.class_name(),
            Self::Py(error) => error.kind.name(),
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Expression(error) => &error.message,
            Self::Py(error) => &error.message,
        }
    }
}

impl From<ExpressionError> for EvalError {
    fn from(error: ExpressionError) -> Self {
        Self::Expression(error)
    }
}

impl From<EngineError> for EvalError {
    fn from(error: EngineError) -> Self {
        Self::Py(error)
    }
}

type EvalResult<T> = Result<T, EvalError>;

fn expression_error(message: impl Into<String>) -> EvalError {
    EvalError::Expression(ExpressionError::new(message))
}

/// The most legs of a route that bring operations of their own. The most found past fifteen
/// creatures is 41.
pub const MAX_ROUTE_LEGS: u64 = 48;
/// What each of them brings: nearly twice the dearest leg measured on bare ground, 1,566 operations
/// (SRD Lite, fifteen hostile creatures that can't see the mover, among four walls).
pub const OPERATIONS_PER_LEG: u64 = 3_000;
/// What each leg brings besides for each zone on the map: the dearest measured, 198 operations (a
/// patch of Difficult Terrain with edges of its own, priced once and walked once), and 30% more.
pub const OPERATIONS_PER_ZONE: u64 = 260;
/// The most a route's legs and the zones they are priced over bring together.
pub const MAX_ROUTE_OPERATIONS: u64 = MAX_ROUTE_LEGS * OPERATIONS_PER_LEG;

/// What walking a leg may take besides its zones: the dearest measured, 1,380, and 30% more, so that a
/// rule can ask something new of every leg.
pub const OPERATIONS_TO_WALK_A_LEG: u64 = 1_800;

/// The most that may be spent on a route of `legs` legs before anything on the map has moved, that is
/// on pricing it. Walking takes [`OPERATIONS_TO_WALK_A_LEG`] and, for the zones, at most a third more
/// than pricing them took (a fifth, measured); both together fit in [`MAX_ROUTE_OPERATIONS`]. So what
/// is priced within this can be walked, and a check, which ends before the walk, refuses what the
/// move would.
pub fn operations_to_price(legs: u64) -> u64 {
    MAX_ROUTE_OPERATIONS.saturating_sub(legs.saturating_mul(OPERATIONS_TO_WALK_A_LEG)) * 3 / 7
}

/// Operations for the legs of a route a spatial search of this action found, on top of the
/// action's own. Only a loop over that route's points that says it goes `along_route` spends them, so
/// the most an action can run is `max_operations + MAX_ROUTE_OPERATIONS`. No ruleset sets them.
#[derive(Debug, Clone, Default)]
pub struct RouteAllowance {
    /// Whether this action has looked for a route.
    sought: Cell<bool>,
    /// The points of the latest route found.
    points: std::cell::RefCell<Option<Value>>,
    /// What the dearest route found has brought, spent or not.
    brought: Cell<u64>,
    left: Cell<u64>,
    walking: Cell<bool>,
    /// Whether anything on the map has moved in this action.
    moved: Cell<bool>,
    /// What the loops that moved nothing have spent, and the loop under way.
    priced: Cell<u64>,
    in_loop: Cell<u64>,
    /// What a leg may take. A loop that is walking spends up to this before it moves.
    a_leg: Cell<u64>,
    /// [`operations_to_price`] the latest route found.
    to_price: Cell<u64>,
    /// The legs of the latest route found, and the zones on its map.
    size: Cell<(u64, u64)>,
}

/// What an action that looked for a route had too little of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// Its own operations, `max_operations`.
    Operations,
    /// What may be spent on pricing the route, [`operations_to_price`].
    Price,
    /// The spatial results one action may store.
    MapRecords,
}

/// How far an action that ran out had come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RanOutAt {
    /// Off the route, before anything on the map had moved.
    BeforeTheMove,
    /// In a loop `along_route`, pricing the route or walking it.
    OnTheRoute,
    /// Off the route, once something on the map had moved.
    AfterTheMove,
}

/// An action that looked for a route and ran out. The player is told to choose a nearer spot, which
/// is no help when the rule itself never ends, so this is what says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RanOut {
    pub limit: Limit,
    pub at: RanOutAt,
    /// The action's own operations used, and the route's.
    pub operations: u64,
    pub route_operations: u64,
    pub legs: u64,
    pub zones: u64,
}

impl RouteAllowance {
    /// A search began, whatever it finds.
    pub fn seek(&self) {
        self.sought.set(true);
    }

    /// Whether this action is a move: it has looked for a route.
    pub fn is_sought(&self) -> bool {
        self.sought.get()
    }

    /// A search found the route through `points`, on a map with so many zones.
    pub fn found(&self, points: &Value, zones: u64) {
        let Value::List(items) = points else { return };
        let legs = (items.len() as u64).saturating_sub(1);
        self.to_price.set(operations_to_price(legs));
        self.size.set((legs, zones));
        let legs = legs.min(MAX_ROUTE_LEGS);
        let a_leg = OPERATIONS_PER_LEG + zones * OPERATIONS_PER_ZONE;
        self.a_leg.set(a_leg);
        let brings = (legs * a_leg).min(MAX_ROUTE_OPERATIONS);
        let more = brings.saturating_sub(self.brought.get());
        self.brought.set(self.brought.get() + more);
        self.left.set(self.left.get() + more);
        *self.points.borrow_mut() = Some(points.clone());
    }

    /// Starts on `list` if it is the route found, and says whether it did: then `arrive` ends it.
    pub fn set_out(&self, list: &Value) -> bool {
        let starts =
            !self.walking.get() && self.points.borrow().as_ref().is_some_and(|points| py_eq(points, list));
        if starts {
            self.walking.set(true);
            self.in_loop.set(0);
        }
        starts
    }

    /// The loop has ended. Whether what is priced so far leaves enough to walk it.
    pub fn arrive(&self) -> bool {
        self.walking.set(false);
        if self.moved.get() {
            return true;
        }
        self.priced.set(self.priced.get() + self.in_loop.get());
        self.priced.get() <= self.to_price.get()
    }

    /// Something on the map moved: from here the route's operations are for walking.
    pub fn moves(&self) {
        self.moved.set(true);
    }

    /// Whether pricing has gone past what [`Self::arrive`] would allow, however the loop ends.
    fn is_too_dear(&self) -> bool {
        let spent = self.priced.get() + self.in_loop.get();
        self.walking.get() && !self.moved.get() && spent >= self.to_price.get() + self.a_leg.get()
    }

    fn spend(&self) -> bool {
        let spends = self.walking.get() && self.left.get() > 0;
        if spends {
            self.left.set(self.left.get() - 1);
            self.in_loop.set(self.in_loop.get() + 1);
        }
        spends
    }
}

/// One operation and call-depth bound for a whole package action. Counters are cells so the
/// evaluator can consume through a shared reference.
#[derive(Debug, Clone)]
pub struct ExecutionBudget {
    pub max_operations: u64,
    pub max_call_depth: u64,
    pub operations: Cell<u64>,
    pub call_depth: Cell<u64>,
    pub private_random_sampled: Cell<bool>,
    pub preflight_only: bool,
    /// Whether a `dry_run` step's `do` is running, at any depth: it may only look.
    pub dry_run: Cell<bool>,
    /// An option's check, before the player picks every input: the inputs still to pick. A
    /// missing one isn't refused, and a precondition or cost that reads one is left to the
    /// check on the pick. Empty for every run that does something.
    pub open_inputs: BTreeSet<String>,
    pub route: RouteAllowance,
    /// Whether the action has gone past a limit.
    pub ran_out: Cell<bool>,
    /// The first limit it went past, if it had looked for a route by then.
    pub ran_out_on: RefCell<Option<RanOut>>,
    /// What a value stands as when it can't be worked out, by its rule and its text. Empty but for
    /// rules that are already published and can't be corrected.
    pub stands_as: StandsAs,
    /// The values the action's rules couldn't work out, nested calls included.
    pub failed_values: RefCell<Vec<FailedValue>>,
    /// How many times a step saved, showed or decided with a value that couldn't be worked out. One
    /// kept in the rule's own `_` name counts when something reads that name.
    pub failures: Cell<u64>,
    /// The running rule's own names whose value couldn't be worked out, or the part of one that
    /// couldn't (`ship.berth`). A list with such an item counts as a whole.
    pub empty_names: RefCell<BTreeSet<String>>,
    /// Whether a tool that declares `failed_values: refuse` refused the run.
    pub refused_failed_value: Cell<bool>,
    /// The running rule's parameters that hold an input of the action itself, passed on unchanged, and
    /// that input's own name. A refusal names the input. Empty in the action's own rule.
    pub input_names: RefCell<BTreeMap<String, String>>,
}

/// Whether `path` is `whole` or a part of it.
pub(crate) fn within(path: &str, whole: &str) -> bool {
    path.strip_prefix(whole).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// The answers of values that can't be worked out, by rule and by the value as its rule writes it.
pub type StandsAs = BTreeMap<String, BTreeMap<String, bool>>;

/// One value a rule couldn't work out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedValue {
    /// The tool or procedure whose step reads it; empty in a character's creation rules.
    pub rule: String,
    /// The value as the ruleset writes it.
    pub value: String,
    pub reason: String,
    /// Whether the step that reads it saves or shows what it makes, or decides what happens. The
    /// player is told of these; a value kept in one of the action's own `_` names is only recorded.
    pub felt: bool,
}

impl Default for ExecutionBudget {
    fn default() -> Self {
        Self {
            max_operations: 20_000,
            max_call_depth: 32,
            operations: Cell::new(0),
            call_depth: Cell::new(0),
            private_random_sampled: Cell::new(false),
            preflight_only: false,
            open_inputs: BTreeSet::new(),
            route: RouteAllowance::default(),
            ran_out: Cell::new(false),
            ran_out_on: RefCell::default(),
            stands_as: StandsAs::new(),
            failed_values: RefCell::default(),
            failures: Cell::new(0),
            empty_names: RefCell::default(),
            refused_failed_value: Cell::new(false),
            dry_run: Cell::new(false),
            input_names: RefCell::default(),
        }
    }
}

impl ExecutionBudget {
    pub fn consume_operation(&self) -> Result<(), EngineError> {
        let too_dear = self.route.is_too_dear();
        if !too_dear && self.route.spend() {
            return Ok(());
        }
        self.operations.set(self.operations.get() + 1);
        if too_dear || self.operations.get() > self.max_operations {
            self.runs_out(if too_dear { Limit::Price } else { Limit::Operations });
            return Err(EngineError::of(
                ErrorKind::RuntimeError,
                "Package runtime operation budget exceeded",
            ));
        }
        Ok(())
    }

    /// The action has gone past `limit`: whatever its rules make of it, it is refused.
    pub(crate) fn runs_out(&self, limit: Limit) {
        if !self.ran_out.replace(true) && self.route.is_sought() {
            let (legs, zones) = self.route.size.get();
            let at = match (limit, self.route.walking.get(), self.route.moved.get()) {
                (Limit::Price, ..) | (_, true, _) => RanOutAt::OnTheRoute,
                (_, false, true) => RanOutAt::AfterTheMove,
                (_, false, false) => RanOutAt::BeforeTheMove,
            };
            *self.ran_out_on.borrow_mut() = Some(RanOut {
                limit,
                at,
                operations: self.operations.get().min(self.max_operations),
                route_operations: self.route.brought.get() - self.route.left.get(),
                legs,
                zones,
            });
        }
    }

    /// Whether the value at `path` (`name`, `name.field`) is, holds or is part of one that couldn't be
    /// worked out.
    pub(crate) fn is_empty_at(&self, path: &str) -> bool {
        let path = path.split('[').next().unwrap_or_default();
        self.empty_names.borrow().iter().any(|empty| within(empty, path) || within(path, empty))
    }

    /// A step or a formula reads the value at `path`.
    pub(crate) fn reads(&self, path: &str) {
        if self.is_empty_at(path) {
            self.failures.set(self.failures.get() + 1);
        }
    }

    /// Whether anything has failed since `before` failures. What did is forgotten here: the caller keeps
    /// the value in a name of the rule's own, which counts once something reads it.
    pub(crate) fn puts_off(&self, before: u64) -> bool {
        self.failures.replace(before) != before
    }

    /// The rule's `name` has a new value, whatever it held before.
    pub(crate) fn given(&self, name: &str) {
        self.empty_names.borrow_mut().retain(|empty| !within(empty, name));
    }

    /// What `run`, a called rule, gives, and the names it left empty. A called rule has its own names, and
    /// parameters that hold the action's `inputs`.
    pub(crate) fn with_own_names<T>(
        &self,
        inputs: BTreeMap<String, String>,
        run: impl FnOnce() -> T,
    ) -> (T, BTreeSet<String>) {
        let callers = (self.empty_names.take(), self.input_names.replace(inputs));
        let given = run();
        self.input_names.replace(callers.1);
        (given, self.empty_names.replace(callers.0))
    }

    /// What a refusal calls the running rule's `parameter`: the name of the action's own input it holds.
    pub(crate) fn input_name(&self, parameter: &str) -> String {
        self.input_names.borrow().get(parameter).cloned().unwrap_or_else(|| parameter.to_owned())
    }

    /// One level deeper, refused past `max_call_depth`.
    pub fn enter_call(&self) -> Result<(), EngineError> {
        self.call_depth.set(self.call_depth.get() + 1);
        if self.call_depth.get() > self.max_call_depth {
            self.call_depth.set(self.call_depth.get() - 1);
            return Err(EngineError::of(ErrorKind::RuntimeError, "Package runtime call depth exceeded"));
        }
        Ok(())
    }

    pub fn leave_call(&self) -> Result<(), EngineError> {
        if self.call_depth.get() < 1 {
            return Err(EngineError::of(ErrorKind::RuntimeError, "Package runtime call depth underflow"));
        }
        self.call_depth.set(self.call_depth.get() - 1);
        Ok(())
    }
}

/// What an expression reads from its execution context.
#[derive(Debug, Clone, Copy)]
pub struct EvalContext<'a> {
    pub params: &'a Dict,
    pub vars: &'a Dict,
    pub entities: &'a Dict,
    /// A dict.
    pub combat_state: &'a Value,
    /// A dict.
    pub ruleset_config: &'a Value,
    /// A dict.
    pub definitions: &'a Value,
    pub budget: Option<&'a ExecutionBudget>,
    /// The dicts under the parameters are a creation calculation's required inputs, where a
    /// missing key is a `FieldNotFoundError` instead of `None`.
    pub required_inputs: bool,
}

/// Successful parses, kept by expression text. An evaluation only reads its tree, so every
/// caller can share one.
static EVALUATION_EXPRESSIONS: TextCache<Arc<Node>> = TextCache::new(1024);

/// Parse, cached. A parse error is not kept, so it is raised again on every call.
pub(crate) fn parsed(expr: &str) -> Result<Arc<Node>, ExpressionError> {
    EVALUATION_EXPRESSIONS.get_or_try(expr, |text| parse_expression(text).map(Arc::new))
}

/// Parse (cached) and evaluate.
pub fn evaluate_expression(expr: &str, ctx: &EvalContext<'_>) -> EvalResult<Value> {
    evaluate(&*parsed(expr)?, ctx)
}

pub fn evaluate_condition(expr: &str, ctx: &EvalContext<'_>) -> EvalResult<bool> {
    Ok(evaluate_expression(expr, ctx)?.truthy())
}

pub fn evaluate(node: &Node, ctx: &EvalContext<'_>) -> EvalResult<Value> {
    match node {
        Node::Literal(literal) => literal_value(literal),
        Node::Field(segments) => field_access(segments, ctx),
        Node::Unary(op, operand) => unary(*op, operand, ctx),
        Node::Binary(op, left, right) => binary(*op, left, right, ctx),
        Node::Call(function, args) => call(*function, args, ctx),
    }
}

fn literal_value(literal: &Literal) -> EvalResult<Value> {
    Ok(match literal {
        Literal::None => Value::None,
        Literal::Bool(flag) => Value::Bool(*flag),
        Literal::Int(int) => Value::Int(int.value.ok_or_else(int_range_error)?),
        Literal::Float(float) => Value::Float(*float),
        Literal::Str(text) => Value::str(text.as_str()),
    })
}

/// The value a field path's first name stands for.
pub fn resolve_root(name: &str, ctx: &EvalContext<'_>) -> Value {
    if let Some(param) = ctx.params.get(name) {
        if let Some(value) = ctx.vars.get(name) {
            return value.clone();
        }
        if let Value::Str(id) = param {
            if let Some(entity) = ctx.entities.get(id.as_ref()) {
                return entity.clone();
            }
        }
        return param.clone();
    }
    if let Some(value) = ctx.vars.get(name) {
        return value.clone();
    }
    if name == "combat" {
        return ctx.combat_state.clone();
    }
    if name == "combatants" || name == "party_members" {
        return Value::None;
    }
    if let Some(entity) = ctx.entities.get(name) {
        return entity.clone();
    }
    match name {
        "ruleset" => ctx.ruleset_config.clone(),
        "definitions" => ctx.definitions.clone(),
        _ => Value::None,
    }
}

/// [`traverse`], except that with `required_inputs` a missing key of a dict is an error. A
/// present key holding null still gives `None`. A `merge(...)` result is a plain dict and so
/// gives `None` for its own missing keys.
pub(crate) fn traverse_required(value: &Value, field: &str, required_inputs: bool) -> EvalResult<Value> {
    if let (true, Value::Dict(map)) = (required_inputs, value) {
        if !map.contains_key(field) {
            return Err(EvalError::Expression(ExpressionError::field_not_found(
                "A required creation input is missing",
            )));
        }
    }
    Ok(traverse(value, field))
}

/// One field of a value, `None` when it has none.
pub(crate) fn traverse(value: &Value, field: &str) -> Value {
    match value {
        Value::None => Value::None,
        Value::Dict(map) => map.get(field).cloned().unwrap_or(Value::None),
        // A list's or tuple's field is never an index.
        Value::List(_) | Value::Tuple(_) => Value::None,
        Value::Object(object) => {
            if let Some((_, field_value)) = object.fields.iter().find(|(name, _)| *name == field) {
                field_value.clone()
            } else if object.methods.contains(&field) {
                Value::Method(Arc::new(Method { owner: value.clone(), name: field.to_owned() }))
            } else {
                // Dunder attributes are not modelled.
                Value::None
            }
        }
        Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_) => {
            let type_name = value.type_name();
            match attributes::ATTRIBUTES.iter().find(|(owner, name, _)| *owner == type_name && *name == field)
            {
                Some((_, _, true)) => {
                    Value::Method(Arc::new(Method { owner: value.clone(), name: field.to_owned() }))
                }
                Some((_, name, false)) => scalar_attribute(value, name),
                None => Value::None,
            }
        }
        Value::Method(_) => Value::None,
    }
}

/// `x.real`, `x.imag`, `x.numerator` and `x.denominator` of a number.
fn scalar_attribute(value: &Value, name: &str) -> Value {
    match (value, name) {
        (Value::Float(float), "real") => Value::Float(*float),
        (Value::Float(_), _) => Value::Float(0.0),
        (_, "imag") => Value::Int(0),
        (_, "denominator") => Value::Int(1),
        (Value::Bool(flag), _) => Value::Int(i64::from(*flag)),
        (other, _) => other.clone(),
    }
}

fn field_access(segments: &[(String, Option<Box<Node>>)], ctx: &EvalContext<'_>) -> EvalResult<Value> {
    let path = || segments.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join(".");
    let mut value = Value::None;
    for (index, (name, index_expr)) in segments.iter().enumerate() {
        value = if index == 0 {
            if let Some(budget) = ctx.budget.filter(|budget| !budget.empty_names.borrow().is_empty()) {
                let indexed = segments.iter().position(|(_, index)| index.is_some());
                let read = &segments[..indexed.map_or(segments.len(), |last| last + 1)];
                budget.reads(&read.iter().map(|(name, _)| name.as_str()).collect::<Vec<_>>().join("."));
            }
            resolve_root(name, ctx)
        } else {
            traverse_required(&value, name, ctx.required_inputs)?
        };
        let Some(index_expr) = index_expr else { continue };
        let idx = evaluate(index_expr, ctx)?;
        let out_of_range = || {
            EvalError::Expression(ExpressionError::field_not_found(format!(
                "Index {} out of range for field '{}'",
                idx.repr(),
                path()
            )))
        };
        value = match &value {
            Value::List(items) | Value::Tuple(items) => {
                let position = sequence_index(&idx, items.len(), "Index must be integer, got", true)?;
                position.map_or_else(|| Err(out_of_range()), |p| Ok(items[p].clone()))?
            }
            Value::Str(text) => {
                let chars: Vec<char> = text.chars().collect();
                let position = sequence_index(&idx, chars.len(), "String index must be integer, got", false)?;
                position.map_or_else(|| Err(out_of_range()), |p| Ok(Value::str(chars[p].to_string())))?
            }
            Value::Dict(map) => {
                let key = match &idx {
                    Value::Str(key) => Some(key.to_string()),
                    Value::Int(_) => None,
                    other => {
                        return Err(expression_error(format!(
                            "Mapping index must be a string or integer, got {}",
                            other.type_name()
                        )))
                    }
                };
                match key.and_then(|key| map.get(&key).cloned()) {
                    Some(found) => found,
                    None => {
                        return Err(EvalError::Expression(ExpressionError::field_not_found(format!(
                            "Mapping key {} is unavailable for field '{}'",
                            idx.repr(),
                            path()
                        ))))
                    }
                }
            }
            Value::None => {
                return Err(EvalError::Expression(ExpressionError::lookup_in_nothing(format!(
                    "Cannot index into {} ({})",
                    value.type_name(),
                    value.repr()
                ))))
            }
            other => {
                return Err(expression_error(format!(
                    "Cannot index into {} ({})",
                    other.type_name(),
                    other.repr()
                )))
            }
        };
    }
    Ok(value)
}

/// The position an index names in a sequence of `len` items (negative from the end), or
/// `None` when it is out of range. A float index is truncated first; a float beyond `i64`
/// can't index anything.
fn sequence_index(idx: &Value, len: usize, message: &str, with_repr: bool) -> EvalResult<Option<usize>> {
    let int = match idx {
        Value::Float(float) => match ops::float_to_int(*float) {
            Ok(int) => int,
            Err(error) if error.message == sylvia_base::text::INT_RANGE_MESSAGE => return Ok(None),
            Err(error) => return Err(error.into()),
        },
        Value::Int(int) => *int,
        Value::Bool(flag) => i64::from(*flag),
        other => {
            let message = if with_repr {
                format!("{message} {} ({})", other.type_name(), other.repr())
            } else {
                format!("{message} {}", other.type_name())
            };
            return Err(expression_error(message));
        }
    };
    let len = i64::try_from(len).expect("sequence length fits in i64");
    let position = if int < 0 { int + len } else { int };
    Ok((0..len).contains(&position).then(|| usize::try_from(position).expect("in range")))
}

fn unary(op: UnaryOp, operand: &Node, ctx: &EvalContext<'_>) -> EvalResult<Value> {
    let value = evaluate(operand, ctx)?;
    match op {
        UnaryOp::Not => Ok(Value::Bool(!value.truthy())),
        UnaryOp::Neg => match &value {
            Value::Bool(_) => {
                Err(expression_error(format!("Cannot negate boolean value ({})", value.repr())))
            }
            Value::Str(_) => Err(expression_error(format!("Cannot negate string value ({})", value.repr()))),
            Value::None => Err(expression_error("Cannot negate null")),
            other => Ok(ops::neg(other)?),
        },
    }
}

/// Arithmetic refuses booleans, strings and null.
fn check_numeric(symbol: &str, left: &Value, right: &Value) -> EvalResult<()> {
    let either = |test: fn(&Value) -> bool| test(left) || test(right);
    if either(|v| matches!(v, Value::Bool(_))) {
        return Err(expression_error(format!("Cannot use '{symbol}' with boolean values")));
    }
    if either(|v| matches!(v, Value::Str(_))) {
        return Err(expression_error(format!("Cannot use '{symbol}' with strings")));
    }
    if either(|v| matches!(v, Value::None)) {
        return Err(expression_error(format!("Cannot use '{symbol}' with null")));
    }
    Ok(())
}

fn is_zero(value: &Value) -> bool {
    match numeric(value) {
        Some(Numeric::Int(int)) => int == 0,
        Some(Numeric::Float(float)) => float == 0.0,
        None => false,
    }
}

fn binary(op: BinaryOp, left: &Node, right: &Node, ctx: &EvalContext<'_>) -> EvalResult<Value> {
    match op {
        BinaryOp::And => {
            let result = evaluate(left, ctx)?.truthy() && evaluate(right, ctx)?.truthy();
            return Ok(Value::Bool(result));
        }
        BinaryOp::Or => {
            let result = evaluate(left, ctx)?.truthy() || evaluate(right, ctx)?.truthy();
            return Ok(Value::Bool(result));
        }
        _ => {}
    }
    let left = evaluate(left, ctx)?;
    let right = evaluate(right, ctx)?;
    let symbol = op.symbol();
    match op {
        BinaryOp::Add => {
            if let (Value::Str(a), Value::Str(b)) = (&left, &right) {
                if a.chars().count() + b.chars().count() > 4096 {
                    return Err(expression_error("Combined text exceeds its bound"));
                }
                return Ok(Value::str(format!("{a}{b}")));
            }
            check_numeric(symbol, &left, &right)?;
            Ok(ops::add(&left, &right)?)
        }
        BinaryOp::Sub => {
            check_numeric(symbol, &left, &right)?;
            Ok(ops::sub(&left, &right)?)
        }
        BinaryOp::Mul => {
            check_numeric(symbol, &left, &right)?;
            Ok(ops::mul(&left, &right)?)
        }
        BinaryOp::FloorDiv => {
            check_numeric(symbol, &left, &right)?;
            if is_zero(&right) {
                return Err(expression_error("Division by zero"));
            }
            Ok(ops::floor_div_int(&left, &right)?)
        }
        BinaryOp::Mod => {
            check_numeric(symbol, &left, &right)?;
            if is_zero(&right) {
                return Err(expression_error("Modulo by zero"));
            }
            Ok(ops::modulo(&left, &right)?)
        }
        BinaryOp::Pow => {
            check_numeric(symbol, &left, &right)?;
            match ops::pow(&left, &right) {
                Ok(value) => Ok(value),
                Err(PowError::Overflow) => Err(expression_error(format!(
                    "Exponentiation overflow: {} ** {}",
                    left.to_str(),
                    right.to_str()
                ))),
                Err(PowError::Raised(error)) => Err(error.into()),
            }
        }
        BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Ge | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Lt => {
            comparison(op, &left, &right).map(Value::Bool)
        }
        BinaryOp::In => membership(&left, &right).map(Value::Bool),
        BinaryOp::NotIn => membership(&left, &right).map(|found| Value::Bool(!found)),
        BinaryOp::Contains => contains(&left, &right).map(Value::Bool),
        BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
    }
}

/// A number as a float, for comparisons.
#[expect(clippy::cast_precision_loss, reason = "an integer meeting a float becomes the nearest float")]
fn as_float(value: &Value) -> Option<f64> {
    match numeric(value)? {
        Numeric::Int(int) => Some(int as f64),
        Numeric::Float(float) => Some(float),
    }
}

fn comparison(op: BinaryOp, left: &Value, right: &Value) -> EvalResult<bool> {
    let symbol = op.symbol();
    match (left, right) {
        (Value::None, Value::None) => return Ok(op == BinaryOp::Eq),
        (Value::None, _) | (_, Value::None) => return Ok(op == BinaryOp::Ne),
        _ => {}
    }
    if matches!(left, Value::Bool(_)) || matches!(right, Value::Bool(_)) {
        if let (Value::Bool(a), Value::Bool(b)) = (left, right) {
            match op {
                BinaryOp::Eq => return Ok(a == b),
                BinaryOp::Ne => return Ok(a != b),
                _ => {}
            }
        }
        let other = if matches!(left, Value::Bool(_)) { right } else { left };
        return Err(expression_error(format!("Cannot compare bool with {}", other.type_name())));
    }
    if matches!(left, Value::Str(_)) || matches!(right, Value::Str(_)) {
        let (Value::Str(a), Value::Str(b)) = (left, right) else {
            return Err(expression_error(format!(
                "Cannot compare {} with {}",
                left.type_name(),
                right.type_name()
            )));
        };
        return match op {
            BinaryOp::Eq => Ok(a == b),
            BinaryOp::Ne => Ok(a != b),
            _ => Err(expression_error(format!("Cannot use '{symbol}' with strings"))),
        };
    }
    let (Some(a), Some(b)) = (as_float(left), as_float(right)) else {
        return Err(expression_error(format!(
            "Cannot compare {} ({}) with {} ({})",
            left.type_name(),
            left.repr(),
            right.type_name(),
            right.repr()
        )));
    };
    Ok(match op {
        BinaryOp::Eq => a == b,
        BinaryOp::Ne => a != b,
        BinaryOp::Ge => a >= b,
        BinaryOp::Le => a <= b,
        BinaryOp::Gt => a > b,
        BinaryOp::Lt => a < b,
        _ => false,
    })
}

/// The `TypeError` hashing a value for a dict lookup raises, if any.
fn unhashable(value: &Value) -> Option<EngineError> {
    match value {
        Value::List(_) | Value::Dict(_) => {
            Some(EngineError::type_error(format!("unhashable type: '{}'", value.type_name())))
        }
        Value::Tuple(items) => items.iter().find_map(unhashable),
        Value::Object(object) => object.fields.iter().find_map(|(_, field)| unhashable(field)),
        _ => None,
    }
}

/// `left in collection`, for a list, tuple or dict on the right.
fn in_collection(left: &Value, collection: &Value) -> EvalResult<Option<bool>> {
    Ok(match collection {
        Value::List(items) | Value::Tuple(items) => Some(items.iter().any(|item| py_eq(item, left))),
        Value::Dict(map) => {
            if let Some(error) = unhashable(left) {
                return Err(error.into());
            }
            Some(matches!(left, Value::Str(key) if map.contains_key(key.as_ref())))
        }
        _ => None,
    })
}

fn membership(left: &Value, right: &Value) -> EvalResult<bool> {
    if matches!(right, Value::None) {
        return Ok(false);
    }
    if let (Value::Str(needle), Value::Str(haystack)) = (left, right) {
        return Ok(haystack.contains(needle.as_ref()));
    }
    in_collection(left, right)?.ok_or_else(|| {
        expression_error(format!("Right operand of 'in' must be a collection, got {}", right.type_name()))
    })
}

fn contains(left: &Value, right: &Value) -> EvalResult<bool> {
    if matches!(left, Value::None) {
        return Ok(false);
    }
    if let (Value::Str(haystack), Value::Str(needle)) = (left, right) {
        return Ok(haystack.contains(needle.as_ref()));
    }
    in_collection(right, left)?.ok_or_else(|| {
        expression_error(format!(
            "Left operand of 'contains' must be a string or collection, got {}",
            left.type_name()
        ))
    })
}

/// A function's parameters, for its arity `TypeError`s, whose wording 0.4.1 set.
struct Signature {
    /// The function name the message reports (`_collection_length` for `len`).
    reported: &'static str,
    parameters: &'static [&'static str],
    /// Whether the call also passes the budget as a keyword argument.
    keyword_only: bool,
}

fn signature(function: Function) -> Signature {
    use Function as F;
    let (reported, parameters, keyword_only): (&'static str, &'static [&'static str], bool) = match function {
        F::Len => ("_collection_length", &["value"], false),
        F::If => ("if", &["condition", "a", "b"], false),
        F::Lookup => ("lookup", &["list", "key", "value", "field", "default"], false),
        F::LookupAll => ("lookup_all", &["list", "key", "value", "field"], false),
        F::Merge => ("_merge_objects", &["original", "changes"], false),
        F::Indices => ("indices", &["stop"], false),
        F::Portion => ("portion", &["value", "start", "stop"], false),
        F::Joined => ("joined", &["first", "second"], false),
        F::Replaced => ("replaced", &["value", "index", "item"], false),
        F::Without => ("without", &["value", "removed"], false),
        F::Occurrences => ("occurrences", &["value", "item"], false),
        F::Text => ("text", &["value"], false),
        F::ValueOr => ("value_or", &["value", "otherwise"], false),
        F::Total => ("total", &["value"], false),
        F::One => ("one", &["value"], false),
        F::Ordered => ("ordered", &["value"], false),
        F::Partitions => ("partitions", &["items", "patterns", "sizes"], true),
        F::Completions => ("completions", &["items", "patterns", "sizes", "universe"], true),
        F::Max | F::Min | F::Abs | F::Floor | F::Ceil => {
            unreachable!("numeric functions check their own arity")
        }
    };
    Signature { reported, parameters, keyword_only }
}

/// The `TypeError` for a call with the wrong number of arguments.
fn arity_error(signature: &Signature, given: usize) -> Option<EngineError> {
    let expected = signature.parameters.len();
    let plural = |n: usize| if n == 1 { "" } else { "s" };
    if given > expected {
        let given_text = if signature.keyword_only {
            format!("{given} positional argument{} (and 1 keyword-only argument) were given", plural(given))
        } else {
            format!("{given} {} given", if given == 1 { "was" } else { "were" })
        };
        return Some(EngineError::type_error(format!(
            "{}() takes {expected} positional argument{} but {given_text}",
            signature.reported,
            plural(expected)
        )));
    }
    if given < expected {
        let missing: Vec<String> =
            signature.parameters[given..].iter().map(|name| format!("'{name}'")).collect();
        // "'a'", "'a' and 'b'", "'a', 'b', and 'c'".
        let names = match missing.as_slice() {
            [only] => only.clone(),
            [first, second] => format!("{first} and {second}"),
            [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
            [] => unreachable!("some are missing"),
        };
        return Some(EngineError::type_error(format!(
            "{}() missing {} required positional argument{}: {names}",
            signature.reported,
            missing.len(),
            plural(missing.len())
        )));
    }
    None
}

fn call(function: Function, args: &[Node], ctx: &EvalContext<'_>) -> EvalResult<Value> {
    let name = function.name();
    if let (Function::If, [condition, yes, no]) = (function, args) {
        return evaluate(if evaluate(condition, ctx)?.truthy() { yes } else { no }, ctx);
    }
    if let (Function::ValueOr, [value, otherwise]) = (function, args) {
        let failures = ctx.budget.map(|budget| budget.failures.get());
        let found = evaluate(value, ctx);
        match &found {
            Ok(Value::None) => {}
            Err(EvalError::Expression(error)) if error.says_nothing_is_there() => {}
            _ => return found,
        }
        // `otherwise` stands in for the empty value, so reading that one was no gap.
        if let (Some(budget), Some(failures)) = (ctx.budget, failures) {
            budget.failures.set(failures);
        }
        return evaluate(otherwise, ctx);
    }
    let values = args.iter().map(|arg| evaluate(arg, ctx)).collect::<EvalResult<Vec<_>>>()?;
    if matches!(function, Function::Max | Function::Min | Function::Abs | Function::Floor | Function::Ceil) {
        for (index, value) in values.iter().enumerate() {
            let position = index + 1;
            match value {
                Value::None => {
                    return Err(expression_error(format!("Argument {position} to {name}() is null")))
                }
                Value::Str(_) => {
                    return Err(expression_error(format!(
                        "Argument {position} to {name}() is a string, expected number"
                    )))
                }
                Value::Bool(_) => {
                    return Err(expression_error(format!(
                        "Argument {position} to {name}() is a boolean, expected number"
                    )))
                }
                _ => {}
            }
        }
    }
    match apply(function, &values, ctx.budget) {
        Ok(value) => Ok(value),
        // The budget's RuntimeError passes through, and so does the 64-bit refusal, which is
        // Sylvia's own and so is not dressed as a call error.
        Err(error) if error.kind == ErrorKind::RuntimeError => Err(error.into()),
        Err(error) if error.message == sylvia_base::text::INT_RANGE_MESSAGE => Err(error.into()),
        Err(error) => Err(expression_error(format!("Error calling {name}(): {}", error.message))),
    }
}

fn apply(function: Function, args: &[Value], budget: Option<&ExecutionBudget>) -> Result<Value, EngineError> {
    use Function as F;
    match function {
        F::Max => extreme(args, Order::Gt, "max"),
        F::Min => extreme(args, Order::Lt, "min"),
        F::Abs => {
            let [value] = args else {
                return Err(EngineError::type_error(format!(
                    "abs() takes exactly one argument ({} given)",
                    args.len()
                )));
            };
            match value {
                Value::Int(int) => int.checked_abs().map(Value::Int).ok_or_else(int_range_error),
                Value::Float(float) => Ok(Value::Float(float.abs())),
                other => Err(EngineError::type_error(format!(
                    "bad operand type for abs(): '{}'",
                    other.type_name()
                ))),
            }
        }
        F::Floor | F::Ceil => {
            let [value] = args else {
                return Err(EngineError::type_error(format!(
                    "math.{}() takes exactly one argument ({} given)",
                    function.name(),
                    args.len()
                )));
            };
            match value {
                Value::Int(int) => Ok(Value::Int(*int)),
                Value::Float(float) => {
                    let rounded = if function == F::Floor { float.floor() } else { float.ceil() };
                    ops::float_to_int(rounded).map(Value::Int)
                }
                other => {
                    Err(EngineError::type_error(format!("must be real number, not {}", other.type_name())))
                }
            }
        }
        _ => {
            if let Some(error) = arity_error(&signature(function), args.len()) {
                return Err(error);
            }
            match (function, args) {
                (F::Len, [value]) => match value {
                    Value::List(items) | Value::Tuple(items) => Ok(Value::Int(len(items.len()))),
                    Value::Dict(map) => Ok(Value::Int(len(map.len()))),
                    Value::Str(text) => Ok(Value::Int(len(text.chars().count()))),
                    _ => Err(EngineError::type_error("len() requires an array, object or string")),
                },
                (F::Lookup, [list, key, value, field, default]) => {
                    coll::lookup(list, key, value, field, default)
                }
                (F::LookupAll, [list, key, value, field]) => coll::lookup_all(list, key, value, field),
                (F::Merge, [Value::Dict(original), Value::Dict(changes)]) => {
                    let mut merged = (**original).clone();
                    for (key, value) in changes.iter() {
                        merged.insert(key.clone(), value.clone());
                    }
                    Ok(Value::dict(merged))
                }
                (F::Merge, _) => Err(EngineError::value("merge requires two objects")),
                (F::Indices, [stop]) => coll::indices(stop),
                (F::Portion, [value, start, stop]) => coll::portion(value, start, stop),
                (F::Joined, [first, second]) => coll::joined(first, second),
                (F::Replaced, [value, index, item]) => coll::replaced(value, index, item),
                (F::Without, [value, removed]) => coll::without(value, removed),
                (F::Occurrences, [value, item]) => coll::occurrences(value, item),
                (F::Text, [value]) => coll::text(value),
                (F::Total, [value]) => coll::total(value),
                (F::One, [value]) => Ok(coll::one(value)),
                (F::Ordered, [value]) => coll::ordered(value),
                (F::Partitions, [items, patterns, sizes]) => coll::partitions(items, patterns, sizes, budget),
                (F::Completions, [items, patterns, sizes, universe]) => {
                    coll::completions(items, patterns, sizes, universe, budget)
                }
                _ => unreachable!("arity checked"),
            }
        }
    }
}

fn len(count: usize) -> i64 {
    i64::try_from(count).expect("length fits in i64")
}

/// `max(...)` / `min(...)`: one argument is iterated, several are compared; the first of equal
/// extremes wins.
fn extreme(args: &[Value], order: Order, name: &str) -> Result<Value, EngineError> {
    let items: Vec<Value> = match args {
        [] => {
            return Err(EngineError::type_error(format!("{name} expected at least 1 argument, got 0")));
        }
        [single] => match single {
            Value::List(items) | Value::Tuple(items) => items.to_vec(),
            Value::Dict(map) => map.keys().map(|key| Value::str(key.as_str())).collect(),
            Value::Str(text) => text.chars().map(|c| Value::str(c.to_string())).collect(),
            other => {
                return Err(EngineError::type_error(format!(
                    "'{}' object is not iterable",
                    other.type_name()
                )))
            }
        },
        many => many.to_vec(),
    };
    let mut iter = items.into_iter();
    let Some(mut best) = iter.next() else {
        return Err(EngineError::value(format!("{name}() iterable argument is empty")));
    };
    for item in iter {
        if py_order(order, &item, &best)? {
            best = item;
        }
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eval_with(vars: Dict, expr: &str) -> EvalResult<Value> {
        let (empty, none) = (Dict::new(), Value::None);
        let ctx = EvalContext {
            params: &empty,
            vars: &vars,
            entities: &empty,
            combat_state: &none,
            ruleset_config: &none,
            definitions: &none,
            budget: None,
            required_inputs: false,
        };
        evaluate_expression(expr, &ctx)
    }

    #[test]
    fn nan_membership_compares_by_value() {
        // `in` doesn't find a NaN by identity: it compares by value, and a NaN equals nothing.
        let mut vars = Dict::new();
        vars.insert("_nan".into(), Value::Float(f64::NAN));
        vars.insert("_l".into(), Value::list(vec![Value::Float(f64::NAN)]));
        assert_eq!(eval_with(vars, "_nan in _l"), Ok(Value::Bool(false)));
    }

    #[test]
    fn if_works_out_only_the_value_it_gives() {
        let vars = Dict::from([("_hands".into(), Value::Int(2)), ("_none".into(), Value::None)]);
        let value = |text: &str| eval_with(vars.clone(), text);
        assert_eq!(value("if(_hands > 1, _hands + 1, _none + 1)"), Ok(Value::Int(3)));
        assert_eq!(value("if(_none == null, 1, _none + 1)"), Ok(Value::Int(1)));
        assert_eq!(value("if(false, _none + 1, if(true, 'a', _none + 1))"), Ok(Value::str("a")));
        // Taken, the same value fails, and so does a condition that can't be worked out.
        assert!(value("if(_none == null, _none + 1, 1)").is_err());
        assert!(value("if(_none + 1, 1, 1)").is_err());
    }

    #[test]
    fn if_judges_its_condition_as_a_steps_condition_is_judged() {
        let vars = Dict::from([
            ("_list".into(), Value::list(Vec::new())),
            ("_map".into(), Value::dict(Dict::new())),
        ]);
        for text in ["null", "false", "true", "0", "0.0", "1", "''", "'0'", "_list", "_map", "not _list"] {
            let judged = eval_with(vars.clone(), &format!("if({text}, true, false)"));
            let condition = eval_with(vars.clone(), text).map(|value| Value::Bool(value.truthy()));
            assert_eq!(judged, condition, "{text}");
        }
    }

    #[test]
    fn huge_powers_and_literals_are_refused() {
        let mut vars = Dict::new();
        vars.insert("_max".into(), Value::Int(i64::MAX));
        let refused = |result: EvalResult<Value>| matches!(result, Err(EvalError::Py(error)) if error.message == sylvia_base::text::INT_RANGE_MESSAGE);
        assert!(refused(eval_with(vars.clone(), "7 ** _max")));
        assert!(refused(eval_with(vars.clone(), "99999999999999999999 > 1")));
        vars.insert("_pair".into(), Value::list(vec![Value::Int(i64::MAX), Value::Int(1)]));
        assert!(refused(eval_with(vars, "total(_pair)")));
    }
}
