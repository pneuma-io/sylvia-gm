//! Bounded public choice records used by durable deterministic
//! action reservations.

use crate::authority::{
    mechanic_outcome_is_safe, validate_authority_identity_value, ActionReceipt, ActionStatus,
    MechanicOutcome, MechanicsChoiceAnswer, MechanicsChoiceOption, MechanicsChoiceRequest,
};
use crate::error::{DomainError, DomainResult};
use crate::json_read::{has_exact_keys, into_object};
use serde_json::json;
use sylvia_base::{Json, JsonMap};

/// The code in the saved result of an action dropped because its question was set aside.
pub const SET_ASIDE_CODE: &str = "question_set_aside";

/// Whether the action was dropped because its question was set aside.
pub fn question_set_aside(receipt: &ActionReceipt) -> bool {
    receipt.status == ActionStatus::Failed
        && receipt.result.get("code").and_then(Json::as_str) == Some(SET_ASIDE_CODE)
}

/// `choice_payload(choice)`: only the public descriptor, without an interpreter continuation.
/// `decline` is a member only of an offer.
pub fn choice_payload(choice: &MechanicsChoiceRequest) -> JsonMap {
    let options: Vec<Json> =
        choice.options.iter().map(|o| json!({"option_id": o.option_id, "label": o.label})).collect();
    let mut payload =
        into_object(json!({"choice_id": choice.choice_id, "prompt": choice.prompt, "options": options}));
    if let Some(decline) = &choice.decline {
        payload.insert("decline".into(), decline.as_str().into());
    }
    payload
}

/// Whether `value` is not an object with exactly the members `names`.
fn keys_differ(value: &Json, names: &[&str]) -> bool {
    !has_exact_keys(value, names)
}

/// `choice_from_payload(value)`: reject malformed saved requests before replaying any answer.
pub fn choice_from_payload(value: &Json) -> DomainResult<MechanicsChoiceRequest> {
    let offer = value.get("decline").is_some();
    let fields: &[&str] = &["choice_id", "prompt", "options", "decline"];
    if !value.is_object() || keys_differ(value, if offer { fields } else { &fields[..3] }) {
        return Err(DomainError::value("Saved mechanics choice fields are invalid"));
    }
    let Some(options) = value["options"].as_array() else {
        return Err(DomainError::value("Saved mechanics choice options are invalid"));
    };
    if options.iter().any(|o| !o.is_object() || keys_differ(o, &["option_id", "label"])) {
        return Err(DomainError::value("Saved mechanics choice option fields are invalid"));
    }
    // The record holds text only, so the safety check never refuses a field for its type.
    let invalid = || DomainError::value("Saved mechanics choice is invalid");
    let text = |field: &Json| field.as_str().map(str::to_owned).ok_or_else(invalid);
    let mut parsed = Vec::with_capacity(options.len());
    for option in options {
        parsed.push(MechanicsChoiceOption {
            option_id: text(&option["option_id"])?,
            label: text(&option["label"])?,
        });
    }
    let choice = MechanicsChoiceRequest {
        choice_id: text(&value["choice_id"])?,
        prompt: text(&value["prompt"])?,
        options: parsed,
        decline: if offer { Some(text(&value["decline"])?) } else { None },
    };
    let outcome = MechanicOutcome { choice: Some(choice), ..Default::default() };
    if !mechanic_outcome_is_safe(&outcome) {
        return Err(invalid());
    }
    Ok(outcome.choice.expect("set above"))
}

/// `answer_payload(answer)`: the exact request and caller identity needed for safe retries.
/// `set_aside` is a member only of an offer the player set aside.
pub fn answer_payload(answer: &MechanicsChoiceAnswer) -> JsonMap {
    let mut payload = into_object(json!({
        "resolution_id": answer.resolution_id,
        "request": choice_payload(&answer.request),
        "option_id": answer.option_id,
        "session_id": answer.session_id,
    }));
    if answer.set_aside {
        payload.insert("set_aside".into(), true.into());
    }
    payload
}

/// `answers_from_payload(value)`: at most 63 prior answers, leaving room for the current 64th.
pub fn answers_from_payload(value: &Json) -> DomainResult<Vec<MechanicsChoiceAnswer>> {
    if value.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = value.as_array().filter(|items| items.len() < 64) else {
        return Err(DomainError::value("Saved mechanics choice sequence is invalid"));
    };
    let mut answers = Vec::with_capacity(items.len());
    let mut identities: Vec<String> = Vec::new();
    for item in items {
        let set_aside = item.get("set_aside") == Some(&Json::Bool(true));
        let fields: &[&str] = &["resolution_id", "request", "option_id", "session_id", "set_aside"];
        if !item.is_object() || keys_differ(item, if set_aside { fields } else { &fields[..4] }) {
            return Err(DomainError::value("Saved mechanics choice answer fields are invalid"));
        }
        let resolution_id =
            validate_authority_identity_value(&item["resolution_id"], "Choice resolution identity", false)?;
        if identities.iter().any(|existing| existing == resolution_id) {
            return Err(DomainError::value("Saved mechanics choice answers repeat a resolution identity"));
        }
        identities.push(resolution_id.to_owned());
        let request = choice_from_payload(&item["request"])?;
        // The saved answer names one of the request's options by its text identity.
        let option_id = item["option_id"].as_str();
        if !request.options.iter().any(|o| option_id == Some(o.option_id.as_str())) {
            return Err(DomainError::value("Saved mechanics choice option is invalid"));
        }
        let session_id = match &item["session_id"] {
            Json::Null => None,
            other => {
                Some(validate_authority_identity_value(other, "Choice session identity", false)?.to_owned())
            }
        };
        answers.push(MechanicsChoiceAnswer {
            resolution_id: resolution_id.to_owned(),
            request,
            option_id: option_id.expect("equal to an option's text").to_owned(),
            session_id,
            set_aside,
        });
    }
    Ok(answers)
}
