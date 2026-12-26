//! A Ruleset's state declarations and the check of its tools against them.
//!
//! `state_kinds` names each kind of state the tools hold and describes it in a subset of JSON
//! Schema: `type` (one name or a list, `null` among them for a field that may be empty),
//! `properties`, `items` for a list's elements, `additionalProperties` for a map's values (or
//! `false`), and `required`. A field written `{}` is declared with its shape left open.
//!
//! A declaration may limit the values it allows with JSON Schema's own keywords, each meaning what
//! it means there: `enum`, `minimum` and `maximum`, `minLength` and `maxLength`, `minItems`,
//! `maxItems` and `uniqueItems`. A limit speaks only of the type it is for, so a field that may be
//! null keeps its `minimum`; an `enum` names every value, null included.
//!
//! Which kind a holder is:
//! - an entity, participant or id parameter says so with `kind:`, or defaults to an entity whose
//!   kind is known;
//! - a `create_entity` step says so with `kind:`, and an entity it creates with a literal id is
//!   that kind wherever the id is named;
//! - `state` is the campaign's state entity and `combat` the combat state: both always exist, and
//!   declaring them adds the Ruleset's fields to them;
//! - an element of `combatants` or `party_members` is any entity, so its field is declared when
//!   one of the entity kinds declares it;
//! - a participant parameter read is the participant's record: the host's fields, and `data`, the
//!   sheet the record's participant schema describes.
//!
//! A declaration with `properties` and no `additionalProperties` is closed: it has the fields it
//! names and no others, where JSON Schema would leave it open. A map says so with
//! `additionalProperties`. The check and [`Declarations::validate`] read declarations the same way.
//!
//! A participant artifact in the record that declares its entity's state (`entity_state_schema`)
//! names the kind that describes the entity in full (`entity_kind`): without it, nothing ties what
//! creation writes to what the tools hold. The schema stays what creation and the player see, and must fit
//! within that kind at every depth, its limits as tight as the kind's or tighter; the record writes
//! only the fields the schema requires and the ones its starting calculations set.
//!
//! The engine declares the fields it keeps itself ([`ENGINE_COMBAT_FIELDS`],
//! [`ENGINE_ENTITY_FIELDS`]) and the host the participant record's ([`HOST_PARTICIPANT_FIELDS`]);
//! a kind that declares one again is a finding.
//!
//! A declared field nothing reads is no finding: the GM and the page read state too.

use super::data_ops::to_str;
use super::state_draft::{
    draft, Access, ArtifactKind, Declared, FieldType, Holding, ELEMENT, ENGINE_COMBAT_FIELDS,
    ENGINE_ENTITY_FIELDS, HOST_PARTICIPANT_FIELDS,
};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::content::schema::{SchemaError, TypeChecker, Validator};

/// The section that declares the kinds.
pub const STATE_KINDS: &str = "state_kinds";
/// The campaign's state entity's kind.
pub const STATE_KIND: &str = "state";
/// The combat state's kind.
pub const COMBAT_KIND: &str = "combat";

/// The runtime declares no kinds, though its tools hold state.
pub const KINDS_MISSING: &str = "state_kinds_missing";
/// A kind's declaration is outside the schema subset.
pub const KIND_SCHEMA_INVALID: &str = "state_kind_schema_invalid";
/// A parameter or a created entity names a kind that isn't declared.
pub const KIND_UNKNOWN: &str = "state_kind_unknown";
/// A participant artifact that declares its entity's state and names no kind for it.
pub const PARTICIPANT_KIND_MISSING: &str = "state_participant_kind_missing";
/// A holder whose fields a tool uses has no kind.
pub const HOLDER_KIND_MISSING: &str = "state_holder_kind_missing";
/// A kind declares a field the engine or the host keeps.
pub const ENGINE_FIELD_DECLARED: &str = "state_engine_field_declared";
/// A tool reads or writes a field its holder's kind doesn't declare.
pub const FIELD_UNDECLARED: &str = "state_field_undeclared";
/// A declared field that nothing writes.
pub const FIELD_NEVER_WRITTEN: &str = "state_field_never_written";
/// A value written with a type its field's declaration doesn't allow.
pub const FIELD_TYPE_UNDECLARED: &str = "state_field_type_undeclared";
/// A participant artifact's `entity_state_schema` allows a value the kind it names doesn't.
pub const SCHEMA_OUTSIDE_KIND: &str = "state_kind_schema_outside_kind";
/// A value [`Declarations::validate`] reads is outside a limit its declaration sets.
pub const VALUE_OUTSIDE_LIMITS: &str = "state_value_outside_limits";
/// A value [`Declarations::validate`] reads lacks a field its declaration requires. Values are
/// play's, so this is no rule of the check.
pub const VALUE_FIELD_MISSING: &str = "state_value_field_missing";

/// One finding: its rule, the runtime path it is about, and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateFinding {
    pub code: &'static str,
    pub path: String,
    pub message: String,
}

const TYPES: [&str; 7] = ["object", "array", "string", "integer", "number", "boolean", "null"];
const KEYWORDS: [&str; 5] = ["type", "properties", "items", "additionalProperties", "required"];

/// How a limit bounds the values of its type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Bound {
    /// The values it lists.
    Values,
    AtLeast,
    AtMost,
    /// `true` sets it.
    Flag,
}

/// A keyword that limits a declaration's values.
struct Limit {
    keyword: &'static str,
    /// The types whose values it speaks of; none for every type.
    types: &'static [&'static str],
    bound: Bound,
    /// Another keyword a record's schema may set the same bound with, or a tighter one.
    stricter: Option<&'static str>,
}

const NUMBERS: &[&str] = &["integer", "number"];

const fn limit(
    keyword: &'static str,
    types: &'static [&'static str],
    bound: Bound,
    stricter: Option<&'static str>,
) -> Limit {
    Limit { keyword, types, bound, stricter }
}

const LIMITS: [Limit; 8] = [
    limit("enum", &[], Bound::Values, None),
    limit("minimum", NUMBERS, Bound::AtLeast, Some("exclusiveMinimum")),
    limit("maximum", NUMBERS, Bound::AtMost, Some("exclusiveMaximum")),
    limit("minLength", &["string"], Bound::AtLeast, None),
    limit("maxLength", &["string"], Bound::AtMost, None),
    limit("minItems", &["array"], Bound::AtLeast, None),
    limit("maxItems", &["array"], Bound::AtMost, None),
    limit("uniqueItems", &["array"], Bound::Flag, None),
];

/// The limits that bound the same thing from both sides.
const PAIRS: [(&str, &str); 3] =
    [("minimum", "maximum"), ("minLength", "maxLength"), ("minItems", "maxItems")];

impl Limit {
    /// The declared limit as JSON, or what is wrong with it.
    fn value(&self, given: &Data) -> Result<Json, String> {
        let keyword = self.keyword;
        match (self.bound, given) {
            (Bound::Values, Data::List(values)) if !values.is_empty() => {
                let listed: Option<Vec<Json>> = values.iter().map(plain).collect();
                listed.map(Json::from).ok_or_else(|| format!("'{keyword}' lists plain values"))
            }
            (Bound::Values, _) => Err(format!("'{keyword}' lists the values allowed, at least one")),
            (Bound::Flag, Data::Bool(set)) => Ok(Json::from(*set)),
            (Bound::Flag, _) => Err(format!("'{keyword}' is true or false")),
            (_, Data::Int(_) | Data::Float(_)) if self.types == NUMBERS => {
                plain(given).ok_or_else(|| format!("'{keyword}' is a finite number"))
            }
            (_, Data::Int(count)) if *count >= 0 => Ok(Json::from(*count)),
            _ if self.types == NUMBERS => Err(format!("'{keyword}' is a number")),
            _ => Err(format!("'{keyword}' is a whole number, 0 or more")),
        }
    }

    /// Whether it speaks of a value `types` allows.
    fn applies(&self, types: &BTreeSet<String>) -> bool {
        types.is_empty() || self.types.is_empty() || self.types.iter().any(|name| types.contains(*name))
    }

    /// Whether `other`, the same limit in another declaration, allows no value `own` doesn't.
    fn holds(&self, own: &Json, other: &Json) -> bool {
        let bound = match self.bound {
            Bound::AtLeast => "minimum",
            Bound::AtMost => "maximum",
            Bound::Values | Bound::Flag => return own == other,
        };
        other.is_number() && holds_at(bound, own, other)
    }
}

/// A scalar as JSON; `None` for anything else.
fn plain(value: &Data) -> Option<Json> {
    match value {
        Data::None => Some(Json::Null),
        Data::Bool(value) => Some(Json::from(*value)),
        Data::Int(value) => Some(Json::from(*value)),
        Data::Float(value) if value.is_finite() => Some(Json::from(*value)),
        Data::Str(value) => Some(Json::from(value.as_str())),
        _ => None,
    }
}

/// Whether the number `value` is within `limit`, set as the keyword `bound`.
fn holds_at(bound: &str, limit: &Json, value: &Json) -> bool {
    limit_errors(&[(bound, limit.clone())].into_iter().collect(), value).is_empty()
}

