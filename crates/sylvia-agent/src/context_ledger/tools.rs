//! The ledger's tool lists: one tool list for the session, brought up to date by name; the
//! deferred catalog and its appended tool changes; the callable-tools record; and the
//! fingerprints a request's tools are observed by.

use super::wire::{canonical_json, sha};
use super::{Deferral, CALLABLE_LABEL, JOURNAL_KIND, TOOL_CHANGE_BLOCKS, TOOL_CHANGE_CLASS};
use crate::tool_loader::{function_of, mechanic_tool, reader_tool, tool_name};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use sylvia_base::json::{self, Dump};
use sylvia_base::JsonMap;
use sylvia_domain::json_read::same_value;

/// The stable prefix's roles and contents.
pub fn prefix_fingerprint(stable: &[JsonMap]) -> String {
    let projected: Vec<Json> = stable
        .iter()
        .map(|message| {
            let mut entry = JsonMap::new();
            entry.insert("role".into(), message.get("role").cloned().unwrap_or(Json::Null));
            entry.insert("content".into(), message.get("content").cloned().unwrap_or(Json::Null));
            Json::Object(entry)
        })
        .collect();
    sha(&canonical_json(&Json::Array(projected)))
}

/// The tool list as sent, order-sensitive.
pub fn tools_fingerprint(tools: Option<&[JsonMap]>) -> String {
    let tools: Vec<Json> = tools.unwrap_or_default().iter().cloned().map(Json::Object).collect();
    sha(&json::dumps(&Json::Array(tools), Dump::WIRE.ascii(false)))
}

/// The tool set as full definitions, order-insensitive (sorted by name, then by its canonical
/// JSON). Claude binds a thinking block to the set of tools, so a reordering is not a change but
/// an added, removed or reworded tool is.
pub fn toolset_fingerprint(tools: Option<&[JsonMap]>) -> String {
    let mut ordered: Vec<(String, String, Json)> = tools
        .unwrap_or_default()
        .iter()
        .map(|tool| {
            (tool_name(tool), canonical_json(&Json::Object(tool.clone())), Json::Object(tool.clone()))
        })
        .collect();
    ordered.sort_by(|a, b| (&a.0, &a.1).cmp(&(&b.0, &b.1)));
    sha(&canonical_json(&Json::Array(ordered.into_iter().map(|(_, _, tool)| tool).collect())))
}

/// What [`merged_tool_list`] answers: the list, the tools added and the tools replaced.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergedTools {
    pub merged: Vec<JsonMap>,
    pub added: Vec<JsonMap>,
    pub replaced: Vec<JsonMap>,
}

/// The tools already sent, brought up to date by `offered`. A tool is identified by its name: one
/// not yet sent is added at the end; one offered with a different definition is replaced at its
/// position.
pub fn merged_tool_list(sent: &[JsonMap], offered: Option<&[JsonMap]>) -> MergedTools {
    let mut merged: Vec<JsonMap> = sent.to_vec();
    // A repeated name keeps its last position.
    let mut position: HashMap<String, usize> =
        merged.iter().enumerate().map(|(index, tool)| (tool_name(tool), index)).collect();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut added = Vec::new();
    let mut replaced = Vec::new();
    for tool in offered.unwrap_or_default() {
        let name = tool_name(tool);
        if name.is_empty() || !seen.insert(name.clone()) {
            continue;
        }
        match position.get(&name) {
            None => {
                position.insert(name, merged.len());
                merged.push(tool.clone());
                added.push(tool.clone());
            }
            Some(&index)
                if !same_value(&Json::Object(merged[index].clone()), &Json::Object(tool.clone())) =>
            {
                merged[index] = tool.clone();
                replaced.push(tool.clone());
            }
            Some(_) => {}
        }
    }
    MergedTools { merged, added, replaced }
}

/// A tool definition with every mapping's keys sorted, the bytes a saved copy reloads to.
pub fn canonical_tool(tool: &JsonMap) -> JsonMap {
    match json::loads(&canonical_json(&Json::Object(tool.clone()))) {
        Ok(Json::Object(map)) => map,
        _ => unreachable!("canonical JSON of a mapping reloads as one"),
    }
}

/// The mappings of a saved list, else none.
fn tool_definitions(value: Option<&Json>) -> Vec<JsonMap> {
    match value {
        Some(Json::Array(items)) => items.iter().filter_map(Json::as_object).cloned().collect(),
        _ => Vec::new(),
    }
}

