//! The level-up card: a party member's next earned level, chosen by the player in the story.
//!
//! A Ruleset offers the card by naming the action that takes a level
//! (`character_building.advancement.action`). [`level_up_offers`] gives the card of everyone those
//! rules offer a level to, a companion as much as the player's own character (`played` tells them
//! apart), as it stands before any answer. [`character_offer`] gives one with the answers so far.
//! Both are [`Rules::card`], so nothing here knows a class, a feature or a spell. The card's button is a
//! direct player action ([`super::direct_actions`]) with the source `{kind: "level_up"}`:
//! [`resolve_level_up`] turns it into the Ruleset's action with the character and the picks, and the
//! level is taken in that one action, with nothing sent to the Game Master.
//!
//! Once the answers are complete the card also says what the level gives. The Ruleset's action runs
//! on a copy, and the card shows the summary its result card would, with a number that depends on a
//! roll as its range. An action that would refuse says so on the card, before the player presses.
//!
//! A campaign on rules from before that declaration has no card. When one of its characters has a
//! level due, its offer says only that (`old_rules`), so the page can point to the rules update; the
//! Game Master takes the level from what the player says, as those rules have it.

use super::actions::{participant_context, ActionError};
use super::content_reads::CatalogTool;
use super::direct_actions::{Failure, ResolvedControl};
use crate::character_building::action::campaign_of;
use crate::character_building::card::Card;
use crate::character_building::{Rules, Stage};
use crate::common::rejected;
use crate::package_mechanic::{MechanicFailure, Rolls};
use serde_json::json;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignState, MechanicContext, PackageRole};
use sylvia_domain::json_read::python_text;
use sylvia_engine::ruleset::character_building::ACTION_PARAMETERS;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The old rules' own read of a character's next level: the export of their options tool.
const OLD_RULES_EXPORT: &str = "_advancement_options";

/// The level-up cards of a campaign, in participant order.
pub type LevelUpOffers = Vec<JsonMap>;

/// Everyone's next earned level, as the card first shows it, in participant order.
pub async fn level_up_offers(store: &StoreHandle, campaign_id: &str) -> Result<LevelUpOffers, ActionError> {
    let _operation = store.operation()?;
    let id = campaign_id.to_owned();
    Ok(store.call(move |store| offers_on(store, &id)).await?.0)
}

/// [`level_up_offers`] on an open store, and whether every read succeeded, so that the caller may
/// keep them.
pub(crate) fn offers_on(store: &AuthorityStore, campaign_id: &str) -> StoreResult<(LevelUpOffers, bool)> {
    let state = store.campaign_head(campaign_id)?.state;
    let declared = super::content_reads::decision_scope_declaration(store, &state)?;
    let players = crate::decision_scope::player_viewer_ids(&state, declared.as_ref());
    let Some(tool) = level_action(store, campaign_id)? else {
        return old_rules_offers(store, &state, declared.as_ref(), &players);
    };
    let mut offers = Vec::new();
    for participant in &state.participants {
        let id = participant.participant_id();
        if participant.package_id() != tool.package_id {
            continue;
        }
        if let Some(card) = card_of(&tool, &state, id, &json!({})).filter(due) {
            offers.push(shown(&tool, &state, id, players.contains(id), &card));
        }
    }
    Ok((offers, true))
}

/// `character`'s level-up card with the answers so far.
pub async fn character_offer(
    store: &StoreHandle,
    campaign_id: &str,
    character: &str,
    picks: Json,
) -> Result<JsonMap, ActionError> {
    let _operation = store.operation()?;
    let (campaign_id, character) = (campaign_id.to_owned(), character.to_owned());
    store
        .call(move |store| {
            let state = store.campaign_head(&campaign_id)?.state;
            Ok(offer_on(store, &state, &character, &picks))
        })
        .await?
        .map_err(ActionError::from)
}

fn offer_on(
    store: &AuthorityStore,
    state: &CampaignState,
    character: &str,
    picks: &Json,
) -> Result<JsonMap, Failure> {
    let tool = level_action(store, &state.campaign_id)?.ok_or_else(unavailable)?;
    let card = card_of(&tool, state, character, picks).ok_or_else(unavailable)?;
    let declared = super::content_reads::decision_scope_declaration(store, state)?;
    let played = crate::decision_scope::player_viewer_ids(state, declared.as_ref()).contains(character);
    // The player reads another character's sheet here only for a level that is theirs to choose.
    if !played && !due(&card) {
        return Err(unavailable());
    }
    Ok(shown(&tool, state, character, played, &card))
}

/// Whether the rules give this character a level now, or once what holds it is over.
fn due(card: &Card) -> bool {
    card.offer.open || card.offer.waiting
}