/// What is wrong with `value` under `limits`, a schema of limits alone.
fn limit_errors(limits: &Json, value: &Json) -> Vec<String> {
    match Validator::new(limits, TypeChecker::Content) {
        Ok(schema) => schema.iter_errors(value).iter().map(SchemaError::message).collect(),
        Err(error) => vec![error.to_string()],
    }
}

/// What a declaration says of the fields it doesn't name.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum Others {
    /// Nothing: open when nothing else describes the shape, closed when `properties` does.
    #[default]
    Unsaid,
    /// `additionalProperties: true`: any other field, of any shape.
    Any,
    /// `additionalProperties: false`: no other field.
    None,
    /// `additionalProperties: {...}`: a map's values.
    Values(Box<Shape>),
}

/// A kind's or a field's declaration.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Shape {
    /// The type names it allows; none means any.
    pub types: BTreeSet<String>,
    pub properties: BTreeMap<String, Shape>,
    /// A list's elements.
    pub items: Option<Box<Shape>>,
    pub others: Others,
    pub required: BTreeSet<String>,
    /// Its limits, as a schema of those keywords alone; null when it has none.
    pub limits: Json,
}

/// Where a field path ends in a declaration.
enum Found<'a> {
    Declared(&'a Shape),
    /// Inside a part whose shape is left open.
    Open,
    Missing,
}

impl Shape {
    /// The declaration of the field at `field`; `None` when it has none, or its shape is left open.
    pub fn at(&self, field: &[String]) -> Option<&Self> {
        match self.find(field) {
            Found::Declared(shape) => Some(shape),
            Found::Open | Found::Missing => None,
        }
    }

    fn find(&self, field: &[String]) -> Found<'_> {
        let Some((first, rest)) = field.split_first() else { return Found::Declared(self) };
        let next = if first == ELEMENT {
            match (&self.items, &self.others) {
                (Some(items), _) => items,
                (None, Others::Values(values)) => values,
                // An element of an object with named fields may be any of them.
                (None, Others::Unsaid | Others::Any) => return Found::Open,
                (None, Others::None) if !self.properties.is_empty() => return Found::Open,
                (None, Others::None) => return Found::Missing,
            }
        } else if let Some(property) = self.properties.get(first) {
            property
        } else {
            match &self.others {
                Others::Values(values) => values,
                Others::Any => return Found::Open,
                Others::None => return Found::Missing,
                Others::Unsaid if !self.properties.is_empty() || self.items.is_some() => {
                    return Found::Missing
                }
                Others::Unsaid if self.scalar() => return Found::Missing,
                Others::Unsaid => return Found::Open,
            }
        };
        next.find(rest)
    }

    /// Whether it allows only types that have no fields.
    fn scalar(&self) -> bool {
        !self.types.is_empty() && !self.types.contains("object") && !self.types.contains("array")
    }

    /// Every value it allows, when its declaration lists them or leaves only null and the booleans.
    fn listed(&self) -> Option<Vec<Json>> {
        let few = !self.types.is_empty() && self.types.iter().all(|name| name == "null" || name == "boolean");
        let values = match self.limits["enum"].as_array() {
            Some(values) => values.clone(),
            None if few => vec![Json::Null, Json::from(false), Json::from(true)],
            None => return None,
        };
        let allows = |value: &Json| {
            let mut found = Vec::new();
            fits(self, value, "", &mut found);
            found.is_empty()
        };
        Some(values.into_iter().filter(allows).collect())
    }

    fn allows(&self, kind: FieldType) -> bool {
        self.types.is_empty()
            || self.types.contains(kind.name())
            || (kind == FieldType::Integer && self.types.contains("number"))
    }

    /// Every named field under it, with its path in the declaration.
    fn named(&self, field: Vec<String>, at: &str, out: &mut Vec<(Vec<String>, String)>) {
        for (name, property) in &self.properties {
            let mut inner = field.clone();
            inner.push(name.clone());
            let path = format!("{at}.properties.{name}");
            out.push((inner.clone(), path.clone()));
            property.named(inner, &path, out);
        }
        let mut element = field;
        element.push(ELEMENT.to_owned());
        if let Some(items) = &self.items {
            items.named(element.clone(), &format!("{at}.items"), out);
        }
        if let Others::Values(values) = &self.others {
            values.named(element, &format!("{at}.additionalProperties"), out);
        }
    }
}

/// A declaration from the runtime, with a finding for each part outside the subset.
fn invalid(found: &mut Vec<StateFinding>, path: &str, message: String) {
    found.push(StateFinding { code: KIND_SCHEMA_INVALID, path: path.to_owned(), message });
}

