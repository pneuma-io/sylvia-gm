//! One tool invocation, from parameters to `ToolResult`.

use super::bridge::StateBridge;
use super::context::{ChoiceControl, Combat, ExecutionContext, Extras, NestedMode, ProcedureExecutor};
use super::effects::execute_effects;
use super::error::ExecError;
use super::failed_values;
use super::feature_use;
use super::snapshots::refresh_entity_snapshots;
use super::spending::{self, BridgeCounts, Ledger, Plan};
use super::template::resolve_wording;
use crate::dice::Dice;
use crate::expr::eval::{evaluate_expression, EvalContext};
use crate::expr::value::{py_eq, Dict, Object, Value};
use crate::expr::ExecutionBudget;
use crate::ruleset::expression_names;
use crate::ruleset::resources::{spends_of, Spend, ENTITY_ROOT};
use crate::ruleset::runtime_tables::{ToolDef, ToolParameter};
use std::collections::BTreeSet;
use std::sync::Arc;
use sylvia_base::yaml::Data;

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResult {
    pub tool_name: String,
    pub success: bool,
    pub context: Dict,
    pub narrative_hooks: Dict,
    pub narrative_directives: Vec<Value>,
    pub error: Option<String>,
    pub failure_kind: Option<String>,
    pub failure_reasons: Vec<String>,
    pub unknown_references: Vec<String>,
    pub logs: Value,
    pub public_context: Option<Value>,
    pub private_random_sampled: bool,
    /// A decided run's cost, paid or not: the cost the player is told, and with a refusal for
    /// what can't be paid, the cost that refused it.
    pub cost: Vec<spending::Cost>,
    /// A refusing precondition's own words for the player (its `reason`), when it declares them:
    /// the first failed precondition's.
    pub player_reason: Option<String>,
    /// What that precondition says answers it (its `opens`): the character's card of choices outside
    /// a level.
    pub player_opens: Option<String>,
}

impl Default for ToolResult {
    fn default() -> Self {
        Self {
            tool_name: String::new(),
            success: true,
            context: Dict::new(),
            narrative_hooks: Dict::new(),
            narrative_directives: Vec::new(),
            error: None,
            failure_kind: None,
            failure_reasons: Vec::new(),
            unknown_references: Vec::new(),
            logs: Value::list(Vec::new()),
            public_context: None,
            private_random_sampled: false,
            cost: Vec::new(),
            player_reason: None,
            player_opens: None,
        }
    }
}

impl ToolResult {
    fn failure(tool_name: &str, error: String, kind: &str) -> Self {
        Self {
            tool_name: tool_name.into(),
            success: false,
            error: Some(error),
            failure_kind: Some(kind.into()),
            logs: Value::list(Vec::new()),
            ..Self::default()
        }
    }

    /// The result as a value, for `store_as`.
    pub fn to_value(&self) -> Value {
        let text = |item: &Option<String>| item.as_deref().map_or(Value::None, Value::str);
        let strings = |items: &[String]| Value::tuple(items.iter().map(|s| Value::str(s.as_str())).collect());
        Value::Object(std::sync::Arc::new(Object {
            class: "ToolResult",
            fields: vec![
                ("tool_name", Value::str(self.tool_name.as_str())),
                ("success", Value::Bool(self.success)),
                ("context", Value::dict(self.context.clone())),
                ("state_changes", Value::list(Vec::new())),
                ("narrative_hooks", Value::dict(self.narrative_hooks.clone())),
                ("narrative_directives", Value::list(self.narrative_directives.clone())),
                ("error", text(&self.error)),
                ("failure_kind", text(&self.failure_kind)),
                ("failure_reasons", strings(&self.failure_reasons)),
                ("unknown_references", strings(&self.unknown_references)),
                ("logs", self.logs.clone()),
                ("available_tools", Value::list(Vec::new())),
                ("public_context", self.public_context.clone().unwrap_or(Value::None)),
                ("private_random_sampled", Value::Bool(self.private_random_sampled)),
            ],
            methods: &[],
        }))
    }
}

/// A loaded value as an execution value. Runtime YAML is JSON once admitted; dates, bytes and
/// sets (which only an unadmitted legacy file could hold) become their `str()`.
pub fn data_value(data: &Data) -> Value {
    match data {
        Data::None => Value::None,
        Data::Bool(flag) => Value::Bool(*flag),
        Data::Int(number) => Value::Int(*number),
        Data::Float(number) => Value::Float(*number),
        Data::Str(text) => Value::str(text.as_str()),
        Data::List(items) => Value::list(items.iter().map(data_value).collect()),
        Data::Tuple(items) => Value::tuple(items.iter().map(data_value).collect()),
        Data::Dict(pairs) => Value::dict(
            pairs
                .iter()
                .map(|(key, item)| (crate::ruleset::data_ops::to_str(key), data_value(item)))
                .collect(),
        ),
        other => Value::str(crate::ruleset::data_ops::to_str(other)),
    }
}

