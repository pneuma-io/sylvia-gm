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
use super::direct_actions::{self, Failure, ResolvedControl, Seen};
use crate::ruleset_check::rules_controls::{CHARACTER_ROOTS, CHOICE_ROOTS};
use serde_json::json;
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::CampaignState;
use sylvia_domain::json_read::python_text;
use sylvia_domain::package_library::Renderer;
use sylvia_engine::exec::spending::Cost;
use sylvia_store::{AuthorityStore, StoreHandle};

/// The selection source a panel fills with the character itself.
const ACTOR_SOURCE: &str = "actor";
/// The selection source of a loadout the player drafts on the panel.
const DRAFTED_SOURCE: &str = "declared_action";

/// The options of each character the player controls, at the campaign's current revision.
pub async fn player_options(store: &StoreHandle, campaign_id: &str) -> Result<JsonMap, ActionError> {
    let _operation = store.operation()?;
    let busy = store.lanes().work.count(campaign_id) != 0;
    let campaign_id = campaign_id.to_owned();
    store.call(move |store| Ok(options_on(store, &campaign_id, busy))).await?.map_err(ActionError::from)
}

/// What one read decides with: the campaign, what every check sees, the player's scope, the reason
/// no control can be used now, and the tools.
struct Reads<'a> {
    store: &'a AuthorityStore,
    campaign: &'a CampaignState,
    seen: Option<Seen>,
    scope: Option<JsonMap>,
    base: Option<&'static str>,
    exposed: Vec<CatalogTool>,
    unexposed: Option<Vec<CatalogTool>>,
}

/// One control as the record declares it, on its surface.
struct Control<'a> {
    surface: &'a JsonMap,
    action: &'a JsonMap,
    intent: &'a str,
}

fn options_on(store: &AuthorityStore, campaign_id: &str, busy: bool) -> Result<JsonMap, Failure> {
    let head = store.campaign_head(campaign_id)?;
    let campaign = &head.state;
    let scope = direct_actions::player_control_scope(store, campaign)?;
    let base = direct_actions::base_reason(store, campaign, scope.as_ref(), busy)?;
    let declared = super::content_reads::decision_scope_declaration(store, campaign)?;
    let mut characters: Vec<String> =
        crate::decision_scope::player_viewer_ids(campaign, declared.as_ref()).into_iter().collect();
    if characters.is_empty() {
        characters = scope_actors(scope.as_ref());
    }
    let surfaces = direct_actions::player_surfaces(store, campaign_id)?;
    let mut reads = Reads {
        store,
        campaign,
        seen: if base.is_none() { Some(Seen::of(campaign, true)?) } else { None },
        scope,
        base,
        exposed: super::content_reads::catalog_on(store, campaign_id, false, false)?,
        unexposed: None,
    };
    let controls: Vec<Control<'_>> = surfaces
        .iter()
        .flat_map(|surface| {
            surface.get("actions").and_then(Json::as_array).into_iter().flatten().filter_map(move |action| {
                let action = action.as_object()?;
                let intent = action.get("intent")?.as_str()?;
                Some(Control { surface, action, intent })
            })
        })
        .collect();
    let mut listed = Vec::new();
    for character in &characters {
        let mut options = Vec::new();
        for control in controls.iter().filter(|control| binds_character(control.action)) {
            if granted(&mut reads, control, character)? {
                options.push(Json::Object(option(&mut reads, control, Some(character))?));
            }
        }
        listed.push(json!({"id": character, "options": options}));
    }
    let mut shared = Vec::new();
    for control in controls.iter().filter(|control| !binds_character(control.action)) {
        let mut anyone = characters.is_empty();
        for character in &characters {
            anyone = anyone || granted(&mut reads, control, character)?;
        }
        if anyone {
            shared.push(Json::Object(option(&mut reads, control, characters.first().map(String::as_str))?));
        }
    }
    let payload = json!({
        "campaign_id": campaign_id,
        "revision": campaign.revision,
        "characters": listed,
        "shared": shared,
    });
    Ok(sylvia_domain::authority::owned_payload(&payload)?)
}

/// The scope's actor identities.
fn scope_actors(scope: Option<&JsonMap>) -> Vec<String> {
    scope
        .and_then(|scope| scope.get("actors"))
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|actor| actor.get("id").map(python_text))
        .collect()
}

/// Whether a control takes the character it is used for.
fn binds_character(action: &JsonMap) -> bool {
    action
        .get("bindings")
        .and_then(Json::as_object)
        .is_some_and(|bindings| bindings.values().any(|source| source == ACTOR_SOURCE))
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
        reads.unexposed =
            Some(super::content_reads::catalog_on(reads.store, &reads.campaign.campaign_id, false, true)?);
    }
    let all = reads.unexposed.as_deref().unwrap_or_default();
    Ok(<[_; 1]>::try_from(named(all)).ok().map(|[tool]| (tool, false)))
}

