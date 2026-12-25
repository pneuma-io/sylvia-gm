//! Links between tokens: a display's links reach the player only between known tokens.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::player_known::player_known_spatial_scene;

fn entity(id: &str, x: f64, active: bool, player: Json) -> Json {
    let metadata = if player.is_null() { json!({}) } else { json!({"player": player}) };
    json!({"id": id, "map_id": "yard", "position": [x, 2.5, 0],
           "footprint": {"kind": "box", "half_extents": [2.5, 2.5]}, "height": 5,
           "facing": [1, 0], "active": active, "movement": "blocking", "visibility": "clear",
           "metadata": metadata})
}

/// A wizard whose display carries `links`, a known goblin, an inactive ghost and an unshown
/// assassin; a zone whose display also tries to carry links.
fn scene_with(links: Json) -> Json {
    json!({
        "format": 1,
        "map": {"id": "yard", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [50, 50, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "geometry": [],
        "entities": [
            entity("wizard", 2.5, true, json!({"label": "Wizard", "kind": "unit", "links": links})),
            entity("goblin", 12.5, true, json!({"label": "Goblin", "kind": "unit"})),
            entity("ghost", 22.5, false, json!({"label": "Ghost", "kind": "unit"})),
            entity("assassin", 32.5, true, Json::Null),
        ],
        "zones": [{"id": "fog", "map_id": "yard",
                   "shape": {"kind": "box", "min": [0, 20, 0], "max": [10, 30, 10]},
                   "metadata": {"player": {"label": "Fog", "kind": "fog",
                                           "links": [{"to": "goblin", "kind": "hex"}]}}}],
        "terrain": [],
    })
}

/// The player-known display of each shown entity, by id.
fn displays(links: Json) -> Vec<(String, Json)> {
    let scene = player_known_spatial_scene(&scene_with(links), false).expect("a player-known scene");
    scene["entities"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row["id"].as_str().unwrap().to_owned(), row["metadata"]["player"].clone()))
        .collect()
}

fn wizard(links: Json) -> Option<Json> {
    displays(links).into_iter().find(|(id, _)| id == "wizard").map(|(_, display)| display)
}

#[test]
fn a_link_between_known_tokens_is_shown() {
    let shown =
        wizard(json!([{"to": "goblin", "kind": "hex", "state": "steady"}])).expect("the wizard is shown");
    assert_eq!(shown["links"], json!([{"to": "goblin", "kind": "hex", "state": "steady"}]));
}

#[test]
fn links_to_unknown_or_inactive_entities_are_left_out_and_the_entity_stays() {
    let shown = wizard(json!([
        {"to": "ghost", "kind": "hex"},
        {"to": "assassin", "kind": "grapple"},
        {"to": "nobody", "kind": "tether"},
        {"to": "goblin", "kind": "tether"},
    ]))
    .expect("the wizard is shown");
    assert_eq!(shown["links"], json!([{"to": "goblin", "kind": "tether"}]));

    let shown = wizard(json!([{"to": "assassin", "kind": "grapple"}])).expect("the wizard is shown");
    assert_eq!(shown.get("links"), None, "no known link leaves no links field");
    let shown = wizard(json!([])).expect("the wizard is shown");
    assert_eq!(shown.get("links"), None);
    let shown = wizard(Json::Null).expect("the wizard is shown");
    assert_eq!(shown.get("links"), None);
}

#[test]
fn a_malformed_link_hides_the_display() {
    let nine: Vec<Json> = (0..9).map(|index| json!({"to": "goblin", "kind": format!("k{index}")})).collect();
    for links in [
        json!({"to": "goblin", "kind": "hex"}),
        Json::Array(nine),
        json!([{"to": "goblin", "kind": "hex"}, {"to": "goblin", "kind": "hex", "state": "fading"}]),
        json!([{"to": "goblin", "kind": "hex", "colour": "red"}]),
        json!([{"to": "goblin"}]),
        json!([{"to": "goblin", "kind": " hex"}]),
        json!([{"to": "goblin", "kind": "x".repeat(65)}]),
        json!([{"to": "", "kind": "hex"}]),
        json!([{"to": "goblin", "kind": "hex", "state": 3}]),
        json!(["goblin"]),
    ] {
        assert_eq!(wizard(links.clone()), None, "{links} should hide the wizard's display");
    }
    // A malformed link to an unknown entity still hides it: the check doesn't depend on who
    // the player knows.
    assert_eq!(wizard(json!([{"to": "assassin", "kind": "hex", "state": ""}])), None);
}

#[test]
fn eight_links_and_repeats_of_one_entity_by_kind_are_allowed() {
    let eight: Vec<Json> = (0..8).map(|index| json!({"to": "goblin", "kind": format!("k{index}")})).collect();
    let shown = wizard(Json::Array(eight.clone())).expect("the wizard is shown");
    assert_eq!(shown["links"], Json::Array(eight));
}

#[test]
fn only_entities_carry_links() {
    let scene = player_known_spatial_scene(&scene_with(json!([])), false).expect("a player-known scene");
    let fog = &scene["zones"][0]["metadata"]["player"];
    assert_eq!(fog["label"], "Fog");
    assert_eq!(fog.get("links"), None);
}
