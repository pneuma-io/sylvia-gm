//! `ChatGPTProvider` against the frozen `provider/_chatgpt.py`, both on their real
//! `CodexConnection` to the same scripted app-server (`vectors/generate_chatgpt_provider_vectors.py`).
//!
//! This test runs without libtest's harness because it is also the stand-in app-server: started
//! as `<this binary> app-server ...` in a runtime home's workspace, it plays
//! `vectors/chatgpt_turn_standin.py`'s script the same way.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;
use sylvia_provider::chatgpt::thread::{close_all_kept_threads, kept_threads};
use sylvia_provider::chatgpt::ChatGPTProvider;
use sylvia_provider::config::env::Environment;
use sylvia_provider::context_mode::{set_ledger_request, with_ledger_request_scope};
use sylvia_provider::hooks::{HookContext, ProviderHook};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo, ProviderResponse, ProviderStreamChunk, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/chatgpt_provider_vectors.json"))
        .expect("chatgpt provider vectors")
}

/// A fresh work folder; an old one that cannot be removed fails here, with its path.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-chatgpt-provider-{}-{name}", std::process::id()));
    if path.exists() {
        std::fs::remove_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot clear {}: {error}", path.display()));
    }
    std::fs::create_dir_all(&path).unwrap();
    resolve_path(&path)
}

// ── The stand-in app-server ──────────────────────────────────────────────────────────────

fn stand_in() -> i32 {
    let home = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let script: Value = serde_json::from_slice(&std::fs::read(home.join("standin.json")).unwrap()).unwrap();
    let steps = script["steps"].as_array().unwrap();
    let position_path = home.join("standin-position");
    let mut position: usize =
        std::fs::read_to_string(&position_path).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
    let stdout = std::io::stdout();
    let write = |message: &Json| {
        let mut out = stdout.lock();
        out.write_all(format!("{}\n", json::dumps(message, Dump::DEFAULT)).as_bytes()).unwrap();
        out.flush().unwrap();
    };
    let log = |entry: &Json| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("standin-log.jsonl"))
            .unwrap();
        file.write_all(
            format!("{}\n", json::dumps(entry, Dump { sort_keys: true, ..Dump::DEFAULT })).as_bytes(),
        )
        .unwrap();
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message = json::loads(&line).unwrap();
        log(&message);
        let Some(id) = message.get("id").cloned() else { continue };
        if message.get("method").and_then(Json::as_str) == Some("initialize") {
            write(&json!({"id": id, "result": {"userAgent": "standin"}}));
            continue;
        }
        let fallback = json!({"method": null, "error": {"message": "no step"}});
        let step = steps.get(position).unwrap_or(&fallback);
        position += 1;
        std::fs::write(&position_path, position.to_string()).unwrap();
        for early in step.get("before").and_then(Value::as_array).into_iter().flatten() {
            write(early);
        }
        if let Some(method) = message.get("method") {
            if step.get("method") != Some(method) {
                log(&json!({"unexpected": method, "step": position - 1}));
                write(&json!({"id": id, "error": {"message": "unexpected"}}));
            } else if let Some(error) = step.get("error") {
                write(&json!({"id": id, "error": error}));
            } else {
                write(&json!({"id": id, "result": step["result"]}));
            }
        } else if step.get("response") != Some(&json!(true)) {
            log(&json!({"unexpected": "response", "step": position - 1}));
        }
        for late in step.get("after").and_then(Value::as_array).into_iter().flatten() {
            write(late);
        }
    }
    0
}

// ── The provider runs ────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Recorder {
    events: Mutex<Vec<Value>>,
}

fn response_view(response: &ProviderResponse) -> Value {
    json!({
        "content": response.content,
        "tool_calls": response.tool_calls.iter().map(|call| json!([call.id.to_json(), call.name.to_json(), call.arguments.to_json()])).collect::<Vec<_>>(),
        "usage": [response.usage.prompt_tokens.to_json(), response.usage.completion_tokens.to_json(), response.usage.total_tokens.to_json()],
        "usage_reported": response.usage_reported,
        "model": response.model,
        "finish_reason": response.finish_reason.to_json(),
        "cache": [response.cache_usage.cache_read_tokens, response.cache_usage.cache_write_tokens,
                  response.cache_usage.cache_miss_tokens, response.cache_usage.total_prompt_tokens],
    })
}

