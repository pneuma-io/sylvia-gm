//! The fields the OpenAI SDK's Chat Completions models declare (openai 2.53.0), and how the
//! transport reads a response the way the SDK built it.
//!
//! The SDK builds its response models without validation: a field a model declares reads as
//! `null` when the JSON lacks it, an undeclared key is kept as an extra field, and a value of the
//! wrong type is kept as it is. So a field the JSON lacks is `null` when the model declares it and
//! absent otherwise, and only an absent field takes a reader's default. The lists are checked
//! against the SDK in `tests/chat_vectors.rs`. (The Anthropic and Responses SDKs' models are in
//! `sdk_models`.)

use sylvia_base::Json;

static NULL: Json = Json::Null;

/// Declared fields of each model the Chat Completions transport reads.
pub mod models {
    pub const CHUNK: &[&str] = &[
        "id",
        "choices",
        "created",
        "model",
        "object",
        "moderation",
        "service_tier",
        "system_fingerprint",
        "usage",
    ];
    pub const CHUNK_CHOICE: &[&str] = &["delta", "finish_reason", "index", "logprobs"];
    pub const DELTA: &[&str] = &["content", "function_call", "refusal", "role", "tool_calls"];
    pub const DELTA_TOOL_CALL: &[&str] = &["index", "id", "function", "type"];
    pub const DELTA_FUNCTION: &[&str] = &["arguments", "name"];
    pub const USAGE: &[&str] = &[
        "completion_tokens",
        "prompt_tokens",
        "total_tokens",
        "completion_tokens_details",
        "prompt_tokens_details",
    ];
    pub const COMPLETION_DETAILS: &[&str] =
        &["accepted_prediction_tokens", "audio_tokens", "reasoning_tokens", "rejected_prediction_tokens"];
    pub const PROMPT_DETAILS: &[&str] = &["audio_tokens", "cache_write_tokens", "cached_tokens"];
    pub const COMPLETION: &[&str] = CHUNK;
    pub const COMPLETION_CHOICE: &[&str] = &["finish_reason", "index", "logprobs", "message"];
    pub const MESSAGE: &[&str] =
        &["content", "refusal", "role", "annotations", "audio", "function_call", "tool_calls"];
    pub const FUNCTION_TOOL_CALL: &[&str] = &["id", "function", "type"];
    pub const FUNCTION: &[&str] = &["arguments", "name"];
    pub const CUSTOM_TOOL_CALL: &[&str] = &["id", "custom", "type"];
}

/// A field of `value` read as the SDK model with `declared` fields: the field's value, `null`
/// for a declared field the JSON lacks, and `None` for an undeclared one it lacks (so a reader's
/// default applies). A value that is not a JSON object has no fields.
pub fn field<'a>(value: &'a Json, declared: &[&str], name: &str) -> Option<&'a Json> {
    let map = value.as_object()?;
    match map.get(name) {
        Some(found) => Some(found),
        None if declared.contains(&name) => Some(&NULL),
        None => None,
    }
}

/// [`field`], with `null` for a field that is absent.
pub fn field_or_null<'a>(value: &'a Json, declared: &[&str], name: &str) -> &'a Json {
    field(value, declared, name).unwrap_or(&NULL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn declared_fields_read_as_null_and_undeclared_ones_are_absent() {
        let usage = json!({"prompt_tokens": 3});
        assert_eq!(field(&usage, models::USAGE, "prompt_tokens"), Some(&json!(3)));
        assert_eq!(field(&usage, models::USAGE, "total_tokens"), Some(&Json::Null));
        assert_eq!(field(&usage, models::USAGE, "cost"), None);
        assert_eq!(field(&json!("text"), models::USAGE, "prompt_tokens"), None);
        assert_eq!(field_or_null(&usage, models::USAGE, "cost"), &Json::Null);
    }
}
