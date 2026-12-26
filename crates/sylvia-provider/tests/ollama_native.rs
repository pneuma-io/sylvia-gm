//! Ollama's native `/api/chat` (`ollama_native`): the request Sylvia sends, the reply it reads,
//! and the parity with the OpenAI-compatible route the Ollama preset used before.

use futures_util::StreamExt;
use serde_json::{json, Value as J};
use std::sync::Arc;
use sylvia_provider::error::ErrorKind;
use sylvia_provider::factory::{ClientBuilder, DefaultProviderFactory};
use sylvia_provider::http::{HttpTransport, Piece, ScriptedReply, ScriptedTransport};
use sylvia_provider::ollama_native::{context_overflow, native_body, native_endpoint, NativeStream};
use sylvia_provider::openai_compat::SdkEnvironment;
use sylvia_provider::registry::ProviderFactory;
use sylvia_provider::types::{transport, ModelInfo, ProviderConfig, RetryConfig, TimeoutConfig};
use sylvia_provider::{Provider, ProviderRequest};

#[test]
fn the_endpoint_is_the_servers_native_chat() {
    assert_eq!(native_endpoint("http://127.0.0.1:11434/v1"), "http://127.0.0.1:11434/api/chat");
    assert_eq!(native_endpoint("http://127.0.0.1:11434/v1/"), "http://127.0.0.1:11434/api/chat");
    assert_eq!(native_endpoint("http://gpu.lan:11434"), "http://gpu.lan:11434/api/chat");
}

/// The GM's words beside its calls stay in the past assistant message (D53).
#[test]
fn words_beside_calls_are_sent_with_them() {
    let chat = json!({"model": "m", "messages": [
        {"role": "assistant", "content": "The door creaks open.",
         "tool_calls": [{"id": "call_1", "type": "function",
                         "function": {"name": "roll", "arguments": "{}"}}]},
        {"role": "tool", "tool_call_id": "call_1", "content": "{\"total\":14}"}
    ]});
    let native = native_body(&chat, None);
    assert_eq!(native["messages"][0]["content"], "The door creaks open.");
    assert_eq!(native["messages"][0]["tool_calls"][0]["function"]["name"], "roll");
}

/// A server that sends no ids has every reply's calls numbered from the start again.
#[test]
fn a_result_is_named_by_the_call_before_it() {
    let call = |name: &str| {
        json!({"role": "assistant", "content": null, "tool_calls": [
            {"id": "call_0", "type": "function", "function": {"name": name, "arguments": "{}"}}]})
    };
    let result = |text: &str| json!({"role": "tool", "tool_call_id": "call_0", "content": text});
    let chat = json!({"model": "m", "messages": [
        call("roll_attack"), result("hit for 5"), call("look"), result("a dark room")]});
    let native = native_body(&chat, None);
    assert_eq!(native["messages"][1]["tool_name"], "roll_attack");
    assert_eq!(native["messages"][3]["tool_name"], "look");
}

#[test]
fn a_chat_completions_body_becomes_a_native_body() {
    let chat = json!({
        "model": "qwen3:4b",
        "stream": true,
        "max_tokens": 4096,
        "temperature": 0.7,
        "reasoning_effort": "high",
        "stream_options": {"include_usage": true},
        "tool_choice": "required",
        "messages": [
            {"role": "system", "content": "You are the GM."},
            {"role": "user", "content": [{"type": "text", "text": "I open "}, {"type": "text", "text": "the gate."}]},
            {"role": "assistant", "content": null, "reasoning_content": "They want the gate.",
             "tool_calls": [{"id": "call_1", "type": "function",
                             "function": {"name": "roll", "arguments": "{\"dice\":\"1d20\"}"}}]},
            {"role": "tool", "tool_call_id": "call_1", "content": "{\"total\":14}"}
        ],
        "tools": [{"type": "function", "function": {"name": "roll", "parameters": {"type": "object"}}}]
    });
    let native = native_body(&chat, Some(49_152));
    assert_eq!(native["model"], "qwen3:4b");
    assert_eq!(native["stream"], true);
    assert_eq!(native["think"], true);
    assert_eq!(native["truncate"], false);
    assert_eq!(native["shift"], false);
    assert_eq!(native["options"], json!({"num_ctx": 49_152, "num_predict": 4096, "temperature": 0.7}));
    assert_eq!(native["messages"][1]["content"], "I open the gate.");
    let call = &native["messages"][2];
    assert_eq!(call["thinking"], "They want the gate.");
    assert_eq!(call["tool_calls"][0]["id"], "call_1");
    assert_eq!(call["tool_calls"][0]["function"]["arguments"], json!({"dice": "1d20"}));
    assert_eq!(native["messages"][3]["tool_call_id"], "call_1");
    assert_eq!(native["messages"][3]["tool_name"], "roll");
    assert_eq!(native["tools"][0]["function"]["name"], "roll");
    // OpenAI-only fields are not sent; thinking off is `think: false`.
    assert!(native.get("tool_choice").is_none() && native.get("stream_options").is_none());
    let off = native_body(&json!({"model": "m", "messages": [], "reasoning_effort": "none"}), None);
    assert_eq!(off["think"], false);
    assert_eq!(off["options"], json!({}));
}

