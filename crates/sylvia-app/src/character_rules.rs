//! Read-only character constraints for the bounded Ruleset runtime.
//!
//! `validate_character_rules` admits a program through the engine's effect validation;
//! `prepare_character_rules` and `verify_character_rules` run it with the engine's executor.

use std::collections::BTreeSet;
use std::sync::Arc;
use sylvia_base::text::INT_RANGE_MESSAGE;
use sylvia_base::yaml::Data;
use sylvia_base::{json, text, Json, JsonMap};
use sylvia_domain::error::{DomainError, DomainResult, RulesetDiagnostic};
use sylvia_domain::json_read::same_value;
use sylvia_domain::json_read::{list_items, member, optional_member, python_text};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_engine::error::{EngineError, ErrorKind};
use sylvia_engine::exec::context::{Extras, NestedMode};
use sylvia_engine::exec::effects::execute_effects;
use sylvia_engine::exec::failed_values::described;
use sylvia_engine::exec::{Combat, ExecError, ExecTool, ExecutionContext, ToolHost};
use sylvia_engine::expr::{Dict, ExecutionBudget, Value};
use sylvia_engine::ruleset::expression_names::step_names;
use sylvia_engine::ruleset::validate_effects;
use sylvia_engine::Dice;

/// The read-only runtime effects a character validation may use.
const HANDLERS: [&str; 6] = ["set", "list_push", "require", "condition", "for_each", "table_lookup"];
const INVALID: &str = "character_initial_state_validation_invalid";
const FAILED: &str = "character_initial_state_validation_failed";
const NOT_VALIDATED: &str = "The Ruleset could not validate the character's declared choices.";

fn reject(code: &str, message: &str) -> DomainError {
    reject_for(code, message, None)
}

/// A refusal with `message`, which the player's card shows, and the values that couldn't be worked out.
fn reject_for(code: &str, message: &str, not_worked_out: Option<String>) -> DomainError {
    DomainError::command_rejected_with(
        message,
        code,
        vec![RulesetDiagnostic {
            code: code.into(),
            phase: "character_initial_state".into(),
            message: message.into(),
            actual: not_worked_out,
            path: Some("initial_state_validation".into()),
            guidance: Some(
                "Correct the indicated character choice or the Ruleset's validation declaration.".into(),
            ),
            ..Default::default()
        }],
    )
}

fn is_local(text: &str) -> bool {
    text.strip_prefix('_').is_some_and(|rest| {
        !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
    })
}

/// A JSON value as the runtime validator reads it. An integer beyond `i64` is refused by the
/// engine's declared limit (`differences.md`).
fn to_data(value: &Json) -> DomainResult<Data> {
    Ok(match value {
        Json::Null => Data::None,
        Json::Bool(flag) => Data::Bool(*flag),
        Json::Number(number) if !number.is_f64() => {
            Data::Int(number.as_i64().ok_or_else(|| DomainError::value(INT_RANGE_MESSAGE))?)
        }
        Json::Number(number) => Data::Float(number.as_f64().unwrap_or_default()),
        Json::String(text) => Data::Str(text.clone()),
        Json::Array(items) => Data::List(items.iter().map(to_data).collect::<DomainResult<_>>()?),
        Json::Object(map) => Data::Dict(
            map.iter()
                .map(|(key, item)| Ok((Data::Str(key.clone()), to_data(item)?)))
                .collect::<DomainResult<_>>()?,
        ),
    })
}

/// An unchecked engine failure, as its class.
fn engine_error(error: EngineError) -> DomainError {
    match error.kind {
        ErrorKind::ValueError => DomainError::value(error.message),
        ErrorKind::TypeError => DomainError::type_error(error.message),
        kind => DomainError::uncaught(kind.name(), error.message),
    }
}

/// The keys of `effect` that are among `names`, in `names`' order.
fn keys_among<'a>(effect: &JsonMap, names: &[&'a str]) -> Vec<&'a str> {
    names.iter().copied().filter(|name| effect.contains_key(*name)).collect()
}