/// One parameter, its fields as execution values.
#[derive(Debug, Clone)]
pub struct ExecParameter {
    pub name: Value,
    pub kind: Value,
    pub resolve: Value,
    pub required: Value,
    pub default: Value,
    pub enum_values: Value,
    pub minimum: Value,
    pub maximum: Value,
    pub min_items: Value,
    pub max_items: Value,
    pub unique_items: Value,
    pub from_state: Value,
}

impl ExecParameter {
    fn from_def(parameter: &ToolParameter) -> Self {
        Self {
            name: data_value(&parameter.name),
            kind: data_value(&parameter.kind),
            resolve: data_value(&parameter.resolve),
            required: data_value(&parameter.required),
            default: data_value(&parameter.default),
            enum_values: data_value(&parameter.enum_values),
            minimum: data_value(&parameter.minimum),
            maximum: data_value(&parameter.maximum),
            min_items: data_value(&parameter.min_items),
            max_items: data_value(&parameter.max_items),
            unique_items: data_value(&parameter.unique_items),
            from_state: data_value(&parameter.from_state),
        }
    }

    fn name_text(&self) -> String {
        self.name.to_str()
    }
}

/// A tool as execution sees it (`ToolDef` with execution values).
#[derive(Debug, Clone)]
pub struct ExecTool {
    pub name: String,
    pub parameters: Vec<ExecParameter>,
    pub pre_conditions: Value,
    pub effects: Value,
    pub range: Value,
    /// What a decided run pays (`exec/spending.rs`).
    pub spends: Option<Vec<Spend>>,
    /// A value that can't be worked out refuses the whole run (`exec/failed_values.rs`).
    pub refuses_failed_values: bool,
}

impl ExecTool {
    pub fn from_def(name: &str, tool: &ToolDef) -> Self {
        Self {
            name: name.to_owned(),
            parameters: tool.parameters.iter().map(ExecParameter::from_def).collect(),
            pre_conditions: data_value(&tool.pre_conditions),
            effects: data_value(&tool.effects),
            range: data_value(&tool.range),
            spends: spends_of(&tool.spends),
            refuses_failed_values: matches!(&tool.failed_values, Data::Str(text) if text == "refuse"),
        }
    }
}

/// What a tool runs inside: the loaded tools, the Ruleset's configuration and definitions,
/// and how a nested call's parameters are prepared.
pub trait ToolHost {
    fn tool(&self, name: &str) -> Option<&ExecTool>;
    fn ruleset_config(&self) -> &Value;
    fn definitions(&self) -> &Value;
    /// The Ruleset's procedures, in order.
    fn procedures(&self) -> &[super::procedures::ExecProcedure] {
        &[]
    }
    /// The parameters a nested `call` passes on (the package host binds state parameters).
    fn nested_parameters(
        &self,
        _tool: &str,
        params: Dict,
        _bridge: Option<&dyn StateBridge>,
    ) -> Result<Dict, ExecError> {
        Ok(params)
    }
    /// The names a tool has ([`expression_names::tool_names`]).
    fn tool_names(&self, _tool: &str) -> Option<Arc<BTreeSet<String>>> {
        None
    }
    /// The names a procedure has ([`expression_names::step_names`]).
    fn procedure_names(&self, _procedure: &str) -> Option<Arc<BTreeSet<String>>> {
        None
    }
    /// The Ruleset's resources and the turn boundaries that refresh them; `None` when it
    /// declares no resources, so nothing is spent or refreshed.
    fn ledger(&self) -> Option<&Ledger> {
        None
    }
    /// What the Ruleset's characters have and do at its moments; `None` when it declares none.
    fn features(&self) -> Option<&super::moments::Features> {
        None
    }
}

fn is_text(value: &Value, text: &str) -> bool {
    matches!(value, Value::Str(value) if &**value == text)
}

/// `value < bound` (`<` or `>`) for a numeric parameter value, with a `TypeError` for a bound
/// that is not a number.
fn below(value: &Value, bound: &Value, less: bool) -> Result<bool, ExecError> {
    let (Some(a), Some(b)) = (crate::expr::value::numeric(value), crate::expr::value::numeric(bound)) else {
        let op = if less { "<" } else { ">" };
        return Err(ExecError::type_error(format!(
            "'{op}' not supported between instances of '{}' and '{}'",
            value.type_name(),
            bound.type_name()
        )));
    };
    let order = crate::expr::value::numeric_cmp(a, b);
    Ok(match order {
        Some(order) => {
            if less {
                order.is_lt()
            } else {
                order.is_gt()
            }
        }
        None => false,
    })
}

