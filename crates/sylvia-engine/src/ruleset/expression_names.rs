//! The names a tool's expressions and `{placeholders}` read, against what the tool has in scope
//! when it runs. A name nothing provides reads as nothing: a value field that reads no other name
//! keeps its own text, a condition reads it as `None`, and a placeholder leaves a gap in the text the
//! player or the GM sees.
//!
//! A tool's scope, as the executor builds it (`exec/tool.rs`, `exec/effects.rs`):
//! - its declared parameters, `_<name>_id` for each entity or participant parameter, and every
//!   input a calling tool passes it (the executor keeps undeclared inputs), and, for a
//!   `character_building` flow's apply tool, the answers the engine passes it;
//! - every name the tool writes anywhere: a `store_as`, a dot-less `set`, `increment` or
//!   `decrement` field, a loop's `as`, a list it pushes to, and what a call exports to it;
//! - every private (`_`) name, when the tool writes a field whose whole name is a
//!   `{placeholder}` or starts with `_` (restoring saved variables by name), or a call exports
//!   everything from a tool that does: which names those are is data, not text;
//! - the names the engine provides ([`ENGINE_NAMES`], [`ENGINE_PREFIXES`]).
//!
//! The check doesn't follow the order of steps or branches: a name written anywhere in the tool
//! counts as in scope everywhere in it. Two places are left out, and why:
//! - inside an `aoe` step, every field of the creature in the area is a variable, so any name may
//!   be in scope;
//! - a procedure's context is whatever its trigger passes, and the app passes some itself, so it
//!   is not declared; a rule for it waits for procedures to declare their context.

use super::authoring_shape::EVALUATED_VALUE_FIELDS;
use super::character_features::{CharacterFeatures, MOMENT_STEP, SAID};
use super::data_ops::to_str;
use crate::expr::parser::{parse_expression, BinaryOp, Node};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sylvia_base::yaml::Data;

/// Names the executor gives every tool: the combat state and its lists, the state entity, the
/// ruleset's configuration and definitions, the weapon and range values, the handlers' own
/// variables, and each handler's default `store_as` and loop variable.
pub const ENGINE_NAMES: &[&str] = &[
    "combat",
    "combatants",
    "party_members",
    "state",
    "ruleset",
    "definitions",
    "weapon_info",
    "offhand_weapon_info",
    "tool_range_type",
    "tool_range_value",
    "target_band",
    "_damage_amount",
    "_aoe_target",
    "_current_scene",
    "_current_scene_name",
    "_deferred_calls",
    "_item",
    "_roll_result",
    "_save_result",
    "_pool_result",
    "_reroll_result",
    "_hunger_result",
    "_table_result",
    "_random_table_result",
    "_popped",
];

/// The engine's names that hold a whole table or list, so nothing can be subtracted from one.
pub const TABLES: &[&str] = &["state", "combat", "ruleset", "definitions", "combatants", "party_members"];

/// Prefixes of names the executor gives a tool: `set_flag`'s flags and the clocks.
pub const ENGINE_PREFIXES: &[&str] = &["_flag_", "_clock_"];

/// In a tool's written names: the tool may write any private name (see the module notes).
const ANY_PRIVATE: &str = "_*";

/// One name read that nothing provides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownName {
    /// The ruleset check's rule for it, one of the three below.
    pub code: &'static str,
    /// The runtime path of the text that reads it.
    pub path: String,
    pub name: String,
    pub message: String,
}

/// The rule for a name an expression reads.
pub const EXPRESSION_NAME_UNKNOWN: &str = "runtime_expression_name_unknown";
/// The rule for a word with hyphens that reads as a subtraction because each part is a name.
pub const HYPHENATED_WORD_READS_NAMES: &str = "runtime_hyphenated_word_reads_names";
/// The rule for a name a `{placeholder}` reads.
pub const PLACEHOLDER_NAME_UNKNOWN: &str = "runtime_placeholder_name_unknown";

/// Every name a tool's value fields, conditions and placeholders read that nothing in its scope
/// provides, in tool order. `ruleset` is the runtime with its parameter declarations resolved.
pub fn unknown_names(ruleset: &Data) -> Vec<UnknownName> {
    names_unknown(ruleset, true)
}

/// The rule for a name a call asks the tool it calls for.
pub const EXPORT_NAME_UNKNOWN: &str = "runtime_export_name_unknown";

/// What the calls of a runtime ask of the tools they call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exports {
    /// The names asked for that the called tool never has, in tool order. The engine refuses such a
    /// call every time it runs.
    pub unknown: Vec<UnknownName>,
    /// The calls that ask for a name this can't decide: the called tool may write any private name
    /// (see the module notes).
    pub undecided: usize,
}

/// Every name an `export_context` asks for that the called tool has no parameter, passed input,
/// variable or engine value for. A name the tool writes on some path counts as one it has.
pub fn exports(ruleset: &Data) -> Exports {
    let mut written = BTreeMap::new();
    let mut exports = Exports::default();
    each_call(ruleset, &mut |call| {
        let Some(Data::Dict(asked)) = call.effect.get_str("export_context") else { return };
        let mut scope = declared(call.definition);
        scope.extend(call.passed.iter().map(|(key, _)| to_str(key)));
        scope.extend(writes(call.callee, call.tools, &mut written, &mut BTreeSet::new()));
        let any_private = scope.contains(ANY_PRIVATE);
        let mut undecided = false;
        for (variable, source) in asked {
            let Data::Str(source) = source else { continue };
            if scope.contains(source) || engine_gives(source) {
                continue;
            }
            if any_private && source.starts_with('_') {
                undecided = true;
                continue;
            }
            exports.unknown.push(UnknownName {
                code: EXPORT_NAME_UNKNOWN,
                path: format!("{}.export_context.{}", call.path, to_str(variable)),
                name: source.clone(),
                message: format!(
                    "the call asks '{}' for '{source}', which that tool never sets, so the call is refused \
                     every time it runs",
                    call.callee
                ),
            });
        }
        exports.undecided += usize::from(undecided);
    });
    exports
}

