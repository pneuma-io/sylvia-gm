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
//! A companion's card opens on [`recommended_levels`]: every level waiting for them, each answered with
//! what the Ruleset recommends and worked out on a copy, one after the other. The player sees all of
//! it before pressing, and the page then takes the levels one by one with exactly those answers.
//!
//! A character with a choice open outside a level (`character_building.between_levels`) has a card of
//! the same kind for it, `stage: "between_levels"`, once no level of theirs is open. Leaving it alone
//! changes nothing; its button runs that flow's own action, which nothing else can.
//!
//! A story opens once nobody has a starting level left ([`in_play`]). `holds_start` marks the cards it
//! waits for, so the page and the Game Master's turn wait for the same ones. A level that a mistake in the
//! rules keeps anybody from taking, whatever they choose, is closed and says so ([`tried`]).
//!
//! A campaign on rules from before that declaration has no card. When one of its characters has a
//! level due, its offer says only that (`old_rules`), so the page can point to the rules update; the
//! Game Master takes the level from what the player says, as those rules have it.

use super::actions::{participant_context, ActionError};
use super::content_reads::CatalogTool;
use super::direct_actions::ResolvedControl;
use super::failure::Failure;
use crate::action_guarantees::applied;
use crate::character_building::action::campaign_of;
use crate::character_building::card::{mistaken, Card};
use crate::character_building::recommend::Recommendation;
use crate::character_building::{Rules, Stage};
use crate::common::rejected;
use crate::decision_scope;
use crate::package_mechanic::{MechanicFailure, Rolls};
use serde_json::json;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{CampaignState, MechanicContext, MechanicOutcome, PackageRole, Participant};
use sylvia_domain::json_read::python_text;
use sylvia_engine::ruleset::character_building::ACTION_PARAMETERS;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The old rules' own read of a character's next level: the export of their options tool.
const OLD_RULES_EXPORT: &str = "_advancement_options";

/// The cards of a campaign, the player's own characters first: each member's level, or their choices outside
/// one.
pub type LevelUpOffers = Vec<JsonMap>;

/// What the rules got wrong while a card was read: one private record for each. The player reads only that the
/// rules have a mistake.
pub(crate) type Faults = Vec<JsonMap>;

/// The kind of those records.
const CARD_RULE_FAILED: &str = "level_card_rule_failed";

/// Everyone's next earned level, as the card first shows it.
pub async fn level_up_offers(store: &StoreHandle, campaign_id: &str) -> Result<LevelUpOffers, ActionError> {
    let _operation = store.operation()?;
    let id = campaign_id.to_owned();
    let mut faults = Faults::new();
    let (offers, faults) = store
        .call(move |store| {
            let offers = offers_on(store, &id, &mut faults)?.0;
            Ok((offers, faults))
        })
        .await?;
    keep_faults(store, faults);
    Ok(offers)
}

/// Keeps each fault once with the owner's private mechanics records, which a problem report reads. The page asks
/// for the same card again and again, so one that is kept already isn't added.
pub(crate) fn keep_faults(store: &StoreHandle, faults: Faults) {
    for fault in faults {
        let kept = store.narration().mechanics_diagnostics();
        if !kept.iter().any(|held| held.as_object() == Some(&fault)) {
            store.narration().record_mechanics_diagnostic(fault);
        }
    }
}

/// The rule that failed on `tool`'s card: the declaration's path or the tool's own failure, as `rule`.
fn fault(tool: &CatalogTool, code: &str, rule: &str) -> JsonMap {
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

/// `state`'s participants in the order their cards are shown.
fn own_first<'a>(state: &'a CampaignState, players: &BTreeSet<String>) -> Vec<&'a Participant> {
    let mut participants: Vec<_> = state.participants.iter().collect();
    participants.sort_by_key(|participant| !players.contains(participant.participant_id()));
    participants
}

/// The faults that close `card`.
fn faults_of(tool: &CatalogTool, card: &Card) -> Faults {
    let closing = card.offer.findings.iter().filter(|finding| finding.refuses());
    closing
        .map(|finding| {
            let mut kept = fault(tool, finding.code, &finding.reason);
            kept.insert("choice".into(), finding.choice.clone().into());
            kept
        })
        .collect()
}