fn shape_of(value: &Data, at: &str, found: &mut Vec<StateFinding>) -> Shape {
    let Data::Dict(pairs) = value else {
        invalid(found, at, "A declaration is a mapping of JSON Schema keywords".into());
        return Shape::default();
    };
    let mut shape = Shape::default();
    let mut limits = Vec::new();
    for (key, item) in pairs {
        let key = to_str(key);
        let path = format!("{at}.{key}");
        if let Some(limit) = LIMITS.iter().find(|limit| limit.keyword == key) {
            match limit.value(item) {
                Ok(value) => limits.push((limit, value)),
                Err(message) => invalid(found, &path, message),
            }
            continue;
        }
        match key.as_str() {
            "type" => {
                let names: Vec<&Data> = match item {
                    Data::List(items) => items.iter().collect(),
                    other => vec![other],
                };
                for name in names {
                    match name {
                        Data::Str(name) if TYPES.contains(&name.as_str()) => {
                            shape.types.insert(name.clone());
                        }
                        Data::None => {
                            shape.types.insert("null".into());
                        }
                        other => invalid(
                            found,
                            &path,
                            format!("'{}' is not a type: use {}", to_str(other), TYPES.join(", ")),
                        ),
                    }
                }
            }
            "properties" => match item {
                Data::Dict(fields) => {
                    for (name, field) in fields {
                        let name = to_str(name);
                        let inner = shape_of(field, &format!("{path}.{name}"), found);
                        shape.properties.insert(name, inner);
                    }
                }
                _ => invalid(found, &path, "'properties' maps each field's name to its declaration".into()),
            },
            "items" => shape.items = Some(Box::new(shape_of(item, &path, found))),
            "additionalProperties" => {
                shape.others = match item {
                    Data::Bool(true) => Others::Any,
                    Data::Bool(false) => Others::None,
                    other => Others::Values(Box::new(shape_of(other, &path, found))),
                }
            }
            "required" => match item {
                Data::List(names) => shape.required.extend(names.iter().map(to_str)),
                _ => invalid(found, &path, "'required' lists field names".into()),
            },
            other => {
                found.push(StateFinding {
                    code: KIND_SCHEMA_INVALID,
                    path,
                    message: format!(
                        "'{other}' is not one of the keywords a declaration uses: {}",
                        KEYWORDS
                            .into_iter()
                            .chain(LIMITS.map(|limit| limit.keyword))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                });
            }
        }
    }
    for name in &shape.required {
        if !shape.properties.contains_key(name) {
            found.push(StateFinding {
                code: KIND_SCHEMA_INVALID,
                path: format!("{at}.required"),
                message: format!("Required field '{name}' is not among the declared properties"),
            });
        }
    }
    limited(&mut shape, limits, at, found);
    shape
}

/// Gives `shape` its limits, with a finding for each that can't mean what it says: one for a type
/// the declaration doesn't allow, a least above its most, or a listed value the rest refuses.
fn limited(shape: &mut Shape, limits: Vec<(&Limit, Json)>, at: &str, found: &mut Vec<StateFinding>) {
    if limits.is_empty() {
        return;
    }
    let listed = limits.iter().filter(|(limit, _)| limit.bound == Bound::Values);
    let values: Vec<Json> = listed.filter_map(|(_, values)| values.as_array().cloned()).flatten().collect();
    if shape.types.is_empty() {
        shape.types = values.iter().map(|value| type_of(value).to_owned()).collect();
    }
    for (limit, _) in limits.iter().filter(|(limit, _)| !limit.applies(&shape.types)) {
        let message = format!(
            "'{}' limits {}, and the declaration allows {}",
            limit.keyword,
            limit.types.join(" or "),
            types_text(&shape.types)
        );
        invalid(found, &format!("{at}.{}", limit.keyword), message);
    }
    shape.limits = limits.into_iter().map(|(limit, value)| (limit.keyword, value)).collect();
    for (least, most) in PAIRS {
        let (low, high) = (&shape.limits[least], &shape.limits[most]);
        if low.is_number() && high.is_number() && !holds_at("maximum", high, low) {
            invalid(found, &format!("{at}.{least}"), format!("'{least}' {low} is above '{most}' {high}"));
        }
    }
    for value in &values {
        let mut wrong = Vec::new();
        fits(shape, value, "", &mut wrong);
        if !wrong.is_empty() {
            let message = format!("'enum' lists {value}, which the rest of the declaration doesn't allow");
            invalid(found, &format!("{at}.enum"), message);
        }
    }
}

/// A declaration the record gives (a participant's sheet), read as far as the subset goes.
pub fn shape_of_json(value: &Json) -> Shape {
    let mut shape = Shape::default();
    match &value["type"] {
        Json::String(name) => {
            shape.types.insert(name.clone());
        }
        Json::Array(names) => shape.types.extend(names.iter().filter_map(Json::as_str).map(str::to_owned)),
        _ => {}
    }
    if let Some(fields) = value["properties"].as_object() {
        for (name, field) in fields {
            shape.properties.insert(name.clone(), shape_of_json(field));
        }
    }
    if value["items"].as_object().is_some() {
        shape.items = Some(Box::new(shape_of_json(&value["items"])));
    }
    shape.others = match &value["additionalProperties"] {
        Json::Bool(true) => Others::Any,
        Json::Bool(false) => Others::None,
        values if values.as_object().is_some() => Others::Values(Box::new(shape_of_json(values))),
        _ => Others::Unsaid,
    };
    shape.required = value["required"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .map(str::to_owned)
        .collect();
    let keywords = LIMITS.iter().flat_map(|limit| [Some(limit.keyword), limit.stricter]).flatten();
    let mut limits: Vec<(&str, Json)> =
        keywords.filter_map(|keyword| Some((keyword, value.get(keyword)?.clone()))).collect();
    if let Some(only) = value.get("const") {
        limits.push(("enum", Json::from(vec![only.clone()])));
    }
    if !limits.is_empty() {
        shape.limits = limits.into_iter().collect();
    }
    shape
}

/// The kinds `ruleset` declares, with the findings their declarations make. `None` when the
/// runtime has no `state_kinds` section.
pub fn declared_kinds(ruleset: &Data) -> Option<(BTreeMap<String, Shape>, Vec<StateFinding>)> {
    let section = ruleset.get_str(STATE_KINDS)?;
    let mut found = Vec::new();
    let mut kinds = BTreeMap::new();
    match section {
        Data::Dict(pairs) => {
            for (name, value) in pairs {
                let name = to_str(name);
                let at = format!("$.{STATE_KINDS}.{name}");
                if !is_kind_name(&name) {
                    found.push(StateFinding {
                        code: KIND_SCHEMA_INVALID,
                        path: at.clone(),
                        message: format!("Kind name '{name}' is not a lowercase name"),
                    });
                }
                kinds.insert(name, shape_of(value, &at, &mut found));
            }
        }
        _ => found.push(StateFinding {
            code: KIND_SCHEMA_INVALID,
            path: format!("$.{STATE_KINDS}"),
            message: "'state_kinds' maps each kind's name to its declaration".into(),
        }),
    }
    Some((kinds, found))
}

fn is_kind_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// Every kind a parameter declares, with where: pooled declarations and tools' own parameters.
fn parameter_kinds(raw: &Data) -> Vec<(String, String)> {
    let mut kinds = Vec::new();
    if let Some(Data::Dict(pool)) = raw.get_str("parameter_declarations") {
        for (id, declaration) in pool {
            if let Some(Data::Str(kind)) = declaration.get_str("kind") {
                kinds.push((kind.clone(), format!("$.parameter_declarations.{}.kind", to_str(id))));
            }
        }
    }
    if let Some(Data::Dict(tools)) = raw.get_str("tools") {
        for (name, tool) in tools {
            let Some(Data::List(parameters)) = tool.get_str("parameters") else { continue };
            for (index, parameter) in parameters.iter().enumerate() {
                if let Some(Data::Str(kind)) = parameter.get_str("kind") {
                    kinds.push((kind.clone(), format!("$.tools.{}.parameters[{index}].kind", to_str(name))));
                }
            }
        }
    }
    kinds
}

/// What an access's holder is declared as.
enum Target<'a> {
    Kind(&'a str),
    AnyEntity,
    Record,
    /// No kind: the finding's path and what to name the holder by.
    NoKind(String, String),
    /// A kind that isn't declared, found where it is named.
    Unknown,
}

/// The fields the engine or the host keeps on a kind.
fn kept(kind: &str) -> &'static [&'static str] {
    if kind == COMBAT_KIND {
        ENGINE_COMBAT_FIELDS
    } else {
        ENGINE_ENTITY_FIELDS
    }
}

/// Every finding about `raw`'s state declarations against its tools. `resolved` is the runtime
/// with its parameter declarations resolved; `declared` is what the record declares.
pub fn check(raw: &Data, resolved: &Data, declared: &Declared) -> Vec<StateFinding> {
    check_with_writes(raw, resolved, declared).0
}

/// [`check`]'s findings, and every write to a declared kind's field: the kind, and the access.
pub fn check_with_writes(
    raw: &Data,
    resolved: &Data,
    declared: &Declared,
) -> (Vec<StateFinding>, Vec<(String, Access)>) {
    let drafted = draft(resolved, declared);
    let Some((mut kinds, mut found)) = declared_kinds(raw) else {
        let holds_state = drafted.accesses.iter().any(|access| {
            let top = access.field.first().map(String::as_str).unwrap_or_default();
            !matches!(access.holding, Holding::ParticipantRecord)
                && !ENGINE_ENTITY_FIELDS.contains(&top)
                && !ENGINE_COMBAT_FIELDS.contains(&top)
        });
        let mut found = Vec::new();
        if holds_state {
            found.push(StateFinding {
                code: KINDS_MISSING,
                path: format!("$.{STATE_KINDS}"),
                message: "The tools hold state, and the runtime declares no state_kinds".into(),
            });
        }
        found.extend(declared.artifacts.iter().map(unknown_entity_kind));
        return (found, Vec::new());
    };
    for (name, shape) in &kinds {
        for field in shape.properties.keys() {
            let owner = if name == COMBAT_KIND { "engine" } else { "engine for every entity" };
            if kept(name).contains(&field.as_str()) {
                found.push(StateFinding {
                    code: ENGINE_FIELD_DECLARED,
                    path: format!("$.{STATE_KINDS}.{name}.properties.{field}"),
                    message: format!("'{field}' is declared by the {owner}; leave it out of kind '{name}'"),
                });
            }
        }
    }
    for reserved in [STATE_KIND, COMBAT_KIND] {
        kinds
            .entry(reserved.to_owned())
            .or_insert_with(|| Shape { others: Others::None, ..Shape::default() });
    }
    let unknown = |kind: &str| !kinds.contains_key(kind);
    let named = parameter_kinds(raw)
        .into_iter()
        .chain(drafted.created.iter().map(|(_, kind, path)| (kind.clone(), path.clone())));
    for (kind, path) in named {
        if unknown(&kind) {
            found.push(StateFinding {
                code: KIND_UNKNOWN,
                path,
                message: format!("Kind '{kind}' is not declared in state_kinds"),
            });
        }
    }
    for (at, participant_kind) in &declared.kindless_artifacts {
        found.push(StateFinding {
            code: PARTICIPANT_KIND_MISSING,
            path: format!("{at}.entity_kind"),
            message: format!(
                "Participant kind '{participant_kind}' declares its entity's state and names no kind in \
                 state_kinds, so nothing checks one against the other"
            ),
        });
    }
    for artifact in &declared.artifacts {
        let Some(kind) = kinds.get(&artifact.entity_kind) else {
            found.push(unknown_entity_kind(artifact));
            continue;
        };
        if let Some(schema) = &artifact.entity_state_schema {
            let at = format!("{}.entity_state_schema", artifact.at);
            let kept = kept(&artifact.entity_kind);
            within(
                &shape_of_json(schema),
                kind,
                &at,
                &mut Vec::new(),
                &artifact.calculated,
                kept,
                &mut found,
            );
        }
    }
    let by_id: BTreeMap<&str, &str> =
        drafted.created.iter().filter_map(|(id, kind, _)| Some((id.as_deref()?, kind.as_str()))).collect();
    let entity_kind = |id: &str| -> Option<&str> {
        if id == STATE_KIND {
            Some(STATE_KIND)
        } else {
            by_id.get(id).copied()
        }
    };
    let target = |access: &Access| -> Target<'_> {
        let known = |kind: &str| {
            if unknown(kind) {
                Target::Unknown
            } else {
                Target::Kind(kinds.get_key_value(kind).map(|(name, _)| name.as_str()).unwrap_or_default())
            }
        };
        match &access.holding {
            Holding::Parameter { kind: Some(kind), .. } => known(kind),
            Holding::Parameter { name, index, kind: None, default } => {
                match default.as_deref().and_then(entity_kind) {
                    Some(kind) => known(kind),
                    None => Target::NoKind(
                        format!("$.tools.{}.parameters[{index}]", access.tool),
                        format!("parameter '{name}'"),
                    ),
                }
            }
            Holding::Entity(id) => match entity_kind(id) {
                Some(kind) => known(kind),
                None => Target::NoKind(access.path.clone(), format!("entity '{id}'")),
            },
            Holding::Created { kind: Some(kind) } => known(kind),
            Holding::Created { kind: None } => {
                Target::NoKind(access.path.clone(), "the created entity".into())
            }
            Holding::Combat => Target::Kind(COMBAT_KIND),
            Holding::AnyEntity => Target::AnyEntity,
            Holding::ParticipantRecord => Target::Record,
        }
    };
    let participant_data = declared.participant_data.as_ref().map(shape_of_json);
    let entity_kinds: Vec<&Shape> =
        kinds.iter().filter(|(name, _)| name.as_str() != COMBAT_KIND).map(|(_, shape)| shape).collect();
    let mut no_kind = BTreeSet::new();
    let mut reported = BTreeSet::new();
    let mut writes: BTreeMap<&str, Vec<&Access>> = BTreeMap::new();
    for access in &drafted.accesses {
        let field = access.field.join(".");
        let top = access.field.first().map(String::as_str).unwrap_or_default();
        let (owner, found_at) = match target(access) {
            Target::Unknown => continue,
            Target::NoKind(path, holder) => {
                if no_kind.insert(path.clone()) {
                    found.push(StateFinding {
                        code: HOLDER_KIND_MISSING,
                        path,
                        message: format!("{holder} holds state but has no kind: give it 'kind:'"),
                    });
                }
                continue;
            }
            Target::Record => {
                if top == "data" {
                    match &participant_data {
                        Some(sheet) => {
                            ("the participant's sheet".to_owned(), vec![sheet.find(&access.field[1..])])
                        }
                        None => continue,
                    }
                } else if HOST_PARTICIPANT_FIELDS.contains(&top) {
                    continue;
                } else {
                    ("the participant's record".to_owned(), vec![Found::Missing])
                }
            }
            Target::AnyEntity => {
                if ENGINE_ENTITY_FIELDS.contains(&top) {
                    continue;
                }
                (
                    "any entity kind".to_owned(),
                    entity_kinds.iter().map(|shape| shape.find(&access.field)).collect(),
                )
            }
            Target::Kind(kind) => {
                if access.write.is_some() {
                    writes.entry(kind).or_default().push(access);
                }
                if kept(kind).contains(&top) {
                    continue;
                }
                (format!("kind '{kind}'"), vec![kinds[kind].find(&access.field)])
            }
        };
        if found_at.iter().all(|place| matches!(place, Found::Missing)) {
            if reported.insert((access.path.clone(), field.clone())) {
                let verb = if access.write.is_some() { "writes" } else { "reads" };
                found.push(StateFinding {
                    code: FIELD_UNDECLARED,
                    path: access.path.clone(),
                    message: format!("The tool {verb} '{field}', which {owner} doesn't declare"),
                });
            }
            continue;
        }
        if let (Some(written), [Found::Declared(shape)]) = (&access.write, found_at.as_slice()) {
            let refused = written.iter().find(|written| !shape.allows(**written));
            if let Some(written) =
                refused.filter(|_| reported.insert((access.path.clone(), format!("{field} type"))))
            {
                found.push(StateFinding {
                    code: FIELD_TYPE_UNDECLARED,
                    path: access.path.clone(),
                    message: format!(
                        "The tool writes {} to '{field}', declared as {}",
                        written.name(),
                        shape.types.iter().cloned().collect::<Vec<_>>().join(" or ")
                    ),
                });
            }
        }
    }
    // A resource's field is the engine's to write: spending, refilling and refreshing it.
    let mut engine_written = super::resources::engine_written(raw);
    engine_written.extend(super::character_features::engine_written(raw));
    for (name, shape) in &kinds {
        let mut fields = Vec::new();
        shape.named(Vec::new(), &format!("$.{STATE_KINDS}.{name}"), &mut fields);
        let outside: BTreeSet<&str> = kept(name)
            .iter()
            .copied()
            .chain(match name.as_str() {
                STATE_KIND => declared.state.iter().map(String::as_str).collect::<Vec<_>>(),
                COMBAT_KIND => Vec::new(),
                // Without a named kind, any entity kind may be the participants'.
                _ if declared.artifacts.is_empty() => {
                    declared.participant.iter().map(String::as_str).collect()
                }
                _ => declared
                    .artifacts
                    .iter()
                    .filter(|artifact| artifact.entity_kind == *name)
                    .flat_map(|artifact| artifact.written.iter().map(String::as_str))
                    .collect(),
            })
            .collect();
        let written = writes.get(name.as_str()).map(Vec::as_slice).unwrap_or_default();
        for (field, path) in fields {
            if outside.contains(field[0].as_str())
                || written.iter().any(|access| writes_to(access, &field))
                || engine_written.iter().any(|(kind, path)| kind == name && field.starts_with(path))
            {
                continue;
            }
            found.push(StateFinding {
                code: FIELD_NEVER_WRITTEN,
                path,
                message: format!(
                    "Kind '{name}' declares '{}', which no tool, engine step or record writes",
                    field.join(".")
                ),
            });
        }
    }
    let writes = writes
        .into_iter()
        .flat_map(|(kind, accesses)| {
            accesses.into_iter().map(move |access| (kind.to_owned(), access.clone()))
        })
        .collect();
    (found, writes)
}

