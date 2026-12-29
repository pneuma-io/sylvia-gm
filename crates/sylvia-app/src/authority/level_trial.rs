//! Whether a character's next level can be taken now, tried on a copy of the campaign ([`tried`]), and the campaign
//! as play reads it without the starting levels that can't be ([`in_play`]). The cards, the story's start and the
//! Game Master's turn all ask here. A leaf of the module's import graph, beside `common` and `content_reads`.

use super::common::participant_context;
use super::content_reads::CatalogTool;
use crate::character_building::action::campaign_of;
use crate::character_building::card::Card;
use crate::character_building::{OfferedChoice, Stage};
use crate::decision_scope;
use crate::package_mechanic::{MechanicFailure, Rolls};
use serde_json::json;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignState, MechanicContext, PackageRole};
use sylvia_engine::ruleset::character_building::ACTION_PARAMETERS;
use sylvia_store::{AuthorityStore, StoreResult};

/// What the rules got wrong while a card was read: one private record for each. The player reads only that the
/// rules have a mistake.
pub(crate) type Faults = Vec<JsonMap>;

/// The kind of those records.
const CARD_RULE_FAILED: &str = "level_card_rule_failed";

/// The rule that failed on `tool`'s card: the declaration's path or the tool's own failure, as `rule`.
pub(super) fn fault(tool: &CatalogTool, code: &str, rule: &str) -> JsonMap {
    [
        ("kind", CARD_RULE_FAILED),
        ("package_id", &tool.package_id),
        ("tool_name", &tool.name),
        ("code", code),
        ("rule", rule),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value.into()))
    .collect()
}

/// The faults that close `card`.
pub(super) fn faults_of(tool: &CatalogTool, card: &Card) -> Faults {
    let closing = card.offer.findings.iter().filter(|finding| finding.refuses());
    closing
        .map(|finding| {
            let mut kept = fault(tool, finding.code, &finding.reason);
            kept.insert("choice".into(), finding.choice.clone().into());
            kept
        })
        .collect()
}

/// The characters with a starting level queued.
pub(super) fn queued(state: &CampaignState, declared: &JsonMap) -> StoreResult<BTreeSet<String>> {
    let scope = decision_scope::project_campaign_preparation_scope(state, declared)
        .map_err(super::common::projection_rejected)?;
    let waiting = scope.into_iter().flat_map(|scope| scope.eligible_actors);
    Ok(waiting.map(|actor| actor.actor_id).collect())
}

/// `state` as play reads it: no starting level is queued that the rules can't give now, so nobody waits
/// for a level that no card can take. The saved campaign keeps it, and it can be taken once the rules allow it.
pub(super) fn in_play<'a>(
    store: &AuthorityStore,
    state: &'a CampaignState,
    declared: &JsonMap,
) -> StoreResult<Cow<'a, CampaignState>> {
    let mut held = queued(state, declared)?;
    if held.is_empty() {
        return Ok(Cow::Borrowed(state));
    }
    // Rules from before the card take their starting levels through the Game Master.
    let Some(tool) = action_for(store, &state.campaign_id, Stage::Advancement)? else {
        return Ok(Cow::Borrowed(state));
    };
    held.retain(|character| !matches!(trial(&tool, state, character), Tried::Taken));
    if held.is_empty() {
        return Ok(Cow::Borrowed(state));
    }
    Ok(Cow::Owned(decision_scope::without_queued(state, declared, &held)))
}

/// What trying a level on a copy says of it.
#[derive(Clone)]
pub(super) enum Tried {
    /// It can be taken now.
    Taken,
    /// Its card is closed, or its action refuses what the rules recommend.
    NotNow,
    /// A mistake in the rules refuses it whatever is chosen: the private record of that.
    Mistaken(JsonMap),
}

/// How many times a level is answered another way once a mistake refuses the first answers. Each is a whole trial, on
/// the thread every read of the campaign waits for.
const OTHER_TRIALS: usize = 3;

thread_local! {
    /// The campaign whose levels were tried last on this store's thread, and what each trial said. Opening a story
    /// and every read of it ask again, and the answer stands for as long as the campaign does: its revision, its
    /// characters and the lock on its rules are all part of what is compared.
    static LAST_TRIED: RefCell<Option<(CampaignState, BTreeMap<String, Tried>)>> = const { RefCell::new(None) };
}

/// [`tried`], once for the campaign as it stands.
pub(super) fn trial(tool: &CatalogTool, state: &CampaignState, character: &str) -> Tried {
    LAST_TRIED.with_borrow_mut(|last| {
        let (_, known) = match last.take() {
            Some(held) if held.0 == *state => last.insert(held),
            _ => last.insert((state.clone(), BTreeMap::new())),
        };
        known.entry(character.to_owned()).or_insert_with(|| tried(tool, state, character)).clone()
    })
}

