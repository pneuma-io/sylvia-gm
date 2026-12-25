//! A character's creation check with a value it can't work out refuses the character: the player
//! reads a plain sentence, and the diagnostic names the value for the ruleset's author.

use serde_json::json;
use sylvia_app::character_rules::verify_character_rules;
use sylvia_domain::DomainError;

fn program(value: &str) -> serde_json::Value {
    json!({
        "description": "A sailor's papers name a home port.",
        "definitions": {"harbours": {"Gull": 3}},
        "effects": [
            {"set": {"field": "_berth", "value": value}},
            {"require": {"condition": "_berth == null or _berth > 0", "error": "No berth is left."}},
        ],
    })
}

#[test]
fn a_check_with_a_gap_in_it_refuses_the_character_and_names_the_value() {
    let sailor = json!({"port": "Heron"});
    let state = json!({});
    let read = "definitions.harbours[participant.port]";
    let refused = verify_character_rules(&sailor, &state, Some(&program(read)), None, None);
    let Err(DomainError::Rejected { code, message, diagnostics, .. }) = refused else {
        panic!("refused, not {refused:?}")
    };
    assert_eq!(code, "character_initial_state_validation_failed");
    assert_eq!(message, "The Ruleset could not validate the character's declared choices.");
    assert!(diagnostics[0].message.contains(read), "{:?}", diagnostics[0].message);

    let may_be_missing = program(&format!("value_or({read}, null)"));
    assert!(verify_character_rules(&sailor, &state, Some(&may_be_missing), None, None).is_ok());
}