fn count_bound(bound: &Value) -> Option<i64> {
    match bound {
        Value::Int(n) => Some(*n),
        Value::Bool(flag) => Some(i64::from(*flag)),
        _ => None,
    }
}

/// Whether an expression reads one of an option check's open inputs: the input itself, or its
/// id (`_<name>_id`). Text that isn't an expression is read for its placeholders.
pub fn reads_open(expression: &str, open: &BTreeSet<String>) -> bool {
    if open.is_empty() {
        return false;
    }
    let roots = expression_names::roots_read(expression)
        .unwrap_or_else(|| expression_names::placeholder_roots(expression));
    any_open(&roots, open)
}

/// Whether a text's `{placeholders}` name one of an option check's open inputs.
fn names_open(text: &str, open: &BTreeSet<String>) -> bool {
    !open.is_empty() && any_open(&expression_names::placeholder_roots(text), open)
}

fn any_open(roots: &BTreeSet<String>, open: &BTreeSet<String>) -> bool {
    open.iter().any(|name| roots.contains(name) || roots.contains(&format!("_{name}_id")))
}

fn validate_params(
    tool: &ExecTool,
    params: &Dict,
    bridge: Option<&dyn StateBridge>,
    unknown: &mut Vec<String>,
    budget: &ExecutionBudget,
) -> Result<Vec<String>, ExecError> {
    let mut errors = Vec::new();
    for parameter in &tool.parameters {
        let name = parameter.name_text();
        let value = params.get(&name).cloned().unwrap_or(Value::None);
        let open = budget.open_inputs.contains(&name);
        let name = budget.input_name(&name);
        if parameter.required.truthy() && (value == Value::None || is_text(&value, "")) {
            if open {
                continue;
            }
            errors.push(format!("{MISSING_INPUT} '{name}'"));
            continue;
        }
        if value == Value::None {
            continue;
        }
        let (kind, resolve) = (&parameter.kind, &parameter.resolve);
        let items_bounds = |items: &[Value], errors: &mut Vec<String>| {
            if let Some(min) = count_bound(&parameter.min_items) {
                if (items.len() as i64) < min {
                    errors.push(format!(
                        "Parameter '{name}' must contain at least {} items",
                        parameter.min_items.to_str()
                    ));
                }
            }
            if let Some(max) = count_bound(&parameter.max_items) {
                if (items.len() as i64) > max {
                    errors.push(format!(
                        "Parameter '{name}' must contain at most {} items",
                        parameter.max_items.to_str()
                    ));
                }
            }
        };
        if is_text(resolve, "entity") {
            match &value {
                Value::Str(id) => {
                    if bridge.is_some_and(|b| !b.entity_exists(id)) {
                        errors.push(format!("Entity '{id}' not found for parameter '{name}'"));
                        unknown.push(id.to_string());
                    }
                }
                _ => errors.push(format!("Parameter '{name}' must be an entity ID string")),
            }
        } else if is_text(resolve, "participant") {
            match &value {
                Value::Str(id) => {
                    if bridge.is_some_and(|b| !b.participant_exists(id)) {
                        errors.push(format!("Participant '{id}' not found for parameter '{name}'"));
                        unknown.push(id.to_string());
                    }
                }
                _ => errors.push(format!("Parameter '{name}' must be a participant ID string")),
            }
        } else if is_text(kind, "string") {
            if !matches!(value, Value::Str(_)) {
                errors.push(format!("Parameter '{name}' must be a string"));
            }
        } else if is_text(kind, "integer") {
            match &value {
                Value::Int(_) => {}
                Value::Float(x) => {
                    if x.fract() != 0.0 || !x.is_finite() {
                        // Not a whole number; JSON parameters are finite.
                        errors.push(format!("Parameter '{name}' must be an integer, got float"));
                    }
                }
                _ => errors.push(format!("Parameter '{name}' must be an integer")),
            }
        } else if is_text(kind, "number") {
            if !matches!(value, Value::Int(_) | Value::Float(_) | Value::Bool(_)) {
                errors.push(format!("Parameter '{name}' must be a number"));
            }
        } else if is_text(kind, "boolean") {
            if !matches!(value, Value::Bool(_)) {
                errors.push(format!("Parameter '{name}' must be a boolean"));
            }
        } else if is_text(kind, "object") {
            if !matches!(value, Value::Dict(_)) {
                errors.push(format!("State parameter '{name}' must be an object"));
            }
        } else if is_text(kind, "enum") {
            let options = match &parameter.enum_values {
                Value::List(items) | Value::Tuple(items) => (**items).clone(),
                _ => Vec::new(),
            };
            if !options.iter().any(|option| py_eq(option, &value)) {
                let mut texts = Vec::new();
                for (index, option) in options.iter().enumerate() {
                    match option {
                        Value::Str(text) => texts.push(text.to_string()),
                        other => {
                            return Err(ExecError::type_error(format!(
                                "sequence item {index}: expected str instance, {} found",
                                other.type_name()
                            )))
                        }
                    }
                }
                errors.push(format!("Parameter '{name}' must be one of: {}", texts.join(", ")));
            }
        } else if is_text(kind, "entity_id_list") {
            match &value {
                Value::List(items) => {
                    let all_strings = items.iter().all(|item| matches!(item, Value::Str(_)));
                    if !all_strings {
                        errors.push(format!("Parameter '{name}' must contain only entity ID strings"));
                    }
                    items_bounds(items, &mut errors);
                    if parameter.unique_items.truthy() && all_strings {
                        let mut seen: Vec<&Value> = Vec::new();
                        for item in items.iter() {
                            if !seen.contains(&item) {
                                seen.push(item);
                            }
                        }
                        if seen.len() != items.len() {
                            errors.push(format!("Parameter '{name}' must contain unique items"));
                        }
                    }
                    if is_text(resolve, "entity_list") {
                        if let Some(bridge) = bridge {
                            for item in items.iter() {
                                if let Value::Str(id) = item {
                                    if !bridge.entity_exists(id) {
                                        errors.push(format!("Entity '{id}' not found in parameter '{name}'"));
                                        unknown.push(id.to_string());
                                    }
                                }
                            }
                        }
                    }
                }
                _ => errors.push(format!("Parameter '{name}' must be a list of entity IDs")),
            }
        } else if is_text(kind, "array") {
            match &value {
                Value::List(items) => {
                    items_bounds(items, &mut errors);
                    if parameter.unique_items.truthy() {
                        let mut seen: Vec<String> = Vec::new();
                        for item in items.iter() {
                            let repr = item.repr();
                            if !seen.contains(&repr) {
                                seen.push(repr);
                            }
                        }
                        if seen.len() != items.len() {
                            errors.push(format!("Parameter '{name}' must contain unique items"));
                        }
                    }
                }
                _ => errors.push(format!("Parameter '{name}' must be a list")),
            }
        }
        if matches!(value, Value::Int(_) | Value::Float(_)) {
            if parameter.minimum != Value::None && below(&value, &parameter.minimum, true)? {
                errors.push(format!("Parameter '{name}' must be at least {}", parameter.minimum.to_str()));
            }
            if parameter.maximum != Value::None && below(&value, &parameter.maximum, false)? {
                errors.push(format!("Parameter '{name}' must be at most {}", parameter.maximum.to_str()));
            }
        }
    }
    Ok(errors)
}

