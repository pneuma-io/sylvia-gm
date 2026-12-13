//! Text to a node graph: libyaml (`libyaml-safer`) scans and parses YAML 1.1 into events, and
//! each written node becomes one [`Node`]. An alias is its anchor's [`NodeId`], so nothing is
//! copied and a caller can measure the graph before anything expands.

use super::error::{At, YamlError};
use libyaml_safer::{ErrorKind, EventData, Parser};
use regex::Regex;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

pub const STR_TAG: &str = "tag:yaml.org,2002:str";
pub const SEQ_TAG: &str = "tag:yaml.org,2002:seq";
pub const MAP_TAG: &str = "tag:yaml.org,2002:map";

/// An index into a [`NodeGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeId(pub usize);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Scalar(String),
    Sequence(Vec<NodeId>),
    Mapping(Vec<(NodeId, NodeId)>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    /// The full tag (`tag:yaml.org,2002:int`), written or resolved.
    pub tag: String,
    pub kind: NodeKind,
    pub at: At,
}

/// The nodes of one document. An alias is the same id as its anchor's node, so the graph can
/// hold cycles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NodeGraph {
    pub nodes: Vec<Node>,
}

impl NodeGraph {
    pub fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }
}

/// A parsed text: its graph and root, `None` for a text with no document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub graph: NodeGraph,
    pub root: Option<NodeId>,
}

/// YAML 1.1's implicit types, in the order they are tried: a plain scalar matching one of these
/// patterns has that type. Authored files rely on them (`yes` is a boolean, `1:30` is 90). The
/// second field holds the characters such a value starts with, `\0` standing for the empty
/// value; the writer resolves values that end with a line break, and only these first characters
/// keep `"\n"` from reading as a null there.
const IMPLICIT: [(&str, &str, &str); 8] = [
    ("bool", "yYnNtTfFoO", r"yes|Yes|YES|no|No|NO|true|True|TRUE|false|False|FALSE|on|On|ON|off|Off|OFF"),
    ("float", "-+0123456789.", IMPLICIT_FLOAT),
    ("int", "-+0123456789", INT_PATTERN),
    ("merge", "<", r"<<"),
    ("null", "~nN\0", r"~|null|Null|NULL|"),
    (
        "timestamp",
        "0123456789",
        r"[0-9][0-9][0-9][0-9]-[0-9][0-9]-[0-9][0-9]|[0-9][0-9][0-9][0-9]-[0-9][0-9]?-[0-9][0-9]?(?:[Tt]|[ \t]+)[0-9][0-9]?:[0-9][0-9]:[0-9][0-9](?:\.[0-9]*)?(?:[ \t]*(?:Z|[-+][0-9][0-9]?(?::[0-9][0-9])?))?",
    ),
    ("value", "=", r"="),
    ("yaml", "!&*", r"!|&|\*"),
];

pub(crate) const IMPLICIT_FLOAT: &str = r"[-+]?(?:[0-9][0-9_]*)\.[0-9_]*(?:[eE][-+][0-9]+)?|\.[0-9][0-9_]*(?:[eE][-+][0-9]+)?|[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])+\.[0-9_]*|[-+]?\.(?:inf|Inf|INF)|\.(?:nan|NaN|NAN)";

pub(crate) const INT_PATTERN: &str = r"[-+]?0b[0-1_]+|[-+]?0[0-7_]+|[-+]?(?:0|[1-9][0-9_]*)|[-+]?0x[0-9a-fA-F_]+|[-+]?[1-9][0-9_]*(?::[0-5]?[0-9])+";

/// A pattern matching the whole value, a final line break allowed.
pub(crate) fn whole(pattern: &str) -> Regex {
    Regex::new(&format!(r"\A(?:{pattern})\n?\z")).expect("static pattern")
}

/// The tag of a plain scalar: its implicit type, else `str`.
pub fn resolve_scalar(value: &str) -> String {
    static RESOLVERS: OnceLock<Vec<(String, &str, Regex)>> = OnceLock::new();
    let resolvers = RESOLVERS.get_or_init(|| {
        IMPLICIT
            .iter()
            .map(|(name, first, pattern)| (format!("tag:yaml.org,2002:{name}"), *first, whole(pattern)))
            .collect()
    });
    let first = value.chars().next().unwrap_or('\0');
    resolvers
        .iter()
        .find(|(_, starts, pattern)| starts.contains(first) && pattern.is_match(value))
        .map_or_else(|| STR_TAG.to_owned(), |(tag, _, _)| tag.clone())
}

