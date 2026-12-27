//! A first draft of a Ruleset's state declarations, generated from how its tools use state: the
//! kinds of state its tools hold, each kind's fields with the types written to them, and three
//! lists an author settles before the draft becomes a declaration: fields read that nothing
//! writes, fields written that nothing reads, and fields written with two types. An author (or
//! Builder) starts from the draft and corrects it; nothing here is a declaration yet.
//!
//! A holder is what a field path starts with, as the executor resolves it (`exec/effects.rs`
//! `assign_field`, `expr/eval.rs`):
//! - an entity or participant parameter (`target.hp`, or `{_target_id}.hp` in a written field);
//! - a parameter holding an entity's id that a written field starts with (`creature_id.hp`);
//! - an entity named by its id (`state.round_flags`), the campaign's state entity included;
//! - `combat`, `combatants` and `party_members`, which the engine gives every tool;
//! - a variable set from a holder's path, or a loop over one, reads through that path.
//!
//! A field is the path after the holder. A `{placeholder}` segment and an index both stand for
//! one element of a keyed map or a list, written `*`: `effects.*.rounds`, `slots.*.level`.
//!
//! Kinds: a participant parameter's reads reach the participant's record, one kind for every
//! participant (its writes reach the participant's entity); a holder whose parameter defaults to
//! an entity is that entity's kind (`lasting_state` defaulting to `state` is the campaign state);
//! `combat` is its own; the other holders are one kind when they share at least half the
//! top-level fields of the one with fewer.
//!
//! Left out, and why:
//! - inside an `aoe` step every field of the creature in the area is a bare name, so its reads
//!   name no holder;
//! - procedures, whose context is whatever their trigger passes.

use super::authoring_shape::EVALUATED_VALUE_FIELDS;
use super::data_ops::to_str;
use super::expression_names::placeholders;
use super::resources;
use crate::exec::bridge::MAX_HP;
use crate::expr::parser::{parse_expression, BinaryOp, Function, Literal, Node, UnaryOp};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::Json;

/// The combat fields the engine itself keeps: the initiative order and whose turn it is
/// (`exec/time.rs`). Every other combat field is the Ruleset's.
pub const ENGINE_COMBAT_FIELDS: &[&str] =
    &["round", "order", "order_length", "turn_index", "current_actor", "turns_running"];

/// The entity fields the engine's own steps write: damage and healing, conditions, and where a
/// body is (`exec/bridge.rs`, the spatial steps). Every other entity field is the Ruleset's.
pub const ENGINE_ENTITY_FIELDS: &[&str] = &["hp", MAX_HP, "conditions", "position"];

/// The roots the engine gives every tool that hold state.
const ENGINE_HOLDERS: [&str; 3] = ["combat", "combatants", "party_members"];

/// The fields the host gives every participant's record, which a participant parameter reads
/// (`get_participant`). The participant's sheet is `data`.
pub const HOST_PARTICIPANT_FIELDS: &[&str] = &[
    "participant_id",
    "kind",
    "package_id",
    "package_version",
    "package_sha256",
    "schema_id",
    "schema_sha256",
    "validation_status",
    "adaptation_id",
    "data",
];

/// The kind every participant parameter's record is: what its reads reach.
pub const PARTICIPANT_KIND: &str = "participant_record";

/// What a participant parameter's holder is called, apart from its entity's.
fn participant_holder(name: &str) -> String {
    format!("{name} ({PARTICIPANT_KIND})")
}

/// One element of a keyed map or a list, in a field path.
pub const ELEMENT: &str = "*";

/// A field's type, as far as what writes it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FieldType {
    Boolean,
    Integer,
    Number,
    String,
    List,
    Object,
    Null,
}

impl FieldType {
    /// The JSON Schema type name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::List => "array",
            Self::Object => "object",
            Self::Null => "null",
        }
    }
}

/// How the tools use one field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldUse {
    /// Every type written to it, when the written value shows one.
    pub types: BTreeSet<FieldType>,
    pub reads: usize,
    pub writes: usize,
    /// The writes whose value doesn't show every type it may have (a variable, a call, an `if` with
    /// such a branch): any of them may be an object or a list, whatever the other writes show.
    pub untyped_writes: usize,
    /// The runtime path of its first read and of its first write.
    pub first_read: Option<String>,
    pub first_write: Option<String>,
}

impl FieldUse {
    fn merge(&mut self, other: &Self) {
        self.types.extend(other.types.iter().copied());
        self.reads += other.reads;
        self.writes += other.writes;
        self.untyped_writes += other.untyped_writes;
        if self.first_read.is_none() {
            self.first_read.clone_from(&other.first_read);
        }
        if self.first_write.is_none() {
            self.first_write.clone_from(&other.first_write);
        }
    }

    /// The types that disagree: `null` is absence, and an integer is a number.
    pub fn conflicting(&self) -> BTreeSet<FieldType> {
        let mut types = self.types.clone();
        types.remove(&FieldType::Null);
        if types.contains(&FieldType::Number) {
            types.remove(&FieldType::Integer);
        }
        if types.len() > 1 {
            types
        } else {
            BTreeSet::new()
        }
    }
}

/// How a holder reaches the tools that use it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reach {
    EntityParameter,
    /// A participant parameter, as its reads reach it: the participant's record. A write through
    /// it reaches the participant's entity, as an entity parameter's does.
    ParticipantParameter,
    /// A parameter holding an entity's id, written through by name.
    IdParameter,
    /// An entity named by its id.
    EntityId,
    /// `combat`, `combatants`, `party_members`.
    Engine,
    /// The entities a tool creates with an id it works out from other values: one holder
    /// per tool, grouped with the holders that share its fields.
    Created,
}

/// One holder: a parameter name, an entity id or an engine root.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Holder {
    pub reaches: BTreeSet<Reach>,
    /// The entity ids its parameters default to (`default: state`).
    pub defaults: BTreeSet<String>,
    /// The tools that use it.
    pub tools: BTreeSet<String>,
    /// Fields by path.
    pub fields: BTreeMap<String, FieldUse>,
}

/// One proposed kind: its holders and their fields together, and the three lists.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Kind {
    /// The name the draft gives it: the entity its holders default to, or its largest holder.
    pub name: String,
    pub holders: Vec<String>,
    pub fields: BTreeMap<String, FieldUse>,
    /// Fields read that no tool, no engine step and nothing the record declares writes.
    pub read_never_written: Vec<String>,
    /// Fields written that nothing reads, whole or in part.
    pub written_never_read: Vec<String>,
    /// Fields written with two types.
    pub two_types: Vec<String>,
    /// How many field declarations this kind saves against declaring each holder on its own.
    pub declared_once_not_per_holder: usize,
}

/// What the package record already writes or declares, outside the tools.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Declared {
    /// The campaign state entity's fields the record's `state_schemas` declare.
    pub state: BTreeSet<String>,
    /// The fields the record writes on a participant's entity: the ones its starting state must
    /// have (`required`) and the ones its starting calculations set. A field the starting state
    /// may leave out is not among them: declaring a field writes nothing.
    pub participant: BTreeSet<String>,
    /// The schema of a participant's sheet (`data`), when the record declares one.
    pub participant_data: Option<Json>,
    /// Each participant artifact that names the kind describing its entity in full.
    pub artifacts: Vec<ArtifactKind>,
    /// Each participant artifact that declares its entity's state and names no kind: where the
    /// record declares it, and its participant kind.
    pub kindless_artifacts: Vec<(String, String)>,
}