/// Entity snapshots fetched by these parameter names even without a `resolve` (the order
/// they are fetched in is not observable).
const NAMED_ENTITY_PARAMETERS: [&str; 8] =
    ["actor", "against_target", "ally", "attacker", "caster", "entity", "helper", "target"];

// The arguments are the runtime's own parameter lists.
#[expect(
    clippy::too_many_arguments,
    reason = "takes each input separately; not yet grouped into a parameter struct"
)]
pub(super) fn build_context<'a>(
    tool: &ExecTool,
    params: &Dict,
    bridge: Option<&'a mut (dyn StateBridge + 'static)>,
    host: &dyn ToolHost,
    combat: Combat,
    budget: &'a ExecutionBudget,
    dice: &'a mut Dice,
    choice: Option<&'a ChoiceControl>,
    procedure: Option<ProcedureExecutor>,
    mode: NestedMode,
) -> ExecutionContext<'a> {
    let mut ctx = ExecutionContext {
        params: params.clone(),
        vars: Dict::new(),
        entities: Dict::new(),
        ruleset_config: host.ruleset_config().clone(),
        definitions: host.definitions().clone(),
        combat,
        state_bridge: bridge,
        current_tool: tool.name.clone(),
        extras: Extras::default(),
        budget,
        dice,
        choice,
        list_history: Vec::new(),
        procedure_executor: procedure,
        nested_mode: mode,
        names: host.tool_names(&tool.name),
    };
    if let Some(bridge) = ctx.state_bridge.as_deref() {
        if bridge.entity_exists("state") {
            if let Ok(snapshot) = bridge.get_entity("state") {
                ctx.entities.insert("state".into(), snapshot);
            }
        }
    }
    for parameter in &tool.parameters {
        let name = parameter.name_text();
        if parameter.from_state.truthy() {
            if let Some(bridge) = ctx.state_bridge.as_deref_mut() {
                bridge.register_state_parameter(&name, &parameter.from_state.to_str());
            }
        }
        let id = match params.get(&name) {
            Some(Value::Str(id)) if !id.is_empty() => Some(id.to_string()),
            _ => None,
        };
        if is_text(&parameter.resolve, "entity") {
            ctx.extras.entity_parameter_names.insert(name.clone());
            if let (Some(id), Some(bridge)) = (id, ctx.state_bridge.as_deref()) {
                if let Ok(snapshot) = bridge.get_entity(&id) {
                    ctx.entities.insert(id.clone(), snapshot.clone());
                    ctx.vars.insert(name.clone(), snapshot);
                    ctx.vars.insert(format!("_{name}_id"), Value::str(id));
                }
            }
        } else if is_text(&parameter.resolve, "participant") {
            ctx.extras.participant_parameter_names.insert(name.clone());
            if let (Some(id), Some(bridge)) = (id, ctx.state_bridge.as_deref()) {
                if let Ok(snapshot) = bridge.get_participant(&id) {
                    ctx.entities.insert(id.clone(), snapshot.clone());
                    ctx.vars.insert(name.clone(), snapshot);
                    ctx.vars.insert(format!("_{name}_id"), Value::str(id));
                }
            }
        }
    }
    for name in NAMED_ENTITY_PARAMETERS {
        if let (Some(Value::Str(id)), Some(bridge)) = (params.get(name), ctx.state_bridge.as_deref()) {
            if !id.is_empty() && !ctx.entities.contains_key(&**id) {
                if let Ok(snapshot) = bridge.get_entity(id) {
                    ctx.entities.insert(id.to_string(), snapshot);
                }
            }
        }
    }
    let weapons = match &ctx.definitions {
        Value::Dict(map) => map.get("weapons").cloned().unwrap_or_else(|| Value::dict(Dict::new())),
        _ => Value::dict(Dict::new()),
    };
    let weapon = |key: &str| match (params.get(key), &weapons) {
        (Some(Value::Str(name)), Value::Dict(map)) if !name.is_empty() => {
            Some(map.get(&**name).cloned().unwrap_or(Value::None))
        }
        _ => None,
    };
    if let Some(info) = weapon("weapon") {
        let info = if info.truthy() { info } else { Value::dict(Dict::new()) };
        ctx.vars.insert("weapon_info".into(), info);
    }
    if let Some(info) = weapon("offhand_weapon") {
        if info.truthy() {
            ctx.vars.insert("offhand_weapon_info".into(), info);
        }
    }
    ctx
}