/// The names a control's own declarations read for a character, as the ruleset check reads them
/// (`rules_controls`): its participant record and its entity, and for a choice the campaign's
/// state and fight. `definitions` comes from the Ruleset itself, and `value` is a listed value.
fn character_names(campaign: &CampaignState, package_id: &str, character: Option<&str>) -> JsonMap {
    let root = |key: &str| campaign.state.get(&format!("{package_id}.{key}")).cloned().unwrap_or(Json::Null);
    let [record, entity] = CHARACTER_ROOTS;
    let [state, combat, _, _] = CHOICE_ROOTS;
    let mut names = JsonMap::new();
    names.insert(state.into(), root("state"));
    names.insert(combat.into(), root("combat"));
    if let Some(character) = character {
        let participant = campaign.participants.iter().find(|item| item.participant_id() == character);
        names.insert(record.into(), participant.map_or(Json::Null, participant_context));
        names.insert(entity.into(), root("entities").get(character).cloned().unwrap_or(Json::Null));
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
    let names = character_names(reads.campaign, &tool.package_id, Some(character));
    Ok(checker.evaluate(expression, &names) == Some(Json::Bool(true)))
}

/// A control's inputs for a character before the player picks: the fixed inputs, the character
/// where the control binds it, and the inputs still to pick. A party, unit list or inventory panel
/// whose selection is the character alone resolves through its own panel, as the check does.
fn option_inputs(
    campaign: &CampaignState,
    control: &Control<'_>,
    character: Option<&str>,
) -> Result<(JsonMap, BTreeSet<String>), Failure> {
    let invalid = || crate::common::rejected_with("Panel action is invalid", "panel_action_invalid");
    let Some(Json::Object(fixed)) = control.action.get("params") else { return Err(invalid()) };
    let empty = JsonMap::new();
    let bindings = control.action.get("bindings").and_then(Json::as_object).unwrap_or(&empty);
    let renderer = Renderer::named(control.surface.get("renderer"));
    let drafted = bindings.values().any(|source| source == DRAFTED_SOURCE);
    if let (
        Some(character),
        Some(kind @ (Renderer::Party | Renderer::UnitList | Renderer::Inventory)),
        false,
    ) = (character, renderer, drafted || bindings.is_empty())
    {
        let data = crate::tactical_grid::resolve_surface_source(
            control.surface.get("source").unwrap_or(&Json::Null),
            &campaign.state,
            &campaign.participants,
        )?;
        let selection = json!({ACTOR_SOURCE: character});
        let parameters = if kind == Renderer::Inventory {
            crate::player_actions::resolve_inventory_action_parameters(control.action, &selection, &data)?
        } else {
            crate::player_actions::resolve_party_action_parameters(
                control.action,
                &selection,
                &data,
                kind == Renderer::UnitList,
            )?
        };
        return Ok((parameters, BTreeSet::new()));
    }
    let mut parameters = fixed.clone();
    let mut open = BTreeSet::new();
    for (parameter, source) in bindings {
        match (source.as_str(), character) {
            (Some(ACTOR_SOURCE), Some(character)) => {
                parameters.insert(parameter.clone(), Json::from(character));
            }
            _ => {
                open.insert(parameter.clone());
            }
        }
    }
    Ok((parameters, open))
}

/// The decision for a control's inputs: why it can't be done now, if it can't, and its cost.
fn decide(
    reads: &Reads<'_>,
    control: &Control<'_>,
    tool: &CatalogTool,
    callable: bool,
    parameters: JsonMap,
    open: &BTreeSet<String>,
) -> Result<(Option<String>, Vec<Cost>), Failure> {
    if let Some(base) = reads.base {
        return Ok((Some(base.to_owned()), Vec::new()));
    }
    let binding_actor = control.action.get("bindings").and_then(Json::as_object).and_then(|bindings| {
        bindings.iter().find(|(_, source)| *source == ACTOR_SOURCE).map(|(key, _)| key.clone())
    });
    let resolved = ResolvedControl {
        tool: tool.clone(),
        parameters,
        label: label_of(control.action),
        actor_parameter: tool.player_controls.actor_parameter.clone().or(binding_actor),
    };
    let decided = if callable {
        let seen = reads.seen.as_ref().expect("made when no base reason");
        direct_actions::decide_resolved(resolved, reads.campaign, seen, reads.scope.as_ref(), open)
    } else {
        Err(direct_actions::not_callable_reason(reads.store, reads.campaign, &resolved, open)?)
    };
    match decided {
        Ok(cost) => Ok((None, cost)),
        Err(failure) => Ok((Some(direct_actions::availability_reason(failure)?), Vec::new())),
    }
}

fn label_of(action: &JsonMap) -> String {
    python_text(action.get("label").or_else(|| action.get("id")).unwrap_or(&Json::Null))
}

/// One option: the control for a character (or for no one, a shared control), decided.
fn option(reads: &mut Reads<'_>, control: &Control<'_>, character: Option<&str>) -> Result<JsonMap, Failure> {
    let mut option = JsonMap::new();
    option.insert("surface".into(), control.surface.get("id").cloned().unwrap_or(Json::Null));
    option.insert("action".into(), control.action.get("id").cloned().unwrap_or(Json::Null));
    option.insert("label".into(), Json::from(label_of(control.action)));
    let decided = match tool_for(reads, control.intent)? {
        None => Err(direct_actions::no_rule()),
        Some((tool, callable)) => {
            option_inputs(reads.campaign, control, character).map(|inputs| (tool, callable, inputs))
        }
    };
    let (tool, callable, (parameters, mut open)) = match decided {
        Ok(decided) => decided,
        Err(failure) => {
            option.insert("available".into(), Json::Bool(false));
            option.insert("reason".into(), Json::from(direct_actions::availability_reason(failure)?));
            option.insert("cost".into(), Json::Null);
            option.insert("open".into(), Json::Array(Vec::new()));
            option.insert("choices".into(), Json::Object(JsonMap::new()));
            return Ok(option);
        }
    };
    let declared = control.action.get("choices").and_then(Json::as_object).cloned().unwrap_or_default();
    // A choice's input is picked: the option itself is decided with it open.
    open.extend(declared.keys().filter(|input| !parameters.contains_key(*input)).cloned());
    let (reason, cost) = decide(reads, control, &tool, callable, parameters.clone(), &open)?;
    option.insert("available".into(), Json::Bool(reason.is_none()));
    option.insert("reason".into(), reason.map_or(Json::Null, Json::from));
    option.insert("cost".into(), direct_actions::cost_payload(&cost));
    option.insert("open".into(), Json::Array(open.iter().cloned().map(Json::from).collect()));
    let mut choices = JsonMap::new();
    for (input, choice) in &declared {
        choices.insert(
            input.clone(),
            choice_values(reads, control, &tool, callable, character, (&parameters, &open), input, choice)?,
        );
    }
    option.insert("choices".into(), Json::Object(choices));
    Ok(option)
}

/// One declared choice: each value from its list with its label and its own decision, or its
/// range. A list or bound that doesn't evaluate offers nothing.
#[expect(clippy::too_many_arguments, reason = "the option's parts, passed as the option has them")]
fn choice_values(
    reads: &Reads<'_>,
    control: &Control<'_>,
    tool: &CatalogTool,
    callable: bool,
    character: Option<&str>,
    (parameters, open): (&JsonMap, &BTreeSet<String>),
    input: &str,
    choice: &Json,
) -> Result<Json, Failure> {
    let Some(checker) = &tool.check_player_action else { return Ok(json!({"values": []})) };
    let names = character_names(reads.campaign, &tool.package_id, character);
    if let Some(range) = choice.get("range") {
        let bound = |key: &str| {
            range.get(key).and_then(Json::as_str).and_then(|expression| checker.evaluate(expression, &names))
        };
        return Ok(json!({"range": {"min": bound("min"), "max": bound("max")}}));
    }
    let Some(Json::Array(values)) =
        choice.get("from").and_then(Json::as_str).and_then(|expression| checker.evaluate(expression, &names))
    else {
        return Ok(json!({"values": []}));
    };
    let mut open = open.clone();
    open.remove(input);
    let mut listed = Vec::new();
    for value in values {
        let label = match choice.get("label").and_then(Json::as_str) {
            Some(expression) => {
                let mut with = names.clone();
                with.insert("value".into(), value.clone());
                checker
                    .evaluate(expression, &with)
                    .map_or_else(|| python_text(&value), |label| python_text(&label))
            }
            None => python_text(&value),
        };
        let mut parameters = parameters.clone();
        parameters.insert(input.to_owned(), value.clone());
        let (reason, cost) = decide(reads, control, tool, callable, parameters, &open)?;
        listed.push(json!({
            "value": value,
            "label": label,
            "available": reason.is_none(),
            "reason": reason,
            "cost": direct_actions::cost_payload(&cost),
        }));
    }
    Ok(json!({"values": listed}))
}
