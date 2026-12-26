//! The owner's options projection: for each character the player controls, every control the
//! panels offer it, with whether it can be done now, the reason in the player's words when it
//! can't, its cost as data and as text, the inputs still to pick, and each declared choice's
//! values, each decided the same way.
//!
//! One decision: every option and every value goes through [`direct_actions::decide_resolved`],
//! the same function the availability check runs on the player's whole selection. An option is
//! decided before the player picks: the inputs a map or panel picks (a target, a point, a spell,
//! a drafted loadout) and the facts the engine measures are open, and what reads one of them is
//! left to the check on the pick. Nothing here holds a rule of its own.
//!
//! It reads the campaign head, not its history, so its cost doesn't grow with the campaign.
//!
//! - A control whose `granted_when` is false for a character isn't listed for it. One whose rules
//!   are from before the declaration asks the newest version of the same Ruleset this app has
//!   ([`super::control_grants`]); what that doesn't answer either is listed with `granted` null.
//! - A control that binds the character is listed under it; a control that binds no character
//!   (a party's rest, a table's pieces) is listed once, under `shared`, if any character has it.
//! - A control that only gives the player words for the Game Master runs nothing, so there is
//!   nothing to refuse: it is listed under each character that has it, marked `asks_gm`. The same
//!   on every host: one without a Game Master says so itself.
//! - A control with a `status` keeps a line on its character, and what is asked before it runs.
//! - What a tool has the player read before using it (`cautions`) comes with the option, for the
//!   value it is about.
//! - A tool that helps its target says so (`helps`), as a whole or for the values that make it a help,
//!   so that a panel doesn't draw a friend like the target of an attack.
//! - A map's cast gives each spell the character can cast with it, with each slot, decided with
//!   the target still to pick.
//! - A choice from a list gives each value with its label and its own decision; a bounded number
//!   gives its range, and the number picked is checked on the pick.

use super::actions::{participant_context, ActionError};
use super::content_reads::CatalogTool;
use super::control_grants::{self, Grant, NewerRules};
use super::direct_actions::{self, Failure, Moment, ShownCost};
use crate::action_sequences::ResolvedControl;
use crate::bundled_packages::BundledPackages;
use crate::package_mechanic::{ControlNames, PlayerActionChecker};
use crate::ruleset_check::rules_controls::{CHARACTER_ROOTS, CHOICE_ROOTS};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignHead, CampaignSnapshot, CampaignState};
use sylvia_domain::json_read::python_text;
use sylvia_domain::package_library::Renderer;
use sylvia_engine::exec::spending::TurnCount;
use sylvia_store::{AuthorityStore, StoreHandle};

/// The selection source a panel fills with the character itself.
const ACTOR_SOURCE: &str = "actor";
/// The selection source of a loadout the player drafts on the panel.
const DRAFTED_SOURCE: &str = "declared_action";
/// The selection sources of a map's cast choice.
const SPELL_SOURCE: &str = "spell";
const SLOT_SOURCE: &str = "slot";

/// Everything the panels offer the player at one revision.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerOptions {
    pub campaign_id: String,
    pub revision: i64,
    /// Why no control can be used now, whichever it is.
    pub closed: Option<&'static str>,
    /// Whether each answer has counted everything the queued steps spend and give. False when one of
    /// them can't be known before it runs; then only declared costs are counted.
    pub queue_counted: bool,
    pub characters: Vec<CharacterOptions>,
    /// The controls that bind no character, once each.
    pub shared: Vec<PlayerOption>,
}

/// One character's controls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CharacterOptions {
    pub id: String,
    /// What the Ruleset's turn gives it and what is left; empty when the Ruleset declares nothing.
    pub turn: Vec<TurnCount>,
    pub options: Vec<PlayerOption>,
}

/// The owner's answer for one option or one value of a choice.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Answer {
    pub available: bool,
    /// Why it can't be done now, in the player's words.
    pub reason: Option<String>,
    pub cost: Option<ShownCost>,
}

