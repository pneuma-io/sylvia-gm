//! Package runtime validation: every exposed runtime tool must pass it before a package
//! candidate is published.
//!
//! The first failure decides the message, so the checks run in a fixed order: byte limit,
//! the bounded and unique-key YAML load, the JSON shape, the shared `package_runtime` content
//! schema, the authoring shape, parameter declarations, the runtime descriptor, the
//! `RulesetFile` model, the executable layer, the loaded tables, trigger links, the static call
//! graph, and then each manifest declaration with its player controls, activity label and
//! result card.

use crate::player_actions::{parse_player_controls, PlayerControls};
use crate::result_card_admission::{validate_activity_label, validate_result_card_declaration};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::{Mutex, OnceLock, PoisonError};
use sylvia_base::yaml::{self, Data, Keys, Options};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::content::{validate_content_shape, ContentShapeError};
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_library::{canonical_json_bytes, ToolDeclaration};
use sylvia_domain::yaml_bounds::{validate_yaml_graph, YamlGraphLimits};
use sylvia_engine::ruleset::authoring_shape::{
    runtime_authoring_shape_errors, runtime_dot_less_writes, runtime_unparsed_expressions,
};
use sylvia_engine::ruleset::character_features::SECTION;
use sylvia_engine::ruleset::data_ops::{declared, str_is_alnum};
use sylvia_engine::ruleset::feature_uses::{self, Origins};
use sylvia_engine::ruleset::model::{check_ruleset_file, ModelRefusal};
use sylvia_engine::ruleset::parameter_declarations::{resolve_parameter_declarations_with, ResolveError};
use sylvia_engine::ruleset::runtime_tables::{load_runtime_tables, RuntimeTables, ToolDef};
use sylvia_engine::ruleset::{validate_parameter_declarations, validate_ruleset_data};
use sylvia_engine::{EngineError, ErrorKind};
use sylvia_store::tool_cache::{let_go_of_oldest, KEPT_RULES_BYTE_BUDGET};

pub const PACKAGE_RUNTIME_PATH: &str = "runtime/ruleset.yaml";
/// The most bytes a runtime file may hold. What the file passes on its way has to hold more: the
/// Builder's payload (`package_materializer`), an archive's members (`sylvia_domain::package_archive`)
/// and a portable campaign (`sylvia_store::campaign_archive`).
pub const PACKAGE_RUNTIME_BYTE_LIMIT: usize = 32 * 1024 * 1024;
const RUNTIME_FORMAT: i64 = 1;
const MAX_RUNTIME_DEPTH: usize = 64;
/// The most nodes a runtime may hold, before and after its parameter declarations are expanded.
/// The engine's cap on a new entity's state (`sylvia_engine::exec::shape`) is separate. The rulesets
/// that come with Sylvia have to leave room below both limits (`package_runtime_room_tests.rs`).
const MAX_RUNTIME_NODES: usize = 1_200_000;
const MAX_OBJECT_MEMBERS: usize = 25_000;

/// An admitted package's executable bytes are invalid or inconsistent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageRuntimeError {
    pub message: String,
    pub diagnostics: Vec<RulesetDiagnostic>,
}