/// Puts the distances between the tool's entities into context variables.
fn inject_distance_vars(tool: &ExecTool, params: &Dict, ctx: &mut ExecutionContext<'_>) {
    if !tool.range.truthy() {
        return;
    }
    let field = |key: &str| match &tool.range {
        Value::Dict(map) => map.get(key).cloned().unwrap_or(Value::None),
        _ => Value::None,
    };
    ctx.vars.insert("tool_range_type".into(), field("type"));
    ctx.vars.insert("tool_range_value".into(), field("value"));
    if let (Some(Value::Str(target)), Some(bridge)) = (params.get("target"), ctx.state_bridge.as_deref()) {
        if !target.is_empty() {
            if let Some(Value::Dict(position)) = bridge.get_position(target) {
                if let Some(band) = position.get("band").filter(|band| band.truthy()) {
                    let band = band.clone();
                    ctx.vars.insert("target_band".into(), band);
                    return;
                }
            }
        }
    }
    ctx.vars.insert("target_band".into(), Value::None);
}

/// Every `_narrative_*` variable as text.
fn collect_narrative(ctx: &ExecutionContext<'_>) -> Dict {
    ctx.vars
        .iter()
        .filter_map(|(key, value)| {
            key.strip_prefix("_narrative_").map(|name| {
                (name.to_owned(), Value::str(if value.truthy() { value.to_str() } else { String::new() }))
            })
        })
        .collect()
}

/// The narrative directives variable's items.
fn collect_directives(ctx: &ExecutionContext<'_>) -> Result<Vec<Value>, ExecError> {
    match ctx.vars.get(super::effects::NARRATIVE_DIRECTIVES) {
        None => Ok(Vec::new()),
        Some(Value::List(items) | Value::Tuple(items)) => Ok((**items).clone()),
        Some(Value::Str(text)) => Ok(text.chars().map(|c| Value::str(c.to_string())).collect()),
        Some(Value::Dict(map)) => Ok(map.keys().map(|key| Value::str(key.as_str())).collect()),
        Some(other) => Err(ExecError::type_error(format!("'{}' object is not iterable", other.type_name()))),
    }
}

