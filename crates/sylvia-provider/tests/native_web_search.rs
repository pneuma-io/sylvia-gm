//! Builder research with the provider's own web search (#722, design section 3): a request
//! whose tools carry the `native_web_search` marker gets the provider's search; a request
//! without it (every GM request, every ordinary Builder request) gets none, and the marker never
//! reaches the wire.

use futures_util::StreamExt;
use serde_json::json;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_provider::anthropic::{
    server_web_search_tool, AnthropicEnvironment, AnthropicProvider, PAUSE_TURN,
};
use sylvia_provider::claude::transcript::{
    builtin_tools, prepare_request, RecordIds, TOOL_SEARCH, WEB_SEARCH,
};
use sylvia_provider::http::{ScriptedReply, ScriptedTransport};
use sylvia_provider::openai_compat::{OpenAICompatProvider, SdkEnvironment};
use sylvia_provider::provider::{wants_native_web_search, NATIVE_WEB_SEARCH};
use sylvia_provider::types::{ModelInfo, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

fn tool(name: &str, marked: bool) -> Json {
    let mut tool = json!({"type": "function", "function": {
        "name": name, "description": format!("{name} tool"),
        "parameters": {"type": "object", "properties": {"url": {"type": "string"}}, "required": ["url"]}}});
    if marked {
        tool[NATIVE_WEB_SEARCH] = Json::Bool(true);
    }
    tool
}

fn research_tools(marked: bool) -> Vec<Json> {
    vec![tool("read_file", false), tool("web_fetch", marked), tool("wiki_search", false)]
}

fn anthropic(
    provider_key: &str,
    base_url: &str,
    model_id: &str,
    transport: Arc<ScriptedTransport>,
) -> AnthropicProvider {
    let mut info = ModelInfo::new(model_id, "Model", "Anthropic", provider_key, "byok");
    info.context_window = Some(200_000);
    info.transport = "anthropic_messages".into();
    AnthropicProvider::new(
        base_url,
        "test-key-not-a-secret",
        info.post_init(),
        Some(RetryConfig { max_retries: 0, ..RetryConfig::default() }),
        None,
        4096,
        Vec::new(),
        AnthropicEnvironment::default(),
        transport,
    )
    .expect("provider builds")
}

fn messages() -> Vec<Json> {
    vec![json!({"role": "user", "content": "Research the Ash Coast."})]
}

fn sent_tools(request: &JsonMap) -> Vec<Json> {
    request.get("tools").and_then(Json::as_array).cloned().unwrap_or_default()
}

fn no_marker(tools: &[Json]) -> bool {
    tools.iter().all(|tool| tool.get(NATIVE_WEB_SEARCH).is_none())
}

#[test]
fn the_marker_is_read_from_the_tools() {
    assert!(wants_native_web_search(Some(&research_tools(true))));
    assert!(!wants_native_web_search(Some(&research_tools(false))));
    assert!(!wants_native_web_search(None));
}

#[test]
fn first_party_anthropic_adds_its_server_search_only_when_asked() {
    let transport = Arc::new(ScriptedTransport::new(Vec::new()));
    let provider =
        anthropic("anthropic", "https://api.anthropic.com", "claude-opus-5-5", Arc::clone(&transport));
    assert!(provider.native_web_search());
    let asked = provider
        .provider_request_representation(&messages(), Some(&research_tools(true)), &JsonMap::new())
        .unwrap();
    let tools = sent_tools(&asked);
    assert!(no_marker(&tools));
    // Sylvia's cache breakpoint goes on the last tool, which is now the server's.
    let mut server = tools.last().unwrap().clone();
    server.as_object_mut().unwrap().remove("cache_control");
    assert_eq!(server, json!({"type": "web_search_20260209", "name": "web_search", "max_uses": 20}));
    assert_eq!(tools.len(), 4);
    let plain = provider
        .provider_request_representation(&messages(), Some(&research_tools(false)), &JsonMap::new())
        .unwrap();
    assert!(
        sent_tools(&plain).iter().all(|tool| tool.get("type").is_none()),
        "a GM or ordinary request gets no server tool"
    );
    assert_eq!(sent_tools(&plain).len(), 3);

    // A compatible endpoint has no server search: the marker is removed, nothing is added.
    let other = anthropic("custom", "http://127.0.0.1:58333/v1", "claude-opus-5-5", transport);
    assert!(!other.native_web_search());
    let request = other
        .provider_request_representation(&messages(), Some(&research_tools(true)), &JsonMap::new())
        .unwrap();
    assert!(no_marker(&sent_tools(&request)));
    assert_eq!(sent_tools(&request).len(), 3);
}

#[test]
fn older_models_get_the_basic_search() {
    assert_eq!(server_web_search_tool("claude-sonnet-5-5")["type"], "web_search_20260209");
    assert_eq!(server_web_search_tool("claude-fable-5-2")["type"], "web_search_20260209");
    assert_eq!(server_web_search_tool("claude-opus-4-6")["type"], "web_search_20260209");
    assert_eq!(server_web_search_tool("claude-haiku-4-5")["type"], "web_search_20250305");
    assert_eq!(server_web_search_tool("claude-sonnet-4-5")["type"], "web_search_20250305");
}

fn sse(events: &[Json]) -> Vec<u8> {
    let mut body = String::new();
    for event in events {
        body.push_str(&format!("event: {}\ndata: {}\n\n", event["type"].as_str().unwrap(), event));
    }
    body.into_bytes()
}

/// The server's own search call and results are kept in the native content for the next
/// request, never surface as Sylvia tool calls, and a paused server loop finishes as
/// `pause_turn` instead of failing.
#[tokio::test]
async fn server_search_blocks_stay_native_and_a_pause_is_continued() {
    let events = [
        json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
               "content": [], "stop_reason": null, "usage": {"input_tokens": 10, "output_tokens": 1}}}),
        json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Searching. "}}),
        json!({"type": "content_block_stop", "index": 0}),
        json!({"type": "content_block_start", "index": 1, "content_block": {"type": "server_tool_use", "id": "srvtoolu_1", "name": "web_search", "input": {}}}),
        json!({"type": "content_block_delta", "index": 1, "delta": {"type": "input_json_delta", "partial_json": "{\"query\": \"ash coast wiki\"}"}}),
        json!({"type": "content_block_stop", "index": 1}),
        json!({"type": "content_block_start", "index": 2, "content_block": {"type": "web_search_tool_result", "tool_use_id": "srvtoolu_1",
               "content": [{"type": "web_search_result", "url": "https://ash.example/wiki", "title": "Ash Coast", "encrypted_content": "opaque", "page_age": null}]}}),
        json!({"type": "content_block_stop", "index": 2}),
        json!({"type": "message_delta", "delta": {"stop_reason": "pause_turn"}, "usage": {"output_tokens": 20}}),
        json!({"type": "message_stop"}),
    ];
    let transport =
        Arc::new(ScriptedTransport::new(vec![ScriptedReply::ok("text/event-stream", vec![sse(&events)])]));
    let provider =
        anthropic("anthropic", "https://api.anthropic.com", "claude-opus-5-5", Arc::clone(&transport));
    let request = ProviderRequest {
        messages: messages(),
        tools: Some(research_tools(true)),
        stream: true,
        timeout: 30.0,
        options: JsonMap::new(),
    };
    let mut stream = provider.generate_stream(request);
    let (mut text, mut calls, mut finish, mut native) = (String::new(), 0, None, None);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.expect("no error");
        text.push_str(&chunk.content);
        calls += usize::from(chunk.tool_call_delta.is_some());
        if let Some(reason) = chunk.finish_reason {
            finish = Some(format!("{reason:?}"));
        }
        if let Some(content) = chunk.anthropic_content {
            native = Some(content);
        }
    }
    assert_eq!(text, "Searching. ");
    assert_eq!(calls, 0, "the server's search is not a Sylvia tool call");
    assert!(finish.unwrap().contains(PAUSE_TURN));
    let native = native.expect("native content for the continuation");
    let kinds: Vec<&str> = native.iter().map(|block| block["type"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["text", "server_tool_use", "web_search_tool_result"]);
    assert_eq!(native[1]["input"], json!({"query": "ash coast wiki"}));
    assert_eq!(native[2]["content"][0]["encrypted_content"], "opaque");
    let sent: Json = serde_json::from_slice(&transport.requests()[0].body).unwrap();
    assert!(sent["tools"].as_array().unwrap().iter().any(|tool| tool["name"] == "web_search"));
    assert!(!String::from_utf8_lossy(&transport.requests()[0].body).contains(NATIVE_WEB_SEARCH));
}