fn events(bytes: &[u8]) -> Vec<J> {
    String::from_utf8_lossy(bytes)
        .split("\n\n")
        .filter_map(|event| event.strip_prefix("data: "))
        .filter(|data| *data != "[DONE]")
        .map(|data| serde_json::from_str(data).unwrap())
        .collect()
}

#[test]
fn reply_lines_become_chat_completions_chunks() {
    let lines = concat!(
        "{\"model\":\"qwen3:4b\",\"message\":{\"role\":\"assistant\",\"content\":\"\",\"thinking\":\"Hmm\"},\"done\":false}\n",
        "{\"model\":\"qwen3:4b\",\"message\":{\"role\":\"assistant\",\"content\":\"The gate\"},\"done\":false}\n",
        "{\"model\":\"qwen3:4b\",\"message\":{\"role\":\"assistant\",\"content\":\"\",\"tool_calls\":[{\"id\":\"call_imqfrqnu\",",
        "\"function\":{\"index\":0,\"name\":\"roll\",\"arguments\":{\"dice\":\"1d20\"}}}]},\"done\":false}\n",
        "{\"model\":\"qwen3:4b\",\"message\":{\"role\":\"assistant\",\"content\":\"\"},\"done\":true,\"done_reason\":\"stop\",",
        "\"prompt_eval_count\":136,\"eval_count\":643}\n"
    );
    let mut stream = NativeStream::new();
    // Split mid-line: a partial line waits for the rest.
    let (first, second) = lines.as_bytes().split_at(150);
    let mut bytes = stream.feed(first).unwrap();
    bytes.extend(stream.feed(second).unwrap());
    bytes.extend(stream.finish().unwrap());
    assert!(String::from_utf8_lossy(&bytes).ends_with("data: [DONE]\n\n"));
    let chunks = events(&bytes);
    assert_eq!(chunks[0]["choices"][0]["delta"], json!({"role": "assistant", "reasoning_content": "Hmm"}));
    assert_eq!(chunks[1]["choices"][0]["delta"], json!({"content": "The gate"}));
    let call = &chunks[2]["choices"][0]["delta"]["tool_calls"][0];
    assert_eq!(call["id"], "call_imqfrqnu");
    assert_eq!(call["index"], 0);
    assert_eq!(call["function"]["arguments"], "{\"dice\":\"1d20\"}");
    // Ollama says "stop" after a call; the chunk says what Chat Completions says.
    assert_eq!(chunks[3]["choices"][0]["finish_reason"], "tool_calls");
    assert_eq!(
        chunks[4]["usage"],
        json!({"prompt_tokens": 136, "completion_tokens": 643, "total_tokens": 779})
    );
}

