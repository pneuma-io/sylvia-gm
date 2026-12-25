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
//! - A control whose `granted_when` is false for a character isn't listed for it. A control
//!   without `granted_when` (a package from before the declaration) is listed for every
//!   character, as the panels always offered it.
//! - A control that binds the character is listed under it; a control that binds no character
//!   (a party's rest, a table's pieces) is listed once, under `shared`, if any character has it.
//! - A choice from a list gives each value with its label and its own decision; a bounded number
//!   gives its range, and the number picked is checked on the pick.

use super::actions::{participant_context, ActionError};
use super::content_reads::CatalogTool;
use super::direct_actions::{self, Failure, Moment, ShownCost};
use crate::action_sequences::ResolvedControl;
use crate::package_mechanic::ControlNames;
use crate::ruleset_check::rules_controls::{CHARACTER_ROOTS, CHOICE_ROOTS};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::Json;
use sylvia_domain::authority::CampaignState;
use sylvia_domain::json_read::python_text;
use sylvia_domain::package_library::Renderer;
use sylvia_store::{AuthorityStore, StoreHandle};

/// The selection source a panel fills with the character itself.
const ACTOR_SOURCE: &str = "actor";
/// The selection source of a loadout the player drafts on the panel.
const DRAFTED_SOURCE: &str = "declared_action";

/// Everything the panels offer the player at one revision.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlayerOptions {
    pub campaign_id: String,
    pub revision: i64,
    pub characters: Vec<CharacterOptions>,
    /// The controls that bind no character, once each.
    pub shared: Vec<PlayerOption>,
}

/// One character's controls.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CharacterOptions {
    pub id: String,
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
    #[serde(flatten)]
    pub answer: Answer,
    /// The inputs still to pick.
    pub open: BTreeSet<String>,
    /// Each declared choice, by the input it fills.
    pub choices: BTreeMap<String, Choice>,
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

/// The options of each character the player controls, at the campaign's current revision.
pub async fn player_options(store: &StoreHandle, campaign_id: &str) -> Result<PlayerOptions, ActionError> {
    let _operation = store.operation()?;
    let busy = store.lanes().work.count(campaign_id) != 0;
    let campaign_id = campaign_id.to_owned();
    store.call(move |store| Ok(options_on(store, &campaign_id, busy))).await?.map_err(ActionError::from)
}

/// What one read decides with: the moment every decision shares, and the tools.
struct Reads<'a> {
    store: &'a AuthorityStore,
    moment: Moment<'a>,
    exposed: Vec<CatalogTool>,
    unexposed: Option<Vec<CatalogTool>>,
}

/// One control as the record declares it, on its surface.
struct Control<'a> {
    surface: &'a Json,
    renderer: Option<Renderer>,
    source: &'a Json,
    action: &'a Json,
    label: String,
    /// The tool it runs.
    intent: &'a str,
    /// Which selection source fills each input.
    bindings: BTreeMap<&'a str, &'a Json>,
}

impl<'a> Control<'a> {
    /// `None` for an action that runs nothing (it only puts words in the message box).
    fn of(surface: &'a Json, renderer: Option<Renderer>, source: &'a Json, action: &'a Json) -> Option<Self> {
        Some(Self {
            surface,
            renderer,
            source,
            action,
            label: python_text(action.get("label").or_else(|| action.get("id")).unwrap_or(&Json::Null)),
            intent: action.get("intent")?.as_str()?,
            bindings: entries(action.get("bindings")).collect(),
        })
    }

    /// The input the control fills with the character it is used for.
    fn character_input(&self) -> Option<&'a str> {
        self.bindings.iter().find(|(_, source)| **source == ACTOR_SOURCE).map(|(input, _)| *input)
    }

    fn choices(&self) -> impl Iterator<Item = (&'a str, &'a Json)> {
        entries(self.action.get("choices"))
    }
}

/// An object's entries; nothing for anything else.
fn entries(value: Option<&Json>) -> impl Iterator<Item = (&str, &Json)> {
    value.and_then(Json::as_object).into_iter().flatten().map(|(key, item)| (key.as_str(), item))
}

