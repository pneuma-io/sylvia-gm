//! Materialize and verify Ruleset-declared initial character state, and the admission checks for
//! its declaration.
//!
//! The calculations evaluate with the engine's expression evaluator, with its `required_inputs`
//! flag: a missing key under the creation inputs is a missing field instead of null. A `merge(...)`
//! result differs from 0.4.1's (`differences.md`, merge results in creation calculations).
//!
//! A value the maker writes and the rules know better is listed in the validation's `replaces`: the
//! rules' value takes its place when a character is made, and never in one already saved.

use crate::character_rules::{
    prepare_character_rules, runtime_json, validate_character_rules, verify_character_rules, REPLACES,
};
use crate::common::canonical;
use sylvia_base::{json, Json, JsonMap};
use sylvia_domain::error::{DomainError, DomainResult, RulesetDiagnostic};
use sylvia_domain::json_read::{python_text, same_value};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::package_library::ParticipantArtifactDeclaration;

use sylvia_domain::schema_admission::{validate_json_schema, validate_parameters};
use sylvia_engine::expr::parser::{parse_expression, Node};
use sylvia_engine::expr::{
    evaluate, Dict, EvalContext, EvalError, ExecutionBudget, ExpressionErrorKind, Value,
};

const MAX_CALCULATIONS: usize = 128;
const CALCULATIONS: &str = "initial_state_calculations";
const REPLACEMENTS: &str = "initial_state_validation.replaces";
const READABLE_ROOTS: [&str; 5] = ["participant", "state", "setting_data", "rules", "campaign_state"];
const DECLARABLE_TYPES: [&str; 7] = ["integer", "number", "string", "boolean", "null", "array", "object"];

fn rejection(code: &str, message: &str, path: &str, guidance: Option<&str>) -> DomainError {
    DomainError::command_rejected_with(
        "Initial character state is invalid",
        code,
        vec![RulesetDiagnostic {
            code: code.into(),
            phase: "character_initial_state".into(),
            message: message.into(),
            path: Some(path.into()),
            guidance: guidance.map(str::to_owned),
            ..Default::default()
        }],
    )
}

/// Field-level corrections from a `MechanicsRejected`, or one schema correction.
fn schema_rejection(error: &DomainError) -> DomainError {
    const CODE: &str = "character_initial_state_schema_invalid";
    let issues = error.mechanics().map(|details| details.validation_issues.as_slice()).unwrap_or_default();
    let diagnostics = if error.python_class() == "MechanicsRejected" && !issues.is_empty() {
        issues
            .iter()
            .take(16)
            .map(|issue| RulesetDiagnostic {
                code: CODE.into(),
                phase: "character_initial_state".into(),
                message: format!("The value at {} does not match the declared state schema.", issue.path),
                path: Some(issue.path.clone()),
                expected: issue.expected_type.clone(),
                actual: issue.actual_type.clone(),
                guidance: Some("Supply the required authored input with the declared JSON type.".into()),
                ..Default::default()
            })
            .collect()
    } else {
        vec![RulesetDiagnostic {
            code: CODE.into(),
            phase: "character_initial_state".into(),
            message: "The Ruleset's entity state schema is invalid.".into(),
            path: Some("entity_state_schema".into()),
            guidance: Some("Correct the Ruleset's declared entity state schema.".into()),
            ..Default::default()
        }]
    };
    DomainError::command_rejected_with(
        "Initial character state does not match its Ruleset schema",
        CODE,
        diagnostics,
    )
}

