//! Anybody may climb: without a Climb Speed every foot costs one foot more of the walking Speed.

use super::*;

/// Bram climbs `feet` along a wall.
fn climbs(feet: i64) -> J {
    tool(
        "move_srd_scene_creature",
        json!({"actor_state": "bram", "destination": [0, feet, 0], "mode": "climb"}),
    )
}

/// Bram, whose Speed is 30 and whose record `edit` changes, faces a wolf and climbs: `calls`, and what holds then.
fn bram_climbs(id: &str, edit: J, calls: Vec<J>, expect: J) {
    let (bram, mut state) = rift_member(1, "bram", Some("player_character"));
    state.as_object_mut().unwrap().extend(edit.as_object().unwrap().clone());
    let result = play(json!({
        "id": id, "description": "Bram climbs away from the wolf.", "covers": [],
        "initial_state": [{"key": "entities", "value": {"bram": state}}],
        "participants": [bram], "rolls": rolled(20, &[15, 5]),
        "steps": [
            step("I wait.", vec![wolf(), bram_faces_the_wolf_beside(vec![])], json!([committed(1)])),
            step("Up the wall!", calls, expect),
        ]
    }));
    assert!(passed(&result), "{}", serde_json::to_string_pretty(&result).unwrap());
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn climbing_without_a_climb_speed_costs_double() {
    bram_climbs(
        "climbs-at-double-cost",
        json!({}),
        vec![climbs(20), climbs(15)],
        json!([
            {"subject": "tool_results", "path": [0, "result", "code"], "equals": "ruleset_precondition_failed"},
            committed(1),
            holds("bram", "movement_remaining", json!(0.0)),
        ]),
    );
}

#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn climbing_with_a_climb_speed_costs_what_walking_does() {
    for (id, edit) in [
        ("climbs-with-a-climb-speed", json!({"climb_speed": 30})),
        ("climbs-like-a-spider", json!({"spell_spider_climb": true})),
        ("climbs-by-a-feature", json!({"feature_climbs": true})),
    ] {
        let expect = json!([committed(0), holds("bram", "movement_remaining", json!(0.0))]);
        bram_climbs(id, edit, vec![climbs(30)], expect);
    }
}
