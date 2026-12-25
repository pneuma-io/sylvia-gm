//! Values a rule couldn't work out. The value is empty, the action goes on, and each one is
//! recorded with its rule and the reason. A tool that declares `failed_values: refuse` is refused
//! whole instead: a value of its own or of anything it calls that can't be worked out ends the run,
//! which writes nothing.

use super::context::{holds, ExecutionContext};
use crate::expr::eval::within;
pub use crate::expr::eval::FailedValue;
use crate::expr::parser::Node;
use crate::expr::ExecutionBudget;
use crate::expr::Value;
use crate::ruleset::expression_names::{engine_gives, field_roots, hyphenated_parts, TABLES};
use std::collections::BTreeSet;
use std::sync::Arc;

/// How many different ones an action records.
const RECORDED: usize = 64;

/// The whole run's refusal, when its tool declares `failed_values: refuse` (`refuses`) and `budget`
/// has met a value it couldn't work out since it had met `before` of them.
pub(crate) fn refusal(refuses: bool, budget: &ExecutionBudget, before: u64) -> Option<String> {
    if !refuses || budget.failures.get() == before {
        return None;
    }
    budget.refused_failed_value.set(true);
    Some(format!("A value couldn't be worked out: {}", described(&budget.failed_values.borrow())))
}

/// Each failed value on one line: its rule, its text and the reason.
pub fn described(failed: &[FailedValue]) -> String {
    let one = |failed: &FailedValue| format!("{}: {} ({})", failed.rule, failed.value, failed.reason);
    failed.iter().map(one).collect::<Vec<_>>().join("; ")
}

/// Where in `value`, which is at `path`, `list` itself is: the path of each field that holds it, or of
/// the list it is in.
fn parts_holding(value: &Value, list: &Arc<Vec<Value>>, path: &str, parts: &mut Vec<String>) {
    match value {
        Value::Dict(map) => {
            map.iter().for_each(|(key, item)| parts_holding(item, list, &format!("{path}.{key}"), parts));
        }
        Value::Object(object) => {
            for (key, item) in &object.fields {
                parts_holding(item, list, &format!("{path}.{key}"), parts);
            }
        }
        _ if holds(value, list) => parts.push(path.to_owned()),
        _ => {}
    }
}

impl ExecutionContext<'_> {
    /// Records a value that couldn't be worked out, once for each rule and value.
    pub(crate) fn record_failed_value(&self, value: &str, reason: impl Into<String>) {
        self.budget.failures.set(self.budget.failures.get() + 1);
        let mut failed = self.budget.failed_values.borrow_mut();
        let known = failed.iter().any(|known| known.rule == self.current_tool && known.value == value);
        if !known && failed.len() < RECORDED {
            failed.push(FailedValue {
                rule: self.current_tool.clone(),
                value: value.to_owned(),
                reason: reason.into(),
                felt: true,
            });
        }
    }

    /// Gives the action's own `name` a value. Every step that does goes through here, so a name that
    /// was empty is good again.
    pub(crate) fn give(&mut self, name: impl Into<String>, value: Value) {
        let name = name.into();
        self.budget.given(&name);
        self.vars.insert(name, value);
    }

    /// The action's own `name` asks for `source`, which the called `rule` never set: it is empty and
    /// recorded, and counts once something reads it.
    pub(crate) fn give_unset(&mut self, name: &str, source: &str, rule: &str) {
        let (failures, recorded) = (self.budget.failures.get(), self.budget.failed_values.borrow().len());
        self.record_failed_value(source, format!("'{rule}' never set it"));
        self.budget.puts_off(failures);
        self.budget.failed_values.borrow_mut()[recorded..].iter_mut().for_each(|failed| failed.felt = false);
        self.give(name, Value::None);
        self.mark_empty([name.to_owned()]);
    }

    /// `parts` of the action's own names couldn't be worked out: each counts once something reads it.
    pub(crate) fn mark_empty(&self, parts: impl IntoIterator<Item = String>) {
        self.budget.empty_names.borrow_mut().extend(parts);
    }

    /// `list`, which an action's own name holds, has an item that couldn't be worked out. Every name
    /// that holds the same list is marked, and what the action has already published counts at once.
    pub(crate) fn mark_list(&self, list: &Arc<Vec<Value>>) {
        let mut parts = Vec::new();
        for map in [&self.params, &self.vars, &self.entities] {
            map.iter().for_each(|(name, value)| parts_holding(value, list, name, &mut parts));
        }
        self.mark_empty(parts);
        let mut shown = Vec::new();
        if let Some(published) = &self.extras.published_result {
            parts_holding(published, list, "", &mut shown);
        }
        if !shown.is_empty() {
            self.budget.failures.set(self.budget.failures.get() + 1);
        }
    }

    /// The caller's `name` now holds what a called rule left in `source`, empty parts and all.
    pub(crate) fn hand_over(&self, left_empty: &BTreeSet<String>, source: &str, name: &str) {
        let parts = left_empty.iter().filter(|empty| within(empty, source));
        self.mark_empty(parts.map(|empty| format!("{name}{}", &empty[source.len()..])));
    }

    /// `name` now holds a called rule's result, whose `narrative_hooks` are that rule's narrative names.
    pub(crate) fn hand_over_narrative(&self, left_empty: &BTreeSet<String>, name: &str) {
        let hooks = left_empty.iter().filter_map(|empty| empty.strip_prefix("_narrative_"));
        self.mark_empty(hooks.map(|hook| format!("{name}.narrative_hooks.{hook}")));
    }

    /// What a value that couldn't be worked out stands as: empty, unless the run says otherwise.
    pub(crate) fn stands_as(&self, value: &str) -> Value {
        let rule = self.budget.stands_as.get(&self.current_tool);
        rule.and_then(|values| values.get(value)).map_or(Value::None, |answer| Value::Bool(*answer))
    }

    /// Whether the action has this name: its rule declares it, is passed it, sets it or compares
    /// it, the engine gives it, or the action holds it now.
    fn has_name(&self, name: &str) -> bool {
        self.names.as_ref().is_some_and(|names| names.contains(name))
            || engine_gives(name)
            || self.holds(name)
    }

    fn holds(&self, name: &str) -> bool {
        self.params.contains_key(name) || self.vars.contains_key(name) || self.entities.contains_key(name)
    }

    /// Whether an expression's text is plain text: it reads names, and the action has none of them. A
    /// word with hyphens (`fire-bolt`, `combat-medic`) also parses as a subtraction, and is one only
    /// when each part is a number or a value the action has.
    pub(crate) fn is_plain_text(&self, text: &str, node: &Node) -> bool {
        if let Some(parts) = hyphenated_parts(text) {
            let subtracts = |part: &&str| {
                part.starts_with('_')
                    || part.bytes().all(|digit| digit.is_ascii_digit())
                    || (self.has_name(part) && !TABLES.contains(part))
            };
            return !parts.iter().all(subtracts);
        }
        let mut names = BTreeSet::new();
        field_roots(node, &mut names);
        !names.is_empty() && !names.iter().any(|name| self.has_name(name))
    }

    /// The name a formula reads by itself (`name`, `name.field`) that the action never set.
    pub(crate) fn unset_name(&self, node: &Node) -> Option<String> {
        match node {
            Node::Field(segments) => {
                let (root, _) = segments.first()?;
                let given = self.holds(root) || TABLES.contains(&root.as_str());
                (!given).then(|| root.clone())
            }
            _ => None,
        }
    }
}