#[test]
fn a_refusal_for_size_gives_the_count() {
    let body = br#"{"error":"{\"error\":{\"code\":400,\"message\":\"request (27986 tokens) exceeds the available context size (8192 tokens), try increasing it\",\"type\":\"exceed_context_size_error\",\"n_prompt_tokens\":27986,\"n_ctx\":8192}}"}"#;
    assert_eq!(context_overflow(body), Some(Some(27_986)));
    assert_eq!(context_overflow(br#"{"error":"model 'nope' not found"}"#), None);
}

fn provider_over(transport: &Arc<ScriptedTransport>, mode: &str) -> Arc<dyn Provider> {
    let shared = Arc::clone(transport);
    let client: Arc<ClientBuilder> =
        Arc::new(move |_: &TimeoutConfig| Ok(Arc::clone(&shared) as Arc<dyn HttpTransport>));
    let factory = DefaultProviderFactory::new(client, SdkEnvironment::default());
    let mut config = ProviderConfig::new("ollama", transport::CHAT_COMPLETIONS, "http://127.0.0.1:11434/v1");
    let mut model = ModelInfo::new("ollama/qwen3:4b", "qwen3:4b", "Ollama", "ollama", mode);
    model.transport = transport::CHAT_COMPLETIONS.into();
    model.context_window = Some(262_144);
    config.models = vec![model.post_init()];
    config.retry_config = Some(RetryConfig { max_retries: 0, ..RetryConfig::default() });
    factory.create(config).unwrap()
}

fn request(content: &str) -> ProviderRequest {
    ProviderRequest {
        messages: vec![json!({"role": "user", "content": content})],
        tools: Some(vec![
            json!({"type": "function", "function": {"name": "roll", "parameters": {"type": "object"}}}),
        ]),
        stream: true,
        timeout: 30.0,
        options: Default::default(),
    }
}

fn ndjson(lines: &[J]) -> Vec<Piece> {
    lines.iter().map(|line| Piece::Bytes(format!("{line}\n").into_bytes())).collect()
}

/// The window Sylvia chose goes with every request as `num_ctx`, the reply's call and usage
/// reach the stream as on Chat Completions, and the estimate learns from the usage.
#[tokio::test]
async fn a_native_stream_carries_the_window_and_reads_the_reply() {
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "application/x-ndjson".into())],
        pieces: ndjson(&[
            json!({"model": "qwen3:4b", "message": {"role": "assistant", "content": "",
                   "tool_calls": [{"id": "call_a", "function": {"index": 0, "name": "roll", "arguments": {"dice": "1d20"}}}]},
                   "done": false}),
            json!({"model": "qwen3:4b", "message": {"role": "assistant", "content": ""}, "done": true,
                   "done_reason": "stop", "prompt_eval_count": 900, "eval_count": 12}),
        ]),
    }]));
    let provider = provider_over(&transport, "ollama");
    let live = provider.model_info().unwrap().live.clone().expect("the native route shares its figures");
    live.update(|figures| {
        figures.requested_context_window = Some(49_152);
        figures.context_window = Some(49_152);
        figures.requested_context_source = "sylvia_sized".into();
    });
    let mut stream = provider.generate_stream(request("Roll for me."));
    let mut arguments = String::new();
    let mut finish = None;
    while let Some(item) = stream.next().await {
        let chunk = item.unwrap();
        if let Some(delta) = &chunk.tool_call_delta {
            let fragment = sylvia_provider::tool_delta::parse_tool_call_delta(delta);
            arguments.push_str(&fragment.arguments);
        }
        if chunk.finish_reason.is_some() {
            finish = chunk.finish_reason.clone();
        }
    }
    drop(stream);
    assert_eq!(arguments, "{\"dice\":\"1d20\"}");
    assert_eq!(finish.and_then(|reason| reason.as_text().map(str::to_owned)).as_deref(), Some("tool_calls"));
    let sent = transport.requests();
    assert_eq!(sent[0].url, "http://127.0.0.1:11434/api/chat");
    let body: J = serde_json::from_slice(&sent[0].body).unwrap();
    assert_eq!(body["options"]["num_ctx"], 49_152);
    assert_eq!(body["truncate"], false);
    provider.close().await;
}