fn unknown_entity_kind(artifact: &ArtifactKind) -> StateFinding {
    StateFinding {
        code: KIND_UNKNOWN,
        path: format!("{}.entity_kind", artifact.at),
        message: format!(
            "Participant kind '{}' names entity kind '{}', which is not declared in state_kinds",
            artifact.participant_kind, artifact.entity_kind
        ),
    }
}

/// Whether a declaration allows fields it doesn't name, of any shape.
fn open(shape: &Shape) -> bool {
    match shape.others {
        Others::Any => true,
        Others::Unsaid => shape.properties.is_empty() && shape.items.is_none() && !shape.scalar(),
        Others::None | Others::Values(_) => false,
    }
}

fn types_text(types: &BTreeSet<String>) -> String {
    if types.is_empty() {
        "any type".into()
    } else {
        types.iter().cloned().collect::<Vec<_>>().join(" or ")
    }
}

/// Finds where `schema` (found at `at`) allows a value `kind` doesn't, at every depth: a type, a
/// value outside the kind's limits, a field, elements or other fields the kind doesn't allow, or a
/// field the kind requires that the schema leaves out and no starting calculation sets. `field` is
/// where the two are, from the entity; `kept`, the engine's fields at the top, which the kind
/// leaves out.
fn within(
    schema: &Shape,
    kind: &Shape,
    at: &str,
    field: &mut Vec<String>,
    calculated: &BTreeSet<String>,
    kept: &[&str],
    found: &mut Vec<StateFinding>,
) {
    let mut outside = |path: String, message: String| {
        found.push(StateFinding { code: SCHEMA_OUTSIDE_KIND, path, message });
    };
    let named = if field.is_empty() { "the entity".to_owned() } else { format!("'{}'", field.join(".")) };
    let allowed =
        |name: &String| kind.types.contains(name) || (name == "integer" && kind.types.contains("number"));
    let enumerated = !schema.limits["enum"].is_null();
    let types_fit = kind.types.is_empty() || (!schema.types.is_empty() && schema.types.iter().all(allowed));
    if !enumerated && !types_fit {
        outside(
            format!("{at}.type"),
            format!(
                "The schema lets {named} be {}, and the kind allows {}",
                types_text(&schema.types),
                types_text(&kind.types)
            ),
        );
    }
    if let Some(values) = schema.listed() {
        let refused = values.iter().filter(|value| {
            let mut wrong = Vec::new();
            if types_fit || enumerated {
                fits(kind, value, "", &mut wrong);
            }
            !wrong.is_empty()
        });
        let refused: Vec<String> = refused.map(Json::to_string).collect();
        if !refused.is_empty() {
            outside(
                if enumerated { format!("{at}.enum") } else { at.to_owned() },
                format!("The schema lets {named} be {}, and the kind doesn't", refused.join(" or ")),
            );
        }
        if enumerated {
            return;
        }
    } else {
        for limit in LIMITS.iter().filter(|limit| limit.applies(&schema.types)) {
            let own = &kind.limits[limit.keyword];
            // A list or a text is never shorter than nothing.
            let least = (limit.bound == Bound::AtLeast && limit.types != NUMBERS).then(|| Json::from(0));
            let set = [Some(limit.keyword), limit.stricter].into_iter().flatten();
            let mut given = set.map(|keyword| &schema.limits[keyword]).chain(&least);
            if own.is_null() || *own == false || given.any(|other| limit.holds(own, other)) {
                continue;
            }
            outside(
                format!("{at}.{}", limit.keyword),
                format!("The kind limits {named} to '{}' {own}, and the schema allows more", limit.keyword),
            );
        }
    }
    let mut inner = Vec::new();
    for (name, declaration) in &schema.properties {
        if field.is_empty() && kept.contains(&name.as_str()) {
            continue;
        }
        let path = format!("{at}.properties.{name}");
        match kind.find(std::slice::from_ref(name)) {
            Found::Declared(shape) => inner.push((name.clone(), declaration, shape, path)),
            Found::Open => {}
            Found::Missing => {
                let mut whole = field.clone();
                whole.push(name.clone());
                outside(path, format!("The schema declares '{}', and the kind doesn't", whole.join(".")));
            }
        }
    }
    let element = [ELEMENT.to_owned()];
    if let Some(items) = &schema.items {
        match kind.find(&element) {
            Found::Declared(shape) => inner.push((ELEMENT.to_owned(), items, shape, format!("{at}.items"))),
            Found::Open => {}
            Found::Missing => outside(
                format!("{at}.items"),
                format!("The schema lets {named} hold elements, and the kind doesn't"),
            ),
        }
    }
    match (&schema.others, &kind.others) {
        (Others::None, _) => {}
        (Others::Unsaid, _) if !open(schema) => {}
        (Others::Values(values), Others::Values(shape)) => {
            inner.push((ELEMENT.to_owned(), values, shape, format!("{at}.additionalProperties")))
        }
        (Others::Values(_), _) if open(kind) => {}
        (Others::Values(_), _) => outside(
            format!("{at}.additionalProperties"),
            format!("The schema lets {named} hold other fields, and the kind doesn't"),
        ),
        (_, _) if open(kind) => {}
        (_, _) => outside(at.to_owned(), format!("The schema leaves {named} open, and the kind doesn't")),
    }
    for name in &kind.required {
        let mut whole = field.clone();
        whole.push(name.clone());
        let whole = whole.join(".");
        if !schema.required.contains(name) && !calculated.contains(&whole) {
            outside(
                format!("{at}.required"),
                format!("The kind requires '{whole}', which the schema doesn't require and no starting calculation sets"),
            );
        }
    }
    for (name, declaration, shape, path) in inner {
        field.push(name);
        within(declaration, shape, &path, field, calculated, &[], found);
        field.pop();
    }
}