/// Whether `character`'s next level can be taken now. Its action runs once with every choice answered. When a
/// mistake in the rules refuses that, the level is answered in other ways (`Rules::answered_otherwise`), until
/// one goes through.
fn tried(tool: &CatalogTool, state: &CampaignState, character: &str) -> Tried {
    let mut copy = read_context(state, JsonMap::new(), true);
    let Some(rules) = tool.execute.level_rules() else { return Tried::NotNow };
    let Ok(held) = rules.character_of(character, &copy.state, &copy.participants) else {
        return Tried::NotNow;
    };
    let campaign = campaign_of(&tool.package_id, &copy.state);
    let shown = rules.card(Stage::Advancement, &held, &json!({}), &campaign);
    if !shown.offer.open || shown.offer.findings.iter().any(|finding| finding.refuses()) {
        return Tried::NotNow;
    }
    let recommended = || rules.recommend(Stage::Advancement, &held, &json!({}), &campaign).card;
    // `Err(None)` is the rules' own refusal, or answers that don't fit each other.
    let mut run = |picks: &Json| -> Result<(), Option<JsonMap>> {
        copy.parameters = action_parameters(character, picks);
        match tool.execute.run(&tool.name, &copy, Some("level_up_card"), Rolls::Lowest) {
            Ok(_) => Ok(()),
            Err(MechanicFailure::Rejected(_)) => Err(None),
            Err(failure) => Err(Some(failed(tool, &failure))),
        }
    };
    let answers = |card: Card| match faults_of(tool, &card).pop() {
        Some(mistake) => Err(Some(mistake)),
        None if !card.ready => Err(None),
        None => Ok(card.picks),
    };
    let first = rules.answered(Stage::Advancement, &held, &json!({}), &campaign);
    let mut mistake = match answers(first.clone()).and_then(|picks| run(&picks)) {
        Ok(()) => return Tried::Taken,
        // Another answer of the player's may do, so the open card is enough.
        Err(None) if !recommended().ready => return Tried::Taken,
        Err(None) => return Tried::NotNow,
        Err(Some(mistake)) => mistake,
    };
    for trial in 1..=OTHER_TRIALS {
        let other = (trial, OTHER_TRIALS);
        let card = rules.answered_otherwise(Stage::Advancement, &held, &campaign, other);
        // The same answers again meet the same mistake.
        if card.picks != first.picks && answers(card).and_then(|picks| run(&picks)).is_ok() {
            return Tried::Taken;
        }
    }
    // The record names the choices left to the player, or else every one the level asks.
    let mut about = recommended().missing;
    if about.is_empty() {
        about.extend(first.offer.choices.iter().map(OfferedChoice::key));
    }
    if !mistake.contains_key("choice") {
        mistake.insert("choice".into(), about.join(", ").into());
    }
    Tried::Mistaken(mistake)
}

/// The action's inputs for `character` and these picks.
pub(super) fn action_parameters(character: &str, picks: &Json) -> JsonMap {
    let [id, state_id, given] = ACTION_PARAMETERS;
    let mut parameters = JsonMap::new();
    parameters.insert(id.into(), character.into());
    parameters.insert(state_id.into(), character.into());
    parameters.insert(given.into(), picks.clone());
    parameters
}

/// The campaign's primary Ruleset's action that carries out `stage`, if it names one.
pub(super) fn action_for(
    store: &AuthorityStore,
    campaign_id: &str,
    stage: Stage,
) -> StoreResult<Option<CatalogTool>> {
    primary_tool(store, campaign_id, |tool| tool.execute.rules_of(stage).is_some())
}

/// The first tool of an active campaign's primary package that `wanted` picks.
pub(super) fn primary_tool(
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

pub(super) fn participants(state: &CampaignState) -> JsonMap {
    let context = |participant| participant_context(participant);
    state.participants.iter().map(|held| (held.participant_id().to_owned(), context(held))).collect()
}

/// The private record of a run that failed in the rules themselves.
pub(super) fn failed(tool: &CatalogTool, failure: &MechanicFailure) -> JsonMap {
    match failure {
        MechanicFailure::Failed { class, message, .. } => fault(tool, class, message),
        MechanicFailure::NotWorkedOut(values) => {
            let rules: Vec<_> = values
                .iter()
                .map(|value| format!("{}: {}: {}", value.rule, value.value, value.reason))
                .collect();
            fault(tool, "value_not_worked_out", &rules.join("; "))
        }
        MechanicFailure::Rejected(error) => fault(tool, "refused", error.message()),
    }
}

/// The campaign as a read of the rules sees it: a run on a copy, outside any turn or action.
pub(super) fn read_context(state: &CampaignState, parameters: JsonMap, by_player: bool) -> MechanicContext {
    MechanicContext {
        campaign_id: state.campaign_id.clone(),
        campaign_revision: state.revision,
        turn_id: String::new(),
        action_id: String::new(),
        state: state.state.clone(),
        parameters,
        participants: participants(state),
        choice_resolution: None,
        by_player,
    }
}