impl PackageRuntimeError {
    fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), diagnostics: Vec::new() }
    }

    fn with(message: impl Into<String>, diagnostics: Vec<RulesetDiagnostic>) -> Self {
        Self { message: message.into(), diagnostics }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageRuntimeFailure {
    Rejected(PackageRuntimeError),
    /// Any other failure: a type error from validation, a malformed table, or a key the YAML bool
    /// table lacks.
    Uncaught {
        class: &'static str,
        message: String,
    },
}

type Outcome<T> = Result<T, PackageRuntimeFailure>;

fn reject<T>(message: impl Into<String>) -> Outcome<T> {
    Err(PackageRuntimeFailure::Rejected(PackageRuntimeError::new(message)))
}

impl From<EngineError> for PackageRuntimeFailure {
    fn from(error: EngineError) -> Self {
        Self::Uncaught { class: error.kind.name(), message: error.message }
    }
}

impl From<PackageRuntimeError> for PackageRuntimeFailure {
    fn from(error: PackageRuntimeError) -> Self {
        Self::Rejected(error)
    }
}

// ── Loading ────────────────────────────────────────────────────────────────────────────────

const GRAPH_LIMITS: YamlGraphLimits = YamlGraphLimits {
    maximum_depth: MAX_RUNTIME_DEPTH,
    maximum_nodes: MAX_RUNTIME_NODES,
    maximum_object_members: Some(MAX_OBJECT_MEMBERS),
    count_mapping_keys: false,
};

/// The raw runtime document as the execution loader builds it, the graph checked first, for readers
/// that need the authored tables rather than [`RuntimeTables`].
pub fn load_bounded_runtime_yaml(runtime_bytes: &[u8]) -> Result<Data, PackageRuntimeFailure> {
    load_yaml(runtime_bytes, false)
}

/// The runtime document as an author wrote it (every mapping key unique text, the graph checked
/// first), or `None` when admission would refuse it as unreadable.
pub(crate) fn load_authored_runtime_yaml(runtime_bytes: &[u8]) -> Option<Data> {
    load_yaml(runtime_bytes, true).ok()
}

/// A runtime as its author wrote it, with its features' uses written into the tool that uses them
/// (`feature_uses`), so a rule about tools sees them; and where each came from.
pub(crate) fn with_feature_uses(raw: &Data) -> (Cow<'_, Data>, Origins) {
    if raw.get_str(SECTION).and_then(|section| section.get_str("uses")).is_none() {
        return (Cow::Borrowed(raw), Origins::default());
    }
    let mut expanded = raw.clone();
    let origins = feature_uses::expand(&mut expanded);
    (Cow::Owned(expanded), origins)
}

/// Read a runtime's YAML: its node graph is checked against [`GRAPH_LIMITS`] before any alias
/// expands, and when `authoring`, every key a mapping is written with must be unique text. A
/// graph over the limits is refused with the limit's message; any other YAML failure is refused
/// as invalid.
fn load_yaml(runtime_bytes: &[u8], authoring: bool) -> Outcome<Data> {
    const INVALID: &str = "Package runtime YAML is invalid";
    let Ok(text) = std::str::from_utf8(runtime_bytes) else {
        return reject(INVALID);
    };
    let Ok(document) = yaml::parse(text) else {
        return reject(INVALID);
    };
    if let Some(root) = document.root {
        if let Err(error) = validate_yaml_graph(&document.graph, root, GRAPH_LIMITS) {
            return reject(error.0);
        }
    }
    let keys = if authoring { Keys::UniqueWrittenText } else { Keys::LastWins };
    let Ok(loaded) = document.construct(Options { keys, unread_types: false }) else {
        return reject(INVALID);
    };
    // The graph check refused recursive aliases before construction, so the value is a tree.
    Ok(loaded
        .to_data()
        .map_err(|_| PackageRuntimeError::new("Package runtime contains a recursive alias"))?
        .unwrap_or(Data::None))
}

/// Depth, node count, member count, text keys and JSON values; each key is checked just before
/// its value is visited. Returns the node count.
fn validate_shape(value: &Data) -> Result<usize, PackageRuntimeError> {
    fn visit(item: &Data, depth: usize, nodes: &mut usize) -> Result<(), PackageRuntimeError> {
        if depth > MAX_RUNTIME_DEPTH {
            return Err(PackageRuntimeError::new("Package runtime nesting is too deep"));
        }
        *nodes += 1;
        if *nodes > MAX_RUNTIME_NODES {
            return Err(PackageRuntimeError::new("Package runtime has too many nodes"));
        }
        match item {
            Data::None | Data::Str(_) | Data::Bool(_) | Data::Int(_) => Ok(()),
            Data::Dict(pairs) => {
                if pairs.len() > MAX_OBJECT_MEMBERS {
                    return Err(PackageRuntimeError::new("Package runtime object is too large"));
                }
                for (key, child) in pairs {
                    if !matches!(key, Data::Str(_)) {
                        return Err(PackageRuntimeError::new("Package runtime keys must be strings"));
                    }
                    visit(child, depth + 1, nodes)?;
                }
                Ok(())
            }
            Data::List(items) | Data::Tuple(items) => {
                for child in items {
                    visit(child, depth + 1, nodes)?;
                }
                Ok(())
            }
            Data::Float(number) if number.is_finite() => Ok(()),
            Data::Float(_) => Err(PackageRuntimeError::new("Package runtime contains a non-finite number")),
            Data::Bytes(_) | Data::Date(_) | Data::DateTime(_) | Data::Set(_) => {
                Err(PackageRuntimeError::new("Package runtime contains a non-JSON value"))
            }
        }
    }
    let mut nodes = 0;
    visit(value, 1, &mut nodes)?;
    Ok(nodes)
}

/// A value already known to be JSON (it passed [`validate_shape`]).
fn json_of(value: &Data) -> Json {
    value.to_loaded().to_json().expect("shape-checked values are JSON")
}

// ── Static links between effects ───────────────────────────────────────────────────────────

/// The error for an effect item that is not a mapping (`steps` the shared schema did not
/// constrain).
fn non_mapping_effect(item: &Data, handler: &str) -> EngineError {
    let type_name = sylvia_engine::ruleset::data_ops::type_name(item);
    match item {
        Data::Str(text) if text.contains(handler) => {
            EngineError::type_error("string indices must be integers, not 'str'")
        }
        Data::List(items) | Data::Tuple(items) if items.iter().any(|x| *x == Data::Str(handler.into())) => {
            EngineError::type_error(format!("{type_name} indices must be integers or slices, not str"))
        }
        Data::Str(_) | Data::List(_) | Data::Tuple(_) | Data::Bytes(_) | Data::Set(_) => {
            EngineError::of(ErrorKind::AttributeError, format!("'{type_name}' object has no attribute 'get'"))
        }
        _ => EngineError::type_error(format!("argument of type '{type_name}' is not iterable")),
    }
}

/// The items an effect list yields: a list's items, a mapping's keys, a text's characters.
fn effect_items(effects: &Data) -> Result<Vec<Data>, EngineError> {
    match effects {
        Data::List(items) | Data::Tuple(items) => Ok(items.clone()),
        Data::Dict(pairs) => Ok(pairs.iter().map(|(key, _)| key.clone()).collect()),
        Data::Str(text) => Ok(text.chars().map(|c| Data::Str(c.to_string())).collect()),
        Data::None => Ok(Vec::new()),
        other => Err(EngineError::type_error(format!(
            "'{}' object is not iterable",
            sylvia_engine::ruleset::data_ops::type_name(other)
        ))),
    }
}

fn mapping_list(value: Option<&Data>) -> Option<&Data> {
    match value {
        Some(list @ Data::List(items)) if items.iter().all(|item| matches!(item, Data::Dict(_))) => {
            Some(list)
        }
        _ => None,
    }
}

/// Trigger names (handler `"trigger"`, name from `name` then `trigger`) or call names (handler
/// `"call"`, name from `call` then `name`, which must also be alphanumeric with underscores).
/// Each name goes to `sink` as it is found: a consumer that stops at an unknown name does so
/// before later names are read.
fn linked_names(
    effects: &Data,
    handler: &str,
    keys: [&str; 2],
    alnum: bool,
    invalid: &str,
    sink: &mut dyn FnMut(String) -> Outcome<()>,
) -> Outcome<()> {
    for effect in effect_items(effects)? {
        let Data::Dict(pairs) = &effect else {
            return Err(non_mapping_effect(&effect, handler).into());
        };
        if let Some(body) = effect.get_str(handler) {
            let name = match body {
                Data::Str(text) => (!text.is_empty()).then(|| body.clone()),
                Data::Dict(_) => body.get_str(keys[0]).or_else(|| body.get_str(keys[1])).cloned(),
                _ => None,
            };
            match name {
                Some(Data::Str(name))
                    if !name.is_empty() && (!alnum || str_is_alnum(&name.replace('_', "a"))) =>
                {
                    sink(name)?
                }
                _ => return reject(invalid),
            }
        }
        for branch in ["on_true", "on_false", "do"] {
            if let Some(nested) = mapping_list(effect.get_str(branch)) {
                linked_names(nested, handler, keys, alnum, invalid, sink)?;
            }
        }
        for (_, body) in pairs {
            if !matches!(body, Data::Dict(_)) {
                continue;
            }
            for branch in ["on_true", "on_false", "do", "consequence", "on_refusal"] {
                if let Some(nested) = mapping_list(body.get_str(branch)) {
                    linked_names(nested, handler, keys, alnum, invalid, sink)?;
                }
            }
        }
    }
    Ok(())
}

fn trigger_names(effects: &Data, sink: &mut dyn FnMut(String) -> Outcome<()>) -> Outcome<()> {
    linked_names(
        effects,
        "trigger",
        ["name", "trigger"],
        false,
        "Package runtime trigger identity is invalid",
        sink,
    )
}

fn call_names(effects: &Data, sink: &mut dyn FnMut(String) -> Outcome<()>) -> Outcome<()> {
    linked_names(
        effects,
        "call",
        ["call", "name"],
        true,
        "Package runtime static call identity is invalid",
        sink,
    )
}

type Sink<'a> = &'a mut dyn FnMut(String) -> Outcome<()>;

fn all_names(walk: fn(&Data, Sink) -> Outcome<()>, effects: &Data) -> Outcome<Vec<String>> {
    let mut names = Vec::new();
    walk(effects, &mut |name| {
        names.push(name);
        Ok(())
    })?;
    Ok(names)
}

/// Every referenced trigger has a procedure.
fn validate_trigger_links(runtime: &RuntimeTables) -> Outcome<()> {
    let available: Vec<&Data> = runtime.procedures.iter().map(|(_, procedure)| &procedure.trigger).collect();
    let mut referenced = Vec::new();
    for (_, tool) in &runtime.tools {
        referenced.extend(all_names(trigger_names, &tool.effects)?);
    }
    for (_, procedure) in &runtime.procedures {
        referenced.extend(all_names(trigger_names, &procedure.steps)?);
    }
    let linked = |name: &String| available.iter().any(|trigger| matches!(trigger, Data::Str(t) if t == name));
    if referenced.iter().all(linked) {
        Ok(())
    } else {
        reject("Package runtime trigger has no matching procedure")
    }
}

/// Known targets and no cycle. Each tool's targets are walked sorted.
fn validate_static_call_graph(runtime: &RuntimeTables) -> Outcome<()> {
    let tool_name = |key: &Data| match key {
        Data::Str(text) => Some(text.clone()),
        _ => None,
    };
    let names: Vec<Option<String>> = runtime.tools.iter().map(|(key, _)| tool_name(key)).collect();
    let known = |target: &str| names.iter().any(|name| name.as_deref() == Some(target));
    let mut graph: Vec<(usize, Vec<String>)> = Vec::new();
    for (index, (_, tool)) in runtime.tools.iter().enumerate() {
        let mut targets = all_names(call_names, &tool.effects)?;
        targets.sort();
        targets.dedup();
        graph.push((index, targets));
    }
    for (_, procedure) in &runtime.procedures {
        call_names(&procedure.steps, &mut |target| {
            if known(&target) {
                Ok(())
            } else {
                reject(format!("Package runtime static call references unknown tool '{target}'"))
            }
        })?;
    }
    for (index, targets) in &graph {
        if let Some(unknown) = targets.iter().find(|target| !known(target)) {
            let source = sylvia_engine::ruleset::data_ops::to_str(&runtime.tools[*index].0);
            return reject(format!(
                "Package runtime static call from '{source}' references unknown tool '{unknown}'"
            ));
        }
    }
    let position =
        |target: &str| names.iter().position(|name| name.as_deref() == Some(target)).expect("known");
    let mut visiting: HashSet<usize> = HashSet::new();
    let mut visited: HashSet<usize> = HashSet::new();
    fn visit(
        node: usize,
        graph: &[(usize, Vec<String>)],
        position: &dyn Fn(&str) -> usize,
        runtime: &RuntimeTables,
        visiting: &mut HashSet<usize>,
        visited: &mut HashSet<usize>,
    ) -> Outcome<()> {
        if visiting.contains(&node) {
            let name = sylvia_engine::ruleset::data_ops::to_str(&runtime.tools[node].0);
            return reject(format!("Package runtime static call cycle includes '{name}'"));
        }
        if visited.contains(&node) {
            return Ok(());
        }
        visiting.insert(node);
        for target in &graph[node].1 {
            visit(position(target), graph, position, runtime, visiting, visited)?;
        }
        visiting.remove(&node);
        visited.insert(node);
        Ok(())
    }
    for (index, _) in &graph {
        visit(*index, &graph, &position, runtime, &mut visiting, &mut visited)?;
    }
    Ok(())
}

// ── Manifest declarations ──────────────────────────────────────────────────────────────────

fn listed(value: &Data) -> Outcome<Json> {
    if !declared(value) {
        return Ok(Json::Array(Vec::new()));
    }
    Ok(Json::Array(match value {
        Data::List(items) | Data::Tuple(items) => items.iter().map(json_of).collect(),
        Data::Dict(pairs) => pairs.iter().map(|(key, _)| json_of(key)).collect(),
        Data::Str(text) => text.chars().map(|c| Json::String(c.to_string())).collect(),
        other => {
            return Err(EngineError::type_error(format!(
                "'{}' object is not iterable",
                sylvia_engine::ruleset::data_ops::type_name(other)
            ))
            .into())
        }
    }))
}

fn is_text(value: &Data, text: &str) -> bool {
    matches!(value, Data::Str(value) if value == text)
}

/// `None` when a parameter name is not text, which no manifest's text-keyed schema can then agree
/// with.
fn runtime_parameter_schema(tool: &ToolDef) -> Outcome<Option<(JsonMap, Vec<String>)>> {
    let mut properties = JsonMap::new();
    let mut required = Vec::new();
    for parameter in &tool.parameters {
        if !matches!(parameter.from_state, Data::None) {
            continue;
        }
        let kind = &parameter.kind;
        let mut child = JsonMap::new();
        if is_text(kind, "enum") {
            child.insert("type".into(), Json::String("string".into()));
            child.insert("enum".into(), listed(&parameter.enum_values)?);
        } else if is_text(kind, "entity_id") || is_text(kind, "string") {
            child.insert("type".into(), Json::String("string".into()));
        } else if is_text(kind, "entity_id_list") {
            child.insert("type".into(), Json::String("array".into()));
            child.insert("items".into(), serde_json::json!({"type": "string"}));
        } else {
            child.insert("type".into(), json_of(kind));
        }
        if is_text(kind, "array") && !matches!(parameter.items, Data::None) {
            child.insert("items".into(), json_of(&parameter.items));
        }
        if is_text(&parameter.resolve, "participant") {
            child.insert("x-sylvia-gm-reference".into(), Json::String("participant".into()));
        } else if is_text(&parameter.resolve, "entity") {
            child.insert("x-sylvia-gm-reference".into(), Json::String("entity".into()));
        } else if is_text(&parameter.resolve, "entity_list") {
            if let Some(Json::Object(items)) = child.get_mut("items") {
                items.insert("x-sylvia-gm-reference".into(), Json::String("entity".into()));
            }
        }
        if declared(&parameter.description) {
            child.insert("description".into(), json_of(&parameter.description));
        }
        for (field, value) in [
            ("minimum", &parameter.minimum),
            ("maximum", &parameter.maximum),
            ("minItems", &parameter.min_items),
            ("maxItems", &parameter.max_items),
            ("uniqueItems", &parameter.unique_items),
        ] {
            if !matches!(value, Data::None) {
                child.insert(field.into(), json_of(value));
            }
        }
        let Data::Str(name) = &parameter.name else {
            return Ok(None);
        };
        properties.insert(name.clone(), Json::Object(child));
        if declared(&parameter.required) {
            required.push(name.clone());
        }
    }
    Ok(Some((properties, required)))
}

/// Whether two lists of JSON scalars hold the same set.
fn same_set(a: &[Json], b: &[Json]) -> bool {
    let contains = |set: &[Json], item: &Json| set.iter().any(|other| same_value(other, item));
    a.iter().all(|item| contains(b, item)) && b.iter().all(|item| contains(a, item))
}

/// The set of a declared `required`: a list's items or a text's characters.
fn required_items(value: Option<&Json>) -> Outcome<Vec<Json>> {
    match value {
        None => Ok(Vec::new()),
        Some(Json::Array(items)) => {
            if let Some(item) = items.iter().find(|item| item.is_array() || item.is_object()) {
                // A declaration's input schema is an owned payload, so its containers are frozen.
                let kind = if item.is_array() { "FrozenJsonList" } else { "FrozenJsonDict" };
                return Err(EngineError::type_error(format!("unhashable type: '{kind}'")).into());
            }
            Ok(items.clone())
        }
        Some(Json::String(text)) => Ok(text.chars().map(|c| Json::String(c.to_string())).collect()),
        Some(Json::Object(map)) => Ok(map.keys().map(|key| Json::String(key.clone())).collect()),
        Some(other) => {
            let kind = match other {
                Json::Bool(_) => "bool",
                Json::Number(number) if number.is_f64() => "float",
                Json::Number(_) => "int",
                _ => "NoneType",
            };
            Err(EngineError::type_error(format!("'{kind}' object is not iterable")).into())
        }
    }
}

fn schemas_agree(runtime: Option<(JsonMap, Vec<String>)>, declaration: &ToolDeclaration) -> Outcome<bool> {
    let declared = &declaration.input_schema;
    if declared.get("type") != Some(&Json::String("object".into()))
        || declared.get("additionalProperties") != Some(&Json::Bool(false))
    {
        return Ok(false);
    }
    let Some((runtime_properties, runtime_required)) = runtime else {
        return Ok(false);
    };
    let Some(Json::Object(declared_properties)) = declared.get("properties") else {
        return Ok(false);
    };
    if runtime_properties.len() != declared_properties.len()
        || runtime_properties.keys().any(|key| !declared_properties.contains_key(key))
    {
        return Ok(false);
    }
    let runtime_required: Vec<Json> = runtime_required.into_iter().map(Json::String).collect();
    if !same_set(&runtime_required, &required_items(declared.get("required"))?) {
        return Ok(false);
    }
    for (name, expected) in &runtime_properties {
        let (Json::Object(expected), Json::Object(actual)) = (expected, &declared_properties[name]) else {
            return Ok(false);
        };
        for field in [
            "type",
            "enum",
            "items",
            "minimum",
            "maximum",
            "minItems",
            "maxItems",
            "uniqueItems",
            "x-sylvia-gm-reference",
        ] {
            match (expected.get(field), actual.get(field)) {
                (None, None) => {}
                (Some(a), Some(b)) if canonical_json_bytes(a) == canonical_json_bytes(b) => {}
                _ => return Ok(false),
            }
        }
    }
    Ok(true)
}

fn shape_error(message: &str, error: ContentShapeError) -> PackageRuntimeFailure {
    PackageRuntimeFailure::Rejected(PackageRuntimeError::with(message, error.diagnostics))
}

// ── The whole check ────────────────────────────────────────────────────────────────────────

/// Package runtimes the build validated in full, by the SHA-256 of their bytes. The owner adds
/// the bundled SRD runtime's hash from its compiled-in pin, which the build's full validation
/// wrote (`sylvia_owner::preinstall`). An execution parse of bytes with that hash skips the
/// acceptance checks; an authoring parse, and any other bytes, are checked in full.
fn validated_runtimes() -> &'static Mutex<HashSet<String>> {
    static VALIDATED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    VALIDATED.get_or_init(Mutex::default)
}

