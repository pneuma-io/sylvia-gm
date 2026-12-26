//! `ClaudeProvider` taking every Sylvia call of one Claude reply: Claude Code sends the reply's
//! first call over MCP and would send each later one only once the one before it is answered,
//! so Sylvia takes the later calls that pass the dispatched call's check, in the reply's order.
//!
//! This test runs without libtest's harness because it is also the stand-in Claude Code: copied
//! into each case's runtime home as `claude`, it plays the home's `standin.json`, one list of
//! items per launch, and keeps a copy of each launch's `--resume` transcript.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use sylvia_base::json::{self, Dump};
use sylvia_provider::claude::process;
use sylvia_provider::claude::ClaudeProvider;
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo};
use sylvia_provider::{Provider, ProviderRequest};

const MODEL: &str = "claude-opus-5-5";

// ── The stand-in Claude Code ─────────────────────────────────────────────────────────────

/// Plays this launch's items: `await` reads Sylvia's lines up to a count, `emit` writes an
/// event. After its items it reads until Sylvia closes it.
fn stand_in(arguments: &[String]) -> i32 {
    let home = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let script: Value = serde_json::from_slice(&std::fs::read(home.join("standin.json")).unwrap()).unwrap();
    let counter = home.join("standin-count");
    let launch: usize =
        std::fs::read_to_string(&counter).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
    std::fs::write(&counter, (launch + 1).to_string()).unwrap();
    if let Some(position) = arguments.iter().position(|argument| argument == "--resume") {
        std::fs::copy(&arguments[position + 1], home.join(format!("resume-{launch}.jsonl"))).unwrap();
    }
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    let mut received = 0u64;
    let mut read_line = |received: &mut u64| -> bool {
        let mut line = String::new();
        if lines.read_line(&mut line).unwrap_or(0) == 0 {
            return false;
        }
        *received += 1;
        true
    };
    let launches = script["launches"].as_array().unwrap();
    let items = launches.get(launch).or(launches.last()).and_then(Value::as_array).unwrap();
    let stdout = std::io::stdout();
    for item in items {
        if let Some(count) = item.get("await").and_then(Value::as_u64) {
            while received < count {
                if !read_line(&mut received) {
                    break;
                }
            }
        } else if let Some(event) = item.get("emit") {
            let mut out = stdout.lock();
            out.write_all(format!("{}\n", json::dumps(event, Dump::DEFAULT)).as_bytes()).unwrap();
            out.flush().unwrap();
        }
    }
    while read_line(&mut received) {}
    0
}

// ── Scripts ──────────────────────────────────────────────────────────────────────────────

fn emit(event: Value) -> Value {
    json!({ "emit": event })
}

fn stream(event: Value) -> Value {
    emit(json!({"type": "stream_event", "event": event}))
}

fn mcp(request_id: &str, message: Value) -> Value {
    emit(json!({
        "type": "control_request", "request_id": request_id,
        "request": {"subtype": "mcp_message", "server_name": "sylvia", "message": message},
    }))
}

