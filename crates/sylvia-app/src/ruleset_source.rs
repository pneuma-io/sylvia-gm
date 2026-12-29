//! Compile compact Builder-authored Ruleset source into one normalized package draft.
//!
//! A YAML container reached twice is written as an anchor and aliases (`&id001`, `*id001`), and
//! a deep copy keeps sharing inside what it copies, so a YAML alias inside `definitions` or one
//! procedure reaches the hashed `runtime/ruleset.yaml` as an anchor. This module therefore keeps
//! the source's object graph (`Py`, containers shared by reference), with a deep copy's memo,
//! and converts to JSON only where JSON is encoded. The hashes depend on it.

use crate::character_rules::REPLACES;
use crate::package_materialization::{NormalizedPackageDraft, Payloads};
use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::float_repr;
use sylvia_base::text;
use sylvia_base::yaml::{self, Keys, Loaded, Object, ObjectId, Options, Value};
use sylvia_base::Json;
use sylvia_domain::character_corrections::{check_character_corrections, CHARACTER_CORRECTIONS_PATH};
use sylvia_domain::content::{validate_content_shape, RULESET_TESTS_PATH};
use sylvia_domain::effects_file::{parse_effects_file, EFFECTS_PATH};
use sylvia_domain::error::{DomainError, DomainResult, RulesetDiagnostic};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::package_library::{
    ENGINE_FEATURE_CHARACTER_BUILDING, ENGINE_FEATURE_CHARACTER_FEATURES, ENGINE_FEATURE_CHARACTER_REPLACES,
    ENGINE_FEATURE_DRY_RUN, ENGINE_FEATURE_EFFECTS, ENGINE_FEATURE_PANEL_WORKSPACES,
    ENGINE_FEATURE_SHOT_EFFECTS, ENGINE_FEATURE_SPATIAL_CLEARANCE, ENGINE_FEATURE_SPATIAL_MUTATION,
    ENGINE_FEATURE_SPATIAL_PATH_AWAY, ENGINE_FEATURE_SPATIAL_PATH_MOVING_ENTITY,
    ENGINE_FEATURE_SPATIAL_ROUTE_PRICING, ENGINE_FEATURE_TACTICAL_GRID,
};
use sylvia_domain::panel_layout::PANEL_LAYOUT_PATH;
use sylvia_domain::player_changes::{check_player_changes, PLAYER_CHANGES_PATH};
use sylvia_domain::ruleset_tests::validate_ruleset_tests;
use sylvia_domain::starting_state::{
    PRIVATE_STATE_FEATURE, REQUIRED_STARTING_STATE_FEATURE, STARTING_STATE_FEATURE,
};
use sylvia_domain::yaml_bounds::{validate_yaml_graph, YamlGraphLimits};
use sylvia_engine::ruleset::runtime_tables::FAILED_VALUES;

pub const COMPACT_RULESET_SOURCE: &str = "ruleset-source.yaml";
const SOURCE_DEPTH_LIMIT: usize = 64;
const SOURCE_NODE_LIMIT: usize = 250_000;
const SOURCE_KEYS: [&str; 11] = [
    "format",
    "id",
    "version",
    "label",
    "publisher",
    "mechanic_families",
    "public_actions",
    "private_mechanics",
    "definitions",
    "participant_artifacts",
    "operating_guide",
];
const RESOLUTIONS: [&str; 5] =
    ["engine_family", "engine_specialized", "hybrid", "gm_adjudicated", "unsupported"];
const INVALID: &str = "Builder Ruleset source is invalid";
const INVALID_CODE: &str = "builder_ruleset_source_invalid";

/// `CompiledRulesetSource`: the generated package draft plus the compatibility facts it selected.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledRulesetSource {
    pub draft: NormalizedPackageDraft,
    pub required_engine_features: Vec<String>,
}

// ── The source's object graph ──────────────────────────────────────────────────────────────

type List = Rc<RefCell<Vec<Py>>>;
type Dict = Rc<RefCell<Vec<(String, Py)>>>;

/// A value of the source: JSON-compatible data, containers shared by reference.
#[derive(Debug, Clone)]
enum Py {
    None,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(String),
    List(List),
    Dict(Dict),
}

fn dict(pairs: Vec<(String, Py)>) -> Py {
    Py::Dict(Rc::new(RefCell::new(pairs)))
}

fn list(items: Vec<Py>) -> Py {
    Py::List(Rc::new(RefCell::new(items)))
}

fn text(value: &str) -> Py {
    Py::Str(value.to_owned())
}

impl Py {
    fn as_dict(&self) -> Option<&Dict> {
        match self {
            Py::Dict(map) => Some(map),
            _ => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Py::Str(value) => Some(value),
            _ => None,
        }
    }

    fn type_name(&self) -> &'static str {
        match self {
            Py::None => "NoneType",
            Py::Bool(_) => "bool",
            Py::Int(_) => "int",
            Py::Float(_) => "float",
            Py::Str(_) => "str",
            Py::List(_) => "list",
            Py::Dict(_) => "dict",
        }
    }

    /// `mapping.get(key)` (a reference to the same object).
    fn get(&self, key: &str) -> Option<Py> {
        let map = self.as_dict()?.borrow();
        map.iter().find(|(name, _)| name == key).map(|(_, value)| value.clone())
    }

    fn contains(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// `mapping[key] = value`: a present key keeps its place.
    fn set(&self, key: &str, value: Py) {
        let mut map = self.as_dict().expect("a dict").borrow_mut();
        match map.iter_mut().find(|(name, _)| name == key) {
            Some((_, slot)) => *slot = value,
            None => map.push((key.to_owned(), value)),
        }
    }

    fn pop(&self, key: &str) -> Py {
        let mut map = self.as_dict().expect("a dict").borrow_mut();
        match map.iter().position(|(name, _)| name == key) {
            Some(index) => map.remove(index).1,
            None => Py::None,
        }
    }

    /// `mapping[key]` for a key the caller has already required.
    fn item(&self, key: &str) -> Py {
        self.get(key).expect("a required field")
    }

    fn keys(&self) -> Vec<String> {
        self.as_dict()
            .map(|map| map.borrow().iter().map(|(key, _)| key.clone()).collect())
            .unwrap_or_default()
    }

    fn values(&self) -> Vec<Py> {
        match self {
            Py::Dict(map) => map.borrow().iter().map(|(_, value)| value.clone()).collect(),
            Py::List(items) => items.borrow().clone(),
            _ => Vec::new(),
        }
    }

    /// Whether the value is `true`.
    fn is_true(&self) -> bool {
        matches!(self, Py::Bool(true))
    }

    /// Equality with text.
    fn eq_str(&self, other: &str) -> bool {
        self.as_str() == Some(other)
    }

    /// A scalar as substitution embeds it.
    fn str_scalar(&self) -> String {
        match self {
            Py::Str(value) => value.clone(),
            Py::Int(value) => value.to_string(),
            Py::Float(value) => float_repr(*value),
            Py::Bool(true) => "True".into(),
            Py::Bool(false) => "False".into(),
            _ => unreachable!("only scalars are embedded"),
        }
    }

    /// Membership in a set of text; a list or dict is a type error.
    fn in_text_set(&self, members: &[&str]) -> DomainResult<bool> {
        match self {
            Py::List(_) | Py::Dict(_) => {
                Err(DomainError::type_error(format!("unhashable type: '{}'", self.type_name())))
            }
            Py::Str(value) => Ok(members.contains(&value.as_str())),
            _ => Ok(false),
        }
    }

    /// The JSON value, sharing expanded (the graph has no cycles by now).
    fn to_json(&self) -> Json {
        match self {
            Py::None => Json::Null,
            Py::Bool(flag) => Json::Bool(*flag),
            Py::Int(number) => Json::from(*number),
            Py::Float(number) => {
                serde_json::Number::from_f64(*number).map(Json::Number).unwrap_or(Json::Null)
            }
            Py::Str(value) => Json::String(value.clone()),
            Py::List(items) => Json::Array(items.borrow().iter().map(Py::to_json).collect()),
            Py::Dict(map) => {
                Json::Object(map.borrow().iter().map(|(key, value)| (key.clone(), value.to_json())).collect())
            }
        }
    }
}