/// Trusts the runtime bytes with this SHA-256 (64 lower-case hex digits) as validated in full by
/// the build ([`validated_runtimes`]). Returns whether it was trusted: anything else is not.
pub fn trust_validated_runtime_sha256(digest: &str) -> bool {
    let is_digest =
        digest.len() == 64 && digest.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if is_digest {
        validated_runtimes().lock().unwrap_or_else(PoisonError::into_inner).insert(digest.to_owned());
    }
    is_digest
}

/// Whether these exact bytes are a runtime the build validated in full, so that an execution
/// parse of them skips the acceptance checks.
pub fn validated_in_full(runtime_bytes: &[u8]) -> bool {
    let validated = || validated_runtimes().lock().unwrap_or_else(PoisonError::into_inner);
    if validated().is_empty() {
        return false;
    }
    let digest = sylvia_base::hash::sha256_hex(runtime_bytes);
    validated().contains(&digest)
}

/// The execution load (`authoring=False`) skips the content schema and the authoring shape checks,
/// and the acceptance checks too for bytes the build validated in full ([`validated_runtimes`]).
fn load_runtime(package_id: &str, runtime_bytes: &[u8], authoring: bool) -> Outcome<RuntimeTables> {
    let accept = authoring || !validated_in_full(runtime_bytes);
    load_runtime_with(package_id, runtime_bytes, authoring, accept)
}

/// [`load_runtime`], with `accept` saying whether to run the acceptance checks: the configuration
/// schema, the executable layer's validation, the trigger links and the static call graph. They
/// only accept or refuse; none changes what the load returns.
fn load_runtime_with(
    package_id: &str,
    runtime_bytes: &[u8],
    authoring: bool,
    accept: bool,
) -> Outcome<RuntimeTables> {
    if runtime_bytes.len() > PACKAGE_RUNTIME_BYTE_LIMIT {
        return reject("Package runtime exceeds the byte limit");
    }
    let raw = load_yaml(runtime_bytes, authoring)?;
    let Data::Dict(raw_pairs) = &raw else {
        return reject("Package runtime must be an object");
    };
    validate_shape(&raw)?;
    if authoring {
        validate_content_shape("package_runtime", &json_of(&raw), Some(PACKAGE_RUNTIME_PATH))
            .map_err(|error| shape_error("Package runtime fields are invalid", error))?;
        let (expanded, origins) = with_feature_uses(&raw);
        let executable_errors = runtime_authoring_shape_errors(&expanded)?;
        if !executable_errors.is_empty() {
            let diagnostics = executable_errors
                .into_iter()
                .map(|(path, message)| RulesetDiagnostic {
                    code: "runtime_effect_field_invalid".into(),
                    phase: "runtime".into(),
                    message,
                    file: Some(PACKAGE_RUNTIME_PATH.into()),
                    path: Some(origins.restored(&path)),
                    line: None,
                    package_id: None,
                    item_id: None,
                    expected: None,
                    actual: None,
                    guidance: Some("Read the package_runtime executable definition for this field.".into()),
                })
                .collect();
            return Err(
                PackageRuntimeError::with("Package runtime effect fields are invalid", diagnostics).into()
            );
        }
    }
    if !validate_parameter_declarations(raw_pairs)?.is_empty() {
        return reject("Package runtime parameter declarations are invalid");
    }
    let resolved = match resolve_parameter_declarations_with(raw_pairs, &mut |value: &Data| {
        validate_shape(value).map(drop)
    }) {
        Ok(resolved) => resolved,
        Err(ResolveError::Declaration(error)) => return reject(error.message),
        Err(ResolveError::Shape(error)) => return Err(error.into()),
    };
    let mut resolved_data = Data::Dict(resolved);
    feature_uses::expand(&mut resolved_data);
    let descriptor_ok = matches!(resolved_data.get_str("sylvia_gm_runtime"), Some(Data::Dict(pairs))
        if pairs.len() == 2
        && resolved_data.get_str("sylvia_gm_runtime").and_then(|d| d.get_str("format")).is_some()
        && resolved_data.get_str("sylvia_gm_runtime").and_then(|d| d.get_str("state_namespace")).is_some());
    if !descriptor_ok {
        return reject("Package runtime descriptor is invalid");
    }
    let descriptor = resolved_data.get_str("sylvia_gm_runtime").expect("checked above");
    let format = descriptor.get_str("format").expect("checked above");
    let namespace = descriptor.get_str("state_namespace").expect("checked above");
    if *format != Data::Int(RUNTIME_FORMAT) || !is_text(namespace, package_id) {
        return reject("Package runtime contract does not match its manifest");
    }
    if resolved_data.get_str("meta").is_some() {
        return reject("Package runtime repeats manifest-owned identity metadata");
    }
    if accept {
        match check_ruleset_file(&json_of(&resolved_data)) {
            Ok(()) => {}
            Err(ModelRefusal::Invalid) => return reject("Package runtime configuration schema is invalid"),
            Err(ModelRefusal::CrossReference) => {
                return reject("Package runtime cross-references are invalid")
            }
        }
        if !validate_ruleset_data(&resolved_data)?.is_empty() {
            return reject("Package runtime executable layer is invalid");
        }
    }
    let Data::Dict(resolved) = resolved_data else { unreachable!("built as a mapping above") };
    let runtime = match load_runtime_tables(&resolved) {
        Ok(runtime) => runtime,
        Err(error)
            if matches!(error.kind, ErrorKind::KeyError | ErrorKind::TypeError | ErrorKind::ValueError) =>
        {
            return reject("Package runtime executable layer could not load")
        }
        Err(error) => return Err(error.into()),
    };
    if accept {
        validate_trigger_links(&runtime)?;
        validate_static_call_graph(&runtime)?;
    }
    Ok(runtime)
}

/// A package runtime's dot-less writes (`runtime_dot_less_writes`) as Ruleset diagnostics.
/// Admission doesn't refuse them, so a runtime that doesn't read has none here: its admission
/// reports why.
pub fn runtime_dot_less_write_diagnostics(package_id: &str, runtime_bytes: &[u8]) -> Vec<RulesetDiagnostic> {
    let Ok(raw) = load_yaml(runtime_bytes, true) else { return Vec::new() };
    let (raw, origins) = with_feature_uses(&raw);
    let Ok(writes) = runtime_dot_less_writes(&raw) else { return Vec::new() };
    writes
        .into_iter()
        .map(|(path, message)| RulesetDiagnostic {
            code: "runtime_write_field_dot_less".into(),
            phase: "runtime".into(),
            message,
            file: Some(PACKAGE_RUNTIME_PATH.into()),
            path: Some(origins.restored(&path)),
            package_id: Some(package_id.to_owned()),
            guidance: Some(
                "Store a working value in a '_' variable, or write a field of an entity or of combat.".into(),
            ),
            ..Default::default()
        })
        .collect()
}