impl Answer {
    fn yes(cost: Option<ShownCost>) -> Self {
        Self { available: true, reason: None, cost }
    }

    fn no(reason: String) -> Self {
        Self { available: false, reason: Some(reason), cost: None }
    }
}

/// One control a character has.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerOption {
    /// The panel, and the control on it.
    pub surface: Json,
    pub action: Json,
    pub label: String,
    /// `true` when the character has it; `null` when no rules say who has it.
    pub granted: Option<bool>,
    /// Whether it only gives the player words for the Game Master, and runs nothing.
    pub asks_gm: bool,
    /// Whether the campaign's own rules say what it costs, so `answer` refuses what can't be paid.
    /// When they don't, the panel's own hint about its cost still counts, as a refusal only.
    pub cost_declared: bool,
    #[serde(flatten)]
    pub answer: Answer,
    /// The inputs still to pick.
    pub open: BTreeSet<String>,
    /// Each declared choice, by the input it fills.
    pub choices: BTreeMap<String, Choice>,
    /// A map's cast: each spell the character can cast with it, with each of its slots.
    pub casts: Vec<Cast>,
    /// The line the control keeps on its character.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<Status>,
    /// What the player should read before using it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub cautions: Vec<Caution>,
    /// What makes using it a help to its target.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub helps: Vec<Helps>,
}

/// A line on a character that stands as long as it has the control.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Status {
    pub text: String,
    /// What is asked before the control runs; nothing is asked without it.
    pub confirm: Option<String>,
}

/// A line to read before using a control. It never turns the control off.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Caution {
    /// The input and the value of it the line is about; both `null` for the control as a whole.
    pub input: Option<String>,
    pub value: Json,
    pub text: String,
}

/// The input and the value of it with which a control helps its target; both `null` when it always does.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Helps {
    pub input: Option<String>,
    pub value: Json,
}

/// One spell and slot of a map's cast (`castable_spells`), decided on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Cast {
    pub spell: Json,
    pub slot: Json,
    #[serde(flatten)]
    pub answer: Answer,
}

/// What a declared choice offers.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Choice {
    Values(Vec<ChoiceValue>),
    Range { min: Option<Json>, max: Option<Json> },
}

/// One value the player can pick, decided on its own.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChoiceValue {
    pub value: Json,
    pub label: String,
    #[serde(flatten)]
    pub answer: Answer,
}

/// The options of each character the player controls, at the campaign's current revision, with the
/// steps in `queued` (`{"source", "selection"}` each, in order) ahead of them.
pub async fn player_options(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    campaign_id: &str,
    queued: &Json,
) -> Result<PlayerOptions, ActionError> {
    let queued = direct_actions::control_requests(queued)?;
    let _operation = store.operation()?;
    let busy = store.lanes().work.count(campaign_id) != 0;
    let (bundled, campaign_id) = (Arc::clone(bundled), campaign_id.to_owned());
    store
        .call(move |store| Ok(options_on(store, &bundled, &campaign_id, &queued, busy)))
        .await?
        .map_err(ActionError::from)
}

/// What one read decides with: the moment every decision shares, and the tools.
struct Reads<'a> {
    store: &'a AuthorityStore,
    moment: Moment<'a>,
    exposed: Vec<CatalogTool>,
    unexposed: Option<Vec<CatalogTool>>,
    newer: NewerRules<'a>,
}

impl Reads<'_> {
    /// Every tool, those the player can't call now included; read once, when first needed.
    fn unexposed(&mut self) -> Result<&[CatalogTool], Failure> {
        if self.unexposed.is_none() {
            let campaign_id = &self.moment.campaign.campaign_id;
            self.unexposed = Some(super::content_reads::catalog_on(self.store, campaign_id, false, true)?);
        }
        Ok(self.unexposed.as_deref().unwrap_or_default())
    }
}