/// A participant artifact's entity kind, as the record names it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtifactKind {
    /// Where the record declares the artifact (`$.participant_artifacts[0]`).
    pub at: String,
    /// The artifact's participant kind.
    pub participant_kind: String,
    /// The kind in `state_kinds` it names.
    pub entity_kind: String,
    /// What creation and the player see of the entity (`entity_state_schema`), when declared.
    pub entity_state_schema: Option<Json>,
    /// The fields the record writes on the entity, as [`Declared::participant`] counts them.
    pub written: BTreeSet<String>,
    /// The dotted fields its starting calculations set.
    pub calculated: BTreeSet<String>,
}

/// What an access's holder is, as far as finding its kind goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Holding {
    /// A parameter of the tool that holds an entity or its id (a participant parameter written
    /// through reaches the participant's entity): its declared kind, or the entity it defaults
    /// to.
    Parameter { name: String, index: usize, kind: Option<String>, default: Option<String> },
    /// A participant parameter read: the participant's record.
    ParticipantRecord,
    /// The combat state, which `combat` names.
    Combat,
    /// An element of `combatants` or `party_members`: any entity.
    AnyEntity,
    /// An entity named by its id.
    Entity(String),
    /// An entity a tool creates with an id it works out, and the kind the step gives it.
    Created { kind: Option<String> },
}

/// One read or write of a field, in the order the tools make them.
#[derive(Debug, Clone, PartialEq)]
pub struct Access {
    pub tool: String,
    pub holding: Holding,
    /// The field's segments, an element written [`ELEMENT`].
    pub field: Vec<String>,
    /// For a write, the types the written value shows: none when it shows none, and one for each
    /// branch of an `if` that shows its own.
    pub write: Option<BTreeSet<FieldType>>,
    /// The runtime path of the text that reads or writes it.
    pub path: String,
}

/// The draft for one Ruleset.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StateDraft {
    pub holders: BTreeMap<String, Holder>,
    pub kinds: Vec<Kind>,
    /// Each `definitions.<table>` the tools read, with its number of reads.
    pub definitions_read: BTreeMap<String, usize>,
    /// Each shipped `definitions` table, typed from its rows.
    pub tables: Vec<Table>,
    /// How many tools the Ruleset has.
    pub tools: usize,
    /// Every read and write of a field, as the check resolves them against declared kinds.
    pub accesses: Vec<Access>,
    /// Each `create_entity` step that gives its entity a kind: its literal id (when the id is
    /// literal), the kind, and the step's path.
    pub created: Vec<(Option<String>, String, String)>,
}

/// A shipped `definitions` table, typed from its rows: what a row schema for it would declare.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub name: String,
    pub rows: usize,
    /// The types the rows themselves have (a table of names has string rows).
    pub row_types: BTreeSet<FieldType>,
    /// For rows that are objects: each field, its types, and how many rows have it.
    pub fields: BTreeMap<String, (BTreeSet<FieldType>, usize)>,
    /// Whether `definition_row_schemas` already declares this table.
    pub row_schema: bool,
}

impl Table {
    /// The fields every object row has: what the row schema would require.
    pub fn required(&self) -> impl Iterator<Item = &String> {
        let objects = self.fields.values().map(|(_, rows)| *rows).max().unwrap_or_default();
        self.fields.iter().filter(move |(_, (_, rows))| *rows == objects).map(|(field, _)| field)
    }
}

impl StateDraft {
    /// Top-level fields two kinds both have: what declaring them separately writes twice.
    pub fn shared_fields(&self) -> Vec<(String, String, Vec<String>)> {
        let tops: Vec<(&str, BTreeSet<&str>)> =
            self.kinds.iter().map(|kind| (kind.name.as_str(), top_fields(kind.fields.keys()))).collect();
        let mut shared = Vec::new();
        for (index, (a, left)) in tops.iter().enumerate() {
            for (b, right) in &tops[index + 1..] {
                let both: Vec<String> = left.intersection(right).map(|name| (*name).to_owned()).collect();
                if !both.is_empty() {
                    shared.push(((*a).to_owned(), (*b).to_owned(), both));
                }
            }
        }
        shared
    }
}

fn top_fields<'a>(fields: impl Iterator<Item = &'a String>) -> BTreeSet<&'a str> {
    fields.map(|field| field.split('.').next().unwrap_or_default()).collect()
}

/// One resolved parameter, as far as the draft needs it.
struct Parameter {
    reach: Reach,
    default: Option<String>,
    kind: Option<String>,
    index: usize,
}

/// The draft of `ruleset` (the runtime with its parameter declarations resolved), with what its
/// record already declares.
pub fn draft(ruleset: &Data, declared: &Declared) -> StateDraft {
    let mut out = StateDraft::default();
    if let Some(Data::Dict(tools)) = ruleset.get_str("tools") {
        for (name, tool) in tools {
            if matches!(tool, Data::Dict(_)) {
                out.tools += 1;
                walk_tool(&to_str(name), tool, &mut out);
            }
        }
    }
    out.kinds = kinds(&out.holders, declared);
    out.tables = tables(ruleset);
    out
}

fn tables(ruleset: &Data) -> Vec<Table> {
    let declared: BTreeSet<String> = match ruleset.get_str("definition_row_schemas") {
        Some(Data::Dict(schemas)) => schemas.iter().map(|(path, _)| to_str(path)).collect(),
        _ => BTreeSet::new(),
    };
    let Some(Data::Dict(definitions)) = ruleset.get_str("definitions") else { return Vec::new() };
    definitions
        .iter()
        .map(|(name, rows)| {
            let name = to_str(name);
            let rows: Vec<&Data> = match rows {
                Data::Dict(pairs) => pairs.iter().map(|(_, row)| row).collect(),
                Data::List(items) | Data::Tuple(items) => items.iter().collect(),
                other => vec![other],
            };
            let mut table = Table {
                row_schema: declared.contains(&format!("definitions.{name}")),
                rows: rows.len(),
                name,
                ..Table::default()
            };
            for row in rows {
                table.row_types.extend(type_of_data(row));
                if let Data::Dict(fields) = row {
                    for (field, value) in fields {
                        let entry = table.fields.entry(to_str(field)).or_default();
                        entry.0.extend(type_of_data(value));
                        entry.1 += 1;
                    }
                }
            }
            table
        })
        .collect()
}

/// A shipped value's type, taken as it is (a string is a string here, not an expression).
fn type_of_data(value: &Data) -> Option<FieldType> {
    match value {
        Data::Str(_) | Data::Bytes(_) | Data::Date(_) | Data::DateTime(_) => Some(FieldType::String),
        other => type_of_value(other),
    }
}

