//! `yaml/constructor.py`: `BaseConstructor` and `SafeConstructor`, nodes to Python values.
//!
//! Python builds containers in two steps: the empty list, dict or set is created and recorded
//! first, and filled later (a generator resumed after the rest of the document, or at once for a
//! "deep" construction). That order decides which object an alias gets and which error is raised
//! first, so it is kept: [`Constructor`] queues the same fills and runs them in Python's order.
//!
//! The loader subclasses Sylvia defines override `construct_document`, `flatten_mapping` or
//! `construct_mapping`. [`Hooks`] holds those overrides as functions; each receives the
//! constructor and can call the base behaviour (`base_*`) as Python calls `super()`.

use super::compose::{Node, NodeGraph, NodeId, NodeKind, STR_TAG};
use super::error::{Mark, MarkedError, MarkedKind, YamlError};
use super::value::{fresh_float, key_eq, Loaded, Object, ObjectId, Value, SHARED_NAN};
use crate::pystr::{self, repr, IntParseError};
use std::collections::{HashMap, HashSet};

type ConstructResult<T> = Result<T, YamlError>;

/// A `construct_document(node)` override.
pub type DocumentHook = fn(&mut Constructor, NodeId) -> Result<Option<Value>, YamlError>;
/// A `flatten_mapping(node)` override.
pub type FlattenHook = fn(&mut Constructor, NodeId) -> Result<(), YamlError>;
/// A `construct_mapping(node, deep)` override.
pub type MappingHook = fn(&mut Constructor, NodeId, bool) -> Result<Vec<(Value, Value)>, YamlError>;

/// Overrides of the `SafeConstructor` methods a Python loader subclass replaces. `None` keeps
/// the base behaviour.
#[derive(Clone, Copy, Default)]
pub struct Hooks {
    /// `construct_document(node)`. The bounded loaders check the node graph first, then call
    /// [`Constructor::base_construct_document`].
    pub construct_document: Option<DocumentHook>,
    /// `flatten_mapping(node)`. Call [`Constructor::base_flatten_mapping`] for `super()`.
    pub flatten_mapping: Option<FlattenHook>,
    /// `construct_mapping(node, deep)`, returning the mapping's pairs in order (Python's dict
    /// with later duplicate keys replacing earlier values). Call
    /// [`Constructor::base_construct_mapping`] for `super()`.
    pub construct_mapping: Option<MappingHook>,
}

#[derive(Debug, Clone, Copy)]
enum Fill {
    Seq(NodeId, ObjectId),
    Map(NodeId, ObjectId),
}

/// One document's construction (`SafeConstructor` state).
pub struct Constructor<'g> {
    /// The composed graph; `flatten_mapping` changes it, as Python's does.
    pub graph: &'g mut NodeGraph,
    objects: Vec<Object>,
    constructed: HashMap<NodeId, Value>,
    recursive: HashSet<NodeId>,
    pending: Vec<Fill>,
    deep: bool,
    hooks: Hooks,
    /// Per-node flags a hook can use, as Python hooks set attributes on nodes (for example
    /// `_unique_keys_checked`).
    pub flagged: HashSet<NodeId>,
}

fn constructor_error(
    context: Option<&str>,
    context_mark: Option<Mark>,
    problem: String,
    problem_mark: Mark,
) -> YamlError {
    YamlError::Marked(MarkedError::new(
        MarkedKind::Constructor,
        context.map(str::to_owned),
        context_mark,
        problem,
        Some(problem_mark),
    ))
}

impl<'g> Constructor<'g> {
    /// A constructor over a composed graph.
    pub fn new(graph: &'g mut NodeGraph, hooks: Hooks) -> Self {
        Self {
            graph,
            objects: Vec::new(),
            constructed: HashMap::new(),
            recursive: HashSet::new(),
            pending: Vec::new(),
            deep: false,
            hooks,
            flagged: HashSet::new(),
        }
    }

    /// The containers built so far.
    pub fn into_objects(self) -> Vec<Object> {
        self.objects
    }

    /// A container built so far.
    pub fn object(&self, id: ObjectId) -> &Object {
        &self.objects[id.0]
    }

    fn node(&self, id: NodeId) -> &Node {
        self.graph.node(id)
    }

    /// `construct_document(node)`, through the hook when one is set.
    pub fn construct_document(&mut self, root: NodeId) -> ConstructResult<Option<Value>> {
        match self.hooks.construct_document {
            Some(hook) => hook(self, root),
            None => self.base_construct_document(root),
        }
    }