/// One control as the record declares it, on its surface.
struct Control<'a> {
    surface: &'a Json,
    renderer: Option<Renderer>,
    source: &'a Json,
    action: &'a Json,
    label: String,
    /// The tool it runs; `None` for one that only gives the player words for the Game Master.
    intent: Option<&'a str>,
    /// Which selection source fills each input.
    bindings: BTreeMap<&'a str, &'a Json>,
}

impl<'a> Control<'a> {
    fn of(surface: &'a Json, renderer: Option<Renderer>, source: &'a Json, action: &'a Json) -> Self {
        Self {
            surface,
            renderer,
            source,
            action,
            label: python_text(action.get("label").or_else(|| action.get("id")).unwrap_or(&Json::Null)),
            intent: action.get("intent").and_then(Json::as_str),
            bindings: entries(action.get("bindings")).collect(),
        }
    }

    /// The input the control fills from a selection source.
    fn input_from(&self, selection: &str) -> Option<&'a str> {
        self.bindings.iter().find(|(_, source)| **source == selection).map(|(input, _)| *input)
    }

    /// The input the control fills with the character it is used for.
    fn character_input(&self) -> Option<&'a str> {
        self.input_from(ACTOR_SOURCE)
    }

    fn choices(&self) -> impl Iterator<Item = (&'a str, &'a Json)> {
        entries(self.action.get("choices"))
    }
}

/// An object's entries; nothing for anything else.
fn entries(value: Option<&Json>) -> impl Iterator<Item = (&str, &Json)> {
    value.and_then(Json::as_object).into_iter().flatten().map(|(key, item)| (key.as_str(), item))
}

fn options_on(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    campaign_id: &str,
    queued: &[Json],
    busy: bool,
) -> Result<PlayerOptions, Failure> {
    let head = store.campaign_head(campaign_id)?;
    let campaign = &head.state;
    let snapshot = (!queued.is_empty()).then(|| current_only(&head));
    let mut moment = Moment::of(store, campaign, busy)?;
    if let Some(snapshot) = &snapshot {
        moment = moment.after(store, snapshot, queued)?;
    }
    let declared = super::content_reads::decision_scope_declaration(store, campaign)?;
    let mut characters: Vec<String> =
        crate::decision_scope::player_viewer_ids(campaign, declared.as_ref()).into_iter().collect();
    if characters.is_empty() {
        characters = moment.actors();
    }
    let surfaces = direct_actions::player_surfaces(store, campaign_id)?;
    let mut reads = Reads {
        store,
        moment,
        exposed: super::content_reads::catalog_on(store, campaign_id, false, false)?,
        unexposed: None,
        newer: NewerRules::new(bundled),
    };
    let controls: Vec<Control<'_>> = surfaces
        .iter()
        .flat_map(|surface| {
            let of = |key: &str| surface.get(key).unwrap_or(&Json::Null);
            let (id, source, renderer) = (of("id"), of("source"), Renderer::named(surface.get("renderer")));
            of("actions")
                .as_array()
                .into_iter()
                .flatten()
                .map(move |action| Control::of(id, renderer, source, action))
        })
        .collect();
    let (own, unbound): (Vec<&Control<'_>>, Vec<&Control<'_>>) =
        controls.iter().partition(|control| control.intent.is_none() || control.character_input().is_some());
    let mut listed = Vec::new();
    for character in &characters {
        let mut options = Vec::new();
        for control in &own {
            let grant = granted(&mut reads, control, character)?;
            if grant != Grant::No {
                options.push(option(&mut reads, control, Some(character), grant)?);
            }
        }
        let checker = reads.exposed.iter().find_map(|tool| tool.check_player_action.as_ref());
        let turn = match checker {
            Some(checker) => reads.moment.turn_counts(checker, character)?,
            None => Vec::new(),
        };
        listed.push(CharacterOptions { id: character.clone(), turn, options });
    }
    let mut shared = Vec::new();
    for control in &unbound {
        let mut anyone = if characters.is_empty() { Grant::Yes } else { Grant::No };
        for character in &characters {
            match granted(&mut reads, control, character)? {
                Grant::Yes => anyone = Grant::Yes,
                Grant::NotKnown if anyone == Grant::No => anyone = Grant::NotKnown,
                _ => {}
            }
        }
        if anyone != Grant::No {
            shared.push(option(&mut reads, control, characters.first().map(String::as_str), anyone)?);
        }
    }
    Ok(PlayerOptions {
        campaign_id: campaign_id.to_owned(),
        revision: campaign.revision,
        closed: reads.moment.closed(),
        queue_counted: reads.moment.counts_the_queue(),
        characters: listed,
        shared,
    })
}