/// Saved evidence of `kind`, not an export stub that stands for none.
pub fn saved(record: &Json, kind: &str) -> bool {
    match record {
        Json::Object(record) => {
            record.get("kind").and_then(Json::as_str) == Some(kind)
                && record.get("omitted_from_export") != Some(&Json::Bool(true))
        }
        _ => false,
    }
}

/// The tool list this session's journal records say was last sent, in first-sent order. Each
/// record's additions and replacements are replayed in order, so a reopened session sends exactly
/// the list it last sent.
pub fn saved_tool_list(records: &[Json], context_owner: Option<&Json>) -> Vec<JsonMap> {
    let mut tools: Vec<JsonMap> = Vec::new();
    for record in records {
        if !saved(record, JOURNAL_KIND) {
            continue;
        }
        if let Some(owner) = context_owner {
            if !same_value(record.get("context_owner").unwrap_or(&Json::Null), owner) {
                continue;
            }
        }
        let mut changes = tool_definitions(record.get("tools_added"));
        changes.extend(tool_definitions(record.get("tools_replaced")));
        if !changes.is_empty() {
            tools = merged_tool_list(&tools, Some(&changes)).merged;
        }
    }
    tools
}

/// Which of the listed tools can be called at this step, in the shorter of two forms.
pub fn callable_record(sent: &[JsonMap], offered: Option<&[JsonMap]>) -> String {
    let listed: Vec<String> = sent.iter().map(tool_name).collect();
    let allowed: BTreeSet<String> = offered.unwrap_or_default().iter().map(tool_name).collect();
    let mut can: Vec<&str> =
        listed.iter().filter(|name| allowed.contains(*name)).map(String::as_str).collect();
    let mut cannot: Vec<&str> =
        listed.iter().filter(|name| !allowed.contains(*name)).map(String::as_str).collect();
    can.sort();
    cannot.sort();
    let head =
        format!("{CALLABLE_LABEL} (application control, not player speech; the latest record with this label applies): ");
    if cannot.is_empty() {
        return format!("{head}every tool listed in this request can be called at this step.");
    }
    if can.is_empty() {
        return format!(
            "{head}no tool can be called at this step. Reply without a tool call; a tool call now is refused."
        );
    }
    if can.len() <= cannot.len() {
        return format!(
            "{head}at this step only these listed tools can be called: {}. A call to any other tool is refused.",
            can.join(", ")
        );
    }
    format!(
        "{head}at this step every listed tool can be called except: {}. A call to one of those is refused.",
        cannot.join(", ")
    )
}

/// The listed tool names and the ones callable now, both sorted, as [`callable_record`] reads
/// them from the names of the tools sent and offered.
pub fn callable_names(sent: &[String], offered: Option<&[String]>) -> (Vec<String>, Vec<String>) {
    let mut listed: Vec<String> = sent.to_vec();
    let allowed: BTreeSet<&String> = offered.unwrap_or_default().iter().collect();
    listed.sort();
    listed.dedup();
    let callable = listed.iter().filter(|name| allowed.contains(name)).cloned().collect();
    (listed, callable)
}

/// Whether [`callable_record`] names the callable tools themselves ("only these listed tools"),
/// so its meaning holds whatever else the request lists.
pub fn names_only_the_callable(listed: &[String], callable: &[String]) -> bool {
    !callable.is_empty() && callable.len() < listed.len() && callable.len() <= listed.len() - callable.len()
}

/// What a callable-tools record says, kept on its journal entry (`v`, never sent) so a later
/// record can be sent as a change to it.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CallableView {
    /// The hash of the listed names.
    pub listed: String,
    /// The names callable now, as the model sees them.
    pub callable: Vec<String>,
    /// Whether the record names only the callable tools, so its meaning survives a longer list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only: bool,
    /// The current argument choices by tool, when the record carries them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub choices: Option<BTreeMap<String, Json>>,
}

impl CallableView {
    pub fn new(
        listed: &[String],
        callable: &[String],
        choices: Option<BTreeMap<String, Json>>,
        only: bool,
    ) -> Self {
        Self {
            listed: sha(&canonical_json(&Json::from(listed.to_vec()))),
            callable: callable.to_vec(),
            only,
            choices,
        }
    }

