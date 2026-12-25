//! Closed authoring shapes for runtime effects, reported as field paths.

use super::data_ops::{self, is_sequence, sorted, to_str};
use super::runtime_tables::{worked_out, WORKS_OUT};
use super::schema_validator::validate_effects;
use crate::error::EngineResult;
use crate::expr::parser::parse_expression;
use sylvia_base::yaml::Data;

/// `set`'s declaration that a name in its value may never have been set (`unset_names: empty`).
pub const UNSET_NAMES: &str = "unset_names";

/// Each effect's body fields, in declaration order.
pub const EFFECT_BODY_FIELDS: &[(&str, &[&str])] = &[
    ("publish", &["fields"]),
    ("shuffle", &["collection"]),
    (
        "dice",
        &[
            "expression",
            "modifier",
            "advantage",
            "disadvantage",
            "critical",
            "explode",
            "explode_on",
            "max_explosions",
        ],
    ),
    ("set", &["field", "value", UNSET_NAMES]),
    ("set_participant", &["participant", "field", "value"]),
    ("create_entity", &["id", "value", "kind"]),
    ("require", &["condition", "error"]),
    ("request_choice", &["choice_id", "prompt", "options", "decline"]),
    ("apply_damage", &["target", "amount"]),
    ("apply_condition", &["target", "condition"]),
    ("remove_condition", &["target", "condition"]),
    ("call", &["call", "name", "params"]),
    ("trigger", &["trigger", "name", "context"]),
    ("save_throw", &["target", "ability", "dc", "on_save"]),
    ("heal", &["target", "amount"]),
    ("decrement", &["field", "amount"]),
    ("increment", &["field", "amount"]),
    ("condition", &["condition", "on_true", "on_false"]),
    ("log", &["level", "message"]),
    ("table_lookup", &["table", "key", "default", "required", "exact_selector"]),
    ("spatial_query", &["scene", "operation", "query", "snapshot"]),
    ("spatial_mutation", &["scene", "map_id", "expected_revision", "target", "patch"]),
    (
        "shot_effect",
        &[
            "scene",
            "snapshot",
            "source_id",
            "target_id",
            "origin",
            "destination",
            "delay_ms",
            "miss",
            "contacts",
            "style",
            "target_kind",
        ],
    ),
    (
        "play_effect",
        &["scene", "snapshot", "recipe", "source", "targets", "point", "area", "path", "params", "delay_ms"],
    ),
    ("for_each", &["collection", "as", "do"]),
    ("sort", &["collection", "by", "direction"]),
    ("apply_ability_damage", &["target", "ability", "amount"]),
    ("count_successes", &["pool", "modifier", "threshold"]),
    ("reroll", &["source", "predicate", "modifier", "threshold", "consequence"]),
    ("hunger_dice", &["pool", "hunger", "sides", "modifier", "threshold"]),
    ("set_flag", &["flag", "set_flag", "value"]),
    ("advance_time", &["advance_time", "duration"]),
    ("list_push", &["list", "value"]),
    ("list_pop", &["list"]),
    (
        "initiative",
        &[
            "combatants",
            "expression",
            "modifier_field",
            "modifier_minimum",
            "modifier_maximum",
            "required_truthy_field",
            "label_field",
            "roll",
        ],
    ),
    ("advance_initiative", &["skip_field", "skip_equals"]),
    ("random_table", &["table", "roll", "weight_field", "default"]),
    ("transition_scene", &["scene", "transition_scene"]),
    ("aoe", &["aoe", "as", "do"]),
    ("defer", &["tool", "call", "params", "priority", "reason", "context_vars"]),
    ("narrate", &["narrate", "text", "style", "priority"]),
    (
        "register_initiative_trigger",
        &["id", "trigger_id", "procedure", "procedure_name", "source", "count", "repeats", "context_data"],
    ),
    ("clock_create", &["id", "clock_id", "name", "max_segments", "thresholds", "metadata"]),
    ("clock_tick", &["id", "clock_id", "segments"]),
];