impl ProviderHook for Recorder {
    fn name(&self) -> &str {
        "Recorder"
    }

    fn on_request<'a>(&'a self, context: &'a HookContext) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.events.lock().unwrap().push(json!({"request": context.request_json}));
            Ok(())
        })
    }

    fn on_response<'a>(&'a self, context: &'a HookContext) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.events
                .lock()
                .unwrap()
                .push(json!({"response": response_view(context.response.as_ref().unwrap())}));
            Ok(())
        })
    }
}

fn chunk_view(chunk: &ProviderStreamChunk) -> Value {
    json!({
        "content": chunk.content,
        "reasoning_content": chunk.reasoning_content,
        "tool_call_delta": chunk.tool_call_delta,
        "finish_reason": chunk.finish_reason.as_ref().map(|reason| reason.to_json()),
    })
}

/// The generator's `normalise`: clock readings and the start time.
fn normalise(value: &Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, item)| {
                    let item = if key.ends_with("_ns") && item.is_i64() {
                        json!(0)
                    } else if key == "started_utc" {
                        json!("<utc>")
                    } else {
                        normalise(item)
                    };
                    (key.clone(), item)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(normalise).collect()),
        other => other.clone(),
    }
}

fn dumps(value: &Value) -> String {
    json::dumps(value, Dump::DEFAULT)
}

fn sorted(value: &Value) -> String {
    json::dumps(value, Dump { sort_keys: true, ..Dump::DEFAULT })
}
/// Differences row 71 (#228): on a kept-thread mode, a request whose turn ended in prose keeps
/// its runtime thread, where 0.4.1 closed it. Python's expectations brought up to that rule:
/// such a request's `kept` count is one more, its reuse receipts (`sylvia/thread_reuse` and the
/// lifecycle receipt's copy) say `kept: true`, and its lifecycle receipt has no closing
/// `shutdown` spans.
fn prose_keeps_thread(case: &Value) -> Value {
    let mut case = case.clone();
    if case["thread"] == json!("fresh") {
        return case;
    }
    let marked: Vec<bool> =
        case["requests"].as_array().unwrap().iter().map(|request| !request["marked"].is_null()).collect();
    let mut prose = Vec::new();
    for (index, result) in case["results"].as_array_mut().unwrap().iter_mut().enumerate() {
        if !marked[index] {
            continue;
        }
        let last_chunk = result["chunks"].as_array().and_then(|chunks| chunks.last()).cloned();
        let finish = result["response"]["finish_reason"]
            .as_str()
            .map(str::to_owned)
            .or_else(|| last_chunk.and_then(|chunk| chunk["finish_reason"].as_str().map(str::to_owned)));
        let ended_in_prose = result["error"].is_null() && finish.as_deref() == Some("stop");
        if ended_in_prose {
            result["kept"] = json!(result["kept"].as_u64().unwrap() + 1);
        }
        prose.push(ended_in_prose);
    }
    let (mut receipts, mut lifecycles) = (0, 0);
    for audit in case["audits"].as_array_mut().unwrap() {
        // Read with `pointer`: indexing a value mutably would add the keys it looks for.
        let method = audit.pointer("/request/method").and_then(Value::as_str).map(str::to_owned);
        match method.as_deref() {
            Some("sylvia/thread_reuse") => {
                if prose.get(receipts) == Some(&true) {
                    audit["request"]["params"]["kept"] = json!(true);
                }
                receipts += 1;
            }
            Some("sylvia/provider_lifecycle") if audit.pointer("/request/params/thread_reuse").is_some() => {
                if prose.get(lifecycles) == Some(&true) {
                    audit["request"]["params"]["thread_reuse"]["kept"] = json!(true);
                    // The kept runtime is not shut down, so its timing ends at the turn.
                    if let Some(spans) = audit["request"]["params"]["spans"].as_array_mut() {
                        while spans.last().is_some_and(|span| span["name"] == json!("shutdown")) {
                            spans.pop();
                        }
                    }
                }
                lifecycles += 1;
            }
            _ => {}
        }
    }
    case
}