/// A package runtime's expressions that don't parse (`runtime_unparsed_expressions`) as
/// Ruleset diagnostics. Admission doesn't refuse them, so a runtime that doesn't read has none
/// here: its admission reports why.
pub fn runtime_unparsed_expression_diagnostics(
    package_id: &str,
    runtime_bytes: &[u8],
) -> Vec<RulesetDiagnostic> {
    let Ok(raw) = load_yaml(runtime_bytes, true) else { return Vec::new() };
    let (raw, origins) = with_feature_uses(&raw);
    let Ok(values) = runtime_unparsed_expressions(&raw) else { return Vec::new() };
    values
        .into_iter()
        .map(|(path, message)| RulesetDiagnostic {
            code: "runtime_expression_unparsed".into(),
            phase: "runtime".into(),
            message,
            file: Some(PACKAGE_RUNTIME_PATH.into()),
            path: Some(origins.restored(&path)),
            package_id: Some(package_id.to_owned()),
            guidance: Some(
                "Correct the expression, or write literal text as a quoted string ('text').".into(),
            ),
            ..Default::default()
        })
        .collect()
}

pub fn validate_package_runtime(
    package_id: &str,
    declarations: &[ToolDeclaration],
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<(), PackageRuntimeFailure> {
    let runtime = cached_parse(package_id, runtime_bytes, true)?;
    let declared: Vec<&str> = declarations.iter().map(|declaration| declaration.name.as_str()).collect();
    let unique: HashSet<&str> = declared.iter().copied().collect();
    if unique.len() != declarations.len() {
        return reject("Package runtime manifest tool identities are duplicated");
    }
    let mut declared_names: Vec<&str> = unique.into_iter().collect();
    declared_names.sort_unstable();
    for declaration in declarations {
        let tool = runtime.tool(&declaration.name);
        let agrees = match tool {
            Some(tool) => schemas_agree(runtime_parameter_schema(tool)?, declaration)?,
            None => false,
        };
        if !agrees {
            return reject("Package runtime tool does not match its manifest declaration");
        }
        let tool = tool.expect("agreeing tools exist");
        let Data::Dict(_) = &tool.metadata else {
            let type_name = sylvia_engine::ruleset::data_ops::type_name(&tool.metadata);
            return Err(PackageRuntimeFailure::Uncaught {
                class: "AttributeError",
                message: format!("'{type_name}' object has no attribute 'get'"),
            });
        };
        let metadata = json_of(&tool.metadata);
        let policy = parse_player_controls(metadata.get("player_controls"));
        if policy.preflight.iter().any(|name| runtime.tool(name).is_none()) {
            return reject("Player preflight names an unavailable runtime tool");
        }
        if let Some(label) = metadata.get("activity_label") {
            let path = format!("$.tools.{}.metadata.activity_label", declaration.name);
            validate_activity_label(label, &path)
                .map_err(|error| shape_error("Package activity label is invalid", error))?;
        }
        if let Some(card) = metadata.get("result_card") {
            let path = format!("$.tools.{}.metadata.result_card", declaration.name);
            validate_result_card_declaration(card, &path, Some(&declared_names))
                .map_err(|error| shape_error("Package result-card declaration is invalid", error))?;
        }
    }
    Ok(())
}

/// A package runtime's bytes as a caller holds them: a slice, a `Vec`, or a shared
/// `Arc<Vec<u8>>`. A caller that keeps its bytes in an `Arc` gets an identity match in the parse
/// cache: a kept entry holding the same `Arc` is found without comparing 14.5 MB.
pub trait RuntimeBytes {
    fn runtime_bytes(&self) -> &[u8];
    /// The shared allocation, when the caller holds one.
    fn shared(&self) -> Option<&std::sync::Arc<Vec<u8>>> {
        None
    }
}

impl RuntimeBytes for [u8] {
    fn runtime_bytes(&self) -> &[u8] {
        self
    }
}

impl RuntimeBytes for Vec<u8> {
    fn runtime_bytes(&self) -> &[u8] {
        self
    }
}

impl RuntimeBytes for std::sync::Arc<Vec<u8>> {
    fn runtime_bytes(&self) -> &[u8] {
        self
    }
    fn shared(&self) -> Option<&std::sync::Arc<Vec<u8>>> {
        Some(self)
    }
}

/// The execution parse.
pub(crate) fn parse_runtime(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Outcome<std::sync::Arc<RuntimeTables>> {
    cached_parse(package_id, runtime_bytes, false)
}

/// The most recently used parsed runtimes, as many as [`let_go_of_oldest`] keeps by number and by
/// the size of their bytes, keyed by the package id, the exact bytes and `authoring`. Package
/// validation (`authoring=true`) reads and fills the authoring entries. An execution parse first
/// takes an authoring entry for the same bytes: an authoring parse that succeeds has no duplicate
/// keys, so the execution parse of those bytes builds the same data. An authoring parse never takes
/// an execution entry, since the execution load skips the stricter checks. Neither the cache nor the
/// reuse can change a result.
///
/// A lookup matches the same `Arc` first (see [`RuntimeBytes`]), then equal bytes, by length and
/// then by content. It never hashes them: a SHA-256 of SRD Lite's 14.5 MB runtime took about
/// 64 ms on every call. The identity check is sound because an entry holds its own clone of the
/// `Arc`, so that allocation stays alive and unchanged while the entry exists.
///
/// A miss for bytes another read is already parsing waits for that parse instead of starting a
/// second one. When that parse failed or panicked, nothing was kept, so the waiter parses for
/// itself and gets the result it would have had without the wait.
///
/// A background warm-up parse ([`warm_execution_parse`]) runs at idle priority. A read that
/// needs the bytes it is parsing raises it back to normal priority and then waits for it like any
/// parse in flight: the rest of that parse takes at most as long as a whole parse of the read's
/// own, and two parses of one runtime would compete for the CPU. A warm-up that can't be raised (an
/// ordinary user on Linux can't undo a nice value) is never waited for: on a busy machine the
/// read could wait far longer than its own parse takes, so it parses for itself. When two parses
/// of one key both finish, the first one kept stays.
fn cached_parse(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
    authoring: bool,
) -> Outcome<std::sync::Arc<RuntimeTables>> {
    cached_parse_with(package_id, runtime_bytes, authoring, None, || {
        load_runtime(package_id, runtime_bytes.runtime_bytes(), authoring)
    })
}

/// The priority of a background warm-up's thread, which a read that needs its parse raises.
pub trait WarmupPriority: Send + Sync {
    /// Raise the warm-up thread back to its normal priority, from another thread. Returns whether
    /// it is there now.
    fn raise(&self) -> bool;

    /// Put the warm-up thread at idle priority again, from the warm-up thread itself.
    fn lower(&self);
}

/// [`cached_parse`] for a read (`warmup` `None`) or a background warm-up (`warmup` its thread's
/// priority, when it can be changed, or `Some(None)`), with the parse a miss runs, which tests
/// replace to hold a parse in flight.
fn cached_parse_with(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
    authoring: bool,
    warmup: Option<Option<std::sync::Arc<dyn WarmupPriority>>>,
    load: impl FnOnce() -> Outcome<RuntimeTables>,
) -> Outcome<std::sync::Arc<RuntimeTables>> {
    use std::sync::Arc;
    let background = warmup.is_some();
    let raise = warmup.flatten();
    let (flights, finished) = in_flight();
    let id = loop {
        if let Some(runtime) = kept_parse(package_id, runtime_bytes, authoring) {
            return Ok(runtime);
        }
        let mut parsing = flights.lock().unwrap_or_else(PoisonError::into_inner);
        if !background {
            // Raised under the lock, so the warm-up's thread is still inside this parse.
            for flight in parsing.iter_mut() {
                if flight.background
                    && flight.covers(package_id, runtime_bytes, authoring)
                    && flight.raise.take().is_some_and(|priority| priority.raise())
                {
                    flight.background = false;
                }
            }
        }
        let awaited = |flight: &Flight| {
            (background || !flight.background) && flight.covers(package_id, runtime_bytes, authoring)
        };
        if parsing.iter().any(awaited) {
            let waited = finished.wait_while(parsing, |parsing| parsing.iter().any(awaited));
            drop(waited.unwrap_or_else(PoisonError::into_inner));
            continue;
        }
        // A parse that finished between the lookup and taking the lock kept its result first.
        if let Some(runtime) = kept_parse(package_id, runtime_bytes, authoring) {
            return Ok(runtime);
        }
        let id = FLIGHT_IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        parsing.push(Flight {
            id,
            package_id: package_id.to_owned(),
            bytes: runtime_bytes
                .shared()
                .cloned()
                .unwrap_or_else(|| Arc::new(runtime_bytes.runtime_bytes().to_vec())),
            authoring,
            background,
            raise: raise.clone(),
        });
        break id;
    };
    // Ends this flight on every exit, a panic included, after the result is kept.
    let flight = FlightDone(id);
    let bytes = flight.bytes();
    RUNTIMES_READ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // A failed parse is not kept.
    let runtime = Arc::new(load()?);
    let parsed = parsed_runtimes();
    let mut entries = parsed.lock().unwrap_or_else(PoisonError::into_inner);
    // Another parse of this key finished first (a read beside a warm-up): keep its result.
    if let Some(kept) = kept_in(&mut entries, package_id, runtime_bytes, authoring) {
        drop(entries);
        drop(flight);
        return Ok(kept);
    }
    entries.push(ParsedRuntime {
        package_id: package_id.to_owned(),
        // The caller's own allocation when it shares one; otherwise a copy.
        bytes,
        authoring,
        runtime: runtime.clone(),
    });
    let gone = let_go_of_oldest(&mut entries, |entry| entry.bytes.len());
    drop(entries);
    drop(flight);
    if !gone.is_empty() {
        drop(gone);
        crate::package_host::PackageHost::let_go_of_unused();
    }
    Ok(runtime)
}

/// What is kept of the runtimes read so far, and how often one was read (for tests).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeptRuntimes {
    pub parsed: usize,
    /// The hosts prepared from them.
    pub prepared: usize,
    /// Every parse since the process started, of bytes that were not kept.
    pub read: usize,
}

static RUNTIMES_READ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub fn kept_runtimes() -> KeptRuntimes {
    KeptRuntimes {
        parsed: parsed_runtimes().lock().unwrap_or_else(PoisonError::into_inner).len(),
        prepared: crate::package_host::PackageHost::kept(),
        read: RUNTIMES_READ.load(std::sync::atomic::Ordering::Relaxed),
    }
}

/// The kept parsed runtimes, oldest first.
fn parsed_runtimes() -> &'static std::sync::Mutex<Vec<ParsedRuntime>> {
    static PARSED: std::sync::OnceLock<std::sync::Mutex<Vec<ParsedRuntime>>> = std::sync::OnceLock::new();
    PARSED.get_or_init(|| std::sync::Mutex::new(Vec::new()))
}

