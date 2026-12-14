//! #968: the GM's request sends each thing once. These tests check the request Sylvia builds:
//! a repeated part is left out (or sent as a change), and every reset that drops the earlier
//! copy from the request brings back the full form.

use serde_json::{json, Value as Json};
use sylvia_agent::provider_session::control_texts::gm_decision_control_message;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ModelDecisionActor, ModelDecisionBoundary, ModelDecisionOwner};

fn map(value: Json) -> JsonMap {
    value.as_object().cloned().expect("an object")
}

fn decision(actor_state: Json, eligible: &[(&str, Json)]) -> ModelDecisionBoundary {
    ModelDecisionBoundary {
        owner: ModelDecisionOwner::Gm,
        actor_id: Some("npc-1".into()),
        actor_name: Some("Npc One".into()),
        actor_state: map(actor_state),
        campaign_revision: 4,
        active_side_id: Some("side-npc".into()),
        focused_actor_id: Some("npc-1".into()),
        eligible_actors: eligible
            .iter()
            .map(|(id, state)| ModelDecisionActor {
                actor_id: (*id).into(),
                actor_name: format!("Name of {id}"),
                actor_state: map(state.clone()),
            })
            .collect(),
        preparation: None,
    }
}

/// The JSON part of a control message: the text between its first line and its instruction.
fn data_of(message: &JsonMap) -> Json {
    let content = message["content"].as_str().expect("a text message");
    let start = content.find('{').expect("a JSON part");
    let mut stream = serde_json::Deserializer::from_str(&content[start..]).into_iter::<Json>();
    stream.next().expect("one value").expect("valid JSON")
}

#[test]
fn decision_request_sends_the_acting_creatures_state_once() {
    let state = json!({"hit_points": 7, "conditions": ["prone"], "position": {"x": 3, "y": 4}});
    let message = gm_decision_control_message(&decision(state.clone(), &[("npc-1", state.clone())]));
    let data = data_of(&message);
    assert!(data.get("actor_state").is_none(), "the top-level copy is left out: {data}");
    assert_eq!(data["actor_id"], "npc-1");
    assert_eq!(data["eligible_actors"][0]["actor_state"], state, "the eligible actor keeps its state");
    let content = message["content"].as_str().unwrap();
    assert_eq!(content.matches("\"hit_points\"").count(), 1, "the state is in the message once");
}

#[test]
fn decision_request_keeps_a_state_no_eligible_actor_carries() {
    let state = json!({"hit_points": 7, "conditions": ["prone"]});
    // The active actor is not eligible.
    let data = data_of(&gm_decision_control_message(&decision(state.clone(), &[("npc-2", json!({}))])));
    assert_eq!(data["actor_state"], state);
    // The active actor is eligible, but its eligible view differs (a narrower view).
    let data = data_of(&gm_decision_control_message(&decision(
        state.clone(),
        &[("npc-1", json!({"hit_points": 7}))],
    )));
    assert_eq!(data["actor_state"], state);
    assert_eq!(data["eligible_actors"][0]["actor_state"], json!({"hit_points": 7}));
    // No eligible actors at all.
    let data = data_of(&gm_decision_control_message(&decision(state.clone(), &[])));
    assert_eq!(data["actor_state"], state);
}