/// Without the marker, a `pause_turn` stays the refusal it always was.
#[tokio::test]
async fn a_pause_without_server_search_is_still_refused() {
    let events = [
        json!({"type": "message_start", "message": {"id": "msg_1", "type": "message", "role": "assistant", "model": "claude-opus-5-5",
               "content": [], "stop_reason": null, "usage": {"input_tokens": 10, "output_tokens": 1}}}),
        json!({"type": "message_delta", "delta": {"stop_reason": "pause_turn"}, "usage": {"output_tokens": 1}}),
        json!({"type": "message_stop"}),
    ];
    let transport =
        Arc::new(ScriptedTransport::new(vec![ScriptedReply::ok("text/event-stream", vec![sse(&events)])]));
    let provider = anthropic("anthropic", "https://api.anthropic.com", "claude-opus-5-5", transport);
    let request = ProviderRequest {
        messages: messages(),
        tools: Some(research_tools(false)),
        stream: true,
        timeout: 30.0,
        options: JsonMap::new(),
    };
    let mut stream = provider.generate_stream(request);
    let mut failed = false;
    while let Some(chunk) = stream.next().await {
        failed |= chunk.is_err();
    }
    assert!(failed);
}

fn openai(base_url: &str, transport_name: &str) -> OpenAICompatProvider {
    let mut info = ModelInfo::new("gpt-test", "GPT test", "OpenAI", "openai", "byok");
    info.transport = transport_name.into();
    OpenAICompatProvider::new(
        base_url,
        Some("test-key-not-a-secret"),
        Some(info.post_init()),
        None,
        None,
        Vec::new(),
        SdkEnvironment::default(),
        Arc::new(ScriptedTransport::new(Vec::new())),
    )
    .expect("provider builds")
}