/// A kept parse for this key, moved to the newest place.
fn kept_parse(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
    authoring: bool,
) -> Option<std::sync::Arc<RuntimeTables>> {
    let mut entries = parsed_runtimes().lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    kept_in(&mut entries, package_id, runtime_bytes, authoring)
}

/// [`kept_parse`] in the locked entries.
fn kept_in(
    entries: &mut Vec<ParsedRuntime>,
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
    authoring: bool,
) -> Option<std::sync::Arc<RuntimeTables>> {
    // Execution accepts legacy files; it cannot attest the stricter authoring checks.
    let admitted = || entries.iter().position(|entry| entry.is(package_id, runtime_bytes, true));
    let found = if authoring {
        admitted()
    } else {
        admitted().or_else(|| entries.iter().position(|entry| entry.is(package_id, runtime_bytes, false)))
    };
    let index = found?;
    let mut entry = entries.remove(index);
    // Keep the caller's allocation for this key from now on, so its next lookup is the
    // identity match. The bytes are equal, so the key is unchanged.
    if let Some(shared) = runtime_bytes.shared() {
        if !std::sync::Arc::ptr_eq(shared, &entry.bytes) {
            entry.bytes = std::sync::Arc::clone(shared);
        }
    }
    let runtime = entry.runtime.clone();
    entries.push(entry);
    Some(runtime)
}

/// A parse in progress: whose bytes, whether it is the authoring parse, and whether it is a
/// background warm-up at idle priority, which only another warm-up waits for, with what raises
/// it until a read has tried.
struct Flight {
    id: u64,
    package_id: String,
    bytes: std::sync::Arc<Vec<u8>>,
    authoring: bool,
    background: bool,
    raise: Option<std::sync::Arc<dyn WarmupPriority>>,
}

impl Flight {
    /// Whether this parse, once kept, answers a lookup for `(package_id, runtime_bytes,
    /// authoring)`: its own key, or an authoring parse of the bytes an execution parse wants.
    fn covers(
        &self,
        package_id: &str,
        runtime_bytes: &(impl RuntimeBytes + ?Sized),
        authoring: bool,
    ) -> bool {
        if self.package_id != package_id || !(self.authoring == authoring || self.authoring) {
            return false;
        }
        if runtime_bytes.shared().is_some_and(|shared| std::sync::Arc::ptr_eq(shared, &self.bytes)) {
            return true;
        }
        let bytes = runtime_bytes.runtime_bytes();
        self.bytes.len() == bytes.len() && self.bytes[..] == *bytes
    }
}

static FLIGHT_IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The parses in progress, and the signal that one ended.
fn in_flight() -> &'static (std::sync::Mutex<Vec<Flight>>, std::sync::Condvar) {
    static FLIGHTS: std::sync::OnceLock<(std::sync::Mutex<Vec<Flight>>, std::sync::Condvar)> =
        std::sync::OnceLock::new();
    FLIGHTS.get_or_init(|| (std::sync::Mutex::new(Vec::new()), std::sync::Condvar::new()))
}

/// Ends one flight when dropped and wakes every waiter, which looks again.
struct FlightDone(u64);

impl FlightDone {
    /// The flight's bytes, which the kept entry holds.
    fn bytes(&self) -> std::sync::Arc<Vec<u8>> {
        let parsing = in_flight().0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let flight = parsing.iter().find(|flight| flight.id == self.0).expect("this flight is in progress");
        std::sync::Arc::clone(&flight.bytes)
    }
}

impl Drop for FlightDone {
    fn drop(&mut self) {
        let (flights, finished) = in_flight();
        let mut parsing = flights.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        parsing.retain(|flight| flight.id != self.0);
        drop(parsing);
        finished.notify_all();
    }
}

/// Warm the execution parse of one package runtime into the process-wide cache, so the first
/// read that needs it finds it parsed. A read that needs it meanwhile raises the warm-up thread
/// through `priority` and waits for it; without `priority`, or when the raise fails, no read
/// waits for it (see `cached_parse`). The result is dropped: a runtime that fails to parse fails
/// again, with the same error, for the read that needs it.
pub fn warm_execution_parse(
    package_id: &str,
    runtime_bytes: &std::sync::Arc<Vec<u8>>,
    priority: Option<&std::sync::Arc<dyn WarmupPriority>>,
) {
    let _ = cached_parse_with(package_id, runtime_bytes, false, Some(priority.cloned()), || {
        load_runtime(package_id, runtime_bytes, false)
    });
}

/// The resolved Ruleset data of a runtime's execution parse, to be written out at build time and
/// given back to [`keep_prepared_rules`] where reading the YAML again would keep a player waiting.
pub fn prepared_rules(package_id: &str, runtime_bytes: &[u8]) -> Outcome<Vec<(Data, Data)>> {
    Ok(parse_runtime(package_id, runtime_bytes)?.ruleset.clone())
}

/// Keep `ruleset`, which [`prepared_rules`] gave for exactly these bytes, as their execution
/// parse. The caller answers for the pairing; any other bytes are still read and checked in full.
pub fn keep_prepared_rules(
    package_id: &str,
    runtime_bytes: &std::sync::Arc<Vec<u8>>,
    ruleset: Vec<(Data, Data)>,
) -> Outcome<()> {
    cached_parse_with(package_id, runtime_bytes, false, None, || {
        sylvia_engine::ruleset::runtime_tables::tables_of_resolved(ruleset).map_err(Into::into)
    })?;
    Ok(())
}

/// An update's preview reads the old and the new rules by turns: both must fit among the kept ones.
const _: () = assert!(KEPT_RULES_BYTE_BUDGET >= 2 * PACKAGE_RUNTIME_BYTE_LIMIT);

/// One kept parse and its key: the package id, the exact bytes (kept alive here) and whether it
/// was the authoring parse.
struct ParsedRuntime {
    package_id: String,
    bytes: std::sync::Arc<Vec<u8>>,
    authoring: bool,
    runtime: std::sync::Arc<RuntimeTables>,
}

impl ParsedRuntime {
    fn is(&self, package_id: &str, runtime_bytes: &(impl RuntimeBytes + ?Sized), authoring: bool) -> bool {
        if self.authoring != authoring || self.package_id != package_id {
            return false;
        }
        if runtime_bytes.shared().is_some_and(|shared| std::sync::Arc::ptr_eq(shared, &self.bytes)) {
            return true;
        }
        let bytes = runtime_bytes.runtime_bytes();
        self.bytes.len() == bytes.len() && self.bytes[..] == *bytes
    }
}

/// What the Ruleset test worker reads of the primary package's runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesetTestRuntimeFacts {
    /// The `required` tools that have pre-conditions, in `required`'s order.
    pub required_preconditions: Vec<String>,
    /// The Ruleset declares a `model_decision_scope` object (an empty one counts; no fallback to the
    /// boundary).
    pub requires_handoff: bool,
}

/// The cached execution parse, then which required tools have pre-conditions and whether the
/// Ruleset needs a decision handoff. A required name the runtime lacks fails, for the first
/// missing name in `required`'s order.
pub fn ruleset_test_runtime_facts(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
    required: &[&str],
) -> Result<RulesetTestRuntimeFacts, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let mut required_preconditions = Vec::new();
    for name in required {
        let Some(tool) = runtime.tool(name) else {
            return Err(PackageRuntimeFailure::Uncaught {
                class: "KeyError",
                message: sylvia_base::text::repr(name),
            });
        };
        if declared(&tool.pre_conditions) {
            required_preconditions.push((*name).to_owned());
        }
    }
    let requires_handoff = runtime.ruleset.iter().any(|(key, value)| {
        matches!(key, Data::Str(text) if text == "model_decision_scope") && matches!(value, Data::Dict(_))
    });
    Ok(RulesetTestRuntimeFacts { required_preconditions, requires_handoff })
}

/// The validated Ruleset-owned active-actor control projection (`model_decision_scope`, else
/// `model_decision_boundary`), as mutable JSON. An empty scope falls back to the boundary, and a
/// value that is not an object counts as absent.
pub fn package_model_decision_boundary(
    package_id: &str,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<Option<JsonMap>, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let declared = |name: &str| {
        runtime.ruleset.iter().find_map(|(key, value)| match (key, value) {
            (Data::Str(key), Data::Dict(_)) if key == name => Some(value),
            _ => None,
        })
    };
    let chosen = match declared("model_decision_scope") {
        Some(Data::Dict(pairs)) if !pairs.is_empty() => declared("model_decision_scope"),
        _ => declared("model_decision_boundary"),
    };
    Ok(chosen.map(|value| match json_of(value) {
        Json::Object(map) => map,
        _ => unreachable!("an object"),
    }))
}

/// The runtime has the declared tool and its parameters agree with the declared schema.
pub(crate) fn validate_runtime_declaration<'r>(
    runtime: &'r RuntimeTables,
    declaration: &ToolDeclaration,
) -> Outcome<&'r ToolDef> {
    match runtime.tool(&declaration.name) {
        Some(tool) if schemas_agree(runtime_parameter_schema(tool)?, declaration)? => Ok(tool),
        _ => reject("Package runtime tool does not match its manifest declaration"),
    }
}

fn runtime_tool<'r>(runtime: &'r RuntimeTables, name: &str) -> Outcome<&'r ToolDef> {
    runtime
        .tool(name)
        .ok_or_else(|| PackageRuntimeFailure::Uncaught { class: "KeyError", message: format!("'{name}'") })
}