/// The JSON Schema type name of `value`.
fn type_of(value: &Json) -> &'static str {
    if value.is_null() {
        "null"
    } else if value.is_boolean() {
        "boolean"
    } else if value.is_i64() || value.is_u64() {
        "integer"
    } else if value.is_number() {
        "number"
    } else if value.is_string() {
        "string"
    } else if value.is_array() {
        "array"
    } else {
        "object"
    }
}

/// Finds where `value`, found at `at`, doesn't fit `shape`.
fn fits(shape: &Shape, value: &Json, at: &str, found: &mut Vec<StateFinding>) {
    let name = type_of(value);
    let allowed = shape.types.is_empty()
        || shape.types.contains(name)
        || (name == "integer" && shape.types.contains("number"));
    if !allowed {
        found.push(StateFinding {
            code: FIELD_TYPE_UNDECLARED,
            path: at.to_owned(),
            message: format!("'{at}' is {name}, declared as {}", types_text(&shape.types)),
        });
        return;
    }
    if !shape.limits.is_null() {
        found.extend(limit_errors(&shape.limits, value).into_iter().map(|error| StateFinding {
            code: VALUE_OUTSIDE_LIMITS,
            path: at.to_owned(),
            message: format!("'{at}': {error}"),
        }));
    }
    let inside = |part: &str| if at.is_empty() { part.to_owned() } else { format!("{at}.{part}") };
    if let Some(fields) = value.as_object() {
        for (key, item) in fields {
            let declaration = match (shape.properties.get(key), &shape.others) {
                (Some(declaration), _) => declaration,
                (None, Others::Values(declaration)) => &**declaration,
                (None, _) if open(shape) => continue,
                (None, _) => {
                    found.push(StateFinding {
                        code: FIELD_UNDECLARED,
                        path: inside(key),
                        message: format!("'{}' is not declared", inside(key)),
                    });
                    continue;
                }
            };
            fits(declaration, item, &inside(key), found);
        }
        for required in shape.required.iter().filter(|name| !fields.contains_key(*name)) {
            found.push(StateFinding {
                code: VALUE_FIELD_MISSING,
                path: inside(required),
                message: format!("'{}' is required and missing", inside(required)),
            });
        }
    } else if let (Some(items), Some(declaration)) = (value.as_array(), &shape.items) {
        for (index, item) in items.iter().enumerate() {
            fits(declaration, item, &format!("{at}[{index}]"), found);
        }
    }
}

/// What a root name of a text checked outside the tools reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Root {
    /// An entity of this kind (`state` and `combat` included).
    Kind(String),
    /// A participant's record: the host's fields and the sheet.
    ParticipantRecord,
    /// A value with these fields and no others.
    Of(Vec<String>),
    /// A value whose fields this check doesn't declare (`definitions`, a bound value).
    Unchecked,
}

/// A runtime's declared kinds, read once, for texts outside the tools whose scope the caller
/// fixes (a control's `granted_when`, its choices).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declarations {
    pub kinds: BTreeMap<String, Shape>,
    pub participant_data: Option<Shape>,
    /// Each participant kind whose artifact names its entity's kind, with that kind.
    pub entity_kinds: BTreeMap<String, String>,
}

impl Declarations {
    /// `None` when the runtime has no `state_kinds`; its declarations' own findings are
    /// [`check`]'s.
    pub fn read(raw: &Data, declared: &Declared) -> Option<Self> {
        let (mut kinds, _) = declared_kinds(raw)?;
        for reserved in [STATE_KIND, COMBAT_KIND] {
            kinds
                .entry(reserved.to_owned())
                .or_insert_with(|| Shape { others: Others::None, ..Shape::default() });
        }
        let entity_kinds = declared
            .artifacts
            .iter()
            .map(|artifact| (artifact.participant_kind.clone(), artifact.entity_kind.clone()))
            .collect();
        Some(Self {
            kinds,
            participant_data: declared.participant_data.as_ref().map(shape_of_json),
            entity_kinds,
        })
    }

    /// The kind describing the entity of a participant of `participant_kind`, when its artifact
    /// names one.
    pub fn kind_of(&self, participant_kind: &str) -> Option<&str> {
        self.entity_kinds.get(participant_kind).map(String::as_str)
    }

    /// Where `value`, held at `field` of an entity of `kind`, doesn't fit the kind's declaration:
    /// a field the kind doesn't declare, a type it doesn't allow, a value outside its limits, or a
    /// required field missing. A declaration is read as the check reads it (`properties` without
    /// `additionalProperties` is closed); a field the engine keeps, or one inside an open part, is
    /// not checked. Paths are the field's, dotted, with `[i]` for a list's elements.
    pub fn validate(&self, kind: &str, field: &[String], value: &Json) -> Vec<StateFinding> {
        let mut found = Vec::new();
        let at = field.join(".");
        let Some(shape) = self.kinds.get(kind) else {
            found.push(StateFinding {
                code: KIND_UNKNOWN,
                path: at,
                message: format!("Kind '{kind}' is not declared in state_kinds"),
            });
            return found;
        };
        if field.first().is_some_and(|top| kept(kind).contains(&top.as_str())) {
            return found;
        }
        match shape.find(field) {
            Found::Declared(declaration) => fits(declaration, value, &at, &mut found),
            Found::Open => {}
            Found::Missing => found.push(StateFinding {
                code: FIELD_UNDECLARED,
                path: at.clone(),
                message: format!("Kind '{kind}' doesn't declare '{at}'"),
            }),
        }
        found
    }

    /// The declaration of `field` in `kind`, when the kind declares it by name or by element.
    pub fn field(&self, kind: &str, field: &[String]) -> Option<&Shape> {
        match self.kinds.get(kind)?.find(field) {
            Found::Declared(shape) => Some(shape),
            Found::Open | Found::Missing => None,
        }
    }

    /// The declaration of the field a name of `root` reads, when one describes it.
    pub fn shape_at(&self, root: &Root, field: &[String]) -> Option<&Shape> {
        match root {
            Root::Unchecked | Root::Of(_) => None,
            Root::Kind(kind) => self.kinds.get(kind)?.at(field),
            Root::ParticipantRecord => match field.split_first()? {
                (top, rest) if top == "data" => self.participant_data.as_ref()?.at(rest),
                _ => None,
            },
        }
    }

    /// The fields `text` reads through a root in `scope` that the root's kind doesn't declare,
    /// found at `path`, and the roots it reads that `scope` doesn't name (in order, once each).
    pub fn reads(
        &self,
        text: &str,
        path: &str,
        scope: &BTreeMap<&str, Root>,
    ) -> (Vec<StateFinding>, Vec<String>) {
        let mut found = Vec::new();
        let mut outside = Vec::new();
        let Ok(node) = crate::expr::parser::parse_expression(text) else { return (found, outside) };
        let mut paths = Vec::new();
        super::state_draft::field_paths(&node, &mut paths);
        for (root, field) in paths {
            let top = field.first().map(String::as_str).unwrap_or_default();
            let place = match scope.get(root.as_str()) {
                None => {
                    if !outside.contains(&root) {
                        outside.push(root);
                    }
                    continue;
                }
                Some(Root::Unchecked) => continue,
                Some(Root::Of(fields)) => {
                    if field.is_empty() || fields.iter().any(|known| known == top) {
                        continue;
                    }
                    (format!("'{root}', which has {},", fields.join(", ")), Found::Missing)
                }
                Some(Root::Kind(kind)) => {
                    if field.is_empty() || kept(kind).contains(&top) {
                        continue;
                    }
                    match self.kinds.get(kind) {
                        Some(shape) => (format!("kind '{kind}'"), shape.find(&field)),
                        None => (format!("kind '{kind}'"), Found::Missing),
                    }
                }
                Some(Root::ParticipantRecord) => match (top, &self.participant_data) {
                    ("data", Some(sheet)) => ("the participant's sheet".to_owned(), sheet.find(&field[1..])),
                    (_, _) if field.is_empty() || HOST_PARTICIPANT_FIELDS.contains(&top) => continue,
                    _ => ("the participant's record".to_owned(), Found::Missing),
                },
            };
            if let (owner, Found::Missing) = place {
                let field = field.join(".");
                found.push(StateFinding {
                    code: FIELD_UNDECLARED,
                    path: path.to_owned(),
                    message: format!("'{root}.{field}' is read, and {owner} doesn't declare '{field}'"),
                });
            }
        }
        (found, outside)
    }
}