/// The rule for an input a call leaves out.
pub const CALL_INPUT_MISSING: &str = "runtime_call_input_missing";

/// Every input a call leaves out that the called tool requires, in tool order. An input with a
/// default, or one the tool reads from the campaign's state, is filled in and may be left out.
pub fn missing_inputs(ruleset: &Data) -> Vec<UnknownName> {
    let mut missing = Vec::new();
    each_call(ruleset, &mut |call| {
        let Some(Data::List(parameters)) = call.definition.get_str("parameters") else { return };
        for parameter in parameters {
            let Some(Data::Str(name)) = parameter.get_str("name") else { continue };
            let given = |key: &str| !matches!(parameter.get_str(key), None | Some(Data::None));
            let optional = matches!(parameter.get_str("required"), Some(Data::Bool(false)));
            let passed = call.passed.iter().any(|(key, _)| to_str(key) == *name);
            if passed || optional || given("default") || given("from_state") {
                continue;
            }
            missing.push(UnknownName {
                code: CALL_INPUT_MISSING,
                path: call.path.to_owned(),
                name: name.clone(),
                message: format!(
                    "the call leaves out '{name}', which '{}' requires, so the call is refused every time \
                     it runs",
                    call.callee
                ),
            });
        }
    });
    missing
}

/// One `call` step of a tool, to a tool that exists. A call to one that doesn't is another rule's.
struct Call<'a> {
    effect: &'a Data,
    /// The step's runtime path.
    path: &'a str,
    callee: &'a str,
    definition: &'a Data,
    /// The inputs the step passes.
    passed: &'a [(Data, Data)],
    tools: &'a BTreeMap<&'a str, &'a Data>,
}

fn each_call(ruleset: &Data, visit: &mut dyn FnMut(&Call<'_>)) {
    let Some(Data::Dict(tools)) = ruleset.get_str("tools") else { return };
    let tools: Vec<(String, &Data)> = tools
        .iter()
        .filter(|(_, tool)| matches!(tool, Data::Dict(_)))
        .map(|(name, tool)| (to_str(name), tool))
        .collect();
    let by_name: BTreeMap<&str, &Data> = tools.iter().map(|(name, tool)| (name.as_str(), *tool)).collect();
    for (name, tool) in &tools {
        each_effect_at(tool.get_str("effects"), &format!("$.tools.{name}.effects"), &mut |effect, path| {
            let Some((callee, params)) = call_of(effect) else { return };
            let Some(definition) = by_name.get(callee.as_str()) else { return };
            let passed: &[(Data, Data)] = match params {
                Some(Data::Dict(params)) => params,
                _ => &[],
            };
            visit(&Call { effect, path, callee: &callee, definition, passed, tools: &by_name });
        });
    }
}

/// A tool that has every private name in scope, and what that leaves unchecked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnyPrivate {
    pub tool: String,
    /// The templated fields the tool writes that can render as a variable's name.
    pub templated: Vec<String>,
    /// The tools a call exports everything from that have every private name in scope.
    pub exported_from: Vec<String>,
    /// The reads nothing would provide if the tool had only the names it writes by name.
    pub covered: Vec<UnknownName>,
}

/// Every tool that has every private name in scope (see the module notes), by name.
pub fn any_private(ruleset: &Data) -> Vec<AnyPrivate> {
    let Some(Data::Dict(tools)) = ruleset.get_str("tools") else { return Vec::new() };
    let by_name: BTreeMap<String, &Data> = tools
        .iter()
        .filter(|(_, tool)| matches!(tool, Data::Dict(_)))
        .map(|(name, tool)| (to_str(name), tool))
        .collect();
    let borrowed: BTreeMap<&str, &Data> = by_name.iter().map(|(name, tool)| (name.as_str(), *tool)).collect();
    let mut written = BTreeMap::new();
    let open: Vec<String> = by_name
        .keys()
        .filter(|name| writes(name, &borrowed, &mut written, &mut BTreeSet::new()).contains(ANY_PRIVATE))
        .cloned()
        .collect();
    let checked = names_unknown(ruleset, true);
    let mut covered: BTreeMap<String, Vec<UnknownName>> = BTreeMap::new();
    for unknown in names_unknown(ruleset, false) {
        if !checked.contains(&unknown) {
            let tool =
                unknown.path.trim_start_matches("$.tools.").split(['.', '[']).next().unwrap_or_default();
            covered.entry(tool.to_owned()).or_default().push(unknown);
        }
    }
    open.into_iter()
        .map(|tool| {
            let mut templated = Vec::new();
            let mut exported_from = Vec::new();
            each_effect(by_name[&tool].get_str("effects"), &mut |effect| {
                for handler in ["set", "increment", "decrement"] {
                    if let Some(Data::Str(field)) =
                        effect.get_str(handler).and_then(|body| body.get_str("field"))
                    {
                        if field.contains('{') && may_name_a_variable(field) && !templated.contains(field) {
                            templated.push(field.clone());
                        }
                    }
                }
                if matches!(effect.get_str("export_context"), Some(Data::Str(all)) if all == "*") {
                    if let Some((callee, _)) = call_of(effect) {
                        if written.get(&callee).is_some_and(|names| names.contains(ANY_PRIVATE))
                            && !exported_from.contains(&callee)
                        {
                            exported_from.push(callee);
                        }
                    }
                }
            });
            AnyPrivate { covered: covered.remove(&tool).unwrap_or_default(), tool, templated, exported_from }
        })
        .collect()
}

