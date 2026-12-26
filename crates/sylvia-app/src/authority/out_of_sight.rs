//! The creatures of a fight that the player isn't shown. The map leaves out a body without a public
//! display (`sylvia_engine::spatial::player_known`); the page's other panels are held to the same
//! answer here, so an ambusher the map keeps back isn't named, numbered or counted by them. The Game
//! Master and the engine read the panels whole.

use std::collections::HashSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::CampaignState;
use sylvia_domain::package_library::Renderer;
use sylvia_engine::spatial::player_known::undisplayed_records;

/// What the page reads in an Encounter panel's data while a creature the player can't see has the
/// turn: `{next}`, the creature in the order whose turn the player sees next, or null.
const UNSEEN_TURN: &str = "unseen_turn";

/// The creatures the player isn't shown, by id. A party member is always known to them.
pub fn out_of_sight(state: &CampaignState) -> HashSet<String> {
    let mut unseen = undisplayed_records(&state.state);
    for participant in &state.participants {
        unseen.remove(&participant.fields().participant_id);
    }
    unseen
}

/// Takes the creatures in `unseen` out of the page's surfaces: their records from every panel, and
/// their places in the fight from the Encounter panel.
pub fn keep_out_of_sight(surfaces: &mut [JsonMap], state: &CampaignState, unseen: &HashSet<String>) {
    if unseen.is_empty() {
        return;
    }
    let is_record = |id: &str, value: &Json| {
        unseen.contains(id) && state.state.values().any(|group| group.get(id) == Some(value))
    };
    for surface in surfaces {
        let encounter = Renderer::named(surface.get("renderer")) == Some(Renderer::Encounter);
        let Some(data) = surface.get_mut("data") else { continue };
        drop_records(data, &is_record);
        if let (true, Json::Object(data)) = (encounter, data) {
            let turn = unseen_turn(data.get("combat"), unseen);
            for field in ["combat", "order_values"] {
                if let Some(value) = data.get_mut(field) {
                    forget(value, unseen);
                }
            }
            if let Some(next) = turn {
                data.insert(UNSEEN_TURN.into(), serde_json::json!({"next": next}));
            }
        }
    }
}

fn drop_records(value: &mut Json, is_record: &impl Fn(&str, &Json) -> bool) {
    match value {
        Json::Object(map) => {
            map.retain(|id, child| !is_record(id, child));
            map.values_mut().for_each(|child| drop_records(child, is_record));
        }
        Json::Array(items) => items.iter_mut().for_each(|item| drop_records(item, is_record)),
        _ => {}
    }
}

/// The creature a value of the fight's record is about: its id, or the row that holds its id.
fn about(value: &Json) -> Option<&str> {
    match value {
        Json::String(id) => Some(id),
        Json::Object(row) => ["entity_id", "id"].iter().find_map(|field| row.get(*field)?.as_str()),
        _ => None,
    }
}

fn forget(value: &mut Json, unseen: &HashSet<String>) {
    let unknown = |value: &Json| about(value).is_some_and(|id| unseen.contains(id));
    match value {
        Json::Object(map) => {
            map.retain(|id, _| !unseen.contains(id));
            for child in map.values_mut() {
                if unknown(child) {
                    *child = Json::Null;
                } else {
                    forget(child, unseen);
                }
            }
        }
        Json::Array(items) => {
            items.retain(|item| !unknown(item));
            items.iter_mut().for_each(|item| forget(item, unseen));
        }
        _ => {}
    }
}

/// `None` unless the turn is an unseen creature's; then the next creature in the order that the
/// player sees, if there is one. The fields are the Encounter panel's own.
fn unseen_turn(combat: Option<&Json>, unseen: &HashSet<String>) -> Option<Option<String>> {
    let combat = combat?.as_object()?;
    let named = |field: &str| combat.get(field).and_then(Json::as_str).filter(|id| !id.is_empty());
    let current = named("current_actor").or_else(|| named("active_actor"))?;
    if !unseen.contains(current) {
        return None;
    }
    let order: Vec<&str> = match combat.get("order") {
        Some(Json::Array(order)) => order.iter().filter_map(about).collect(),
        _ => ["order_first", "order_second"].into_iter().filter_map(named).collect(),
    };
    let after = order.iter().position(|id| *id == current).map_or(0, |place| place + 1);
    let next = order.iter().cycle().skip(after).take(order.len()).find(|id| !unseen.contains(**id));
    Some(next.map(|id| (*id).to_owned()))
}