/// Whether `text` is a dotted path of identifiers.
fn is_field_path(text: &str) -> bool {
    text.split('.').all(|part| {
        let mut chars = part.chars();
        chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// An explicit, typed declaration of every part.
fn schema_declares_path(schema: &JsonMap, path: &str) -> bool {
    let mut current = schema;
    for part in path.split('.') {
        if current.get("type").unwrap_or(&Json::Null).as_str() != Some("object") {
            return false;
        }
        let Some(next) = current
            .get("properties")
            .and_then(Json::as_object)
            .and_then(|p| p.get(part))
            .and_then(Json::as_object)
        else {
            return false;
        };
        current = next;
    }
    match current.get("type") {
        // The schema is already admitted. A calculation may replace a nullable field, but the
        // traversal above does not invent children inside an empty object.
        Some(Json::Array(kinds)) => {
            kinds.len() == 2 && kinds.iter().any(|kind| kind.as_str() == Some("null"))
        }
        Some(Json::String(kind)) => DECLARABLE_TYPES.contains(&kind.as_str()),
        _ => false,
    }
}

/// The nodes directly inside one node.
pub(crate) fn expression_nodes(node: &Node) -> Vec<&Node> {
    match node {
        Node::Unary(_, operand) => vec![operand],
        Node::Binary(_, left, right) => vec![left, right],
        Node::Call(_, args) => args.iter().collect(),
        Node::Field(segments) => segments.iter().filter_map(|(_, index)| index.as_deref()).collect(),
        Node::Literal(_) => Vec::new(),
    }
}

/// The existing expression language with only creation input roots readable.
fn guard_expression(expression: &str, path: &str) -> DomainResult<Node> {
    let root = parse_expression(expression).map_err(|_| {
        rejection(
            "character_initial_state_expression_invalid",
            "The Ruleset's initial state expression is invalid.",
            path,
            Some("Correct the expression using the existing Ruleset expression syntax."),
        )
    })?;
    let mut pending = vec![&root];
    while let Some(node) = pending.pop() {
        if let Node::Field(segments) = node {
            if !READABLE_ROOTS.contains(&segments[0].0.as_str()) {
                return Err(rejection(
                    "character_initial_state_expression_invalid",
                    "Initial state expressions may read only participant, state, setting_data, read-only \
                     campaign_state and rules results.",
                    path,
                    None,
                ));
            }
        }
        pending.extend(expression_nodes(node));
    }
    Ok(root)
}

/// One item of a declared list that works a field out: `set`, and `condition` when it has one. Any
/// other key must be in `others`.
fn read_calculation(schema: &JsonMap, raw: &Json, base: &str, others: &[&str]) -> DomainResult<Calculation> {
    let invalid = |message: &str, path: &str| {
        rejection("character_initial_state_calculation_invalid", message, path, None)
    };
    let Some(raw) = raw.as_object().filter(|raw| {
        raw.contains_key("set")
            && raw.keys().all(|key| key == "set" || key == "condition" || others.contains(&key.as_str()))
    }) else {
        return Err(invalid("Each calculation must contain exactly set and an optional condition.", base));
    };
    let setting = raw["set"].as_object().filter(|setting| {
        setting.len() == 2 && setting.contains_key("field") && setting.contains_key("value")
    });
    let field = setting.and_then(|setting| setting["field"].as_str()).filter(|field| is_field_path(field));
    let value = setting.and_then(|setting| setting["value"].as_str()).filter(|value| !value.is_empty());
    let condition = raw.get("condition");
    let condition_ok =
        condition.is_none_or(|condition| condition.as_str().is_some_and(|text| !text.is_empty()));
    let (Some(field), Some(value), true) = (field, value, condition_ok) else {
        return Err(invalid("The calculation field and expressions are invalid.", base));
    };
    if !schema_declares_path(schema, field) {
        return Err(invalid(
            "A calculated field must be explicitly declared by the entity state schema.",
            &format!("{base}.set.field"),
        ));
    }
    Ok((field.to_owned(), value.to_owned(), condition.and_then(Json::as_str).map(str::to_owned)))
}

/// Whether one field is inside the other.
fn overlaps(field: &str, other: &str) -> bool {
    field.starts_with(&format!("{other}.")) || other.starts_with(&format!("{field}."))
}

/// The admitted `(field, value, condition)` calculations, in order.
fn calculation_contract(schema: &JsonMap, calculations: &[Json]) -> DomainResult<Vec<Calculation>> {
    if let Err(error) = validate_json_schema(schema, "Initial entity state schema") {
        if matches!(error.python_class(), "CommandRejected" | "MechanicsRejected") {
            return Err(schema_rejection(&error));
        }
        return Err(error);
    }
    if schema.get("type").unwrap_or(&Json::Null).as_str() != Some("object") {
        return Err(rejection(
            "character_initial_state_schema_invalid",
            "The initial entity state schema must describe an object.",
            "entity_state_schema.type",
            None,
        ));
    }
    if calculations.len() > MAX_CALCULATIONS {
        return Err(rejection(
            "character_initial_state_calculations_invalid",
            "Initial state calculations must be a bounded ordered array.",
            "initial_state_calculations",
            None,
        ));
    }
    let mut admitted = Vec::new();
    let mut targets: Vec<String> = Vec::new();
    for (index, raw) in calculations.iter().enumerate() {
        let base = format!("{CALCULATIONS}[{index}]");
        let (field, value, condition) = read_calculation(schema, raw, &base, &[])?;
        if targets.iter().any(|target| overlaps(&field, target)) {
            return Err(rejection(
                "character_initial_state_calculation_invalid",
                "Calculated fields cannot overlap a calculated parent or child field.",
                &format!("{base}.set.field"),
                None,
            ));
        }
        if !targets.contains(&field) {
            targets.push(field.clone());
        }
        guard_expression(&value, &format!("{base}.set.value"))?;
        if let Some(condition) = &condition {
            guard_expression(condition, &format!("{base}.condition"))?;
        }
        admitted.push((field, value, condition));
    }
    Ok(admitted)
}

/// A field the maker writes and the rules work out: `calculation` gives the rules' value, and `from`
/// says in words what it is made of.
struct Replacement {
    calculation: Calculation,
    from: String,
}

/// The validation's admitted `replaces`, in order. Such a field stays the maker's to write, so the
/// calculations never own it too.
fn replacement_contract(
    schema: &JsonMap,
    calculations: &[Calculation],
    validation: Option<&Json>,
) -> DomainResult<Vec<Replacement>> {
    let invalid = |message: &str, path: &str| {
        rejection("character_initial_state_replacement_invalid", message, path, None)
    };
    let Some(declared) = validation.and_then(|program| program.get(REPLACES)) else { return Ok(Vec::new()) };
    let Some(items) = declared.as_array().filter(|items| (1..=MAX_CALCULATIONS).contains(&items.len()))
    else {
        return Err(invalid("The replaced values must be a bounded array.", REPLACEMENTS));
    };
    let mut admitted: Vec<Replacement> = Vec::new();
    for (index, raw) in items.iter().enumerate() {
        let base = format!("{REPLACEMENTS}[{index}]");
        let calculation = read_calculation(schema, raw, &base, &["from"])?;
        let field = &calculation.0;
        let taken = calculations
            .iter()
            .map(|(field, ..)| field)
            .chain(admitted.iter().map(|other| &other.calculation.0))
            .any(|other| other == field || overlaps(field, other));
        if taken {
            return Err(invalid(
                "A replaced field is set once, and by no calculation.",
                &format!("{base}.set.field"),
            ));
        }
        let Some(from) = raw["from"].as_str().filter(|from| !from.is_empty()) else {
            return Err(invalid("A replaced value says what it is made of.", &format!("{base}.from")));
        };
        let expressions = [("set.value", Some(calculation.1.as_str())), ("from", Some(from))];
        let condition = [("condition", calculation.2.as_deref())];
        for (part, expression) in expressions.into_iter().chain(condition) {
            let Some(expression) = expression else { continue };
            let path = format!("{base}.{part}");
            if reads_root(&guard_expression(expression, &path)?, "campaign_state") {
                return Err(invalid("A character is made before any campaign it may join.", &path));
            }
        }
        let from = from.to_owned();
        admitted.push(Replacement { calculation, from });
    }
    Ok(admitted)
}

/// `validate_initial_character_contract(entity_state_schema, initial_state_calculations,
/// initial_state_validation)`: check the whole declaration before admitting a usable Ruleset
/// package.
pub fn validate_initial_character_contract(
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
    initial_state_validation: Option<&Json>,
) -> DomainResult<()> {
    let calculations = calculation_contract(entity_state_schema, initial_state_calculations)?;
    // JSON `null` means no character rules.
    let validation = program(initial_state_validation);
    validate_character_rules(validation)?;
    replacement_contract(entity_state_schema, &calculations, validation)?;
    Ok(())
}

/// Calculated paths removed from `required` lists, their type declarations kept; re-read from
/// canonical bytes, so keys are sorted.
fn authored_schema(schema: &JsonMap, calculated: &[String]) -> JsonMap {
    let text = String::from_utf8(canonical_json_bytes(&Json::Object(schema.clone())))
        .expect("canonical JSON is UTF-8");
    let Ok(Json::Object(mut result)) = json::loads(&text) else {
        unreachable!("an object reads back as one")
    };
    for path in calculated {
        let parts: Vec<&str> = path.split('.').collect();
        let mut current: Option<&mut JsonMap> = Some(&mut result);
        for (index, part) in parts.iter().enumerate() {
            let Some(object) = current.take() else { break };
            if let Some(Json::Array(required)) = object.get_mut("required") {
                if let Some(at) = required.iter().position(|item| same_value(item, &Json::from(*part))) {
                    required.remove(at);
                }
            }
            if index == parts.len() - 1 {
                break;
            }
            current = object
                .get_mut("properties")
                .and_then(Json::as_object_mut)
                .and_then(|p| p.get_mut(*part))
                .and_then(Json::as_object_mut);
        }
    }
    result
}

/// The authored input shape, without the fields Ruleset calculations own.
pub fn initial_character_input_schema(
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
) -> DomainResult<JsonMap> {
    let calculations = calculation_contract(entity_state_schema, initial_state_calculations)?;
    let fields: Vec<String> = calculations.into_iter().map(|(field, _, _)| field).collect();
    let mut result = authored_schema(entity_state_schema, &fields);
    for field in &fields {
        let parts: Vec<&str> = field.split('.').collect();
        let mut current = &mut result;
        for part in &parts[..parts.len() - 1] {
            current = current
                .get_mut("properties")
                .and_then(Json::as_object_mut)
                .and_then(|p| p.get_mut(*part))
                .and_then(Json::as_object_mut)
                .ok_or_else(|| DomainError::uncaught("KeyError", sylvia_base::text::repr(part)))?;
        }
        if let Some(properties) = current.get_mut("properties").and_then(Json::as_object_mut) {
            properties.shift_remove(parts[parts.len() - 1]);
        }
    }
    Ok(result)
}

type Calculation = (String, String, Option<String>);

fn canonical_object(value: &Json) -> JsonMap {
    match canonical(value) {
        Json::Object(map) => map,
        _ => JsonMap::new(),
    }
}

/// Whether any field read starts at `name`.
fn reads_root(node: &Node, name: &str) -> bool {
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        if matches!(current, Node::Field(segments) if segments[0].0 == name) {
            return true;
        }
        pending.extend(expression_nodes(current));
    }
    false
}

/// The value at a dotted path, or `None` when it is missing.
fn read_path<'a>(root: &'a JsonMap, path: &str) -> Option<&'a Json> {
    let mut parts = path.split('.');
    let mut current = root.get(parts.next()?)?;
    for part in parts {
        current = current.as_object()?.get(part)?;
    }
    Some(current)
}