/// The names each tool has when it runs, by which a value's text is a formula or plain text
/// (`exec/failed_values.rs`): its scope (see the module notes) and every name it compares. A name it
/// sets only by working the name out isn't one of them, unless it is also compared. `ruleset` is the
/// runtime with its parameter declarations resolved.
pub fn tool_names(ruleset: &Data) -> BTreeMap<String, Arc<BTreeSet<String>>> {
    let Some(Data::Dict(tools)) = ruleset.get_str("tools") else { return BTreeMap::new() };
    let tools: Vec<(String, &Data)> = tools
        .iter()
        .filter(|(_, tool)| matches!(tool, Data::Dict(_)))
        .map(|(name, tool)| (to_str(name), tool))
        .collect();
    let by_name: BTreeMap<&str, &Data> = tools.iter().map(|(name, tool)| (name.as_str(), *tool)).collect();
    let mut passed = passed_inputs(&tools);
    for apply in super::character_building::apply_tools(ruleset) {
        passed.entry(apply).or_default().extend(super::character_building::APPLY_INPUTS.map(String::from));
    }
    let mut written = BTreeMap::new();
    tools
        .iter()
        .map(|(name, tool)| {
            let mut names = declared(tool);
            names.extend(passed.remove(name).into_iter().flatten());
            names.extend(writes(name, &by_name, &mut written, &mut BTreeSet::new()));
            names.remove(ANY_PRIVATE);
            compared(tool, &mut names);
            (name.clone(), Arc::new(names))
        })
        .collect()
}

/// The names a list of steps outside any tool sets or compares: a procedure's, or a character's
/// creation rules'.
pub fn step_names(steps: &Data) -> BTreeSet<String> {
    let alone = Data::Dict(vec![(Data::Str("effects".into()), steps.clone())]);
    let tools = BTreeMap::from([("", &alone)]);
    let mut names = writes("", &tools, &mut BTreeMap::new(), &mut BTreeSet::new());
    names.remove(ANY_PRIVATE);
    compared(steps, &mut names);
    names
}

/// The names the texts of `value` compare with something (`x == null`), at any depth.
fn compared(value: &Data, names: &mut BTreeSet<String>) {
    fn sides(node: &Node, names: &mut BTreeSet<String>) {
        use BinaryOp::{Eq, Ge, Gt, Le, Lt, Ne};
        match node {
            Node::Binary(Eq | Ne | Ge | Le | Gt | Lt, left, right) => {
                field_roots(left, names);
                field_roots(right, names);
            }
            Node::Binary(_, left, right) => {
                sides(left, names);
                sides(right, names);
            }
            Node::Unary(_, operand) => sides(operand, names),
            Node::Call(_, arguments) => arguments.iter().for_each(|argument| sides(argument, names)),
            Node::Literal(_) | Node::Field(_) => {}
        }
    }
    match value {
        Data::Str(text) if text.contains(['=', '<', '>']) => {
            if let Ok(node) = parse_expression(text) {
                sides(&node, names);
            }
        }
        Data::List(items) => items.iter().for_each(|item| compared(item, names)),
        Data::Dict(items) => items.iter().for_each(|(_, item)| compared(item, names)),
        _ => {}
    }
}

fn names_unknown(ruleset: &Data, any_private: bool) -> Vec<UnknownName> {
    let Some(Data::Dict(tools)) = ruleset.get_str("tools") else { return Vec::new() };
    let tools: Vec<(String, &Data)> = tools
        .iter()
        .filter(|(_, tool)| matches!(tool, Data::Dict(_)))
        .map(|(name, tool)| (to_str(name), tool))
        .collect();
    let by_name: BTreeMap<&str, &Data> = tools.iter().map(|(name, tool)| (name.as_str(), *tool)).collect();
    let mut passed = passed_inputs(&tools);
    for apply in super::character_building::apply_tools(ruleset) {
        passed.entry(apply).or_default().extend(super::character_building::APPLY_INPUTS.map(String::from));
    }
    for (_, action) in super::character_building::action_tools(ruleset) {
        passed.entry(action).or_default().extend(super::character_building::ACTION_INPUTS.map(String::from));
    }
    let features = super::character_features::declared(ruleset);
    let mut written = BTreeMap::new();
    let mut found = Vec::new();
    for (name, tool) in &tools {
        let mut scope = declared(tool);
        scope.extend(passed.get(name.as_str()).into_iter().flatten().cloned());
        scope.extend(writes(name, &by_name, &mut written, &mut BTreeSet::new()));
        if !any_private {
            scope.remove(ANY_PRIVATE);
        }
        let uses = features.as_ref().and_then(|features| features.uses.as_ref());
        if uses.is_some_and(|uses| uses.tool == *name) {
            scope.insert(super::character_features::USED.to_owned());
        }
        let results = moment_results(tool, features.as_ref());
        let mut reads = Reads { scope: &scope, results: &results, found: &mut found };
        if let Some(Data::List(conditions)) = tool.get_str("pre_conditions") {
            for (index, condition) in conditions.iter().enumerate() {
                let path = format!("$.tools.{name}.pre_conditions[{index}]");
                match condition {
                    Data::Str(text) => reads.expression(text, &path, Kind::Condition),
                    Data::Dict(_) => {
                        if let Some(Data::Str(text)) = condition.get_str("condition") {
                            reads.expression(text, &format!("{path}.condition"), Kind::Condition);
                        }
                        if let Some(Data::Str(text)) = condition.get_str("error") {
                            reads.placeholders(text, &format!("{path}.error"));
                        }
                    }
                    _ => {}
                }
            }
        }
        reads.effects(tool.get_str("effects"), &format!("$.tools.{name}.effects"), &[]);
    }
    found
}

