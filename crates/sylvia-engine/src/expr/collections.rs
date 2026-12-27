//! Bounded operations on package-declared cards, pieces and ordered collections.

use super::compare::sorted;
use super::eval::ExecutionBudget;
use super::value::{py_eq, Dict, Value};
use crate::error::{int_range_error, EngineError};
use crate::json_sum::{sum_numbers, JsonNumber};
use indexmap::IndexMap;
use std::sync::Arc;

pub const LIMIT: usize = 1024;

fn value_error(message: &str) -> EngineError {
    EngineError::value(message)
}

/// A list or tuple of at most [`LIMIT`] items, copied.
pub fn collection(value: &Value) -> Result<Vec<Value>, EngineError> {
    match value.sequence() {
        Some(items) if items.len() <= LIMIT => Ok(items.to_vec()),
        _ => Err(value_error("A bounded sequence is required")),
    }
}

pub fn indices(stop: &Value) -> Result<Value, EngineError> {
    match stop {
        Value::Int(count) if (0..=1024).contains(count) => {
            Ok(Value::list((0..*count).map(Value::Int).collect()))
        }
        _ => Err(value_error("Sequence length is outside its bound")),
    }
}

/// The slice `[start:stop]` bounds for a sequence of `len` items.
fn slice_bounds(len: usize, start: i64, stop: i64) -> (usize, usize) {
    let len = i64::try_from(len).expect("bounded length");
    let clamp = |index: i64| {
        let index = if index < 0 { index.saturating_add(len) } else { index };
        usize::try_from(index.clamp(0, len)).expect("clamped")
    };
    let (start, stop) = (clamp(start), clamp(stop));
    (start, stop.max(start))
}

pub fn portion(value: &Value, start: &Value, stop: &Value) -> Result<Value, EngineError> {
    let (Value::Int(start), Value::Int(stop)) = (start, stop) else {
        return Err(value_error("Sequence offsets must be integers"));
    };
    let items = collection(value)?;
    let (from, to) = slice_bounds(items.len(), *start, *stop);
    Ok(Value::list(items[from..to].to_vec()))
}

pub fn joined(first: &Value, second: &Value) -> Result<Value, EngineError> {
    let mut items = collection(first)?;
    items.extend(collection(second)?);
    if items.len() > LIMIT {
        return Err(value_error("Combined sequence exceeds its bound"));
    }
    Ok(Value::list(items))
}

pub fn replaced(value: &Value, index: &Value, item: &Value) -> Result<Value, EngineError> {
    let mut items = collection(value)?;
    let slot = match index {
        Value::Int(index) => usize::try_from(*index).ok().filter(|slot| *slot < items.len()),
        _ => None,
    };
    let Some(slot) = slot else {
        return Err(value_error("Sequence index is outside its bound"));
    };
    items[slot] = item.clone();
    Ok(Value::list(items))
}

/// Remove each item once, the first equal one.
pub fn without(value: &Value, removed: &Value) -> Result<Value, EngineError> {
    let mut items = collection(value)?;
    for item in collection(removed)? {
        let Some(position) = items.iter().position(|candidate| py_eq(candidate, &item)) else {
            return Err(value_error("Removed item is not present"));
        };
        items.remove(position);
    }
    Ok(Value::list(items))
}

pub fn occurrences(value: &Value, item: &Value) -> Result<Value, EngineError> {
    let count = collection(value)?.iter().filter(|candidate| py_eq(candidate, item)).count();
    Ok(Value::Int(i64::try_from(count).expect("bounded count")))
}

pub fn text(value: &Value) -> Result<Value, EngineError> {
    match value {
        Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_) => {
            let text = value.to_str();
            if text.chars().count() > 256 {
                return Err(value_error("A bounded scalar is required"));
            }
            Ok(Value::str(text))
        }
        _ => Err(value_error("A bounded scalar is required")),
    }
}