    /// `BaseConstructor.construct_document`.
    pub fn base_construct_document(&mut self, root: NodeId) -> ConstructResult<Option<Value>> {
        let data = self.construct_object(root, false)?;
        while !self.pending.is_empty() {
            let fills = std::mem::take(&mut self.pending);
            for fill in fills {
                self.run_fill(fill)?;
            }
        }
        self.constructed.clear();
        self.recursive.clear();
        self.deep = false;
        Ok(Some(data))
    }

    /// `construct_object(node, deep)`.
    pub fn construct_object(&mut self, node: NodeId, deep: bool) -> ConstructResult<Value> {
        if let Some(value) = self.constructed.get(&node) {
            return Ok(value.clone());
        }
        let old_deep = self.deep;
        if deep {
            self.deep = true;
        }
        if self.recursive.contains(&node) {
            return Err(constructor_error(
                None,
                None,
                "found unconstructable recursive node".into(),
                self.node(node).start_mark.clone(),
            ));
        }
        self.recursive.insert(node);
        let tag = self.node(node).tag.clone();
        let data = match tag.as_str() {
            "tag:yaml.org,2002:null" => {
                self.construct_scalar(node)?;
                Value::None
            }
            "tag:yaml.org,2002:bool" => self.construct_yaml_bool(node)?,
            "tag:yaml.org,2002:int" => self.construct_yaml_int(node)?,
            "tag:yaml.org,2002:float" => self.construct_yaml_float(node)?,
            "tag:yaml.org,2002:str" => Value::Str(self.construct_scalar(node)?),
            // No Sylvia value holds these YAML 1.1 types: refused, never guessed at.
            "tag:yaml.org,2002:timestamp"
            | "tag:yaml.org,2002:binary"
            | "tag:yaml.org,2002:set"
            | "tag:yaml.org,2002:omap"
            | "tag:yaml.org,2002:pairs" => {
                let kind = match tag.rsplit(':').next() {
                    Some("timestamp") => "a date or time (timestamp)",
                    Some("binary") => "binary data",
                    Some("set") => "a set",
                    Some("omap") => "an ordered map (omap)",
                    _ => "a list of pairs",
                };
                return Err(constructor_error(
                    None,
                    None,
                    format!("Sylvia does not read {kind} from YAML; quote the value to keep it as text"),
                    self.node(node).start_mark.clone(),
                ));
            }
            "tag:yaml.org,2002:seq" => self.start_fill(node, Object::List(Vec::new()), Fill::Seq)?,
            "tag:yaml.org,2002:map" => self.start_fill(node, Object::Dict(Vec::new()), Fill::Map)?,
            other => {
                return Err(constructor_error(
                    None,
                    None,
                    format!("could not determine a constructor for the tag {}", repr(other)),
                    self.node(node).start_mark.clone(),
                ))
            }
        };
        self.constructed.insert(node, data.clone());
        self.recursive.remove(&node);
        if deep {
            self.deep = old_deep;
        }
        Ok(data)
    }

    /// The first step of a generator constructor: create the empty container, then fill it now
    /// (deep) or later.
    fn start_fill(
        &mut self,
        node: NodeId,
        empty: Object,
        fill: fn(NodeId, ObjectId) -> Fill,
    ) -> ConstructResult<Value> {
        let id = ObjectId(self.objects.len());
        let value = match &empty {
            Object::Set(_) => Value::Set(id),
            Object::Dict(_) => Value::Dict(id),
            _ => Value::List(id),
        };
        self.objects.push(empty);
        let task = fill(node, id);
        if self.deep {
            // Python resumes the generator at once, before `constructed_objects` records the
            // container, so an alias back to it is still a recursive node.
            self.run_fill(task)?;
        } else {
            self.pending.push(task);
        }
        Ok(value)
    }

    fn run_fill(&mut self, fill: Fill) -> ConstructResult<()> {
        match fill {
            Fill::Seq(node, id) => {
                let items = self.construct_sequence(node, false)?;
                self.objects[id.0] = Object::List(items);
            }
            Fill::Map(node, id) => {
                let pairs = self.construct_mapping(node, false)?;
                self.objects[id.0] = Object::Dict(pairs);
            }
        }
        Ok(())
    }

    /// `SafeConstructor.construct_scalar`: a scalar's text, or a mapping's `=` value.
    pub fn construct_scalar(&mut self, node: NodeId) -> ConstructResult<String> {
        if let NodeKind::Mapping(pairs) = self.node(node).kind.clone() {
            for (key, value) in pairs {
                if self.node(key).tag == "tag:yaml.org,2002:value" {
                    return self.construct_scalar(value);
                }
            }
        }
        match &self.node(node).kind {
            NodeKind::Scalar(value) => Ok(value.clone()),
            _ => Err(constructor_error(
                None,
                None,
                format!("expected a scalar node, but found {}", self.node(node).id()),
                self.node(node).start_mark.clone(),
            )),
        }
    }