/// The effect fields whose text the executor evaluates as an expression and, when it can't,
/// keeps as the text itself: every string in them, at any depth of a mapping or list, is an
/// expression, apart from `true`, `false` and `null`. Literal text there is a quoted string
/// (`'Fire'`, which single-quoted YAML writes `'''Fire'''`). Every other field is literal text, a `{name}` template, or an
/// expression whose failure refuses the call, so these are the only fields where a value that
/// doesn't parse goes unnoticed.
pub const EVALUATED_VALUE_FIELDS: &[(&str, &[&str])] = &[
    ("advance_initiative", &["skip_equals"]),
    ("create_entity", &["id", "value"]),
    ("list_push", &["value"]),
    ("publish", &["fields"]),
    ("set", &["value"]),
    ("set_participant", &["participant", "value"]),
    ("shuffle", &["collection"]),
];

pub const SCALAR_EFFECT_BODIES: &[&str] = &["call", "trigger"];

/// The neutral effect handlers, sorted.
pub const NEUTRAL_EFFECT_HANDLERS: &[&str] = &[
    "advance_initiative",
    "advance_time",
    "aoe",
    "apply_condition",
    "call",
    "clock_create",
    "clock_tick",
    "condition",
    "count_successes",
    "create_entity",
    "decrement",
    "defer",
    "dice",
    "for_each",
    "increment",
    "initiative",
    "list_pop",
    "list_push",
    "log",
    "narrate",
    "play_effect",
    "publish",
    "random_table",
    "register_initiative_trigger",
    "remove_condition",
    "request_choice",
    "require",
    "reroll",
    "set",
    "set_flag",
    "set_participant",
    "shot_effect",
    "shuffle",
    "sort",
    "spatial_mutation",
    "spatial_query",
    "table_lookup",
    "transition_scene",
    "trigger",
];

/// The compatibility effect handlers, sorted.
pub const COMPATIBILITY_EFFECT_HANDLERS: &[&str] =
    &["apply_ability_damage", "apply_damage", "heal", "hunger_dice", "save_throw"];

fn body_fields(handler: &str) -> Option<&'static [&'static str]> {
    EFFECT_BODY_FIELDS.iter().find(|(name, _)| *name == handler).map(|(_, fields)| *fields)
}

/// The keys outside `allowed`, sorted.
fn undeclared(pairs: &[(Data, Data)], allowed: &[&str]) -> EngineResult<Vec<Data>> {
    Ok(sorted(&data_ops::keys_except(pairs, allowed)))
}

struct Collector {
    errors: Vec<(String, String)>,
    /// The loop variables (`for_each` and `aoe` `as`) in scope at the current effect.
    loops: Vec<String>,
    /// The writes [`runtime_dot_less_writes`] reports, which admission doesn't refuse.
    dot_less: Vec<(String, String)>,
    /// The expressions [`runtime_unparsed_expressions`] reports.
    unparsed: Vec<(String, String)>,
}

/// The effects that write their `field` as `set` does: a `_` variable, or an entity's field
/// (`actor_state.hp`), or else a combat field.
const FIELD_WRITES: [&str; 3] = ["set", "increment", "decrement"];

/// Why a dot-less write is a mistake.
const DOT_LESS_WRITE: &str =
    "this write's field has no '.' and doesn't start with '_', so it changes nothing \
     the rules can read: name a variable with a leading '_' (`_spell`), write an entity's field \
     (`actor_state.hp`) or a combat field (`combat.round`), or drop the write";

/// Whether a written field names nothing the rules can read back: no `.` (so no entity's or
/// combat field), not a `_` variable, and not a `{template}` whose text is only known in play.
fn dot_less(field: &str) -> bool {
    !field.is_empty() && !field.contains('.') && !field.starts_with('_') && !field.contains('{')
}

/// The list fields a step changes and saves back: (handler, field).
const LIST_WRITES: [(&str, &str); 3] = [("list_push", "list"), ("list_pop", "list"), ("sort", "collection")];

/// Whether a changed list at `reference` can be saved: a name (a variable or parameter), or a path
/// into a saved entity's field or the combat state. A path inside a context variable, a loop
/// variable or an index (`[0]`) can't be.
fn writable_list(reference: &str, loops: &[String]) -> bool {
    if !reference.contains('.') && !reference.contains('[') {
        return true;
    }
    let head = reference.split('.').next().unwrap_or_default();
    !reference.contains('[') && !head.starts_with('_') && !loops.iter().any(|name| name == head)
}