/// The parts of a word with hyphens (`fire-bolt`), which parses as a subtraction too; `None` for any
/// other text.
pub fn hyphenated_parts(text: &str) -> Option<Vec<&str>> {
    let word = |part: &&str| !part.is_empty() && part.chars().all(|c| c.is_alphanumeric() || c == '_');
    let parts: Vec<&str> = text.split('-').collect();
    (parts.len() > 1 && parts.iter().all(word)).then_some(parts)
}

/// Whether the executor gives every tool this name.
pub(crate) fn engine_gives(name: &str) -> bool {
    ENGINE_NAMES.contains(&name) || ENGINE_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

/// How a field's text is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// An evaluated value field: a name nothing provides keeps the text itself.
    Value,
    /// A condition: a name nothing provides reads as `None`.
    Condition,
}

/// The names a tool declares: its parameters, and `_<name>_id` for an entity or participant one.
fn declared(tool: &Data) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    let Some(Data::List(parameters)) = tool.get_str("parameters") else { return names };
    for parameter in parameters {
        let name = match parameter {
            Data::Dict(_) => parameter.get_str("name").map(to_str),
            Data::Str(name) => Some(name.clone()),
            _ => None,
        };
        let Some(name) = name.filter(|name| !name.is_empty()) else { continue };
        if matches!(parameter.get_str("resolve"), Some(Data::Str(kind)) if kind == "entity" || kind == "participant")
        {
            names.insert(format!("_{name}_id"));
        }
        names.insert(name);
    }
    names
}

/// For each tool, the inputs some `call` step passes it.
fn passed_inputs(tools: &[(String, &Data)]) -> BTreeMap<String, BTreeSet<String>> {
    let mut passed: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, tool) in tools {
        each_effect(tool.get_str("effects"), &mut |effect| {
            if let Some((callee, Some(Data::Dict(params)))) = call_of(effect) {
                passed.entry(callee).or_default().extend(params.iter().map(|(key, _)| to_str(key)));
            }
        });
    }
    passed
}

/// A `call` step's tool and its `params`, in either form the executor takes.
fn call_of(effect: &Data) -> Option<(String, Option<&Data>)> {
    match effect.get_str("call")? {
        Data::Str(name) => Some((name.clone(), effect.get_str("params"))),
        body @ Data::Dict(_) => {
            let name = body.get_str("call").or_else(|| body.get_str("name"))?;
            Some((to_str(name), body.get_str("params")))
        }
        _ => None,
    }
}

/// Every name `tool` writes, with what the calls it exports from write, memoized in `written`.
fn writes(
    tool: &str,
    tools: &BTreeMap<&str, &Data>,
    written: &mut BTreeMap<String, BTreeSet<String>>,
    visiting: &mut BTreeSet<String>,
) -> BTreeSet<String> {
    if let Some(known) = written.get(tool) {
        return known.clone();
    }
    let Some(definition) = tools.get(tool) else { return BTreeSet::new() };
    if !visiting.insert(tool.to_owned()) {
        return BTreeSet::new();
    }
    let mut names = BTreeSet::new();
    let mut exported_from = Vec::new();
    each_effect(definition.get_str("effects"), &mut |effect| {
        if let Some(Data::Str(name)) = effect.get_str("store_as") {
            names.insert(name.clone());
        }
        if let Data::Dict(pairs) = effect {
            for (key, body) in pairs {
                let handler = to_str(key);
                let field = |name: &str| match body.get_str(name) {
                    Some(Data::Str(text)) => Some(text.clone()),
                    _ => None,
                };
                match handler.as_str() {
                    "set" | "increment" | "decrement" => match field("field") {
                        Some(name) if name.contains('{') => {
                            if may_name_a_variable(&name) {
                                names.insert(ANY_PRIVATE.to_owned());
                            }
                        }
                        Some(name) if !name.contains(['.', '[']) => {
                            names.insert(name);
                        }
                        _ => {}
                    },
                    "for_each" | "aoe" => names.extend(field("as")),
                    "list_push" | "list_pop" => {
                        names.extend(field("list").filter(|name| !name.contains(['.', '['])));
                    }
                    _ => {}
                }
            }
        }
        match effect.get_str("export_context") {
            Some(Data::Str(all)) if all == "*" => {
                if let Some((callee, _)) = call_of(effect) {
                    exported_from.push(callee);
                }
            }
            Some(Data::Dict(pairs)) => names.extend(pairs.iter().map(|(key, _)| to_str(key))),
            _ => {}
        }
    });
    for callee in exported_from {
        let theirs = writes(&callee, tools, written, visiting);
        names.extend(theirs.into_iter().filter(|name| name.starts_with('_')));
    }
    visiting.remove(tool);
    written.insert(tool.to_owned(), names.clone());
    names
}

/// Whether a templated field name can render as a variable's name: it starts with `_`, or it is
/// one placeholder with nothing after it. `{_who_id}.hit_points` is an entity's field.
fn may_name_a_variable(field: &str) -> bool {
    field.starts_with('_')
        || (field.starts_with('{') && field.find('}').is_some_and(|end| end + 1 == field.len()))
}

/// Calls `visit` on every effect in a list of effects, nested ones included.
fn each_effect(effects: Option<&Data>, visit: &mut dyn FnMut(&Data)) {
    let Some(Data::List(items)) = effects else { return };
    for effect in items {
        let Data::Dict(pairs) = effect else { continue };
        visit(effect);
        for branch in ["on_true", "on_false", "do"] {
            each_effect(effect.get_str(branch), visit);
        }
        for (_, body) in pairs {
            if let Data::Dict(_) = body {
                for branch in ["on_true", "on_false", "do", "on_save", "consequence", "on_refusal"] {
                    each_effect(body.get_str(branch), visit);
                }
            }
        }
    }
}