/// The sum of ints and floats (not bools).
pub fn total(value: &Value) -> Result<Value, EngineError> {
    let items = collection(value)?;
    let mut numbers = Vec::with_capacity(items.len());
    for item in &items {
        numbers.push(match item {
            Value::Int(int) => JsonNumber::Int(i128::from(*int)),
            Value::Float(float) => JsonNumber::Float(*float),
            _ => return Err(value_error("Numeric sequence required")),
        });
    }
    match sum_numbers(numbers) {
        JsonNumber::Int(int) => i64::try_from(int).map(Value::Int).map_err(|_| int_range_error()),
        JsonNumber::Float(float) => Ok(Value::Float(float)),
    }
}

/// The records of `list` whose `key` equals `value`, in the list's order. A null `list` has none,
/// and an item that isn't a record is passed over.
fn records_with(list: &Value, key: &str, value: &Value) -> Result<Vec<Arc<Dict>>, EngineError> {
    if matches!(list, Value::None) {
        return Ok(Vec::new());
    }
    let matching = collection(list)?.into_iter().filter_map(|item| match item {
        Value::Dict(record) if record.get(key).is_some_and(|held| py_eq(held, value)) => Some(record),
        _ => None,
    });
    Ok(matching.collect())
}

fn named_by_text<'a>(key: &'a Value, field: &'a Value) -> Result<(&'a str, &'a str), EngineError> {
    match (key, field) {
        (Value::Str(key), Value::Str(field)) => Ok((key, field)),
        _ => Err(value_error("A record's key and field are named by text")),
    }
}

/// `field` of the first record in `list` whose `key` equals `value`. `default` when `list` is null,
/// no record matches or the matching one has no such field.
pub fn lookup(
    list: &Value,
    key: &Value,
    value: &Value,
    field: &Value,
    default: &Value,
) -> Result<Value, EngineError> {
    let (key, field) = named_by_text(key, field)?;
    let found = records_with(list, key, value)?;
    Ok(found.first().and_then(|record| record.get(field)).unwrap_or(default).clone())
}

/// `field` of every record in `list` whose `key` equals `value`, in the list's order. A matching
/// record without the field gives nothing, and a null `list` gives an empty list.
pub fn lookup_all(list: &Value, key: &Value, value: &Value, field: &Value) -> Result<Value, EngineError> {
    let (key, field) = named_by_text(key, field)?;
    let found = records_with(list, key, value)?;
    Ok(Value::list(found.iter().filter_map(|record| record.get(field).cloned()).collect()))
}

pub fn one(value: &Value) -> Value {
    Value::list(vec![value.clone()])
}

pub fn ordered(value: &Value) -> Result<Value, EngineError> {
    Ok(Value::list(sorted(&collection(value)?)?))
}

/// A pattern item: an int or a string (not a bool).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Identity {
    Int(i64),
    Str(String),
}

fn identity(value: &Value) -> Option<Identity> {
    match value {
        Value::Int(int) => Some(Identity::Int(*int)),
        Value::Str(text) => Some(Identity::Str(text.to_string())),
        _ => None,
    }
}

/// A multiset in insertion order.
type Counter = IndexMap<Identity, i64>;

fn counter(items: &[Identity]) -> Counter {
    let mut counts = Counter::new();
    for item in items {
        *counts.entry(item.clone()).or_insert(0) += 1;
    }
    counts
}

/// `remaining - pattern`: positive differences only, in `remaining`'s order.
fn subtract(remaining: &Counter, pattern: &Counter) -> Counter {
    remaining
        .iter()
        .filter_map(|(key, count)| {
            let left = count - pattern.get(key).copied().unwrap_or(0);
            (left > 0).then(|| (key.clone(), left))
        })
        .collect()
}

struct Search<'a> {
    candidates: Vec<(i64, Counter)>,
    found: Vec<Vec<i64>>,
    work: usize,
    budget: Option<&'a ExecutionBudget>,
}