impl Collector {
    fn push(&mut self, path: String, message: &str) {
        self.errors.push((path, message.to_owned()));
    }

    /// Each string in an evaluated field's `value` that doesn't parse as an expression.
    fn unparsed_values(&mut self, value: &Data, path: &str) {
        match value {
            Data::Str(text) if !matches!(text.as_str(), "true" | "false" | "null") => {
                if let Err(error) = parse_expression(text) {
                    self.unparsed.push((
                        path.to_owned(),
                        format!(
                            "{text:?} doesn't parse as an expression ({}), so the rules would use the text \
                             itself: correct the expression, or write literal text as a quoted string ('text')",
                            error.message
                        ),
                    ));
                }
            }
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    self.unparsed_values(item, &format!("{path}.{}", to_str(key)));
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.unparsed_values(item, &format!("{path}[{index}]"));
                }
            }
            _ => {}
        }
    }

    /// A condition (an effect's or a `require`'s, a tool's pre-condition, a procedure's) that
    /// doesn't parse as an expression.
    fn unparsed_condition(&mut self, value: &Data, path: &str) {
        let Data::Str(text) = value else { return };
        if let Err(error) = parse_expression(text) {
            self.unparsed.push((
                path.to_owned(),
                format!(
                    "{text:?} doesn't parse as an expression ({}), so the call fails wherever this \
                     condition is reached: correct the expression",
                    error.message
                ),
            ));
        }
    }

    /// An `aoe` filter that doesn't parse as an expression: the executor reads such a filter as
    /// false, so every creature in the area is left out.
    fn unparsed_filter(&mut self, value: &Data, path: &str) {
        let Data::Str(text) = value else { return };
        if let Err(error) = parse_expression(text) {
            self.unparsed.push((
                path.to_owned(),
                format!(
                    "{text:?} doesn't parse as an expression ({}), so the area would leave out every \
                     creature: correct the expression",
                    error.message
                ),
            ));
        }
    }

    fn effects(&mut self, value: Option<&Data>, path: &str) -> EngineResult<()> {
        let Some(value) = value.filter(|v| is_sequence(v)) else { return Ok(()) };
        let (Data::List(items) | Data::Tuple(items)) = value else { unreachable!() };
        for (index, effect) in items.iter().enumerate() {
            let item_path = format!("{path}[{index}]");
            let Data::Dict(pairs) = effect else { continue };
            let condition = effect.get_str("condition");
            match condition {
                Some(text @ Data::Str(_)) => self.unparsed_condition(text, &format!("{item_path}.condition")),
                Some(body @ Data::Dict(_)) => {
                    if let Some(text) = body.get_str("condition") {
                        self.unparsed_condition(text, &format!("{item_path}.condition.condition"));
                    }
                }
                _ => {}
            }
            let handlers: Vec<&str> = pairs
                .iter()
                .filter_map(|(key, _)| data_ops::text(Some(key)))
                .filter(|name| body_fields(name).is_some())
                .collect();
            let flat = matches!(condition, Some(Data::Str(_)))
                && (data_ops::contains(pairs, "on_true") || data_ops::contains(pairs, "on_false"))
                && handlers.iter().all(|name| *name == "condition");
            if flat {
                for name in undeclared(pairs, &["condition", "on_true", "on_false"])? {
                    self.push(format!("{item_path}.{}", to_str(&name)), "undeclared effect-envelope field");
                }
                self.effects(
                    Some(effect.get_str("on_true").unwrap_or(&Data::List(Vec::new()))),
                    &format!("{item_path}.on_true"),
                )?;
                self.effects(
                    Some(effect.get_str("on_false").unwrap_or(&Data::List(Vec::new()))),
                    &format!("{item_path}.on_false"),
                )?;
                continue;
            }
            if handlers == ["condition"] {
                for name in undeclared(pairs, &["condition"])? {
                    self.push(format!("{item_path}.{}", to_str(&name)), "undeclared effect-envelope field");
                }
                let body = effect.get_str("condition").expect("handler present");
                match body {
                    Data::Dict(body_pairs) => {
                        for name in undeclared(body_pairs, body_fields("condition").expect("declared"))? {
                            self.push(
                                format!("{item_path}.condition.{}", to_str(&name)),
                                "undeclared condition-body field",
                            );
                        }
                        let empty = Data::List(Vec::new());
                        self.effects(
                            Some(body.get_str("on_true").unwrap_or(&empty)),
                            &format!("{item_path}.condition.on_true"),
                        )?;
                        self.effects(
                            Some(body.get_str("on_false").unwrap_or(&empty)),
                            &format!("{item_path}.condition.on_false"),
                        )?;
                    }
                    Data::Str(_) => {}
                    _ => self
                        .push(format!("{item_path}.condition"), "condition body must be text or an object"),
                }
                continue;
            }
            let non_condition: Vec<&str> =
                handlers.iter().copied().filter(|name| *name != "condition").collect();
            let [handler] = non_condition.as_slice() else { continue };
            let mut envelope = vec![*handler, "condition", "store_as"];
            match *handler {
                "call" => envelope.extend(["params", "export_context"]),
                "trigger" => envelope.push("context"),
                _ => {}
            }
            for name in undeclared(pairs, &envelope)? {
                self.push(format!("{item_path}.{}", to_str(&name)), "undeclared effect-envelope field");
            }
            let body = effect.get_str(handler).expect("handler present");
            match body {
                Data::Dict(body_pairs) => {
                    for name in undeclared(body_pairs, body_fields(handler).expect("declared"))? {
                        self.push(
                            format!("{item_path}.{handler}.{}", to_str(&name)),
                            "undeclared effect-body field",
                        );
                    }
                    if *handler == "set"
                        && body
                            .get_str(UNSET_NAMES)
                            .is_some_and(|word| data_ops::text(Some(word)) != Some("empty"))
                    {
                        self.push(
                            format!("{item_path}.set.{UNSET_NAMES}"),
                            "unset_names can only say 'empty'",
                        );
                    }
                    if FIELD_WRITES.contains(handler) {
                        if let Some(Data::Str(field)) = body.get_str("field") {
                            if dot_less(field) {
                                self.dot_less.push((
                                    format!("{item_path}.{handler}.field"),
                                    DOT_LESS_WRITE.to_owned(),
                                ));
                            }
                        }
                    }
                    for (writer, field) in LIST_WRITES {
                        if *handler != writer {
                            continue;
                        }
                        if let Some(Data::Str(reference)) = body.get_str(field) {
                            if !writable_list(reference, &self.loops) {
                                self.push(
                                    format!("{item_path}.{handler}.{field}"),
                                    "a list step saves its changed list only to a variable, a parameter, a saved \
                                     entity's field or a combat field, not inside a variable, a loop item or an index",
                                );
                            }
                        }
                    }
                    if *handler == "require" {
                        if let Some(text) = body.get_str("condition") {
                            self.unparsed_condition(text, &format!("{item_path}.require.condition"));
                        }
                    }
                    if *handler == "aoe" {
                        if let Some(filter) = body.get_str("aoe").and_then(|area| area.get_str("filter")) {
                            self.unparsed_filter(filter, &format!("{item_path}.aoe.aoe.filter"));
                        }
                    }
                    if let Some((_, fields)) = EVALUATED_VALUE_FIELDS.iter().find(|(name, _)| name == handler)
                    {
                        for field in *fields {
                            if let Some(value) = body.get_str(field) {
                                self.unparsed_values(value, &format!("{item_path}.{handler}.{field}"));
                            }
                        }
                    }
                    let loop_name = match *handler {
                        "for_each" => {
                            Some(body.get_str("as").and_then(|v| data_ops::text(Some(v))).unwrap_or("_item"))
                        }
                        "aoe" => Some(
                            body.get_str("as").and_then(|v| data_ops::text(Some(v))).unwrap_or("_aoe_target"),
                        ),
                        _ => None,
                    };
                    for branch in ["on_true", "on_false", "do", "consequence"] {
                        if let Some(nested) = body.get_str(branch) {
                            let scoped = branch == "do" && loop_name.is_some();
                            if scoped {
                                self.loops.push(loop_name.unwrap_or_default().to_owned());
                            }
                            self.effects(Some(nested), &format!("{item_path}.{handler}.{branch}"))?;
                            if scoped {
                                self.loops.pop();
                            }
                        }
                    }
                }
                Data::Str(_) if SCALAR_EFFECT_BODIES.contains(handler) => {}
                _ => self.push(format!("{item_path}.{handler}"), "effect body must be an object"),
            }
        }
        Ok(())
    }
}