/// [`each_effect`], each effect with its runtime path.
fn each_effect_at(effects: Option<&Data>, path: &str, visit: &mut dyn FnMut(&Data, &str)) {
    let Some(Data::List(items)) = effects else { return };
    for (index, effect) in items.iter().enumerate() {
        let Data::Dict(pairs) = effect else { continue };
        let at = format!("{path}[{index}]");
        visit(effect, &at);
        for branch in ["on_true", "on_false", "do"] {
            each_effect_at(effect.get_str(branch), &format!("{at}.{branch}"), visit);
        }
        for (key, body) in pairs {
            if let Data::Dict(_) = body {
                for branch in ["on_true", "on_false", "do", "on_save", "consequence", "on_refusal"] {
                    let inner = format!("{at}.{}.{branch}", to_str(key));
                    each_effect_at(body.get_str(branch), &inner, visit);
                }
            }
        }
    }
}

/// What each variable that only `moment` steps write holds: the moment's changes and who spoke.
fn moment_results(tool: &Data, features: Option<&CharacterFeatures>) -> BTreeMap<String, BTreeSet<String>> {
    let Some(features) = features else { return BTreeMap::new() };
    let mut results: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut otherwise = BTreeSet::new();
    each_effect(tool.get_str("effects"), &mut |effect| {
        let stored = match effect.get_str("store_as") {
            Some(Data::Str(name)) => Some(name.clone()),
            _ => None,
        };
        let raised = effect.get_str(MOMENT_STEP).map(|body| match body.get_str("name") {
            Some(Data::Str(name)) => features.moments.get(name),
            _ => None,
        });
        match (raised, stored) {
            (Some(Some(moment)), Some(stored)) => {
                let held = results.entry(stored).or_default();
                held.extend(moment.changes.keys().cloned());
                held.insert(SAID.to_owned());
            }
            (_, stored) => otherwise.extend(stored),
        }
        if let Some(Data::Str(field)) = effect.get_str("set").and_then(|body| body.get_str("field")) {
            otherwise.insert(field.clone());
        }
        if let Some(Data::Dict(exported)) = effect.get_str("export_context") {
            otherwise.extend(exported.iter().map(|(name, _)| to_str(name)));
        }
    });
    results.retain(|name, _| !otherwise.contains(name));
    results
}

struct Reads<'a> {
    scope: &'a BTreeSet<String>,
    /// [`moment_results`] of the tool.
    results: &'a BTreeMap<String, BTreeSet<String>>,
    found: &'a mut Vec<UnknownName>,
}