/// The MCP handshake with Sylvia's tools, then `init` naming them.
fn start(tools: &[&str]) -> Vec<Value> {
    let named: Vec<String> = tools.iter().map(|tool| format!("mcp__sylvia__{tool}")).collect();
    vec![
        json!({"await": 2}),
        mcp("r1", json!({"jsonrpc": "2.0", "id": 1, "method": "initialize"})),
        json!({"await": 3}),
        mcp("r2", json!({"jsonrpc": "2.0", "method": "notifications/initialized"})),
        json!({"await": 4}),
        mcp("r3", json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"})),
        json!({"await": 5}),
        emit(json!({"type": "system", "subtype": "init", "model": MODEL, "tools": named})),
    ]
}

/// A reply of `words` then one `tool_use` block per `(id, name, input)`, as Claude Code streams it,
/// then Claude Code's MCP `tools/call` for the first.
fn reply(words: &str, calls: &[(&str, &str, Value)]) -> Vec<Value> {
    let mut items = vec![
        stream(
            json!({"type": "message_start", "message": {"id": "msg_r", "model": MODEL, "usage": {"input_tokens": 12}}}),
        ),
        stream(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": words}}),
        ),
        stream(json!({"type": "content_block_stop", "index": 0})),
    ];
    for (offset, (id, name, input)) in calls.iter().enumerate() {
        let index = offset + 1;
        items.push(stream(json!({
            "type": "content_block_start", "index": index,
            "content_block": {"type": "tool_use", "id": id, "name": name, "input": {}},
        })));
        items.push(stream(json!({
            "type": "content_block_delta", "index": index,
            "delta": {"type": "input_json_delta", "partial_json": input.to_string()},
        })));
        items.push(stream(json!({"type": "content_block_stop", "index": index})));
    }
    items.push(stream(
        json!({"type": "message_delta", "delta": {"stop_reason": "tool_use"}, "usage": {"output_tokens": 9}}),
    ));
    items.push(stream(json!({"type": "message_stop"})));
    let (_, first, input) = &calls[0];
    let name = first.strip_prefix("mcp__sylvia__").unwrap();
    items.push(mcp(
        "r9",
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": name, "arguments": input}}),
    ));
    items
}

/// A launch that answers with text and ends its turn.
fn answers(text: &str) -> Vec<Value> {
    let mut items = start(&["roll", "look", "narrate"]);
    items.extend([
        stream(
            json!({"type": "message_start", "message": {"id": "msg_t", "model": MODEL, "usage": {"input_tokens": 12}}}),
        ),
        stream(json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}})),
        stream(json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}})),
        stream(json!({"type": "content_block_stop", "index": 0})),
        stream(
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 4}}),
        ),
        stream(json!({"type": "message_stop"})),
        emit(
            json!({"type": "result", "subtype": "success", "is_error": false, "usage": {"input_tokens": 12, "output_tokens": 4}}),
        ),
    ]);
    items
}

// ── The provider runs ────────────────────────────────────────────────────────────────────

/// A runtime home whose Claude Code is this binary, playing `launches`.
struct Home {
    root: PathBuf,
    home: PathBuf,
}