/// A prompt too large for the window is a context overflow, so compaction makes room, and the
/// estimate learns the size the server counted.
#[tokio::test]
async fn a_prompt_too_large_is_a_context_overflow() {
    let refusal = br#"{"error":"{\"error\":{\"code\":400,\"message\":\"request (20000 tokens) exceeds the available context size (8192 tokens), try increasing it\",\"type\":\"exceed_context_size_error\",\"n_prompt_tokens\":20000,\"n_ctx\":8192}}"}"#;
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 400,
        headers: vec![("content-type".into(), "application/json".into())],
        pieces: vec![Piece::Bytes(refusal.to_vec())],
    }]));
    let provider = provider_over(&transport, "ollama");
    let text = "w".repeat(60_000);
    let mut stream = provider.generate_stream(request(&text));
    let error = loop {
        match stream.next().await {
            Some(Err(error)) => break error,
            Some(Ok(_)) => continue,
            None => panic!("the refusal did not fail the stream"),
        }
    };
    drop(stream);
    assert!(error.is(ErrorKind::TokenLimit), "{error:?}");
    // 60 KB counted as 20,000 tokens: about 3 bytes per token, so the next estimate of the same
    // request is at least 20,000.
    let estimator = sylvia_provider::token_estimate::token_estimator(provider.as_ref());
    let model = provider.model_info().unwrap().clone();
    let sent: J = serde_json::from_slice(&transport.requests()[0].body).unwrap();
    assert_eq!(sent["truncate"], false);
    let chat = json!({"messages": [{"role": "user", "content": text}]});
    assert!(estimator.estimate(&chat, Some(&model)) >= 20_000);
    provider.close().await;
}

/// Only the Ollama preset speaks the native API: LM Studio and a custom service keep Chat
/// Completions, and so does an Ollama model set to another transport.
#[test]
fn only_the_ollama_preset_speaks_native() {
    use sylvia_provider::ollama_native::speaks_native;
    let model = |key: &str, mode: &str, wire: &str| {
        let mut model = ModelInfo::new(format!("{key}/m"), "m", key, key, mode);
        model.transport = wire.into();
        model
    };
    assert!(speaks_native(&model("ollama", "local", transport::CHAT_COMPLETIONS)));
    assert!(!speaks_native(&model("lm_studio", "local", transport::CHAT_COMPLETIONS)));
    assert!(!speaks_native(&model("custom", "custom", transport::CHAT_COMPLETIONS)));
    assert!(!speaks_native(&model("ollama", "local", transport::RESPONSES)));
}

#[test]
fn the_window_is_sized_from_the_opening() {
    use sylvia_provider::ollama_native::{halved_window, size_window, window_need};
    // qwen3:4b's SRD Lite loader opening: 23,934 tokens, a 4,096-token reply allowance.
    let need = window_need(23_934, 4_096);
    assert_eq!(need, 31_145);
    // 1.5 × 31,145 = 46,717, in whole 8,192s: 49,152.
    assert_eq!(size_window(need, Some(262_144)), 49_152);
    // A small opening still gets the 32,768 floor; a model's maximum caps it.
    assert_eq!(size_window(window_need(7_636, 4_096), Some(262_144)), 32_768);
    assert_eq!(size_window(need, Some(40_960)), 40_960);
    // A window that fails to load is halved, never below what the session needs.
    assert_eq!(halved_window(98_304, need), Some(49_152));
    assert_eq!(halved_window(49_152, need), Some(31_145));
    assert_eq!(halved_window(need, need), None);
}

fn load_failure() -> ScriptedReply {
    ScriptedReply::Respond {
        status: 500,
        headers: vec![("content-type".into(), "application/json".into())],
        pieces: vec![Piece::Bytes(
            br#"{"error":"model requires more system memory (9.1 GiB) than is available (7.6 GiB)"}"#
                .to_vec(),
        )],
    }
}

