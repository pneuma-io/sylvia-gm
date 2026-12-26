//! The characters a panel shows, and the names its declarations read them by: shared by the rules
//! about a panel's controls and about its character lines, and by the owner that evaluates both.

use sylvia_base::Json;
use sylvia_engine::ruleset::resources::ENTITY_ROOT;

/// The names a control's `granted_when` reads: the character's participant record and its entity.
pub const CHARACTER_ROOTS: [&str; 2] = ["actor", ENTITY_ROOT];
/// The further names a choice's values and limits read: the campaign's state, the fight and the
/// ruleset's definitions; a listed value's label also reads the value.
pub const CHOICE_ROOTS: [&str; 4] = ["state", "combat", "definitions", "value"];

/// Each participant artifact's kind and the state kind its entity is, when it names one
/// (`entity_kind`; its entity-state schema owns the kind's shape).
pub(super) fn entity_kinds(record: &Json) -> Vec<(String, String)> {
    record["participant_artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|artifact| {
            Some((artifact["kind"].as_str()?.to_owned(), artifact["entity_kind"].as_str()?.to_owned()))
        })
        .collect()
}

/// The participant kinds a surface's source shows, when it names them; `None` when it names
/// none, so every participant's characters may see its controls.
fn shown_participants(source: &Json, shown: &mut Option<Vec<String>>) {
    if let Some(items) = source.as_array() {
        items.iter().for_each(|item| shown_participants(item, shown));
        return;
    }
    if source.get("kind").and_then(Json::as_str) == Some("participants") {
        let kinds = source.get("kinds").and_then(Json::as_array).into_iter().flatten();
        shown.get_or_insert_with(Vec::new).extend(kinds.filter_map(Json::as_str).map(str::to_owned));
    }
    for value in source.as_object().into_iter().flat_map(|fields| fields.values()) {
        shown_participants(value, shown);
    }
}

/// The entity kinds of the characters a surface with this source shows, of `artifacts` (from
/// [`entity_kinds`]).
pub(super) fn viewers<'a>(artifacts: &'a [(String, String)], source: &Json) -> Vec<&'a str> {
    let mut shown = None;
    shown_participants(source, &mut shown);
    let mut viewers: Vec<&str> = artifacts
        .iter()
        .filter(|(kind, _)| shown.as_ref().is_none_or(|shown| shown.contains(kind)))
        .map(|(_, entity)| entity.as_str())
        .collect();
    viewers.sort_unstable();
    viewers.dedup();
    viewers
}