impl Search<'_> {
    fn visit(&mut self, remaining: &Counter, pending: &[i64], chosen: &[i64]) -> Result<(), EngineError> {
        self.work += 1;
        if let Some(budget) = self.budget {
            budget.consume_operation()?;
        }
        if self.work > 16384 || self.found.len() > 256 {
            return Err(value_error("Pattern search exceeds its bound"));
        }
        if pending.is_empty() {
            if remaining.values().all(|count| *count <= 0) {
                let mut row = chosen.to_vec();
                row.sort_unstable();
                self.found.push(row);
            }
            return Ok(());
        }
        if remaining.values().sum::<i64>() != pending.iter().sum::<i64>() {
            return Ok(());
        }
        let size = pending[0];
        let first = if pending.iter().all(|p| *p == size) {
            remaining.iter().find(|(_, count)| **count > 0).map(|(key, _)| key.clone())
        } else {
            None
        };
        for index in 0..self.candidates.len() {
            let (candidate, pattern) = &self.candidates[index];
            if pattern.values().sum::<i64>() != size
                || pattern.iter().any(|(key, n)| remaining.get(key).copied().unwrap_or(0) < *n)
            {
                continue;
            }
            if first.as_ref().is_some_and(|first| !pattern.contains_key(first)) {
                continue;
            }
            let next = subtract(remaining, pattern);
            let mut path = chosen.to_vec();
            path.push(*candidate);
            self.visit(&next, &pending[1..], &path)?;
        }
        Ok(())
    }
}

/// Every exact cover of the items by the declared patterns, as sorted lists of pattern indices,
/// in first-found order, without repeats.
pub fn partitions(
    items: &Value,
    patterns: &Value,
    sizes: &Value,
    budget: Option<&ExecutionBudget>,
) -> Result<Value, EngineError> {
    let values = collection(items)?;
    let rows = collection(patterns)?;
    let required = collection(sizes)?;
    if values.len() > 32 || rows.len() > 128 || required.len() > 8 {
        return Err(value_error("Pattern partition exceeds its bound"));
    }
    let Some(identities) = values.iter().map(identity).collect::<Option<Vec<_>>>() else {
        return Err(value_error("Pattern items must be scalar identities"));
    };
    let mut pending = Vec::with_capacity(required.len());
    for size in &required {
        match size {
            Value::Int(size) if (1..=8).contains(size) => pending.push(*size),
            _ => return Err(value_error("Pattern sizes must be positive bounded integers")),
        }
    }
    let mut candidates = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let pattern = collection(row)?;
        let identities = pattern.iter().map(identity).collect::<Option<Vec<_>>>();
        let Some(identities) = identities.filter(|ids| !ids.is_empty()) else {
            return Err(value_error("Invalid pattern"));
        };
        candidates.push((i64::try_from(index).expect("bounded"), counter(&identities)));
    }
    let mut search = Search { candidates, found: Vec::new(), work: 0, budget };
    search.visit(&counter(&identities), &pending, &[])?;
    let mut seen: Vec<Vec<i64>> = Vec::new();
    for row in search.found {
        if !seen.contains(&row) {
            seen.push(row);
        }
    }
    Ok(Value::list(
        seen.into_iter().map(|row| Value::list(row.into_iter().map(Value::Int).collect())).collect(),
    ))
}

/// The items of `universe` that, added to `items`, leave some exact cover.
pub fn completions(
    items: &Value,
    patterns: &Value,
    sizes: &Value,
    universe: &Value,
    budget: Option<&ExecutionBudget>,
) -> Result<Value, EngineError> {
    let values = collection(items)?;
    let candidates = collection(universe)?;
    if candidates.len() > 128 {
        return Err(value_error("Completion universe exceeds its bound"));
    }
    let mut out = Vec::new();
    for item in candidates {
        let mut extended = values.clone();
        extended.push(item.clone());
        if partitions(&Value::list(extended), patterns, sizes, budget)?.truthy() {
            out.push(item);
        }
    }
    Ok(Value::list(out))
}