/// The tool's metadata, which must be a mapping.
fn tool_metadata(tool: &ToolDef) -> Outcome<JsonMap> {
    match json_of(&tool.metadata) {
        Json::Object(map) => Ok(map),
        _ => Err(PackageRuntimeFailure::Uncaught {
            class: "AttributeError",
            message: format!(
                "'{}' object has no attribute 'get'",
                sylvia_engine::ruleset::data_ops::type_name(&tool.metadata)
            ),
        }),
    }
}

/// The tool is in the runtime's literal-false refusal set.
pub fn package_tool_permanently_refused(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<bool, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    Ok(runtime
        .permanently_refused
        .iter()
        .any(|name| matches!(name, Data::Str(text) if *text == declaration.name)))
}

/// The package-authored model-facing purpose, trimmed.
pub fn package_tool_description(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<String, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let tool = validate_runtime_declaration(&runtime, declaration)?;
    let text = sylvia_domain::json_read::python_text(&json_of(&tool.description));
    Ok(sylvia_base::text::strip(&text).to_owned())
}

/// The Ruleset-authored model behavior and its state predicates.
pub fn package_tool_model_behavior(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<
    (sylvia_domain::authority::ModelToolBehavior, Vec<sylvia_domain::package_library::StatePredicate>),
    PackageRuntimeFailure,
> {
    use sylvia_domain::json_read::{is_set, python_text};
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let tool = validate_runtime_declaration(&runtime, declaration)?;
    let metadata = tool_metadata(tool)?;
    let unsupported = || reject("Package runtime model behavior is unsupported");
    let mut raw = metadata.get("model_behavior").cloned().unwrap_or_else(|| Json::from("optional"));
    let mut raw_predicates = Json::Array(Vec::new());
    if let Json::Object(map) = &raw {
        raw_predicates = map.get("state_predicates").cloned().unwrap_or_else(|| Json::Array(Vec::new()));
        raw = map.get("kind").cloned().unwrap_or(Json::Null);
    }
    let Json::String(kind) = &raw else { return unsupported() };
    let Json::Array(items) = &raw_predicates else { return unsupported() };
    let Some(behavior) = sylvia_domain::authority::ModelToolBehavior::parse(kind) else {
        return unsupported();
    };
    let mut predicates = Vec::new();
    for item in items {
        let Json::Object(predicate) = item else { continue };
        let (Some(namespace), Some(key), Some(equals)) =
            (predicate.get("namespace"), predicate.get("key"), predicate.get("equals"))
        else {
            return unsupported();
        };
        predicates.push(sylvia_domain::package_library::StatePredicate {
            namespace: python_text(namespace),
            key: python_text(key),
            equals: equals.clone(),
            negated: predicate.get("negated").is_some_and(is_set),
        });
    }
    Ok((behavior, predicates))
}

/// An authored result-card title of 1 to 256 characters, stripped, or "".
pub fn package_tool_decision_title(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<String, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let tool = validate_runtime_declaration(&runtime, declaration)?;
    let metadata = tool_metadata(tool)?;
    let title = match metadata.get("result_card") {
        Some(Json::Object(card)) => card.get("title"),
        _ => None,
    };
    Ok(match title {
        Some(Json::String(title)) if (1..=256).contains(&title.chars().count()) => {
            sylvia_base::text::strip(title).to_owned()
        }
        _ => String::new(),
    })
}

/// The direct-input policy from the same bytes, read without checking the declaration.
pub fn package_tool_player_controls(
    package_id: &str,
    declaration: &ToolDeclaration,
    runtime_bytes: &(impl RuntimeBytes + ?Sized),
) -> Result<PlayerControls, PackageRuntimeFailure> {
    let runtime = parse_runtime(package_id, runtime_bytes)?;
    let metadata = tool_metadata(runtime_tool(&runtime, &declaration.name)?)?;
    Ok(parse_player_controls(metadata.get("player_controls")))
}

pub(crate) fn rejection(message: &str) -> PackageRuntimeFailure {
    PackageRuntimeError::new(message).into()
}

pub(crate) fn tool_metadata_of(runtime: &RuntimeTables, name: &str) -> Outcome<JsonMap> {
    tool_metadata(runtime_tool(runtime, name)?)
}

#[cfg(test)]
mod trust_tests {
    use super::*;
    use crate::bundled_packages::{BundledPackages, BundledSources};

    const SRD: &str = "sylvia.srd-lite.bg3";

    /// The bundled SRD's runtime, as the bundled archive holds it.
    fn bundled_srd_runtime() -> Vec<u8> {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
        let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
        let archive = bundled.bundled_srd_archive().unwrap();
        let admitted = sylvia_domain::package_archive::admit_package_archive(&archive).unwrap();
        let index = admitted.manifests.iter().position(|manifest| manifest.package_id == SRD).unwrap();
        let runtime = admitted
            .files
            .iter()
            .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)
            .unwrap();
        admitted.read_file(runtime).unwrap()
    }

    /// `bytes` with one byte changed: the last letter of the first static call to `tool`, so the
    /// call names a tool that doesn't exist.
    fn one_byte_edit(bytes: &[u8], tool: &str) -> Vec<u8> {
        let call = format!("call: {tool}\n").into_bytes();
        let at = bytes
            .windows(call.len())
            .position(|window| window == call.as_slice())
            .expect("the call is there");
        let mut edited = bytes.to_vec();
        let last = at + call.len() - 2;
        edited[last] = if edited[last] == b'z' { b'y' } else { b'z' };
        edited
    }

    /// The static call graph: each tool's and procedure's call targets, sorted.
    fn call_graph(runtime: &RuntimeTables) -> Vec<(Data, Vec<String>)> {
        let mut graph = Vec::new();
        for (name, tool) in &runtime.tools {
            let mut targets = all_names(call_names, &tool.effects).unwrap();
            targets.sort();
            graph.push((name.clone(), targets));
        }
        for (name, procedure) in &runtime.procedures {
            let mut targets = all_names(call_names, &procedure.steps).unwrap();
            targets.sort();
            graph.push((name.clone(), targets));
        }
        graph
    }

    fn refusal(outcome: Outcome<RuntimeTables>) -> String {
        match outcome {
            Err(PackageRuntimeFailure::Rejected(error)) => error.message,
            Err(other) => panic!("another failure: {other:?}"),
            Ok(_) => panic!("accepted"),
        }
    }

    /// A one-tool runtime for `package_id` whose tool calls `bow`, a tool it doesn't have.
    fn calls_a_missing_tool(package_id: &str) -> Vec<u8> {
        format!(
            "sylvia_gm_runtime:
  format: 1
  state_namespace: {package_id}
tools:
  wave:
    description: Wave.
    parameters: []
    effects:
    - call: bow
"
        )
        .into_bytes()
    }

    /// The four acceptance checks only accept or refuse: the bundled runtime loads to the same
    /// tables and call graph with them and without them, and through the trust.
    #[test]
    fn the_bundled_runtime_loads_the_same_trusted_and_in_full() {
        let bytes = bundled_srd_runtime();
        let full = load_runtime_with(SRD, &bytes, false, true).expect("the bundled runtime is valid");
        let unchecked = load_runtime_with(SRD, &bytes, false, false).unwrap();
        assert!(unchecked == full, "the checks changed the tables");
        assert_eq!(call_graph(&unchecked), call_graph(&full));
        assert!(!call_graph(&full).iter().all(|(_, targets)| targets.is_empty()), "no static calls");
        assert!(trust_validated_runtime_sha256(&sylvia_base::hash::sha256_hex(&bytes)));
        assert!(validated_in_full(&bytes));
        let trusted = load_runtime(SRD, &bytes, false).unwrap();
        assert!(trusted == full, "the trusted load differs");
        assert_eq!(call_graph(&trusted), call_graph(&full));
    }

    /// The trust covers the exact bytes: a one-byte edit of the trusted runtime, at the same
    /// version and length, is checked in full and refused.
    #[test]
    fn a_one_byte_edit_of_the_trusted_runtime_is_checked_in_full() {
        let bytes = bundled_srd_runtime();
        assert!(trust_validated_runtime_sha256(&sylvia_base::hash::sha256_hex(&bytes)));
        let edited = one_byte_edit(&bytes, "qualify_srd_lite_shared_movement_body");
        assert_eq!(edited.len(), bytes.len());
        assert!(!validated_in_full(&edited));
        // The edit loads when the checks are skipped, so the refusal is theirs.
        assert!(load_runtime_with(SRD, &edited, false, false).is_ok());
        let refused = refusal(load_runtime(SRD, &edited, false));
        assert!(refused.starts_with("Package runtime"), "{refused}");
        assert_eq!(refusal(load_runtime(SRD, &edited, true)), refused);
    }

    /// An authoring load is checked in full even of trusted bytes.
    #[test]
    fn an_authoring_load_of_trusted_bytes_is_checked_in_full() {
        // Trusts a runtime that fails the checks, as a wrong trust would.
        let edited = one_byte_edit(&bundled_srd_runtime(), "qualify_srd_tsunami_swim_segment");
        assert!(trust_validated_runtime_sha256(&sylvia_base::hash::sha256_hex(&edited)));
        assert!(
            load_runtime(SRD, &edited, false).is_ok(),
            "an execution load of trusted bytes skips the checks"
        );
        let refused = refusal(load_runtime(SRD, &edited, true));
        assert!(refused.starts_with("Package runtime"), "{refused}");
    }

    /// Another package's runtime is checked in full while the bundled SRD's is trusted, and the
    /// SRD's trusted bytes don't load as another package's.
    #[test]
    fn another_package_is_checked_in_full() {
        assert!(trust_validated_runtime_sha256(&sylvia_base::hash::sha256_hex(bundled_srd_runtime())));
        let package = "test.trust.other";
        let bytes = calls_a_missing_tool(package);
        assert!(!validated_in_full(&bytes));
        assert!(load_runtime_with(package, &bytes, false, false).is_ok());
        let refused = refusal(load_runtime(package, &bytes, false));
        assert!(refused.starts_with("Package runtime"), "{refused}");
        assert_eq!(
            refusal(load_runtime("test.trust.other", &bundled_srd_runtime(), false)),
            "Package runtime contract does not match its manifest"
        );
    }
}

#[cfg(test)]
mod parse_cache_tests {
    use super::*;
    use std::sync::Arc;

