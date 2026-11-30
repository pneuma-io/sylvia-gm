//! Python test audit (lane 4): `test_provider_cache.py`'s two parse tests, ported. A reported
//! cache read or write keeps its presence: absent stays unknown (`None`), a measured zero stays
//! zero, a figure stays that figure, for a Chat Completions response (OpenRouter's shape) and a
//! Responses one. The inputs and expected values are the Python tests'.

use serde_json::{json, Value};
use sylvia_provider::{chat, responses};

#[test]
fn chat_completion_cache_reads_and_writes_preserve_absence() {
    for (details, read, write) in [
        (Value::Null, None, None),
        (json!({"cached_tokens": 0, "cache_write_tokens": 0}), Some(0), Some(0)),
        (json!({"cached_tokens": 24, "cache_write_tokens": 8}), Some(24), Some(8)),
    ] {
        let raw = json!({
            "model": "synthetic-model",
            "choices": [{"message": {"content": "Done", "tool_calls": null}, "finish_reason": "stop"}],
            "usage": {"prompt_tokens": 40, "completion_tokens": 5, "total_tokens": 45, "prompt_tokens_details": details},
        });
        let response = chat::parse_completion(&raw, "synthetic-model", false, false).unwrap();
        assert_eq!(response.cache_usage.cache_read_tokens, read, "{details}");
        assert_eq!(response.cache_usage.cache_write_tokens, write, "{details}");
    }
}

#[test]
fn responses_cache_details_preserve_presence() {
    for (read, write) in [(None, None), (Some(0), Some(0)), (Some(12), Some(8))] {
        let raw = json!({
            "output": [],
            "status": "completed",
            "usage": {"input_tokens": 40, "output_tokens": 5, "total_tokens": 45,
                      "input_tokens_details": {"cached_tokens": read, "cache_write_tokens": write}},
        });
        let response = responses::parse_response(&raw, "synthetic-model").unwrap();
        assert_eq!(response.cache_usage.cache_read_tokens, read, "{read:?}");
        assert_eq!(response.cache_usage.cache_write_tokens, write, "{write:?}");
    }
}