impl Reads<'_> {
    fn provided(&self, name: &str, loops: &[String]) -> bool {
        self.scope.contains(name)
            || (name.starts_with('_') && self.scope.contains(ANY_PRIVATE))
            || loops.iter().any(|loop_name| loop_name == name)
            || engine_gives(name)
    }

    fn effects(&mut self, effects: Option<&Data>, path: &str, loops: &[String]) {
        let Some(Data::List(items)) = effects else { return };
        for (index, effect) in items.iter().enumerate() {
            let Data::Dict(pairs) = effect else { continue };
            let at = format!("{path}[{index}]");
            if let Some(Data::Str(text)) = effect.get_str("condition") {
                self.expression_in(text, &format!("{at}.condition"), Kind::Condition, loops);
            }
            for branch in ["on_true", "on_false"] {
                self.effects(effect.get_str(branch), &format!("{at}.{branch}"), loops);
            }
            for (key, body) in pairs {
                let handler = to_str(key);
                let body_path = format!("{at}.{handler}");
                match handler.as_str() {
                    // Every field of the area's creature is a variable inside an `aoe` step.
                    "aoe" => continue,
                    "for_each" => {
                        let mut inner = loops.to_vec();
                        let name = match body.get_str("as") {
                            Some(Data::Str(name)) => name.clone(),
                            _ => "_item".to_owned(),
                        };
                        inner.push(name);
                        self.effects(body.get_str("do"), &format!("{body_path}.do"), &inner);
                        continue;
                    }
                    "condition" | "require" => {
                        if let Some(Data::Str(text)) = body.get_str("condition") {
                            self.expression_in(
                                text,
                                &format!("{body_path}.condition"),
                                Kind::Condition,
                                loops,
                            );
                        }
                    }
                    _ => {}
                }
                if let Some((_, fields)) = EVALUATED_VALUE_FIELDS.iter().find(|(name, _)| *name == handler) {
                    for field in *fields {
                        if let Some(value) = body.get_str(field) {
                            self.values(value, &format!("{body_path}.{field}"), loops);
                        }
                    }
                }
                self.texts(body, &body_path, loops, &handler);
                if let Data::Dict(_) = body {
                    for branch in ["on_true", "on_false", "do", "on_save", "consequence", "on_refusal"] {
                        self.effects(body.get_str(branch), &format!("{body_path}.{branch}"), loops);
                    }
                }
            }
        }
    }

    /// Each string of an evaluated value field, at any depth.
    fn values(&mut self, value: &Data, path: &str, loops: &[String]) {
        match value {
            Data::Str(text) if !matches!(text.as_str(), "true" | "false" | "null") => {
                self.expression_in(text, path, Kind::Value, loops);
            }
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    self.values(item, &format!("{path}.{}", to_str(key)), loops);
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.values(item, &format!("{path}[{index}]"), loops);
                }
            }
            _ => {}
        }
    }

    /// The placeholders of a step's text fields: every string of its body outside its evaluated
    /// value fields, its conditions and its nested steps.
    fn texts(&mut self, body: &Data, path: &str, loops: &[String], handler: &str) {
        let skipped = EVALUATED_VALUE_FIELDS
            .iter()
            .find(|(name, _)| *name == handler)
            .map_or(&[][..], |(_, fields)| *fields);
        match body {
            Data::Str(text) => self.placeholders_in(text, path, loops),
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    let key = to_str(key);
                    if skipped.contains(&key.as_str())
                        || ["condition", "on_true", "on_false", "do", "on_save", "consequence", "on_refusal"]
                            .contains(&key.as_str())
                    {
                        continue;
                    }
                    self.strings(item, &format!("{path}.{key}"), loops);
                }
            }
            _ => {}
        }
    }

    fn strings(&mut self, value: &Data, path: &str, loops: &[String]) {
        match value {
            Data::Str(text) => self.placeholders_in(text, path, loops),
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    self.strings(item, &format!("{path}.{}", to_str(key)), loops);
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.strings(item, &format!("{path}[{index}]"), loops);
                }
            }
            _ => {}
        }
    }

    fn expression(&mut self, text: &str, path: &str, kind: Kind) {
        self.expression_in(text, path, kind, &[]);
    }

    fn placeholders(&mut self, text: &str, path: &str) {
        self.placeholders_in(text, path, &[]);
    }

    /// A field read of a moment's result that the moment doesn't give back: it would read as
    /// nothing, and the features' change would be lost.
    fn result_field(&mut self, root: &str, field: Option<&str>, path: &str, code: &'static str) {
        let (Some(held), Some(field)) = (self.results.get(root), field) else { return };
        if held.contains(field) {
            return;
        }
        let held: Vec<&str> = held.iter().map(String::as_str).collect();
        self.found.push(UnknownName {
            code,
            path: path.to_owned(),
            name: format!("{root}.{field}"),
            message: format!(
                "'{root}.{field}' is read, and the moment kept in '{root}' gives back no '{field}': it gives back {}",
                held.join(", ")
            ),
        });
    }

    /// The first names an expression reads that nothing provides. Text that doesn't parse is the
    /// unparsed-expression rule's.
    fn expression_in(&mut self, text: &str, path: &str, kind: Kind, loops: &[String]) {
        let Ok(node) = parse_expression(text) else { return };
        if !self.results.is_empty() {
            let mut paths = Vec::new();
            super::state_draft::field_paths(&node, &mut paths);
            for (root, field) in paths {
                self.result_field(&root, field.first().map(String::as_str), path, EXPRESSION_NAME_UNKNOWN);
            }
        }
        let parts = hyphenated_parts(text);
        if let (Kind::Value, Some(parts)) = (kind, &parts) {
            let value =
                |part: &&str| !part.starts_with('_') && !TABLES.contains(part) && self.provided(part, loops);
            if parts.iter().all(value) {
                self.found.push(UnknownName {
                    code: HYPHENATED_WORD_READS_NAMES,
                    path: path.to_owned(),
                    name: text.to_owned(),
                    message: format!(
                        "{text:?} is a subtraction here, because this tool has a value for each of its parts: \
                         put quotes round it ('{text}') if you mean the word, or spaces round the minus sign \
                         if you mean the subtraction"
                    ),
                });
            }
        }
        let mut roots = BTreeSet::new();
        field_roots(&node, &mut roots);
        let (known, unknown): (Vec<String>, Vec<String>) =
            roots.into_iter().partition(|name| self.provided(name, loops));
        // Text that reads no name the tool has is itself, and so is a word with hyphens.
        let gives = if known.is_empty() || parts.is_some() {
            format!("it plays as the text {text:?} itself")
        } else {
            "the value comes out wrong or empty".to_owned()
        };
        for name in unknown {
            let message = match kind {
                Kind::Value => format!(
                    "{text:?} reads '{name}', which this tool has no parameter, variable or engine value \
                     for, so {gives}: write literal text as a quoted string ('{text}'), or declare or set \
                     '{name}'"
                ),
                Kind::Condition => format!(
                    "{text:?} reads '{name}', which this tool has no parameter, variable or engine value \
                     for, so it reads as empty: declare or set '{name}', or correct the name"
                ),
            };
            self.found.push(UnknownName {
                code: EXPRESSION_NAME_UNKNOWN,
                path: path.to_owned(),
                name,
                message,
            });
        }
    }

    /// The `{path}` placeholders whose first name nothing provides.
    fn placeholders_in(&mut self, text: &str, path: &str, loops: &[String]) {
        for placeholder in placeholders(text) {
            let mut parts = placeholder.split('.');
            let name = parts.next().unwrap_or_default().to_owned();
            self.result_field(&name, parts.next(), path, PLACEHOLDER_NAME_UNKNOWN);
            if self.provided(&name, loops) {
                continue;
            }
            let message = format!(
                "the placeholder {{{placeholder}}} reads '{name}', which this tool has no parameter, variable \
                 or engine value for, so the text has a gap there: declare or set '{name}', or correct the \
                 name"
            );
            self.found.push(UnknownName {
                code: PLACEHOLDER_NAME_UNKNOWN,
                path: path.to_owned(),
                name,
                message,
            });
        }
    }
}

/// The names an expression reads at its root: each field path's first name, indexes included,
/// and each `{placeholder}`'s first name. `None` when the text isn't an expression.
pub fn roots_read(expression: &str) -> Option<BTreeSet<String>> {
    let node = parse_expression(expression).ok()?;
    let mut roots = BTreeSet::new();
    field_roots(&node, &mut roots);
    roots.extend(placeholder_roots(expression));
    Some(roots)
}