/// The card's button: the Ruleset's action, for the character and the picks in `selection`. The
/// action checks the picks itself, as it does for the Game Master.
pub(super) fn resolve_level_up(
    store: &AuthorityStore,
    state: &CampaignState,
    selection: &Json,
) -> Result<ResolvedControl, Failure> {
    let (Some(character), Some(picks @ Json::Object(_)), Some(2)) = (
        selection.get("character").and_then(Json::as_str),
        selection.get("picks"),
        selection.as_object().map(JsonMap::len),
    ) else {
        return Err(rejected("The level-up card sent something other than a character and picks"));
    };
    let tool = level_action(store, &state.campaign_id)?.ok_or_else(unavailable)?;
    let [id, state_id, given] = ACTION_PARAMETERS;
    let mut parameters = JsonMap::new();
    parameters.insert(id.into(), character.into());
    parameters.insert(state_id.into(), character.into());
    parameters.insert(given.into(), picks.clone());
    Ok(ResolvedControl { tool, parameters, label: "Level up".into(), actor_parameter: Some(id.into()) })
}

fn unavailable() -> Failure {
    rejected("This level-up card is unavailable")
}

/// The campaign's primary Ruleset's action that takes a level, if it names one.
fn level_action(store: &AuthorityStore, campaign_id: &str) -> StoreResult<Option<CatalogTool>> {
    primary_tool(store, campaign_id, |tool| tool.execute.level_rules().is_some())
}

/// The first tool of an active campaign's primary package that `wanted` picks.
fn primary_tool(
    store: &AuthorityStore,
    campaign_id: &str,
    wanted: impl Fn(&CatalogTool) -> bool,
) -> StoreResult<Option<CatalogTool>> {
    let basis = store.package_catalog_basis(campaign_id)?;
    if basis.lifecycle != "active" {
        return Ok(None);
    }
    for (entry, declaration) in &basis.declarations {
        if entry.role() != PackageRole::Primary {
            continue;
        }
        if let Some(tool) = super::content_reads::package_tool(store, entry, declaration)?.filter(&wanted) {
            return Ok(Some(tool));
        }
    }
    Ok(None)
}

/// `character`'s card; `None` when these rules don't give them levels.
fn card_of(tool: &CatalogTool, state: &CampaignState, character: &str, picks: &Json) -> Option<Card> {
    let rules: &Rules = tool.execute.level_rules()?;
    let held = rules.character_of(character, &state.state, &participants(state)).ok()?;
    Some(rules.card(Stage::Advancement, &held, picks, &campaign_of(&tool.package_id, &state.state)))
}

fn participants(state: &CampaignState) -> JsonMap {
    let context = |participant| participant_context(participant);
    state.participants.iter().map(|held| (held.participant_id().to_owned(), context(held))).collect()
}

/// The card as the page reads it, with who it is for and whether the player plays them, the campaign
/// revision it was read at, and the tools whose result told the story about the level.
fn shown(tool: &CatalogTool, state: &CampaignState, character: &str, played: bool, card: &Card) -> JsonMap {
    let mut offer = match serde_json::to_value(card) {
        Ok(Json::Object(offer)) => offer,
        _ => JsonMap::new(),
    };
    // The Ruleset's own defects are for its author: the ruleset check and Builder show them.
    offer.remove("findings");
    offer.insert("character".into(), character.into());
    offer.insert("name".into(), name_of(state, character).into());
    offer.insert("played".into(), played.into());
    offer.insert("campaign_revision".into(), state.revision.into());
    if card.ready {
        match gives(tool, state, character, &card.picks) {
            Ok(gives) => {
                offer.insert("gives".into(), Json::Array(gives));
            }
            Err(reason) => {
                offer.insert("ready".into(), false.into());
                offer.insert("refused".into(), reason.into());
            }
        }
    }
    let awarded_by = tool
        .execute
        .level_rules()
        .and_then(|rules| rules.declaration().advancement.as_ref())
        .map_or(Json::Null, |advancement| json!(advancement.awarded_by));
    offer.insert("awarded_by".into(), awarded_by);
    offer
}

