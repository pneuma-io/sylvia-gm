//! Where a finding's path is written: the 1-based line of a path such as
//! `$.tools.attack.effects[3].set.value` in a YAML or JSON text (JSON is read as YAML).
//!
//! A path is a `$`, then `.key` and `[index]` steps. A mapping key may itself hold dots
//! (`definitions.spells`), so at a mapping the longest run of the remaining dotted steps that names
//! one of its keys is taken. When a step names nothing, the line of the deepest node reached is
//! given, so a finding about a missing field points at the object that lacks it.

use sylvia_base::yaml::{self, Document, NodeId, NodeKind};

/// A text's node graph, parsed once for many lookups.
pub struct LineIndex {
    document: Option<Document>,
}

/// One step of a path.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Key(String),
    Index(usize),
}

impl LineIndex {
    /// The index of `text`; a text that doesn't parse gives no lines.
    pub fn new(text: &str) -> Self {
        Self { document: yaml::parse(text).ok() }
    }

    /// The line `path` is written on, or the line of the deepest node it reaches.
    pub fn line(&self, path: &str) -> Option<usize> {
        let document = self.document.as_ref()?;
        let mut node = document.root?;
        let steps = steps(path)?;
        let mut at = 0;
        let mut line = document.graph.node(node).at.line;
        while at < steps.len() {
            match (&document.graph.node(node).kind, &steps[at]) {
                (NodeKind::Sequence(items), Step::Index(index)) => {
                    let Some(item) = items.get(*index) else { break };
                    node = *item;
                    line = document.graph.node(node).at.line;
                    at += 1;
                }
                (NodeKind::Mapping(pairs), Step::Key(_)) => {
                    let Some((key, value, used)) = longest_key(document, pairs, &steps[at..]) else { break };
                    node = value;
                    line = document.graph.node(key).at.line;
                    at += used;
                }
                _ => break,
            }
        }
        Some(line)
    }
}

/// The key of `pairs` that the most leading key steps join to, its value and the steps used.
fn longest_key(
    document: &Document,
    pairs: &[(NodeId, NodeId)],
    steps: &[Step],
) -> Option<(NodeId, NodeId, usize)> {
    let keys: Vec<&str> = steps
        .iter()
        .map_while(|step| if let Step::Key(key) = step { Some(key.as_str()) } else { None })
        .collect();
    (1..=keys.len()).rev().find_map(|used| {
        let wanted = keys[..used].join(".");
        pairs.iter().rev().find_map(|(key, value)| match &document.graph.node(*key).kind {
            NodeKind::Scalar(text) if *text == wanted => Some((*key, *value, used)),
            _ => None,
        })
    })
}

/// The steps of a `$.a.b[2].c` path (the `$.` may be left out), or `None` when it isn't one.
fn steps(path: &str) -> Option<Vec<Step>> {
    let owned;
    let rest = match path.strip_prefix('$') {
        Some(rest) => rest,
        None if path.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') => {
            owned = format!(".{path}");
            owned.as_str()
        }
        None => return None,
    };
    let mut steps = Vec::new();
    let mut chars = rest.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '.' => {
                let mut key = String::new();
                while let Some(&next) = chars.peek() {
                    if next == '.' || next == '[' {
                        break;
                    }
                    key.push(next);
                    chars.next();
                }
                steps.push(Step::Key(key));
            }
            '[' => {
                let mut digits = String::new();
                for next in chars.by_ref() {
                    if next == ']' {
                        break;
                    }
                    digits.push(next);
                }
                steps.push(Step::Index(digits.parse().ok()?));
            }
            _ => return None,
        }
    }
    Some(steps)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "tools:\n  attack:\n    effects:\n    - set:\n        field: a.b\n        value: x\n    - log:\n        message: hi\ndefinitions:\n  definitions.spells:\n    rows: []\n";

    #[test]
    fn a_path_finds_the_line_of_its_last_key() {
        let index = LineIndex::new(TEXT);
        assert_eq!(index.line("$.tools.attack.effects[0].set.value"), Some(6));
        assert_eq!(index.line("$.tools.attack.effects[1].log.message"), Some(8));
        assert_eq!(index.line("$.tools.attack"), Some(2));
    }

    #[test]
    fn a_key_with_dots_is_found_whole() {
        assert_eq!(LineIndex::new(TEXT).line("$.definitions.definitions.spells.rows"), Some(11));
    }

    #[test]
    fn a_missing_step_gives_the_deepest_line_reached() {
        let index = LineIndex::new(TEXT);
        assert_eq!(index.line("$.tools.attack.effects[0].set.missing"), Some(4));
        assert_eq!(index.line("$.tools.attack.effects[9]"), Some(3));
        assert_eq!(index.line("%not a path"), None);
        assert_eq!(index.line("tools.attack.effects[0].set.value"), Some(6), "the $. may be left out");
    }

    #[test]
    fn json_is_read_as_yaml() {
        let json = "{\n  \"tools\": [\n    {\n      \"name\": \"a\"\n    }\n  ]\n}\n";
        assert_eq!(LineIndex::new(json).line("$.tools[0].name"), Some(4));
    }
}