impl Home {
    fn new(name: &str, launches: Vec<Vec<Value>>) -> Self {
        let root = std::env::temp_dir().join(format!("sylvia-claude-calls-{}-{name}", std::process::id()));
        if root.exists() {
            std::fs::remove_dir_all(&root)
                .unwrap_or_else(|error| panic!("cannot clear {}: {error}", root.display()));
        }
        std::fs::create_dir_all(&root).unwrap();
        let root = resolve_path(&root);
        let home = root.join("claude-runtime");
        let install = home.join("install").join("2.1.322");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), install.join(process::executable_name())).unwrap();
        std::fs::write(home.join("standin.json"), json!({ "launches": launches }).to_string()).unwrap();
        Self { root, home }
    }

    /// The `--resume` transcript launch `launch` was given, one record per line.
    fn resumed(&self, launch: usize) -> Vec<Value> {
        let text = std::fs::read_to_string(self.home.join(format!("resume-{launch}.jsonl"))).unwrap();
        text.lines()
            .filter(|line| !line.trim().is_empty())
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn model() -> ModelInfo {
    let mut model =
        ModelInfo::new(format!("claude_runtime/{MODEL}"), "Opus", "Claude", "claude_runtime", "subscription");
    model.transport = transport::CLAUDE_CODE.into();
    model.max_output_tokens = None;
    model
}

fn tools() -> Vec<Value> {
    ["roll", "look", "narrate"]
        .iter()
        .map(|name| {
            json!({"type": "function", "function": {
                "name": name, "description": format!("{name}."),
                "parameters": {"type": "object", "properties": {"n": {"type": "integer"}}},
            }})
        })
        .collect()
}

fn request(messages: Vec<Value>) -> ProviderRequest {
    ProviderRequest {
        messages,
        tools: Some(tools()),
        stream: true,
        timeout: 20.0,
        options: Default::default(),
    }
}

fn opening() -> Vec<Value> {
    vec![
        json!({"role": "system", "content": "You are the GM."}),
        json!({"role": "user", "content": "I open the door."}),
    ]
}

/// What one request returned: the calls, in order, as `[id, name, arguments]`, the reply's
/// native blocks, the finish reason and any error.
#[derive(Debug, Default)]
struct Reply {
    calls: Vec<(String, String, String)>,
    native: Vec<Value>,
    finish: Option<String>,
    text: String,
    error: Option<String>,
}

async fn send(provider: &ClaudeProvider, request: ProviderRequest) -> Reply {
    let mut reply = Reply::default();
    let mut stream = provider.generate_stream(request);
    while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
        match item {
            Ok(chunk) => {
                reply.text.push_str(&chunk.content);
                if let Some(delta) = &chunk.tool_call_delta {
                    let delta = serde_json::to_value(delta).unwrap();
                    let function = &delta["function"];
                    assert_eq!(delta["index"], reply.calls.len(), "calls arrive in order");
                    reply.calls.push((
                        delta["id"].as_str().unwrap().to_owned(),
                        function["name"].as_str().unwrap().to_owned(),
                        function["arguments"].as_str().unwrap().to_owned(),
                    ));
                }
                if let Some(blocks) = &chunk.anthropic_content {
                    reply.native = blocks.iter().map(|block| serde_json::to_value(block).unwrap()).collect();
                }
                if let Some(finish) = chunk.finish_reason.as_ref().and_then(|reason| reason.as_text()) {
                    if !finish.is_empty() {
                        reply.finish = Some(finish.to_owned());
                    }
                }
            }
            Err(failure) => reply.error = Some(failure.message.clone()),
        }
    }
    reply
}

fn call(id: &str, name: &str, arguments: &str) -> (String, String, String) {
    (id.to_owned(), name.to_owned(), arguments.to_owned())
}

/// The ids and names of a reply's native `tool_use` blocks.
fn native_calls(native: &[Value]) -> Vec<(String, String)> {
    native
        .iter()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| (block["id"].as_str().unwrap().to_owned(), block["name"].as_str().unwrap().to_owned()))
        .collect()
}

// ── Cases ────────────────────────────────────────────────────────────────────────────────