fn remove_path(root: &mut JsonMap, path: &str) {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current = root;
    for part in &parts[..parts.len() - 1] {
        match current.get_mut(*part) {
            Some(Json::Object(next)) => current = next,
            _ => return,
        }
    }
    current.shift_remove(parts[parts.len() - 1]);
}

/// Missing or null parents become objects.
fn set_path(root: &mut JsonMap, path: &str, value: Json) -> DomainResult<()> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut current = root;
    for part in &parts[..parts.len() - 1] {
        let existing = current.entry(part.to_string()).or_insert(Json::Null);
        if existing.is_null() {
            *existing = Json::Object(JsonMap::new());
        }
        let Json::Object(next) = existing else {
            return Err(rejection(
                "character_initial_state_calculation_failed",
                "A calculated field's parent is not an object.",
                &format!("entity_state.{path}"),
                None,
            ));
        };
        current = next;
    }
    current.insert(parts[parts.len() - 1].to_owned(), value);
    Ok(())
}

/// How a calculation failure is treated: a refusal passes through, a missing input and the
/// calculation errors (expression, type, value, arithmetic) become rejections, anything else
/// escapes.
enum Failure {
    Missing,
    Calculation,
    Escape,
}

fn failure_of(class: &str, is_value_error: bool) -> Failure {
    match class {
        "FieldNotFoundError" => Failure::Missing,
        "ExpressionError" | "TypeError" | "ValueError" | "ZeroDivisionError" | "OverflowError"
        | "FloatingPointError" | "ArithmeticError" => Failure::Calculation,
        _ if is_value_error => Failure::Calculation,
        _ => Failure::Escape,
    }
}