/// The campaign as the panels' resolvers read it: its records now, without its history.
fn current_only(head: &CampaignHead) -> CampaignSnapshot {
    CampaignSnapshot {
        state: head.state.clone(),
        actions: Vec::new(),
        events: Vec::new(),
        mutations: Vec::new(),
        consequences: Vec::new(),
        turns: head.turns.clone(),
        continuity: head.continuity.clone(),
    }
}

/// The tool a control runs, and whether the player may call it now; `None` when the Ruleset has
/// no one tool for it.
fn tool_for(reads: &mut Reads<'_>, intent: &str) -> Result<Option<(CatalogTool, bool)>, Failure> {
    let named = |tools: &[CatalogTool]| -> Vec<CatalogTool> {
        tools.iter().filter(|tool| tool.name == intent).cloned().collect()
    };
    if let Ok([tool]) = <[_; 1]>::try_from(named(&reads.exposed)) {
        return Ok(Some((tool, true)));
    }
    Ok(<[_; 1]>::try_from(named(reads.unexposed()?)).ok().map(|[tool]| (tool, false)))
}

/// The names a control's own declarations read for a character, as the ruleset check reads them
/// (`rules_controls`): its participant record and its entity, and for a choice the campaign's
/// state and fight. `definitions` comes from the Ruleset itself, and `value` is a listed value.
pub(super) fn character_names(
    campaign: &CampaignState,
    package_id: &str,
    character: Option<&str>,
) -> ControlNames {
    let root = |key: &str| campaign.state.get(&format!("{package_id}.{key}")).cloned().unwrap_or(Json::Null);
    let [record, entity] = CHARACTER_ROOTS;
    let [state, combat, _, _] = CHOICE_ROOTS;
    let mut names = ControlNames::from([(state, root("state")), (combat, root("combat"))]);
    if let Some(character) = character {
        let participant = campaign.participants.iter().find(|item| item.participant_id() == character);
        names.insert(record, participant.map_or(Json::Null, participant_context));
        names.insert(entity, root("entities").get(character).cloned().unwrap_or(Json::Null));
    }
    names
}

/// The tool whose Ruleset evaluates what a control declares: the one it runs, or for one that runs
/// none, any tool of the character's own Ruleset.
fn evaluating_tool(
    reads: &mut Reads<'_>,
    control: &Control<'_>,
    character: &str,
) -> Result<Option<CatalogTool>, Failure> {
    if let Some(intent) = control.intent {
        return Ok(tool_for(reads, intent)?.map(|(tool, _)| tool));
    }
    let participants = &reads.moment.campaign.participants;
    let Some(own) = participants.iter().find(|item| item.participant_id() == character) else {
        return Ok(None);
    };
    let of_own_ruleset = |tool: &&CatalogTool| {
        tool.package_id == own.fields().package_id && tool.check_player_action.is_some()
    };
    if let Some(tool) = reads.exposed.iter().find(of_own_ruleset) {
        return Ok(Some(tool.clone()));
    }
    Ok(reads.unexposed()?.iter().find(of_own_ruleset).cloned())
}