    /// The view a journal entry keeps; `None` for an entry without one (a journal saved before
    /// views were kept) or one that can't be read.
    pub fn of_entry(value: Option<&Json>) -> Option<Self> {
        serde_json::from_value(value?.clone()).ok()
    }

    pub fn to_json(&self) -> Json {
        serde_json::to_value(self).unwrap_or(Json::Null)
    }
}

/// Where a change record says what it changes: the record with this label just before it, a
/// full record or another change, as Claude Code's own notices of tools becoming available or
/// unavailable build on each other. The stand-in models read it as a model would.
pub const CALLABLE_CHANGE_NOTE: &str =
    "a change to the previous record with this label, which otherwise still applies";
/// The names a change record adds, up to the sentence's full stop.
pub const CALLABLE_ADDED: &str = "now also callable: ";
/// The names a change record withdraws, up to the sentence's full stop.
pub const CALLABLE_REMOVED: &str = "No longer callable: ";

/// The callable-tools record as a change to `base` (the view of the previous record with this
/// label in this journal generation), or `None` when the full record must be sent: no base, a
/// different tool list where the last full record says "every listed tool" (a newly listed tool
/// would read as callable), nothing callable now, no difference to name, or a change no shorter
/// than `full`.
pub fn callable_change_record(
    base: Option<&CallableView>,
    view: &CallableView,
    full: &str,
) -> Option<String> {
    let base = base?;
    if !base.only && base.listed != view.listed {
        return None;
    }
    let before: BTreeSet<&String> = base.callable.iter().collect();
    let now: BTreeSet<&String> = view.callable.iter().collect();
    if now.is_empty() {
        return None;
    }
    let added: Vec<&str> = now.difference(&before).map(|name| name.as_str()).collect();
    let removed: Vec<&str> = before.difference(&now).map(|name| name.as_str()).collect();
    let mut choices: BTreeMap<String, Json> = BTreeMap::new();
    if let (Some(before), Some(now)) = (&base.choices, &view.choices) {
        for (tool, value) in now {
            if before.get(tool).is_none_or(|old| !same_value(old, value)) {
                choices.insert(tool.clone(), value.clone());
            }
        }
        for tool in before.keys() {
            if !now.contains_key(tool) {
                choices.insert(tool.clone(), Json::Null);
            }
        }
    } else if base.choices.is_some() != view.choices.is_some() {
        return None;
    }
    if added.is_empty() && removed.is_empty() && choices.is_empty() {
        return None;
    }
    let mut text =
        format!("{CALLABLE_LABEL} (application control, not player speech; {CALLABLE_CHANGE_NOTE}):");
    if !added.is_empty() {
        text.push_str(&format!(" {CALLABLE_ADDED}{}.", added.join(", ")));
    }
    if !removed.is_empty() {
        text.push_str(&format!(" {CALLABLE_REMOVED}{}.", removed.join(", ")));
    }
    if !choices.is_empty() {
        text.push_str(&format!(
            " Argument choices changed since that record (null: no choices now): {}",
            json::dumps(&Json::from_iter(choices), Dump::CANONICAL)
        ));
    }
    (text.len() < full.len()).then_some(text)
}

/// The declared catalog: `core` in full and every other tool deferred to the provider or, with
/// the loader, left out and reached through the one generic mechanic tool, declared last after
/// the argument reader (unless the catalog already has a tool of the reader's name).
pub fn deferred_definitions(fixed: &[JsonMap], core: &BTreeSet<String>, deferral: Deferral) -> Vec<JsonMap> {
    let mut declared: Vec<JsonMap> = Vec::new();
    for tool in fixed {
        if core.contains(&tool_name(tool)) {
            declared.push(tool.clone());
        } else if deferral == Deferral::Native {
            let mut deferred = tool.clone();
            deferred.insert("defer_loading".into(), Json::Bool(true));
            declared.push(deferred);
        }
    }
    if deferral == Deferral::Loader {
        let reader = reader_tool();
        if !declared.iter().any(|tool| tool_name(tool) == tool_name(&reader)) {
            declared.push(reader);
        }
        let mut mechanic = mechanic_tool();
        let narration =
            crate::provider_session::tools::tool_alias(&crate::stateless_mcp::listing::narrate_tool());
        if declared.iter().any(|tool| tool_name(tool) == narration) {
            mechanic["function"]["parameters"]["properties"]["narrate"] =
                crate::fixed_tool_projection::loader_text("mechanic_narration").clone();
        }
        declared.push(mechanic);
    }
    declared
}