/// A reply that narrates, rolls and looks in one go hands Sylvia all three calls in the reply's
/// order; the next request gives a fresh Claude Code the three calls and their three results.
async fn every_admitted_call_is_taken() {
    let mut first = start(&["roll", "look", "narrate"]);
    first.extend(reply(
        "The wolf lunges.",
        &[
            ("toolu_1", "mcp__sylvia__narrate", json!({"n": 1})),
            ("toolu_2", "mcp__sylvia__roll", json!({"n": 2})),
            ("toolu_3", "mcp__sylvia__look", json!({})),
        ],
    ));
    let home = Home::new("every", vec![first, answers("The wolf falls back.")]);
    let provider = ClaudeProvider::new(&home.home, model());
    let reply = send(&provider, request(opening())).await;
    assert_eq!(reply.error, None);
    assert_eq!(reply.finish.as_deref(), Some("tool_calls"));
    assert_eq!(
        reply.calls,
        [
            call("toolu_1", "narrate", r#"{"n": 1}"#),
            call("toolu_2", "roll", r#"{"n": 2}"#),
            call("toolu_3", "look", "{}")
        ]
    );
    assert_eq!(
        native_calls(&reply.native),
        [
            ("toolu_1".into(), "narrate".into()),
            ("toolu_2".into(), "roll".into()),
            ("toolu_3".into(), "look".into())
        ]
    );
    assert_eq!(reply.native[0]["type"], "text", "the reply's words stay with its calls");

    let mut messages = opening();
    let tool_calls: Vec<Value> = reply
        .calls
        .iter()
        .map(|(id, name, arguments)| {
            json!({"id": id, "type": "function", "function": {"name": name, "arguments": arguments}})
        })
        .collect();
    messages.push(json!({
        "role": "assistant", "content": "The wolf lunges.", "tool_calls": tool_calls,
        "anthropic_content": reply.native,
    }));
    for (id, result) in [("toolu_1", "shown"), ("toolu_2", "7"), ("toolu_3", "a wolf")] {
        messages.push(json!({"role": "tool", "tool_call_id": id, "content": result}));
    }
    let next = send(&provider, request(messages)).await;
    assert_eq!(next.error, None);
    assert_eq!(next.text, "The wolf falls back.");
    let resumed = home.resumed(1);
    let assistant = resumed.iter().find(|record| record["type"] == "assistant").expect("the reply");
    let uses: Vec<&str> = assistant["message"]["content"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|block| block["type"] == "tool_use")
        .map(|block| block["name"].as_str().unwrap())
        .collect();
    assert_eq!(uses, ["mcp__sylvia__narrate", "mcp__sylvia__roll", "mcp__sylvia__look"]);
    let results: Vec<String> = resumed
        .iter()
        .filter(|record| record["type"] == "user")
        .flat_map(|record| record["message"]["content"].as_array().cloned().unwrap_or_default())
        .filter(|block| block["type"] == "tool_result")
        .map(|block| block["tool_use_id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(results, ["toolu_1", "toolu_2", "toolu_3"]);
    provider.close().await;
    println!("case every-admitted-call-is-taken ... ok");
}

/// A later call naming a tool this step does not offer is dropped, and so is every call after
/// it, though that one names an offered tool: Claude Code would not have admitted it.
async fn a_call_outside_the_step_ends_the_taken_calls() {
    let mut first = start(&["roll", "look", "narrate"]);
    first.extend(reply(
        "Rolling.",
        &[
            ("toolu_1", "mcp__sylvia__roll", json!({"n": 2})),
            ("toolu_2", "mcp__sylvia__teleport", json!({})),
            ("toolu_3", "mcp__sylvia__look", json!({})),
        ],
    ));
    let home = Home::new("outside", vec![first]);
    let provider = ClaudeProvider::new(&home.home, model());
    let reply = send(&provider, request(opening())).await;
    assert_eq!(reply.error, None);
    assert_eq!(reply.calls, [call("toolu_1", "roll", r#"{"n": 2}"#)]);
    assert_eq!(native_calls(&reply.native), [("toolu_1".into(), "roll".into())]);
    provider.close().await;
    println!("case a-call-outside-the-step-ends-the-taken-calls ... ok");
}

/// A later call without an object input is dropped with every call after it.
async fn a_malformed_later_call_ends_the_taken_calls() {
    let mut first = start(&["roll", "look", "narrate"]);
    first.extend(reply(
        "Rolling.",
        &[
            ("toolu_1", "mcp__sylvia__roll", json!({"n": 2})),
            ("toolu_2", "mcp__sylvia__look", json!([1])),
            ("toolu_3", "mcp__sylvia__narrate", json!({})),
        ],
    ));
    let home = Home::new("malformed", vec![first]);
    let provider = ClaudeProvider::new(&home.home, model());
    let reply = send(&provider, request(opening())).await;
    assert_eq!(reply.error, None);
    assert_eq!(reply.calls, [call("toolu_1", "roll", r#"{"n": 2}"#)]);
    provider.close().await;
    println!("case a-malformed-later-call-ends-the-taken-calls ... ok");
}

/// One call is still one call.
async fn a_single_call_is_unchanged() {
    let mut first = start(&["roll", "look", "narrate"]);
    first.extend(reply("Rolling.", &[("toolu_1", "mcp__sylvia__roll", json!({"n": 2}))]));
    let home = Home::new("single", vec![first]);
    let provider = ClaudeProvider::new(&home.home, model());
    let reply = send(&provider, request(opening())).await;
    assert_eq!(reply.error, None);
    assert_eq!(reply.calls, [call("toolu_1", "roll", r#"{"n": 2}"#)]);
    assert_eq!(native_calls(&reply.native), [("toolu_1".into(), "roll".into())]);
    provider.close().await;
    println!("case a-single-call-is-unchanged ... ok");
}

/// Words Claude Code writes itself, under its own model name, are never the reply.
async fn the_programs_own_words_are_not_a_reply() {
    let mut own = start(&["roll", "look", "narrate"]);
    own.push(emit(json!({"type": "assistant", "message": {
        "model": "<synthetic>", "role": "assistant", "content": [{"type": "text", "text": "[Tool use interrupted]"}],
    }})));
    own.push(emit(json!({
        "type": "result", "subtype": "success", "is_error": false, "result": "[Tool use interrupted]",
        "usage": {"input_tokens": 0, "output_tokens": 0},
    })));
    let home = Home::new("own-words", vec![own]);
    let provider = ClaudeProvider::new(&home.home, model());
    let reply = send(&provider, request(opening())).await;
    assert_eq!(reply.text, "");
    assert_eq!(reply.error.as_deref(), Some("Claude Code ended the step without a reply from the model."));
    provider.close().await;
    println!("case the-programs-own-words-are-not-a-reply ... ok");
}

/// A saved conversation that reuses a call id reaches Claude Code with an id for each call, so
/// Claude Code has nothing to repair.
async fn a_reused_call_id_is_sent_once() {
    let home = Home::new("reused", vec![answers("The door creaks.")]);
    let provider = ClaudeProvider::new(&home.home, model());
    let mut messages = opening();
    for n in [2, 3] {
        messages.push(json!({"role": "assistant", "content": null, "tool_calls": [{
            "id": "call_0", "type": "function",
            "function": {"name": "roll", "arguments": format!("{{\"n\": {n}}}")},
        }]}));
        messages.push(json!({"role": "tool", "tool_call_id": "call_0", "content": format!("rolled {n}")}));
    }
    messages.push(json!({"role": "user", "content": "I go in."}));
    let reply = send(&provider, request(messages)).await;
    assert_eq!((reply.error, reply.text.as_str()), (None, "The door creaks."));
    let blocks: Vec<Value> = home
        .resumed(0)
        .iter()
        .filter_map(|record| record["message"]["content"].as_array().cloned())
        .flatten()
        .collect();
    let ids = |kind: &str, key: &str| -> Vec<String> {
        blocks
            .iter()
            .filter(|block| block["type"] == kind)
            .map(|block| block[key].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(ids("tool_use", "id"), ["call_0", "call_0-2"]);
    assert_eq!(ids("tool_result", "tool_use_id"), ["call_0", "call_0-2"]);
    provider.close().await;
    println!("case a-reused-call-id-is-sent-once ... ok");
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.len() == 2 && arguments[1] == "--version" {
        println!("2.1.322 (Claude Code)");
        return;
    }
    if arguments.iter().any(|argument| argument == "--print") {
        std::process::exit(stand_in(&arguments[1..]));
    }
    if arguments.iter().any(|argument| argument == "--list") {
        println!("claude_reply_calls: test");
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        every_admitted_call_is_taken().await;
        a_call_outside_the_step_ends_the_taken_calls().await;
        a_malformed_later_call_ends_the_taken_calls().await;
        a_single_call_is_unchanged().await;
        the_programs_own_words_are_not_a_reply().await;
        a_reused_call_id_is_sent_once().await;
    });
    println!("\ntest result: ok. ClaudeProvider takes every admitted call of a reply");
}
