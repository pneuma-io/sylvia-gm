//! Nodes to values, with YAML 1.1's types and merge keys.
//!
//! A container is recorded before it is filled, so every alias of a node is the same
//! container ([`ObjectId`]) and a document may contain itself.

use super::error::{At, YamlError};
use super::parse::{whole, Document, NodeGraph, NodeId, NodeKind, IMPLICIT_FLOAT, INT_PATTERN};
use super::value::{fresh_float, key_eq, Date, DateTime, Loaded, Object, ObjectId, Value, SHARED_NAN};
use crate::text::INT_RANGE_MESSAGE;
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

/// How a caller reads a document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub keys: Keys,
    /// Build dates and times, binary data, sets, omaps and pairs, which no Sylvia value holds,
    /// instead of refusing them. Configuration and the hand-edited provider settings file set
    /// it, so a value there is refused by the entry holding it and the rest of the file reads.
    pub unread_types: bool,
}

/// Which keys a mapping may have.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Keys {
    /// Any value that can be a key. A repeated key keeps its first place and its last value,
    /// merged keys included, so a mapping's own key overrides a merged one.
    #[default]
    LastWins,
    /// Package runtimes: every key a mapping is written with is unique text (a merge key counts
    /// as `<<`); keys its merges bring follow `LastWins`.
    UniqueWrittenText,
    /// Ruleset sources: every key is unique text once merges apply.
    UniqueText,
}

impl Document {
    /// The document's value; `None` as the root for a text with no document.
    pub fn construct(&self, options: Options) -> Result<Loaded, YamlError> {
        let Some(root) = self.root else { return Ok(Loaded::default()) };
        let mut constructor = Constructor {
            graph: &self.graph,
            options,
            objects: Vec::new(),
            built: HashMap::new(),
            flattened: HashMap::new(),
            flattening: HashSet::new(),
        };
        let root = constructor.value(root)?;
        Ok(Loaded { root: Some(root), objects: constructor.objects })
    }
}

struct Constructor<'g> {
    graph: &'g NodeGraph,
    options: Options,
    objects: Vec<Object>,
    built: HashMap<NodeId, Value>,
    /// Each mapping's pairs with its merges applied.
    flattened: HashMap<NodeId, Vec<(NodeId, NodeId)>>,
    flattening: HashSet<NodeId>,
}

fn value_error(what: impl std::fmt::Display, at: &At) -> YamlError {
    YamlError::Value(format!("{what} at {at}"))
}

/// A tag as a person writes it: `!!int` for YAML's own.
fn short_tag(tag: &str) -> String {
    tag.strip_prefix("tag:yaml.org,2002:").map_or_else(|| tag.to_owned(), |name| format!("!!{name}"))
}

