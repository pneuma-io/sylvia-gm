//! The Python test-suite audit's Anthropic cases against the frozen Python provider
//! (`vectors/generate_audit_anthropic_vectors.py`, which records them with lane 5's own request
//! and stream runners).
//!
//! - Requests: the forced tool choice and temperature for each Claude model id Python's tests
//!   name (one tool, several), thinking off by default and kept when given, native assistant
//!   content replayed in order: `format_request` must give Python's request.
//! - Streams: initial thinking text on `content_block_start`, a streamed `redacted_thinking`
//!   block, and each native stop after visible text: the same bytes through the Rust provider
//!   must give Python's chunks (each one's native content included) and Python's failure.

use futures_util::StreamExt;
use serde_json::Value;
use std::sync::Arc;
use sylvia_base::pyjson::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::anthropic::{self, AnthropicEnvironment, AnthropicProvider};
use sylvia_provider::http::{Piece, ScriptedReply, ScriptedTransport};
use sylvia_provider::types::{ModelInfo, ProviderStreamChunk, PyValue, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/audit_anthropic_vectors.json"))
        .expect("audit anthropic vectors")
}

fn b64(text: &str) -> Vec<u8> {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let (mut out, mut buffer, mut bits) = (Vec::new(), 0u32, 0);
    for byte in text.bytes().filter(|b| *b != b'=') {
        buffer = (buffer << 6) | ALPHABET.iter().position(|c| *c == byte).expect("base64") as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    out
}

fn dumps(value: &Json) -> String {
    pyjson::dumps(value, Dump::DEFAULT)
}

#[test]
fn audit_requests_match_python() {
    let vectors = vectors();
    for case in vectors["requests"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let tools = case["tools"].as_array().unwrap().clone();
        let mut kwargs: JsonMap = case["kwargs"].as_object().unwrap().clone();
        kwargs.entry("max_tokens").or_insert_with(|| Json::from(4096));
        let ours = anthropic::format_request(
            case["model"].as_str().unwrap(),
            case["messages"].as_array().unwrap(),
            Some(&tools),
            case["stream"].as_bool().unwrap(),
            &kwargs,
        );
        match (ours, case.get("format_error")) {
            (Ok(request), None) => {
                assert_eq!(dumps(&Json::Object(request)), dumps(&case["format_request"]), "{name}")
            }
            (ours, theirs) => panic!("{name}: Rust {ours:?}, Python {theirs:?}"),
        }
    }
}

fn check_chunk(actual: &ProviderStreamChunk, expected: &Value, context: &str) {
    assert_eq!(actual.content, expected["content"].as_str().unwrap(), "content, {context}");
    assert_eq!(
        actual.reasoning_content,
        expected["reasoning_content"].as_str().unwrap(),
        "reasoning, {context}"
    );
    let finish = actual.finish_reason.as_ref().map(PyValue::to_json).unwrap_or(Value::Null);
    sylvia_base::testing::assert_same_json(&finish, &expected["finish_reason"], format!("finish, {context}"));
    assert!(actual.tool_call_delta.is_none() && expected["tool_call_delta"].is_null(), "{context}");
    let native = actual.anthropic_content.clone().map(Json::Array).unwrap_or(Json::Null);
    assert_eq!(dumps(&native), dumps(&expected["anthropic_content"]), "native content, {context}");
}

#[tokio::test]
async fn audit_streams_match_python() {
    let vectors = vectors();
    for scenario in vectors["streams"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let pieces = scenario["pieces"].as_array().unwrap().iter().map(|piece| b64(piece.as_str().unwrap()));
        let headers = scenario["response_headers"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
            .collect();
        let transport = ScriptedTransport::new(vec![ScriptedReply::Respond {
            status: u16::try_from(scenario["status"].as_u64().unwrap()).unwrap(),
            headers,
            pieces: pieces.map(Piece::Bytes).collect(),
        }]);
        let mut info = ModelInfo::new("test/claude-sonnet-5-5", "Model", "Test Provider", "byok", "byok");
        info.transport = "anthropic_messages".into();
        let provider = AnthropicProvider::new(
            "http://standin.test/v1",
            "test-key-not-a-secret",
            info.post_init(),
            Some(RetryConfig { max_retries: 0, ..RetryConfig::default() }),
            None,
            4096,
            Vec::new(),
            AnthropicEnvironment::default(),
            Arc::new(transport),
        )
        .expect("provider builds");
        let request = ProviderRequest {
            messages: vectors["messages"].as_array().unwrap().clone(),
            tools: Some(vectors["tools"].as_array().unwrap().clone()),
            stream: false,
            timeout: 30.0,
            options: scenario["kwargs"].as_object().unwrap().clone(),
        };
        let mut chunks = Vec::new();
        let mut failure = None;
        let mut stream = provider.generate_stream(request);
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => chunks.push(chunk),
                Err(error) => failure = Some(error),
            }
        }
        match (&scenario["error"], failure) {
            (Value::Null, None) => {}
            (Value::Null, Some(error)) => panic!("{name}: Rust failed where Python did not: {error:?}"),
            (theirs, None) => panic!("{name}: Python failed with {theirs}, Rust did not"),
            (theirs, Some(error)) => {
                assert_eq!(error.kind.class_name(), theirs["class"].as_str().unwrap(), "{name}");
                assert_eq!(error.message, theirs["message"].as_str().unwrap(), "{name}");
            }
        }
        let expected = scenario["chunks"].as_array().unwrap();
        assert_eq!(chunks.len(), expected.len(), "chunk count for {name}");
        for (position, (ours, theirs)) in chunks.iter().zip(expected).enumerate() {
            check_chunk(ours, theirs, &format!("{name} chunk {position}"));
        }
    }
}
