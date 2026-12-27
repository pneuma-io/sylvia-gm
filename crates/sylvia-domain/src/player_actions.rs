//! The owner's marker for a direct player action.
//!
//! [`player_control_origin`] identifies the declared UI control a player used (a panel action, a
//! saved result-card button, the level-up card or a mechanics choice), and [`valid_player_action_consequence`]
//! recognises the marker that may survive a failed, fully rolled-back mechanic. The stored
//! authority verifier uses the second to refuse a damaged profile. Both are pure JSON rules over
//! domain types, so they live here, below the store; the rest of the player actions are in
//! `sylvia-app`.

use crate::authority::{
    owned_payload, str_enum, validate_authority_identity, validate_authority_identity_value,
};
use crate::error::{DomainError, DomainResult};
use serde_json::json;
use sylvia_base::{Json, JsonMap};

/// `PLAYER_ACTION_ORIGIN`: the consequence kind of a player action's owner marker.
pub const PLAYER_ACTION_ORIGIN: &str = "sylvia_player_action";

/// The value as an integer within `i64`, never a float or a boolean. A wider integer is
/// outside every bound used here and never equals an `i64` revision, so treating it as "not an
/// integer" refuses exactly what 0.4.1 refused.
fn exact_int(value: &Json) -> Option<i64> {
    value.as_i64()
}

str_enum! {
    /// The kind of declared UI control a player used.
    ControlKind {
        Panel = "panel",
        ResultCard = "result_card",
        LevelUp = "level_up",
        MechanicsChoice = "mechanics_choice",
    }
}

/// The control kind a source names, or `None` for any other, none, or a source that is not an
/// object.
pub fn control_kind(source: &Json) -> Option<ControlKind> {
    source.get("kind").and_then(Json::as_str).and_then(ControlKind::parse)
}