/// Whether the character has the control at all, as [`super::control_grants`] says. An expression
/// of the campaign's own rules that doesn't evaluate grants nothing.
fn granted(reads: &mut Reads<'_>, control: &Control<'_>, character: &str) -> Result<Grant, Failure> {
    let Some(tool) = evaluating_tool(reads, control, character)? else {
        let undeclared = control.action.get("granted_when").is_none();
        return Ok(if undeclared { Grant::NotKnown } else { Grant::No });
    };
    let campaign = reads.moment.campaign;
    if let Some(granted_when) = control.action.get("granted_when") {
        let names = character_names(campaign, &tool.package_id, Some(character));
        return Ok(control_grants::evaluated(&tool, granted_when, &names).unwrap_or(Grant::No));
    }
    let id = control.action.get("id").unwrap_or(&Json::Null);
    reads.newer.grant(reads.store, campaign, &tool, (control.surface, id), character)
}

/// A control before the player picks: its tool with the inputs known so far, and the inputs
/// still to pick.
#[derive(Clone)]
struct Unpicked {
    control: ResolvedControl,
    callable: bool,
    open: BTreeSet<String>,
}

/// A control's inputs for a character before the player picks: the fixed inputs, the character
/// where the control binds it, and the inputs still to pick. A party, unit list or inventory panel
/// whose selection is the character alone resolves through its own panel, as the check does.
fn unpicked(
    campaign: &CampaignState,
    control: &Control<'_>,
    character: Option<&str>,
    tool: CatalogTool,
    callable: bool,
) -> Result<Unpicked, Failure> {
    let invalid =
        || -> Failure { crate::common::rejected_with("Panel action is invalid", "panel_action_invalid") };
    let fixed = control.action.get("params").and_then(Json::as_object).ok_or_else(invalid)?;
    let action = control.action.as_object().ok_or_else(invalid)?;
    let drafted = control.bindings.values().any(|source| **source == DRAFTED_SOURCE);
    let mut parameters = fixed.clone();
    let mut open = BTreeSet::new();
    if let (
        Some(character),
        Some(kind @ (Renderer::Party | Renderer::UnitList | Renderer::Inventory)),
        false,
    ) = (character, control.renderer, drafted || control.bindings.is_empty())
    {
        let data = crate::tactical_grid::resolve_surface_source(
            control.source,
            &campaign.state,
            &campaign.participants,
        )?;
        let selection = json!({ACTOR_SOURCE: character});
        parameters = if kind == Renderer::Inventory {
            crate::player_actions::resolve_inventory_action_parameters(action, &selection, &data)?
        } else {
            crate::player_actions::resolve_party_action_parameters(
                action,
                &selection,
                &data,
                kind == Renderer::UnitList,
            )?
        };
    } else {
        for (input, source) in &control.bindings {
            match (source.as_str(), character) {
                (Some(ACTOR_SOURCE), Some(character)) => {
                    parameters.insert((*input).to_owned(), Json::from(character));
                }
                _ => {
                    open.insert((*input).to_owned());
                }
            }
        }
    }
    // A choice's input is picked: the option itself is decided with it open.
    open.extend(
        control
            .choices()
            .filter(|(input, _)| !parameters.contains_key(*input))
            .map(|(input, _)| input.to_owned()),
    );
    // A copy of an input still to pick is as open as that input.
    let copies = direct_actions::copied_inputs(&tool);
    let copied_later = copies.into_iter().filter(|(input, source)| {
        open.contains(source) && !parameters.contains_key(source) && !parameters.contains_key(input)
    });
    let copied_later: Vec<String> = copied_later.map(|(input, _)| input).collect();
    open.extend(copied_later);
    let actor_parameter =
        tool.player_controls.actor_parameter.clone().or_else(|| control.character_input().map(str::to_owned));
    let mut control = ResolvedControl { tool, parameters, label: control.label.clone(), actor_parameter };
    direct_actions::fill_copied_inputs(&mut control);
    Ok(Unpicked { control, callable, open })
}

