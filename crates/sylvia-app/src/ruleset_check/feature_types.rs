//! What type a value of the features section is, as far as the way it is written shows: a literal's,
//! an expression's whose form decides it, or a name's whose declaration says it. Each branch of an
//! `if` is a value of its own. What isn't known is never a mistake.

use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_engine::expr::parse_expression;
use sylvia_engine::expr::parser::{Function, Literal, Node};
use sylvia_engine::ruleset::character_features::{Combine, Given, GivenType};
use sylvia_engine::ruleset::state_draft::{field_path, type_of_node, FieldType};
use sylvia_engine::ruleset::state_kinds::{Declarations, Root, Shape};

pub(super) const TEXTS: &[FieldType] = &[FieldType::String];
pub(super) const NUMBERS: &[FieldType] = &[FieldType::Integer, FieldType::Number];
pub(super) const LISTS: &[FieldType] = &[FieldType::List];
const TRUTHS: &[FieldType] = &[FieldType::Boolean];
const OBJECTS: &[FieldType] = &[FieldType::Object];
const EVERY: &[FieldType] = &[
    FieldType::Boolean,
    FieldType::Integer,
    FieldType::Number,
    FieldType::String,
    FieldType::List,
    FieldType::Object,
];

/// What is known of a name an expression reads.
pub(super) enum Known<'a> {
    Types(Vec<FieldType>),
    /// It is read by the state its kind declares.
    State(Root),
    Shape(&'a Shape),
}

pub(super) type Names<'a> = BTreeMap<&'a str, Known<'a>>;

/// One value a written value may come to.
pub(super) struct Shown {
    types: BTreeSet<FieldType>,
    /// The text it is, when it is written out.
    pub text: Option<String>,
    /// The one name it reads, when it is no more than that.
    pub name: Option<String>,
}

impl Shown {
    fn of(kind: Option<FieldType>) -> Self {
        Self { types: kind.into_iter().collect(), text: None, name: None }
    }

    /// What it is, in an author's words, when that is none of `fits`. Null fits everywhere.
    pub(super) fn unfit(&self, fits: &[FieldType]) -> Option<&'static str> {
        let mut types = self.types.iter().filter(|kind| **kind != FieldType::Null).peekable();
        let first = **types.peek()?;
        types.all(|kind| !fits.contains(kind)).then(|| words(first))
    }
}

/// A type in an author's words.
pub(super) const fn words(kind: FieldType) -> &'static str {
    match kind {
        FieldType::Boolean => "true or false",
        FieldType::Integer | FieldType::Number => "a number",
        FieldType::String => "a text",
        FieldType::List => "a list",
        FieldType::Object => "an object",
        FieldType::Null => "nothing",
    }
}

/// The types a change that combines this way takes.
pub(super) const fn taken(combine: Combine) -> &'static [FieldType] {
    match combine {
        Combine::Any => TRUTHS,
        Combine::Sum | Combine::Highest | Combine::Lowest => NUMBERS,
        Combine::List => EVERY,
    }
}

/// The types a moment's given value may be.
pub(super) const fn given(given: &Given) -> &'static [FieldType] {
    match given {
        Given::OneOf(_) | Given::Type(GivenType::Text) => TEXTS,
        Given::Type(GivenType::Number) => NUMBERS,
        Given::Type(GivenType::Boolean) => TRUTHS,
        Given::Type(GivenType::List) => LISTS,
        Given::Type(GivenType::Object) => OBJECTS,
    }
}

/// The types a tool's input declared as `kind` may be.
pub(super) fn of_input(kind: &str) -> &'static [FieldType] {
    match kind {
        "string" | "enum" | "entity_id" | "participant_id" => TEXTS,
        "integer" | "number" => NUMBERS,
        "boolean" => TRUTHS,
        _ => &[],
    }
}

/// The values `value` may come to, by what is known of `names`.
pub(super) fn shown(value: &Json, names: &Names<'_>, declarations: &Declarations) -> Vec<Shown> {
    let kind = match value {
        Json::String(text) => {
            let mut out = Vec::new();
            if let Ok(node) = parse_expression(text) {
                branches(&node, names, declarations, &mut out);
            }
            return out;
        }
        Json::Null => FieldType::Null,
        Json::Bool(_) => FieldType::Boolean,
        Json::Number(_) => FieldType::Number,
        Json::Array(_) => FieldType::List,
        Json::Object(_) => FieldType::Object,
    };
    vec![Shown::of(Some(kind))]
}

fn branches(node: &Node, names: &Names<'_>, declarations: &Declarations, out: &mut Vec<Shown>) {
    let mut each = |nodes: &[Node]| {
        for node in nodes {
            branches(node, names, declarations, out);
        }
    };
    match node {
        Node::Call(Function::If, arguments) => each(&arguments[1..]),
        Node::Call(Function::ValueOr, arguments) => each(arguments),
        Node::Literal(Literal::Str(text)) => {
            out.push(Shown { text: Some(text.clone()), ..Shown::of(Some(FieldType::String)) });
        }
        Node::Field(_) => {
            let Some((root, field)) = field_path(node) else { return };
            let types = match names.get(root.as_str()) {
                Some(Known::Types(types)) if field.is_empty() => types.iter().copied().collect(),
                Some(Known::State(root)) => {
                    declarations.shape_at(root, &field).map(types_of).unwrap_or_default()
                }
                Some(Known::Shape(shape)) => shape.at(&field).map(types_of).unwrap_or_default(),
                _ => BTreeSet::new(),
            };
            out.push(Shown { types, text: None, name: field.is_empty().then_some(root) });
        }
        other => out.push(Shown::of(type_of_node(other))),
    }
}

fn types_of(shape: &Shape) -> BTreeSet<FieldType> {
    [&[FieldType::Null], EVERY]
        .concat()
        .into_iter()
        .filter(|kind| shape.types.contains(kind.name()))
        .collect()
}

/// The declaration of one row of the list `text` reads.
pub(super) fn row<'a>(text: &str, names: &Names<'a>, declarations: &'a Declarations) -> Option<&'a Shape> {
    let (root, field) = field_path(&parse_expression(text).ok()?)?;
    let Known::State(root) = names.get(root.as_str())? else { return None };
    declarations.shape_at(root, &field)?.items.as_deref()
}