    /// `BaseConstructor.construct_sequence`.
    pub fn construct_sequence(&mut self, node: NodeId, deep: bool) -> ConstructResult<Vec<Value>> {
        let NodeKind::Sequence(items) = self.node(node).kind.clone() else {
            return Err(constructor_error(
                None,
                None,
                format!("expected a sequence node, but found {}", self.node(node).id()),
                self.node(node).start_mark.clone(),
            ));
        };
        items.into_iter().map(|item| self.construct_object(item, deep)).collect()
    }

    /// `construct_mapping(node, deep)`, through the hook when one is set.
    pub fn construct_mapping(&mut self, node: NodeId, deep: bool) -> ConstructResult<Vec<(Value, Value)>> {
        match self.hooks.construct_mapping {
            Some(hook) => hook(self, node, deep),
            None => self.base_construct_mapping(node, deep),
        }
    }

    /// `SafeConstructor.construct_mapping`: flatten merges, then build the dict.
    pub fn base_construct_mapping(
        &mut self,
        node: NodeId,
        deep: bool,
    ) -> ConstructResult<Vec<(Value, Value)>> {
        if matches!(self.node(node).kind, NodeKind::Mapping(_)) {
            self.flatten_mapping(node)?;
        }
        let NodeKind::Mapping(pairs) = self.node(node).kind.clone() else {
            return Err(constructor_error(
                None,
                None,
                format!("expected a mapping node, but found {}", self.node(node).id()),
                self.node(node).start_mark.clone(),
            ));
        };
        let mut mapping: Vec<(Value, Value)> = Vec::new();
        for (key_node, value_node) in pairs {
            let key = self.construct_object(key_node, deep)?;
            if !key.hashable() {
                return Err(constructor_error(
                    Some("while constructing a mapping"),
                    Some(self.node(node).start_mark.clone()),
                    "found unhashable key".into(),
                    self.node(key_node).start_mark.clone(),
                ));
            }
            let value = self.construct_object(value_node, deep)?;
            match mapping.iter_mut().find(|(existing, _)| key_eq(existing, &key)) {
                Some(slot) => slot.1 = value,
                None => mapping.push((key, value)),
            }
        }
        Ok(mapping)
    }

    /// `BaseConstructor.construct_pairs`: every pair in order, duplicates kept.
    pub fn construct_pairs(&mut self, node: NodeId, deep: bool) -> ConstructResult<Vec<(Value, Value)>> {
        let NodeKind::Mapping(pairs) = self.node(node).kind.clone() else {
            return Err(constructor_error(
                None,
                None,
                format!("expected a mapping node, but found {}", self.node(node).id()),
                self.node(node).start_mark.clone(),
            ));
        };
        let mut out = Vec::new();
        for (key_node, value_node) in pairs {
            let key = self.construct_object(key_node, deep)?;
            let value = self.construct_object(value_node, deep)?;
            out.push((key, value));
        }
        Ok(out)
    }

    /// `flatten_mapping(node)`, through the hook when one is set.
    pub fn flatten_mapping(&mut self, node: NodeId) -> ConstructResult<()> {
        match self.hooks.flatten_mapping {
            Some(hook) => hook(self, node),
            None => self.base_flatten_mapping(node),
        }
    }