fn logs(ctx: &ExecutionContext<'_>) -> Value {
    ctx.vars.get("_logs").cloned().unwrap_or_else(|| Value::list(Vec::new()))
}

/// A failure that still reports the context, narrative and logs.
fn failure_with_context(
    ctx: &ExecutionContext<'_>,
    error: String,
    kind: &str,
) -> Result<ToolResult, ExecError> {
    Ok(ToolResult {
        context: ctx.vars.clone(),
        narrative_hooks: collect_narrative(ctx),
        narrative_directives: collect_directives(ctx)?,
        logs: logs(ctx),
        ..ToolResult::failure(&ctx.current_tool, error, kind)
    })
}

/// How the reason begins for an input a tool needs and didn't get: words for whoever gives inputs by name.
pub const MISSING_INPUT: &str = "Missing required parameter";

/// Either a ready context or the result that ends the call before effects run.
pub enum Prepared<'a> {
    Context(Box<ExecutionContext<'a>>),
    Result(Box<ToolResult>),
}

/// Binds the context and checks prerequisites without running effects.
// The arguments are the runtime's own parameter lists.
#[expect(
    clippy::too_many_arguments,
    reason = "takes each input separately; not yet grouped into a parameter struct"
)]
pub fn prepare_tool_context<'a>(
    tool_name: &str,
    params: &Dict,
    host: &dyn ToolHost,
    bridge: Option<&'a mut (dyn StateBridge + 'static)>,
    combat: Combat,
    budget: &'a ExecutionBudget,
    dice: &'a mut Dice,
    choice: Option<&'a ChoiceControl>,
    procedure: Option<ProcedureExecutor>,
    mode: NestedMode,
) -> Result<Prepared<'a>, ExecError> {
    let Some(tool) = host.tool(tool_name) else {
        return Ok(Prepared::Result(Box::new(ToolResult::failure(
            tool_name,
            format!("Tool '{tool_name}' not found."),
            "tool_unavailable",
        ))));
    };
    let mut merged = Dict::new();
    for parameter in &tool.parameters {
        let name = parameter.name_text();
        if !params.contains_key(&name) && (parameter.default != Value::None || !parameter.required.truthy()) {
            merged.insert(name, super::context::deep_copy(&parameter.default));
        }
    }
    for (key, value) in params {
        merged.insert(key.clone(), value.clone());
    }
    let mut unknown = Vec::new();
    let errors = validate_params(tool, &merged, bridge.as_deref(), &mut unknown, budget)?;
    if !errors.is_empty() {
        let mut unique: Vec<String> = Vec::new();
        for id in unknown {
            if !unique.contains(&id) {
                unique.push(id);
            }
        }
        return Ok(Prepared::Result(Box::new(ToolResult {
            unknown_references: unique,
            ..ToolResult::failure(
                tool_name,
                format!("Parameter validation failed: {}", errors.join("; ")),
                "parameter_validation",
            )
        })));
    }
    let mut ctx = build_context(tool, &merged, bridge, host, combat, budget, dice, choice, procedure, mode);
    inject_distance_vars(tool, &merged, &mut ctx);
    // Who has a feature comes before anything the use of it needs.
    if let Some(refused) = feature_use::check(tool_name, host.features(), &mut ctx)? {
        let mut result = failure_with_context(&ctx, refused.error.clone(), "precondition")?;
        result.failure_reasons = vec![refused.error];
        result.player_reason = Some(refused.reason);
        return Ok(Prepared::Result(Box::new(result)));
    }
    let mut failures: Vec<String> = Vec::new();
    let mut player_reason: Option<String> = None;
    let mut player_opens: Option<String> = None;
    let mut evaluation_error: Option<String> = None;
    let conditions = match &tool.pre_conditions {
        Value::List(items) | Value::Tuple(items) => (**items).clone(),
        _ => Vec::new(),
    };
    for condition in &conditions {
        let (expression, template, reason, opens) = match condition {
            Value::Str(text) => (text.to_string(), "Pre-condition failed".to_owned(), None, None),
            Value::Dict(map) => (
                map.get("condition").map_or_else(String::new, Value::to_str),
                map.get("error").map_or_else(|| "Pre-condition failed".to_owned(), Value::to_str),
                map.get("reason").map(Value::to_str),
                map.get("opens").map(Value::to_str),
            ),
            other => {
                return Err(ExecError::Python {
                    class: "AttributeError",
                    message: format!("'{}' object has no attribute 'get'", other.type_name()),
                })
            }
        };
        if reads_open(&expression, &budget.open_inputs) || names_open(&template, &budget.open_inputs) {
            continue;
        }
        match ctx.with_eval(|eval| crate::expr::evaluate_condition(&expression, eval)) {
            Ok(true) => {}
            Ok(false) => {
                let message = resolve_wording(&template, &ctx);
                if failures.is_empty() {
                    player_reason = reason.map(|reason| resolve_wording(&reason, &ctx));
                    player_opens = opens;
                }
                if !failures.contains(&message) && failures.len() < 64 {
                    failures.push(message);
                }
            }
            Err(error) => {
                if evaluation_error.is_none() {
                    evaluation_error = Some(format!("Pre-condition evaluation error: {}", error.message()));
                }
            }
        }
    }
    // A look isn't told no while another condition couldn't be worked out: the answer isn't known.
    let unknown = budget.dry_run.get() && evaluation_error.is_some();
    if !failures.is_empty() && !unknown {
        if evaluation_error.is_some() && failures.len() < 64 {
            failures.push(
                "The Ruleset could not evaluate another precondition. If the declared inputs are complete, report a Ruleset defect."
                    .into(),
            );
        }
        let first = failures[0].clone();
        let mut result = failure_with_context(&ctx, first, "precondition")?;
        result.failure_reasons = failures;
        result.player_reason = player_reason;
        result.player_opens = player_opens;
        return Ok(Prepared::Result(Box::new(result)));
    }
    if let Some(error) = evaluation_error {
        return Ok(Prepared::Result(Box::new(ToolResult::failure(
            tool_name,
            error,
            "precondition_evaluation",
        ))));
    }
    if let Some(ledger) = host.ledger() {
        if let Some(unpaid) = settle(tool, ledger, host, &mut ctx)? {
            let mut result = failure_with_context(&ctx, unpaid.clone(), "precondition")?;
            result.failure_reasons = vec![unpaid];
            result.cost = std::mem::take(&mut ctx.extras.cost);
            return Ok(Prepared::Result(Box::new(result)));
        }
    }
    Ok(Prepared::Context(Box::new(ctx)))
}