fn calculation_error(failure: Failure, path: &str, escape: DomainError) -> DomainError {
    match failure {
        Failure::Missing => rejection(
            "character_initial_state_input_missing",
            "A required expression input is unavailable.",
            path,
            Some("Supply the missing authored input or correct the calculation."),
        ),
        Failure::Calculation => rejection(
            "character_initial_state_calculation_failed",
            "The Ruleset could not calculate the declared starting value.",
            path,
            Some("Supply every required input and correct the calculation."),
        ),
        Failure::Escape => escape,
    }
}

fn is_command_rejected(error: &DomainError) -> bool {
    matches!(error.python_class(), "CommandRejected" | "MechanicsRejected")
}

/// A character-rules check inside a calculation: a refusal as it is, other classes as calculation
/// errors.
fn rules_error(error: DomainError, path: &str) -> DomainError {
    if is_command_rejected(&error) {
        return error;
    }
    let failure = failure_of(error.python_class(), error.is_value_error());
    calculation_error(failure, path, error)
}

fn eval_error(error: EvalError, path: &str) -> DomainError {
    let escape = DomainError::uncaught(error.class_name(), error.to_string());
    let failure = match &error {
        EvalError::Expression(inner) if inner.kind == ExpressionErrorKind::FieldNotFound => Failure::Missing,
        EvalError::Expression(_) => Failure::Calculation,
        EvalError::Py(inner) => failure_of(inner.kind.name(), false),
    };
    calculation_error(failure, path, escape)
}

