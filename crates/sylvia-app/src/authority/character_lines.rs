//! The lines a panel shows for each character: what it is good at and what its features do, such
//! as a skill with its bonus or a fighting style with what it changes; and for each creature the
//! player is shown, such as what is on it and how long that lasts. A Ruleset declares them as
//! `character_lines` in the panel's source (`ruleset_check::rules_character_lines`); here each is
//! worked out by the same evaluator as a control's own declaration, and the declaration in the
//! panel's data is replaced by the finished lines.
//!
//! A group may name a procedure of the Ruleset's that works it out. It runs on one copy of the
//! campaign as the player knows it, which refuses every write, so it rolls, spends and saves
//! nothing and can't tell the player what the player may not know.
//!
//! The numbers come from the Ruleset, so no page works out a bonus. What can't be worked out is
//! left out, never shown as nothing or zero.

use super::actions::{participant_context, ActionError};
use super::content_reads::{catalog_on, CatalogTool};
use super::direct_actions::participants;
use crate::package_mechanic::{ControlNames, Found, PlayerActionChecker, PlayersCopy};
use crate::ruleset_check::panel_characters::{CHARACTER_ROOTS, CHOICE_ROOTS};
use crate::ruleset_check::rules_character_lines::{
    declared_lines, LineGroup, Who, CHARACTER_LINES, FOUND_ROOT,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::CampaignState;
use sylvia_engine::ruleset::expression_names::placeholders;
use sylvia_store::AuthorityStore;

/// One group of a creature's lines.
#[derive(Debug, Serialize)]
struct Group {
    label: String,
    /// Whether it is one every creature may have, so that a page can tell it from a character's own.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    creatures: bool,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    ends: Option<String>,
}

/// Work out the lines of every surface that declares them. `tools` are the player's tools now;
/// their package's evaluator is used, or that of a tool that can't be called now.
pub(super) fn fill(
    surfaces: &mut [JsonMap],
    store: &AuthorityStore,
    campaign: &CampaignState,
    tools: &[CatalogTool],
) -> Result<(), ActionError> {
    let on_maps = on_maps(surfaces);
    let mut every: Option<Vec<CatalogTool>> = None;
    let mut copies: BTreeMap<String, Option<PlayersCopy>> = BTreeMap::new();
    for surface in surfaces {
        let Some(declared) = surface.get("source").and_then(declared_lines) else { continue };
        let groups: BTreeMap<String, LineGroup> =
            serde_json::from_value(declared.clone()).unwrap_or_default();
        let Some(data) = surface.get_mut("data").and_then(Json::as_object_mut) else { continue };
        let mut creatures = listed(data.values());
        if groups.values().any(|group| group.who == Who::Creatures) {
            creatures.extend(on_maps.iter().cloned());
        }
        let mut lines: BTreeMap<String, BTreeMap<&str, Group>> = BTreeMap::new();
        let participant_of =
            |creature: &str| campaign.participants.iter().find(|item| item.participant_id() == creature);
        let mut shown: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for creature in creatures {
            let package = match participant_of(&creature) {
                Some(participant) => Some(participant.fields().package_id.as_str()),
                None => owner_of(campaign, &creature).filter(|_| on_maps.contains(&creature)),
            };
            if let Some(package) = package {
                shown.entry(package).or_default().push(creature);
            }
        }
        let each = shown.iter().flat_map(|(package, all)| all.iter().map(move |one| (*package, all, one)));
        for (package, all, creature) in each {
            let participant = participant_of(creature);
            let mut checker = checker_of(tools, package);
            if checker.is_none() {
                if every.is_none() {
                    every = Some(catalog_on(store, &campaign.campaign_id, false, true)?);
                }
                checker = checker_of(every.as_deref().unwrap_or_default(), package);
            }
            let Some(checker) = checker else { continue };
            let entity = campaign.state.get(&format!("{package}.entities")).and_then(|all| all.get(creature));
            let [record, entity_name] = CHARACTER_ROOTS;
            let mut names = ControlNames::from([]);
            names.insert(entity_name, entity.unwrap_or(&Json::Null));
            if let Some(participant) = participant {
                names.insert(record, &participant_context(participant));
            }
            let mut found: BTreeMap<&str, Option<Found>> = BTreeMap::new();
            let mut finished: BTreeMap<&str, Group> = BTreeMap::new();
            // The characters' own groups first: the others are worked out without the record.
            for who in [Who::Characters, Who::Creatures] {
                if who == Who::Creatures {
                    names.remove(record);
                } else if participant.is_none() {
                    continue;
                }
                for (id, group) in groups.iter().filter(|(_, group)| group.who == who) {
                    names.remove(FOUND_ROOT);
                    if let Some(by) = group.worked_out_by.as_deref() {
                        let found = found.entry(by).or_insert_with(|| {
                            let copy = copies.entry(package.to_owned()).or_insert_with(|| {
                                checker.players_copy(&campaign.state, &participants(campaign))
                            });
                            checker.work_out(by, creature, all, copy.as_mut()?)
                        });
                        let Some(found) = found else { continue };
                        names.insert_found(FOUND_ROOT, found);
                    }
                    if let Some(group) = worked_out(group, checker, &mut names) {
                        finished.insert(id.as_str(), group);
                    }
                }
            }
            if participant.is_some() || !finished.is_empty() {
                lines.insert(creature.clone(), finished);
            }
        }
        data.insert(CHARACTER_LINES.into(), serde_json::to_value(lines).unwrap_or(Json::Null));
    }
    Ok(())
}

/// The creatures on the maps the player is shown, by id.
fn on_maps(surfaces: &[JsonMap]) -> BTreeSet<String> {
    let bodies = surfaces.iter().filter_map(|surface| surface.get("data")?.get("entities")?.as_array());
    bodies.flatten().filter_map(|body| body["actor_ref"].as_str().map(str::to_owned)).collect()
}

/// The package whose saved entities hold `creature`.
fn owner_of<'a>(campaign: &'a CampaignState, creature: &str) -> Option<&'a str> {
    campaign
        .state
        .iter()
        .find_map(|(key, value)| key.strip_suffix(".entities").filter(|_| value.get(creature).is_some()))
}