impl Constructor<'_> {
    fn at(&self, node: NodeId) -> &At {
        &self.graph.node(node).at
    }

    fn kind_name(&self, node: NodeId) -> &'static str {
        match self.graph.node(node).kind {
            NodeKind::Scalar(_) => "a scalar",
            NodeKind::Sequence(_) => "a sequence",
            NodeKind::Mapping(_) => "a mapping",
        }
    }

    fn wrong_kind(&self, node: NodeId, needs: &str) -> YamlError {
        let tag = short_tag(&self.graph.node(node).tag);
        value_error(format!("{tag} needs {needs}, not {}", self.kind_name(node)), self.at(node))
    }

    /// A node's value; every alias of it gets the same value.
    fn value(&mut self, node: NodeId) -> Result<Value, YamlError> {
        if let Some(value) = self.built.get(&node) {
            return Ok(value.clone());
        }
        let tag = self.graph.node(node).tag.clone();
        let name = tag.strip_prefix("tag:yaml.org,2002:").unwrap_or("");
        let value = match name {
            "null" => {
                self.scalar(node)?;
                Value::None
            }
            "bool" => self.boolean(node)?,
            "int" => self.integer(node)?,
            "float" => self.float(node)?,
            "str" => Value::Str(self.scalar(node)?),
            "seq" => {
                let NodeKind::Sequence(items) = &self.graph.node(node).kind else {
                    return Err(self.wrong_kind(node, "a sequence"));
                };
                let id = self.start(node, Value::List);
                let items = items.iter().map(|item| self.value(*item)).collect::<Result<_, _>>()?;
                self.objects[id.0] = Object::List(items);
                Value::List(id)
            }
            "map" => {
                self.require_mapping(node)?;
                let id = self.start(node, Value::Dict);
                let pairs = self.mapping(node)?;
                self.objects[id.0] = Object::Dict(pairs);
                Value::Dict(id)
            }
            "timestamp" | "binary" | "set" | "omap" | "pairs" if !self.options.unread_types => {
                let what = match name {
                    "timestamp" => "a date or time (timestamp)",
                    "binary" => "binary data",
                    "set" => "a set",
                    "omap" => "an ordered map (omap)",
                    _ => "a list of pairs",
                };
                return Err(YamlError::Value(format!(
                    "Sylvia does not read {what} from YAML (at {}); quote the value to keep it as text",
                    self.at(node)
                )));
            }
            "timestamp" => self.timestamp(node)?,
            "binary" => self.binary(node)?,
            "set" => {
                self.require_mapping(node)?;
                let id = self.start(node, Value::Set);
                let keys = self.mapping(node)?.into_iter().map(|(key, _)| key).collect();
                self.objects[id.0] = Object::Set(keys);
                Value::Set(id)
            }
            "omap" | "pairs" => {
                let NodeKind::Sequence(items) = &self.graph.node(node).kind else {
                    return Err(self.wrong_kind(node, "a sequence of one-entry mappings"));
                };
                let id = self.start(node, Value::List);
                let mut entries = Vec::new();
                for item in items {
                    match &self.graph.node(*item).kind {
                        NodeKind::Mapping(pairs) if pairs.len() == 1 => {
                            let (key, value) = pairs[0];
                            entries.push(Value::Tuple(vec![self.value(key)?, self.value(value)?]));
                        }
                        _ => {
                            let tag = short_tag(&tag);
                            return Err(value_error(
                                format!("each item of {tag} must be a mapping with one entry"),
                                self.at(*item),
                            ));
                        }
                    }
                }
                self.objects[id.0] = Object::List(entries);
                Value::List(id)
            }
            _ => return Err(value_error(format!("unknown tag {}", short_tag(&tag)), self.at(node))),
        };
        self.built.insert(node, value.clone());
        Ok(value)
    }

    /// Record an empty container for `node` before it is filled.
    fn start(&mut self, node: NodeId, value: fn(ObjectId) -> Value) -> ObjectId {
        let id = ObjectId(self.objects.len());
        self.objects.push(Object::Empty);
        self.built.insert(node, value(id));
        id
    }

    fn require_mapping(&self, node: NodeId) -> Result<(), YamlError> {
        match self.graph.node(node).kind {
            NodeKind::Mapping(_) => Ok(()),
            _ => Err(self.wrong_kind(node, "a mapping")),
        }
    }

    /// A key's value: a `=` key is the text `=`.
    fn key(&mut self, node: NodeId) -> Result<Value, YamlError> {
        if self.graph.node(node).tag == "tag:yaml.org,2002:value" {
            let text = Value::Str(self.scalar(node)?);
            self.built.insert(node, text.clone());
            return Ok(text);
        }
        self.value(node)
    }

    /// A scalar's text; a mapping with a `=` key stands for that key's value.
    fn scalar(&self, node: NodeId) -> Result<String, YamlError> {
        match &self.graph.node(node).kind {
            NodeKind::Scalar(text) => Ok(text.clone()),
            NodeKind::Mapping(pairs) => {
                match pairs.iter().find(|(key, _)| self.graph.node(*key).tag == "tag:yaml.org,2002:value") {
                    Some((_, value)) => self.scalar(*value),
                    None => Err(self.wrong_kind(node, "a scalar")),
                }
            }
            NodeKind::Sequence(_) => Err(self.wrong_kind(node, "a scalar")),
        }
    }

    /// A mapping's pairs under the caller's [`Keys`].
    fn mapping(&mut self, node: NodeId) -> Result<Vec<(Value, Value)>, YamlError> {
        let pairs = self.flatten(node)?;
        let mut out: Vec<(Value, Value)> = Vec::new();
        for (key_node, value_node) in pairs {
            let key = self.key(key_node)?;
            let value = self.value(value_node)?;
            if self.options.keys == Keys::UniqueText {
                let Value::Str(text) = &key else { return Err(self.key_refused(key_node, None)) };
                if out.iter().any(|(seen, _)| seen == &key) {
                    return Err(self.key_refused(key_node, Some(text)));
                }
                out.push((key, value));
                continue;
            }
            if !key.hashable() {
                return Err(value_error("a sequence or mapping can't be a key", self.at(key_node)));
            }
            match out.iter_mut().find(|(seen, _)| key_eq(seen, &key)) {
                Some(slot) => slot.1 = value,
                None => out.push((key, value)),
            }
        }
        Ok(out)
    }

    /// A key the caller's [`Keys`] refuse: a repeated text (`Some`) or one that is not text.
    fn key_refused(&self, node: NodeId, repeated: Option<&str>) -> YamlError {
        let at = self.at(node);
        let what = match repeated {
            Some(text) => format!("the key `{text}` at {at} is repeated"),
            None => format!("the key at {at} is not text"),
        };
        YamlError::Value(format!("{what}; every key here must be unique text"))
    }

    /// A mapping's pairs with each `<<` replaced by the pairs it merges, in front of the
    /// mapping's own (so its own keys win). A list of merges gives priority to the earlier ones.
    fn flatten(&mut self, node: NodeId) -> Result<Vec<(NodeId, NodeId)>, YamlError> {
        if let Some(pairs) = self.flattened.get(&node) {
            return Ok(pairs.clone());
        }
        let NodeKind::Mapping(written) = &self.graph.node(node).kind else {
            unreachable!("only mappings are flattened")
        };
        let written = written.clone();
        let is_merge = |graph: &NodeGraph, key: NodeId| graph.node(key).tag == "tag:yaml.org,2002:merge";
        if !self.flattening.insert(node) {
            // A mapping that merges itself: the merge adds nothing.
            return Ok(written.into_iter().filter(|(key, _)| !is_merge(self.graph, *key)).collect());
        }
        if self.options.keys == Keys::UniqueWrittenText {
            let mut seen: Vec<String> = Vec::new();
            for (key_node, _) in &written {
                // A `=` key is a value marker, not written text.
                let key = match self.graph.node(*key_node).tag.as_str() {
                    "tag:yaml.org,2002:merge" => Value::Str("<<".into()),
                    "tag:yaml.org,2002:value" => return Err(self.key_refused(*key_node, None)),
                    _ => self.value(*key_node)?,
                };
                match key {
                    Value::Str(text) if seen.contains(&text) => {
                        return Err(self.key_refused(*key_node, Some(&text)));
                    }
                    Value::Str(text) => seen.push(text),
                    _ => return Err(self.key_refused(*key_node, None)),
                }
            }
        }
        let (mut merged, mut own) = (Vec::new(), Vec::new());
        for (key, value) in written {
            if !is_merge(self.graph, key) {
                own.push((key, value));
                continue;
            }
            match &self.graph.node(value).kind {
                NodeKind::Mapping(_) => merged.extend(self.flatten(value)?),
                NodeKind::Sequence(sources) => {
                    let mut lists = Vec::new();
                    for source in sources.clone() {
                        if !matches!(self.graph.node(source).kind, NodeKind::Mapping(_)) {
                            return Err(value_error(
                                format!("`<<` merges mappings, not {}", self.kind_name(source)),
                                self.at(source),
                            ));
                        }
                        lists.push(self.flatten(source)?);
                    }
                    merged.extend(lists.into_iter().rev().flatten());
                }
                NodeKind::Scalar(_) => {
                    return Err(value_error(
                        "`<<` merges a mapping or a list of mappings, not a scalar",
                        self.at(value),
                    ))
                }
            }
        }
        merged.extend(own);
        self.flattening.remove(&node);
        self.flattened.insert(node, merged.clone());
        Ok(merged)
    }

    fn boolean(&self, node: NodeId) -> Result<Value, YamlError> {
        let text = self.scalar(node)?;
        match text.to_lowercase().as_str() {
            "yes" | "true" | "on" => Ok(Value::Bool(true)),
            "no" | "false" | "off" => Ok(Value::Bool(false)),
            _ => Err(value_error(format!("`{text}` is not a boolean"), self.at(node))),
        }
    }

    /// An integer as YAML 1.1 writes one: decimal, `0b`, `0x`, a leading-`0` octal or base 60
    /// (`1:30`), with `_` between digits.
    fn integer(&self, node: NodeId) -> Result<Value, YamlError> {
        static INT: OnceLock<Regex> = OnceLock::new();
        let text = self.scalar(node)?;
        if !INT.get_or_init(|| whole(INT_PATTERN)).is_match(&text) {
            return Err(value_error(format!("`{text}` is not an integer"), self.at(node)));
        }
        let digits = text.trim_end_matches('\n').replace('_', "");
        let (negative, digits) = match digits.strip_prefix('-') {
            Some(rest) => (true, rest),
            None => (false, digits.strip_prefix('+').unwrap_or(&digits)),
        };
        let range = || YamlError::Value(INT_RANGE_MESSAGE.into());
        let radix = |digits: &str, base: u32| i128::from_str_radix(digits, base).map_err(|_| range());
        let magnitude = if let Some(rest) = digits.strip_prefix("0b") {
            radix(rest, 2)?
        } else if let Some(rest) = digits.strip_prefix("0x") {
            radix(rest, 16)?
        } else if digits.contains(':') {
            let mut total: i128 = 0;
            for part in digits.split(':') {
                total = total
                    .checked_mul(60)
                    .and_then(|t| t.checked_add(radix(part, 10).ok()?))
                    .ok_or_else(range)?;
            }
            total
        } else if digits.len() > 1 && digits.starts_with('0') {
            radix(digits, 8)?
        } else {
            radix(digits, 10)?
        };
        let signed = if negative { -magnitude } else { magnitude };
        i64::try_from(signed).map(Value::Int).map_err(|_| range())
    }

    /// A float as YAML 1.1 writes one (`1.5`, `1.0e+5`, `.inf`, `.nan`, base 60 `1:30.5`), in any
    /// letter case; an explicit `!!float` may also be written as a decimal integer.
    fn float(&self, node: NodeId) -> Result<Value, YamlError> {
        static FLOAT: OnceLock<(Regex, Regex)> = OnceLock::new();
        let (float, decimal) =
            FLOAT.get_or_init(|| (whole(IMPLICIT_FLOAT), whole(r"[-+]?[0-9][0-9_]*(?::[0-5]?[0-9])*")));
        let written = self.scalar(node)?;
        let text = written.to_lowercase();
        if !float.is_match(&text) && !decimal.is_match(&text) {
            return Err(value_error(format!("`{written}` is not a number"), self.at(node)));
        }
        let text = text.trim_end_matches('\n').replace('_', "");
        let (sign, value) = match text.strip_prefix('-') {
            Some(rest) => (-1.0, rest),
            None => (1.0, text.strip_prefix('+').unwrap_or(&text)),
        };
        match value {
            ".inf" => return Ok(Value::Float(sign * f64::INFINITY)),
            // One shared NaN, so `.nan` keys are equal.
            ".nan" => return Ok(Value::Float(SHARED_NAN)),
            _ => {}
        }
        let parse = |part: &str| {
            part.parse::<f64>()
                .map_err(|_| value_error(format!("`{written}` is not a number"), self.at(node)))
        };
        if !value.contains(':') {
            return Ok(Value::Float(fresh_float(sign * parse(value)?)));
        }
        // Base 60: the place value stays exact while it fits, converted to a float per product.
        let (mut exact, mut base, mut total) = (Some(1u128), 1.0f64, 0.0f64);
        for part in value.split(':').rev() {
            total += parse(part)? * base;
            exact = exact.and_then(|b| b.checked_mul(60));
            base = exact.map_or(base * 60.0, |b| b as f64);
        }
        Ok(Value::Float(fresh_float(sign * total)))
    }

    fn binary(&self, node: NodeId) -> Result<Value, YamlError> {
        let text = self.scalar(node)?;
        let not_base64 =
            |why: String| value_error(format!("!!binary needs base64 text: {why}"), self.at(node));
        if let Some(c) = text.chars().find(|c| !c.is_ascii()) {
            return Err(not_base64(format!("`{c}` is not a base64 character")));
        }
        crate::b64::a2b_base64(text.as_bytes(), false).map(Value::Bytes).map_err(not_base64)
    }

    /// A date (`2001-12-14`) or a date and time, naive or with a UTC offset.
    fn timestamp(&self, node: NodeId) -> Result<Value, YamlError> {
        static PATTERN: OnceLock<Regex> = OnceLock::new();
        let text = self.scalar(node)?;
        let pattern = PATTERN.get_or_init(|| {
            Regex::new(
                r"^(?P<year>[0-9]{4})-(?P<month>[0-9]{1,2})-(?P<day>[0-9]{1,2})(?:(?:[Tt]|[ \t]+)(?P<hour>[0-9]{1,2}):(?P<minute>[0-9]{2}):(?P<second>[0-9]{2})(?:\.(?P<fraction>[0-9]*))?(?:[ \t]*(?P<tz>Z|(?P<tz_sign>[-+])(?P<tz_hour>[0-9]{1,2})(?::(?P<tz_minute>[0-9]{2}))?))?)?\n?\z",
            )
            .expect("static pattern")
        });
        let invalid =
            |why: &str| value_error(format!("`{text}` is not a valid date or time: {why}"), self.at(node));
        let Some(fields) = pattern.captures(&text) else {
            return Err(invalid("write it as 2001-12-14 or 2001-12-14 21:59:43"));
        };
        let number = |name: &str| fields.name(name).map_or(0, |m| m.as_str().parse::<i64>().unwrap_or(0));
        let (year, month, day) = (number("year"), number("month"), number("day"));
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let days = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 if leap => 29,
            2 => 28,
            _ => return Err(invalid("the month must be 1 to 12")),
        };
        if year == 0 {
            return Err(invalid("the year must be 1 to 9999"));
        }
        if !(1..=days).contains(&day) {
            return Err(invalid("that month has no such day"));
        }
        let date = Date { year: year as i32, month: month as u32, day: day as u32 };
        if fields.name("hour").is_none() {
            return Ok(Value::Date(date));
        }
        let (hour, minute, second) = (number("hour"), number("minute"), number("second"));
        if hour > 23 || minute > 59 || second > 59 {
            return Err(invalid("the time must be 00:00:00 to 23:59:59"));
        }
        let microsecond = fields.name("fraction").map_or(0, |m| {
            let digits: String = m.as_str().chars().chain(std::iter::repeat('0')).take(6).collect();
            digits.parse::<u32>().unwrap_or(0)
        });
        let offset_seconds = match fields.name("tz_sign") {
            Some(sign) => {
                let offset = number("tz_hour") * 3600 + number("tz_minute") * 60;
                if offset >= 86_400 {
                    return Err(invalid("the UTC offset must be under 24 hours"));
                }
                Some(if sign.as_str() == "-" { -offset } else { offset } as i32)
            }
            None => fields.name("tz").map(|_| 0),
        };
        Ok(Value::DateTime(DateTime {
            date,
            hour: hour as u32,
            minute: minute as u32,
            second: second as u32,
            microsecond,
            offset_seconds,
        }))
    }
}