/// What an expression of the declaration may read: the character, the state so far, and the rules'
/// own results.
struct Readable {
    participant: Value,
    setting_data: Value,
    campaign_state: Value,
}

impl Readable {
    fn new(participant: &Json, setting_data: Option<&Json>, campaign_state: Option<&Json>) -> Self {
        let empty = Json::Object(JsonMap::new());
        Self {
            participant: Value::from_json(&canonical(participant)),
            setting_data: Value::from_json(&canonical(setting_data.unwrap_or(&empty))),
            campaign_state: Value::from_json(&canonical(campaign_state.unwrap_or(&empty))),
        }
    }

    /// The names of one expression, before the rules' results are in.
    fn params(&self, state: &Json) -> Dict {
        let mut params = Dict::new();
        params.insert("participant".into(), self.participant.clone());
        params.insert("state".into(), Value::from_json(state));
        params.insert("setting_data".into(), self.setting_data.clone());
        params.insert("rules".into(), Value::dict(Dict::new()));
        params.insert("campaign_state".into(), self.campaign_state.clone());
        params
    }
}

fn evaluate_in(node: &Node, params: &Dict, budget: &ExecutionBudget, path: &str) -> DomainResult<Value> {
    let (vars, entities, none) = (Dict::new(), Dict::new(), Value::None);
    let context = EvalContext {
        params,
        vars: &vars,
        entities: &entities,
        combat_state: &none,
        ruleset_config: &none,
        definitions: &none,
        budget: Some(budget),
        required_inputs: true,
    };
    evaluate(node, &context).map_err(|error| eval_error(error, path))
}

/// A worked-out value as finite JSON within the Character File limit.
fn finite_json(value: &Value, path: &str) -> DomainResult<Json> {
    let finite = || {
        rejection(
            "character_initial_state_calculation_failed",
            "A calculation must produce finite JSON data within the Character File limit.",
            path,
            None,
        )
    };
    let json = runtime_json(value).map_err(|_| finite())?;
    if canonical_json_bytes(&json).len() > 256 * 1024 {
        return Err(finite());
    }
    Ok(canonical(&json))
}

