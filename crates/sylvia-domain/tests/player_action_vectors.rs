//! Compare sylvia_domain::player_actions with the frozen Python.
//!
//! Regenerate with `tests/vectors/generate_player_action_vectors.py` (needs the snapshot's Python).

mod common;

use serde_json::json;
use sylvia_base::json;
use sylvia_base::testing::assert_same_json;
use sylvia_base::Json;
use sylvia_domain::player_actions::{
    player_control_origin, valid_player_action_consequence, PLAYER_ACTION_ORIGIN,
};

fn vectors() -> Json {
    json::loads(include_str!("vectors/player_action_vectors.json")).expect("vector file is valid JSON")
}

#[test]
fn origin_kind_matches_python() {
    assert_same_json(
        &json!(PLAYER_ACTION_ORIGIN),
        &vectors()["PLAYER_ACTION_ORIGIN"],
        "PLAYER_ACTION_ORIGIN",
    );
}

#[test]
fn control_origins_match_python() {
    let vectors = vectors();
    let cases = vectors["origins"].as_array().unwrap();
    assert!(cases.len() > 400);
    let mut tally = common::Tally::default();
    for case in cases {
        let selection = &case["selection"];
        let session_id = case["session_id"].as_str();
        let revision = case["expected_revision"].as_i64().unwrap();
        let actual = match player_control_origin(&case["source"], revision, selection, session_id) {
            Ok(origin) => json!({"ok": origin, "keys": origin.keys().collect::<Vec<_>>()}),
            Err(error) => json!({"raise": error.python_class(), "message": error.message()}),
        };
        let key =
            format!("{} {} {} {}", case["source"], selection, case["expected_revision"], case["session_id"]);
        tally.add("control_origins", &key, &case["result"], &actual);
    }
    tally.assert("control_origins", 0);
}

#[test]
fn consequences_match_python() {
    let vectors = vectors();
    let cases = vectors["consequences"].as_array().unwrap();
    assert!(cases.len() > 8000);
    let valid = cases.iter().filter(|case| case["valid"] == json!(true)).count();
    assert!(valid > 200, "the owner's own markers are recognised");
    for case in cases {
        let payload = case["payload"].as_object().unwrap();
        let expected = case["expected_revision"].as_i64().unwrap();
        assert_same_json(
            &json!(valid_player_action_consequence(payload, expected)),
            &case["valid"],
            format!("payload {} at revision {expected}", case["payload"]),
        );
    }
}

/// An answer's record may carry the words of its question and of the option chosen, both or neither,
/// and no other control's record may.
#[test]
fn only_an_answer_carries_the_words_of_its_question() {
    let answer = json!({"kind": "mechanics_choice", "action_id": "bet", "choice_id": "keep-roll",
        "choice_sequence": 0, "option_id": "keep", "resolution_id": "answer-1"});
    let panel = json!({"kind": "panel", "surface_id": "sheet", "action_id": "attack"});
    let words = [("question", json!("You rolled 4. Keep it?")), ("answer", json!("Keep it"))];
    let valid = |source: &Json, added: &[(&str, Json)]| {
        let mut origin = player_control_origin(source, 3, &Json::Null, Some("session")).unwrap();
        origin.insert("policy".into(), json!({"confirmation": "required", "response": "automatic"}));
        origin.extend(added.iter().map(|(key, value)| ((*key).to_owned(), value.clone())));
        let payload = json!({"kind": PLAYER_ACTION_ORIGIN, "origin": origin});
        valid_player_action_consequence(payload.as_object().unwrap(), 3)
    };
    assert!(valid(&answer, &[]) && valid(&answer, &words));
    assert!(!valid(&answer, &words[..1]) && !valid(&answer, &words[1..]));
    assert!(!valid(&answer, &[words[0].clone(), ("answer", json!(1))]));
    assert!(valid(&panel, &[]) && !valid(&panel, &words));
}
