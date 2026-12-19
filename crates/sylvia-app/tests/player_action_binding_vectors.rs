//! Compare sylvia-app::player_actions' player-control checks and parameter bindings with the frozen
//! 0.4.1.

use serde_json::{json, Value as Json};
use sylvia_app::player_actions::{
    resolve_inventory_action_parameters, resolve_party_action_parameters, retain_player_action_origin,
    validate_player_control,
};
use sylvia_base::testing::{assert_same_json, json_difference};
use sylvia_domain::authority::MechanicOutcome;
use sylvia_domain::error::{DomainError, DomainResult};

const VECTORS: &str = include_str!("vectors/player_action_binding_vectors.json");

fn record<T: Into<Json>>(result: DomainResult<T>) -> Json {
    match result {
        Ok(value) => json!({"ok": value.into()}),
        Err(error) => {
            let mut record = json!({"error": [error.python_class(), error.message()]});
            if let DomainError::Rejected { .. } = error {
                record["code"] = json!(error.code().expect("a rejection has a code"));
            }
            record
        }
    }
}

fn object(value: &Json) -> &serde_json::Map<String, Json> {
    value.as_object().expect("an object")
}

fn run(case: &Json) -> Json {
    match case["function"].as_str().unwrap() {
        "validate" => record(
            validate_player_control(
                case["scope"].as_object(),
                object(&case["parameters"]),
                case["actor_parameter"].as_str(),
            )
            .map(|()| Json::Null),
        ),
        "party" => record(resolve_party_action_parameters(
            object(&case["action"]),
            &case["selection"],
            &case["data"],
            case["allow_entity_ids"].as_bool().unwrap(),
        )),
        "inventory" => record(resolve_inventory_action_parameters(
            object(&case["action"]),
            &case["selection"],
            &case["data"],
        )),
        "retain" => {
            let outcome = MechanicOutcome {
                result: object(&case["result"]).clone(),
                consequences: case["consequences"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|item| object(item).clone())
                    .collect(),
                ..MechanicOutcome::default()
            };
            let kept = retain_player_action_origin(outcome, case["origin"].as_object());
            json!({"ok": {"result": kept.result, "consequences": kept.consequences}})
        }
        other => panic!("unknown function {other}"),
    }
}

#[test]
fn player_action_bindings_match_python() {
    let vectors: Json = serde_json::from_str(VECTORS).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 1500, "the vector file is complete");
    let mut failures = Vec::new();
    for case in cases {
        let actual = run(case);
        if json_difference(&actual, &case["expected"]).is_some() {
            failures.push(format!("{}: expected {}, got {}", case["label"], case["expected"], actual));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} cases differ:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn retained_origin_is_the_owner_marker() {
    let origin = json!({"surface": "party"});
    let kept = retain_player_action_origin(MechanicOutcome::default(), origin.as_object());
    assert_eq!(
        sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN,
        kept.consequences[0]["kind"].as_str().unwrap(),
    );
    assert_same_json(&kept.consequences[0]["origin"], &origin, "the retained origin");
}

/// A `party` binding gives the whole visible party, each member once in the panel's order, beside
/// the chosen member's own binding; two member bindings are still refused.
#[test]
fn a_party_binding_gives_every_visible_member() {
    let data =
        json!({"participants": [{"id": "pc.a"}, {"id": "pc.b"}, {"id": "pc.a"}, "pc.c", {"name": "no id"}]});
    let rest = json!({"intent": "rest", "bindings": {"members": "party"}, "params": {"kind": "long"}});
    let resolved =
        resolve_party_action_parameters(object(&rest), &json!({"actor": "pc.b"}), &data, false).unwrap();
    assert_same_json(
        &Json::Object(resolved),
        &json!({"kind": "long", "members": ["pc.a", "pc.b"]}),
        "a party rest",
    );
    let both = json!({"intent": "rest", "bindings": {"members": "party", "leader": "actor"}, "params": {}});
    let resolved =
        resolve_party_action_parameters(object(&both), &json!({"actor": "pc.b"}), &data, false).unwrap();
    assert_same_json(
        &Json::Object(resolved),
        &json!({"members": ["pc.a", "pc.b"], "leader": "pc.b"}),
        "party and actor",
    );
    let two =
        json!({"intent": "rest", "bindings": {"members": "party", "a": "actor", "b": "actor"}, "params": {}});
    assert!(resolve_party_action_parameters(object(&two), &json!({"actor": "pc.b"}), &data, false).is_err());
}