/// The owner's decision for a control's inputs so far.
fn decide(reads: &Reads<'_>, unpicked: Unpicked) -> Result<Answer, Failure> {
    let Unpicked { control, callable, open } = unpicked;
    if let Some(closed) = reads.moment.closed() {
        return Ok(Answer::no(closed.to_owned()));
    }
    let decided = if callable || reads.moment.offers_after_the_queue(&control.tool) {
        direct_actions::decide_after_queue(&control, &reads.moment, &open)
    } else {
        Err(direct_actions::not_callable_reason(reads.store, reads.moment.campaign, &control, &open)?)
    };
    Ok(match decided {
        Ok(cost) => Answer::yes(ShownCost::of(cost)),
        Err(failure) => Answer::no(direct_actions::availability_reason(failure)?),
    })
}

/// One option: the control for a character (or for no one, a shared control), decided.
fn option(
    reads: &mut Reads<'_>,
    control: &Control<'_>,
    character: Option<&str>,
    grant: Grant,
) -> Result<PlayerOption, Failure> {
    let mut option = PlayerOption {
        surface: control.surface.clone(),
        action: control.action.get("id").cloned().unwrap_or(Json::Null),
        label: control.label.clone(),
        granted: (grant == Grant::Yes).then_some(true),
        asks_gm: control.intent.is_none(),
        cost_declared: false,
        answer: Answer::yes(None),
        open: BTreeSet::new(),
        choices: BTreeMap::new(),
        casts: Vec::new(),
        status: None,
        cautions: Vec::new(),
        helps: Vec::new(),
    };
    let Some(intent) = control.intent else { return Ok(option) };
    let resolved = match tool_for(reads, intent)? {
        None => Err(direct_actions::no_rule()),
        Some((tool, callable)) => {
            option.cost_declared =
                tool.check_player_action.as_ref().is_some_and(PlayerActionChecker::declares_cost);
            unpicked(reads.moment.campaign, control, character, tool, callable)
        }
    };
    match resolved {
        Err(failure) => option.answer = Answer::no(direct_actions::availability_reason(failure)?),
        Ok(unpicked) => {
            option.status = status(reads, control, &unpicked.control.tool, character);
            for (input, declared) in control.choices() {
                option
                    .choices
                    .insert(input.to_owned(), choice(reads, &unpicked, character, input, declared)?);
            }
            // What the player may read about: the control as a whole, then each value they can pick.
            let mut picks: Vec<Option<(&str, &Json)>> = vec![None];
            if let (Some(spell), Some(slot), Some(character)) =
                (control.input_from(SPELL_SOURCE), control.input_from(SLOT_SOURCE), character)
            {
                option.casts = casts(reads, control, &unpicked, (spell, slot), character)?;
                picks.extend(option.casts.iter().map(|cast| Some((spell, &cast.spell))));
                picks.dedup();
            }
            for (input, choice) in &option.choices {
                let Choice::Values(values) = choice else { continue };
                picks.extend(values.iter().map(|value| Some((input.as_str(), &value.value))));
            }
            let checker = unpicked.control.tool.check_player_action.as_ref();
            for picked in picks {
                option.cautions.extend(cautions(reads, &unpicked, picked));
                if checker.is_some_and(|checker| checker.helps(picked)) {
                    let (input, value) = picked.unzip();
                    option.helps.push(Helps {
                        input: input.map(str::to_owned),
                        value: value.cloned().unwrap_or(Json::Null),
                    });
                }
            }
            option.open.clone_from(&unpicked.open);
            option.answer = decide(reads, unpicked)?;
        }
    }
    Ok(option)
}

/// The line a control declares for its character, in the Ruleset's words. One that doesn't work out to
/// words is no line; the control is then drawn like any other.
fn status(
    reads: &Reads<'_>,
    control: &Control<'_>,
    tool: &CatalogTool,
    character: Option<&str>,
) -> Option<Status> {
    let declared = control.action.get("status")?;
    let checker = tool.check_player_action.as_ref()?;
    let names = character_names(reads.moment.campaign, &tool.package_id, character);
    let words = |key: &str| match checker.evaluate(declared.get(key)?.as_str()?, &names)? {
        Json::String(words) if !words.trim().is_empty() => Some(words),
        _ => None,
    };
    Some(Status { text: words("text")?, confirm: words("confirm") })
}

