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

/// The recorded cases VD15 changes: a Character panel (`unit_list`) action that binds the chosen
/// character to more than one parameter, only to `actor` and `party`, which the frozen 0.4.1 refused.
const VD15_CASES: usize = 17;

fn character_panel_binds_twice(case: &Json) -> bool {
    let Some(bindings) = case["action"]["bindings"].as_object() else { return false };
    case["function"] == "party"
        && case["allow_entity_ids"] == true
        && case["action"]["params"].is_object()
        && bindings.values().all(|source| source == "actor" || source == "party")
        && bindings.values().filter(|source| *source == "actor").count() > 1
}

/// What is wrong with the port's answer to a VD15 case, if anything: the recorded answer was the
/// refusal for two bindings; the port answers as it does for one binding, so it is a later
/// refusal for the selection, or the action's parameters with the chosen character in every
/// `actor` binding.
fn vd15_problem(case: &Json, actual: &Json) -> Option<String> {
    let refusal = json!({"error": ["CommandRejected", "Party action selection is invalid"], "code": "command_rejected"});
    if json_difference(&case["expected"], &refusal).is_some() {
        return Some(format!("the recorded answer is {}, not the two-binding refusal", case["expected"]));
    }
    let Some(parameters) = actual["ok"].as_object() else {
        return if actual["error"].is_array() { None } else { Some("neither a result nor a refusal".into()) };
    };
    let actor = &case["selection"]["actor"];
    let bindings = case["action"]["bindings"].as_object().unwrap();
    bindings
        .iter()
        .filter(|(_, source)| *source == "actor")
        .find(|(name, _)| parameters.get(name.as_str()) != Some(actor))
        .map(|(name, _)| format!("{name} is not the chosen character {actor}"))
}

#[test]
fn player_action_bindings_match_python() {
    let vectors: Json = serde_json::from_str(VECTORS).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() > 1500, "the vector file is complete");
    let mut failures = Vec::new();
    let mut intended = 0;
    for case in cases {
        let actual = run(case);
        if character_panel_binds_twice(case) {
            // VD15: the frozen 0.4.1 refused these; the port goes on as it does for one binding.
            intended += 1;
            if let Some(problem) = vd15_problem(case, &actual) {
                failures.push(format!("{} (VD15): {problem}, got {actual}", case["label"]));
            }
            continue;
        }
        if json_difference(&actual, &case["expected"]).is_some() {
            failures.push(format!("{}: expected {}, got {}", case["label"], case["expected"], actual));
        }
    }
    assert_eq!(intended, VD15_CASES, "the Character panel cases that bind the chosen character twice");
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
/// the chosen member's own binding; a party panel still refuses two member bindings.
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

/// A Character panel gives the chosen character to every parameter its action binds to `actor`
/// (Second Wind reads both the character and its state); a party panel still binds one. Whatever
/// else was refused stays refused: an unknown source, no bindings, a selection beyond the actor,
/// and a character the panel doesn't show.
#[test]
fn a_character_panel_binds_the_chosen_character_to_several_parameters() {
    let data = json!({"participants": [{"id": "pc.a"}, {"id": "pc.b"}], "entities": {"npc.c": {}}});
    let pick = |actor: &str| json!({"actor": actor});
    let wind = json!({"intent": "use_srd_second_wind", "bindings": {"actor": "actor", "actor_state": "actor"}, "params": {}});
    let resolved = resolve_party_action_parameters(object(&wind), &pick("pc.b"), &data, true).unwrap();
    assert_same_json(
        &Json::Object(resolved),
        &json!({"actor": "pc.b", "actor_state": "pc.b"}),
        "Second Wind",
    );
    assert!(resolve_party_action_parameters(object(&wind), &pick("pc.b"), &data, false).is_err());
    let refused = |action: Json, selection: Json| {
        resolve_party_action_parameters(object(&action), &selection, &data, true)
            .unwrap_err()
            .message()
            .to_owned()
    };
    let invalid = "Party action selection is invalid";
    let target = json!({"intent": "x", "bindings": {"actor": "actor", "target": "target"}, "params": {}});
    assert_eq!(refused(target, pick("pc.a")), invalid);
    assert_eq!(refused(json!({"intent": "x", "bindings": {}, "params": {}}), pick("pc.a")), invalid);
    assert_eq!(refused(wind.clone(), json!({"actor": "pc.a", "target": "pc.b"})), invalid);
    assert_eq!(refused(wind, pick("pc.z")), "The selected party member is unavailable");
}