fn walk_tool(name: &str, tool: &Data, out: &mut StateDraft) {
    let parameters = parameters(tool);
    let mut walk =
        Walk { tool: name, parameters: &parameters, aliases: BTreeMap::new(), creating: None, out };
    walk.aliases = walk.aliases_of(tool.get_str("effects"));
    for (parameter, declared) in &parameters {
        if declared.reach != Reach::IdParameter {
            let holder = walk.holder_entry(parameter, declared.reach);
            holder.defaults.extend(declared.default.clone());
        }
    }
    if let Some(Data::List(conditions)) = tool.get_str("pre_conditions") {
        for (index, condition) in conditions.iter().enumerate() {
            let path = format!("$.tools.{name}.pre_conditions[{index}]");
            match condition {
                Data::Str(text) => walk.expression(text, &path),
                Data::Dict(_) => {
                    if let Some(Data::Str(text)) = condition.get_str("condition") {
                        walk.expression(text, &format!("{path}.condition"));
                    }
                    if let Some(Data::Str(text)) = condition.get_str("error") {
                        walk.placeholders(text, &format!("{path}.error"));
                    }
                    if let Some(Data::Str(text)) = condition.get_str("reason") {
                        walk.placeholders(text, &format!("{path}.reason"));
                    }
                }
                _ => {}
            }
        }
    }
    for (index, spend) in resources::spends(tool).unwrap_or_default().iter().enumerate() {
        for (path, payment) in spend.located(&format!("$.tools.{name}.{}[{index}]", resources::SPENDS)) {
            if let Some(when) = &payment.when {
                walk.expression(when, &format!("{path}.when"));
            }
        }
    }
    walk.effects(tool.get_str("effects"), &format!("$.tools.{name}.effects"));
}

/// A tool's parameters, entity and participant ones and the rest (a parameter holding an id is a
/// holder only once a written field starts with it).
fn parameters(tool: &Data) -> BTreeMap<String, Parameter> {
    let mut found = BTreeMap::new();
    let Some(Data::List(items)) = tool.get_str("parameters") else { return found };
    for (index, item) in items.iter().enumerate() {
        let Some(Data::Str(name)) = item.get_str("name") else { continue };
        let reach = match item.get_str("resolve") {
            Some(Data::Str(kind)) if kind == "entity" => Reach::EntityParameter,
            Some(Data::Str(kind)) if kind == "participant" => Reach::ParticipantParameter,
            _ => Reach::IdParameter,
        };
        let default = match item.get_str("default") {
            Some(Data::Str(id)) if reach != Reach::IdParameter && !id.is_empty() => Some(id.clone()),
            _ => None,
        };
        let kind = match item.get_str("kind") {
            Some(Data::Str(kind)) => Some(kind.clone()),
            _ => None,
        };
        found.insert(name.clone(), Parameter { reach, default, kind, index });
    }
    found
}

/// A path into a holder: the holder, how it is reached, and the field segments.
type Place = (String, Reach, Vec<String>);

struct Walk<'a> {
    tool: &'a str,
    parameters: &'a BTreeMap<String, Parameter>,
    /// Variables that hold a path into a holder.
    aliases: BTreeMap<String, Place>,
    /// The kind of the entity the step being walked creates with a worked-out id.
    creating: Option<String>,
    out: &'a mut StateDraft,
}