/// A count expression over a holder's entity (`actor_state`), as a refresh or refill gives it.
pub fn holder_count(host: &dyn ToolHost) -> impl Fn(&Value, &str) -> Option<i64> + '_ {
    move |holder, expression| {
        let mut vars = Dict::new();
        vars.insert(ENTITY_ROOT.into(), holder.clone());
        let empty = Dict::new();
        let combat = Value::dict(Dict::new());
        let eval = EvalContext {
            params: &empty,
            vars: &vars,
            entities: &empty,
            combat_state: &combat,
            ruleset_config: host.ruleset_config(),
            definitions: host.definitions(),
            budget: None,
            required_inputs: false,
        };
        match evaluate_expression(expression, &eval).ok()? {
            Value::Int(count) => Some(count),
            _ => None,
        }
    }
}

/// The turn boundaries and the cost of a run whose preconditions passed. A fight end refreshes
/// every holder and stops the turns; a turn start refreshes its holder and starts them; both on
/// any run, nested or not. Only a decided run (the outermost: a player's action, a GM call, a
/// queued step, the automatic turn end) pays: its plan's charges are kept for [`execute_tool`],
/// or the player's words for what it can't pay are returned. A run from another tool's effects,
/// a procedure or a trigger is a level deeper and never pays. Nothing here commits.
fn settle(
    tool: &ExecTool,
    ledger: &Ledger,
    host: &dyn ToolHost,
    ctx: &mut ExecutionContext<'_>,
) -> Result<Option<String>, ExecError> {
    let evaluate = holder_count(host);
    let decided = ctx.budget.call_depth.get() == 0;
    let Some(bridge) = ctx.state_bridge.as_deref_mut() else {
        return Ok(None);
    };
    if ctx.budget.dry_run.get()
        && (ledger.ends_fight(&tool.name) || ledger.turn_start.contains_key(&tool.name))
    {
        return Err(ExecError::effect("call", "This effect is unavailable inside a dry run"));
    }
    let mut wrote = false;
    if ledger.ends_fight(&tool.name) {
        for entity in bridge.entity_ids() {
            wrote |= spending::refresh(bridge, &ledger.resources, None, &entity, &evaluate)?;
            wrote |= feature_use::turns_stopped(bridge, &entity)?;
        }
        spending::set_turns_running(bridge, false);
    }
    if let Some(start) = ledger.turn_start.get(&tool.name) {
        if let Some(Value::Str(entity)) = ctx.params.get(&start.holder) {
            if bridge.entity_exists(entity) {
                wrote |=
                    spending::refresh(bridge, &ledger.resources, start.kind.as_deref(), entity, &evaluate)?;
            }
        }
        spending::set_turns_running(bridge, true);
    }
    if wrote {
        refresh_entity_snapshots(ctx)?;
    }
    let (true, Some(spends)) = (decided, &tool.spends) else { return Ok(None) };
    let open = &ctx.budget.open_inputs;
    let holds = |when: &str| {
        if reads_open(when, open) {
            return Ok(None);
        }
        ctx.with_eval(|eval| crate::expr::evaluate_condition(when, eval)).map(Some).map_err(|error| {
            ExecError::ruleset_expression(format!("the cost's condition {when:?}: {}", error.message()))
        })
    };
    let spends = spending::applying(spends, &ctx.params, open, &holds)?;
    let Some(bridge) = ctx.state_bridge.as_deref() else { return Ok(None) };
    let running = spending::turns_running(bridge.combat());
    let counts = BridgeCounts { bridge, evaluate: &evaluate };
    Ok(match spending::plan(&spends, &ledger.resources, &ctx.params, &counts, running)? {
        Plan::Pay { cost, charges } => {
            ctx.extras.charges = charges;
            ctx.extras.cost = cost;
            None
        }
        Plan::Unpaid { cost, short } => {
            ctx.extras.cost = cost;
            Some(spending::unpaid_text(&short))
        }
    })
}