/// The first name of each `{placeholder}` of a text.
pub fn placeholder_roots(text: &str) -> BTreeSet<String> {
    placeholders(text).iter().filter_map(|path| path.split('.').next()).map(str::to_owned).collect()
}

/// The first name of every field path in an expression, indexes included.
pub(crate) fn field_roots(node: &Node, roots: &mut BTreeSet<String>) {
    match node {
        Node::Literal(_) => {}
        Node::Field(segments) => {
            if let Some((root, _)) = segments.first() {
                roots.insert(root.clone());
            }
            for (_, index) in segments {
                index_roots(index, roots);
            }
        }
        Node::Unary(_, operand) => field_roots(operand, roots),
        Node::Binary(_, left, right) => {
            field_roots(left, roots);
            field_roots(right, roots);
        }
        Node::Call(_, arguments) => {
            for argument in arguments {
                field_roots(argument, roots);
            }
        }
    }
}

fn index_roots(index: &Option<Box<Node>>, roots: &mut BTreeSet<String>) {
    if let Some(node) = index {
        field_roots(node, roots);
    }
}

/// The `{path}` placeholders of a text, as the executor finds them (`exec/template.rs`): left to
/// right, a `{` that opens no valid path skipped.
pub fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        match after.find('}').filter(|&close| placeholder_path(&after[..close])) {
            Some(close) => {
                found.push(after[..close].to_owned());
                rest = &after[close + 1..];
            }
            None => rest = after,
        }
    }
    found
}