/// The fields a validation `replaces`, in order.
pub fn replaced_fields(validation: &JsonMap) -> Vec<String> {
    let items = validation.get(REPLACES).and_then(Json::as_array).into_iter().flatten();
    items.filter_map(|item| item["set"]["field"].as_str()).map(str::to_owned).collect()
}

/// The declaration a copy of a finished character is saved by: its written values stay as they are.
pub fn keeping_written_values(
    declaration: &ParticipantArtifactDeclaration,
) -> ParticipantArtifactDeclaration {
    let mut kept = declaration.clone();
    if let Some(validation) = &mut kept.initial_state_validation {
        validation.shift_remove(REPLACES);
    }
    kept
}

/// Apply each calculation in order to a copy of the authored state.
fn calculate(
    participant: &Json,
    authored_state: &Json,
    calculations: &[Calculation],
    setting_data: Option<&Json>,
    validation: Option<&Json>,
    campaign_state: Option<&Json>,
) -> DomainResult<JsonMap> {
    let mut state = canonical_object(authored_state);
    let readable = Readable::new(participant, setting_data, campaign_state);
    let check_rules = prepare_character_rules(participant, validation, setting_data, campaign_state)?;
    for (index, (field, expression, condition)) in calculations.iter().enumerate() {
        let base = format!("{CALCULATIONS}[{index}]");
        let value_path = format!("{base}.set.value");
        let condition_path = format!("{base}.condition");
        let state_json = Json::Object(state.clone());
        let mut params = readable.params(&state_json);
        let rules = |path: &str| -> DomainResult<Value> {
            let results = check_rules.check(&state_json).map_err(|error| rules_error(error, path))?;
            Ok(Value::from_json(&Json::Object(results)))
        };
        let budget = ExecutionBudget::default();
        if let Some(condition) = condition {
            let node = guard_expression(condition, &condition_path)?;
            if reads_root(&node, "rules") {
                params.insert("rules".into(), rules(&condition_path)?);
            }
            if !evaluate_in(&node, &params, &budget, &condition_path)?.truthy() {
                continue;
            }
        }
        let node = guard_expression(expression, &value_path)?;
        if reads_root(&node, "rules") && !params["rules"].truthy() {
            params.insert("rules".into(), rules(&value_path)?);
        }
        let value = evaluate_in(&node, &params, &budget, &value_path)?;
        set_path(&mut state, field, finite_json(&value, &value_path)?)?;
    }
    Ok(state)
}

/// A value the rules work out where a maker writes one.
#[derive(Debug, Clone, PartialEq)]
pub struct RulesValue {
    /// The field's path in the character's state.
    pub field: String,
    /// What the maker, or the saved character, has there.
    pub written: Json,
    /// What the rules make it.
    pub value: Json,
    /// What the rules' value is made of, in the Ruleset's words.
    pub from: String,
}

impl RulesValue {
    pub fn as_payload(&self) -> Json {
        serde_json::json!({"field": self.field, "written": self.written, "value": self.value, "from": self.from})
    }

    pub fn differs(&self) -> bool {
        !same_value(&self.written, &self.value)
    }
}

/// The rules' value for each of `replacements` that applies to a complete state. `results` is what
/// the rules worked out for that state.
fn rules_values(
    readable: &Readable,
    state: &JsonMap,
    results: &JsonMap,
    replacements: &[Replacement],
) -> DomainResult<Vec<RulesValue>> {
    let mut params = readable.params(&Json::Object(state.clone()));
    params.insert("rules".into(), Value::from_json(&Json::Object(results.clone())));
    let mut found = Vec::new();
    for (index, Replacement { calculation: (field, value, condition), from }) in
        replacements.iter().enumerate()
    {
        let worked_out = |expression: &str, part: &str| -> DomainResult<Value> {
            let path = format!("{REPLACEMENTS}[{index}].{part}");
            let budget = ExecutionBudget::default();
            evaluate_in(&guard_expression(expression, &path)?, &params, &budget, &path)
        };
        if let Some(condition) = condition {
            if !worked_out(condition, "condition")?.truthy() {
                continue;
            }
        }
        let value_path = format!("{REPLACEMENTS}[{index}].set.value");
        found.push(RulesValue {
            field: field.clone(),
            written: read_path(state, field).cloned().unwrap_or(Json::Null),
            value: finite_json(&worked_out(value, "set.value")?, &value_path)?,
            from: python_text(&runtime_json(&worked_out(from, "from")?)?),
        });
    }
    Ok(found)
}