/// A window the model would not load at is halved, never below what the session needs, and the
/// request is sent again; the reason is kept for the session to record.
#[tokio::test]
async fn a_window_that_will_not_load_is_halved() {
    let answer = ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "application/x-ndjson".into())],
        pieces: ndjson(&[json!({"model": "qwen3:4b", "message": {"role": "assistant", "content": "Done."},
                                "done": true, "done_reason": "stop", "prompt_eval_count": 50, "eval_count": 2})]),
    };
    let transport = Arc::new(ScriptedTransport::new(vec![load_failure(), answer]));
    let provider = provider_over(&transport, "local");
    let live = provider.model_info().unwrap().live.clone().unwrap();
    live.update(|figures| {
        figures.requested_context_window = Some(98_304);
        figures.context_window = Some(98_304);
        figures.requested_context_floor = Some(31_145);
        figures.requested_context_source = "sylvia_sized".into();
    });
    let mut stream = provider.generate_stream(request("Go on."));
    while let Some(item) = stream.next().await {
        item.unwrap();
    }
    drop(stream);
    let windows: Vec<J> = transport
        .requests()
        .iter()
        .map(|sent| serde_json::from_slice::<J>(&sent.body).unwrap()["options"]["num_ctx"].clone())
        .collect();
    assert_eq!(windows, vec![json!(98_304), json!(49_152)]);
    let figures = live.get();
    assert_eq!(figures.requested_context_window, Some(49_152));
    assert_eq!(figures.requested_context_source, "reduced_after_load_failure");
    // Growth must stay below the size that failed.
    assert_eq!(figures.requested_context_failed_at, Some(98_304));
    provider.close().await;

    // At the least window the session needs, nothing smaller can help: a refusal with numbers.
    let transport = Arc::new(ScriptedTransport::new(vec![load_failure()]));
    let provider = provider_over(&transport, "local");
    provider.model_info().unwrap().live.clone().unwrap().update(|figures| {
        figures.requested_context_window = Some(32_768);
        figures.context_window = Some(32_768);
        figures.requested_context_floor = Some(32_768);
    });
    let mut stream = provider.generate_stream(request("Go on."));
    let error = loop {
        match stream.next().await {
            Some(Err(error)) => break error,
            Some(Ok(_)) => continue,
            None => panic!("the load failure did not fail the stream"),
        }
    };
    drop(stream);
    assert!(error.is(ErrorKind::ModelCapacity), "{error:?}");
    assert!(error.message.contains("32,768-token context window"), "{}", error.message);
    assert!(error.message.contains("ollama ps"), "{}", error.message);
    assert_eq!(transport.requests().len(), 1);
    provider.close().await;
}

/// One answered native stream: the content it carried, or its error.
async fn native_outcome(
    prompt_eval_count: i64,
    content: &str,
    request_text: &str,
) -> (Arc<dyn Provider>, Result<String, sylvia_provider::error::ProviderError>) {
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "application/x-ndjson".into())],
        pieces: ndjson(&[
            json!({"model": "qwen3:4b", "message": {"role": "assistant", "content": content}, "done": false}),
            json!({"model": "qwen3:4b", "message": {"role": "assistant", "content": ""}, "done": true,
                   "done_reason": "stop", "prompt_eval_count": prompt_eval_count, "eval_count": 5}),
        ]),
    }]));
    let provider = provider_over(&transport, "local");
    // The fit check registers the shared estimate before any request, as here.
    let _ = sylvia_provider::token_estimate::token_estimator(provider.as_ref());
    provider.model_info().unwrap().live.clone().unwrap().update(|figures| {
        figures.requested_context_window = Some(8_192);
        figures.context_window = Some(8_192);
    });
    let mut stream = provider.generate_stream(request(request_text));
    let mut text = String::new();
    let mut outcome = Ok(());
    while let Some(item) = stream.next().await {
        match item {
            Ok(chunk) => text.push_str(&chunk.content),
            Err(error) => outcome = Err(error),
        }
    }
    drop(stream);
    (provider, outcome.map(|()| text))
}