/// What the level gives: every row of the action's result card, from a run on a copy. `Err` is why
/// the action would refuse.
fn gives(
    tool: &CatalogTool,
    state: &CampaignState,
    character: &str,
    picks: &Json,
) -> Result<Vec<Json>, String> {
    let [id, state_id, given] = ACTION_PARAMETERS;
    let mut parameters = JsonMap::new();
    parameters.insert(id.into(), character.into());
    parameters.insert(state_id.into(), character.into());
    parameters.insert(given.into(), picks.clone());
    let context = read_context(state, parameters, true);
    let rows = |rolls| -> Result<Vec<Json>, String> {
        match tool.execute.run(&tool.name, &context, Some("level_up_card"), rolls) {
            Ok(outcome) => {
                let card = outcome.result.get("result_card");
                let part = |part| card.and_then(|card| card.get(part)).and_then(Json::as_array);
                Ok([part("summary"), part("details")].into_iter().flatten().flatten().cloned().collect())
            }
            Err(MechanicFailure::Rejected(error)) => Err(error.message().to_owned()),
            Err(MechanicFailure::Failed { .. }) => {
                Err("These rules have a mistake, so this level can't be taken.".to_owned())
            }
        }
    };
    let (low, high) = (rows(Rolls::Lowest)?, rows(Rolls::Highest)?);
    Ok(low.iter().filter_map(|row| either_roll(row, &high)).collect())
}

/// A row of the lowest rolls as the player reads it before rolling: itself when `high` has it too,
/// a range when both are numbers, and nothing otherwise.
fn either_roll(low: &Json, high: &[Json]) -> Option<Json> {
    let label = low.get("label")?;
    let least = low.get("value")?;
    // Rows may share a label, so the same value is looked for first.
    let mut named = high.iter().filter(|row| row.get("label") == Some(label));
    let same = named.clone().find(|row| row.get("value") == Some(least));
    let most = same.or_else(|| named.next())?.get("value")?;
    let value = if least == most {
        least.clone()
    } else {
        Json::String(format!("{} to {}", least.as_i64()?, most.as_i64()?))
    };
    Some(json!({"label": label, "value": value}))
}

/// The campaign as a read of the rules sees it: a run on a copy, outside any turn or action.
fn read_context(state: &CampaignState, parameters: JsonMap, by_player: bool) -> MechanicContext {
    MechanicContext {
        campaign_id: state.campaign_id.clone(),
        turn_id: String::new(),
        action_id: String::new(),
        state: state.state.clone(),
        parameters,
        participants: participants(state),
        choice_resolution: None,
        by_player,
    }
}

fn name_of(state: &CampaignState, character: &str) -> String {
    let held = state.participants.iter().find(|participant| participant.participant_id() == character);
    held.and_then(|participant| participant.data().get("name"))
        .map_or_else(|| character.to_owned(), python_text)
}

/// The levels due in a campaign whose rules have no level action: who, and which level. The rules'
/// own options tool, run on a copy, says whether one is due.
fn old_rules_offers(
    store: &AuthorityStore,
    state: &CampaignState,
    declared: Option<&JsonMap>,
    players: &BTreeSet<String>,
) -> StoreResult<(LevelUpOffers, bool)> {
    let none = Ok((Vec::new(), true));
    let Some(Json::Object(advancement)) = declared.and_then(|declared| declared.get("advancement")) else {
        return none;
    };
    let text = |key: &str| advancement.get(key).and_then(Json::as_str);
    let (Some(options), Some(intent), Some(actor), Some(actor_state)) =
        (text("options"), text("intent"), text("actor_parameter"), text("actor_state_parameter"))
    else {
        return none;
    };
    let Some(tool) = primary_tool(store, &state.campaign_id, |tool| tool.name == intent)? else {
        return none;
    };
    let mut complete = true;
    let mut offers = Vec::new();
    for participant in &state.participants {
        let id = participant.participant_id();
        if participant.package_id() != tool.package_id {
            continue;
        }
        let mut parameters = JsonMap::new();
        parameters.insert(actor.into(), id.into());
        parameters.insert(actor_state.into(), id.into());
        let context = read_context(state, parameters, false);
        // A read that fails says nothing for this character; the story is unchanged.
        let Ok(outcome) = tool.execute.run(options, &context, Some("level_up_offers"), Rolls::Isolated)
        else {
            complete = false;
            continue;
        };
        let read = outcome.result.get("context").and_then(|context| context.get(OLD_RULES_EXPORT));
        let due = read.and_then(|read| read.get("blocked")).and_then(Json::as_str);
        let (Some(read), Some("" | "combat")) = (read, due) else { continue };
        let mut offer = JsonMap::new();
        offer.insert("character".into(), id.into());
        offer.insert("name".into(), name_of(state, id).into());
        offer.insert("played".into(), players.contains(id).into());
        offer.insert("campaign_revision".into(), state.revision.into());
        for key in ["level", "next_level"] {
            offer.insert(key.into(), read.get(key).cloned().unwrap_or(Json::Null));
        }
        offer.insert("open".into(), false.into());
        offer.insert("old_rules".into(), true.into());
        offers.push(offer);
    }
    Ok((offers, complete))
}