/// [`level_up_offers`] on an open store, and whether every read succeeded, so that the caller may
/// keep them.
pub(crate) fn offers_on(
    store: &AuthorityStore,
    campaign_id: &str,
    faults: &mut Faults,
) -> StoreResult<(LevelUpOffers, bool)> {
    let state = store.campaign_head(campaign_id)?.state;
    let declared = super::content_reads::decision_scope_declaration(store, &state)?;
    let players = crate::decision_scope::player_viewer_ids(&state, declared.as_ref());
    let Some(level) = action_for(store, campaign_id, Stage::Advancement)? else {
        return old_rules_offers(store, &state, declared.as_ref(), &players);
    };
    let between = action_for(store, campaign_id, Stage::BetweenLevels)?;
    let queued = declared.as_ref().map_or(Ok(BTreeSet::new()), |declared| queued(&state, declared))?;
    let mut offers = Vec::new();
    for participant in own_first(&state, &players) {
        let id = participant.participant_id();
        let cards = std::iter::once((&level, Stage::Advancement))
            .chain(between.iter().map(|tool| (tool, Stage::BetweenLevels)))
            .filter(|(tool, _)| participant.package_id() == tool.package_id)
            .filter_map(|(tool, stage)| Some((tool, card_of(tool, stage, &state, id, &json!({}))?)));
        for (tool, mut card) in cards {
            faults.extend(faults_of(tool, &card));
            if !due(&card) {
                continue;
            }
            let mut takes = false;
            if card.offer.stage == Stage::Advancement {
                match trial(tool, &state, id) {
                    Tried::Taken => takes = true,
                    Tried::NotNow => {}
                    Tried::Mistaken(record) => {
                        faults.push(record);
                        card.close(mistaken(Stage::Advancement));
                    }
                }
            }
            let mut offer = shown(tool, &state, id, players.contains(id), &card, faults);
            offer.insert("holds_start".into(), (takes && queued.contains(id)).into());
            offers.push(offer);
            // A level asks for what is missing too, so an open one goes first.
            if card.offer.open {
                break;
            }
        }
    }
    Ok((offers, true))
}

/// `character`'s card for `stage` with the answers so far.
pub async fn character_offer(
    store: &StoreHandle,
    campaign_id: &str,
    character: &str,
    stage: Stage,
    picks: Json,
) -> Result<JsonMap, ActionError> {
    let _operation = store.operation()?;
    let (campaign_id, character) = (campaign_id.to_owned(), character.to_owned());
    let mut faults = Faults::new();
    let (offer, faults) = store
        .call(move |store| {
            let state = store.campaign_head(&campaign_id)?.state;
            let offer = offer_on(store, &state, &character, stage, &picks, &mut faults);
            Ok((offer, faults))
        })
        .await?;
    keep_faults(store, faults);
    offer.map_err(ActionError::from)
}

fn offer_on(
    store: &AuthorityStore,
    state: &CampaignState,
    character: &str,
    stage: Stage,
    picks: &Json,
    faults: &mut Faults,
) -> Result<JsonMap, Failure> {
    let (tool, played) = readable(store, state, character, stage)?;
    let card = card_of(&tool, stage, state, character, picks).ok_or_else(unavailable)?;
    faults.extend(faults_of(&tool, &card));
    Ok(shown(&tool, state, character, played, &card, faults))
}

/// The action behind `character`'s card for `stage`, and whether the player plays them. The player reads
/// another character's sheet through a card only while something on it is theirs to choose.
fn readable(
    store: &AuthorityStore,
    state: &CampaignState,
    character: &str,
    stage: Stage,
) -> Result<(CatalogTool, bool), Failure> {
    let tool = action_for(store, &state.campaign_id, stage)?.ok_or_else(unavailable)?;
    let declared = super::content_reads::decision_scope_declaration(store, state)?;
    let played = crate::decision_scope::player_viewer_ids(state, declared.as_ref()).contains(character);
    if !played && !card_of(&tool, stage, state, character, &json!({})).as_ref().is_some_and(due) {
        return Err(unavailable());
    }
    Ok((tool, played))
}

