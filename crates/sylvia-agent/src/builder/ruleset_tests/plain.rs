//! The values a scenario observes, as saved results hold them: each record as its fields in
//! declaration order, each enum as its value, mappings and sequences as JSON. Result data never
//! carries provider messages or runtime handles.

use sylvia_app::action_sequences::PlayerActionAnswer;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    ActionReceipt, AwaitingChoiceReceipt, MechanicsChoiceRequest, MechanicsExecutionReceipt,
    ModelDecisionBoundary,
};

fn object(pairs: Vec<(&str, Json)>) -> Json {
    Json::Object(pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect())
}

fn text(value: Option<&str>) -> Json {
    value.map_or(Json::Null, Json::from)
}

pub fn action_receipt(receipt: &ActionReceipt) -> JsonMap {
    let Json::Object(map) = object(vec![
        ("campaign_id", receipt.campaign_id.as_str().into()),
        ("action_id", receipt.action_id.as_str().into()),
        ("status", receipt.status.as_str().into()),
        ("result", Json::Object(receipt.result.clone())),
        ("resulting_revision", receipt.resulting_revision.into()),
    ]) else {
        unreachable!("built as an object")
    };
    map
}

fn choice_request(request: &MechanicsChoiceRequest) -> Json {
    let options = request
        .options
        .iter()
        .map(|option| {
            object(vec![
                ("option_id", option.option_id.as_str().into()),
                ("label", option.label.as_str().into()),
            ])
        })
        .collect();
    object(vec![
        ("choice_id", request.choice_id.as_str().into()),
        ("prompt", request.prompt.as_str().into()),
        ("options", Json::Array(options)),
    ])
}

pub fn awaiting_choice(receipt: &AwaitingChoiceReceipt) -> JsonMap {
    let Json::Object(map) = object(vec![
        ("campaign_id", receipt.campaign_id.as_str().into()),
        ("action_id", receipt.action_id.as_str().into()),
        ("basis_revision", receipt.basis_revision.into()),
        ("turn_id", receipt.turn_id.as_str().into()),
        ("choice", choice_request(&receipt.choice)),
        ("choice_sequence", receipt.choice_sequence.into()),
    ]) else {
        unreachable!("built as an object")
    };
    map
}

pub fn receipt(receipt: &MechanicsExecutionReceipt) -> JsonMap {
    match receipt {
        MechanicsExecutionReceipt::Action(receipt) => action_receipt(receipt),
        MechanicsExecutionReceipt::AwaitingChoice(receipt) => awaiting_choice(receipt),
    }
}

/// What ending a question gave: the action's receipt, or its next question.
pub fn execution(execution: &sylvia_app::authority::actions::ActionExecution) -> JsonMap {
    match execution {
        sylvia_app::authority::actions::ActionExecution::Receipt(receipt) => action_receipt(receipt),
        sylvia_app::authority::actions::ActionExecution::AwaitingChoice(receipt) => awaiting_choice(receipt),
    }
}

/// A player action's answer: its receipt, its saved choice, or the preview mapping.
pub fn player_action(answer: &PlayerActionAnswer) -> JsonMap {
    match answer {
        PlayerActionAnswer::Receipt(receipt) => action_receipt(receipt),
        PlayerActionAnswer::AwaitingChoice(receipt) => awaiting_choice(receipt),
        PlayerActionAnswer::Preview(preview) => preview.clone(),
    }
}

pub fn decision_boundary(boundary: Option<&ModelDecisionBoundary>) -> Json {
    let Some(boundary) = boundary else { return Json::Null };
    let actors = boundary
        .eligible_actors
        .iter()
        .map(|actor| {
            object(vec![
                ("actor_id", actor.actor_id.as_str().into()),
                ("actor_name", actor.actor_name.as_str().into()),
                ("actor_state", Json::Object(actor.actor_state.clone())),
            ])
        })
        .collect();
    object(vec![
        ("owner", boundary.owner.as_str().into()),
        ("actor_id", text(boundary.actor_id.as_deref())),
        ("actor_name", text(boundary.actor_name.as_deref())),
        ("actor_state", Json::Object(boundary.actor_state.clone())),
        ("campaign_revision", boundary.campaign_revision.into()),
        ("active_side_id", text(boundary.active_side_id.as_deref())),
        ("focused_actor_id", text(boundary.focused_actor_id.as_deref())),
        ("eligible_actors", Json::Array(actors)),
        ("preparation", boundary.preparation.clone().map_or(Json::Null, Json::Object)),
    ])
}

/// Each committed action's whole engine result,
/// as its receipt holds it (the session keeps a committed result in model history without its
/// `context`).
pub fn with_engine_results(
    tool_results: Vec<JsonMap>,
    receipts: &[MechanicsExecutionReceipt],
) -> Vec<JsonMap> {
    let engine_results: Vec<(&str, &JsonMap)> = receipts
        .iter()
        .filter_map(|receipt| match receipt {
            MechanicsExecutionReceipt::Action(receipt) => Some((receipt.action_id.as_str(), &receipt.result)),
            MechanicsExecutionReceipt::AwaitingChoice(_) => None,
        })
        .collect();
    tool_results
        .into_iter()
        .map(|mut item| {
            let result = item.get("result").and_then(Json::as_object).cloned().unwrap_or_default();
            let committed = result.get("status").is_some_and(|status| status == "action_committed");
            let action_id = result.get("action_id").and_then(Json::as_str);
            // Later receipts for the same action replace earlier ones, as a dict comprehension does.
            let engine = action_id.and_then(|id| engine_results.iter().rev().find(|(each, _)| *each == id));
            if let (true, Some((_, engine))) = (committed, engine) {
                let mut result = result.clone();
                result.insert("result".into(), Json::Object((*engine).clone()));
                item.insert("result".into(), Json::Object(result));
            }
            item
        })
        .collect()
}