/// Containers copied once each, so sharing inside the value is kept.
fn deepcopy(value: &Py) -> Py {
    fn copy(value: &Py, memo: &mut HashMap<usize, Py>) -> Py {
        match value {
            Py::List(items) => {
                let key = Rc::as_ptr(items) as usize;
                if let Some(done) = memo.get(&key) {
                    return done.clone();
                }
                let fresh: List = Rc::new(RefCell::new(Vec::new()));
                memo.insert(key, Py::List(fresh.clone()));
                let copied: Vec<Py> = items.borrow().iter().map(|item| copy(item, memo)).collect();
                *fresh.borrow_mut() = copied;
                Py::List(fresh)
            }
            Py::Dict(map) => {
                let key = Rc::as_ptr(map) as usize;
                if let Some(done) = memo.get(&key) {
                    return done.clone();
                }
                let fresh: Dict = Rc::new(RefCell::new(Vec::new()));
                memo.insert(key, Py::Dict(fresh.clone()));
                let copied: Vec<(String, Py)> =
                    map.borrow().iter().map(|(name, item)| (name.clone(), copy(item, memo))).collect();
                *fresh.borrow_mut() = copied;
                Py::Dict(fresh)
            }
            scalar => scalar.clone(),
        }
    }
    copy(value, &mut HashMap::new())
}

/// The loaded document as shared values, aliases as the same object.
fn from_loaded(loaded: &Loaded, value: &Value, memo: &mut HashMap<ObjectId, Py>) -> Py {
    match value {
        Value::None => Py::None,
        Value::Bool(flag) => Py::Bool(*flag),
        Value::Int(number) => Py::Int(*number),
        Value::Float(number) => Py::Float(*number),
        Value::Str(value) => text(value),
        Value::List(id) | Value::Dict(id) => {
            if let Some(done) = memo.get(id) {
                return done.clone();
            }
            match loaded.object(*id) {
                Object::List(items) => {
                    let fresh: List = Rc::new(RefCell::new(Vec::new()));
                    memo.insert(*id, Py::List(fresh.clone()));
                    let items: Vec<Py> = items.iter().map(|item| from_loaded(loaded, item, memo)).collect();
                    *fresh.borrow_mut() = items;
                    Py::List(fresh)
                }
                Object::Dict(pairs) => {
                    let fresh: Dict = Rc::new(RefCell::new(Vec::new()));
                    memo.insert(*id, Py::Dict(fresh.clone()));
                    let pairs: Vec<(String, Py)> = pairs
                        .iter()
                        .map(|(key, item)| match key {
                            Value::Str(key) => (key.clone(), from_loaded(loaded, item, memo)),
                            _ => unreachable!("the loader admits only text keys"),
                        })
                        .collect();
                    *fresh.borrow_mut() = pairs;
                    Py::Dict(fresh)
                }
                Object::Set(_) | Object::Empty => unreachable!("_read_source refuses sets"),
            }
        }
        _ => unreachable!("_read_source refuses other values"),
    }
}

/// The object graph as the YAML writer sees it: one node per container.
fn to_loaded(root: &Py) -> Loaded {
    fn value(item: &Py, objects: &mut Vec<Object>, ids: &mut HashMap<usize, ObjectId>) -> Value {
        match item {
            Py::None => Value::None,
            Py::Bool(flag) => Value::Bool(*flag),
            Py::Int(number) => Value::Int(*number),
            Py::Float(number) => Value::Float(*number),
            Py::Str(value) => Value::Str(value.clone()),
            Py::List(items) => {
                let key = Rc::as_ptr(items) as usize;
                if let Some(id) = ids.get(&key) {
                    return Value::List(*id);
                }
                let id = ObjectId(objects.len());
                objects.push(Object::List(Vec::new()));
                ids.insert(key, id);
                let filled: Vec<Value> =
                    items.borrow().iter().map(|item| value(item, objects, ids)).collect();
                objects[id.0] = Object::List(filled);
                Value::List(id)
            }
            Py::Dict(map) => {
                let key = Rc::as_ptr(map) as usize;
                if let Some(id) = ids.get(&key) {
                    return Value::Dict(*id);
                }
                let id = ObjectId(objects.len());
                objects.push(Object::Dict(Vec::new()));
                ids.insert(key, id);
                let filled: Vec<(Value, Value)> = map
                    .borrow()
                    .iter()
                    .map(|(name, item)| (Value::Str(name.clone()), value(item, objects, ids)))
                    .collect();
                objects[id.0] = Object::Dict(filled);
                Value::Dict(id)
            }
        }
    }
    let mut objects = Vec::new();
    let root = value(root, &mut objects, &mut HashMap::new());
    Loaded { root: Some(root), objects }
}

// ── Reading ────────────────────────────────────────────────────────────────────────────────

/// The node graph's limits, checked before any alias expands.
const SOURCE_GRAPH_LIMITS: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: SOURCE_DEPTH_LIMIT,
    maximum_nodes: SOURCE_NODE_LIMIT,
    maximum_object_members: None,
    count_mapping_keys: true,
};