/// Runs one tool. A suspended choice is the only exception that leaves it.
// The arguments are the runtime's own parameter lists.
#[expect(
    clippy::too_many_arguments,
    reason = "takes each input separately; not yet grouped into a parameter struct"
)]
pub fn execute_tool(
    tool_name: &str,
    params: &Dict,
    host: &dyn ToolHost,
    bridge: Option<&mut (dyn StateBridge + 'static)>,
    combat: Combat,
    budget: Option<&ExecutionBudget>,
    dice: &mut Dice,
    choice: Option<&ChoiceControl>,
    procedure: Option<ProcedureExecutor>,
    mode: NestedMode,
) -> Result<ToolResult, ExecError> {
    let local = ExecutionBudget::default();
    let budget = budget.unwrap_or(&local);
    let failures = budget.failures.get();
    let mut ctx = match prepare_tool_context(
        tool_name, params, host, bridge, combat, budget, dice, choice, procedure, mode,
    )? {
        Prepared::Result(result) => return Ok(*result),
        Prepared::Context(ctx) => ctx,
    };
    // A preflight only looks: its run is thrown away and is never the decided one.
    let charges = std::mem::take(&mut ctx.extras.charges);
    if mode != NestedMode::Preflight && !charges.is_empty() {
        if let Some(bridge) = ctx.state_bridge.as_deref_mut() {
            spending::charge(bridge, &charges)?;
        }
        refresh_entity_snapshots(&mut ctx)?;
    }
    if mode != NestedMode::Preflight && !budget.dry_run.get() {
        feature_use::begin(tool_name, host.features(), &mut ctx)?;
    }
    let tool = host.tool(tool_name).expect("prepared tools exist");
    let effects = tool.effects.clone();
    let done = execute_effects(&effects, &mut ctx, host);
    // Before a choice too: the player isn't asked about a run that will be refused.
    if matches!(done, Ok(()) | Err(ExecError::Suspended(_))) {
        if let Some(error) = failed_values::refusal(tool.refuses_failed_values, budget, failures) {
            return Ok(ToolResult::failure(tool_name, error, "value_not_worked_out"));
        }
    }
    match done {
        Ok(()) => {}
        Err(error) if error.passes_through() => return Err(error),
        Err(ExecError::PreCondition { message, unknown_references, .. }) => {
            return Ok(ToolResult {
                unknown_references,
                ..ToolResult::failure(tool_name, message, "precondition")
            });
        }
        Err(error) => {
            return failure_with_context(
                &ctx,
                format!("Effect execution error: {}", error.message()),
                "effect_execution",
            );
        }
    }
    Ok(ToolResult {
        tool_name: tool_name.into(),
        success: true,
        context: ctx.vars.clone(),
        public_context: ctx.extras.published_result.clone(),
        private_random_sampled: ctx.budget.private_random_sampled.get(),
        narrative_hooks: collect_narrative(&ctx),
        narrative_directives: collect_directives(&ctx)?,
        logs: logs(&ctx),
        cost: std::mem::take(&mut ctx.extras.cost),
        ..ToolResult::default()
    })
}