/// Whether a write gives `field` a value: it writes the field, a field inside it, or an object or
/// list the field is in (or a value whose type it can't tell).
pub fn writes_to(access: &Access, field: &[String]) -> bool {
    let written = &access.field;
    if written.len() >= field.len() {
        return written[..field.len()] == *field;
    }
    field[..written.len()] == **written
        && access.write.as_ref().is_some_and(|kinds| {
            kinds.is_empty() || kinds.iter().any(|kind| matches!(kind, FieldType::Object | FieldType::List))
        })
}

/// The runtime with its state declarations taken out: no `state_kinds`, and no `kind` on a
/// parameter (a tool's own or a pooled declaration) or a `create_entity` step. Play reads neither,
/// so a runtime and this one play alike.
pub fn without_state_declarations(raw: &Data) -> Data {
    fn drop_kind(item: &mut Data) {
        if let Data::Dict(pairs) = item {
            pairs.retain(|(key, _)| key.as_str() != Some("kind"));
        }
    }
    fn steps(value: &mut Data) {
        match value {
            Data::Dict(pairs) => {
                for (key, item) in pairs.iter_mut() {
                    if key.as_str() == Some("create_entity") {
                        drop_kind(item);
                    }
                    steps(item);
                }
            }
            Data::List(items) | Data::Tuple(items) => items.iter_mut().for_each(steps),
            _ => {}
        }
    }
    let mut runtime = raw.clone();
    let Data::Dict(sections) = &mut runtime else { return runtime };
    sections.retain(|(key, _)| key.as_str() != Some(STATE_KINDS));
    for (key, section) in sections.iter_mut() {
        match (key.as_str(), section) {
            (Some("tools"), Data::Dict(tools)) => {
                for (_, tool) in tools.iter_mut() {
                    let Data::Dict(parts) = tool else { continue };
                    for (part, value) in parts.iter_mut() {
                        match (part.as_str(), value) {
                            (Some("parameters"), Data::List(parameters)) => {
                                parameters.iter_mut().for_each(drop_kind)
                            }
                            (_, value) => steps(value),
                        }
                    }
                }
            }
            (Some("parameter_declarations"), Data::Dict(pool)) => {
                pool.iter_mut().for_each(|(_, declaration)| drop_kind(declaration))
            }
            (_, section) => steps(section),
        }
    }
    runtime
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    fn findings(yaml: &str, declared: &Declared) -> Vec<(&'static str, String)> {
        let ruleset = data(yaml);
        let mut found: Vec<(&'static str, String)> =
            check(&ruleset, &ruleset, declared).into_iter().map(|found| (found.code, found.path)).collect();
        found.sort();
        found
    }

    const TOOLS: &str = "tools:\n  shine:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    effects:\n    - set: {field: lamp.glow, value: '3'}\n    - set: {field: lamp.wick.length, value: '2'}\n    - require: {condition: lamp.glow > 0 and lamp.wick.length > 0}\n";

    #[test]
    fn a_runtime_whose_tools_hold_state_declares_its_kinds() {
        assert_eq!(findings(TOOLS, &Declared::default()), [(KINDS_MISSING, "$.state_kinds".to_owned())]);
    }

    #[test]
    fn declared_fields_written_and_read_make_no_finding() {
        let yaml = format!(
            "{TOOLS}state_kinds:\n  lantern:\n    type: object\n    properties:\n      glow: {{type: integer}}\n      wick:\n        type: object\n        properties:\n          length: {{type: number}}\n"
        );
        assert_eq!(findings(&yaml, &Declared::default()), []);
    }

    #[test]
    fn a_field_the_kind_does_not_declare_is_a_finding_where_it_is_used() {
        let yaml =
            format!("{TOOLS}state_kinds:\n  lantern:\n    properties:\n      glow: {{type: integer}}\n");
        assert_eq!(
            findings(&yaml, &Declared::default()),
            [
                (FIELD_UNDECLARED, "$.tools.shine.effects[1].set.field".to_owned()),
                (FIELD_UNDECLARED, "$.tools.shine.effects[2].require.condition".to_owned()),
            ]
        );
    }

    #[test]
    fn a_declared_field_nothing_writes_is_a_finding_and_one_nothing_reads_is_not() {
        let yaml = format!(
            "{TOOLS}    - set: {{field: lamp.colour, value: \"'red'\"}}\nstate_kinds:\n  lantern:\n    properties:\n      glow: {{type: integer}}\n      colour: {{type: string}}\n      wick: {{}}\n      soot: {{type: integer}}\n      badge: {{}}\n"
        );
        let declared = Declared { participant: BTreeSet::from(["badge".to_owned()]), ..Declared::default() };
        assert_eq!(
            findings(&yaml, &declared),
            [(FIELD_NEVER_WRITTEN, "$.state_kinds.lantern.properties.soot".to_owned())]
        );
    }

    #[test]
    fn a_resource_field_is_written_by_the_engine() {
        let kinds = "state_kinds:\n  lantern:\n    properties:\n      glow: {type: integer}\n      wick: {}\n      oil: {type: integer}\n      charms: {additionalProperties: {type: integer}}\n";
        let undeclared = format!("{TOOLS}{kinds}");
        assert_eq!(
            findings(&undeclared, &Declared::default()),
            [
                (FIELD_NEVER_WRITTEN, "$.state_kinds.lantern.properties.charms".to_owned()),
                (FIELD_NEVER_WRITTEN, "$.state_kinds.lantern.properties.oil".to_owned()),
            ]
        );
        let declared = format!(
            "{undeclared}resources:\n  oil: {{label: Oil, kind: lantern, field: oil}}\n  charm: {{label: Charm, kind: lantern, field: charms, keyed: true}}\n"
        );
        assert_eq!(findings(&declared, &Declared::default()), []);
        let (_, writes) = check_with_writes(&data(&declared), &data(&declared), &Declared::default());
        let written: Vec<(&str, String)> =
            writes.iter().map(|(kind, access)| (kind.as_str(), access.field.join("."))).collect();
        assert_eq!(written, [("lantern", "glow".to_owned()), ("lantern", "wick.length".to_owned())]);
    }

    #[test]
    fn a_value_of_a_type_the_declaration_does_not_allow_is_a_finding() {
        let yaml = format!(
            "{TOOLS}    - set: {{field: lamp.glow, value: \"'bright'\"}}\n    - set: {{field: lamp.glow, value: null}}\nstate_kinds:\n  lantern:\n    properties:\n      glow: {{type: number}}\n      wick: {{type: [object, 'null']}}\n"
        );
        assert_eq!(
            findings(&yaml, &Declared::default()),
            [
                (FIELD_TYPE_UNDECLARED, "$.tools.shine.effects[3].set.field".to_owned()),
                (FIELD_TYPE_UNDECLARED, "$.tools.shine.effects[4].set.field".to_owned()),
            ]
        );
    }

    #[test]
    fn lists_and_maps_are_told_apart() {
        let tools = "tools:\n  t:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    effects:\n    - set: {field: 'lamp.charms.{_name}.weight', value: '1'}\n    - list_push: {list: lamp.sparks, value: '1'}\n    - require: {condition: 'lamp.sparks[0].heat > 0 and lamp.charms[_name].weight > 0'}\n";
        let declared_as = |sparks: &str| {
            format!(
                "{tools}state_kinds:\n  lantern:\n    properties:\n      charms:\n        additionalProperties:\n          properties:\n            weight: {{type: integer}}\n      sparks: {sparks}\n"
            )
        };
        assert_eq!(
            findings(&declared_as("{type: array, items: {properties: {heat: {}}}}"), &Declared::default()),
            []
        );
        assert_eq!(
            findings(&declared_as("{type: array, items: {type: integer}}"), &Declared::default()),
            [(FIELD_UNDECLARED, "$.tools.t.effects[2].require.condition".to_owned())]
        );
    }

    #[test]
    fn engine_fields_are_the_engines_and_declaring_one_is_a_finding() {
        let yaml = "tools:\n  t:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    effects:\n    - set: {field: lamp.hp, value: '1'}\n    - set: {field: combat.round, value: '1'}\n    - set: {field: combat.calm, value: 'true'}\nstate_kinds:\n  lantern:\n    properties:\n      hp: {type: integer}\n  combat:\n    properties:\n      calm: {type: boolean}\n";
        assert_eq!(
            findings(yaml, &Declared::default()),
            [(ENGINE_FIELD_DECLARED, "$.state_kinds.lantern.properties.hp".to_owned())]
        );
    }

    #[test]
    fn every_holder_has_a_kind_that_is_declared() {
        let yaml = "parameter_declarations:\n  p_lamp:\n    name: lamp\n    resolve: entity\n    kind: lamp_post\ntools:\n  t:\n    parameters:\n    - {name: jar, resolve: entity}\n    - {name: lamp, resolve: entity, kind: lamp_post}\n    effects:\n    - set: {field: jar.lid, value: 'true'}\n    - set: {field: lamp.lit, value: 'true'}\n    - create_entity: {id: _base + '.moth', value: {wings: 2}}\nstate_kinds: {}\n";
        assert_eq!(
            findings(yaml, &Declared::default()),
            [
                (HOLDER_KIND_MISSING, "$.tools.t.effects[2].create_entity.value".to_owned()),
                (HOLDER_KIND_MISSING, "$.tools.t.parameters[0]".to_owned()),
                (KIND_UNKNOWN, "$.parameter_declarations.p_lamp.kind".to_owned()),
                (KIND_UNKNOWN, "$.tools.t.parameters[1].kind".to_owned()),
            ]
        );
    }

    #[test]
    fn a_created_entity_and_the_campaign_state_take_their_kinds() {
        let yaml = "tools:\n  open:\n    parameters:\n    - {name: store, resolve: entity, default: state}\n    effects:\n    - create_entity: {id: _base + '.moth', kind: moth, value: {wings: 2}}\n    - create_entity: {id: \"'hive'\", kind: hive, value: {size: 1}}\n    - set: {field: hive.size, value: '2'}\n    - increment: {field: store.count}\n    - require: {condition: 'state.count > 0 and combatants[0].wings > 0 and combatants[0].fur > 0'}\nstate_kinds:\n  moth:\n    properties:\n      wings: {type: integer}\n  hive:\n    properties:\n      size: {type: integer}\n  state:\n    properties:\n      count: {type: integer}\n";
        assert_eq!(
            findings(yaml, &Declared::default()),
            [(FIELD_UNDECLARED, "$.tools.open.effects[4].require.condition".to_owned())]
        );
    }

    #[test]
    fn a_participant_is_read_through_its_record_and_its_sheets_schema() {
        let yaml = "tools:\n  t:\n    parameters:\n    - {name: player, resolve: participant}\n    effects:\n    - require: {condition: \"player.validation_status == 'validated' and player.data.name != null\"}\n    - require: {condition: player.data.shoe_size > 0}\n    - require: {condition: player.mood > 0}\nstate_kinds: {}\n";
        let declared = Declared {
            participant_data: Some(
                serde_json::json!({"type": "object", "properties": {"name": {"type": "string"}}, "additionalProperties": false}),
            ),
            ..Declared::default()
        };
        assert_eq!(
            findings(yaml, &declared),
            [
                (FIELD_UNDECLARED, "$.tools.t.effects[1].require.condition".to_owned()),
                (FIELD_UNDECLARED, "$.tools.t.effects[2].require.condition".to_owned()),
            ]
        );
    }

    #[test]
    fn a_text_outside_the_tools_is_checked_in_the_scope_its_caller_gives() {
        let raw = data("state_kinds:\n  lantern:\n    properties:\n      glow: {type: integer}\n");
        let declared = Declarations::read(&raw, &Declared::default()).expect("kinds");
        let scope = BTreeMap::from([
            ("lamp", Root::Kind("lantern".into())),
            ("keeper", Root::ParticipantRecord),
            ("definitions", Root::Unchecked),
        ]);
        let (found, outside) = declared.reads(
            "lamp.glow > 1 and lamp.soot == 0 and lamp.hp > 0 and keeper.kind == 'x' and keeper.mood > 0 and definitions.wicks[lamp.glow].size > 0 and stranger.name != null",
            "$.controls[0].granted_when",
            &scope,
        );
        let fields: Vec<&str> =
            found.iter().map(|finding| finding.message.split('\'').nth(1).unwrap_or_default()).collect();
        assert_eq!(fields, ["lamp.soot", "keeper.mood"]);
        assert!(found
            .iter()
            .all(|finding| finding.code == FIELD_UNDECLARED && finding.path == "$.controls[0].granted_when"));
        assert_eq!(outside, ["stranger"]);
        assert!(declared
            .field("lantern", &["glow".to_owned()])
            .is_some_and(|shape| shape.types.contains("integer")));
        assert!(declared.field("lantern", &["soot".to_owned()]).is_none());
    }

    #[test]
    fn a_declaration_outside_the_subset_is_a_finding() {
        let yaml = "state_kinds:\n  Lantern:\n    properties:\n      glow: {type: colour, default: 1}\n    required: [wick]\n";
        assert_eq!(
            findings(yaml, &Declared::default()),
            [
                (FIELD_NEVER_WRITTEN, "$.state_kinds.Lantern.properties.glow".to_owned()),
                (KIND_SCHEMA_INVALID, "$.state_kinds.Lantern".to_owned()),
                (KIND_SCHEMA_INVALID, "$.state_kinds.Lantern.properties.glow.default".to_owned()),
                (KIND_SCHEMA_INVALID, "$.state_kinds.Lantern.properties.glow.type".to_owned()),
                (KIND_SCHEMA_INVALID, "$.state_kinds.Lantern.required".to_owned()),
            ]
        );
    }

    #[test]
    fn taking_out_the_declarations_leaves_every_other_kind_key() {
        let declared = data(
            "state_kinds:\n  lantern:\n    properties:\n      glow: {type: integer}\ntools:\n  light:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    - param_wick\n    effects:\n    - create_entity: {id: spark, kind: lantern, value: {glow: 1}}\n    - set: {field: shown, value: {kind: literal, value: 1}}\nparameter_declarations:\n  param_wick: {name: wick, resolve: entity, kind: lantern}\nui_surfaces:\n  glow: {kind: state, path: glow}\n",
        );
        let plain = data(
            "tools:\n  light:\n    parameters:\n    - {name: lamp, resolve: entity}\n    - param_wick\n    effects:\n    - create_entity: {id: spark, value: {glow: 1}}\n    - set: {field: shown, value: {kind: literal, value: 1}}\nparameter_declarations:\n  param_wick: {name: wick, resolve: entity}\nui_surfaces:\n  glow: {kind: state, path: glow}\n",
        );
        assert_eq!(without_state_declarations(&declared), plain);
        assert_eq!(without_state_declarations(&plain), plain);
    }

    const LANTERN: &str = "tools:\n  shine:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    effects:\n    - set: {field: lamp.glow, value: '3'}\n    - set: {field: lamp.wick.length, value: '2'}\n    - set: {field: lamp.tags, value: \"['a']\"}\n    - set: {field: lamp.wax, value: '1'}\nstate_kinds:\n  lantern:\n    type: object\n    properties:\n      glow: {type: integer}\n      wick: {type: object, properties: {length: {type: number}}}\n      tags: {type: array, items: {type: string}}\n      soot: {type: integer}\n      wax: {type: integer}\n    required: [glow, soot, wax]\n";

    /// A record whose one participant artifact names `lantern`, with `schema` as what creation
    /// sees; its starting calculations set `soot`.
    fn keeper(schema: Json) -> Declared {
        let written: BTreeSet<String> = schema["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .map(str::to_owned)
            .chain(["soot".to_owned()])
            .collect();
        Declared {
            participant: written.clone(),
            artifacts: vec![ArtifactKind {
                at: "$.participant_artifacts[0]".into(),
                participant_kind: "keeper".into(),
                entity_kind: "lantern".into(),
                entity_state_schema: Some(schema),
                written,
                calculated: BTreeSet::from(["soot".to_owned()]),
            }],
            ..Declared::default()
        }
    }

    #[test]
    fn an_artifacts_schema_that_fits_within_its_kind_makes_no_finding() {
        let schema = serde_json::json!({
            "type": "object",
            "additionalProperties": false,
            "required": ["glow", "wax"],
            "properties": {
                "glow": {"type": "integer", "minimum": 0},
                "hp": {"type": "integer"},
                "wick": {"type": "object", "properties": {"length": {"type": "integer"}}},
                "tags": {"type": "array", "items": {"type": "string"}},
                "wax": {"type": "integer"}
            }
        });
        assert_eq!(findings(LANTERN, &keeper(schema)), []);
    }

    #[test]
    fn an_artifacts_schema_allowing_what_its_kind_does_not_is_a_finding_where_it_does() {
        let schema = serde_json::json!({
            "type": "object",
            "required": ["glow"],
            "properties": {
                "glow": {"type": "number"},
                "mood": {"type": "string"},
                "wick": {"type": "object", "additionalProperties": {"type": "string"}},
                "tags": {"type": "array", "items": {"type": "integer"}}
            }
        });
        let at = "$.participant_artifacts[0].entity_state_schema";
        assert_eq!(
            findings(LANTERN, &keeper(schema)),
            [
                (SCHEMA_OUTSIDE_KIND, format!("{at}.properties.glow.type")),
                (SCHEMA_OUTSIDE_KIND, format!("{at}.properties.mood")),
                (SCHEMA_OUTSIDE_KIND, format!("{at}.properties.tags.items.type")),
                (SCHEMA_OUTSIDE_KIND, format!("{at}.properties.wick.additionalProperties")),
                (SCHEMA_OUTSIDE_KIND, format!("{at}.required")),
            ]
        );
    }

    #[test]
    fn the_record_writes_only_what_its_schema_requires_and_its_calculations_set_on_the_kind_it_names() {
        let yaml = "tools:\n  shine:\n    parameters:\n    - {name: lamp, resolve: entity, kind: lantern}\n    effects:\n    - set: {field: lamp.glow, value: '3'}\nstate_kinds:\n  lantern:\n    properties:\n      glow: {type: integer}\n      soot: {type: integer}\n      badge: {type: string}\n  torch:\n    properties:\n      soot: {type: integer}\n";
        let schema = serde_json::json!({
            "type": "object",
            "properties": {"glow": {"type": "integer"}, "badge": {"type": "string"}}
        });
        let mut declared = keeper(schema);
        declared.artifacts.push(ArtifactKind {
            at: "$.participant_artifacts[1]".into(),
            participant_kind: "guest".into(),
            entity_kind: "lamp_post".into(),
            ..ArtifactKind::default()
        });
        assert_eq!(
            findings(yaml, &declared),
            [
                (FIELD_NEVER_WRITTEN, "$.state_kinds.lantern.properties.badge".to_owned()),
                (FIELD_NEVER_WRITTEN, "$.state_kinds.torch.properties.soot".to_owned()),
                (KIND_UNKNOWN, "$.participant_artifacts[1].entity_kind".to_owned()),
            ]
        );
    }

    #[test]
    fn a_value_is_validated_against_its_kind_as_the_check_reads_it() {
        let raw = data("state_kinds:\n  lantern:\n    properties:\n      glow: {type: integer}\n      wick:\n        type: object\n        properties: {length: {type: number}}\n        required: [length]\n      notes: {type: object, additionalProperties: {type: string}}\n      tags: {type: array, items: {type: string}}\n");
        let declarations =
            Declarations::read(&raw, &keeper(serde_json::json!({"type": "object"}))).expect("kinds");
        assert_eq!(declarations.kind_of("keeper"), Some("lantern"));
        assert_eq!(declarations.kind_of("guest"), None);
        let validate = |kind: &str, field: &str, value: Json| -> Vec<(&'static str, String)> {
            let field: Vec<String> = field.split('.').map(str::to_owned).collect();
            declarations
                .validate(kind, &field, &value)
                .into_iter()
                .map(|found| (found.code, found.path))
                .collect()
        };
        use serde_json::json;
        assert_eq!(validate("lantern", "glow", json!(3)), []);
        assert_eq!(
            validate("lantern", "glow", json!("bright")),
            [(FIELD_TYPE_UNDECLARED, "glow".to_owned())]
        );
        assert_eq!(
            validate("lantern", "wick", json!({"length": 2.5, "colour": "red"})),
            [(FIELD_UNDECLARED, "wick.colour".to_owned())],
            "properties without additionalProperties is closed"
        );
        assert_eq!(validate("lantern", "wick", json!({})), [(VALUE_FIELD_MISSING, "wick.length".to_owned())]);
        assert_eq!(
            validate("lantern", "notes", json!({"a": "x", "b": 1})),
            [(FIELD_TYPE_UNDECLARED, "notes.b".to_owned())]
        );
        assert_eq!(
            validate("lantern", "tags", json!(["a", 2])),
            [(FIELD_TYPE_UNDECLARED, "tags[1]".to_owned())]
        );
        assert_eq!(validate("lantern", "soot", json!(1)), [(FIELD_UNDECLARED, "soot".to_owned())]);
        assert_eq!(validate("lantern", "hp", json!("any")), [], "the engine's fields are the engine's");
        assert_eq!(validate("candle", "glow", json!(1)), [(KIND_UNKNOWN, "glow".to_owned())]);
    }

    /// The kind `lantern` of `limits`: a field for each keyword.
    const LIMITED: &str = "state_kinds:\n  lantern:\n    properties:\n      glow: {type: [integer, 'null'], minimum: 0, maximum: 9}\n      wick: {type: string, minLength: 1, maxLength: 3}\n      tags: {type: array, items: {type: string, enum: [red, blue]}, minItems: 1, maxItems: 2, uniqueItems: true}\n      mode: {enum: [low, high, null]}\n      lit: {type: boolean, enum: [true]}\n";

    #[test]
    fn a_value_outside_a_limit_is_a_finding_and_a_limit_speaks_only_of_its_type() {
        let declarations = Declarations::read(&data(LIMITED), &Declared::default()).expect("kinds");
        let validate = |field: &str, value: Json| -> Vec<(&'static str, String)> {
            let found = declarations.validate("lantern", &[field.to_owned()], &value);
            found.into_iter().map(|found| (found.code, found.path)).collect()
        };
        use serde_json::json;
        for (field, value) in [
            ("glow", json!(0)),
            ("glow", json!(9)),
            ("glow", json!(null)),
            ("wick", json!("ééé")),
            ("tags", json!(["red", "blue"])),
            ("mode", json!(null)),
            ("lit", json!(true)),
        ] {
            assert_eq!(validate(field, value.clone()), [], "{field} {value}");
        }
        for (field, value, path) in [
            ("glow", json!(-1), "glow"),
            ("glow", json!(10), "glow"),
            ("wick", json!(""), "wick"),
            ("wick", json!("long"), "wick"),
            ("tags", json!([]), "tags"),
            ("tags", json!(["red", "red"]), "tags"),
            ("tags", json!(["green"]), "tags[0]"),
            ("mode", json!("off"), "mode"),
            ("lit", json!(false), "lit"),
        ] {
            assert_eq!(
                validate(field, value.clone()),
                [(VALUE_OUTSIDE_LIMITS, path.to_owned())],
                "{field} {value}"
            );
        }
        assert_eq!(
            validate("mode", json!(3)),
            [(FIELD_TYPE_UNDECLARED, "mode".to_owned())],
            "the listed values say the type"
        );
    }

    #[test]
    fn a_limit_that_cannot_mean_what_it_says_is_a_finding() {
        let fields = [
            ("minimum: low", "minimum"),
            ("minLength: -1, type: string", "minLength"),
            ("maxItems: 1.5, type: array", "maxItems"),
            ("uniqueItems: 1, type: array", "uniqueItems"),
            ("enum: []", "enum"),
            ("enum: [[1]]", "enum"),
            ("type: string, minimum: 1", "minimum"),
            ("type: integer, minimum: 3, maximum: 2", "minimum"),
            ("type: string, minLength: 3, maxLength: 2", "minLength"),
            ("type: string, enum: [red, 2]", "enum"),
            ("type: integer, maximum: 2, enum: [1, 3]", "enum"),
            ("pattern: a", "pattern"),
        ];
        for (declaration, keyword) in fields {
            let yaml = format!("state_kinds:\n  lantern:\n    properties:\n      glow: {{{declaration}}}\n");
            let (_, found) = declared_kinds(&data(&yaml)).expect("kinds");
            let found: Vec<_> = found.into_iter().map(|found| (found.code, found.path)).collect();
            let path = format!("$.state_kinds.lantern.properties.glow.{keyword}");
            assert_eq!(found, [(KIND_SCHEMA_INVALID, path)], "{declaration}");
        }
        assert_eq!(declared_kinds(&data(LIMITED)).expect("kinds").1, []);
    }

    #[test]
    fn an_artifacts_schema_may_be_tighter_than_its_kinds_limits_and_never_looser() {
        let (kinds, _) = declared_kinds(&data(LIMITED)).expect("kinds");
        let outside = |field: &str, schema: Json| -> Vec<String> {
            let mut found = Vec::new();
            let kind = &kinds["lantern"].properties[field];
            let at = &mut vec![field.to_owned()];
            within(&shape_of_json(&schema), kind, field, at, &BTreeSet::new(), &[], &mut found);
            assert!(found.iter().all(|found| found.code == SCHEMA_OUTSIDE_KIND));
            found.into_iter().map(|found| found.path).collect()
        };
        use serde_json::json;
        for (field, schema) in [
            ("glow", json!({"type": "integer", "minimum": 0, "maximum": 9})),
            ("glow", json!({"type": "integer", "minimum": 2, "exclusiveMaximum": 9.5, "maximum": 9.0})),
            ("glow", json!({"type": "integer", "exclusiveMinimum": 0, "maximum": 3})),
            ("glow", json!({"type": "null"})),
            ("glow", json!({"enum": [1, null]})),
            ("glow", json!({"const": 9})),
            ("wick", json!({"type": "string", "minLength": 2, "maxLength": 2})),
            (
                "tags",
                json!({"type": "array", "items": {"enum": ["red"]}, "minItems": 1, "maxItems": 1, "uniqueItems": true}),
            ),
            ("mode", json!({"type": "string", "enum": ["low"]})),
            ("mode", json!({"type": "null"})),
            ("lit", json!({"type": "boolean", "enum": [true]})),
        ] {
            assert_eq!(outside(field, schema.clone()), [""; 0], "{field} {schema}");
        }
        for (field, schema, at) in [
            ("glow", json!({"type": "integer"}), vec!["glow.minimum", "glow.maximum"]),
            (
                "glow",
                json!({"type": "integer", "minimum": -1, "maximum": 10}),
                vec!["glow.minimum", "glow.maximum"],
            ),
            ("glow", json!({"enum": [1, 10]}), vec!["glow.enum"]),
            ("wick", json!({"type": "string"}), vec!["wick.minLength", "wick.maxLength"]),
            (
                "tags",
                json!({"type": "array", "items": {"type": "string"}}),
                vec!["tags.minItems", "tags.maxItems", "tags.uniqueItems", "tags.items.enum"],
            ),
            ("mode", json!({"type": "string"}), vec!["mode.enum"]),
            ("mode", json!({"enum": ["low", "off"]}), vec!["mode.enum"]),
            ("lit", json!({"type": "boolean"}), vec!["lit"]),
        ] {
            assert_eq!(outside(field, schema.clone()), at, "{field} {schema}");
        }
    }
}