/// The source walk: bound the tree (aliases counted at every occurrence) and refuse YAML-only
/// values.
fn check_tree(loaded: &Loaded) -> bool {
    let root = loaded.root.clone().unwrap_or(Value::None);
    let mut pending = vec![(root, 0usize)];
    let mut nodes = 0usize;
    while let Some((value, depth)) = pending.pop() {
        nodes += 1;
        if depth > SOURCE_DEPTH_LIMIT || nodes > SOURCE_NODE_LIMIT {
            return false;
        }
        match &value {
            Value::Dict(id) | Value::List(id) => match loaded.object(*id) {
                Object::Dict(pairs) => {
                    pending.extend(pairs.iter().map(|(_, item)| (item.clone(), depth + 1)))
                }
                Object::List(items) => pending.extend(items.iter().map(|item| (item.clone(), depth + 1))),
                Object::Set(_) | Object::Empty => return false,
            },
            Value::None | Value::Str(_) | Value::Bool(_) | Value::Int(_) => {}
            Value::Float(number) if number.is_finite() => {}
            _ => return false,
        }
    }
    true
}

/// Read a Ruleset source: any YAML failure, or a value a Ruleset source can't hold, is refused.
fn read_source(source_bytes: &[u8]) -> DomainResult<Py> {
    let refused = || {
        diagnostic(
            "Ruleset source must use bounded UTF-8 YAML with unique text fields and finite JSON values.",
            "ruleset_source_yaml_invalid",
            "$",
            None,
            None,
        )
    };
    let Ok(text) = std::str::from_utf8(source_bytes) else { return Err(refused()) };
    let Ok(document) = yaml::parse(text) else { return Err(refused()) };
    if let Some(root) = document.root {
        if validate_yaml_graph(&document.graph, root, SOURCE_GRAPH_LIMITS).is_err() {
            return Err(refused());
        }
    }
    let Ok(loaded) = document.construct(Options { keys: Keys::UniqueText, unread_types: false }) else {
        return Err(refused());
    };
    if !check_tree(&loaded) {
        return Err(refused());
    }
    let root = loaded.root.clone().unwrap_or(Value::None);
    Ok(from_loaded(&loaded, &root, &mut HashMap::new()))
}

// ── Diagnostics ────────────────────────────────────────────────────────────────────────────

fn diagnostic(
    message: &str,
    code: &str,
    path: &str,
    package_id: Option<&str>,
    guidance: Option<&str>,
) -> DomainError {
    DomainError::command_rejected_with(
        INVALID,
        INVALID_CODE,
        vec![RulesetDiagnostic {
            code: code.into(),
            phase: "source".into(),
            message: message.into(),
            file: Some(COMPACT_RULESET_SOURCE.into()),
            path: Some(path.into()),
            package_id: package_id.map(str::to_owned),
            guidance: guidance.map(str::to_owned),
            ..Default::default()
        }],
    )
}

/// A fresh dict of deep copies.
fn mapping(value: &Py, path: &str, package_id: Option<&str>) -> DomainResult<Py> {
    let Some(map) = value.as_dict() else {
        return Err(diagnostic(
            "Expected a YAML object.",
            "ruleset_source_expected_object",
            path,
            package_id,
            None,
        ));
    };
    let pairs = map.borrow().iter().map(|(key, item)| (key.clone(), deepcopy(item))).collect();
    Ok(dict(pairs))
}

fn require_fields(
    value: &Py,
    required: &[&str],
    optional: &[&str],
    path: &str,
    package_id: Option<&str>,
) -> DomainResult<()> {
    let keys = value.keys();
    let mut missing: Vec<&str> =
        required.iter().copied().filter(|field| !keys.iter().any(|key| key == field)).collect();
    let mut extra: Vec<&str> = keys
        .iter()
        .map(String::as_str)
        .filter(|key| !required.contains(key) && !optional.contains(key))
        .collect();
    missing.sort_unstable();
    extra.sort_unstable();
    let diagnostics: Vec<RulesetDiagnostic> = [("missing", missing), ("undeclared", extra)]
        .into_iter()
        .flat_map(|(kind, fields)| {
            fields.into_iter().map(move |field| RulesetDiagnostic {
                code: format!("ruleset_source_{kind}_field"),
                phase: "source".into(),
                message: format!("Field '{field}' is {kind}."),
                file: Some(COMPACT_RULESET_SOURCE.into()),
                path: Some(format!("{path}.{field}")),
                package_id: package_id.map(str::to_owned),
                guidance: Some(
                    if kind == "missing" {
                        "Supply the required field."
                    } else {
                        "Remove the undeclared field."
                    }
                    .into(),
                ),
                ..Default::default()
            })
        })
        .collect();
    if diagnostics.is_empty() {
        return Ok(());
    }
    Err(DomainError::command_rejected_with(INVALID, INVALID_CODE, diagnostics))
}

/// `list(value)` of a list.
fn sequence(value: &Py, path: &str, package_id: &str) -> DomainResult<Vec<Py>> {
    match value {
        Py::List(items) => Ok(items.borrow().clone()),
        _ => Err(diagnostic(
            "Expected a YAML list.",
            "ruleset_source_expected_list",
            path,
            Some(package_id),
            None,
        )),
    }
}

/// A value's items, a type error for a value that is not iterable.
fn py_list(value: &Py) -> DomainResult<Vec<Py>> {
    match value {
        Py::List(items) => Ok(items.borrow().clone()),
        Py::Dict(map) => Ok(map.borrow().iter().map(|(key, _)| text(key)).collect()),
        Py::Str(value) => Ok(value.chars().map(|c| Py::Str(c.to_string())).collect()),
        other => Err(DomainError::type_error(format!("'{}' object is not iterable", other.type_name()))),
    }
}

// ── Compilation ────────────────────────────────────────────────────────────────────────────

/// Expand whole or embedded `{name}` tokens.
fn substitute(value: &Py, configuration: &[(String, Py)]) -> DomainResult<Py> {
    match value {
        Py::Str(original) => {
            let mut current = original.clone();
            for (name, replacement) in configuration {
                let token = format!("{{{name}}}");
                if current == token {
                    return Ok(deepcopy(replacement));
                }
                if current.contains(&token) {
                    if !matches!(replacement, Py::Str(_) | Py::Int(_) | Py::Float(_) | Py::Bool(_)) {
                        return Err(DomainError::value(
                            "Embedded family configuration values must be scalar",
                        ));
                    }
                    current = current.replace(&token, &replacement.str_scalar());
                }
            }
            Ok(Py::Str(current))
        }
        Py::Dict(map) => {
            let pairs = map
                .borrow()
                .iter()
                .map(|(key, item)| Ok((key.clone(), substitute(item, configuration)?)))
                .collect::<DomainResult<Vec<_>>>()?;
            Ok(dict(pairs))
        }
        Py::List(items) => {
            let items = items
                .borrow()
                .iter()
                .map(|item| substitute(item, configuration))
                .collect::<DomainResult<Vec<_>>>()?;
            Ok(list(items))
        }
        scalar => Ok(deepcopy(scalar)),
    }
}

