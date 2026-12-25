//! The model's words written beside its tool calls, in a past assistant message, reach every
//! connection's request once, with those calls and before them: Responses, the Anthropic API,
//! Gemini, the Claude Code rebuild (its transcript), Codex (the App Server's items), Ollama and the
//! OpenAI-compatible route. Sylvia's copy of a GM response keeps those words
//! (`docs/design/gm-response-beats.md` section 8), so the model's next request shows what it wrote.

use serde_json::json;
use sylvia_base::json::{dumps, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::chatgpt::thread;
use sylvia_provider::claude::transcript::{self, RecordIds};
use sylvia_provider::{anthropic, chat, gemini, ollama_native, responses};

const WORDS: &str = "A wolf pads out of the trees.";

fn history() -> Vec<Json> {
    vec![
        json!({"role": "system", "content": "You are the Game Master."}),
        json!({"role": "user", "content": "I look around."}),
        json!({"role": "assistant", "content": WORDS, "tool_calls": [{"id": "call-1", "type": "function",
               "function": {"name": "inspect", "arguments": "{\"target\":\"door\"}"}}]}),
        json!({"role": "tool", "tool_call_id": "call-1", "content": "{\"closed\":true}"}),
    ]
}

fn tools() -> Vec<Json> {
    vec![json!({"type": "function", "function": {"name": "inspect", "description": "Inspect",
        "parameters": {"type": "object", "properties": {"target": {"type": "string"}}, "required": ["target"]}}})]
}

/// The words appear once in `request`, before the first `call` marker, which follows them.
fn words_then_call(label: &str, request: &Json, call: &str) {
    let text = dumps(request, Dump::DEFAULT);
    assert_eq!(text.matches(WORDS).count(), 1, "{label}: the words once\n{text}");
    let words = text.find(WORDS).unwrap();
    let called = text.find(call).unwrap_or_else(|| panic!("{label}: no {call}\n{text}"));
    assert!(words < called, "{label}: the words come before the call\n{text}");
}

#[test]
fn the_openai_compatible_route_sends_the_words_with_the_calls() {
    let request = chat::format_request("model", &history(), Some(&tools()), true, &JsonMap::new());
    let assistant = &request["messages"][2];
    assert_eq!(assistant["content"], json!(WORDS));
    assert_eq!(assistant["tool_calls"][0]["id"], json!("call-1"));
}

#[test]
fn ollama_sends_the_words_with_the_calls() {
    let request = chat::format_request("model", &history(), Some(&tools()), true, &JsonMap::new());
    let native = ollama_native::native_body(&Json::Object(request), None);
    let assistant = native["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("the assistant message");
    assert_eq!(assistant["content"], json!(WORDS));
    assert_eq!(assistant["tool_calls"].as_array().map(Vec::len), Some(1));
}

#[test]
fn responses_sends_the_words_before_the_calls() {
    let request =
        responses::format_request("model", &history(), Some(&tools()), true, &JsonMap::new()).unwrap();
    words_then_call("Responses", &request["input"], "function_call");
}

#[test]
fn codex_sends_the_words_before_the_calls() {
    let request = thread::app_server_request("model", &history(), Some(&tools())).unwrap();
    let items = Json::Array(request.items);
    words_then_call("Codex", &items, "function_call");
    let words =
        items.as_array().unwrap().iter().find(|item| dumps(item, Dump::DEFAULT).contains(WORDS)).unwrap();
    assert_eq!(words["role"], json!("assistant"));
    assert_eq!(words["content"][0]["type"], json!("output_text"));
}

#[test]
fn the_anthropic_api_sends_the_words_before_the_calls_in_one_turn() {
    let request =
        anthropic::format_request("model", &history(), Some(&tools()), true, &JsonMap::new()).unwrap();
    let assistant = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|message| message["role"] == "assistant")
        .expect("the assistant turn");
    assert_eq!(assistant["content"][0], json!({"type": "text", "text": WORDS}));
    assert_eq!(assistant["content"][1]["type"], json!("tool_use"));
}

#[test]
fn gemini_sends_the_words_before_the_calls_in_one_turn() {
    let request = gemini::request_representation(&history(), Some(&tools()), &JsonMap::new()).unwrap();
    let model = request["contents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|content| content["role"] == "model")
        .expect("the model turn");
    assert_eq!(model["parts"][0]["text"], json!(WORDS));
    assert!(model["parts"][1].get("functionCall").is_some(), "{model}");
}

#[test]
fn the_claude_code_rebuild_writes_the_words_before_the_calls() {
    let workspace = std::env::temp_dir().join(format!("sylvia-words-beside-calls-{}", std::process::id()));
    let mut counter = 0u128;
    let mut uuid4 = || {
        counter += 1;
        counter.to_be_bytes()
    };
    let clock = || "2026-12-14T00:00:00.000Z".to_owned();
    let mut ids = RecordIds { uuid4: &mut uuid4, now: &clock };
    let prepared = transcript::prepare_request(
        &history(),
        Some(&tools()),
        "claude-opus-5-5",
        &workspace,
        None,
        &mut ids,
    )
    .unwrap();
    words_then_call("Claude Code", &Json::Array(prepared.records), "tool_use");
}
