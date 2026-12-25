//! A character's creation check with a value it can't work out: only a requirement refuses the
//! character. The player then reads the requirement's own sentence and never a formula; the diagnostic's
//! `actual` names the value for the ruleset's author.

use serde_json::json;
use sylvia_app::character_rules::verify_character_rules;
use sylvia_domain::DomainError;

const BERTH: &str = "definitions.harbours[participant.port]";

/// A sailor's papers name a home port, and `condition` is all that is required.
fn program(condition: &str) -> serde_json::Value {
    json!({
        "description": "A sailor's papers name a home port.",
        "definitions": {"harbours": {"Gull": 3}},
        "effects": [
            {"set": {"field": "_berth", "value": BERTH}},
            {"require": {"condition": condition, "error": "No berth is left."}},
        ],
    })
}

fn check(condition: &str) -> Result<(), DomainError> {
    let sailor = json!({"port": "Heron", "age": 30});
    verify_character_rules(&sailor, &json!({}), Some(&program(condition)), None, None).map(|_| ())
}

#[test]
fn a_gap_no_requirement_needs_refuses_nobody() {
    check("participant.age >= 16").expect("a grown sailor");
    check("_berth == null or _berth > 0").expect("a sailor with no berth");
}

#[test]
fn a_requirement_that_needs_the_gap_refuses_and_names_it() {
    let Err(DomainError::Rejected { code, message, diagnostics, .. }) = check("_berth > 0") else {
        panic!("a sailor with no berth is refused")
    };
    assert_eq!(code, "character_initial_state_rule_rejected");
    assert_eq!(message, "No berth is left.");
    // The player's card shows each diagnostic's message.
    let shown: Vec<_> = diagnostics.iter().map(|one| one.message.as_str()).collect();
    assert_eq!(shown, ["No berth is left."]);
    let not_worked_out = diagnostics[0].actual.as_deref().expect("the value that failed");
    assert!(not_worked_out.contains(BERTH), "{not_worked_out}");
}