/// Validate state against its schema, reporting a refusal as a schema rejection.
fn validate_state(value: &JsonMap, schema: &JsonMap) -> DomainResult<()> {
    validate_parameters(value, schema).map_err(|error| {
        if is_command_rejected(&error) {
            schema_rejection(&error)
        } else {
            error
        }
    })
}

/// The declaration's validation program; JSON `null` is none.
fn program(validation: Option<&Json>) -> Option<&Json> {
    validation.filter(|value| !value.is_null())
}

/// [`materialize_state`] without what the rules put right.
pub fn materialize_initial_character_state(
    participant: &Json,
    authored_state: &JsonMap,
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
    initial_state_validation: Option<&Json>,
    setting_data: Option<&Json>,
) -> DomainResult<JsonMap> {
    materialize_state(
        participant,
        authored_state,
        entity_state_schema,
        initial_state_calculations,
        initial_state_validation,
        setting_data,
    )
    .map(|(state, _)| state)
}

/// Calculate Ruleset-owned outputs and validate one complete initial state. A value the validation
/// `replaces` becomes the rules' own, and each one that applies is returned with what was written.
pub(crate) fn materialize_state(
    participant: &Json,
    authored_state: &JsonMap,
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
    initial_state_validation: Option<&Json>,
    setting_data: Option<&Json>,
) -> DomainResult<(JsonMap, Vec<RulesValue>)> {
    let calculations = calculation_contract(entity_state_schema, initial_state_calculations)?;
    for (field, _, _) in &calculations {
        if read_path(authored_state, field).is_some() {
            return Err(rejection(
                "character_initial_state_calculated_field_authored",
                "A Ruleset-calculated field was supplied as authored input.",
                &format!("entity_state.{field}"),
                Some("Remove the calculated field and let the Ruleset produce it."),
            ));
        }
    }
    let fields: Vec<String> = calculations.iter().map(|(field, _, _)| field.clone()).collect();
    validate_state(authored_state, &authored_schema(entity_state_schema, &fields))?;
    let validation = program(initial_state_validation);
    let replacements = replacement_contract(entity_state_schema, &calculations, validation)?;
    let complete = |authored: &JsonMap| -> DomainResult<(JsonMap, JsonMap)> {
        let authored = Json::Object(authored.clone());
        let state = calculate(participant, &authored, &calculations, setting_data, validation, None)?;
        validate_state(&state, entity_state_schema)?;
        let whole = Json::Object(state.clone());
        let results = verify_character_rules(participant, &whole, validation, setting_data, None)?;
        Ok((state, results))
    };
    let (completed, results) = complete(authored_state)?;
    let readable = Readable::new(participant, setting_data, None);
    let values = rules_values(&readable, &completed, &results, &replacements)?;
    if !values.iter().any(RulesValue::differs) {
        return Ok((completed, values));
    }
    // The other outputs follow the rules' values, so they are all worked out again.
    let mut put_right = authored_state.clone();
    for value in &values {
        set_path(&mut put_right, &value.field, value.value.clone())?;
    }
    Ok((complete(&put_right)?.0, values))
}

/// [`verify_state`] without the rules' values.
pub fn verify_initial_character_state(
    participant: &Json,
    complete_state: &JsonMap,
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
    initial_state_validation: Option<&Json>,
    setting_data: Option<&Json>,
) -> DomainResult<JsonMap> {
    verify_state(
        participant,
        complete_state,
        entity_state_schema,
        initial_state_calculations,
        initial_state_validation,
        setting_data,
    )
    .map(|(state, _)| state)
}

