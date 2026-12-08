//! Python test audit (lane 4): `test_provider_transport_matrix.py`, ported with its own inputs
//! and assertions. Every HTTP preset (each one whose default transport is not a managed runtime)
//! goes through the product's factory and the context-fitting wrapper, over a scripted transport
//! in place of the network: the request reaches its protocol's path with the automatic output
//! allowance (4096) and the preset's credential header; a streamed tool call parses to one
//! fragment set and finish reason; the continuation carrying the tool result is sent and its
//! text read back. The per-protocol request bodies and chunks are compared with Python's in
//! `chat_vectors`, `responses_vectors` and `anthropic_vectors`.

use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::Arc;
use sylvia_provider::config::presets::presets;
use sylvia_provider::context_fit::ContextFittingProvider;
use sylvia_provider::factory::{ClientBuilder, DefaultProviderFactory};
use sylvia_provider::http::{HttpTransport, ScriptedReply, ScriptedTransport};
use sylvia_provider::openai_compat::SdkEnvironment;
use sylvia_provider::registry::ProviderFactory;
use sylvia_provider::tool_delta::parse_tool_call_delta;
use sylvia_provider::types::{ModelInfo, ProviderConfig, RetryConfig, TimeoutConfig};
use sylvia_provider::{Provider, ProviderRequest};

/// The test's `event_stream(protocol, tools=...)`, byte for byte (`json.dumps` spacing).
/// Ollama's native `/api/chat` reply, which the Ollama preset reads (D33).
fn native_stream(tools: bool) -> String {
    let message = if tools {
        json!({"role": "assistant", "content": "",
               "tool_calls": [{"id": "call-1", "function": {"index": 0, "name": "inspect", "arguments": {"target": "door"}}}]})
    } else {
        json!({"role": "assistant", "content": "ready"})
    };
    let lines = [
        json!({"model": "future", "message": message, "done": false}),
        json!({"model": "future", "message": {"role": "assistant", "content": ""}, "done": true,
               "done_reason": "stop", "prompt_eval_count": 1, "eval_count": 2}),
    ];
    lines
        .iter()
        .map(|line| {
            format!(
                "{line}
"
            )
        })
        .collect()
}

fn event_stream(protocol: &str, tools: bool) -> String {
    let dumps = |value: &Value| sylvia_base::json::dumps(value, sylvia_base::json::Dump::DEFAULT);
    let events: Vec<Value> = match protocol {
        "anthropic_messages" => {
            let block = if tools {
                json!({"type": "tool_use", "id": "call-1", "name": "inspect", "input": {}})
            } else {
                json!({"type": "text", "text": ""})
            };
            let delta = if tools {
                json!({"type": "input_json_delta", "partial_json": "{\"target\":\"door\"}"})
            } else {
                json!({"type": "text_delta", "text": "ready"})
            };
            vec![
                json!({"type": "message_start", "message": {"id": "m", "type": "message", "role": "assistant",
                       "model": "future", "content": [], "usage": {"input_tokens": 1, "output_tokens": 0}}}),
                json!({"type": "content_block_start", "index": 0, "content_block": block}),
                json!({"type": "content_block_delta", "index": 0, "delta": delta}),
                json!({"type": "content_block_stop", "index": 0}),
                json!({"type": "message_delta", "delta": {"stop_reason": if tools { "tool_use" } else { "end_turn" }},
                       "usage": {"output_tokens": 2}}),
                json!({"type": "message_stop"}),
            ]
        }
        "responses" => {
            let item = if tools {
                json!({"type": "function_call", "id": "fc-1", "call_id": "call-1", "name": "inspect",
                       "arguments": "{\"target\":\"door\"}"})
            } else {
                json!({"type": "message", "id": "msg-1", "role": "assistant",
                       "content": [{"type": "output_text", "text": "ready"}]})
            };
            let mut events = vec![
                json!({"type": "response.created", "response": {"id": "r", "status": "in_progress", "output": []}}),
                json!({"type": "response.output_item.added", "output_index": 0, "item": item}),
            ];
            if !tools {
                events.push(
                    json!({"type": "response.output_text.delta", "item_id": "msg-1", "output_index": 0,
                                   "content_index": 0, "delta": "ready"}),
                );
            }
            events.push(json!({"type": "response.output_item.done", "output_index": 0, "item": item}));
            events.push(json!({"type": "response.completed", "response": {"id": "r", "status": "completed",
                               "output": [item], "usage": {"input_tokens": 1, "output_tokens": 2, "total_tokens": 3}}}));
            events
        }
        _ => {
            let delta = if tools {
                json!({"tool_calls": [{"index": 0, "id": "call-1", "type": "function",
                                       "function": {"name": "inspect", "arguments": "{\"target\":\"door\"}"}}]})
            } else {
                json!({"content": "ready"})
            };
            vec![json!({"id": "r", "model": "future", "object": "chat.completion.chunk", "created": 1,
                        "choices": [{"index": 0, "delta": delta,
                                     "finish_reason": if tools { "tool_calls" } else { "stop" }}]})]
        }
    };
    let mut text: String = events
        .iter()
        .map(|event| {
            let name = if protocol == "anthropic_messages" {
                format!("event: {}\n", event["type"].as_str().unwrap())
            } else {
                String::new()
            };
            format!("{name}data: {}\n\n", dumps(event))
        })
        .collect();
    if protocol == "chat_completions" {
        text.push_str("data: [DONE]\n\n");
    }
    text
}

fn request(messages: Vec<Value>) -> ProviderRequest {
    let tools = vec![json!({"type": "function", "function": {"name": "inspect", "description": "Inspect",
        "parameters": {"type": "object", "properties": {"target": {"type": "string"}}, "required": ["target"]}}})];
    ProviderRequest {
        messages,
        tools: Some(tools),
        stream: true,
        timeout: 120.0,
        options: Default::default(),
    }
}

