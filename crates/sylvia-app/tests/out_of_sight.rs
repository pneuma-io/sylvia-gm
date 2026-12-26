//! What the page's panels hold of a creature the map doesn't show, on a Ruleset made up for it.

use serde_json::{json, Value as Json};
use std::collections::HashSet;
use sylvia_app::authority::out_of_sight::{keep_out_of_sight, out_of_sight};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{
    CampaignState, LifecycleState, PackageLock, Participant, ParticipantFields, WriterRole,
};

/// Ann and Bo on the player's side, a crab the map shows, and an eel it shows when `eel` says so.
/// `who` is the field a body names its creature in.
fn night(eel: Json, order: Json, turn: &str) -> CampaignState {
    let body = |id: &str, name: &str, player: Json| json!({"id": id, "active": true, "metadata": {"who": name, "plane": "sea", "player": player}});
    let shown = |label: &str| json!({"label": label, "kind": "creature"});
    let state = json!({
        "made.up.beings": {
            "ann": {"name": "Ann", "luck": 3}, "bo": {"name": "Bo", "luck": 2},
            "crab": {"name": "Crab", "luck": 1}, "eel": {"name": "Eel", "luck": 9},
        },
        "made.up.fight": {"encounter_active": true, "round": 2, "order": order, "current_actor": turn,
            "active_actor": turn, "grips": {"eel": "ann"}, "chased_by": "eel", "chasing": "ann"},
        "made.up.place": {"yard": {"format": 1, "map": {}, "geometry": [], "zones": [], "terrain": [],
            // Bo has no display of their own, and stays known: a party member is.
            "entities": [body("b1", "ann", shown("Ann")), body("b2", "bo", Json::Null),
                body("b3", "crab", shown("Crab")), body("b4", "eel", eel)]}},
    });
    let participants = ["ann", "bo"].map(|id| {
        Participant::new(ParticipantFields {
            participant_id: id.into(),
            kind: "sailor".into(),
            package_id: "made.up".into(),
            package_version: "1.0.0".into(),
            data: JsonMap::new(),
            package_sha256: None,
            schema_id: None,
            schema_sha256: None,
            validation_status: "quarantined".into(),
            adaptation_id: None,
        })
        .unwrap()
    });
    CampaignState {
        campaign_id: "night".into(),
        display_name: "Night".into(),
        lifecycle: LifecycleState::Active,
        writer: WriterRole::Dm,
        revision: 1,
        package_lock: PackageLock::new(Vec::new()).unwrap(),
        state: state.as_object().unwrap().clone(),
        participants: participants.into(),
    }
}

/// The panels the Ruleset declares: the fight, the party, and a list of kinds that has an entry
/// named as the hidden creature is.
fn panels(state: &CampaignState) -> Vec<JsonMap> {
    let beings = &state.state["made.up.beings"];
    let surfaces = json!([
        {"id": "fight", "renderer": "encounter", "data": {"combat": state.state["made.up.fight"],
            "entities": beings, "order_values": {"ann": 12, "eel": 10, "crab": 7}}},
        {"id": "crew", "renderer": "party", "data": {"entities": beings}},
        {"id": "kinds", "renderer": "key_value", "data": {"eel": {"name": "A long fish"}}},
    ]);
    surfaces.as_array().unwrap().iter().map(|surface| surface.as_object().unwrap().clone()).collect()
}

fn read(state: &CampaignState) -> Json {
    let mut surfaces = panels(state);
    keep_out_of_sight(&mut surfaces, state, &out_of_sight(state));
    json!(surfaces)
}

#[test]
fn a_creature_the_map_does_not_show_is_in_no_panel() {
    let order = json!(["ann", "eel", "crab", "bo"]);
    let state = night(Json::Null, order, "ann");
    assert_eq!(out_of_sight(&state), HashSet::from(["eel".to_owned()]));
    let found = read(&state);
    let fight = &found[0]["data"];
    assert_eq!(fight["combat"]["order"], json!(["ann", "crab", "bo"]), "its place leaves no gap");
    assert_eq!(fight["order_values"], json!({"ann": 12, "crab": 7}));
    assert_eq!(fight["combat"]["grips"], json!({}));
    assert_eq!(fight["combat"]["chased_by"], Json::Null);
    assert_eq!(fight["combat"]["current_actor"], "ann", "a turn the player sees is as it was");
    assert_eq!(fight.get("unseen_turn"), None);
    for panel in [&found[0], &found[1]] {
        let text = panel.to_string();
        assert!(!text.contains("eel") && !text.contains("Eel"), "{text}");
    }
    assert_eq!(found[2]["data"]["eel"]["name"], "A long fish", "a kind of the same name isn't the creature");
}

#[test]
fn its_turn_names_nobody_and_says_who_is_next() {
    for (order, next) in [
        (json!(["ann", "eel", "crab"]), json!("crab")),
        (json!([{"entity_id": "ann"}, {"entity_id": "crab"}, {"entity_id": "eel"}]), json!("ann")),
        (json!(["eel"]), Json::Null),
    ] {
        let found = read(&night(Json::Null, order, "eel"));
        let fight = &found[0]["data"];
        assert_eq!(fight["unseen_turn"], json!({"next": next}));
        assert_eq!(fight["combat"]["current_actor"], Json::Null);
        assert!(!found[0].to_string().contains("eel"), "{}", found[0]);
    }
}

#[test]
fn a_creature_the_map_shows_is_left_as_it_is() {
    let state = night(json!({"label": "Eel", "kind": "creature"}), json!(["ann", "eel"]), "eel");
    assert_eq!(read(&state), json!(panels(&state)));
}