fn options_on(store: &AuthorityStore, campaign_id: &str, busy: bool) -> Result<PlayerOptions, Failure> {
    let head = store.campaign_head(campaign_id)?;
    let campaign = &head.state;
    let moment = Moment::of(store, campaign, busy)?;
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
                .filter_map(move |action| Control::of(id, renderer, source, action))
        })
        .collect();
    let (own, unbound): (Vec<&Control<'_>>, Vec<&Control<'_>>) =
        controls.iter().partition(|control| control.character_input().is_some());
    let mut listed = Vec::new();
    for character in &characters {
        let mut options = Vec::new();
        for control in &own {
            if granted(&mut reads, control, character)? {
                options.push(option(&mut reads, control, Some(character))?);
            }
        }
        listed.push(CharacterOptions { id: character.clone(), options });
    }
    let mut shared = Vec::new();
    for control in &unbound {
        let mut anyone = characters.is_empty();
        for character in &characters {
            anyone = anyone || granted(&mut reads, control, character)?;
        }
        if anyone {
            shared.push(option(&mut reads, control, characters.first().map(String::as_str))?);
        }
    }
    Ok(PlayerOptions {
        campaign_id: campaign_id.to_owned(),
        revision: campaign.revision,
        characters: listed,
        shared,
    })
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
    if reads.unexposed.is_none() {
        let campaign_id = &reads.moment.campaign.campaign_id;
        reads.unexposed = Some(super::content_reads::catalog_on(reads.store, campaign_id, false, true)?);
    }
    let all = reads.unexposed.as_deref().unwrap_or_default();
    Ok(<[_; 1]>::try_from(named(all)).ok().map(|[tool]| (tool, false)))
}

/// The names a control's own declarations read for a character, as the ruleset check reads them
/// (`rules_controls`): its participant record and its entity, and for a choice the campaign's
/// state and fight. `definitions` comes from the Ruleset itself, and `value` is a listed value.
fn character_names(campaign: &CampaignState, package_id: &str, character: Option<&str>) -> ControlNames {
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

/// Whether the character has the control at all: its `granted_when`, or every character when the
/// control declares none. An expression that doesn't evaluate grants nothing.
fn granted(reads: &mut Reads<'_>, control: &Control<'_>, character: &str) -> Result<bool, Failure> {
    let Some(granted_when) = control.action.get("granted_when") else { return Ok(true) };
    let Some(expression) = granted_when.as_str() else { return Ok(granted_when == &Json::Bool(true)) };
    let Some((tool, _)) = tool_for(reads, control.intent)? else { return Ok(false) };
    let Some(checker) = &tool.check_player_action else { return Ok(false) };
    let names = character_names(reads.moment.campaign, &tool.package_id, Some(character));
    Ok(checker.evaluate(expression, &names) == Some(Json::Bool(true)))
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
    let decided = if callable {
        direct_actions::decide_resolved(control, &reads.moment, &open)
    } else {
        Err(direct_actions::not_callable_reason(reads.store, reads.moment.campaign, &control, &open)?)
    };
    Ok(match decided {
        Ok(cost) => Answer { available: true, reason: None, cost: ShownCost::of(cost) },
        Err(failure) => Answer::no(direct_actions::availability_reason(failure)?),
    })
}

/// One option: the control for a character (or for no one, a shared control), decided.
fn option(
    reads: &mut Reads<'_>,
    control: &Control<'_>,
    character: Option<&str>,
) -> Result<PlayerOption, Failure> {
    let resolved = match tool_for(reads, control.intent)? {
        None => Err(direct_actions::no_rule()),
        Some((tool, callable)) => unpicked(reads.moment.campaign, control, character, tool, callable),
    };
    let mut option = PlayerOption {
        surface: control.surface.clone(),
        action: control.action.get("id").cloned().unwrap_or(Json::Null),
        label: control.label.clone(),
        answer: Answer { available: false, reason: None, cost: None },
        open: BTreeSet::new(),
        choices: BTreeMap::new(),
    };
    match resolved {
        Err(failure) => option.answer = Answer::no(direct_actions::availability_reason(failure)?),
        Ok(unpicked) => {
            for (input, declared) in control.choices() {
                option
                    .choices
                    .insert(input.to_owned(), choice(reads, &unpicked, character, input, declared)?);
            }
            option.open.clone_from(&unpicked.open);
            option.answer = decide(reads, unpicked)?;
        }
    }
    Ok(option)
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