impl Walk<'_> {
    fn holder_entry(&mut self, name: &str, reach: Reach) -> &mut Holder {
        let key =
            if reach == Reach::ParticipantParameter { participant_holder(name) } else { name.to_owned() };
        let holder = self.out.holders.entry(key).or_default();
        holder.reaches.insert(reach);
        holder.tools.insert(self.tool.to_owned());
        holder
    }

    /// The variables a tool sets to a holder's path, or loops over one with: `set _v = h.path`,
    /// `for_each: {collection: h.path, as: _v}`. A variable set from another one follows it.
    fn aliases_of(&self, effects: Option<&Data>) -> BTreeMap<String, Place> {
        let mut sources: Vec<(String, String, bool)> = Vec::new();
        each_effect(effects, &mut |effect| {
            if let Some(body) = effect.get_str("set") {
                if let (Some(Data::Str(field)), Some(Data::Str(value))) =
                    (body.get_str("field"), body.get_str("value"))
                {
                    if field.starts_with('_') && is_name(field) {
                        sources.push((field.clone(), value.clone(), false));
                    }
                }
            }
            if let Some(body) = effect.get_str("for_each") {
                if let Some(Data::Str(collection)) = body.get_str("collection") {
                    let name = match body.get_str("as") {
                        Some(Data::Str(name)) => name.clone(),
                        _ => "_item".to_owned(),
                    };
                    sources.push((name, collection.clone(), true));
                }
            }
        });
        let mut aliases: BTreeMap<String, Place> = BTreeMap::new();
        // A chain of aliases resolves in as many passes as it is long.
        for _ in 0..4 {
            let before = aliases.len();
            for (name, text, element) in &sources {
                if aliases.contains_key(name) {
                    continue;
                }
                let Ok(Node::Field(segments)) = parse_expression(text) else { continue };
                let (root, rest) = segment_names(&segments);
                let found = match aliases.get(&root) {
                    Some((holder, reach, prefix)) => {
                        Some((holder.clone(), *reach, [prefix.clone(), rest].concat()))
                    }
                    None => self.read_holder(&root).map(|(holder, reach)| (holder, reach, holder_path(rest))),
                };
                if let Some((holder, reach, mut path)) = found {
                    if *element {
                        path.push(ELEMENT.to_owned());
                    }
                    aliases.insert(name.clone(), (holder, reach, path));
                }
            }
            if aliases.len() == before {
                break;
            }
        }
        aliases
    }

    /// The holder a written field's first segment names, as `assign_field` resolves it.
    fn written_holder(&self, head: &str) -> Option<(String, Reach)> {
        if let Some(inner) = head.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) {
            let named = inner.strip_prefix('_').and_then(|rest| rest.strip_suffix("_id")).unwrap_or(inner);
            return self.parameters.get(named).map(|parameter| (named.to_owned(), parameter.reach));
        }
        if head.starts_with('_') || head.contains(['{', '}', '[']) {
            return None;
        }
        if let Some(parameter) = self.parameters.get(head) {
            return Some((head.to_owned(), parameter.reach));
        }
        if ENGINE_HOLDERS.contains(&head) {
            return Some((head.to_owned(), Reach::Engine));
        }
        Some((head.to_owned(), Reach::EntityId))
    }

    /// The holder an expression's or a placeholder's root names, as the evaluator resolves it.
    fn read_holder(&self, root: &str) -> Option<(String, Reach)> {
        match self.parameters.get(root) {
            Some(parameter) if parameter.reach != Reach::IdParameter => {
                return Some((root.to_owned(), parameter.reach));
            }
            Some(_) => return None,
            None => {}
        }
        if ENGINE_HOLDERS.contains(&root) {
            return Some((root.to_owned(), Reach::Engine));
        }
        // The campaign's state entity is the one entity an expression reads by its id.
        (root == "state").then(|| (root.to_owned(), Reach::EntityId))
    }

    fn record(
        &mut self,
        holder: &str,
        reach: Reach,
        field: &[String],
        write: Option<ShownTypes>,
        path: &str,
    ) {
        if field.is_empty() || field.iter().any(String::is_empty) {
            return;
        }
        let key = field.join(".");
        let holding = match reach {
            Reach::ParticipantParameter if write.is_none() => Holding::ParticipantRecord,
            Reach::EntityParameter | Reach::IdParameter | Reach::ParticipantParameter => {
                let parameter = &self.parameters[holder];
                Holding::Parameter {
                    name: holder.to_owned(),
                    index: parameter.index,
                    kind: parameter.kind.clone(),
                    default: parameter.default.clone(),
                }
            }
            Reach::EntityId => Holding::Entity(holder.to_owned()),
            Reach::Engine if holder == "combat" => Holding::Combat,
            Reach::Engine => Holding::AnyEntity,
            Reach::Created => Holding::Created { kind: self.creating.clone() },
        };
        self.out.accesses.push(Access {
            tool: self.tool.to_owned(),
            holding,
            field: field.to_vec(),
            write: write.as_ref().map(|shown| shown.types.clone()),
            path: path.to_owned(),
        });
        let reach = if write.is_some() && reach == Reach::ParticipantParameter {
            Reach::EntityParameter
        } else {
            reach
        };
        let used = self.holder_entry(holder, reach).fields.entry(key).or_default();
        match write {
            Some(shown) => {
                used.writes += 1;
                used.untyped_writes += usize::from(shown.hidden);
                used.types.extend(shown.types);
                used.first_write.get_or_insert_with(|| path.to_owned());
            }
            None => {
                used.reads += 1;
                used.first_read.get_or_insert_with(|| path.to_owned());
            }
        }
    }

    /// A write of `value` to the written field `field`; an object literal writes each of its
    /// fields too.
    fn write(&mut self, field: &str, value: Option<&Data>, shown: ShownTypes, path: &str) {
        let segments = split_field(field);
        let Some(head) = segments.first() else { return };
        let Some((holder, reach)) = self.written_holder(head) else { return };
        let field: Vec<String> = segments[1..].iter().map(|segment| element_of(segment)).collect();
        self.write_at(&holder, reach, field, value, shown, path);
    }

    fn write_at(
        &mut self,
        holder: &str,
        reach: Reach,
        field: Vec<String>,
        value: Option<&Data>,
        shown: ShownTypes,
        path: &str,
    ) {
        self.record(holder, reach, &field, Some(shown), path);
        if let Some(Data::Dict(pairs)) = value {
            for (key, item) in pairs {
                let mut inner = field.clone();
                inner.push(to_str(key));
                self.write_at(holder, reach, inner, Some(item), types_of_value(item), path);
            }
        }
    }

    fn read(&mut self, root: &str, rest: Vec<String>, path: &str) {
        if root == "definitions" {
            if let Some(table) = rest.first().filter(|table| *table != ELEMENT) {
                *self.out.definitions_read.entry(table.clone()).or_default() += 1;
            }
            return;
        }
        let place = match self.aliases.get(root) {
            Some((holder, reach, prefix)) => Some((holder.clone(), *reach, [prefix.clone(), rest].concat())),
            None => self.read_holder(root).map(|(holder, reach)| (holder, reach, holder_path(rest))),
        };
        if let Some((holder, reach, field)) = place {
            self.record(&holder, reach, &field, None, path);
        }
    }

    fn expression(&mut self, text: &str, path: &str) {
        let Ok(node) = parse_expression(text) else { return };
        let mut paths = Vec::new();
        field_paths(&node, &mut paths);
        for (root, rest) in paths {
            self.read(&root, rest, path);
        }
    }

    fn placeholders(&mut self, text: &str, path: &str) {
        for placeholder in placeholders(text) {
            let mut parts = placeholder.split('.').map(str::to_owned);
            let root = parts.next().unwrap_or_default();
            self.read(&root, parts.collect(), path);
        }
    }

    fn effects(&mut self, effects: Option<&Data>, path: &str) {
        let Some(Data::List(items)) = effects else { return };
        for (index, effect) in items.iter().enumerate() {
            let Data::Dict(pairs) = effect else { continue };
            let at = format!("{path}[{index}]");
            if let Some(Data::Str(text)) = effect.get_str("condition") {
                self.expression(text, &format!("{at}.condition"));
            }
            for branch in ["on_true", "on_false"] {
                self.effects(effect.get_str(branch), &format!("{at}.{branch}"));
            }
            for (key, body) in pairs {
                let handler = to_str(key);
                let body_path = format!("{at}.{handler}");
                self.step(&handler, body, &body_path);
            }
        }
    }

    fn step(&mut self, handler: &str, body: &Data, path: &str) {
        let text = |name: &str| match body.get_str(name) {
            Some(Data::Str(text)) => Some(text.clone()),
            _ => None,
        };
        match handler {
            "aoe" => return,
            "for_each" => {
                if let Some(collection) = text("collection") {
                    self.expression(&collection, &format!("{path}.collection"));
                }
                self.effects(body.get_str("do"), &format!("{path}.do"));
                return;
            }
            "set" => {
                if let Some(field) = text("field") {
                    let value = body.get_str("value");
                    let shown = value.map(types_of_value).unwrap_or_default();
                    self.write(&field, value, shown, &format!("{path}.field"));
                }
            }
            "increment" | "decrement" => {
                if let Some(field) = text("field") {
                    self.write(&field, None, FieldType::Integer.into(), &format!("{path}.field"));
                }
                if let Some(amount) = text("amount") {
                    self.expression(&amount, &format!("{path}.amount"));
                }
            }
            "list_push" | "list_pop" => {
                if let Some(list) = text("list") {
                    self.write(&list, None, FieldType::List.into(), &format!("{path}.list"));
                }
            }
            "create_entity" => {
                if let (Some(id), Some(Data::Dict(fields))) = (text("id"), body.get_str("value")) {
                    let at = format!("{path}.value");
                    let kind = text("kind");
                    // The id is evaluated: a parameter (or its `{_name_id}`) names that entity, a
                    // quoted text or a bare name nothing provides is the id itself, and anything
                    // else is worked out when the step runs.
                    let placeholder =
                        id.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')).is_some_and(is_name);
                    let literal = match parse_expression(&id) {
                        Ok(Node::Literal(Literal::Str(text))) => Some(text),
                        _ if is_name(&id) && !id.starts_with('_') && !self.parameters.contains_key(&id) => {
                            Some(id.clone())
                        }
                        _ => None,
                    };
                    if let Some(kind) = &kind {
                        self.out.created.push((literal.clone(), kind.clone(), format!("{path}.kind")));
                    }
                    self.creating = kind;
                    for (key, value) in fields {
                        let shown = types_of_value(value);
                        if let Some(literal) = &literal {
                            self.write_at(
                                literal,
                                Reach::EntityId,
                                vec![to_str(key)],
                                Some(value),
                                shown,
                                &at,
                            );
                        } else if self.parameters.contains_key(&id) || placeholder {
                            self.write(&format!("{id}.{}", to_str(key)), Some(value), shown, &at);
                        } else {
                            let holder = format!("created in {}", self.tool);
                            self.write_at(
                                &holder,
                                Reach::Created,
                                vec![to_str(key)],
                                Some(value),
                                shown,
                                &at,
                            );
                        }
                    }
                    self.creating = None;
                }
            }
            "condition" | "require" => {
                if let Some(condition) = text("condition") {
                    self.expression(&condition, &format!("{path}.condition"));
                }
            }
            _ => {}
        }
        if let Some((_, fields)) = EVALUATED_VALUE_FIELDS.iter().find(|(name, _)| *name == handler) {
            for field in *fields {
                if let Some(value) = body.get_str(field) {
                    self.values(value, &format!("{path}.{field}"));
                }
            }
        }
        self.texts(body, path, handler);
        if let Data::Dict(_) = body {
            for branch in ["on_true", "on_false", "on_save", "consequence", "do", "on_refusal"] {
                self.effects(body.get_str(branch), &format!("{path}.{branch}"));
            }
        }
    }

    /// Each string of an evaluated value field, at any depth.
    fn values(&mut self, value: &Data, path: &str) {
        match value {
            Data::Str(text) => self.expression(text, path),
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    self.values(item, &format!("{path}.{}", to_str(key)));
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.values(item, &format!("{path}[{index}]"));
                }
            }
            _ => {}
        }
    }

    /// The placeholders of a step's text fields: every string of its body outside its evaluated
    /// value fields, its conditions, its written fields and its nested steps.
    fn texts(&mut self, body: &Data, path: &str, handler: &str) {
        let skipped = EVALUATED_VALUE_FIELDS
            .iter()
            .find(|(name, _)| *name == handler)
            .map_or(&[][..], |(_, fields)| *fields);
        let Data::Dict(pairs) = body else {
            if let Data::Str(text) = body {
                self.placeholders(text, path);
            }
            return;
        };
        for (key, item) in pairs {
            let key = to_str(key);
            if skipped.contains(&key.as_str())
                || ["condition", "field", "list", "amount", "collection"].contains(&key.as_str())
                || ["on_true", "on_false", "do", "on_save", "consequence", "on_refusal"]
                    .contains(&key.as_str())
            {
                continue;
            }
            self.strings(item, &format!("{path}.{key}"));
        }
    }

    fn strings(&mut self, value: &Data, path: &str) {
        match value {
            Data::Str(text) => self.placeholders(text, path),
            Data::Dict(pairs) => {
                for (key, item) in pairs {
                    self.strings(item, &format!("{path}.{}", to_str(key)));
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    self.strings(item, &format!("{path}[{index}]"));
                }
            }
            _ => {}
        }
    }
}

