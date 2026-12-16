//! Python test audit (lane 4): `ChatGPTProvider` against the frozen `provider/_chatgpt.py` in
//! cases beyond lane 5's provider vectors (`vectors/generate_audit_chatgpt_vectors.py`): both on
//! their real `CodexConnection` to the same scripted app-server, with the model's configured
//! context figures, `generate` as well as `generate_stream`, and `ContextFittingProvider`'s
//! admission after the requests.
//!
//! Like `chatgpt_provider_vectors.rs` (whose stand-in this repeats, so lane 5's file stays
//! theirs), it runs without libtest's harness because it is also the stand-in app-server:
//! started as `<this binary> app-server ...`, it plays `vectors/chatgpt_turn_standin.py`'s
//! script the same way.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::chatgpt::thread::{close_all_kept_threads, kept_threads};
use sylvia_provider::chatgpt::ChatGPTProvider;
use sylvia_provider::config::env::Environment;
use sylvia_provider::context_fit::ContextFittingProvider;
use sylvia_provider::context_mode::{set_ledger_request, with_ledger_request_scope};
use sylvia_provider::hooks::{HookContext, ProviderHook};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo, ProviderResponse, ProviderStreamChunk, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/audit_chatgpt_vectors.json")).expect("audit chatgpt vectors")
}

/// A fresh work folder; an old one that cannot be removed fails here, with its path.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-audit-chatgpt-{}-{name}", std::process::id()));
    if path.exists() {
        std::fs::remove_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot clear {}: {error}", path.display()));
    }
    std::fs::create_dir_all(&path).unwrap();
    resolve_path(&path)
}