/// The characters a panel may show: every id in the lists of its data. Only a participant's is used.
fn listed<'a>(data: impl Iterator<Item = &'a Json>) -> BTreeSet<String> {
    let lists = data.filter_map(Json::as_array);
    lists.flatten().filter_map(|item| item["id"].as_str().map(str::to_owned)).collect()
}

fn checker_of<'a>(tools: &'a [CatalogTool], package: &str) -> Option<&'a PlayerActionChecker> {
    tools.iter().filter(|tool| tool.package_id == package).find_map(|tool| tool.check_player_action.as_ref())
}

/// One group for the creature in `names`; `None` when it has no line.
fn worked_out(group: &LineGroup, checker: &PlayerActionChecker, names: &mut ControlNames) -> Option<Group> {
    let [_, _, _, value_name] = CHOICE_ROOTS;
    names.remove(value_name);
    let Some(Json::Array(values)) = checker.evaluate(&group.from, names) else { return None };
    let mut rows = Vec::new();
    for value in values {
        names.insert(value_name, &value);
        let read = |expression: &Option<String>| checker.evaluate(expression.as_deref()?, names);
        let Some(text) = words(&group.text, checker, names) else { continue };
        rows.push(Line {
            text,
            number: read(&group.number).filter(Json::is_number),
            note: group.note.as_deref().and_then(|text| words(text, checker, names)),
            marked: read(&group.marked) == Some(Json::Bool(true)),
            ends: group.ends.as_deref().and_then(|text| words(text, checker, names)),
        });
    }
    (!rows.is_empty()).then(|| Group {
        label: group.label.clone(),
        creatures: group.who == Who::Creatures,
        rows,
    })
}

/// A line's words: its expression, with each `{path}` it holds replaced by the value there. `None`
/// when it gives no text or a value is missing.
fn words(expression: &str, checker: &PlayerActionChecker, names: &ControlNames) -> Option<String> {
    let mut words = checker.evaluate(expression, names)?.as_str()?.to_owned();
    for path in placeholders(expression) {
        let value = match checker.evaluate(&path, names)? {
            Json::String(text) => text,
            Json::Number(number) => number.to_string(),
            _ => return None,
        };
        words = words.replace(&format!("{{{path}}}"), &value);
    }
    (!words.is_empty()).then_some(words)
}