    /// A one-tool runtime for `package_id` (its state namespace) whose description is `description`.
    fn runtime(package_id: &str, description: &str) -> Vec<u8> {
        format!(
            "sylvia_gm_runtime:
  format: 1
  state_namespace: {package_id}
tools:
  wave:
    description: {description}
    parameters:
    - name: pressure
      type: integer
      required: true
    effects: []
"
        )
        .into_bytes()
    }

    fn declaration() -> ToolDeclaration {
        let schema = serde_json::json!({
            "additionalProperties": false, "properties": {"pressure": {"type": "integer"}},
            "required": ["pressure"], "type": "object",
        });
        ToolDeclaration {
            name: "wave".into(),
            capability: "test.cache".into(),
            input_schema: schema.as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: vec!["open".into()],
            writers: vec!["dm".into()],
        }
    }

    fn description(package_id: &str, bytes: &[u8]) -> String {
        package_tool_description(package_id, &declaration(), bytes).expect("a valid runtime")
    }

    #[test]
    fn different_runtimes_of_the_same_length_never_share_an_entry() {
        let package = "test.cache.lengths";
        let (first, second) = (runtime(package, "Wave hello."), runtime(package, "Bow, hello."));
        assert_eq!(first.len(), second.len());
        assert_eq!(description(package, &first), "Wave hello.");
        assert_eq!(description(package, &second), "Bow, hello.");
        assert_eq!(description(package, &first), "Wave hello.");
        assert_eq!(description(package, &second), "Bow, hello.");
    }

    #[test]
    fn the_package_id_is_part_of_the_key() {
        // A runtime names its package's state namespace, so these bytes parse only for their own
        // package: a key without the package id would hand the other package this parse.
        let bytes = runtime("test.cache.owner", "Wave hello.");
        assert!(parse_runtime("test.cache.owner", &bytes).is_ok());
        match parse_runtime("test.cache.other", &bytes) {
            Err(PackageRuntimeFailure::Rejected(error)) => {
                assert_eq!(error.message, "Package runtime contract does not match its manifest");
            }
            Err(other) => panic!("another failure: {other:?}"),
            Ok(_) => panic!("another package's parse was reused"),
        }
    }

    #[test]
    fn equal_bytes_reuse_the_parse() {
        let package = "test.cache.reuse";
        let bytes = runtime(package, "Nod once.");
        let parsed = parse_runtime(package, &bytes).unwrap();
        assert!(Arc::ptr_eq(&parsed, &parse_runtime(package, &bytes).unwrap()));
        // Another allocation of the same bytes is the same key.
        let copy = bytes.clone();
        assert!(Arc::ptr_eq(&parsed, &parse_runtime(package, &copy).unwrap()));
    }

    #[test]
    fn a_shared_runtime_is_kept_as_the_callers_own_allocation() {
        let package = "test.cache.shared";
        let bytes = Arc::new(runtime(package, "Shrug."));
        let parsed = parse_runtime(package, &bytes).unwrap();
        // The entry holds the caller's Arc, not a copy, so its address names these bytes for
        // as long as the entry exists.
        assert_eq!(Arc::strong_count(&bytes), 2);
        assert!(Arc::ptr_eq(&parsed, &parse_runtime(package, &bytes).unwrap()));
        // Equal bytes in another allocation still find the entry, by content, and the entry then
        // keeps that allocation, so its next lookup is by identity.
        let other = Arc::new(bytes.to_vec());
        assert!(Arc::ptr_eq(&parsed, &parse_runtime(package, &other).unwrap()));
        assert_eq!((Arc::strong_count(&bytes), Arc::strong_count(&other)), (1, 2));
        assert!(Arc::ptr_eq(&parsed, &parse_runtime(package, &bytes[..]).unwrap()));
    }

    #[test]
    fn validation_fills_the_authoring_entry_and_execution_takes_it() {
        let package = "test.cache.authoring";
        let bytes = runtime(package, "Clap twice.");
        validate_package_runtime(package, &[declaration()], &bytes).unwrap();
        // Both lookups find the one entry validation kept: no parse runs for either.
        let execution = parse_runtime(package, &bytes).unwrap();
        assert!(Arc::ptr_eq(&execution, &cached_parse(package, &bytes, true).unwrap()));
    }

    #[test]
    fn an_authoring_parse_never_takes_an_execution_entry() {
        // A duplicate field loads for execution but not for authoring.
        let package = "test.cache.strict";
        let bytes = String::from_utf8(runtime(package, "Spin."))
            .unwrap()
            .replace(
                "    effects: []
",
                "    effects: []
    effects: []
",
            )
            .into_bytes();
        assert!(parse_runtime(package, &bytes).is_ok());
        match validate_package_runtime(package, &[declaration()], &bytes) {
            Err(PackageRuntimeFailure::Rejected(error)) => {
                assert_eq!(error.message, "Package runtime YAML is invalid");
            }
            Err(other) => panic!("another failure: {other:?}"),
            Ok(()) => panic!("the execution parse was reused for validation"),
        }
    }

    #[test]
    fn procedure_step_checks_apply_only_to_authoring_admission() {
        // Admission refuses these steps at the steps list; the execution load of the same bytes keeps
        // them as written.
        for (index, step) in
            ["{nested_call: helper}", "{condition: \"eval('x')\", on_true: []}"].into_iter().enumerate()
        {
            let package = format!("test.authoring.steps{index}");
            let bytes = format!(
                "sylvia_gm_runtime: {{format: 1, state_namespace: {package}}}
tools: {{}}
procedures:
  ready: {{trigger: on_ready, steps: [{step}]}}
"
            )
            .into_bytes();
            match validate_package_runtime(&package, &[], &bytes) {
                Err(PackageRuntimeFailure::Rejected(error)) => assert!(
                    error
                        .diagnostics
                        .iter()
                        .any(|item| item.path.as_deref() == Some("$.procedures.ready.steps")),
                    "{error:?}"
                ),
                Err(other) => panic!("another failure: {other:?}"),
                Ok(()) => panic!("admission accepted {step}"),
            }
            let installed = parse_runtime(&package, &bytes).expect("the execution load accepts the step");
            let expected = load_yaml(format!("[{step}]").as_bytes(), false).unwrap();
            let ready = installed
                .procedures
                .iter()
                .find(|(name, _)| matches!(name, Data::Str(text) if text == "ready"))
                .unwrap();
            assert_eq!(ready.1.steps, expected);
        }
    }

    /// A parse held in flight on another thread until `release` is sent, ending as `finish`
    /// says. Returns the thread and the signal that the parse began.
    fn held_parse(
        package: &'static str,
        bytes: Arc<Vec<u8>>,
        release: std::sync::mpsc::Receiver<()>,
        finish: fn(&'static str, &[u8]) -> Outcome<RuntimeTables>,
    ) -> (std::thread::JoinHandle<Outcome<Arc<RuntimeTables>>>, std::sync::mpsc::Receiver<()>) {
        held_parse_as(None, package, bytes, release, finish)
    }

    /// [`held_parse`] as a read (`warmup` `None`) or a background warm-up.
    fn held_parse_as(
        warmup: Option<Option<Arc<dyn WarmupPriority>>>,
        package: &'static str,
        bytes: Arc<Vec<u8>>,
        release: std::sync::mpsc::Receiver<()>,
        finish: fn(&'static str, &[u8]) -> Outcome<RuntimeTables>,
    ) -> (std::thread::JoinHandle<Outcome<Arc<RuntimeTables>>>, std::sync::mpsc::Receiver<()>) {
        let (began, began_signal) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            cached_parse_with(package, &bytes, false, warmup, || {
                began.send(()).unwrap();
                release.recv().unwrap();
                finish(package, &bytes[..])
            })
        });
        (thread, began_signal)
    }

    /// Start an ordinary parse of `bytes` on another thread; its result arrives on the receiver.
    fn waiting_parse(
        package: &'static str,
        bytes: Vec<u8>,
    ) -> std::sync::mpsc::Receiver<Outcome<Arc<RuntimeTables>>> {
        let (done, result) = std::sync::mpsc::channel();
        std::thread::spawn(move || done.send(parse_runtime(package, &bytes)).unwrap());
        result
    }

    const NEVER: std::time::Duration = std::time::Duration::from_secs(120);
    const A_MOMENT: std::time::Duration = std::time::Duration::from_millis(300);

    fn message(outcome: &Outcome<Arc<RuntimeTables>>) -> String {
        match outcome {
            Err(PackageRuntimeFailure::Rejected(error)) => error.message.clone(),
            Err(other) => format!("{other:?}"),
            Ok(_) => "parsed".into(),
        }
    }

    #[test]
    fn a_parse_in_flight_is_shared_with_a_caller_that_needs_the_same_bytes() {
        let package = "test.cache.flight.shared";
        let bytes = Arc::new(runtime(package, "Wave in flight."));
        let (release, released) = std::sync::mpsc::channel();
        let (held, began) = held_parse(package, Arc::clone(&bytes), released, |package, bytes| {
            load_runtime(package, bytes, false)
        });
        began.recv_timeout(NEVER).unwrap();
        let waiting = waiting_parse(package, bytes.to_vec());
        // The caller waits for the parse in flight instead of starting its own.
        assert!(waiting.recv_timeout(A_MOMENT).is_err());
        release.send(()).unwrap();
        let shared = held.join().unwrap().unwrap();
        let waited = waiting.recv_timeout(NEVER).unwrap().unwrap();
        assert!(Arc::ptr_eq(&shared, &waited));
    }