/// Every level waiting for `character`, each with the choices the Ruleset recommends and what they
/// give; none when it recommends nothing. `given` holds the player's own answers, by level. `yours` are
/// a level's choices that are the player's, open or answered. `left` is the first level that can't be
/// taken yet: an answer of theirs is missing, or the action would refuse it.
pub async fn recommended_levels(
    store: &StoreHandle,
    campaign_id: &str,
    character: &str,
    given: Json,
) -> Result<JsonMap, ActionError> {
    let _operation = store.operation()?;
    let (campaign_id, character) = (campaign_id.to_owned(), character.to_owned());
    let mut faults = Faults::new();
    let (levels, faults) = store
        .call(move |store| {
            let state = store.campaign_head(&campaign_id)?.state;
            let held = readable(store, &state, &character, Stage::Advancement);
            let levels = held.map(|(tool, _)| recommended_on(&tool, &state, &character, &given, &mut faults));
            Ok((levels, faults))
        })
        .await?;
    keep_faults(store, faults);
    levels.map_err(ActionError::from)
}

fn recommended_on(
    tool: &CatalogTool,
    state: &CampaignState,
    character: &str,
    given: &Json,
    faults: &mut Faults,
) -> JsonMap {
    let mut levels = Vec::new();
    let mut left = Json::Null;
    let mut copy = read_context(state, JsonMap::new(), true);
    let mut reached = None;
    let recommends = tool.execute.level_rules().is_some_and(Rules::recommends);
    while let Some(level) = recommended_level(tool, &copy, character, given).filter(|_| recommends) {
        faults.extend(faults_of(tool, &level.card));
        // An action that leaves the character on the same level ends the list.
        if !level.card.offer.open || level.card.offer.next_level <= reached {
            break;
        }
        reached = level.card.offer.next_level;
        let Recommendation { card, choices, yours } = level;
        copy.parameters = action_parameters(character, &card.picks);
        let taken = if card.ready { Some(gives(tool, Stage::Advancement, &copy, faults)) } else { None };
        match taken {
            Some(Ok((gives, outcome))) => {
                levels.push(json!({
                    "next_level": reached, "picks": card.picks, "choices": choices, "yours": yours,
                    "gives": gives,
                }));
                copy = applied(&tool.package_id, &copy, &outcome);
            }
            refused => {
                left = json!({
                    "next_level": reached, "picks": card.picks, "choices": choices, "yours": yours,
                    "refused": refused.and_then(Result::err),
                });
                break;
            }
        }
    }
    let mut answer = JsonMap::new();
    answer.insert("character".into(), character.into());
    answer.insert("name".into(), name_of(state, character).into());
    answer.insert("campaign_revision".into(), state.revision.into());
    answer.insert("levels".into(), Json::Array(levels));
    answer.insert("left".into(), left);
    answer
}

/// `character`'s next level in `copy`: the player's own answers in `given`, and what the Ruleset
/// recommends for the rest.
fn recommended_level(
    tool: &CatalogTool,
    copy: &MechanicContext,
    character: &str,
    given: &Json,
) -> Option<Recommendation> {
    let rules: &Rules = tool.execute.level_rules()?;
    let held = rules.character_of(character, &copy.state, &copy.participants).ok()?;
    let campaign = campaign_of(&tool.package_id, &copy.state);
    let level = rules.recommend(Stage::Advancement, &held, &json!({}), &campaign);
    let own = level.card.offer.next_level.and_then(|next| given.get(next.to_string()));
    Some(match own {
        Some(picks) => rules.recommend(Stage::Advancement, &held, picks, &campaign),
        None => level,
    })
}