// ── The stand-in app-server (as `chatgpt_provider_vectors.rs`'s) ─────────────────────────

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
            if script.get("drop_initialize") == Some(&json!(true)) {
                return 0;
            }
            if script.get("hold_initialize") == Some(&json!(true)) {
                std::fs::write(home.join("standin-held"), "held").unwrap();
                continue;
            }
            write(&json!({"id": id, "result": {"userAgent": "standin"}}));
            continue;
        }
        let fallback = json!({"method": null, "error": {"message": "no step"}});
        let step = steps.get(position).unwrap_or(&fallback);
        position += 1;
        std::fs::write(&position_path, position.to_string()).unwrap();
        if step.get("drop") == Some(&json!(true)) {
            return 0;
        }
        if step.get("hold") == Some(&json!(true)) {
            std::fs::write(home.join("standin-held"), "held").unwrap();
            continue;
        }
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
        if step.get("exit") == Some(&json!(true)) {
            return 0;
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

/// The model's figures after a request: the context figures and the configured ones.
fn figures(model: &ModelInfo) -> Value {
    let live = model.context_figures();
    json!({
        "context_window": live.context_window,
        "context_window_source": live.context_window_source,
        "runtime_context_window": live.runtime_context_window,
        "runtime_context_source": live.runtime_context_source,
        "runtime_context_observed_at": live.runtime_context_observed_at,
        "context_observed_at": live.context_observed_at,
        "configured_runtime_mismatch": live.configured_runtime_mismatch,
        "configured_context_window": model.configured_context_window,
        "configured_context_observed_at": model.configured_context_observed_at,
        "max_output_tokens": model.max_output_tokens,
    })
}

/// The case's configured figures, set before the provider is built (Python sets them on its
/// model right after construction, before any request).
fn configure(model: &mut ModelInfo, fields: &Value) {
    let Some(fields) = fields.as_object() else { return };
    for (field, value) in fields {
        match field.as_str() {
            "context_window" => model.context_window = value.as_i64(),
            "context_window_source" => model.context_window_source = value.as_str().unwrap().into(),
            "configured_context_window" => model.configured_context_window = value.as_i64(),
            "configured_context_observed_at" => {
                model.configured_context_observed_at = value.as_str().map(Into::into)
            }
            "max_output_tokens" => model.max_output_tokens = value.as_i64(),
            other => panic!("no model field {other} in this harness"),
        }
    }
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

/// Differences row 121: a runtime's refusal of a call is listed, scrubbed, in the lifecycle
/// receipt (`runtime_errors`, `runtime_error_count`), which Python's receipts lack. Python's
/// expectation with that added: the one case whose request fails on a refused call, its
/// fixture secret replaced.
fn runtime_errors_listed(case: &Value) -> Value {
    let mut case = case.clone();
    if case["name"] != json!("auth-account-read-refused") {
        return case;
    }
    for audit in case["audits"].as_array_mut().unwrap() {
        if audit.pointer("/request/method") == Some(&json!("sylvia/provider_lifecycle")) {
            let params = audit["request"]["params"].as_object_mut().unwrap();
            params.insert(
                "runtime_errors".into(),
                json!([{"method": "account/read", "code": -32000, "message": "HTTP 403 <redacted>"}]),
            );
            params.insert("runtime_error_count".into(), json!(1));
        }
    }
    case
}

async fn run_case(case: &Value, now: &str) -> Result<(), String> {
    let case = &runtime_errors_listed(&prose_keeps_thread(case));
    let name = case["name"].as_str().unwrap();
    let home = folder(name).join("chatgpt-runtime");
    std::fs::create_dir_all(home.join("workspace")).unwrap();
    std::fs::write(
        home.join("standin.json"),
        json!({"steps": case["steps"], "drop_initialize": case.get("drop_initialize").unwrap_or(&json!(false)),
               "hold_initialize": case.get("hold_initialize").unwrap_or(&json!(false))})
            .to_string(),
    )
    .unwrap();
    let runtime = home.parent().unwrap().join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let executable = runtime.join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
    // `missing_runtime`: an executable that does not exist (a boot failure; `.exe` on every
    // platform, so Windows and Linux both try to start it, as Python does).
    let executable =
        if case["missing_runtime"] == json!(true) { runtime.join("missing.exe") } else { executable };
    let mut model = ModelInfo::new(
        "chatgpt_subscription/gpt-6-sol",
        "GPT-6 Sol",
        "ChatGPT",
        "chatgpt_subscription",
        "subscription",
    );
    model.transport = transport::CODEX_APP_SERVER.into();
    model.max_output_tokens = None;
    configure(&mut model, &case["model"]);
    let environment = Environment::of(&[("SYLVIA_CHATGPT_THREAD", case["thread"].as_str().unwrap())]);
    let clock = now.to_owned();
    let chatgpt = Arc::new(
        ChatGPTProvider::new(&home, model, Some(&executable), &environment)
            .with_clock(Box::new(move || clock.clone()))
            // These vectors pin Python's one attempt per request; the retries of a fresh runtime
            // (differences row 121) are `chatgpt_retry`'s.
            .with_retries(
                RetryConfig { max_retries: 0, ..RetryConfig::default() },
                Arc::new(|| Box::pin(async { false })),
                Arc::new(|_| Box::pin(async {})),
            ),
    );
    let provider: Arc<dyn Provider> = chatgpt.clone();
    let recorder = Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let fitting =
        (case["wrap"] == json!(true)).then(|| Arc::new(ContextFittingProvider::new(Arc::clone(&provider))));
    let used: Arc<dyn Provider> = match &fitting {
        Some(fitting) => fitting.clone(),
        None => Arc::clone(&provider),
    };
    let tools: Vec<Json> = serde_json::from_value(json!([
        {"type": "function", "function": {"name": "roll", "description": "Roll dice.",
                                          "parameters": {"type": "object", "properties": {"n": {"type": "integer"}}}}},
        {"type": "function", "function": {"name": "look", "description": "Look.", "parameters": {"type": "object"}}},
    ]))
    .unwrap();
    let mut results = Vec::new();
    for spec in case["requests"].as_array().unwrap() {
        let generate = spec["operation"] == "generate";
        let request = ProviderRequest {
            messages: spec["messages"].as_array().unwrap().clone(),
            tools: Some(tools.clone()),
            stream: false,
            timeout: spec["timeout"].as_f64().unwrap(),
            options: spec["options"].as_object().unwrap().clone(),
        };
        let mark = spec["marked"].as_str().map(str::to_owned);
        let close_after = spec["close_after"].as_u64().map(|taken| taken as usize);
        let close_when_held = spec["close_when_held"] == json!(true);
        let cancel_when_held = spec["cancel_when_held"] == json!(true);
        let marker = home.join("standin-held");
        let (held, closer) = (home.join("standin-held"), Arc::clone(&provider));
        let used = Arc::clone(&used);
        let (chunks, response, error) = with_ledger_request_scope(async move {
            set_ledger_request(mark);
            let mut chunks = Vec::new();
            let mut response = Value::Null;
            let mut error = Value::Null;
            if cancel_when_held {
                // The player's Stop: the request's future dropped while the stand-in holds a reply.
                let held = async {
                    for _ in 0..2000 {
                        if marker.exists() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                };
                tokio::select! {
                    answer = used.generate(request) => match answer {
                        Ok(answer) => response = response_view(&answer),
                        Err(failure) => error = json!([failure.kind.class_name(), failure.message]),
                    },
                    () = held => error = json!(["dropped", ""]),
                }
            } else if close_when_held {
                // The provider closed directly while a startup request waits on the stand-in.
                let close = async {
                    for _ in 0..2000 {
                        if held.exists() {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                    }
                    closer.close().await;
                };
                let (answer, ()) = tokio::join!(used.generate(request), close);
                match answer {
                    Ok(answer) => response = response_view(&answer),
                    Err(failure) => error = json!([failure.kind.class_name(), failure.message]),
                }
            } else if generate {
                match used.generate(request).await {
                    Ok(answer) => response = response_view(&answer),
                    Err(failure) => error = json!([failure.kind.class_name(), failure.message]),
                }
            } else {
                let mut stream = used.generate_stream(request);
                while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                    match item {
                        Ok(chunk) => chunks.push(chunk_view(&chunk)),
                        Err(failure) => error = json!([failure.kind.class_name(), failure.message]),
                    }
                    if close_after == Some(chunks.len()) {
                        break;
                    }
                }
                // Python's `aclose()`.
                drop(stream);
            }
            (chunks, response, error)
        })
        .await;
        results.push(json!({
            "chunks": chunks, "response": response, "error": error, "kept": kept_threads().len(),
            "figures": figures(provider.model_info().unwrap()),
        }));
    }
    for _ in 0..case["release"].as_u64().unwrap_or(0) {
        chatgpt.release_idle().await;
    }
    let admission = match (case["admit"].as_u64(), &fitting) {
        (Some(size), Some(fitting)) => {
            let messages = vec![json!({"role": "user", "content": "x".repeat(size as usize)})];
            let measured =
                fitting.admit_request(&messages, None, &JsonMap::new()).map_err(|error| error.message)?;
            Value::Object(measured.projection())
        }
        _ => Value::Null,
    };
    provider.close().await;
    let kept_after_close = kept_threads().len();
    close_all_kept_threads();
    let text = std::fs::read_to_string(home.join("standin-log.jsonl")).unwrap_or_default();
    let log: Vec<Value> = text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let mut differences = Vec::new();
    let theirs_results = case["results"].as_array().unwrap();
    if results.len() != theirs_results.len() {
        differences.push(format!("{} results, Python {}", results.len(), theirs_results.len()));
    }
    for (index, (ours, theirs)) in results.iter().zip(theirs_results).enumerate() {
        for key in ["error", "chunks", "response", "kept", "figures"] {
            if dumps(&ours[key]) != dumps(&theirs[key]) {
                differences.push(format!(
                    "request {index} {key}: {} / Python {}",
                    dumps(&ours[key]),
                    dumps(&theirs[key])
                ));
            }
        }
    }
    if json!(kept_after_close) != case["kept_after_close"] {
        differences
            .push(format!("kept after close: {kept_after_close} / Python {}", case["kept_after_close"]));
    }
    if dumps(&admission) != dumps(&case["admission"]) {
        differences.push(format!("admission: {} / Python {}", dumps(&admission), dumps(&case["admission"])));
    }
    let audits = normalise(&Value::Array(recorder.events.lock().unwrap().clone()));
    let ours = audits.as_array().unwrap();
    let mut theirs = case["audits"].as_array().unwrap().clone();
    // Differences row 46: a turn whose stream its consumer drops writes no `sylvia/thread_reuse`
    // or `sylvia/provider_lifecycle` audit in Rust (Python's `finally` writes them on `aclose`).
    let closed_early = case["requests"]
        .as_array()
        .unwrap()
        .iter()
        .any(|spec| spec["close_after"].is_u64() || spec["cancel_when_held"] == json!(true));
    while closed_early
        && theirs.len() > ours.len()
        && theirs.last().is_some_and(|last| {
            ["sylvia/thread_reuse", "sylvia/provider_lifecycle"]
                .contains(&last["request"]["method"].as_str().unwrap_or(""))
        })
    {
        theirs.pop();
    }
    let theirs = &theirs;
    if let Some(at) =
        (0..ours.len().max(theirs.len())).find(|&at| ours.get(at).map(dumps) != theirs.get(at).map(dumps))
    {
        differences.push(format!(
            "audit {at} of {} (Python {}): {} / Python {}",
            ours.len(),
            theirs.len(),
            ours.get(at).map(dumps).unwrap_or_default(),
            theirs.get(at).map(dumps).unwrap_or_default()
        ));
    }
    let theirs_log = case["log"].as_array().unwrap();
    if log.len() != theirs_log.len() || log.iter().zip(theirs_log).any(|(a, b)| sorted(a) != sorted(b)) {
        differences.push(format!("stand-in log: {log:?} / Python {theirs_log:?}"));
    }
    let _ = std::fs::remove_dir_all(home.parent().unwrap());
    if differences.is_empty() {
        println!("case {name} ... ok");
        Ok(())
    } else {
        Err(format!("{name}:\n  {}", differences.join("\n  ")))
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) == Some("app-server") {
        std::process::exit(stand_in());
    }
    if arguments.iter().any(|argument| argument == "--list") {
        println!("audit_chatgpt_vectors: test");
        return;
    }
    let vectors = vectors();
    let now = vectors["now"].as_str().unwrap().to_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let failures: Vec<String> = vectors["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|case| runtime.block_on(run_case(case, &now)).err())
        .collect();
    if !failures.is_empty() {
        eprintln!("{} cases differ:\n{}", failures.len(), failures.join("\n"));
        std::process::exit(1);
    }
    println!("\ntest result: ok. ChatGPTProvider matches Python in the audit's cases");
}
