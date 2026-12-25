//! The lines a panel shows for each character: what it is good at and what its features do, such
//! as a skill with its bonus or a fighting style with what it changes. A Ruleset declares them as
//! `character_lines` in the panel's source (`ruleset_check::rules_character_lines`); here each is
//! worked out for each character the panel shows, by the same evaluator as a control's own
//! declaration, and the declaration in the panel's data is replaced by the finished lines.
//!
//! The numbers come from the Ruleset, so no page works out a bonus. What can't be worked out is
//! left out, never shown as nothing or zero.

use super::actions::{participant_context, ActionError};
use super::content_reads::{catalog_on, CatalogTool};
use super::direct_actions::seen_of;
use crate::package_mechanic::{ControlNames, PlayerActionChecker, Seen};
use crate::ruleset_check::panel_characters::{CHARACTER_ROOTS, CHOICE_ROOTS};
use crate::ruleset_check::rules_character_lines::{declared_lines, LineGroup, Rows, CHARACTER_LINES};
use serde::Serialize;
use std::collections::BTreeMap;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::CampaignState;
use sylvia_store::AuthorityStore;

/// One group of a character's lines.
#[derive(Debug, Serialize)]
struct Group {
    label: String,
    rows: Vec<Line>,
}

#[derive(Debug, Serialize)]
struct Line {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    number: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
    marked: bool,
}

/// Work out the lines of every surface that declares them. `tools` are the player's tools now;
/// their package's evaluator is used, or that of a tool that can't be called now.
pub(super) fn fill(
    surfaces: &mut [JsonMap],
    store: &AuthorityStore,
    campaign: &CampaignState,
    tools: &[CatalogTool],
) -> Result<(), ActionError> {
    let mut every: Option<Vec<CatalogTool>> = None;
    let mut seen: Option<Seen> = None;
    for surface in surfaces {
        let Some(declared) = surface.get("source").and_then(declared_lines) else { continue };
        let groups: BTreeMap<String, LineGroup> =
            serde_json::from_value(declared.clone()).unwrap_or_default();
        let Some(data) = surface.get_mut("data") else { continue };
        if seen.is_none() && groups.values().any(|group| matches!(group.from, Rows::Worked(_))) {
            seen = seen_of(campaign, false).ok();
        }
        let mut lines: BTreeMap<String, BTreeMap<&str, Group>> = BTreeMap::new();
        for character in shown(data) {
            let Some(participant) =
                campaign.participants.iter().find(|item| item.participant_id() == character)
            else {
                continue;
            };
            let package = &participant.fields().package_id;
            let mut checker = checker_of(tools, package);
            if checker.is_none() {
                if every.is_none() {
                    every = Some(catalog_on(store, &campaign.campaign_id, false, true)?);
                }
                checker = checker_of(every.as_deref().unwrap_or_default(), package);
            }
            let Some(checker) = checker else { continue };
            let entity =
                campaign.state.get(&format!("{package}.entities")).and_then(|all| all.get(&character));
            let [record, entity_name] = CHARACTER_ROOTS;
            let mut names = ControlNames::from([
                (record, participant_context(participant)),
                (entity_name, entity.cloned().unwrap_or(Json::Null)),
            ]);
            let worked_out = groups
                .iter()
                .filter_map(|(id, group)| {
                    let rows = rows_of(group, checker, &character, seen.as_ref(), &mut names)?;
                    Some((id.as_str(), worked_out(group, rows, checker, &mut names)?))
                })
                .collect();
            lines.insert(character, worked_out);
        }
        data[CHARACTER_LINES] = serde_json::to_value(lines).unwrap_or(Json::Null);
    }
    Ok(())
}

/// The characters a panel may show: every id in the lists of its data. Only a participant's is used.
fn shown(data: &Json) -> Vec<String> {
    let lists = data.as_object().into_iter().flat_map(|fields| fields.values()).filter_map(Json::as_array);
    let mut ids: Vec<String> =
        lists.flatten().filter_map(|item| item["id"].as_str().map(str::to_owned)).collect();
    ids.sort_unstable();
    ids.dedup();
    ids
}

fn checker_of<'a>(tools: &'a [CatalogTool], package: &str) -> Option<&'a PlayerActionChecker> {
    tools.iter().filter(|tool| tool.package_id == package).find_map(|tool| tool.check_player_action.as_ref())
}

/// The rows of a group for `character`: what its expression gives, or what its rule leaves.
fn rows_of(
    group: &LineGroup,
    checker: &PlayerActionChecker,
    character: &str,
    seen: Option<&Seen>,
    names: &mut ControlNames,
) -> Option<Vec<Json>> {
    let [_, _, _, value_name] = CHOICE_ROOTS;
    names.remove(value_name);
    let rows = match &group.from {
        Rows::Read(expression) => checker.evaluate(expression, names),
        Rows::Worked(from) => {
            let inputs = JsonMap::from_iter([(from.character.clone(), Json::from(character))]);
            checker.left_in(&from.rule, &inputs, &from.rows, seen?)
        }
    };
    match rows {
        Some(Json::Array(rows)) => Some(rows),
        _ => None,
    }
}

/// One group's lines, one for each of its rows, for the character in `names`; `None` when it has none.
fn worked_out(
    group: &LineGroup,
    values: Vec<Json>,
    checker: &PlayerActionChecker,
    names: &mut ControlNames,
) -> Option<Group> {
    let [_, _, _, value_name] = CHOICE_ROOTS;
    let mut rows = Vec::new();
    for value in values {
        names.insert(value_name, value);
        let read = |expression: &Option<String>| checker.evaluate(expression.as_deref()?, names);
        let words = |found: Option<Json>| {
            found.and_then(|found| found.as_str().map(str::to_owned)).filter(|text| !text.is_empty())
        };
        let Some(text) = words(checker.evaluate(&group.text, names)) else { continue };
        rows.push(Line {
            text,
            number: read(&group.number).filter(Json::is_number),
            note: words(read(&group.note)),
            marked: read(&group.marked) == Some(Json::Bool(true)),
        });
    }
    (!rows.is_empty()).then(|| Group { label: group.label.clone(), rows })
}