    /// `SafeConstructor.flatten_mapping`: move `<<` merges in front of the mapping's own keys.
    pub fn base_flatten_mapping(&mut self, node: NodeId) -> ConstructResult<()> {
        // A hook can pass any node; Python then unpacks the first item of `node.value`.
        match &self.node(node).kind {
            NodeKind::Scalar(text) if !text.is_empty() => {
                // `node.value[0]` is the first character, a one-character str.
                return Err(YamlError::python(
                    "ValueError",
                    "not enough values to unpack (expected 2, got 1)",
                ));
            }
            NodeKind::Sequence(items) if !items.is_empty() => {
                let class = match self.node(items[0]).kind {
                    NodeKind::Scalar(_) => "ScalarNode",
                    NodeKind::Sequence(_) => "SequenceNode",
                    NodeKind::Mapping(_) => "MappingNode",
                };
                return Err(YamlError::python(
                    "TypeError",
                    format!("cannot unpack non-iterable {class} object"),
                ));
            }
            NodeKind::Scalar(_) | NodeKind::Sequence(_) => return Ok(()),
            NodeKind::Mapping(_) => {}
        }
        let mut merge: Vec<(NodeId, NodeId)> = Vec::new();
        let mut index = 0;
        while let NodeKind::Mapping(pairs) = &self.node(node).kind {
            if index >= pairs.len() {
                break;
            }
            let (key_node, value_node) = pairs[index];
            let key_tag = self.node(key_node).tag.clone();
            if key_tag == "tag:yaml.org,2002:merge" {
                if let NodeKind::Mapping(pairs) = &mut self.graph.node_mut(node).kind {
                    pairs.remove(index);
                }
                match self.node(value_node).kind.clone() {
                    NodeKind::Mapping(_) => {
                        self.flatten_mapping(value_node)?;
                        if let NodeKind::Mapping(pairs) = &self.node(value_node).kind {
                            merge.extend(pairs.iter().copied());
                        }
                    }
                    NodeKind::Sequence(subnodes) => {
                        let mut submerge = Vec::new();
                        for subnode in subnodes {
                            if !matches!(self.node(subnode).kind, NodeKind::Mapping(_)) {
                                return Err(constructor_error(
                                    Some("while constructing a mapping"),
                                    Some(self.node(node).start_mark.clone()),
                                    format!(
                                        "expected a mapping for merging, but found {}",
                                        self.node(subnode).id()
                                    ),
                                    self.node(subnode).start_mark.clone(),
                                ));
                            }
                            self.flatten_mapping(subnode)?;
                            if let NodeKind::Mapping(pairs) = &self.node(subnode).kind {
                                submerge.push(pairs.clone());
                            }
                        }
                        submerge.reverse();
                        for pairs in submerge {
                            merge.extend(pairs);
                        }
                    }
                    NodeKind::Scalar(_) => {
                        return Err(constructor_error(
                            Some("while constructing a mapping"),
                            Some(self.node(node).start_mark.clone()),
                            format!(
                                "expected a mapping or list of mappings for merging, but found {}",
                                self.node(value_node).id()
                            ),
                            self.node(value_node).start_mark.clone(),
                        ))
                    }
                }
            } else if key_tag == "tag:yaml.org,2002:value" {
                self.graph.node_mut(key_node).tag = STR_TAG.to_owned();
                index += 1;
            } else {
                index += 1;
            }
        }
        if !merge.is_empty() {
            if let NodeKind::Mapping(pairs) = &mut self.graph.node_mut(node).kind {
                merge.append(pairs);
                *pairs = merge;
            }
        }
        Ok(())
    }

    fn construct_yaml_bool(&mut self, node: NodeId) -> ConstructResult<Value> {
        let value = self.construct_scalar(node)?;
        match value.to_lowercase().as_str() {
            "yes" | "true" | "on" => Ok(Value::Bool(true)),
            "no" | "false" | "off" => Ok(Value::Bool(false)),
            other => Err(YamlError::python("KeyError", repr(other))),
        }
    }

    fn construct_yaml_int(&mut self, node: NodeId) -> ConstructResult<Value> {
        let text = self.construct_scalar(node)?.replace('_', "");
        let index_error = || YamlError::python("IndexError", "string index out of range");
        let mut chars = text.chars();
        let first = chars.next().ok_or_else(index_error)?;
        let negative = first == '-';
        let value: String = if first == '+' || first == '-' { chars.collect() } else { text.clone() };
        if value == "0" {
            return Ok(Value::Int(0));
        }
        let leading = value.chars().next().ok_or_else(index_error)?;
        // Magnitudes are computed in i128 so that -2**63 fits; the result must fit i64.
        let magnitude: i128 = if let Some(rest) = value.strip_prefix("0b") {
            int_with_base(rest, 2)?
        } else if let Some(rest) = value.strip_prefix("0x") {
            int_with_base(rest, 16)?
        } else if leading == '0' {
            int_with_base(&value, 8)?
        } else if value.contains(':') {
            let mut digits = Vec::new();
            for part in value.split(':') {
                digits.push(int_with_base(part, 10)?);
            }
            digits.reverse();
            let (mut base, mut total) = (1i128, 0i128);
            for (place, digit) in digits.into_iter().enumerate() {
                if place > 0 {
                    base = base.checked_mul(60).ok_or_else(int_refusal)?;
                }
                total = digit
                    .checked_mul(base)
                    .and_then(|term| total.checked_add(term))
                    .ok_or_else(int_refusal)?;
            }
            total
        } else {
            int_with_base(&value, 10)?
        };
        let signed = if negative { magnitude.checked_neg().ok_or_else(int_refusal)? } else { magnitude };
        i64::try_from(signed).map(Value::Int).map_err(|_| int_refusal())
    }