/// The share of a model's effective context window the whole catalog may take for a session to be
/// sent it in full rather than through Sylvia's loader.
pub const FIXED_ROOM_PERCENT: i64 = 10;

/// Whether a session that would use Sylvia's loader by default needs it. The whole catalog (`fixed`) is sent instead when its definitions estimate under
/// [`FIXED_ROOM_PERCENT`] of the effective `window`, or no larger than the loader's own declared
/// surface (a small Ruleset's catalog can be both). An unknown window has no room to spare.
/// `estimate` counts a value's tokens.
pub fn loader_for_room(
    fixed: &[JsonMap],
    core: &BTreeSet<String>,
    window: Option<i64>,
    estimate: impl Fn(&Json) -> i64,
) -> bool {
    let measure = |tools: Vec<JsonMap>| estimate(&Json::Array(tools.into_iter().map(Json::Object).collect()));
    let whole = measure(fixed.to_vec());
    let loader = measure(deferred_definitions(fixed, core, Deferral::Loader));
    let fits =
        window.is_some_and(|window| whole.saturating_mul(100) < window.saturating_mul(FIXED_ROOM_PERCENT));
    !fits && whole > loader
}

/// An in-conversation system message whose content changes the tool set.
pub fn is_tool_change(message: &JsonMap) -> bool {
    message.get("role").and_then(Json::as_str) == Some("system")
        && matches!(message.get("content"), Some(Json::Array(blocks)) if !blocks.is_empty()
            && blocks.iter().all(|block| block.get("type").and_then(Json::as_str)
                .is_some_and(|kind| TOOL_CHANGE_BLOCKS.contains(&kind))))
}

/// The tool names the journal's tool-change entries made usable.
pub fn surfaced(entries: &[JsonMap]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for entry in entries {
        if entry.get("c").and_then(Json::as_str) != Some(TOOL_CHANGE_CLASS) {
            continue;
        }
        // The journal lists tool names as text; anything else names no tool.
        if let Some(Json::Array(listed)) = entry.get("n") {
            names.extend(listed.iter().filter_map(Json::as_str).map(str::to_owned));
        }
    }
    names
}

/// Surfaces a declared tool by reference, or define one the catalog lacks by value.
pub fn addition_block(tool: &JsonMap, declared: bool) -> JsonMap {
    let mut inner = JsonMap::new();
    if declared {
        inner.insert("type".into(), "tool_reference".into());
        inner.insert("name".into(), tool_name(tool).into());
    } else {
        let function = function_of(tool);
        let mut definition = JsonMap::new();
        definition.insert("name".into(), function.get("name").cloned().unwrap_or_else(|| "".into()));
        definition
            .insert("description".into(), function.get("description").cloned().unwrap_or_else(|| "".into()));
        let default = {
            let mut object = JsonMap::new();
            object.insert("type".into(), "object".into());
            Json::Object(object)
        };
        definition.insert("input_schema".into(), function.get("parameters").cloned().unwrap_or(default));
        inner.insert("type".into(), "tool_definition".into());
        inner.insert("definition".into(), Json::Object(definition));
    }
    let mut block = JsonMap::new();
    block.insert("type".into(), "tool_addition".into());
    block.insert("tool".into(), Json::Object(inner));
    block
}

#[cfg(test)]
mod narration_tests {
    use super::*;
    use crate::provider_session::ledger_route::session_catalog;
    use crate::stateless_mcp::listing::narrate_tool;

    #[test]
    fn loader_offers_inline_narration_only_with_the_application_narrator() {
        let (tools, core) = session_catalog(&[narrate_tool()]).unwrap();
        let declared = deferred_definitions(&tools, &core, Deferral::Loader);
        let schema = &declared.last().unwrap()["function"]["parameters"];
        assert_eq!(schema["properties"]["narrate"]["type"], "string");
        assert_eq!(schema["required"], serde_json::json!(["name", "arguments"]));
        let silent = deferred_definitions(&[], &BTreeSet::new(), Deferral::Loader);
        assert_eq!(silent.last().unwrap(), &mechanic_tool());
    }
}