/// Admit only local calculations, table reads and requirements, with no effectful callbacks. `None`
/// without a program.
pub fn validate_character_rules(program: Option<&Json>) -> DomainResult<Option<JsonMap>> {
    let Some(program) = program else { return Ok(None) };
    let Some(_) = program.as_object().filter(|map| {
        map.len() == 3 && ["description", "definitions", "effects"].iter().all(|key| map.contains_key(*key))
    }) else {
        return Err(reject(INVALID, "Character validation needs description, definitions and effects."));
    };
    let raw = canonical_json_bytes(program);
    if raw.len() > 1024 * 1024 {
        return Err(reject(INVALID, "Character validation exceeds its declaration size limit."));
    }
    // `json.loads(raw)`: the same value with every object's keys in sorted order.
    let value = read_back(raw);
    let description_ok =
        value["description"].as_str().is_some_and(|text| (1..=2000).contains(&text::len(text)));
    let effects = value["effects"].as_array().filter(|effects| !effects.is_empty());
    let (true, true, Some(effects)) = (description_ok, value["definitions"].is_object(), effects) else {
        return Err(reject(INVALID, "Character validation declarations are invalid."));
    };
    let empty = Json::Array(Vec::new());
    let mut pending: Vec<(&Json, usize)> = effects.iter().map(|effect| (effect, 0)).collect();
    let mut count = 0;
    while let Some((effect, depth)) = pending.pop() {
        count += 1;
        let effect = match effect.as_object() {
            Some(effect) if count <= 1024 && depth <= 32 => effect,
            _ => return Err(reject(INVALID, "Character validation exceeds its effect limit.")),
        };
        let mut handlers = keys_among(effect, &HANDLERS);
        if effect.get("condition").is_some_and(Json::is_string) && handlers.len() > 1 {
            handlers.retain(|handler| *handler != "condition");
        }
        let [handler] = handlers[..] else {
            return Err(reject(INVALID, "Character validation permits only read-only runtime effects."));
        };
        let mut allowed = vec![handler, "condition"];
        let mut branches: Vec<&Json> = Vec::new();
        if handler == "condition" {
            allowed.extend(["on_true", "on_false"]);
            if !effect[handler].is_string() {
                return Err(reject(INVALID, "Character validation uses flat conditional branches."));
            }
            branches.push(effect.get("on_true").unwrap_or(&empty));
            branches.push(effect.get("on_false").unwrap_or(&empty));
        } else {
            let Some(body) = effect[handler].as_object() else {
                return Err(reject(INVALID, "Character validation effect bodies must be objects."));
            };
            let local = match handler {
                "set" => body.get("field"),
                "list_push" => body.get("list"),
                "for_each" => {
                    branches.push(body.get("do").unwrap_or(&empty));
                    body.get("as")
                }
                "table_lookup" => {
                    allowed.push("store_as");
                    if !body
                        .get("table")
                        .and_then(Json::as_str)
                        .is_some_and(|table| table.starts_with("definitions."))
                    {
                        return Err(reject(
                            INVALID,
                            "Character validation tables must use local definitions.",
                        ));
                    }
                    effect.get("store_as")
                }
                _ => None,
            };
            if handler != "require" && !local.and_then(Json::as_str).is_some_and(is_local) {
                return Err(reject(INVALID, "Character validation may write only private local variables."));
            }
        }
        if effect.keys().any(|key| !allowed.contains(&key.as_str()))
            || branches.iter().any(|branch| !branch.is_array())
        {
            return Err(reject(INVALID, "Character validation has unsupported effect fields."));
        }
        for branch in branches {
            pending.extend(branch.as_array().into_iter().flatten().map(|nested| (nested, depth + 1)));
        }
    }
    let data: Vec<Data> = effects.iter().map(to_data).collect::<DomainResult<_>>()?;
    if !validate_effects("character_validation", &data).map_err(engine_error)?.is_empty() {
        return Err(reject(INVALID, "Character validation contains invalid runtime effects."));
    }
    Ok(Some(value))
}