#[test]
fn openai_responses_adds_its_hosted_search_only_when_asked() {
    let provider = openai("https://api.openai.com/v1", "responses");
    assert!(provider.native_web_search());
    let asked = provider
        .provider_request_representation(&messages(), Some(&research_tools(true)), &JsonMap::new())
        .unwrap();
    let tools = sent_tools(&asked);
    assert!(no_marker(&tools));
    assert_eq!(tools.last().unwrap(), &json!({"type": "web_search"}));
    let plain = provider
        .provider_request_representation(&messages(), Some(&research_tools(false)), &JsonMap::new())
        .unwrap();
    assert!(!sent_tools(&plain).iter().any(|tool| tool["type"] == "web_search"));

    // Chat Completions and other Responses endpoints have no hosted search here.
    assert!(!openai("https://api.openai.com/v1", "chat_completions").native_web_search());
    let other = openai("https://llm.example.org/v1", "responses");
    assert!(!other.native_web_search());
    let request = other
        .provider_request_representation(&messages(), Some(&research_tools(true)), &JsonMap::new())
        .unwrap();
    assert!(!sent_tools(&request).iter().any(|tool| tool["type"] == "web_search"));
    assert!(no_marker(&sent_tools(&request)));
}

#[test]
fn claude_code_gets_web_search_but_never_web_fetch() {
    let mut uuid4 = || [0u8; 16];
    let clock = || "2026-12-07T00:00:00.000Z".to_owned();
    let mut prepare = |tools: &[Json]| {
        let mut ids = RecordIds { uuid4: &mut uuid4, now: &clock };
        prepare_request(
            &messages(),
            Some(tools),
            "claude-opus-5-5",
            std::path::Path::new("."),
            None,
            &mut ids,
        )
        .expect("prepares")
    };
    let research = prepare(&research_tools(true));
    assert_eq!(builtin_tools(&research.native_tools), [WEB_SEARCH]);
    let plain = prepare(&research_tools(false));
    assert!(builtin_tools(&plain.native_tools).is_empty(), "a GM or ordinary step gets no Claude Code tools");
    for builtins in [builtin_tools(&research.native_tools), builtin_tools(&plain.native_tools)] {
        assert!(!builtins.contains(&"WebFetch"));
        assert!(!builtins.contains(&TOOL_SEARCH));
    }
}