/// The characters with a starting level queued.
fn queued(state: &CampaignState, declared: &JsonMap) -> StoreResult<BTreeSet<String>> {
    let scope = decision_scope::project_campaign_preparation_scope(state, declared)
        .map_err(super::snapshots::projection_rejected)?;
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
enum Tried {
    /// It can be taken now.
    Taken,
    /// Its card is closed, or its action refuses what the rules recommend.
    NotNow,
    /// A mistake in the rules refuses it whatever is chosen: the private record of that.
    Mistaken(JsonMap),
}

/// How many other answers are tried once a mistake refuses the first ones. A level with more is left open, and
/// nobody waits for it.
const ANSWERS_TRIED: usize = 40;

thread_local! {
    /// The campaign whose levels were tried last on this store's thread, and what each trial said. Opening a story
    /// and every read of it ask again, and the answer stands for as long as the campaign does: its revision, its
    /// characters and the lock on its rules are all part of what is compared.
    static LAST_TRIED: RefCell<Option<(CampaignState, BTreeMap<String, Tried>)>> = const { RefCell::new(None) };
}

/// [`tried`], once for the campaign as it stands.
fn trial(tool: &CatalogTool, state: &CampaignState, character: &str) -> Tried {
    LAST_TRIED.with_borrow_mut(|last| {
        let (_, known) = match last.take() {
            Some(held) if held.0 == *state => last.insert(held),
            _ => last.insert((state.clone(), BTreeMap::new())),
        };
        known.entry(character.to_owned()).or_insert_with(|| tried(tool, state, character)).clone()
    })
}

/// Whether `character`'s next level can be taken now. Its action runs once with every choice answered. When a
/// mistake in the rules refuses that, other answers are tried, one choice at a time ([`Rules::changed`]), until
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
    let recommended = rules.recommend(Stage::Advancement, &held, &json!({}), &campaign).card;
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
        Err(None) if !recommended.ready => return Tried::Taken,
        Err(None) => return Tried::NotNow,
        Err(Some(mistake)) => mistake,
    };
    // A choice whose answers change what goes wrong is one the mistake is about. When none does, the record names
    // the ones left to the player, or else every choice whose answers were refused.
    let (mut about, mut refused) = (BTreeSet::new(), BTreeSet::new());
    for (count, (choice, picks)) in Rules::changed(&first).enumerate() {
        if count == ANSWERS_TRIED {
            return Tried::NotNow;
        }
        // One changed answer usually leaves the others good. Only when it doesn't are they worked out again.
        let mut ran = run(&picks);
        if ran.as_ref().is_err_and(|other| other.as_ref() != Some(&mistake)) {
            let again = rules.answered(Stage::Advancement, &held, &picks, &campaign);
            ran = answers(again).and_then(|picks| run(&picks));
        }
        match ran {
            Ok(()) => return Tried::Taken,
            Err(Some(other)) if other != mistake => about.insert(choice),
            Err(_) => refused.insert(choice),
        };
    }
    if about.is_empty() {
        about.extend(recommended.missing);
    }
    if about.is_empty() {
        about = refused;
    }
    if !mistake.contains_key("choice") {
        mistake.insert("choice".into(), about.into_iter().collect::<Vec<_>>().join(", ").into());
    }
    Tried::Mistaken(mistake)
}

/// Whether the rules give this character something to choose now, or once what holds it is over.
fn due(card: &Card) -> bool {
    card.offer.open || card.offer.waiting
}

/// The card's button: the Ruleset's action, for the character and the picks in `selection`, which says
/// `between_levels` for a choice outside a level. The action checks the picks itself.
pub(super) fn resolve_level_up(
    store: &AuthorityStore,
    state: &CampaignState,
    selection: &Json,
) -> Result<ResolvedControl, Failure> {
    let stage = match selection.get("between_levels") {
        None => Stage::Advancement,
        Some(_) => Stage::BetweenLevels,
    };
    let keys = if stage == Stage::BetweenLevels { 3 } else { 2 };
    let named = selection.get("between_levels").is_none_or(|named| *named == json!(true));
    let (Some(character), Some(picks @ Json::Object(_)), true) = (
        selection.get("character").and_then(Json::as_str),
        selection.get("picks"),
        named && selection.as_object().is_some_and(|selection| selection.len() == keys),
    ) else {
        return Err(rejected("The level-up card sent something other than a character and picks"));
    };
    let tool = action_for(store, &state.campaign_id, stage)?.ok_or_else(unavailable)?;
    let label = if stage == Stage::BetweenLevels { "Choose" } else { "Level up" };
    let parameters = action_parameters(character, picks);
    let actor_parameter = Some(ACTION_PARAMETERS[0].into());
    Ok(ResolvedControl { tool, parameters, label: label.into(), actor_parameter })
}