/// Whether `object`'s keys are exactly `keys`.
fn keys_are(object: &JsonMap, keys: &[&str]) -> bool {
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

/// Identifies a declared UI control; the caller cannot supply replacement tool arguments. A
/// malformed identity fails as a `ValueError`, every other refusal as `CommandRejected`.
pub fn player_control_origin(
    source: &Json,
    expected_revision: i64,
    selection: &Json,
    session_id: Option<&str>,
) -> DomainResult<JsonMap> {
    let kind = control_kind(source);
    let Json::Object(source) = source else {
        return Err(DomainError::command_rejected("Player control source is invalid"));
    };
    // Once the source is valid: the page's selection is a mapping, or nothing
    // (`differences.md` VD6).
    let extend = |pairs: Vec<(&str, Json)>| -> DomainResult<JsonMap> {
        let selection = match selection {
            Json::Null => Json::Object(JsonMap::new()),
            Json::Object(_) => selection.clone(),
            _ => return Err(DomainError::command_rejected("Player control selection is invalid")),
        };
        let mut origin = JsonMap::new();
        origin.insert("expected_revision".into(), json!(expected_revision));
        origin.insert("selection".into(), selection);
        origin.insert("session_id".into(), session_id.map_or(Json::Null, |id| json!(id)));
        for (key, value) in pairs {
            origin.insert(key.into(), value);
        }
        owned_payload(&Json::Object(origin.clone()))
    };
    if kind == Some(ControlKind::Panel) && keys_are(source, &["kind", "surface_id", "action_id"]) {
        validate_authority_identity_value(&source["surface_id"], "UI surface identity", false)?;
        validate_authority_identity_value(&source["action_id"], "UI surface action identity", false)?;
        return extend(vec![
            ("control", ControlKind::Panel.as_str().into()),
            ("surface_id", source["surface_id"].clone()),
            ("panel_action_id", source["action_id"].clone()),
        ]);
    }
    if kind == Some(ControlKind::ResultCard) && keys_are(source, &["kind", "action_id", "button_index"]) {
        validate_authority_identity_value(&source["action_id"], "Saved card action identity", false)?;
        let index = &source["button_index"];
        if !exact_int(index).is_some_and(|index| (0..8).contains(&index)) {
            return Err(DomainError::command_rejected("Saved card button index is invalid"));
        }
        return extend(vec![
            ("control", ControlKind::ResultCard.as_str().into()),
            ("source_action_id", source["action_id"].clone()),
            ("button_index", index.clone()),
        ]);
    }
    if kind == Some(ControlKind::LevelUp) && keys_are(source, &["kind"]) {
        return extend(vec![("control", ControlKind::LevelUp.as_str().into())]);
    }
    if kind == Some(ControlKind::MechanicsChoice)
        && keys_are(
            source,
            &["kind", "action_id", "choice_id", "choice_sequence", "option_id", "resolution_id"],
        )
    {
        for key in ["action_id", "choice_id", "option_id", "resolution_id"] {
            validate_authority_identity_value(&source[key], &format!("Mechanics choice {key}"), false)?;
        }
        let sequence = &source["choice_sequence"];
        if !exact_int(sequence).is_some_and(|sequence| (0..64).contains(&sequence)) {
            return Err(DomainError::command_rejected("Mechanics choice sequence is invalid"));
        }
        return extend(vec![
            ("control", ControlKind::MechanicsChoice.as_str().into()),
            ("source_action_id", source["action_id"].clone()),
            ("choice_id", source["choice_id"].clone()),
            ("choice_sequence", sequence.clone()),
            ("option_id", source["option_id"].clone()),
            ("resolution_id", source["resolution_id"].clone()),
        ]);
    }
    Err(DomainError::command_rejected("Player control source is invalid"))
}

/// `valid_player_action_consequence(payload, expected_revision=...)`: recognise the owner
/// marker that may survive a failed, fully rolled-back mechanic.
///
/// The marker must be exactly what [`player_control_origin`] builds for the control it names,
/// plus the Ruleset's confirmation and response policy, and for an answer the words of its
/// question and of the option chosen.
pub fn valid_player_action_consequence(payload: &JsonMap, expected_revision: i64) -> bool {
    let Some(Json::Object(origin)) = payload.get("origin") else {
        return false;
    };
    if !keys_are(payload, &["kind", "origin"]) || payload.get("kind") != Some(&json!(PLAYER_ACTION_ORIGIN)) {
        return false;
    }
    let get = |key: &str| origin.get(key).unwrap_or(&Json::Null);
    let (Some(revision), Json::Object(selection), Json::Object(policy)) =
        (exact_int(get("expected_revision")), get("selection"), get("policy"))
    else {
        return false;
    };
    let one_of = |value: &Json, allowed: &[&str]| matches!(value, Json::String(text) if allowed.contains(&text.as_str()));
    if revision != expected_revision
        || revision < 0
        || !keys_are(policy, &["confirmation", "response"])
        || !one_of(&policy["confirmation"], &["none", "required"])
        || !one_of(&policy["response"], &["on_request", "automatic"])
    {
        return false;
    }
    let session_id = get("session_id");
    let control = get("control").as_str().and_then(ControlKind::parse);
    let source = if control == Some(ControlKind::MechanicsChoice) {
        json!({
            "kind": "mechanics_choice", "action_id": get("source_action_id"), "choice_id": get("choice_id"),
            "choice_sequence": get("choice_sequence"), "option_id": get("option_id"),
            "resolution_id": get("resolution_id"),
        })
    } else if control == Some(ControlKind::Panel) {
        json!({"kind": "panel", "surface_id": get("surface_id"), "action_id": get("panel_action_id")})
    } else if control == Some(ControlKind::LevelUp) {
        json!({"kind": "level_up"})
    } else {
        json!({"kind": "result_card", "action_id": get("source_action_id"), "button_index": get("button_index")})
    };
    let session_id = match session_id {
        Json::Null => None,
        Json::String(text) => {
            match validate_authority_identity(text, "Player control session identity", false) {
                Ok(text) => Some(text),
                Err(_) => return false,
            }
        }
        _ => return false,
    };
    let Ok(mut expected) =
        player_control_origin(&source, expected_revision, &Json::Object(selection.clone()), session_id)
    else {
        return false;
    };
    expected.insert("policy".into(), Json::Object(policy.clone()));
    if let (Some(ControlKind::MechanicsChoice), question @ Json::String(_), answer @ Json::String(_)) =
        (control, get("question"), get("answer"))
    {
        expected.insert("question".into(), question.clone());
        expected.insert("answer".into(), answer.clone());
    }
    Json::Object(origin.clone()) == Json::Object(expected)
}