/// The runtime declaration and, for a model-supplied input, its JSON Schema.
fn runtime_parameter(raw: &Py, path: &str, package_id: &str) -> DomainResult<(Py, Option<Py>)> {
    const ALLOWED: [&str; 16] = [
        "name",
        "type",
        "source",
        "required",
        "description",
        "enum_values",
        "minimum",
        "maximum",
        "min_items",
        "max_items",
        "unique_items",
        "items",
        "resolve",
        "from_state",
        "default",
        "kind",
    ];
    let parameter = mapping(raw, path, Some(package_id))?;
    if parameter.keys().iter().any(|key| !ALLOWED.contains(&key.as_str())) {
        return Err(diagnostic(
            "Parameter contains unsupported fields.",
            "ruleset_source_parameter_fields",
            path,
            Some(package_id),
            Some("Use choice, gm_judgment, or state as the input source."),
        ));
    }
    let name = parameter.get("name");
    let parameter_type = parameter.get("type");
    let source = parameter.pop("source");
    let named = name.as_ref().and_then(Py::as_str).is_some_and(|name| !name.is_empty());
    let Some(parameter_type) =
        parameter_type.as_ref().and_then(Py::as_str).filter(|_| named).map(str::to_owned)
    else {
        return Err(diagnostic(
            "Parameter name and type are required.",
            "ruleset_source_parameter_identity",
            path,
            Some(package_id),
            None,
        ));
    };
    if !source.in_text_set(&["choice", "gm_judgment", "state"])? {
        return Err(diagnostic(
            "Parameter input source is unsupported.",
            "ruleset_source_parameter_authority",
            &format!("{path}.source"),
            Some(package_id),
            Some("Choose choice, gm_judgment, or state."),
        ));
    }
    if source.eq_str("state") {
        if !parameter.get("from_state").is_some_and(|value| value.as_str().is_some()) {
            return Err(diagnostic(
                "State-owned parameters require from_state.",
                "ruleset_source_state_path_missing",
                &format!("{path}.from_state"),
                Some(package_id),
                None,
            ));
        }
        return Ok((parameter, None));
    }
    if parameter.contains("from_state") {
        return Err(diagnostic(
            "Only a state-owned parameter may declare from_state.",
            "ruleset_source_state_path_conflict",
            &format!("{path}.from_state"),
            Some(package_id),
            None,
        ));
    }
    let schema = match parameter_type.as_str() {
        "enum" => {
            let values = parameter.get("enum_values").unwrap_or_else(|| list(Vec::new()));
            dict(vec![("type".into(), text("string")), ("enum".into(), list(py_list(&values)?))])
        }
        "entity_id_list" => dict(vec![
            ("type".into(), text("array")),
            ("items".into(), dict(vec![("type".into(), text("string"))])),
        ]),
        "entity_id" | "string" => dict(vec![("type".into(), text("string"))]),
        other => dict(vec![("type".into(), text(other))]),
    };
    let resolve = parameter.get("resolve").unwrap_or(Py::None);
    if resolve.in_text_set(&["participant", "entity"])? {
        schema.set("x-sylvia-gm-reference", resolve);
    } else if resolve.eq_str("entity_list") {
        if let Some(items) = schema.get("items").filter(|items| items.as_dict().is_some()) {
            items.set("x-sylvia-gm-reference", text("entity"));
        }
    }
    if let Some(description) = parameter.get("description").filter(|value| value.as_str().is_some()) {
        schema.set("description", description);
    }
    for (source_name, schema_name) in [
        ("minimum", "minimum"),
        ("maximum", "maximum"),
        ("min_items", "minItems"),
        ("max_items", "maxItems"),
        ("unique_items", "uniqueItems"),
        ("items", "items"),
    ] {
        if let Some(value) = parameter.get(source_name) {
            schema.set(schema_name, deepcopy(&value));
        }
    }
    schema.set("x-sylvia-gm-input-source", source);
    Ok((parameter, Some(schema)))
}

/// The host capabilities the compiled runtime data uses.
fn required_engine_features(value: &Py) -> BTreeSet<String> {
    const COLLECTION_CALLS: [&str; 12] = [
        "indices",
        "portion",
        "joined",
        "replaced",
        "without",
        "partitions",
        "completions",
        "occurrences",
        "one",
        "ordered",
        "text",
        "total",
    ];
    fn collect(item: &Py, features: &mut BTreeSet<String>) {
        match item {
            Py::Dict(_) => {
                let mut add = |feature: &str| {
                    features.insert(feature.to_owned());
                };
                if item.contains("isolated_participant") {
                    add("isolated_participants.v1");
                }
                let calls = item.values().iter().any(|value| {
                    value.as_str().is_some_and(|text| {
                        COLLECTION_CALLS.iter().any(|name| text.contains(&format!("{name}(")))
                    })
                });
                if item.contains("shuffle") || calls {
                    add("collection_mechanics.v1");
                }
                if item.contains("publish") {
                    add("public_results.v1");
                }
                if item.contains("shot_effect") {
                    add(ENGINE_FEATURE_SHOT_EFFECTS);
                    add(ENGINE_FEATURE_TACTICAL_GRID);
                }
                if item.contains("play_effect") {
                    add(ENGINE_FEATURE_EFFECTS);
                    add(ENGINE_FEATURE_TACTICAL_GRID);
                }
                if item.get("dry_run").is_some_and(|body| body.contains("do")) {
                    add(ENGINE_FEATURE_DRY_RUN);
                }
                if item.contains("occupies_cells") {
                    add(ENGINE_FEATURE_SPATIAL_CLEARANCE);
                }
                if item.contains("spatial_mutation") {
                    add(ENGINE_FEATURE_SPATIAL_MUTATION);
                    add(ENGINE_FEATURE_TACTICAL_GRID);
                }
                if item.get("for_each").is_some_and(|step| step.contains("along_route")) {
                    add(ENGINE_FEATURE_SPATIAL_ROUTE_PRICING);
                }
                if let Some(query) = item.get("spatial_query").filter(|query| query.as_dict().is_some()) {
                    add(ENGINE_FEATURE_TACTICAL_GRID);
                    let is_path = query.get("operation").is_some_and(|operation| operation.eq_str("path"));
                    if is_path {
                        add(ENGINE_FEATURE_SPATIAL_CLEARANCE);
                    }
                    let path_query = query.get("query");
                    if path_query.as_ref().is_some_and(|route| route.contains("thorough")) {
                        add(ENGINE_FEATURE_SPATIAL_ROUTE_PRICING);
                    }
                    if is_path
                        && path_query
                            .as_ref()
                            .is_some_and(|path_query| path_query.contains("moving_entity_id"))
                    {
                        add(ENGINE_FEATURE_SPATIAL_PATH_MOVING_ENTITY);
                    }
                    if path_query.is_some_and(|path_query| path_query.contains("away_from")) {
                        add(ENGINE_FEATURE_SPATIAL_PATH_AWAY);
                    }
                }
                for nested in item.values() {
                    collect(&nested, features);
                }
            }
            Py::List(items) => {
                for nested in items.borrow().iter() {
                    collect(nested, features);
                }
            }
            _ => {}
        }
    }
    let mut features = BTreeSet::new();
    collect(value, &mut features);
    features
}