/// The lines about one value of an input, or about the control as a whole.
fn cautions(reads: &Reads<'_>, unpicked: &Unpicked, picked: Option<(&str, &Json)>) -> Vec<Caution> {
    let mut about = unpicked.clone();
    if let Some((input, value)) = picked {
        about.open.remove(input);
        about.control.parameters.insert(input.to_owned(), value.clone());
        direct_actions::fill_copied_inputs(&mut about.control);
    }
    let lines = reads.moment.cautions(&about.control, picked.map(|(input, _)| input), &about.open);
    let (input, value) = picked.unzip();
    lines
        .into_iter()
        .map(|text| Caution {
            input: input.map(str::to_owned),
            value: value.cloned().unwrap_or(Json::Null),
            text,
        })
        .collect()
}

/// Each spell and slot of the map's `castable_spells` the character can cast with this control.
fn casts(
    reads: &Reads<'_>,
    control: &Control<'_>,
    unpicked: &Unpicked,
    (spell_input, slot_input): (&str, &str),
    character: &str,
) -> Result<Vec<Cast>, Failure> {
    let campaign = reads.moment.campaign;
    let data = crate::tactical_grid::resolve_surface_source(
        control.source,
        &campaign.state,
        &campaign.participants,
    )?;
    let castable = crate::tactical_grid::cast_choices(&data, character);
    let mut casts = Vec::new();
    for choice in castable.as_array().into_iter().flatten() {
        let elsewhere =
            choice.get("targeting").is_some_and(|aim| Some(&aim["action"]) != control.action.get("id"));
        if elsewhere {
            continue;
        }
        for slot in choice["slots"].as_array().into_iter().flatten() {
            let mut picked = unpicked.clone();
            for (input, value) in [(spell_input, &choice["spell"]), (slot_input, slot)] {
                picked.open.remove(input);
                picked.control.parameters.insert(input.to_owned(), value.clone());
            }
            casts.push(Cast {
                spell: choice["spell"].clone(),
                slot: slot.clone(),
                answer: decide(reads, picked)?,
            });
        }
    }
    Ok(casts)
}

/// One declared choice: each value from its list with its label and its own decision, or its
/// range. A list or bound that doesn't evaluate offers nothing.
fn choice(
    reads: &Reads<'_>,
    unpicked: &Unpicked,
    character: Option<&str>,
    input: &str,
    declared: &Json,
) -> Result<Choice, Failure> {
    let tool = &unpicked.control.tool;
    let Some(checker) = &tool.check_player_action else { return Ok(Choice::Values(Vec::new())) };
    let mut names = character_names(reads.moment.campaign, &tool.package_id, character);
    let evaluated = |within: &Json, key: &str, names: &ControlNames| {
        within.get(key).and_then(Json::as_str).and_then(|expression| checker.evaluate(expression, names))
    };
    if let Some(range) = declared.get("range") {
        return Ok(Choice::Range {
            min: evaluated(range, "min", &names),
            max: evaluated(range, "max", &names),
        });
    }
    let Some(Json::Array(values)) = evaluated(declared, "from", &names) else {
        return Ok(Choice::Values(Vec::new()));
    };
    let [_, _, _, value_name] = CHOICE_ROOTS;
    let mut listed = Vec::new();
    for value in values {
        names.insert(value_name, value.clone());
        let label = python_text(&evaluated(declared, "label", &names).unwrap_or_else(|| value.clone()));
        let mut picked = unpicked.clone();
        picked.open.remove(input);
        picked.control.parameters.insert(input.to_owned(), value.clone());
        // The pick settles its copies too.
        direct_actions::fill_copied_inputs(&mut picked.control);
        for (copy, source) in direct_actions::copied_inputs(&picked.control.tool) {
            if source == input {
                picked.open.remove(&copy);
            }
        }
        listed.push(ChoiceValue { value, label, answer: decide(reads, picked)? });
    }
    Ok(Choice::Values(listed))
}
