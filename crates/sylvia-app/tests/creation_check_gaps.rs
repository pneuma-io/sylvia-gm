//! A character's creation check with a value it can't work out: only a requirement refuses the
//! character. The player then reads the requirement's own sentence and never a formula; the diagnostic's
//! `actual` names the value for the ruleset's author.

use serde_json::json;
use sylvia_app::character_rules::verify_character_rules;
use sylvia_app::initial_character_state::creation_note;
use sylvia_domain::authority::{canonical_payload_is_safe, Participant, ParticipantFields};
use sylvia_domain::package_library::ParticipantArtifactDeclaration;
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

/// The note a campaign keeps with the sailor, whose papers name `port`.
fn note(port: &str, condition: &str) -> Option<serde_json::Value> {
    let object = |value: serde_json::Value| value.as_object().cloned().expect("an object");
    let sailor = Participant::new(ParticipantFields {
        participant_id: "sailor".into(),
        kind: "player_character".into(),
        package_id: "example.ferry".into(),
        package_version: "1.0.0".into(),
        data: object(json!({"port": port, "age": 30})),
        package_sha256: Some("a".repeat(64)),
        schema_id: Some("sailor".into()),
        schema_sha256: Some("b".repeat(64)),
        validation_status: "validated".into(),
        adaptation_id: None,
    })
    .expect("a sailor");
    let declaration = ParticipantArtifactDeclaration {
        kind: "player_character".into(),
        schema_id: "sailor".into(),
        schema: object(json!({"type": "object"})),
        schema_sha256: "b".repeat(64),
        entity_state_schema: Some(object(json!({"type": "object"}))),
        initial_state_calculations: Vec::new(),
        initial_state_validation: Some(object(program(condition))),
        entity_kind: None,
    };
    creation_note(&sailor, &json!({}), &declaration, None).expect("the sailor is made")
}

#[test]
fn the_campaign_keeps_the_value_the_requirement_that_read_it_and_the_rules() {
    let berthless = "_berth == null or _berth > 0";
    let kept = note("Heron", berthless).expect("a note");
    assert_eq!(kept["values"][0]["value"], BERTH);
    assert_eq!(kept["values"].as_array().map(Vec::len), Some(1));
    assert_eq!(kept["requirements"], json!([berthless]));
    assert_eq!(
        kept["rules"],
        json!({"package_id": "example.ferry", "version": "1.0.0", "content_sha256": "a".repeat(64)})
    );
    assert!(canonical_payload_is_safe(&kept), "a campaign can't start with it: {kept}");
}

#[test]
fn a_value_no_requirement_read_is_kept_too_and_a_whole_character_has_no_note() {
    let kept = note("Heron", "participant.age >= 16").expect("a note");
    assert_eq!((&kept["values"][0]["value"], &kept["requirements"]), (&json!(BERTH), &json!([])));
    assert_eq!(note("Gull", "_berth > 0"), None);
}