/// Every literal `recipe` of a `play_effect` step under `value`; a templated name (`'{_ms}'`) is
/// checked by the Ruleset's tests, and an unknown one at run time marks the effects unavailable.
fn literal_effect_recipes(value: &Py, recipes: &mut BTreeSet<String>) {
    if let Some(recipe) = value.get("play_effect").and_then(|step| step.get("recipe")) {
        if let Some(name) = recipe.as_str().filter(|name| !name.contains('{')) {
            recipes.insert(name.to_owned());
        }
    }
    if matches!(value, Py::Dict(_) | Py::List(_)) {
        for nested in value.values() {
            literal_effect_recipes(&nested, recipes);
        }
    }
}

/// The `effects` section is a valid `ui/effects.json`, and it has every recipe a `play_effect`
/// step of the runtime names.
fn check_effect_recipes(effects: Option<&[u8]>, runtime: &Py, package: &str) -> DomainResult<()> {
    let mut used = BTreeSet::new();
    literal_effect_recipes(runtime, &mut used);
    let guidance = "Give the Ruleset an effects section with a recipe for every play_effect step \
                    (docs/design/effects-system.md, section 8).";
    let recipes = match effects {
        Some(bytes) => {
            let file = parse_effects_file(bytes).map_err(|error| {
                diagnostic(
                    error.message(),
                    "ruleset_source_effects_invalid",
                    "$.effects",
                    Some(package),
                    Some(guidance),
                )
            })?;
            file.recipes.into_keys().collect()
        }
        None => BTreeSet::new(),
    };
    match used.difference(&recipes).next() {
        Some(name) => Err(diagnostic(
            &format!("play_effect recipe '{name}' is not in the Ruleset's effects."),
            "ruleset_source_effect_recipe_unknown",
            "$.effects.recipes",
            Some(package),
            Some(guidance),
        )),
        None => Ok(()),
    }
}

/// What `player_changes` compiles to: the lines for the player, and the corrections of the versions
/// that have any, each as its own package file. The definition has already held their shape; what
/// the definition can't say is checked here.
fn compiled_player_changes(source: &Json, package: &str) -> DomainResult<Payloads> {
    let Some(Json::Array(changes)) = source.get("player_changes") else { return Ok(Vec::new()) };
    let refused = |faults: Vec<RulesetDiagnostic>, source_path: &dyn Fn(&str) -> String| {
        let faults = faults.into_iter().map(|fault| RulesetDiagnostic {
            code: format!("ruleset_source_{}", fault.code),
            phase: "source".into(),
            file: Some(COMPACT_RULESET_SOURCE.into()),
            path: fault.path.map(|path| source_path(&path)),
            package_id: Some(package.into()),
            ..fault
        });
        DomainError::command_rejected_with(INVALID, INVALID_CODE, faults.collect())
    };
    let (mut lines, mut corrections, mut entries) = (changes.clone(), Vec::new(), Vec::new());
    for (index, entry) in lines.iter_mut().enumerate() {
        let Some(corrected) = entry.as_object_mut().and_then(|entry| entry.remove("corrections")) else {
            continue;
        };
        corrections.push(serde_json::json!({"version": entry["version"], "corrections": corrected}));
        entries.push(index);
    }
    let lines = Json::Array(lines);
    check_player_changes(&lines, source["version"].as_str().unwrap_or_default())
        .map_err(|faults| refused(faults, &|path| path.replacen('$', "$.player_changes", 1)))?;
    let corrections = Json::Array(corrections);
    check_character_corrections(&corrections).map_err(|faults| {
        refused(faults, &|path| {
            let at = path.strip_prefix("$[").and_then(|rest| rest.split_once(']'));
            let entry = at.and_then(|(at, rest)| Some((entries.get(at.parse::<usize>().ok()?)?, rest)));
            entry.map_or_else(
                || "$.player_changes".into(),
                |(index, rest)| format!("$.player_changes[{index}]{rest}"),
            )
        })
    })?;
    Ok([(PLAYER_CHANGES_PATH, lines), (CHARACTER_CORRECTIONS_PATH, corrections)]
        .into_iter()
        .filter(|(_, list)| list.as_array().is_some_and(|list| !list.is_empty()))
        .map(|(path, list)| (path.into(), canonical_json_bytes(&list)))
        .collect())
}

/// The state collected across operations.
#[derive(Default)]
struct Operations {
    /// The source declares `action_guarantees`, which need each model input's role: a player's
    /// choice is a `choice`, a GM's judgment a `ruling`.
    roles: bool,
    runtime_tools: Vec<(String, Py)>,
    manifest_tools: Vec<Py>,
    capabilities: BTreeSet<String>,
    support_records: Vec<Py>,
}