/// Copy only the selected Ruleset's declared starting keys for campaign calculations, in canonical
/// (sorted) key order.
pub fn campaign_character_state(plan: &Json, namespace: &str) -> DomainResult<JsonMap> {
    let initial_state = member(plan, "initial_state")?;
    let mechanics = match optional_member(initial_state, "mechanics")? {
        Some(mechanics) => list_items(mechanics)?,
        None => Vec::new(),
    };
    let wanted = Json::String(namespace.to_owned());
    let mut result = JsonMap::new();
    for item in &mechanics {
        if same_value(member(item, "namespace")?, &wanted) {
            let key = python_text(member(item, "key")?);
            result.insert(key, member(item, "value")?.clone());
        }
    }
    Ok(read_back(canonical_json_bytes(&Json::Object(result))))
}

/// An object in sorted key order.
fn read_back(canonical: Vec<u8>) -> JsonMap {
    let text = String::from_utf8(canonical).expect("canonical JSON is UTF-8");
    match json::loads(&text) {
        Ok(Json::Object(map)) => map,
        _ => unreachable!("canonical JSON of an object reads back as one"),
    }
}

/// No tools: an admitted character validation runs no `call` effect.
struct NoTools {
    config: Value,
    definitions: Value,
}

impl ToolHost for NoTools {
    fn tool(&self, _name: &str) -> Option<&ExecTool> {
        None
    }
    fn ruleset_config(&self) -> &Value {
        &self.config
    }
    fn definitions(&self) -> &Value {
        &self.definitions
    }
}

/// `canonical_json_bytes(value)` of a runtime value, read back: finite JSON data only, else
/// `thaw_json_value`'s `TypeError`.
pub(crate) fn runtime_json(value: &Value) -> DomainResult<Json> {
    let refuse = || DomainError::type_error("Value is not JSON-compatible");
    let json = match value {
        Value::None => Json::Null,
        Value::Bool(flag) => Json::Bool(*flag),
        Value::Int(number) => Json::from(*number),
        Value::Float(number) => Json::Number(serde_json::Number::from_f64(*number).ok_or_else(refuse)?),
        Value::Str(text) => Json::String(text.to_string()),
        Value::List(items) | Value::Tuple(items) => {
            Json::Array(items.iter().map(runtime_json).collect::<DomainResult<_>>()?)
        }
        Value::Dict(map) => Json::Object(
            map.iter()
                .map(|(key, item)| Ok((key.clone(), runtime_json(item)?)))
                .collect::<DomainResult<_>>()?,
        ),
        Value::Object(_) | Value::Method(_) => return Err(refuse()),
    };
    Ok(json)
}

/// The runtime's dict of a JSON object.
pub(crate) fn runtime_dict(value: &Json) -> Dict {
    match Value::from_json(value) {
        Value::Dict(map) => (*map).clone(),
        _ => Dict::new(),
    }
}

/// `prepare_character_rules(...)`'s `check`: an admitted program with its fixed inputs.
pub struct PreparedCharacterRules {
    checked: Option<JsonMap>,
    /// The names the program's steps set or compare.
    names: Arc<BTreeSet<String>>,
    participant: Json,
    setting_data: Json,
    campaign_state: Json,
}

impl PreparedCharacterRules {
    /// Run the program on fresh private copies and return its local results, in canonical key
    /// order. Without a program, an empty result.
    pub fn check(&self, state: &Json) -> DomainResult<JsonMap> {
        Ok(self.check_noting(state)?.0)
    }

