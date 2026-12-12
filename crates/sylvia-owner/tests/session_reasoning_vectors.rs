//! `sylvia_owner::session_reasoning` against the recorded vectors
//! (`tests/vectors/session_reasoning_vectors.json`): 210 sessions (both roles, five models, saved
//! and next-reply efforts including the special and unsupported values), each with
//! `reasoning_state` for three next-reply models, `speed_state` for four saved speeds and the
//! same three models, and `validate_model_preferences` in both modes. A payload is compared as
//! text, so key order counts; a refusal by its message.
//!
//! There are no next-reply choices: a model switch checks only the chat's saved effort, and
//! clears a next-reply effort a 0.4.1 profile left when the new model can't use it. The recorded
//! verdicts still decide both: `validate_model_preferences` follows the recorded `once=False`
//! verdict for the same session without a next-reply effort (with the refusal's new wording),
//! and `leftover_effort_applies` follows the recorded `once=True` verdict on the next-reply
//! effort.

use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::SessionRecordFields;
use sylvia_owner::session_reasoning::{
    leftover_effort_applies, reasoning_state, speed_state, validate_model_preferences,
};

fn text(value: &Json) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn outcome<T: Into<Json>>(result: CodedResult<T>) -> Json {
    match result {
        Ok(value) => serde_json::json!({ "ok": value.into() }),
        Err(error) => serde_json::json!({ "error": error.message }),
    }
}

/// A next-reply model as `(provider_id, model_id)`.
fn once(model: &Option<(String, String)>) -> Option<(&str, &str)> {
    model.as_ref().map(|(provider, model)| (provider.as_str(), model.as_str()))
}

fn map(result: CodedResult<JsonMap>) -> Json {
    outcome(result.map(Json::Object))
}

#[test]
fn session_reasoning_matches_python() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/session_reasoning_vectors.json");
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let vectors: Json = serde_json::from_str(&source).unwrap();
    let choices = vectors["choices"].as_array().unwrap();
    let once_models: Vec<Option<(String, String)>> = vectors["once_models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|model| {
            model
                .as_object()
                .map(|model| (text(&model["provider_id"]).unwrap(), text(&model["model_id"]).unwrap()))
        })
        .collect();
    let speeds: Vec<Option<String>> = vectors["speeds"].as_array().unwrap().iter().map(text).collect();
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 210);
    // The recorded `once=False` verdict for each session without a next-reply effort.
    let saved_verdicts: std::collections::HashMap<String, &Json> = cases
        .iter()
        .filter(|case| case["session"]["reasoning_effort_once"].is_null())
        .map(|case| (saved_key(&case["session"]), &case["validate"][0]))
        .collect();
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let spec = &case["session"];
        let session = SessionRecordFields {
            session_id: "session-1".into(),
            campaign_id: None,
            role: WriterRole::parse(spec["role"].as_str().unwrap()).unwrap(),
            provider_id: text(&spec["provider_id"]).unwrap(),
            model_id: text(&spec["model_id"]).unwrap(),
            reasoning_effort: text(&spec["reasoning_effort"]),
            reasoning_effort_once: text(&spec["reasoning_effort_once"]),
            ..SessionRecordFields::default()
        };
        let mut check = |label: String, got: Json, want: &Json| {
            // As text: `serde_json`'s equality ignores key order, which the recorded payloads fix.
            let (got, want) = (got.to_string(), want.to_string());
            if got != want {
                failures.push(format!("#{index} {spec} {label}\n  Rust   {got}\n  Python {want}"));
            }
        };
        for (slot, model) in once_models.iter().enumerate() {
            check(
                format!("reasoning {slot}"),
                map(reasoning_state(&session, choices, once(model))),
                &case["reasoning"][slot],
            );
        }
        for (row, speed) in speeds.iter().enumerate() {
            for (slot, model) in once_models.iter().enumerate() {
                check(
                    format!("speed {row}/{slot}"),
                    map(speed_state(&session, choices, speed.as_deref(), once(model))),
                    &case["speed"][row][slot],
                );
            }
        }
        let saved_verdict =
            saved_verdicts.get(&saved_key(spec)).expect("a session without a next-reply effort");
        let want = match &session.reasoning_effort {
            Some(effort) if saved_verdict.get("error").is_some() => serde_json::json!({"error": format!(
                "The destination model does not support reasoning effort '{effort}'. Select Mode default for this chat before switching models."
            )}),
            _ => serde_json::json!({"ok": null}),
        };
        check(
            "validate".into(),
            outcome(validate_model_preferences(&session, choices).map(|()| Json::Null)),
            &want,
        );
        let applies = match session.reasoning_effort_once.as_deref() {
            None | Some("") => true,
            Some(_) => case["validate"][1].get("ok").is_some(),
        };
        check(
            "leftover applies".into(),
            outcome(leftover_effort_applies(&session, choices)),
            &serde_json::json!({ "ok": applies }),
        );
    }
    assert!(
        failures.is_empty(),
        "{} differ:\n{}",
        failures.len(),
        failures.iter().take(10).cloned().collect::<Vec<_>>().join("\n")
    );
}

/// A session's role, model and saved effort, without its next-reply effort.
fn saved_key(spec: &Json) -> String {
    serde_json::json!([spec["role"], spec["provider_id"], spec["model_id"], spec["reasoning_effort"]])
        .to_string()
}