#[tokio::test]
async fn every_http_preset_automatic_allowance_stream_tool_result_and_continuation() {
    let http_presets: Vec<_> = presets()
        .iter()
        .filter(|preset| !["codex_app_server", "claude_code"].contains(&preset.default_transport))
        .collect();
    assert!(!http_presets.is_empty());
    for preset in http_presets {
        let protocol = preset.default_transport;
        // The Ollama preset speaks Ollama's native chat (D33).
        let native = preset.id == "ollama";
        let reply = |tools: bool| {
            if native {
                ScriptedReply::ok("application/x-ndjson", vec![native_stream(tools).into_bytes()])
            } else {
                ScriptedReply::ok("text/event-stream", vec![event_stream(protocol, tools).into_bytes()])
            }
        };
        let transport = Arc::new(ScriptedTransport::new(vec![reply(true), reply(false)]));
        let shared = Arc::clone(&transport);
        let client: Arc<ClientBuilder> =
            Arc::new(move |_: &TimeoutConfig| Ok(Arc::clone(&shared) as Arc<dyn HttpTransport>));
        let factory = DefaultProviderFactory::new(client, SdkEnvironment::default());
        let mut model =
            ModelInfo::new(format!("{}/future", preset.id), "Future", preset.name, preset.id, preset.mode);
        model.provider_model_id = "future".into();
        model.transport = protocol.into();
        model.context_window = None;
        model.max_output_tokens = None;
        let base_url = if preset.base_url.is_empty() { "https://fixture.test/v1" } else { preset.base_url };
        let mut config = ProviderConfig::new(preset.id, protocol, base_url);
        config.models = vec![model.post_init()];
        config.api_key = if preset.credential_required { "synthetic-key".into() } else { String::new() };
        config.retry_config = Some(RetryConfig { max_retries: 0, ..RetryConfig::default() });
        let raw = factory.create(config).unwrap_or_else(|error| panic!("{}: {error:?}", preset.id));
        let provider = ContextFittingProvider::new(raw);
        let label = preset.id;

        let messages = vec![json!({"role": "user", "content": "Inspect the door."})];
        let chunks: Vec<_> = provider.generate_stream(request(messages.clone())).collect().await;
        let chunks: Vec<_> = chunks
            .into_iter()
            .map(|chunk| chunk.unwrap_or_else(|error| panic!("{label}: {error:?}")))
            .collect();
        let fragments: Vec<_> = chunks
            .iter()
            .filter_map(|chunk| chunk.tool_call_delta.as_ref())
            .map(parse_tool_call_delta)
            .collect();
        let call_id =
            fragments.iter().map(|f| f.call_id.clone()).find(|id| !id.is_empty()).unwrap_or_default();
        let name = fragments.iter().map(|f| f.name.clone()).find(|name| !name.is_empty()).unwrap_or_default();
        let arguments: String = fragments.iter().map(|f| f.arguments.as_str()).collect();
        assert_eq!(
            (call_id.as_str(), name.as_str(), arguments.as_str()),
            ("call-1", "inspect", "{\"target\":\"door\"}"),
            "{label}"
        );
        let finishes: Vec<_> = chunks
            .iter()
            .filter_map(|chunk| chunk.finish_reason.as_ref().map(|value| value.to_json()))
            .collect();
        let expected = match protocol {
            "responses" => "stop",
            "anthropic_messages" => "tool_use",
            _ => "tool_calls",
        };
        assert_eq!(finishes, vec![json!(expected)], "{label}");

        let mut continuation = messages;
        continuation.push(json!({"role": "assistant", "content": null, "tool_calls": [
            {"id": "call-1", "type": "function", "function": {"name": "inspect", "arguments": arguments}}]}));
        continuation.push(json!({"role": "tool", "tool_call_id": "call-1", "content": "{\"closed\":true}"}));
        let chunks: Vec<_> = provider.generate_stream(request(continuation)).collect().await;
        let text: String = chunks
            .into_iter()
            .map(|chunk| chunk.unwrap_or_else(|error| panic!("{label}: {error:?}")).content)
            .collect();
        assert_eq!(text, "ready", "{label}");

        let sent = transport.requests();
        assert_eq!(sent.len(), 2, "{label}");
        let path = match protocol {
            _ if native => "/api/chat",
            "chat_completions" => "/chat/completions",
            "responses" => "/responses",
            _ => "/messages",
        };
        for (position, request) in sent.iter().enumerate() {
            let url_path = request.url.split('?').next().unwrap();
            assert!(url_path.ends_with(path), "{label}: {}", request.url);
            let payload: Value = serde_json::from_slice(&request.body).unwrap();
            let key = if protocol == "responses" { "max_output_tokens" } else { "max_tokens" };
            let allowance = if native { &payload["options"]["num_predict"] } else { &payload[key] };
            assert_eq!(allowance, &json!(4096), "{label}");
            if preset.credential_required {
                let (header, value) = if protocol == "anthropic_messages" {
                    ("x-api-key", "synthetic-key")
                } else {
                    ("authorization", "Bearer synthetic-key")
                };
                let sent_value = request
                    .headers
                    .iter()
                    .find(|(name, _)| name.eq_ignore_ascii_case(header))
                    .map(|(_, v)| v.as_str());
                assert_eq!(sent_value, Some(value), "{label}");
            }
            if position == 1 {
                let body = payload.to_string();
                assert!(body.contains("call-1") && body.contains("closed"), "{label}");
            }
        }
    }
}