    #[test]
    fn a_failed_parse_in_flight_leaves_the_waiting_caller_its_own_result() {
        let package = "test.cache.flight.failed";
        let bytes = Arc::new(runtime(package, "Wave after a failure."));
        let (release, released) = std::sync::mpsc::channel();
        let (held, began) = held_parse(package, Arc::clone(&bytes), released, |_, _| {
            reject("The warm-up failed for its own reason")
        });
        began.recv_timeout(NEVER).unwrap();
        let waiting = waiting_parse(package, bytes.to_vec());
        assert!(waiting.recv_timeout(A_MOMENT).is_err());
        release.send(()).unwrap();
        assert_eq!(message(&held.join().unwrap()), "The warm-up failed for its own reason");
        // Nothing was kept, so the caller parsed for itself: the runtime is valid.
        assert_eq!(message(&waiting.recv_timeout(NEVER).unwrap()), "parsed");

        // A caller whose own parse fails gets its own error, not the one in flight.
        let package = "test.cache.flight.invalid";
        let invalid = b"tools: [".to_vec();
        let (release, released) = std::sync::mpsc::channel();
        let (held, began) = held_parse(package, Arc::new(invalid.clone()), released, |_, _| {
            reject("The warm-up failed for its own reason")
        });
        began.recv_timeout(NEVER).unwrap();
        let waiting = waiting_parse(package, invalid.clone());
        assert!(waiting.recv_timeout(A_MOMENT).is_err());
        release.send(()).unwrap();
        let _ = held.join().unwrap();
        let own = message(&parse_runtime(package, &invalid));
        assert_ne!(own, "parsed");
        assert_eq!(message(&waiting.recv_timeout(NEVER).unwrap()), own);
    }

    #[test]
    fn a_panicked_parse_in_flight_never_leaves_a_caller_waiting() {
        let package = "test.cache.flight.panicked";
        let bytes = Arc::new(runtime(package, "Wave after a panic."));
        let (release, released) = std::sync::mpsc::channel();
        let (held, began) =
            held_parse(package, Arc::clone(&bytes), released, |_, _| panic!("the warm-up panicked"));
        began.recv_timeout(NEVER).unwrap();
        let waiting = waiting_parse(package, bytes.to_vec());
        assert!(waiting.recv_timeout(A_MOMENT).is_err());
        release.send(()).unwrap();
        assert!(held.join().is_err());
        assert_eq!(message(&waiting.recv_timeout(NEVER).unwrap()), "parsed");
        // The parse the caller made is kept as usual.
        assert!(Arc::ptr_eq(
            &parse_runtime(package, &bytes).unwrap(),
            &parse_runtime(package, &bytes[..]).unwrap()
        ));
    }

    /// A warm-up thread's priority that counts the raises and answers as `raised` says.
    struct CountedPriority {
        raises: std::sync::atomic::AtomicUsize,
        raised: bool,
    }

    impl WarmupPriority for CountedPriority {
        fn raise(&self) -> bool {
            self.raises.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.raised
        }

        fn lower(&self) {}
    }

    fn counted(raised: bool) -> Arc<CountedPriority> {
        Arc::new(CountedPriority { raises: std::sync::atomic::AtomicUsize::new(0), raised })
    }

    fn raises(priority: &CountedPriority) -> usize {
        priority.raises.load(std::sync::atomic::Ordering::SeqCst)
    }

    #[test]
    fn a_read_raises_a_warm_up_of_its_runtime_and_waits_for_it() {
        let package = "test.cache.flight.raised";
        let bytes = Arc::new(runtime(package, "Wave once raised."));
        let priority = counted(true);
        let warmup: Arc<dyn WarmupPriority> = priority.clone();
        let (release, released) = std::sync::mpsc::channel();
        let (warming, began) =
            held_parse_as(Some(Some(warmup)), package, Arc::clone(&bytes), released, |package, bytes| {
                load_runtime(package, bytes, false)
            });
        began.recv_timeout(NEVER).unwrap();
        let first = waiting_parse(package, bytes.to_vec());
        assert!(first.recv_timeout(A_MOMENT).is_err());
        assert_eq!(raises(&priority), 1);
        // A second read waits for the same raised parse and raises nothing more.
        let second = waiting_parse(package, bytes.to_vec());
        assert!(second.recv_timeout(A_MOMENT).is_err());
        assert_eq!(raises(&priority), 1);
        release.send(()).unwrap();
        let warmed = warming.join().unwrap().unwrap();
        assert!(Arc::ptr_eq(&warmed, &first.recv_timeout(NEVER).unwrap().unwrap()));
        assert!(Arc::ptr_eq(&warmed, &second.recv_timeout(NEVER).unwrap().unwrap()));
    }

    #[test]
    fn a_read_whose_raise_fails_parses_for_itself() {
        let package = "test.cache.flight.unraised";
        let bytes = Arc::new(runtime(package, "Wave left low."));
        let priority = counted(false);
        let warmup: Arc<dyn WarmupPriority> = priority.clone();
        let (release, released) = std::sync::mpsc::channel();
        let (warming, began) =
            held_parse_as(Some(Some(warmup)), package, Arc::clone(&bytes), released, |package, bytes| {
                load_runtime(package, bytes, false)
            });
        began.recv_timeout(NEVER).unwrap();
        let read = waiting_parse(package, bytes.to_vec()).recv_timeout(NEVER).unwrap().unwrap();
        assert_eq!(raises(&priority), 1);
        // The next read finds the first read's parse kept, and tries no raise.
        assert!(Arc::ptr_eq(&read, &parse_runtime(package, &bytes[..]).unwrap()));
        assert_eq!(raises(&priority), 1);
        release.send(()).unwrap();
        assert!(Arc::ptr_eq(&read, &warming.join().unwrap().unwrap()));
    }

    #[test]
    fn a_read_never_waits_for_a_warm_up_it_cannot_raise() {
        // The warm-up runs at idle priority: a read waiting for it could wait far longer than
        // its own parse takes. The read parses for itself, and the warm-up, finishing later,
        // keeps it.
        let package = "test.cache.flight.background";
        let bytes = Arc::new(runtime(package, "Wave in the background."));
        let (release, released) = std::sync::mpsc::channel();
        let (warming, began) =
            held_parse_as(Some(None), package, Arc::clone(&bytes), released, |package, bytes| {
                load_runtime(package, bytes, false)
            });
        began.recv_timeout(NEVER).unwrap();
        let read = waiting_parse(package, bytes.to_vec()).recv_timeout(NEVER).unwrap().unwrap();
        release.send(()).unwrap();
        let warmed = warming.join().unwrap().unwrap();
        assert!(Arc::ptr_eq(&read, &warmed));
        assert!(Arc::ptr_eq(&read, &parse_runtime(package, &bytes).unwrap()));

        // A warm-up does wait for a read's parse in flight, and takes its result.
        let package = "test.cache.flight.read-first";
        let bytes = Arc::new(runtime(package, "Wave before the warm-up."));
        let (release, released) = std::sync::mpsc::channel();
        let (reading, began) = held_parse(package, Arc::clone(&bytes), released, |package, bytes| {
            load_runtime(package, bytes, false)
        });
        began.recv_timeout(NEVER).unwrap();
        let (done, warmed) = std::sync::mpsc::channel();
        let warm_bytes = Arc::clone(&bytes);
        std::thread::spawn(move || {
            warm_execution_parse(package, &warm_bytes, None);
            done.send(()).unwrap();
        });
        assert!(warmed.recv_timeout(A_MOMENT).is_err());
        release.send(()).unwrap();
        let read = reading.join().unwrap().unwrap();
        warmed.recv_timeout(NEVER).unwrap();
        assert!(Arc::ptr_eq(&read, &parse_runtime(package, &bytes).unwrap()));
    }
}

/// Every runtime in the repository's `rulesets/` folder: each committed `runtime/ruleset.yaml`,
/// and each `ruleset-source.yaml` compiled as Builder compiles it, by where it came from.
#[cfg(test)]
pub(crate) fn repository_runtimes() -> Vec<(String, Data)> {
    let rulesets = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets");
    let mut runtimes = Vec::new();
    let mut folders: Vec<_> = std::fs::read_dir(&rulesets).expect("the rulesets folder").flatten().collect();
    folders.sort_by_key(|folder| folder.path());
    for folder in folders {
        let path = folder.path();
        if let Ok(bytes) = std::fs::read(path.join(PACKAGE_RUNTIME_PATH)) {
            runtimes.push((path.join(PACKAGE_RUNTIME_PATH).display().to_string(), bytes));
        }
        if let Ok(source) = std::fs::read(path.join("ruleset-source.yaml")) {
            let compiled = crate::ruleset_source::compile_ruleset_source(&source)
                .unwrap_or_else(|error| panic!("{}: {}", path.display(), error.message()));
            let (_, bytes) = compiled
                .draft
                .payloads
                .iter()
                .find(|(file, _)| file == PACKAGE_RUNTIME_PATH)
                .expect("a compiled source's runtime");
            runtimes.push((path.join("ruleset-source.yaml").display().to_string(), bytes.clone()));
        }
    }
    runtimes
        .into_iter()
        .map(|(name, bytes)| {
            let runtime = load_bounded_runtime_yaml(&bytes).unwrap_or_else(|_| panic!("{name}"));
            (name, runtime)
        })
        .collect()
}

#[cfg(test)]
mod state_declaration_tests {
    use super::*;
    use sylvia_engine::ruleset::state_kinds::without_state_declarations;

    /// Declaring state kinds changes no tool's input schema: with `state_kinds` and every `kind`
    /// taken out, each of the repository's runtimes asks the model for the same inputs.
    #[test]
    fn declaring_state_kinds_changes_no_tool_input_schema() {
        let mut declared = 0;
        for (name, runtime) in repository_runtimes() {
            let plain = without_state_declarations(&runtime);
            if plain == runtime {
                continue;
            }
            declared += 1;
            let tables = |raw: &Data| {
                let Data::Dict(pairs) = raw else { panic!("{name} is not a mapping") };
                load_runtime_tables(pairs).unwrap_or_else(|error| panic!("{name}: {}", error.message))
            };
            let (with, without) = (tables(&runtime), tables(&plain));
            assert_eq!(with.tools.len(), without.tools.len(), "{name}");
            for ((tool_name, tool), (plain_name, plain_tool)) in with.tools.iter().zip(&without.tools) {
                assert_eq!(tool_name, plain_name, "{name}");
                let schema = |tool: &ToolDef| {
                    runtime_parameter_schema(tool)
                        .unwrap_or_else(|_| panic!("{name}: {tool_name:?}'s input schema"))
                };
                assert_eq!(schema(tool), schema(plain_tool), "{name}: {tool_name:?}");
            }
        }
        assert!(declared > 0, "a repository runtime declares its state");
    }
}

#[cfg(test)]
#[path = "package_runtime_room_tests.rs"]
mod room_tests;