/// `[a-zA-Z_][a-zA-Z0-9_]*(\.[a-zA-Z_][a-zA-Z0-9_]*)*`, as `exec/template.rs` reads it.
fn placeholder_path(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruleset(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    fn names(yaml: &str) -> Vec<(String, String, String)> {
        unknown_names(&ruleset(yaml))
            .into_iter()
            .map(|found| (found.code.to_owned(), found.path, found.name))
            .collect()
    }

    #[test]
    fn a_bare_word_in_a_value_field_is_found_and_a_quoted_one_is_not() {
        let found = names(
            "tools:\n  greet:\n    parameters: []\n    effects:\n    - set:\n        field: _attitude\n        value: hostile\n    - set:\n        field: _kind\n        value: \"'hostile'\"\n",
        );
        assert_eq!(
            found,
            vec![(
                EXPRESSION_NAME_UNKNOWN.into(),
                "$.tools.greet.effects[0].set.value".into(),
                "hostile".into()
            )]
        );
    }

    #[test]
    fn a_word_with_hyphens_that_is_all_names_is_found() {
        let tool = |value: &str| {
            names(&format!(
                "tools:\n  hit:\n    parameters:\n    - {{name: damage}}\n    - {{name: bonus}}\n    \
                 effects:\n    - set:\n        field: _out\n        value: \"{value}\"\n"
            ))
        };
        let [(code, path, name)] = &tool("damage-bonus")[..] else { panic!("one finding") };
        assert_eq!(
            [code.as_str(), path, name],
            [HYPHENATED_WORD_READS_NAMES, "$.tools.hit.effects[0].set.value", "damage-bonus"]
        );
        for clear in ["damage - bonus", "'damage-bonus'", "damage-1", "damage-_out"] {
            assert_eq!(tool(clear), [], "{clear}");
        }
    }

    #[test]
    fn parameters_written_names_loop_names_and_engine_names_are_in_scope() {
        let found = names(
            "tools:\n  t:\n    parameters:\n    - name: who\n      resolve: entity\n    effects:\n    - dice:\n        expression: 1d6\n      store_as: _roll\n    - for_each:\n        collection: who.items\n        as: _thing\n        do:\n        - set:\n            field: _last\n            value: _thing\n    - set:\n        field: _out\n        value: who.hp + _roll.total + _who_id.size + combat.round + _flag_seen + _last\n",
        );
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn a_condition_and_a_placeholder_naming_nothing_are_found() {
        let found = names(
            "tools:\n  t:\n    parameters: []\n    pre_conditions:\n    - condition: missing_flag == true\n      error: Not while {guard.name} watches.\n    effects:\n    - log:\n        message: Hello {nobody}\n",
        );
        assert_eq!(
            found,
            vec![
                (
                    EXPRESSION_NAME_UNKNOWN.into(),
                    "$.tools.t.pre_conditions[0].condition".into(),
                    "missing_flag".into()
                ),
                (PLACEHOLDER_NAME_UNKNOWN.into(), "$.tools.t.pre_conditions[0].error".into(), "guard".into()),
                (PLACEHOLDER_NAME_UNKNOWN.into(), "$.tools.t.effects[0].log.message".into(), "nobody".into()),
            ]
        );
    }

    #[test]
    fn an_input_a_caller_passes_and_a_name_a_call_exports_are_in_scope() {
        let found = names(
            "tools:\n  outer:\n    parameters: []\n    effects:\n    - call: inner\n      params:\n        extra: 3\n      export_context: '*'\n    - set:\n        field: _out\n        value: _inner_result\n  inner:\n    parameters: []\n    effects:\n    - set:\n        field: _inner_result\n        value: extra\n",
        );
        assert_eq!(found, Vec::new());
    }

    #[test]
    fn a_character_building_apply_tool_reads_the_answers_the_engine_passes() {
        let found = names(
            "character_building:\n  participant_kind: hero\n  creation:\n    choices: []\n    apply: create\ntools:\n  create:\n    parameters: []\n    effects:\n    - set:\n        field: _path\n        value: picks.path\n    - set:\n        field: _row\n        value: chosen.path\n  other:\n    parameters: []\n    effects:\n    - set:\n        field: _path\n        value: picks.path\n",
        );
        assert_eq!(
            found,
            vec![(
                EXPRESSION_NAME_UNKNOWN.into(),
                "$.tools.other.effects[0].set.value".into(),
                "picks".into()
            )]
        );
    }

    #[test]
    fn a_tool_that_restores_variables_by_name_may_read_any_private_name() {
        let found = names(
            "tools:\n  t:\n    parameters: []\n    effects:\n    - for_each:\n        collection: \"[]\"\n        as: _row\n        do:\n        - set:\n            field: '{_row.key}'\n            value: _row.value\n    - set:\n        field: _out\n        value: _saved_earlier\n    - set:\n        field: _label\n        value: hostile\n  caller:\n    parameters: []\n    effects:\n    - call: t\n      export_context: '*'\n    - set:\n        field: _again\n        value: _saved_earlier\n",
        );
        assert_eq!(
            found,
            vec![(EXPRESSION_NAME_UNKNOWN.into(), "$.tools.t.effects[2].set.value".into(), "hostile".into())]
        );
    }

    #[test]
    fn a_templated_entity_field_is_no_variable() {
        let found = names(
            "tools:\n  t:\n    parameters:\n    - name: who\n      resolve: entity\n    effects:\n    - set:\n        field: '{_who_id}.glow'\n        value: _unset\n",
        );
        assert_eq!(
            found,
            vec![(EXPRESSION_NAME_UNKNOWN.into(), "$.tools.t.effects[0].set.value".into(), "_unset".into())]
        );
    }

    #[test]
    fn a_tool_with_every_private_name_lists_what_that_leaves_unchecked() {
        let found = any_private(&ruleset(
            "tools:\n  restore:\n    parameters: []\n    effects:\n    - for_each:\n        collection: _saved\n        as: _row\n        do:\n        - set:\n            field: '{_row.key}'\n            value: _row.value\n    - set:\n        field: _shown\n        value: _glow\n  outer:\n    parameters: []\n    effects:\n    - call: restore\n      export_context: '*'\n    - set:\n        field: _x\n        value: _dim\n  plain:\n    parameters: []\n    effects:\n    - set:\n        field: _y\n        value: _y\n",
        ));
        let strs = |items: &[String]| items.iter().map(String::as_str).collect::<Vec<_>>().join(" ");
        let tools: Vec<String> = found
            .iter()
            .map(|open| {
                let covered: Vec<String> = open.covered.iter().map(|unknown| unknown.name.clone()).collect();
                format!(
                    "{}: {} | {} | {}",
                    open.tool,
                    strs(&open.templated),
                    strs(&open.exported_from),
                    strs(&covered)
                )
            })
            .collect();
        assert_eq!(tools, ["outer:  | restore | _dim", "restore: {_row.key} |  | _glow"]);
    }

    #[test]
    fn names_inside_an_area_step_are_not_checked() {
        let found = names(
            "tools:\n  t:\n    parameters: []\n    effects:\n    - aoe:\n        filter: hp > 0\n        do:\n        - set:\n            field: _x\n            value: hp\n",
        );
        assert_eq!(found, Vec::new());
    }

    /// `ask` calls `look` for two names and `restore`, which writes names it picks as it runs.
    #[test]
    fn a_name_a_called_tool_never_sets_is_found_and_one_nothing_can_decide_is_counted() {
        let found = exports(&ruleset(
            "tools:
  ask:
    parameters: []
    effects:
    - condition: 'true'
      on_true:
      - call: look
        params:
          _depth: 3
        export_context:
          _sum: _total
          _kept: _depth
          _target: _where_id
          _dice: _roll_result
          _gone: _missing
    - call: restore
      export_context:
        _saved: _anything
    - call: nowhere
      export_context:
        _x: _y
  look:
    parameters:
    - name: where
      resolve: entity
    effects:
    - condition: where.hp > 0
      on_true:
      - set:
          field: _total
          value: where.hp
  restore:
    parameters: []
    effects:
    - set:
        field: '{_row.key}'
        value: 1
",
        ));
        let unknown: Vec<(&str, &str)> =
            found.unknown.iter().map(|unknown| (unknown.path.as_str(), unknown.name.as_str())).collect();
        assert_eq!(unknown, [("$.tools.ask.effects[0].on_true[0].export_context._gone", "_missing")]);
        assert_eq!(found.undecided, 1);
    }

    /// `look` requires `where` and `depth`; `how` has a default, `why` is optional and `policy` is read
    /// from the campaign's state.
    #[test]
    fn an_input_a_call_leaves_out_is_found_unless_something_fills_it_in() {
        let found = missing_inputs(&ruleset(
            "tools:
  ask:
    parameters: []
    effects:
    - condition: 'true'
      on_true:
      - call: look
        params:
          where: here
    - call: look
      params:
        where: here
        depth: 3
    - call:
        name: look
    - call: nowhere
  look:
    parameters:
    - name: where
    - name: depth
      type: integer
    - name: how
      default: closely
    - name: why
      required: false
    - name: policy
      type: object
      from_state: state.policy
    effects: []
",
        ));
        let missing: Vec<(&str, &str)> =
            found.iter().map(|missing| (missing.path.as_str(), missing.name.as_str())).collect();
        assert_eq!(
            missing,
            [
                ("$.tools.ask.effects[0].on_true[0]", "depth"),
                ("$.tools.ask.effects[2]", "where"),
                ("$.tools.ask.effects[2]", "depth"),
            ]
        );
    }

    #[test]
    fn placeholders_are_found_as_the_executor_finds_them() {
        assert_eq!(placeholders("a {b.c} {not valid} {d}"), vec!["b.c".to_owned(), "d".to_owned()]);
        assert_eq!(placeholders("{{x}}"), vec!["x".to_owned()]);
    }
}