    fn construct_yaml_float(&mut self, node: NodeId) -> ConstructResult<Value> {
        let text = self.construct_scalar(node)?.replace('_', "").to_lowercase();
        let mut chars = text.chars();
        let first =
            chars.next().ok_or_else(|| YamlError::python("IndexError", "string index out of range"))?;
        let sign = if first == '-' { -1.0 } else { 1.0 };
        let value: String = if first == '+' || first == '-' { chars.collect() } else { text.clone() };
        if value == ".inf" {
            return Ok(Value::Float(sign * f64::INFINITY));
        }
        if value == ".nan" {
            // SafeConstructor.nan_value: one shared object, so `.nan` keys are equal.
            return Ok(Value::Float(SHARED_NAN));
        }
        let float = |part: &str| {
            pystr::parse_float(part).map_err(|error| YamlError::python("ValueError", error.to_string()))
        };
        if value.contains(':') {
            let mut digits = Vec::new();
            for part in value.split(':') {
                digits.push(float(part)?);
            }
            digits.reverse();
            // Python's base stays an exact int, converted to float for each product.
            let (mut exact, mut base, mut total) = (Some(1u128), 1.0f64, 0.0f64);
            for digit in digits {
                total += digit * base;
                exact = exact.and_then(|b| b.checked_mul(60));
                base = exact.map_or(base * 60.0, |b| b as f64);
            }
            return Ok(Value::Float(fresh_float(sign * total)));
        }
        Ok(Value::Float(fresh_float(sign * float(&value)?)))
    }
}

fn int_refusal() -> YamlError {
    YamlError::python("ValueError", pystr::INT_RANGE_MESSAGE)
}

/// `int(text, base)` as CPython parses a `str`: other scripts' decimal digits and whitespace
/// become ASCII first, then surrounding whitespace, one sign, the base's own prefix (`0b`, `0o`,
/// `0x`, with one underscore after it), and single underscores between digits. A result beyond
/// the signed 64-bit range is refused (`differences.md` row 5), with room for `-2**63`.
fn int_with_base(text: &str, base: u32) -> ConstructResult<i128> {
    if base == 10 {
        return match pystr::parse_int(text) {
            Ok(value) => Ok(i128::from(value)),
            // 2**63 itself, which only fits once the caller negates it.
            Err(IntParseError::OutOfRange { negative: false })
                if text.starts_with(|c: char| c.is_ascii_digit()) =>
            {
                match pystr::parse_int(&format!("-{text}")) {
                    Ok(value) => Ok(-i128::from(value)),
                    Err(_) => Err(int_refusal()),
                }
            }
            Err(IntParseError::OutOfRange { .. }) => Err(int_refusal()),
            Err(IntParseError::Invalid(error)) => Err(YamlError::python("ValueError", error.to_string())),
        };
    }
    let invalid = || {
        YamlError::python(
            "ValueError",
            format!("invalid literal for int() with base {base}: {}", pystr::repr_200(text)),
        )
    };
    let ascii: String = text
        .chars()
        .map(|c| {
            if c.is_ascii() {
                c
            } else if pystr::is_space(c) {
                ' '
            } else if let Some(value) = pystr::decimal(c) {
                char::from_digit(value, 10).unwrap_or('?')
            } else {
                '?'
            }
        })
        .collect();
    let trimmed = ascii.trim_matches(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r'));
    let (negative, rest) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let prefix = match base {
        2 => ["0b", "0B"],
        8 => ["0o", "0O"],
        _ => ["0x", "0X"],
    };
    let digits = match prefix.iter().find_map(|p| rest.strip_prefix(p)) {
        Some(digits) => digits.strip_prefix('_').unwrap_or(digits),
        None => rest,
    };
    if digits.is_empty() || digits.starts_with('_') || digits.ends_with('_') || digits.contains("__") {
        return Err(invalid());
    }
    let mut value: i128 = 0;
    for character in digits.chars().filter(|c| *c != '_') {
        let digit = character.to_digit(base).ok_or_else(invalid)?;
        value = value
            .checked_mul(i128::from(base))
            .and_then(|v| v.checked_add(i128::from(digit)))
            .ok_or_else(int_refusal)?;
    }
    Ok(if negative { -value } else { value })
}

/// Construct a composed document with the given hooks.
pub fn construct(composed: &mut super::compose::Composed, hooks: Hooks) -> ConstructResult<Loaded> {
    let Some(root) = composed.root else { return Ok(Loaded::default()) };
    let mut constructor = Constructor::new(&mut composed.graph, hooks);
    let root_value = constructor.construct_document(root)?;
    Ok(Loaded { root: root_value, objects: constructor.into_objects() })
}