fn compile_operation(
    raw: &Py,
    path: &str,
    public: bool,
    families: &Py,
    package_id: &str,
    state: &mut Operations,
) -> DomainResult<()> {
    let operation = mapping(raw, path, Some(package_id))?;
    let mut expected = vec!["name", "family", "description", "configure"];
    if public {
        expected.extend([
            "capability",
            "state_predicates",
            "turn_statuses",
            "writers",
            "reference_availability",
            "gameplay_resolution",
            "deterministic_part",
            "gm_part",
        ]);
    }
    require_fields(&operation, &expected, &[], path, Some(package_id))?;
    let name = operation.item("name");
    let family_id = operation.item("family");
    let (Some(name), Some(family_id)) =
        (name.as_str(), family_id.as_str().filter(|id| families.contains(id)))
    else {
        return Err(diagnostic(
            "Operation names an unknown mechanic family.",
            "ruleset_source_family_unknown",
            &format!("{path}.family"),
            Some(package_id),
            None,
        ));
    };
    let family = mapping(&families.item(family_id), &format!("$.mechanic_families.{family_id}"), None)?;
    if state.runtime_tools.iter().any(|(existing, _)| existing == name) {
        return Err(diagnostic(
            "Operation names must be unique across public actions and private mechanics.",
            "ruleset_source_operation_duplicate",
            &format!("{path}.name"),
            Some(package_id),
            Some("Give each operation a distinct name."),
        ));
    }
    let configuration =
        mapping(&operation.item("configure"), &format!("{path}.configure"), Some(package_id))?;
    let configuration_pairs = configuration.as_dict().expect("a dict").borrow().clone();
    let expanded = substitute(&family, &configuration_pairs)?;
    let mut runtime_parameters = Vec::new();
    let model_properties = dict(Vec::new());
    let mut model_required = Vec::new();
    let parameters = sequence(&expanded.item("parameters"), &format!("{path}.parameters"), package_id)?;
    for (index, raw_parameter) in parameters.iter().enumerate() {
        let (parameter, schema) =
            runtime_parameter(raw_parameter, &format!("{path}.parameters[{index}]"), package_id)?;
        if let Some(schema) = schema {
            if state.roles {
                let role = if schema.item("x-sylvia-gm-input-source").eq_str("choice") {
                    "choice"
                } else {
                    "ruling"
                };
                schema.set("x-sylvia-gm-role", text(role));
            }
            let parameter_name = parameter.item("name").as_str().expect("checked").to_owned();
            model_properties.set(&parameter_name, schema);
            if parameter.get("required").is_none_or(|required| required.is_true()) {
                model_required.push(text(&parameter_name));
            }
        }
        runtime_parameters.push(parameter);
    }
    let runtime_tool = dict(vec![
        ("description".into(), operation.item("description")),
        ("parameters".into(), list(runtime_parameters)),
        ("pre_conditions".into(), expanded.item("pre_conditions")),
        ("effects".into(), expanded.item("effects")),
        ("narrative".into(), expanded.item("narrative")),
    ]);
    for key in ["spends", FAILED_VALUES] {
        if let Some(declared) = expanded.get(key) {
            runtime_tool.set(key, declared);
        }
    }
    if let Some(metadata) = expanded.get("metadata") {
        runtime_tool.set("metadata", metadata);
    }
    match state.runtime_tools.iter_mut().find(|(existing, _)| existing == name) {
        Some((_, slot)) => *slot = runtime_tool,
        None => state.runtime_tools.push((name.to_owned(), runtime_tool)),
    }
    if !public {
        return Ok(());
    }
    let capability = operation.item("capability");
    let resolution = operation.item("gameplay_resolution");
    let reference = operation.item("reference_availability");
    // `not isinstance(capability, str) or resolution not in _RESOLUTIONS`: the membership test
    // (which raises for an unhashable value) runs only for a text capability.
    let known = match capability.as_str() {
        Some(_) => resolution.in_text_set(&RESOLUTIONS)?,
        None => false,
    };
    let (Some(capability), true) = (capability.as_str(), known) else {
        return Err(diagnostic(
            "Public action capability or Gameplay Resolution is invalid.",
            "ruleset_source_public_claim_invalid",
            path,
            Some(package_id),
            None,
        ));
    };
    state.capabilities.insert(capability.to_owned());
    state.manifest_tools.push(dict(vec![
        ("name".into(), text(name)),
        ("capability".into(), text(capability)),
        (
            "input_schema".into(),
            dict(vec![
                ("type".into(), text("object")),
                ("properties".into(), model_properties),
                ("required".into(), list(model_required)),
                ("additionalProperties".into(), Py::Bool(false)),
            ]),
        ),
        ("state_predicates".into(), operation.item("state_predicates")),
        ("turn_statuses".into(), operation.item("turn_statuses")),
        ("writers".into(), operation.item("writers")),
    ]));
    let engine_backed = resolution.in_text_set(&["engine_family", "hybrid", "gm_adjudicated"])?;
    state.support_records.push(dict(vec![
        ("id".into(), text(&format!("action.{name}"))),
        ("reference_availability".into(), reference),
        ("gameplay_resolution".into(), resolution),
        ("mechanic_family".into(), if engine_backed { text(family_id) } else { Py::None }),
        ("deterministic_part".into(), operation.item("deterministic_part")),
        ("gm_part".into(), operation.item("gm_part")),
    ]));
    Ok(())
}