/// One case's run: each request's result, the normalised audit events and the stand-in's log.
struct Played {
    results: Vec<Value>,
    audits: Value,
    log: Vec<Value>,
}

/// Play `case`'s requests on a `ChatGPTProvider` against its scripted app-server.
async fn play(case: &Value, now: &str) -> Played {
    let name = case["name"].as_str().unwrap();
    let home = folder(name).join("chatgpt-runtime");
    std::fs::create_dir_all(home.join("workspace")).unwrap();
    std::fs::write(home.join("standin.json"), json!({"steps": case["steps"]}).to_string()).unwrap();
    let runtime = home.parent().unwrap().join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let executable = runtime.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
    let mut model = ModelInfo::new(
        "chatgpt_subscription/gpt-6-sol",
        "GPT-6 Sol",
        "ChatGPT",
        "chatgpt_subscription",
        "subscription",
    );
    model.transport = transport::CODEX_APP_SERVER.into();
    model.max_output_tokens = None;
    let environment = Environment::of(&[("SYLVIA_CHATGPT_THREAD", case["thread"].as_str().unwrap())]);
    let clock = now.to_owned();
    let provider = ChatGPTProvider::new(&home, model, Some(&executable), &environment)
        .with_clock(Box::new(move || clock.clone()))
        // These vectors pin Python's one attempt per request; the retries of a fresh runtime
        // (differences row 121) are `chatgpt_retry`'s.
        .with_retries(
            RetryConfig { max_retries: 0, ..RetryConfig::default() },
            Arc::new(|| Box::pin(async { false })),
            Arc::new(|_| Box::pin(async {})),
        );
    let recorder = std::sync::Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let tools: Vec<Json> = serde_json::from_value(json!([
        {"type": "function", "function": {"name": "roll", "description": "Roll dice.",
                                          "parameters": {"type": "object", "properties": {"n": {"type": "integer"}}}}},
        {"type": "function", "function": {"name": "look", "description": "Look.", "parameters": {"type": "object"}}},
    ]))
    .unwrap();
    let mut results = Vec::new();
    for spec in case["requests"].as_array().unwrap() {
        let request = ProviderRequest {
            messages: spec["messages"].as_array().unwrap().clone(),
            tools: Some(tools.clone()),
            stream: false,
            timeout: spec["timeout"].as_f64().unwrap(),
            options: spec["options"].as_object().unwrap().clone(),
        };
        let mark = spec["marked"].as_str().map(str::to_owned);
        let (chunks, error) = with_ledger_request_scope(async {
            set_ledger_request(mark);
            let mut chunks = Vec::new();
            let mut error = Value::Null;
            let mut stream = provider.generate_stream(request);
            while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                match item {
                    Ok(chunk) => chunks.push(chunk_view(&chunk)),
                    Err(failure) => error = json!([failure.kind.class_name(), failure.message]),
                }
            }
            (chunks, error)
        })
        .await;
        let figures = provider.model_info().unwrap().context_figures();
        results.push(json!({
            "chunks": chunks, "error": error, "kept": kept_threads().len(),
            "figures": {
                "context_window": figures.context_window,
                "context_window_source": figures.context_window_source,
                "runtime_context_window": figures.runtime_context_window,
                "runtime_context_source": figures.runtime_context_source,
                "runtime_context_observed_at": figures.runtime_context_observed_at,
                "context_observed_at": figures.context_observed_at,
                "configured_runtime_mismatch": figures.configured_runtime_mismatch,
            },
        }));
    }
    if case.get("release").and_then(Value::as_bool) == Some(true) {
        provider.release_idle().await;
    }
    provider.close().await;
    close_all_kept_threads();
    let text = std::fs::read_to_string(home.join("standin-log.jsonl")).unwrap_or_default();
    let log: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let audits = normalise(&Value::Array(recorder.events.lock().unwrap().clone()));
    let _ = std::fs::remove_dir_all(home.parent().unwrap());
    Played { results, audits, log }
}