/// Parity with the OpenAI-compatible route: the filled-context check reads Ollama's
/// `prompt_eval_count` (a prompt as large as the window, or far smaller than its text), the
/// estimate learns from it, and a call written as text reaches the round as text, for the
/// round's text-call reading.
#[tokio::test]
async fn the_native_route_keeps_the_fit_checks_and_text_calls() {
    let filled = native_outcome(8_192, "The gate opens.", "I open the gate.").await.1.unwrap_err();
    assert!(filled.is(ErrorKind::TokenLimit), "{filled:?}");
    assert!(filled.message.starts_with(sylvia_provider::reply::FILLED_CONTEXT), "{}", filled.message);
    let cut = native_outcome(400, "The gate opens.", &"w".repeat(40_000)).await.1.unwrap_err();
    assert!(cut.is(ErrorKind::TokenLimit), "{cut:?}");

    // A plausible count teaches the estimate: 20 KB counted as 5,000 tokens.
    let text = "w ".repeat(10_000);
    let (provider, answered) = native_outcome(5_000, "The gate opens.", &text).await;
    assert_eq!(answered.unwrap(), "The gate opens.");
    let model = provider.model_info().unwrap().clone();
    let estimate = sylvia_provider::token_estimate::token_estimator(provider.as_ref())
        .estimate(&json!({"messages": [{"role": "user", "content": text}]}), Some(&model));
    // About 4 bytes per token, less a quarter: near 6,250 for 20 KB, not the 6,700 of 3 bytes
    // per token before any report.
    assert!((6_000..6_600).contains(&estimate), "{estimate}");

    let call = "{\"name\": \"roll\", \"arguments\": {\"dice\": \"1d20\"}}";
    assert_eq!(native_outcome(900, call, "Roll.").await.1.unwrap(), call);
}

#[test]
fn growth_is_stepped_and_stays_below_a_failed_load() {
    use sylvia_provider::ollama_native::grown_window;
    assert_eq!(grown_window(31_166, Some(262_144), None), Some(65_536));
    assert_eq!(grown_window(31_166, Some(262_144), Some(49_152)), Some(40_960));
    assert_eq!(grown_window(40_960, Some(262_144), Some(49_152)), None);
    assert_eq!(grown_window(200_000, Some(262_144), None), Some(262_144));
    assert_eq!(grown_window(262_144, Some(262_144), None), None);
}

/// The player is told what happened: a load refusal keeps its numbers, and a timeout says it
/// timed out and that Retry is safe.
#[tokio::test]
async fn refusals_and_timeouts_say_what_happened() {
    use sylvia_provider::reply::provider_error_reply;
    let transport = Arc::new(ScriptedTransport::new(vec![load_failure()]));
    let provider = provider_over(&transport, "local");
    provider.model_info().unwrap().live.clone().unwrap().update(|figures| {
        figures.requested_context_window = Some(32_768);
        figures.requested_context_floor = Some(32_768);
    });
    let mut stream = provider.generate_stream(request("Go on."));
    let error = loop {
        if let Some(Err(error)) = stream.next().await {
            break error;
        }
    };
    drop(stream);
    let reply = provider_error_reply(&error, None);
    assert!(reply.message.contains("32,768-token context window"), "{}", reply.message);
    let timeout = sylvia_provider::error::ProviderError::new(ErrorKind::Timeout, "read timed out");
    assert!(provider_error_reply(&timeout, None)
        .message
        .contains("timed out while responding. Saved work is kept, so Retry is safe."));
    // A local model server may stay silent while it reads the prompt or holds back a tool call,
    // at any address; a custom connection keeps the hosted bound even at localhost (it may be a
    // local proxy to a hosted service).
    use sylvia_provider::types::{TimeoutConfig, LOCAL_SILENCE_SECONDS, SILENCE_SECONDS};
    let model = |key: &str, mode: &str| ModelInfo::new(format!("{key}/m"), "m", key, key, mode);
    for (key, mode) in [
        ("ollama", "local"),
        ("lm_studio", "local"),
        ("llama_cpp", "local"),
        ("vllm", "local"),
        ("localai", "local"),
    ] {
        assert_eq!(TimeoutConfig::for_model(&model(key, mode)).read, LOCAL_SILENCE_SECONDS, "{key}");
    }
    assert_eq!(TimeoutConfig::for_model(&model("custom", "custom")).read, SILENCE_SECONDS);
    assert_eq!(TimeoutConfig::for_model(&model("openai", "byok")).read, SILENCE_SECONDS);
    provider.close().await;
}