/// Calls `visit` on every effect in a list of effects, nested ones included.
fn each_effect(effects: Option<&Data>, visit: &mut dyn FnMut(&Data)) {
    let Some(Data::List(items)) = effects else { return };
    for effect in items {
        let Data::Dict(pairs) = effect else { continue };
        visit(effect);
        for branch in ["on_true", "on_false"] {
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

/// The kinds the holders make, with their three lists.
fn kinds(holders: &BTreeMap<String, Holder>, declared: &Declared) -> Vec<Kind> {
    let used: Vec<&String> =
        holders.iter().filter(|(_, holder)| !holder.fields.is_empty()).map(|(name, _)| name).collect();
    let mut group: BTreeMap<&str, String> = BTreeMap::new();
    let mut rest = Vec::new();
    for name in &used {
        let holder = &holders[name.as_str()];
        if holder.reaches.contains(&Reach::ParticipantParameter) {
            group.insert(name, PARTICIPANT_KIND.to_owned());
        } else if let Some(entity) = holder.defaults.iter().next() {
            group.insert(name, entity.clone());
        } else if name.as_str() == "combat" || holder.reaches.contains(&Reach::EntityId) {
            group.insert(name, (*name).clone());
        } else {
            rest.push(name.as_str());
        }
    }
    // The rest: one kind when two holders share at least half the top-level fields of the one with
    // fewer.
    let tops: BTreeMap<&str, BTreeSet<&str>> =
        rest.iter().map(|name| (*name, top_fields(holders[*name].fields.keys()))).collect();
    let mut parent: BTreeMap<&str, &str> = rest.iter().map(|name| (*name, *name)).collect();
    fn find<'a>(parent: &BTreeMap<&'a str, &'a str>, mut name: &'a str) -> &'a str {
        while parent[name] != name {
            name = parent[name];
        }
        name
    }
    for (index, a) in rest.iter().enumerate() {
        for b in &rest[index + 1..] {
            let shared = tops[a].intersection(&tops[b]).count();
            let smaller = tops[a].len().min(tops[b].len());
            if shared >= 1 && shared * 2 >= smaller {
                let (root_a, root_b) = (find(&parent, a), find(&parent, b));
                if root_a != root_b {
                    parent.insert(root_a, root_b);
                }
            }
        }
    }
    let mut clusters: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for name in &rest {
        clusters.entry(find(&parent, name)).or_default().push(name);
    }
    for members in clusters.values() {
        let largest =
            members.iter().max_by_key(|name| (holders[**name].fields.len(), std::cmp::Reverse(**name)));
        let name = largest.map_or_else(String::new, |name| (*name).to_owned());
        for member in members {
            group.insert(member, name.clone());
        }
    }
    let mut members: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (holder, kind) in group {
        members.entry(kind).or_default().push(holder.to_owned());
    }
    members
        .into_iter()
        .map(|(name, holder_names)| {
            let mut fields: BTreeMap<String, FieldUse> = BTreeMap::new();
            let mut per_holder = 0;
            for holder in &holder_names {
                per_holder += holders[holder].fields.len();
                for (field, used) in &holders[holder].fields {
                    fields.entry(field.clone()).or_default().merge(used);
                }
            }
            let engine: &[&str] = match name.as_str() {
                "combat" => ENGINE_COMBAT_FIELDS,
                PARTICIPANT_KIND => HOST_PARTICIPANT_FIELDS,
                _ => ENGINE_ENTITY_FIELDS,
            };
            let outside: BTreeSet<String> = engine
                .iter()
                .map(|field| (*field).to_owned())
                .chain(match name.as_str() {
                    "state" => declared.state.clone(),
                    "combat" | PARTICIPANT_KIND => BTreeSet::new(),
                    _ => declared.participant.clone(),
                })
                .collect();
            let lists = Lists::new(&fields, &outside);
            Kind {
                declared_once_not_per_holder: per_holder - fields.len(),
                read_never_written: lists.read_never_written,
                written_never_read: lists.written_never_read,
                two_types: fields
                    .iter()
                    .filter(|(_, used)| !used.conflicting().is_empty())
                    .map(|(field, _)| field.clone())
                    .collect(),
                name,
                holders: holder_names,
                fields,
            }
        })
        .collect()
}

struct Lists {
    read_never_written: Vec<String>,
    written_never_read: Vec<String>,
}

impl Lists {
    /// A field is written when it, an object it is in, or a field in it is written, or the record
    /// or the engine writes its top-level field (`outside`). It is read when it, an object it is
    /// in, or a field in it is read. A write whose type doesn't show counts for an object: a field
    /// set to null here and to a variable there may hold any fields. So does a write to an element
    /// the tool picks as it runs: it may be any named one.
    fn new(fields: &BTreeMap<String, FieldUse>, outside: &BTreeSet<String>) -> Self {
        let written: Vec<(&str, &FieldUse)> = fields
            .iter()
            .filter(|(_, used)| used.writes > 0)
            .map(|(field, used)| (field.as_str(), used))
            .collect();
        // A field whose whole name the tool works out could be any, so it shows no one of them
        // written.
        let shown = |field: &str| field.split('.').next() != Some(ELEMENT);
        let read: Vec<&str> =
            fields.iter().filter(|(_, used)| used.reads > 0).map(|(field, _)| field.as_str()).collect();
        let is_written = |field: &str| {
            outside.contains(field.split('.').next().unwrap_or_default())
                || written.iter().filter(|(other, _)| shown(other)).any(|(other, used)| {
                    writes_name(other, field)
                        || (writes_name(field, other)
                            && (used.untyped_writes > 0
                                || used.types.contains(&FieldType::Object)
                                || used.types.contains(&FieldType::List)))
                })
        };
        let is_read = |field: &str| {
            read.iter().any(|other| *other == field || within(other, field) || within(field, other))
        };
        Lists {
            read_never_written: read
                .iter()
                .filter(|field| !is_written(field))
                .map(|field| (*field).to_owned())
                .collect(),
            written_never_read: written
                .iter()
                .filter(|(field, _)| !is_read(field))
                .map(|(field, _)| (*field).to_owned())
                .collect(),
        }
    }
}

/// Whether one path is the other or runs through it, an element standing for any name.
fn writes_name(long: &str, short: &str) -> bool {
    let mut names = long.split('.');
    short
        .split('.')
        .all(|name| names.next().is_some_and(|other| other == name || other == ELEMENT || name == ELEMENT))
}

/// Whether `inner` is a field inside `outer`.
fn within(inner: &str, outer: &str) -> bool {
    inner.len() > outer.len() && inner.starts_with(outer) && inner.as_bytes()[outer.len()] == b'.'
}

fn is_name(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// A written field's segments, split at dots outside `{...}`.
fn split_field(field: &str) -> Vec<String> {
    let mut segments = Vec::new();
    let (mut current, mut depth) = (String::new(), 0usize);
    for c in field.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '.' if depth == 0 => {
                segments.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        current.push(c);
    }
    segments.push(current);
    segments
}

/// A written segment as a field name: a `{placeholder}` or an indexed one is an element.
fn element_of(segment: &str) -> String {
    if segment.contains(['{', '[']) {
        ELEMENT.to_owned()
    } else {
        segment.to_owned()
    }
}

/// A field path's root and the names after it, an index as an element after its name.
/// The path after a root that is a holder itself, not a variable: an index on the root picks the
/// holder, so it is no element of the holder's fields.
fn holder_path(mut rest: Vec<String>) -> Vec<String> {
    if rest.first().is_some_and(|first| first == ELEMENT) {
        rest.remove(0);
    }
    rest
}

/// The path a field reads, as its root and the names after it; `None` for any other expression.
pub fn field_path(node: &Node) -> Option<(String, Vec<String>)> {
    match node {
        Node::Field(segments) => Some(segment_names(segments)),
        _ => None,
    }
}

fn segment_names(segments: &[(String, Option<Box<Node>>)]) -> (String, Vec<String>) {
    let Some(((root, root_index), rest)) = segments.split_first() else { return (String::new(), Vec::new()) };
    let mut names = Vec::new();
    // An index on a variable picks an element of what the variable holds; on `combatants` it
    // picks one holder, and `holder_path` drops the element again.
    if root_index.is_some() {
        names.push(ELEMENT.to_owned());
    }
    for (name, index) in rest {
        names.push(name.clone());
        if index.is_some() {
            names.push(ELEMENT.to_owned());
        }
    }
    (root.clone(), names)
}

/// Every field path an expression reads, as its root and the names after it, index expressions
/// and call arguments included.
pub(super) fn field_paths(node: &Node, out: &mut Vec<(String, Vec<String>)>) {
    match node {
        Node::Literal(_) => {}
        Node::Field(segments) => {
            out.push(segment_names(segments));
            for (_, index) in segments {
                if let Some(index) = index {
                    field_paths(index, out);
                }
            }
        }
        Node::Unary(_, operand) => field_paths(operand, out),
        Node::Binary(_, left, right) => {
            field_paths(left, out);
            field_paths(right, out);
        }
        Node::Call(_, arguments) => {
            for argument in arguments {
                field_paths(argument, out);
            }
        }
    }
}

/// The types a written value shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ShownTypes {
    /// The value's own type, or one for each branch of an `if` that shows its own.
    pub types: BTreeSet<FieldType>,
    /// Whether the value, or a branch of it, may have a type it doesn't show.
    pub hidden: bool,
}

/// A value nothing is known about.
impl Default for ShownTypes {
    fn default() -> Self {
        Self { types: BTreeSet::new(), hidden: true }
    }
}

impl From<FieldType> for ShownTypes {
    fn from(shown: FieldType) -> Self {
        Self { types: BTreeSet::from([shown]), hidden: false }
    }
}

/// The types `value` shows: an `if` gives one of two values, so each branch shows its own.
pub fn types_of_value(value: &Data) -> ShownTypes {
    fn branches(node: &Node, shown: &mut ShownTypes) {
        match node {
            Node::Call(Function::If, arguments) => {
                arguments[1..].iter().for_each(|branch| branches(branch, shown));
            }
            Node::Call(Function::ValueOr, arguments) => {
                arguments.iter().for_each(|branch| branches(branch, shown));
            }
            other => add(type_of_node(other), shown),
        }
    }
    fn add(found: Option<FieldType>, shown: &mut ShownTypes) {
        shown.hidden |= found.is_none();
        shown.types.extend(found);
    }
    let mut shown = ShownTypes { types: BTreeSet::new(), hidden: false };
    match value {
        Data::Str(text) if !matches!(text.as_str(), "true" | "false" | "null") => {
            match parse_expression(text) {
                Ok(node) => branches(&node, &mut shown),
                Err(_) => shown.hidden = true,
            }
        }
        other => add(type_of_value(other), &mut shown),
    }
    shown
}

/// The type a written value shows: a literal's, or an expression's when its form decides it.
pub fn type_of_value(value: &Data) -> Option<FieldType> {
    match value {
        Data::None => Some(FieldType::Null),
        Data::Bool(_) => Some(FieldType::Boolean),
        Data::Int(_) => Some(FieldType::Integer),
        Data::Float(_) => Some(FieldType::Number),
        Data::List(_) | Data::Tuple(_) => Some(FieldType::List),
        Data::Dict(_) => Some(FieldType::Object),
        Data::Str(text) => match text.as_str() {
            "true" | "false" => Some(FieldType::Boolean),
            "null" => Some(FieldType::Null),
            _ => parse_expression(text).ok().and_then(|node| type_of_node(&node)),
        },
        _ => None,
    }
}

/// [`type_of_value`] for an expression already parsed.
pub fn type_of_node(node: &Node) -> Option<FieldType> {
    match node {
        Node::Literal(literal) => Some(match literal {
            Literal::None => FieldType::Null,
            Literal::Bool(_) => FieldType::Boolean,
            Literal::Int(_) => FieldType::Integer,
            Literal::Float(_) => FieldType::Number,
            Literal::Str(_) => FieldType::String,
        }),
        Node::Field(_) => None,
        Node::Unary(UnaryOp::Not, _) => Some(FieldType::Boolean),
        Node::Unary(UnaryOp::Neg, operand) => match type_of_node(operand) {
            Some(FieldType::Integer) => Some(FieldType::Integer),
            _ => Some(FieldType::Number),
        },
        Node::Binary(op, left, right) => {
            let (left, right) = (type_of_node(left), type_of_node(right));
            match op {
                BinaryOp::Eq
                | BinaryOp::Ne
                | BinaryOp::Ge
                | BinaryOp::Le
                | BinaryOp::Gt
                | BinaryOp::Lt
                | BinaryOp::In
                | BinaryOp::NotIn
                | BinaryOp::Contains => Some(FieldType::Boolean),
                // `and` and `or` give one of their operands.
                BinaryOp::And | BinaryOp::Or => left.filter(|kind| Some(*kind) == right),
                // `+` joins text and lists too.
                BinaryOp::Add => match (left, right) {
                    (Some(FieldType::Integer), Some(FieldType::Integer)) => Some(FieldType::Integer),
                    (Some(a), Some(b)) if numeric(a) && numeric(b) => Some(FieldType::Number),
                    (Some(FieldType::String), _) | (_, Some(FieldType::String)) => Some(FieldType::String),
                    (Some(FieldType::List), _) | (_, Some(FieldType::List)) => Some(FieldType::List),
                    _ => None,
                },
                BinaryOp::Sub | BinaryOp::Mul | BinaryOp::FloorDiv | BinaryOp::Mod | BinaryOp::Pow => {
                    match (left, right) {
                        (Some(FieldType::Integer), Some(FieldType::Integer)) => Some(FieldType::Integer),
                        (Some(a), Some(b)) if numeric(a) && numeric(b) => Some(FieldType::Number),
                        _ if *op == BinaryOp::FloorDiv => Some(FieldType::Integer),
                        _ => None,
                    }
                }
            }
        }
        // One type when both branches agree; inside a larger expression only that is known.
        Node::Call(Function::If, arguments) => {
            match (type_of_node(&arguments[1])?, type_of_node(&arguments[2])?) {
                (yes, no) if yes == no => Some(yes),
                (yes, no) if numeric(yes) && numeric(no) => Some(FieldType::Number),
                _ => None,
            }
        }
        Node::Call(function, arguments) => match function {
            Function::Len | Function::Floor | Function::Ceil | Function::Occurrences => {
                Some(FieldType::Integer)
            }
            Function::Total => Some(FieldType::Number),
            Function::Text => Some(FieldType::String),
            Function::Merge => Some(FieldType::Object),
            Function::Joined
            | Function::Replaced
            | Function::Portion
            | Function::One
            | Function::Ordered
            | Function::Without
            | Function::Indices
            | Function::LookupAll
            | Function::Partitions
            | Function::Completions => Some(FieldType::List),
            Function::Abs | Function::Max | Function::Min | Function::If | Function::Lookup => None,
            Function::ValueOr => {
                type_of_node(&arguments[0]).filter(|kind| Some(*kind) == type_of_node(&arguments[1]))
            }
        },
    }
}

const fn numeric(kind: FieldType) -> bool {
    matches!(kind, FieldType::Integer | FieldType::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ruleset(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    fn drafted(yaml: &str) -> StateDraft {
        draft(&ruleset(yaml), &Declared::default())
    }

    #[test]
    fn reads_and_writes_are_found_by_holder_and_field() {
        let found = drafted(
            "tools:\n  t:\n    parameters:\n    - {name: who, resolve: entity}\n    - {name: store, resolve: entity, default: state}\n    - {name: made_id, type: string}\n    effects:\n    - set: {field: '{_who_id}.glow', value: '3'}\n    - increment: {field: store.count}\n    - set: {field: 'store.marks.{_key}', value: \"'x'\"}\n    - condition: who.glow > 2 and who.tags[0].name == 'a'\n      on_true:\n      - set: {field: _seen, value: 'combat.round'}\n    - create_entity: {id: made_id, value: {glow: 1, tags: []}}\n    - log: {message: 'Now {who.glow} and {definitions.charms.ring}'}\n",
        );
        let who = &found.holders["who"];
        assert_eq!(who.reaches, BTreeSet::from([Reach::EntityParameter]));
        assert_eq!(who.fields["glow"].writes, 1);
        assert_eq!(who.fields["glow"].reads, 2);
        assert_eq!(who.fields["glow"].types, BTreeSet::from([FieldType::Integer]));
        assert_eq!(who.fields["tags.*.name"].reads, 1);
        let store = &found.holders["store"];
        assert_eq!(store.defaults, BTreeSet::from(["state".to_owned()]));
        assert_eq!(store.fields["count"].types, BTreeSet::from([FieldType::Integer]));
        assert_eq!(store.fields["marks.*"].types, BTreeSet::from([FieldType::String]));
        assert_eq!(found.holders["combat"].fields["round"].reads, 1);
        let made = &found.holders["made_id"];
        assert_eq!(made.reaches, BTreeSet::from([Reach::IdParameter]));
        assert_eq!(made.fields["tags"].types, BTreeSet::from([FieldType::List]));
        assert_eq!(found.definitions_read["charms"], 1);
        assert!(!found.holders.contains_key("_seen"));
    }

    #[test]
    fn a_variable_set_from_a_holder_or_looping_over_one_reads_through_it() {
        let found = drafted(
            "tools:\n  t:\n    parameters:\n    - {name: who, resolve: entity}\n    effects:\n    - set: {field: _bag, value: who.bag}\n    - set: {field: _again, value: _bag}\n    - for_each:\n        collection: who.charms\n        as: _charm\n        do:\n        - require: {condition: _charm.lit and _again.size > 1}\n    - set: {field: _first, value: '_bag[0]'}\n    - require: {condition: '_first.weight > combatants[0].glow'}\n",
        );
        let who = &found.holders["who"];
        assert_eq!(who.fields["charms.*.lit"].reads, 1);
        assert_eq!(who.fields["bag.size"].reads, 1);
        assert_eq!(who.fields["bag.*.weight"].reads, 1);
        assert_eq!(found.holders["combatants"].fields["glow"].reads, 1);
    }

    #[test]
    fn the_three_lists_follow_whole_objects_and_what_the_record_writes() {
        let found = draft(
            &ruleset(
                "tools:\n  t:\n    parameters:\n    - {name: who, resolve: entity}\n    - {name: other, resolve: entity}\n    effects:\n    - set: {field: who.bag, value: {size: 2, colour: \"'red'\"}}\n    - set: {field: who.spare, value: '1'}\n    - set: {field: other.spare, value: \"'one'\"}\n    - require: {condition: who.bag.size > 0 and other.lost > 0 and who.badge > 0 and hp > 0}\n    - require: {condition: other.bag.colour == 'red'}\n",
            ),
            &Declared { participant: BTreeSet::from(["badge".to_owned()]), ..Declared::default() },
        );
        assert_eq!(found.kinds.len(), 1, "{:?}", found.kinds);
        let kind = &found.kinds[0];
        assert_eq!(kind.holders, ["other", "who"]);
        assert_eq!(kind.read_never_written, ["lost"]);
        assert_eq!(kind.written_never_read, ["spare"]);
        assert_eq!(kind.two_types, ["spare"]);
    }

    #[test]
    fn a_whole_write_from_a_variable_writes_the_fields_inside_it() {
        let found = drafted(
            "tools:\n  keep:\n    parameters:\n    - {name: who, resolve: entity}\n    - {name: given}\n    effects:\n    - set: {field: who.bag, value: 'null'}\n    - set: {field: who.tin, value: 'null'}\n    - set: {field: _bags, value: given}\n    - set: {field: who.bag, value: _bags}\n    - require: {condition: who.bag.size > 0 and who.tin.size > 0}\n",
        );
        let kind = &found.kinds[0];
        assert_eq!(kind.fields["bag"].types, BTreeSet::from([FieldType::Null]));
        assert_eq!((kind.fields["bag"].writes, kind.fields["bag"].untyped_writes), (2, 1));
        // Nothing but null reaches the tin, so nothing writes a field in it.
        assert_eq!(kind.read_never_written, ["tin.size"]);
    }

    #[test]
    fn an_if_with_a_branch_that_shows_no_type_writes_the_fields_inside_it() {
        let found = drafted(
            "tools:\n  keep:\n    parameters:\n    - {name: who, resolve: entity}\n    - {name: given}\n    effects:\n    - set: {field: who.bag, value: 'if(who.full, null, given)'}\n    - set: {field: who.tin, value: 'if(who.full, null, 0)'}\n    - require: {condition: who.bag.size > 0 and who.tin.size > 0}\n",
        );
        let kind = &found.kinds[0];
        assert_eq!((kind.fields["bag"].writes, kind.fields["bag"].untyped_writes), (1, 1));
        assert_eq!(kind.fields["tin"].untyped_writes, 0);
        assert!(!kind.read_never_written.contains(&"bag.size".to_owned()), "{:?}", kind.read_never_written);
        assert!(kind.read_never_written.contains(&"tin.size".to_owned()), "{:?}", kind.read_never_written);
    }

    #[test]
    fn a_write_to_an_element_the_tool_picks_may_be_any_named_one() {
        let found = drafted(
            "tools:\n  fill:\n    parameters:\n    - {name: who, resolve: entity}\n    - {name: jar}\n    effects:\n    - increment: {field: 'who.jars.{jar}', amount: '1'}\n    - set: {field: 'who.{jar}', value: '1'}\n    - require: {condition: who.jars.oil > 0 and who.lids.oil > 0}\n",
        );
        assert_eq!(found.kinds[0].read_never_written, ["lids.oil"]);
    }

    #[test]
    fn a_participant_is_read_as_its_record_and_written_as_its_entity() {
        let found = drafted(
            "tools:\n  t:\n    parameters:\n    - {name: player, resolve: participant}\n    - {name: foe, resolve: entity}\n    effects:\n    - require: {condition: player.validation_status == 'validated' and player.data.charm != null and player.mood == 1}\n    - set: {field: player.glow, value: '1'}\n    - set: {field: foe.glow, value: '2'}\n    - require: {condition: foe.glow > 0}\n",
        );
        let names: Vec<&str> = found.kinds.iter().map(|kind| kind.name.as_str()).collect();
        assert_eq!(names, ["foe", PARTICIPANT_KIND]);
        let record = &found.kinds[1];
        assert_eq!(record.holders, ["player (participant_record)"]);
        assert_eq!(record.read_never_written, ["mood"]);
        assert_eq!(found.kinds[0].holders, ["foe", "player"]);
        assert!(found.kinds[0].read_never_written.is_empty());
    }

    #[test]
    fn an_entity_created_with_a_worked_out_id_joins_the_kind_that_reads_its_fields() {
        let found = drafted(
            "tools:\n  open:\n    parameters: []\n    effects:\n    - create_entity:\n        id: _table_id + '.chair'\n        value: {seat: 0, owner: \"'me'\", cushion: true}\n  sit:\n    parameters:\n    - {name: chair, resolve: entity}\n    effects:\n    - require: {condition: chair.seat == 0 and chair.owner != null}\n",
        );
        assert_eq!(found.kinds.len(), 1, "{:?}", found.kinds);
        let kind = &found.kinds[0];
        assert_eq!(kind.holders, ["chair", "created in open"]);
        assert!(kind.read_never_written.is_empty());
        assert_eq!(kind.written_never_read, ["cushion"]);
    }

    #[test]
    fn a_holder_defaulting_to_an_entity_is_that_entitys_kind() {
        let found = drafted(
            "tools:\n  t:\n    parameters:\n    - {name: store, resolve: entity, default: state}\n    effects:\n    - set: {field: store.count, value: '1'}\n    - set: {field: state.flags, value: '[]'}\n    - require: {condition: state.count > 0 and store.flags}\n",
        );
        let names: Vec<&str> = found.kinds.iter().map(|kind| kind.name.as_str()).collect();
        assert_eq!(names, ["state"]);
        assert_eq!(found.kinds[0].holders, ["state", "store"]);
        assert!(found.kinds[0].read_never_written.is_empty());
    }

    #[test]
    fn an_area_step_and_a_variable_name_no_holder() {
        let found = drafted(
            "tools:\n  t:\n    parameters: []\n    effects:\n    - aoe: {filter: hp > 0, do: [{set: {field: _x, value: hp}}]}\n    - set: {field: _y, value: _x.hp}\n",
        );
        assert!(found.holders.is_empty(), "{:?}", found.holders);
    }

    #[test]
    fn definitions_tables_are_typed_from_their_rows() {
        let found = drafted(
            "definition_row_schemas:\n  definitions.charms: {type: object}\ndefinitions:\n  charms:\n    lucky: {weight: 2, glow: bright}\n    dull: {weight: 1.5}\n  charm_names:\n    lucky: Lucky\n",
        );
        let charms = found.tables.iter().find(|table| table.name == "charms").unwrap();
        assert!(charms.row_schema);
        assert_eq!(charms.rows, 2);
        assert_eq!(charms.fields["weight"], (BTreeSet::from([FieldType::Integer, FieldType::Number]), 2));
        assert_eq!(charms.fields["glow"], (BTreeSet::from([FieldType::String]), 1));
        assert_eq!(charms.required().collect::<Vec<_>>(), ["weight"]);
        let names = found.tables.iter().find(|table| table.name == "charm_names").unwrap();
        assert!(!names.row_schema);
        assert_eq!(names.row_types, BTreeSet::from([FieldType::String]));
    }

    #[test]
    fn written_values_show_their_types() {
        let kind = |text: &str| type_of_value(&Data::Str(text.into()));
        assert_eq!(kind("1 + 2"), Some(FieldType::Integer));
        assert_eq!(kind("x + 2"), None);
        assert_eq!(kind("x - 2.5"), None);
        assert_eq!(kind("2 * 1.5"), Some(FieldType::Number));
        assert_eq!(kind("x >= 2"), Some(FieldType::Boolean));
        assert_eq!(kind("'a'"), Some(FieldType::String));
        assert_eq!(kind("len(x)"), Some(FieldType::Integer));
        assert_eq!(kind("joined(x, one(y))"), Some(FieldType::List));
        assert_eq!(kind("text(x)"), Some(FieldType::String));
        assert_eq!(kind("true"), Some(FieldType::Boolean));
        assert_eq!(type_of_value(&Data::Int(3)), Some(FieldType::Integer));
        assert_eq!(kind("if(x, 1, 2) + 1"), Some(FieldType::Integer));
        assert_eq!(kind("if(x, 1, 'a')"), None);
    }

    #[test]
    fn an_if_shows_the_type_of_each_branch() {
        let shown = |text: &str| types_of_value(&Data::Str(text.into()));
        let kinds = |text: &str| shown(text).types;
        assert_eq!(kinds("if(x, 1, 2)"), BTreeSet::from([FieldType::Integer]));
        assert_eq!(kinds("if(x, 1, if(y, 'a', z))"), BTreeSet::from([FieldType::Integer, FieldType::String]));
        assert_eq!(kinds("x.y"), BTreeSet::new());
        let hides = |text: &str| shown(text).hidden;
        assert!(!hides("if(x, 1, 'a')") && !hides("null"));
        assert!(hides("if(x, null, y)") && hides("x.y"));
        // Two types in one write are the disagreement two writes of them are.
        let draft = drafted(
            "tools:\n  t:\n    parameters: [{name: who, type: string, resolve: entity, kind: who}]\n    \
             effects:\n    - set: {field: who.glow, value: \"if(who.lit == true, 1, who.word + 'a')\"}\n",
        );
        let who = &draft.holders["who"];
        assert!(["lit", "word"].iter().all(|field| who.fields[*field].reads == 1), "{who:?}");
        assert_eq!(who.fields["glow"].types.len(), 2);
    }
}