async fn run_case(case: &Value, now: &str) {
    let case = &prose_keeps_thread(case);
    let name = case["name"].as_str().unwrap();
    let Played { results, audits, log } = play(case, now).await;
    for (index, (ours, theirs)) in results.iter().zip(case["results"].as_array().unwrap()).enumerate() {
        for key in ["error", "chunks", "kept", "figures"] {
            assert_eq!(dumps(&ours[key]), dumps(&theirs[key]), "{name}: request {index} {key}");
        }
    }
    let (ours, theirs) = (audits.as_array().unwrap(), case["audits"].as_array().unwrap());
    for (index, (a, b)) in ours.iter().zip(theirs).enumerate() {
        assert_eq!(dumps(a), dumps(b), "{name}: audit {index}");
    }
    assert_eq!(ours.len(), theirs.len(), "{name}: audits");
    let theirs_log = case["log"].as_array().unwrap();
    for (index, (a, b)) in log.iter().zip(theirs_log).enumerate() {
        assert_eq!(sorted(a), sorted(b), "{name}: log line {index}");
    }
    assert_eq!(log.len(), theirs_log.len(), "{name}: log");
    println!("case {name} ... ok");
}

/// The scripted app-server steps of one turn that streams `text` and completes, reporting
/// `cached` of 100 input tokens.
fn prose_turn(turn: &str, text: &str, cached: u64) -> Value {
    json!({"method": "turn/start", "result": {"turn": {"id": turn}}, "after": [
        {"method": "item/agentMessage/delta", "params": {"threadId": "th1", "turnId": turn, "delta": text}},
        {"method": "thread/tokenUsage/updated", "params": {"threadId": "th1", "turnId": turn, "tokenUsage": {
            "last": {"inputTokens": 100, "outputTokens": 5, "totalTokens": 105, "cachedInputTokens": cached},
            "total": {"inputTokens": 999}}}},
        {"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": turn, "status": "completed"}}},
    ]})
}

/// `sylvia/thread_reuse`'s parameters for each request, in order.
fn reuse_receipts(audits: &Value) -> Vec<Value> {
    audits
        .as_array()
        .unwrap()
        .iter()
        .filter(|audit| audit["request"]["method"] == json!("sylvia/thread_reuse"))
        .map(|audit| audit["request"]["params"].clone())
        .collect()
}