/// Whether any member of a list passes `test`; a member that is not a dict is an attribute error.
fn any_member(items: &Py, test: impl Fn(&Py) -> bool) -> DomainResult<bool> {
    let members = match items {
        Py::Dict(_) => items.keys().into_iter().map(Py::Str).collect(),
        other => py_list(other)?,
    };
    for member in members {
        if member.as_dict().is_none() {
            return Err(DomainError::uncaught(
                "AttributeError",
                format!("'{}' object has no attribute 'get'", member.type_name()),
            ));
        }
        if test(&member) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn json_bytes(value: &Py) -> Vec<u8> {
    canonical_json_bytes(&value.to_json())
}

fn texts(values: impl IntoIterator<Item = String>) -> Py {
    list(values.into_iter().map(Py::Str).collect())
}

/// Compile readable family-based YAML into the existing portable runtime representation.
pub fn compile_ruleset_source(source_bytes: &[u8]) -> DomainResult<CompiledRulesetSource> {
    let loaded = read_source(source_bytes)?;
    let source = mapping(&loaded, "$", None)?;
    let package_id = source.get("id").and_then(|id| id.as_str().map(str::to_owned));
    let package = package_id.as_deref();
    let optional = [
        "ui_surfaces",
        "panel_layout",
        "effects",
        "player_changes",
        "tests",
        "state_schemas",
        "model_decision_boundary",
        "procedures",
        "state_kinds",
        "resources",
        "character_features",
        "action_guarantees",
        "character_building",
    ];
    require_fields(&source, &SOURCE_KEYS, &optional, "$", package)?;
    if !matches!(source.get("format"), Some(Py::Int(1))) {
        return Err(diagnostic(
            "Ruleset source format must be the integer 1.",
            "ruleset_source_format_invalid",
            "$.format",
            package,
            None,
        ));
    }
    let Some(package_id) = package_id else {
        return Err(diagnostic(
            "Ruleset identity is required.",
            "ruleset_source_identity_missing",
            "$.id",
            None,
            None,
        ));
    };
    let package = package_id.as_str();
    for field in ["version", "label", "publisher"] {
        if !source.item(field).as_str().is_some_and(|value| !text::strip(value).is_empty()) {
            return Err(diagnostic(
                &format!("Ruleset {field} is required."),
                "ruleset_source_identity_missing",
                &format!("$.{field}"),
                Some(package),
                None,
            ));
        }
    }
    let families = mapping(&source.item("mechanic_families"), "$.mechanic_families", Some(package))?;
    for (family_id, raw_family) in families.as_dict().expect("a dict").borrow().iter() {
        let family_path = format!("$.mechanic_families.{family_id}");
        let family = mapping(raw_family, &family_path, Some(package))?;
        require_fields(
            &family,
            &["parameters", "pre_conditions", "effects", "narrative"],
            &["metadata", "spends", FAILED_VALUES],
            &family_path,
            Some(package),
        )?;
    }
    let source_json = source.to_json();
    let shape = validate_content_shape("ruleset_source", &source_json, Some(COMPACT_RULESET_SOURCE))
        .map_err(DomainError::from)
        .and_then(|()| match source_json.get("tests") {
            Some(tests) => validate_ruleset_tests(tests).map(drop),
            None => Ok(()),
        });
    match shape {
        Ok(()) => {}
        Err(DomainError::Diagnosed { error_type: "ContentShapeError", diagnostics, .. }) => {
            let diagnostics = diagnostics
                .into_iter()
                .map(|item| {
                    if item.file.as_deref() != Some(RULESET_TESTS_PATH) {
                        return Ok(item);
                    }
                    let Some(path) = item.path.as_deref() else {
                        return Err(DomainError::type_error("'NoneType' object is not subscriptable"));
                    };
                    let rest: String = path.chars().skip(1).collect();
                    Ok(RulesetDiagnostic {
                        file: Some(COMPACT_RULESET_SOURCE.into()),
                        path: Some(format!("$.tests{rest}")),
                        ..item
                    })
                })
                .collect::<DomainResult<Vec<_>>>()?;
            return Err(DomainError::command_rejected_with(INVALID, INVALID_CODE, diagnostics));
        }
        Err(error) => return Err(error),
    }

    let mut state = Operations { roles: source.get("action_guarantees").is_some(), ..Operations::default() };
    let private_mechanics = sequence(&source.item("private_mechanics"), "$.private_mechanics", package)?;
    for (index, operation) in private_mechanics.iter().enumerate() {
        compile_operation(
            operation,
            &format!("$.private_mechanics[{index}]"),
            false,
            &families,
            package,
            &mut state,
        )?;
    }
    let public_actions = sequence(&source.item("public_actions"), "$.public_actions", package)?;
    for (index, operation) in public_actions.iter().enumerate() {
        compile_operation(
            operation,
            &format!("$.public_actions[{index}]"),
            true,
            &families,
            package,
            &mut state,
        )?;
    }
    let mut surfaces = Vec::new();
    let raw_surfaces = source.get("ui_surfaces").unwrap_or_else(|| list(Vec::new()));
    for (index, raw) in sequence(&raw_surfaces, "$.ui_surfaces", package)?.iter().enumerate() {
        let surface = mapping(raw, &format!("$.ui_surfaces[{index}]"), Some(package))?;
        let (Some(id), Some(capability)) = (
            surface.get("id").and_then(|id| id.as_str().map(str::to_owned)),
            surface.get("capability").and_then(|capability| capability.as_str().map(str::to_owned)),
        ) else {
            return Err(diagnostic(
                "Each game panel needs an identity and capability.",
                "ruleset_source_panel_invalid",
                &format!("$.ui_surfaces[{index}]"),
                Some(package),
                None,
            ));
        };
        state.capabilities.insert(capability);
        let merged = dict(vec![
            ("title".into(), text(&id)),
            ("icon".into(), text("\u{25c7}")),
            ("group".into(), Py::None),
            ("order".into(), Py::Int(index as i64)),
            ("default_size".into(), Py::Int(180)),
            ("minimum_size".into(), Py::Int(96)),
            ("default_placement".into(), text("docked")),
            ("allowed_placements".into(), list(vec![text("docked"), text("window")])),
            ("actions".into(), list(Vec::new())),
        ]);
        for (key, value) in surface.as_dict().expect("a dict").borrow().iter() {
            merged.set(key, value.clone());
        }
        surfaces.push(merged);
    }
    let procedures_source = source.get("procedures").unwrap_or_else(|| dict(Vec::new()));
    let procedures = mapping(&procedures_source, "$.procedures", Some(package))?;
    let runtime_tools = dict(state.runtime_tools.clone());
    let mut required = required_engine_features(&dict(vec![
        ("tools".into(), runtime_tools.clone()),
        ("procedures".into(), procedures.clone()),
        // What a character has runs steps of its own.
        ("character_features".into(), source.get("character_features").unwrap_or(Py::None)),
    ]));
    if surfaces
        .iter()
        .any(|surface| surface.get("renderer").is_some_and(|renderer| renderer.eq_str("tactical_grid")))
    {
        required.insert(ENGINE_FEATURE_TACTICAL_GRID.into());
    }
    if source.contains("panel_layout") {
        required.insert(ENGINE_FEATURE_PANEL_WORKSPACES.into());
    }
    if source.contains("character_building") {
        required.insert(ENGINE_FEATURE_CHARACTER_BUILDING.into());
    }
    if source.contains("effects") {
        required.insert(ENGINE_FEATURE_EFFECTS.into());
    }
    if source.contains("character_features") {
        required.insert(ENGINE_FEATURE_CHARACTER_FEATURES.into());
    }
    if let Some(artifacts) = source.get("participant_artifacts") {
        let replaces = |item: &Py| item.get("initial_state_validation").is_some_and(|v| v.contains(REPLACES));
        if any_member(&artifacts, replaces)? {
            required.insert(ENGINE_FEATURE_CHARACTER_REPLACES.into());
        }
    }
    if let Some(schemas) = source.get("state_schemas") {
        required.insert(STARTING_STATE_FEATURE.into());
        if any_member(&schemas, |item| item.get("required").is_some_and(|value| value.is_true()))? {
            required.insert(REQUIRED_STARTING_STATE_FEATURE.into());
        }
        if any_member(&schemas, |item| item.get("visibility").is_some_and(|value| value.eq_str("engine")))? {
            required.insert(PRIVATE_STATE_FEATURE.into());
        }
    }
    let required_features: Vec<String> = required.into_iter().collect();

    let runtime = dict(vec![
        (
            "sylvia_gm_runtime".into(),
            dict(vec![("format".into(), Py::Int(1)), ("state_namespace".into(), text(package))]),
        ),
        ("features".into(), dict(Vec::new())),
        ("abilities".into(), dict(Vec::new())),
        ("tools".into(), runtime_tools),
        ("procedures".into(), procedures.clone()),
        ("definitions".into(), source.item("definitions")),
        ("narrative".into(), dict(Vec::new())),
    ]);
    if let Some(boundary) = source.get("model_decision_boundary") {
        runtime.set("model_decision_boundary", boundary);
    }
    if let Some(kinds) = source.get("state_kinds") {
        runtime.set("state_kinds", kinds);
    }
    if let Some(resources) = source.get("resources") {
        runtime.set("resources", resources);
    }
    if let Some(features) = source.get("character_features") {
        runtime.set("character_features", features);
    }
    if let Some(guarantees) = source.get("action_guarantees") {
        runtime.set("action_guarantees", guarantees);
    }
    if let Some(building) = source.get("character_building") {
        runtime.set("character_building", building);
    }
    let mut support_records = state.support_records.clone();
    support_records.sort_by_key(|record| record.item("id").as_str().unwrap_or_default().to_owned());
    let support = dict(vec![
        ("format_id".into(), text("sylvia-gm-gameplay-support")),
        ("format_version".into(), Py::Int(1)),
        ("records".into(), list(support_records)),
    ]);
    let dumped = yaml::safe_dump(&to_loaded(&runtime));
    let mut payloads: Payloads = vec![
        ("runtime/ruleset.yaml".into(), dumped.into_bytes()),
        ("support/gameplay-resolution.json".into(), json_bytes(&support)),
    ];
    if let Some(layout) = source.get("panel_layout") {
        payloads.push((PANEL_LAYOUT_PATH.into(), json_bytes(&layout)));
    }
    if let Some(tests) = source.get("tests") {
        payloads.push((RULESET_TESTS_PATH.into(), json_bytes(&tests)));
    }
    let effects = source.get("effects").map(|effects| json_bytes(&effects));
    check_effect_recipes(effects.as_deref(), &runtime, package)?;
    if let Some(effects) = effects {
        payloads.push((EFFECTS_PATH.into(), effects));
    }
    payloads.extend(compiled_player_changes(&source_json, package)?);
    let mut prompt_fragments = Vec::new();
    let guide = source.item("operating_guide");
    if !matches!(guide, Py::None) {
        let Some(guide) = guide.as_str().filter(|guide| !text::strip(guide).is_empty()) else {
            return Err(diagnostic(
                "Operating guide must be non-empty text or null.",
                "ruleset_source_operating_guide_invalid",
                "$.operating_guide",
                Some(package),
                None,
            ));
        };
        let capability = format!("{package}.guidance");
        state.capabilities.insert(capability.clone());
        prompt_fragments.push(dict(vec![
            ("id".into(), text("gm-operating-guide")),
            ("capability".into(), text(&capability)),
        ]));
        payloads.push(("prompts/gm-operating-guide.md".into(), guide.as_bytes().to_vec()));
    }
    let source_sha = sha256_hex(source_bytes);
    let mut artifacts: Vec<String> = payloads.iter().map(|(path, _)| path.clone()).collect();
    artifacts.sort();
    let mut tool_names: Vec<String> = state
        .manifest_tools
        .iter()
        .map(|tool| tool.item("name").as_str().unwrap_or_default().to_owned())
        .collect();
    tool_names.sort();
    let mut surface_ids: Vec<String> =
        surfaces.iter().map(|surface| surface.item("id").as_str().unwrap_or_default().to_owned()).collect();
    surface_ids.sort();
    let mut procedure_names = procedures.keys();
    procedure_names.sort();
    let schema_ids: Vec<String> = py_list(&source.item("participant_artifacts"))?
        .iter()
        .filter(|item| item.as_dict().is_some())
        .filter_map(|item| item.get("schema_id").and_then(|id| id.as_str().map(str::to_owned)))
        .collect();
    let fragment_ids: Vec<String> =
        prompt_fragments.iter().map(|item| item.item("id").as_str().unwrap_or_default().to_owned()).collect();
    let capabilities = texts(state.capabilities.iter().cloned());
    let declarations = Json::from(serde_json::json!({
        "format_id": "sylvia-gm-package-content-declarations",
        "format_version": 1,
        "scope": {
            "scope_id": format!("{package}.gameplay"),
            "scope_kind": "bounded_package",
            "claim_status": "NOT_COMPLETE",
            "source_boundary_refs": [],
        },
        "source_authorities": [{
            "id": format!("{package}.source"),
            "document_id": format!("{package}.ruleset-source"),
            "version": source.item("version").as_str().unwrap_or_default(),
            "media_type": "application-yaml",
            "content_sha256": source_sha,
            "license_id": "NOASSERTION",
        }],
        "inclusions": [{
            "id": format!("{package}.gameplay-runtime"),
            "kind": "ruleset_runtime",
            "family": "ruleset-runtime",
            "disposition": "included_mechanical",
            "classifications": ["sylvia_gm_implementation"],
            "sources": [],
            "links": {
                "artifacts": artifacts,
                "capabilities": capabilities.to_json(),
                "mechanics": [],
                "procedures": procedure_names,
                "prompt_fragments": fragment_ids,
                "schemas": schema_ids,
                "state_namespaces": [],
                "tools": tool_names,
                "ui_surfaces": surface_ids,
            },
            "evidence": {"tests": []},
        }],
        "exclusions": [],
    }));
    payloads.push(("content/content-declarations.json".into(), canonical_json_bytes(&declarations)));
    let mut manifest_tools = state.manifest_tools.clone();
    manifest_tools.sort_by_key(|tool| tool.item("name").as_str().unwrap_or_default().to_owned());
    let record = dict(vec![
        ("id".into(), text(package)),
        ("version".into(), source.item("version")),
        ("role".into(), text("primary")),
        ("content_kind".into(), text("ruleset")),
        ("metadata".into(), dict(vec![("label".into(), source.item("label"))])),
        (
            "provenance".into(),
            dict(vec![
                ("publisher".into(), source.item("publisher")),
                ("source_sha256".into(), text(&source_sha)),
            ]),
        ),
        (
            "compatibility".into(),
            dict(vec![
                ("host_contract".into(), Py::Int(1)),
                ("runtime_format".into(), Py::Int(1)),
                ("requires".into(), texts(required_features.iter().cloned())),
            ]),
        ),
        ("minimum_model_capability_tier".into(), text("sylvia.capability.t00")),
        ("dependencies".into(), list(Vec::new())),
        ("capabilities".into(), capabilities),
        ("tools".into(), list(manifest_tools)),
        ("prompt_fragments".into(), list(prompt_fragments)),
        ("ui_surfaces".into(), list(surfaces)),
        ("participant_artifacts".into(), source.item("participant_artifacts")),
        ("content_declarations".into(), text("content/content-declarations.json")),
    ]);
    if let Some(schemas) = source.get("state_schemas") {
        record.set("state_schemas", schemas);
    }
    let Json::Object(record) = record.to_json() else { unreachable!("a dict") };
    Ok(CompiledRulesetSource {
        draft: NormalizedPackageDraft::new(record, payloads, 4),
        required_engine_features: required_features,
    })
}