/// `(path, message)` for executable keys the runtime would ignore, at most 16.
pub fn runtime_authoring_shape_errors(raw: &Data) -> EngineResult<Vec<(String, String)>> {
    let mut errors = collect(raw)?.errors;
    errors.truncate(16);
    Ok(errors)
}

/// `(path, message)` for every executable key the runtime would ignore: the ruleset check's list,
/// which admission cuts to its first 16 ([`runtime_authoring_shape_errors`]).
pub fn runtime_effect_field_errors(raw: &Data) -> EngineResult<Vec<(String, String)>> {
    Ok(collect(raw)?.errors)
}

/// `(path, message)` for every `set`, `increment` or `decrement` whose field has no `.` and isn't
/// a `_` variable. Such a write lands in the combat state under an empty key, where nothing reads
/// it. Package admission doesn't refuse it, so installed packages keep playing; the
/// Builder's draft check and `cargo xtask srd-lite check` do.
pub fn runtime_dot_less_writes(raw: &Data) -> EngineResult<Vec<(String, String)>> {
    Ok(collect(raw)?.dot_less)
}

/// `(path, message)` for every expression that doesn't parse: each string in an evaluated field
/// ([`EVALUATED_VALUE_FIELDS`]), which the executor would keep as its own text so that a broken
/// expression plays on as a string, and each condition (an effect's, a `require`'s, a tool's
/// pre-condition, a procedure's), which would fail the call wherever it's reached, and each `aoe`
/// filter, which would leave every creature out of the area. Package
/// admission doesn't refuse them; `cargo xtask srd-lite check` does.
pub fn runtime_unparsed_expressions(raw: &Data) -> EngineResult<Vec<(String, String)>> {
    Ok(collect(raw)?.unparsed)
}