/// Recompute calculated fields and reject a stale or inconsistent saved state. A value the validation
/// `replaces` stays as it was saved; the rules' own is returned beside it.
pub(crate) fn verify_state(
    participant: &Json,
    complete_state: &JsonMap,
    entity_state_schema: &JsonMap,
    initial_state_calculations: &[Json],
    initial_state_validation: Option<&Json>,
    setting_data: Option<&Json>,
) -> DomainResult<(JsonMap, Vec<RulesValue>)> {
    let calculations = calculation_contract(entity_state_schema, initial_state_calculations)?;
    let original = canonical_object(&Json::Object(complete_state.clone()));
    let mut authored = original.clone();
    for (field, _, _) in &calculations {
        remove_path(&mut authored, field);
    }
    let validation = program(initial_state_validation);
    let expected =
        calculate(participant, &Json::Object(authored), &calculations, setting_data, validation, None)?;
    for (field, _, _) in &calculations {
        let matches = match (read_path(&original, field), read_path(&expected, field)) {
            (None, None) => true,
            (Some(saved), Some(recomputed)) => same_value(saved, recomputed),
            _ => false,
        };
        if !matches {
            return Err(rejection(
                "character_initial_state_calculated_value_mismatch",
                "A saved Ruleset-calculated field does not match its declared calculation.",
                &format!("entity_state.{field}"),
                Some("Repair the Character File through Builder before using it."),
            ));
        }
    }
    validate_state(&original, entity_state_schema)?;
    let whole = Json::Object(original.clone());
    let results = verify_character_rules(participant, &whole, validation, setting_data, None)?;
    let replacements = replacement_contract(entity_state_schema, &calculations, validation)?;
    let readable = Readable::new(participant, setting_data, None);
    // They only inform, so a saved character they can't be worked out for is as good as ever.
    let values = rules_values(&readable, &original, &results, &replacements).unwrap_or_default();
    Ok((original, values))
}

/// `initialize_campaign_character_state(participant, state, declaration, campaign_state,
/// setting_data)`: apply only the calculations that read `campaign_state`, preserving injuries
/// and source cards.
pub fn initialize_campaign_character_state(
    participant: &Json,
    state: &JsonMap,
    declaration: &ParticipantArtifactDeclaration,
    campaign_state: &Json,
    setting_data: Option<&Json>,
) -> DomainResult<JsonMap> {
    let Some(schema) = &declaration.entity_state_schema else {
        return Ok(canonical_object(&Json::Object(state.clone())));
    };
    let calculations: Vec<Json> =
        declaration.initial_state_calculations.iter().cloned().map(Json::Object).collect();
    let selected: Vec<Calculation> = calculation_contract(schema, &calculations)?
        .into_iter()
        .filter(|(_, value, condition)| {
            [Some(value.as_str()), condition.as_deref()].into_iter().flatten().any(|expression| {
                parse_expression(expression).is_ok_and(|node| reads_root(&node, "campaign_state"))
            })
        })
        .collect();
    let validation = declaration.initial_state_validation.clone().map(Json::Object);
    calculate(
        participant,
        &Json::Object(state.clone()),
        &selected,
        setting_data,
        validation.as_ref(),
        Some(campaign_state),
    )
}

/// Recheck fields and choices after placement, preserving authored injuries and positions.
pub fn verify_placed_character(
    participant: &Json,
    state: &JsonMap,
    declaration: &ParticipantArtifactDeclaration,
    setting_data: Option<&Json>,
) -> DomainResult<()> {
    if let Some(schema) = &declaration.entity_state_schema {
        // Placement may add runtime fields such as token IDs and positions. Existing character
        // fields still retain their declared types, ranges and nested extension policies.
        let mut schema = schema.clone();
        schema.insert("additionalProperties".into(), Json::Bool(true));
        validate_state(state, &schema)?;
    }
    let validation = declaration.initial_state_validation.clone().map(Json::Object);
    verify_character_rules(
        participant,
        &Json::Object(state.clone()),
        validation.as_ref(),
        setting_data,
        None,
    )?;
    Ok(())
}