/// #228, beyond Python's cases: a thread whose turn ended in prose is continued by the next
/// request that holds that prose, with only what follows it injected, or that dropped it; a
/// request holding other assistant text starts a fresh thread instead.
async fn prose_cases(now: &str) {
    let account =
        json!({"method": "account/read", "result": {"account": {"type": "chatgpt", "planType": "plus"}}});
    let start = json!({"method": "thread/start", "result": {"thread": {"id": "th1"}, "model": "gpt-6-sol"}});
    let inject = json!({"method": "thread/inject_items", "result": {}});
    let system = json!({"role": "system", "content": "You are the GM."});
    let opening = json!({"role": "user", "content": "I open the door."});
    let request = |messages: Value, mark: &str| json!({"messages": messages, "marked": mark, "timeout": 20, "options": {}});

    let continued = json!({
        "name": "prose-continues-thread", "thread": "answer",
        "steps": [account.clone(), start.clone(), inject.clone(), prose_turn("tu1", "The door creaks open.", 0),
                  account.clone(), inject.clone(), prose_turn("tu2", "Inside, dust.", 90)],
        "requests": [
            request(json!([system.clone(), opening.clone()]), "ex-1"),
            request(json!([system.clone(), opening.clone(), {"role": "assistant", "content": "The door creaks open."},
                           {"role": "user", "content": "I go in."}]), "ex-2"),
        ],
    });
    let played = play(&continued, now).await;
    assert_eq!(played.results[0]["kept"], json!(1), "a turn that ended in prose keeps its thread");
    assert_eq!(played.results[1]["error"], Value::Null);
    let receipts = reuse_receipts(&played.audits);
    assert_eq!(receipts[1]["continued"], json!(true), "{}", receipts[1]);
    assert_eq!(receipts[1]["retried_fresh"], json!(false), "{}", receipts[1]);
    assert_eq!(receipts[1]["kept"], json!(true), "{}", receipts[1]);
    let starts = played.log.iter().filter(|line| line["method"] == json!("thread/start")).count();
    assert_eq!(starts, 1, "one runtime thread for both requests");
    let injected: Vec<&Value> =
        played.log.iter().filter(|line| line["method"] == json!("thread/inject_items")).collect();
    let second = injected[1]["params"]["items"].as_array().unwrap();
    assert_eq!(second.len(), 1, "only what follows the prose is injected: {second:?}");
    assert_eq!(second[0]["role"], json!("user"));
    close_all_kept_threads();
    println!("case prose-continues-thread ... ok");

    // A required-tool-call correction discards the prose: the thread goes on, holding it.
    let dropped = json!({
        "name": "prose-dropped-continues", "thread": "answer",
        "steps": [account.clone(), start.clone(), inject.clone(), prose_turn("tu1", "The door creaks open.", 0),
                  account.clone(), inject.clone(), prose_turn("tu2", "You knock.", 90)],
        "requests": [
            request(json!([system.clone(), opening.clone()]), "ex-1"),
            request(json!([system.clone(), opening.clone(),
                           {"role": "user", "content": "Correction: call a tool this round."}]), "ex-2"),
        ],
    });
    let played = play(&dropped, now).await;
    assert_eq!(played.results[1]["error"], Value::Null);
    let receipts = reuse_receipts(&played.audits);
    assert_eq!(receipts[1]["continued"], json!(true), "{}", receipts[1]);
    assert_eq!(receipts[1]["prose_dropped"], json!(true), "{}", receipts[1]);
    assert!(receipts[0].get("prose_dropped").is_none(), "{}", receipts[0]);
    let starts = played.log.iter().filter(|line| line["method"] == json!("thread/start")).count();
    assert_eq!(starts, 1, "the thread goes on");
    close_all_kept_threads();
    println!("case prose-dropped-continues ... ok");

    // Other assistant text than the thread's own prose cannot continue it.
    let differs = json!({
        "name": "prose-differs-is-fresh", "thread": "answer",
        "steps": [account.clone(), start.clone(), inject.clone(), prose_turn("tu1", "The door creaks open.", 0),
                  account.clone(), account.clone(), start.clone(), inject.clone(), prose_turn("tu2", "Inside.", 0)],
        "requests": [
            request(json!([system.clone(), opening.clone()]), "ex-1"),
            request(json!([system.clone(), opening.clone(), {"role": "assistant", "content": "The door is locked."},
                           {"role": "user", "content": "I knock."}]), "ex-2"),
        ],
    });
    let played = play(&differs, now).await;
    assert_eq!(played.results[1]["error"], Value::Null);
    let receipts = reuse_receipts(&played.audits);
    assert_eq!(receipts[1]["continued"], json!(false), "{}", receipts[1]);
    assert_eq!(receipts[1]["retried_fresh"], json!(true), "{}", receipts[1]);
    assert_eq!(receipts[1]["fresh_reason"], json!("model_text_differs"), "{}", receipts[1]);
    close_all_kept_threads();
    println!("case prose-differs-is-fresh ... ok");
}

fn warnings() -> &'static Mutex<Vec<String>> {
    static WARNINGS: std::sync::OnceLock<Mutex<Vec<String>>> = std::sync::OnceLock::new();
    WARNINGS.get_or_init(|| {
        sylvia_provider::log::set_warning_sink(std::sync::Arc::new(|code: &str| {
            warnings().lock().unwrap().push(code.to_owned());
        }));
        Mutex::default()
    })
}

