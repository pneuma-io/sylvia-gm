//! Python test audit (lane 4): two `test_provider_stream_failures.py` tests, ported over the
//! scripted transport with the tests' own inputs and assertions.
//!
//! - `test_anthropic_optional_auth_reaches_real_sdk_transport`: with no key, a key, a configured
//!   `X-Api-Key` or a configured `Authorization` header, streaming or not, the request carries
//!   `x-api-key` as the configured header or the key (none when both are empty) and
//!   `authorization` only when configured, and the reply is read.
//! - `test_anthropic_read_timeout_after_streaming_is_a_provider_failure`: a read timeout after
//!   the first events is a provider timeout without the transport's text, the text already
//!   streamed kept, one request sent.

use futures_util::StreamExt;
use serde_json::json;
use std::sync::Arc;
use sylvia_provider::anthropic::{AnthropicEnvironment, AnthropicProvider};
use sylvia_provider::http::{Piece, ScriptedReply, ScriptedTransport, TransportError};
use sylvia_provider::types::{ModelInfo, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

const STREAM_READY: &[u8] = b"event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Ready.\"}}\n\n\
event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n\
event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":1}}\n\n\
event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n";

fn model(id: &str) -> ModelInfo {
    let mut info = ModelInfo::new(id, "Synthetic", "Synthetic", "custom", "byok");
    info.context_window = Some(8192);
    info.transport = "anthropic_messages".into();
    info.post_init()
}

fn provider(
    base_url: &str,
    key: &str,
    headers: &[(&str, &str)],
    id: &str,
    transport: Arc<ScriptedTransport>,
) -> AnthropicProvider {
    AnthropicProvider::new(
        base_url,
        key,
        model(id),
        Some(RetryConfig { max_retries: 0, ..RetryConfig::default() }),
        None,
        4096,
        headers.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect(),
        AnthropicEnvironment::default(),
        transport,
    )
    .expect("provider builds")
}

fn request(text: &str) -> ProviderRequest {
    ProviderRequest {
        messages: vec![json!({"role": "user", "content": text})],
        tools: None,
        stream: false,
        timeout: 30.0,
        options: Default::default(),
    }
}

#[tokio::test]
async fn optional_auth_reaches_the_transport() {
    for streaming in [false, true] {
        for (key, headers) in [
            ("", vec![]),
            ("synthetic-test-key", vec![]),
            ("", vec![("X-Api-Key", "synthetic-header-key")]),
            ("", vec![("Authorization", "Bearer synthetic-header-token")]),
        ] {
            let reply = if streaming {
                ScriptedReply::ok("text/event-stream", vec![STREAM_READY.to_vec()])
            } else {
                ScriptedReply::ok(
                    "application/json",
                    vec![json!({"id": "synthetic", "type": "message", "role": "assistant", "model": "synthetic",
                                "content": [{"type": "text", "text": "Ready."}], "stop_reason": "end_turn",
                                "usage": {"input_tokens": 1, "output_tokens": 1}})
                    .to_string()
                    .into_bytes()],
                )
            };
            let transport = Arc::new(ScriptedTransport::new(vec![reply]));
            let provider =
                provider("http://127.0.0.1:58333/v1", key, &headers, "synthetic", Arc::clone(&transport));
            let label = format!("streaming {streaming}, key {key:?}, headers {headers:?}");
            let text = if streaming {
                let mut stream = provider.generate_stream(request("Synthetic connection check."));
                let mut text = String::new();
                while let Some(chunk) = stream.next().await {
                    text.push_str(&chunk.unwrap_or_else(|error| panic!("{label}: {error:?}")).content);
                }
                text
            } else {
                provider
                    .generate(request("Synthetic connection check."))
                    .await
                    .unwrap_or_else(|error| panic!("{label}: {error:?}"))
                    .content
                    .unwrap_or_default()
            };
            assert_eq!(text, "Ready.", "{label}");
            let sent = transport.requests();
            assert_eq!(sent.len(), 1, "{label}");
            let configured = |name: &str| {
                headers.iter().find(|(header, _)| header.eq_ignore_ascii_case(name)).map(|(_, value)| *value)
            };
            let sent_header = |name: &str| {
                sent[0]
                    .headers
                    .iter()
                    .find(|(header, _)| header.eq_ignore_ascii_case(name))
                    .map(|(_, value)| value.as_str())
            };
            assert_eq!(
                sent_header("x-api-key").unwrap_or(""),
                configured("x-api-key").unwrap_or(key),
                "{label}"
            );
            assert_eq!(
                sent_header("authorization").unwrap_or(""),
                configured("authorization").unwrap_or(""),
                "{label}"
            );
        }
    }
}

#[tokio::test]
async fn read_timeout_after_streaming_is_a_provider_failure() {
    let first = b"event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n\
event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Draft work is retained.\"}}\n\n";
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into())],
        pieces: vec![
            Piece::Bytes(first.to_vec()),
            Piece::Fail(TransportError::Timeout("PRIVATE_TRANSPORT_DETAIL".into())),
        ],
    }]));
    let provider =
        provider("https://synthetic.invalid", "synthetic", &[], "synthetic/model", Arc::clone(&transport));
    let mut stream = provider.generate_stream(request("Continue"));
    let (mut text, mut failure) = (String::new(), None);
    while let Some(item) = stream.next().await {
        match item {
            Ok(chunk) => text.push_str(&chunk.content),
            Err(error) => failure = Some(error),
        }
    }
    let failure = failure.expect("the stream fails");
    assert_eq!(failure.kind.class_name(), "ProviderTimeoutError");
    assert!(failure.message.contains("timed out"), "{}", failure.message);
    assert!(!failure.message.contains("PRIVATE_TRANSPORT_DETAIL"));
    assert_eq!(text, "Draft work is retained.");
    assert_eq!(transport.requests().len(), 1);
}