/// The one document of `text`; `file` names the file in messages.
pub(crate) fn parse_named(text: &str, file: Option<&str>) -> Result<Document, YamlError> {
    let file: Option<Arc<str>> = file.map(Arc::from);
    let at_mark = |mark: libyaml_safer::Mark| At {
        file: file.clone(),
        line: usize::try_from(mark.line).expect("a line within the text") + 1,
        column: usize::try_from(mark.column).expect("a column within the text") + 1,
    };
    let mut input = text.as_bytes();
    let mut parser = Parser::new();
    parser.set_input_string(&mut input);
    let mut graph = NodeGraph::default();
    let mut anchors: HashMap<String, NodeId> = HashMap::new();
    // Open collections, each with the key waiting for its value.
    let mut open: Vec<(NodeId, Option<NodeId>)> = Vec::new();
    let mut root = None;
    loop {
        let event = parser.parse().map_err(|error| syntax_error(text, &error, &at_mark))?;
        let at = at_mark(event.start_mark);
        let (anchor, node, opens) = match event.data {
            EventData::StreamEnd => return Ok(Document { graph, root }),
            EventData::DocumentStart { .. } if root.is_some() => {
                return Err(YamlError::Syntax(format!(
                    "the text holds more than one YAML document; the second starts at {at}"
                )));
            }
            EventData::StreamStart { .. }
            | EventData::DocumentStart { .. }
            | EventData::DocumentEnd { .. } => continue,
            EventData::SequenceEnd | EventData::MappingEnd => {
                open.pop();
                continue;
            }
            EventData::Alias { anchor } => match anchors.get(&anchor) {
                Some(id) => (None, *id, false),
                None => {
                    return Err(YamlError::Syntax(format!(
                        "alias *{anchor} at {at} has no anchor &{anchor} before it"
                    )))
                }
            },
            EventData::Scalar { anchor, tag, value, plain_implicit, .. } => {
                let tag = match tag {
                    Some(tag) if tag != "!" => tag,
                    _ if plain_implicit => resolve_scalar(&value),
                    _ => STR_TAG.to_owned(),
                };
                (anchor, push(&mut graph, tag, NodeKind::Scalar(value), at), false)
            }
            EventData::SequenceStart { anchor, tag, .. } => {
                let tag = tag.filter(|tag| tag != "!").unwrap_or_else(|| SEQ_TAG.to_owned());
                (anchor, push(&mut graph, tag, NodeKind::Sequence(Vec::new()), at), true)
            }
            EventData::MappingStart { anchor, tag, .. } => {
                let tag = tag.filter(|tag| tag != "!").unwrap_or_else(|| MAP_TAG.to_owned());
                (anchor, push(&mut graph, tag, NodeKind::Mapping(Vec::new()), at), true)
            }
        };
        if let Some(anchor) = anchor {
            if let Some(first) = anchors.get(&anchor) {
                return Err(YamlError::Syntax(format!(
                    "anchor &{anchor} is defined twice, at {} and at {}",
                    graph.node(*first).at,
                    graph.node(node).at
                )));
            }
            anchors.insert(anchor, node);
        }
        match open.last_mut() {
            None => root = Some(node),
            Some((parent, key)) => match (&mut graph.nodes[parent.0].kind, key.take()) {
                (NodeKind::Sequence(items), _) => items.push(node),
                (NodeKind::Mapping(pairs), Some(key)) => pairs.push((key, node)),
                (NodeKind::Mapping(_), None) => *key = Some(node),
                (NodeKind::Scalar(_), _) => unreachable!("only collections are open"),
            },
        }
        if opens {
            open.push((node, None));
        }
    }
}

fn push(graph: &mut NodeGraph, tag: String, kind: NodeKind, at: At) -> NodeId {
    graph.nodes.push(Node { tag, kind, at });
    NodeId(graph.nodes.len() - 1)
}

/// libyaml's refusal, in its own words, with the positions it names.
fn syntax_error(
    text: &str,
    error: &libyaml_safer::Error,
    at: &dyn Fn(libyaml_safer::Mark) -> At,
) -> YamlError {
    if error.kind() == ErrorKind::Reader {
        let (line, column, character) = first_unprintable(text);
        return YamlError::Syntax(format!(
            "character U+{character:04X} is not allowed in YAML at line {line}, column {column}"
        ));
    }
    let mut message = error.problem().to_owned();
    if let Some(mark) = error.problem_mark() {
        message.push_str(&format!(" at {}", at(mark)));
    }
    if let Some(context) = error.context() {
        match error.context_mark() {
            Some(mark) => message.push_str(&format!(" ({context} from {})", at(mark))),
            None => message.push_str(&format!(" ({context})")),
        }
    }
    YamlError::Syntax(message)
}

/// The line, column and code of the first character YAML does not allow (libyaml's
/// `IS_PRINTABLE`: tab, line feed, carriage return, visible ASCII, NEL, and from U+00A0
/// everything but the surrogates, U+FEFF, U+FFFE and U+FFFF).
fn first_unprintable(text: &str) -> (usize, usize, u32) {
    let printable = |c: char| {
        matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{7e}' | '\u{85}' | '\u{a0}'..='\u{d7ff}'
            | '\u{e000}'..='\u{fefe}' | '\u{ff00}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
    };
    let (mut line, mut column) = (1, 1);
    for c in text.chars() {
        if !printable(c) {
            return (line, column, u32::from(c));
        }
        if c == '\n' {
            (line, column) = (line + 1, 1);
        } else {
            column += 1;
        }
    }
    (line, column, 0)
}