/// The action's inputs for `character` and these picks.
fn action_parameters(character: &str, picks: &Json) -> JsonMap {
    let [id, state_id, given] = ACTION_PARAMETERS;
    let mut parameters = JsonMap::new();
    parameters.insert(id.into(), character.into());
    parameters.insert(state_id.into(), character.into());
    parameters.insert(given.into(), picks.clone());
    parameters
}

fn unavailable() -> Failure {
    rejected("This card is unavailable")
}

/// The campaign's primary Ruleset's action that carries out `stage`, if it names one.
fn action_for(store: &AuthorityStore, campaign_id: &str, stage: Stage) -> StoreResult<Option<CatalogTool>> {
    primary_tool(store, campaign_id, |tool| tool.execute.rules_of(stage).is_some())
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

/// `character`'s card for `stage`; `None` when these rules don't build that kind of character.
fn card_of(
    tool: &CatalogTool,
    stage: Stage,
    state: &CampaignState,
    character: &str,
    picks: &Json,
) -> Option<Card> {
    let rules: &Rules = tool.execute.rules_of(stage)?;
    let held = rules.character_of(character, &state.state, &participants(state)).ok()?;
    Some(rules.card(stage, &held, picks, &campaign_of(&tool.package_id, &state.state)))
}

fn participants(state: &CampaignState) -> JsonMap {
    let context = |participant| participant_context(participant);
    state.participants.iter().map(|held| (held.participant_id().to_owned(), context(held))).collect()
}

/// The card as the page reads it, with who it is for and whether the player plays them, the campaign
/// revision it was read at, and the tools whose result told the story about the level.
fn shown(
    tool: &CatalogTool,
    state: &CampaignState,
    character: &str,
    played: bool,
    card: &Card,
    faults: &mut Faults,
) -> JsonMap {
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
        match gives(
            tool,
            card.offer.stage,
            &read_context(state, action_parameters(character, &card.picks), true),
            faults,
        ) {
            Ok((gives, _)) => {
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

/// What the answers give: every row of the action's result card, from a run of `context` on a copy,
/// and that run with every die at its lowest. `Err` is why the action would refuse.
fn gives(
    tool: &CatalogTool,
    stage: Stage,
    context: &MechanicContext,
    faults: &mut Faults,
) -> Result<(Vec<Json>, MechanicOutcome), String> {
    let mut run = |rolls| -> Result<(Vec<Json>, MechanicOutcome), String> {
        match tool.execute.run(&tool.name, context, Some("level_up_card"), rolls) {
            Ok(outcome) => {
                let card = outcome.result.get("result_card");
                let part = |part| card.and_then(|card| card.get(part)).and_then(Json::as_array);
                let rows = [part("summary"), part("details")].into_iter().flatten().flatten();
                Ok((rows.cloned().collect(), outcome))
            }
            Err(MechanicFailure::Rejected(error)) => Err(error.message().to_owned()),
            Err(failure) => {
                faults.push(failed(tool, &failure));
                Err(mistaken(stage).to_owned())
            }
        }
    };
    let ((low, outcome), (high, _)) = (run(Rolls::Lowest)?, run(Rolls::Highest)?);
    Ok((low.iter().filter_map(|row| either_roll(row, &high)).collect(), outcome))
}

/// The private record of a run that failed in the rules themselves.
fn failed(tool: &CatalogTool, failure: &MechanicFailure) -> JsonMap {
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
    for participant in own_first(state, players) {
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