    /// [`check`](Self::check), and what the program couldn't work out while no requirement refused
    /// the character: each value with its reason, and the requirements that read one and passed.
    fn check_noting(&self, state: &Json) -> DomainResult<(JsonMap, Option<JsonMap>)> {
        let Some(checked) = &self.checked else { return Ok((JsonMap::new(), None)) };
        let mut inputs = JsonMap::new();
        inputs.insert("participant".into(), self.participant.clone());
        inputs.insert("state".into(), state.clone());
        inputs.insert("setting_data".into(), self.setting_data.clone());
        inputs.insert("campaign_state".into(), self.campaign_state.clone());
        let inputs = Json::Object(read_back(canonical_json_bytes(&Json::Object(inputs))));
        // Local lists can alias table values or literal effects. Keep every execution owned.
        let definitions = Value::from_json(&checked["definitions"]);
        let effects = Value::from_json(&checked["effects"]);
        let budget = ExecutionBudget::default();
        let mut dice = Dice::default();
        let host = NoTools { config: Value::dict(Dict::new()), definitions: definitions.clone() };
        let mut context = ExecutionContext {
            params: runtime_dict(&inputs),
            vars: Dict::new(),
            entities: Dict::new(),
            ruleset_config: Value::dict(Dict::new()),
            definitions,
            combat: Combat::own(Dict::new()),
            state_bridge: None,
            current_tool: "initial_state_validation".into(),
            extras: Extras::default(),
            budget: &budget,
            dice: &mut dice,
            choice: None,
            list_history: Vec::new(),
            procedure_executor: None,
            nested_mode: NestedMode::Package,
            names: Some(self.names.clone()),
        };
        // A gap refuses nobody by itself: only a requirement does. The diagnostic then names it, for the
        // ruleset's author; the player reads the requirement's own sentence.
        let refused = |code: &str, message: &str| match &budget.failed_values.borrow()[..] {
            [] => reject(code, message),
            failed => reject_for(code, message, Some(described(failed))),
        };
        match execute_effects(&effects, &mut context, &host) {
            Ok(()) => {}
            Err(ExecError::PreCondition { message, .. }) => {
                return Err(refused("character_initial_state_rule_rejected", &message))
            }
            Err(ExecError::Effect { .. }) => return Err(refused(FAILED, NOT_VALIDATED)),
            Err(other) => return Err(DomainError::uncaught(other.class_name(), other.message())),
        }
        let vars = runtime_json(&Value::dict(context.vars))?;
        Ok((read_back(canonical_json_bytes(&vars)), gaps_of(&budget)))
    }
}

/// The values a passed check couldn't work out, or nothing when it worked out all of them.
fn gaps_of(budget: &ExecutionBudget) -> Option<JsonMap> {
    let failed = budget.failed_values.borrow();
    if failed.is_empty() {
        return None;
    }
    let values =
        failed.iter().map(|one| serde_json::json!({"value": one.value, "reason": one.reason})).collect();
    let mut requirements = budget.met_on_a_gap.borrow().clone();
    requirements.sort();
    requirements.dedup();
    Some(JsonMap::from_iter([
        ("values".into(), Json::Array(values)),
        ("requirements".into(), Json::from(requirements)),
    ]))
}

/// Admit a program once; check each changing state with fresh private runtime data.
pub fn prepare_character_rules(
    participant: &Json,
    program: Option<&Json>,
    setting_data: Option<&Json>,
    campaign_state: Option<&Json>,
) -> DomainResult<PreparedCharacterRules> {
    let empty = || Json::Object(JsonMap::new());
    let checked = validate_character_rules(program)?;
    let names = match &checked {
        Some(checked) => step_names(&to_data(&checked["effects"])?),
        None => BTreeSet::new(),
    };
    Ok(PreparedCharacterRules {
        checked,
        names: Arc::new(names),
        participant: participant.clone(),
        setting_data: setting_data.cloned().unwrap_or_else(empty),
        campaign_state: campaign_state.cloned().unwrap_or_else(empty),
    })
}

/// Check private copies and return local results without mutation or external access.
pub fn verify_character_rules(
    participant: &Json,
    state: &Json,
    program: Option<&Json>,
    setting_data: Option<&Json>,
    campaign_state: Option<&Json>,
) -> DomainResult<JsonMap> {
    prepare_character_rules(participant, program, setting_data, campaign_state)?.check(state)
}

/// [`verify_character_rules`] of a character that is ready to play, and the private note its campaign
/// keeps when the program met a value it couldn't work out.
pub(crate) fn creation_gaps(
    participant: &Json,
    state: &Json,
    program: Option<&Json>,
    setting_data: Option<&Json>,
) -> DomainResult<Option<JsonMap>> {
    let (_, gaps) = prepare_character_rules(participant, program, setting_data, None)?.check_noting(state)?;
    Ok(gaps)
}