fn collect(raw: &Data) -> EngineResult<Collector> {
    let mut collector =
        Collector { errors: Vec::new(), loops: Vec::new(), dot_less: Vec::new(), unparsed: Vec::new() };
    let Data::Dict(_) = raw else { return Ok(collector) };
    if let Some(Data::Dict(tools)) = raw.get_str("tools").or(Some(&Data::Dict(Vec::new()))) {
        for (name, tool) in tools {
            if let (Data::Str(name), Data::Dict(_)) = (name, tool) {
                for (index, (_, value)) in worked_out(tool).into_iter().enumerate() {
                    collector.unparsed_condition(
                        &Data::Str(value.to_owned()),
                        &format!("$.tools.{name}.{WORKS_OUT}[{index}].value"),
                    );
                }
                if let Some(Data::List(pre_conditions)) = tool.get_str("pre_conditions") {
                    for (index, pre_condition) in pre_conditions.iter().enumerate() {
                        if let Some(text) = pre_condition.get_str("condition") {
                            collector.unparsed_condition(
                                text,
                                &format!("$.tools.{name}.pre_conditions[{index}].condition"),
                            );
                        }
                    }
                }
                let effects = tool.get_str("effects").cloned().unwrap_or(Data::List(Vec::new()));
                collector.effects(Some(&effects), &format!("$.tools.{name}.effects"))?;
            }
        }
    }
    if let Some(Data::Dict(procedures)) = raw.get_str("procedures").or(Some(&Data::Dict(Vec::new()))) {
        for (name, procedure) in procedures {
            if let (Data::Str(name), Data::Dict(_)) = (name, procedure) {
                if let Some(text) = procedure.get_str("condition") {
                    collector.unparsed_condition(text, &format!("$.procedures.{name}.condition"));
                }
                let steps = procedure.get_str("steps").cloned().unwrap_or(Data::List(Vec::new()));
                let path = format!("$.procedures.{name}.steps");
                if let Data::List(step_list) = &steps {
                    if !validate_effects(&format!("procedure {name}"), step_list)?.is_empty() {
                        collector.push(
                            path.clone(),
                            "Procedure steps must use registered effects and valid declarations.",
                        );
                    }
                }
                collector.effects(Some(&steps), &path)?;
            }
        }
    }
    Ok(collector)
}
