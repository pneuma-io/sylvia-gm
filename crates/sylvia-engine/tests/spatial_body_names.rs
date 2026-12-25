//! A scene whose bodies are only bodies: who they are is taken out and put back, under whatever
//! name the Ruleset keeps it.

use serde_json::json;
use sylvia_engine::spatial::player_known::{bodies_only, name_bodies};

#[test]
fn everyone_but_the_mover_is_only_a_body_and_gets_its_name_back() {
    let body = |id: &str, metadata| json!({"id": id, "position": [0, 0, 0], "metadata": metadata});
    let saved = json!({
        "example.crew": {"ann": {"strokes": 1}, "gull": {"strokes": 0}, "count": 2},
        "example.scene": {"deck": {
            "format": 1, "map": {}, "geometry": [], "zones": [], "terrain": [],
            "entities": [
                body("body-1", json!({"rower": "ann", "size": "small"})),
                body("body-2", json!({"rower": "gull", "size": "small", "seat": "count"})),
                body("body-3", json!({"size": "large"})),
            ],
        }},
    });
    let mut state = saved.as_object().unwrap().clone();
    let names = bodies_only(&mut state, "ann");
    let bodies = &state["example.scene"]["deck"]["entities"];
    assert_eq!(bodies[0]["metadata"], json!({"rower": "ann", "size": "small"}));
    assert_eq!(bodies[1]["metadata"], json!({"size": "small", "seat": "count"}));
    assert_eq!(bodies[2]["metadata"], json!({"size": "large"}));
    assert_eq!(state["example.crew"], saved["example.crew"]);
    name_bodies(&mut state, &names);
    assert_eq!(json!(state), saved);
}