/// A tool result Codex would still cut is sent whole, and the Audit and the runtime log record
/// it once, on the request that first sends it; one Codex keeps is not recorded.
async fn large_results(now: &str) {
    for (bytes, recorded) in [(600_000_usize, false), (600_001, true)] {
        let name = format!("large-result-{bytes}");
        let before = warnings().lock().unwrap().len();
        let answered = json!([
            {"role": "system", "content": "You are the GM."},
            {"role": "user", "content": "I roll."},
            {"role": "assistant", "content": null, "tool_calls": [
                {"id": "call_1", "type": "function", "function": {"name": "roll", "arguments": "{\"n\": 1}"}}]},
            {"role": "tool", "tool_call_id": "call_1", "content": "x".repeat(bytes)},
        ]);
        // The player's next request carries the same result again, after the GM's narration.
        let mut next = answered.as_array().unwrap().clone();
        next.push(json!({"role": "assistant", "content": "The die lands."}));
        next.push(json!({"role": "user", "content": "Again."}));
        let fresh_turn = |turn: &str| {
            vec![
                json!({"method": "account/read", "result": {"account": {"type": "chatgpt", "planType": "plus"}}}),
                json!({"method": "thread/start", "result": {"thread": {"id": "th1"}, "model": "gpt-6-sol"}}),
                json!({"method": "thread/inject_items", "result": {}}),
                prose_turn(turn, "The die lands.", 0),
            ]
        };
        let steps = [fresh_turn("tu1"), fresh_turn("tu2")].concat();
        let case = json!({
            "name": name, "thread": "fresh",
            "steps": steps,
            "requests": [
                {"marked": null, "timeout": 20, "options": {}, "messages": answered},
                {"marked": null, "timeout": 20, "options": {}, "messages": next},
            ],
        });
        let played = play(&case, now).await;
        for result in &played.results {
            assert_eq!(result["error"], Value::Null, "{name}");
        }
        let sent: Vec<usize> = played
            .log
            .iter()
            .filter(|line| line["method"] == json!("thread/inject_items"))
            .flat_map(|line| line["params"]["items"].as_array().cloned().unwrap_or_default())
            .filter(|item| item["type"] == json!("function_call_output"))
            .map(|item| item["output"].as_str().map_or(0, str::len))
            .collect();
        assert_eq!(sent, [bytes, bytes], "{name}: the result is sent whole, with each request");
        let records: Vec<Value> = played
            .audits
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event.pointer("/request/method") == Some(&json!("codex/result_over_limit")))
            .map(|event| event["request"]["params"].clone())
            .collect();
        let expected = if recorded {
            vec![json!({"tool": "roll", "bytes": bytes, "limit_tokens": 125_000})]
        } else {
            Vec::new()
        };
        assert_eq!(records, expected, "{name}");
        let logged = warnings().lock().unwrap()[before..].to_vec();
        let expected: Vec<&str> = if recorded { vec!["provider_result_over_limit"] } else { Vec::new() };
        assert_eq!(logged, expected, "{name}: runtime log");
        println!("case {name} ... ok");
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) == Some("app-server") {
        std::process::exit(stand_in());
    }
    if arguments.iter().any(|argument| argument == "--list") {
        println!("chatgpt_provider_vectors: test");
        return;
    }
    // A case name runs only that case (`... --test chatgpt_provider_vectors -- extra-call`).
    let only = arguments.iter().skip(1).find(|argument| !argument.starts_with('-'));
    let vectors = vectors();
    let now = vectors["now"].as_str().unwrap().to_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    for case in vectors["cases"].as_array().unwrap() {
        if only.is_none_or(|name| case["name"] == json!(name)) {
            runtime.block_on(run_case(case, &now));
        }
    }
    if only.is_none() {
        runtime.block_on(prose_cases(&now));
        runtime.block_on(large_results(&now));
    }
    println!("\ntest result: ok. ChatGPTProvider matches Python");
}
