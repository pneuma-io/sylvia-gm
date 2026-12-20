//! Python test audit (lane 4): `ClaudeProvider` against the frozen `provider/_claude.py` in cases
//! beyond lane 5's provider vectors (`vectors/generate_audit_claude_vectors.py`), both run against
//! the same scripted Claude Code; plus `prepare_request` for further histories and
//! `native_environment` for inherited environments carrying what the runtime must not see.
//!
//! Like `claude_provider_vectors.rs` (whose stand-in this repeats, so lane 5's file stays theirs),
//! it runs without libtest's harness because it is also the stand-in Claude Code: copied into each
//! case's runtime home, it plays `vectors/claude_standin.py`'s scripts the same way. Every case runs
//! with `SYLVIA_CLAUDE_PROCESS=per-step`, in a child run of this binary.
//!
//! Python sets some figures on the provider's model after construction (`after`). Rust's
//! `ModelInfo` is fixed once the provider holds it, so Rust sets them before; every such case uses
//! an unlisted model, whose construction leaves its figures alone (`unlisted-reported` shows it), so
//! only the figures read right after construction differ, and those are not compared there.

mod py_literal;

use serde_json::{json, Value};
use std::ffi::OsString;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::chat::ChatError;
use sylvia_provider::claude::process::{self, Platform};
use sylvia_provider::claude::transcript::{self, RecordIds};
use sylvia_provider::claude::ClaudeProvider;
use sylvia_provider::hooks::{HookContext, ProviderHook};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo, ProviderResponse, ProviderStreamChunk};
use sylvia_provider::{Provider, ProviderRequest};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/audit_claude_vectors.json")).expect("audit claude vectors")
}

/// A fresh work folder; an old one that cannot be removed fails here, with its path.
fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-audit-claude-{}-{name}", std::process::id()));
    if path.exists() {
        std::fs::remove_dir_all(&path)
            .unwrap_or_else(|error| panic!("cannot clear {}: {error}", path.display()));
    }
    std::fs::create_dir_all(&path).unwrap();
    path
}

// ── The stand-in Claude Code (as `claude_provider_vectors.rs`'s) ─────────────────────────

fn stand_in(arguments: &[String]) -> i32 {
    let home = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let script: Value = serde_json::from_slice(&std::fs::read(home.join("standin.json")).unwrap()).unwrap();
    let counter = home.join("standin-count");
    let run: usize = std::fs::read_to_string(&counter).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
    std::fs::write(&counter, (run + 1).to_string()).unwrap();
    let log = |entry: Value| {
        let mut entry = entry.as_object().unwrap().clone();
        entry.insert("run".into(), json!(run));
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(home.join("standin-log.jsonl"))
            .unwrap();
        let line = json::dumps(&Json::Object(entry), Dump { sort_keys: true, ..Dump::DEFAULT });
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    log(json!({"argv": arguments}));
    for (flag, key) in [("--system-prompt-file", "system"), ("--resume", "history")] {
        if let Some(position) = arguments.iter().position(|argument| argument == flag) {
            let text = String::from_utf8(std::fs::read(&arguments[position + 1]).unwrap()).unwrap();
            log(json!({ key: text }));
        }
    }
    log(json!({"env": {"ENABLE_TOOL_SEARCH": std::env::var("ENABLE_TOOL_SEARCH").ok()}}));
    let session = arguments
        .iter()
        .position(|argument| argument == "--session-id")
        .map(|position| arguments[position + 1].clone());
    let mut received = 0;
    let mut prompt = Json::Null;
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    let mut read_line = |received: &mut usize, prompt: &mut Json| -> bool {
        let mut line = String::new();
        if lines.read_line(&mut line).unwrap_or(0) == 0 {
            return false;
        }
        let message = json::loads(&line).unwrap();
        *received += 1;
        log(json!({"stdin": message}));
        if message.get("type").and_then(Json::as_str) == Some("user") {
            *prompt = message.get("message").cloned().unwrap_or(Json::Null);
        }
        true
    };
    let empty = Vec::new();
    let items = script["runs"].as_array().unwrap().get(run).and_then(Value::as_array).unwrap_or(&empty);
    let stdout = std::io::stdout();
    for item in items {
        if let Some(count) = item.get("await").and_then(Value::as_u64) {
            while (received as u64) < count {
                if !read_line(&mut received, &mut prompt) {
                    break;
                }
            }
        } else if let Some(event) = item.get("emit") {
            let mut out = stdout.lock();
            out.write_all(format!("{}\n", json::dumps(event, Dump::DEFAULT)).as_bytes()).unwrap();
            out.flush().unwrap();
        } else if let Some(rows) = item.get("session").and_then(Value::as_array) {
            let folder = PathBuf::from(std::env::var_os("CLAUDE_CONFIG_DIR").unwrap())
                .join("projects")
                .join("standin");
            std::fs::create_dir_all(&folder).unwrap();
            let path = folder.join(format!("{}.jsonl", session.as_deref().unwrap()));
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path).unwrap();
            for row in rows {
                let row =
                    if row == "$prompt" { json!({"type": "user", "message": prompt}) } else { row.clone() };
                file.write_all(format!("{}\n", json::dumps(&row, Dump::DEFAULT)).as_bytes()).unwrap();
            }
        } else if let Some(code) = item.get("exit").and_then(Value::as_i64) {
            stdout.lock().flush().unwrap();
            return code as i32;
        }
    }
    while read_line(&mut received, &mut prompt) {}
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
        "anthropic_content": response.anthropic_content,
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
        "anthropic_content": chunk.anthropic_content,
    })
}

fn files(home: &Path) -> Vec<String> {
    fn walk(root: &Path, folder: &Path, out: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let relative = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                if !["standin.json", "standin-count", "standin-log.jsonl"].contains(&name.as_str())
                    && !relative.starts_with("install/")
                {
                    out.push(relative);
                }
            }
        }
    }
    let mut out = Vec::new();
    walk(home, home, &mut out);
    out.sort();
    out
}

/// Replace the home's path with `<home>`, and on Linux and macOS write separators as `/` on both
/// sides (the vectors are made on Windows).
fn normalise(value: &Value, home: &str) -> Value {
    let escaped = serde_json::to_string(home).unwrap();
    let escaped = &escaped[1..escaped.len() - 1];
    match value {
        Value::String(text) => {
            let text = text.replace(escaped, "<home>").replace(home, "<home>");
            Value::String(if cfg!(windows) { text } else { text.replace("\\\\", "/").replace('\\', "/") })
        }
        Value::Array(items) => Value::Array(items.iter().map(|item| normalise(item, home)).collect()),
        Value::Object(map) => {
            Value::Object(map.iter().map(|(key, item)| (key.clone(), normalise(item, home))).collect())
        }
        other => other.clone(),
    }
}

/// Every `tools/list` Sylvia answers declares Claude Code's `anthropic/maxResultSizeChars` at its
/// maximum; the recorded vectors predate the key. Checks the key on each tool listed in `log`
/// (the stand-in's stdin), removes it so the rest compares with the record, and returns how many
/// lists there were.
fn listed_result_size(log: &mut Value) -> usize {
    let mut lists = 0;
    for entry in log.as_array_mut().unwrap() {
        let Some(tools) = entry
            .pointer_mut("/stdin/response/response/mcp_response/result/tools")
            .and_then(Value::as_array_mut)
        else {
            continue;
        };
        lists += 1;
        for tool in tools {
            let emptied = {
                let meta =
                    tool.get_mut("_meta").and_then(Value::as_object_mut).expect("a listed tool has _meta");
                assert_eq!(
                    meta.remove(transcript::MAX_RESULT_SIZE),
                    Some(json!(transcript::MAX_RESULT_SIZE_CHARS)),
                    "a listed tool declares its result size"
                );
                meta.is_empty()
            };
            if emptied {
                tool.as_object_mut().unwrap().remove("_meta");
            }
        }
    }
    lists
}

/// How many `tools/list` answers a recorded stdin log holds.
fn tool_lists(log: &Value) -> usize {
    log.as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry.pointer("/stdin/response/response/mcp_response/result/tools").is_some())
        .count()
}

fn dumps(value: &Value) -> String {
    json::dumps(value, Dump::DEFAULT)
}

fn sorted(value: &Value) -> String {
    json::dumps(value, Dump { sort_keys: true, ..Dump::DEFAULT })
}

/// The case's figures on the model (`before`, and `after` as the header explains).
fn configure(model: &mut ModelInfo, fields: &Value) {
    let Some(fields) = fields.as_object() else { return };
    for (field, value) in fields {
        match field.as_str() {
            "context_window" => model.context_window = value.as_i64(),
            "context_window_source" => model.context_window_source = value.as_str().unwrap().into(),
            "configured_context_window" => model.configured_context_window = value.as_i64(),
            "runtime_context_window" => model.runtime_context_window = value.as_i64(),
            "runtime_context_source" => model.runtime_context_source = value.as_str().unwrap().into(),
            "runtime_context_observed_at" => {
                model.runtime_context_observed_at = value.as_str().map(Into::into)
            }
            other => panic!("no model field {other} in this harness"),
        }
    }
}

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
    })
}

async fn run_case(case: &Value, now: &str) -> Vec<String> {
    let name = case["name"].as_str().unwrap();
    let home = resolve_path(&folder(name)).join("claude-runtime");
    std::fs::create_dir_all(&home).unwrap();
    if case["no_runtime"] != json!(true) {
        let install = home.join("install").join("2.1.322");
        std::fs::create_dir_all(&install).unwrap();
        std::fs::copy(std::env::current_exe().unwrap(), install.join(process::executable_name())).unwrap();
    }
    std::fs::write(home.join("standin.json"), json!({"runs": case["runs"]}).to_string()).unwrap();
    let wire = case["model"].as_str().unwrap();
    let mut model = ModelInfo::new(
        format!("claude-runtime/{wire}"),
        "Claude",
        "Claude",
        "claude_runtime",
        "subscription",
    );
    model.transport = transport::CLAUDE_CODE.into();
    model.provider_model_id = wire.into();
    model.max_output_tokens = None;
    configure(&mut model, &case["before"]);
    let after = case.get("after").is_some_and(Value::is_object);
    configure(&mut model, &case["after"]);
    let mut counter = 0u128;
    let clock = now.to_owned();
    let provider = ClaudeProvider::new(&home, model).with_ids(
        Box::new(move || {
            counter += 1;
            counter.to_be_bytes()
        }),
        Box::new(move || clock.clone()),
    );
    let mut differences = Vec::new();
    let initial = figures(provider.model_info().unwrap());
    if !after && dumps(&initial) != dumps(&case["initial"]) {
        differences.push(format!(
            "figures after construction: {} / Python {}",
            dumps(&initial),
            dumps(&case["initial"])
        ));
    }
    let recorder = Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let mut results = Vec::new();
    for spec in case["steps"].as_array().unwrap() {
        let request = ProviderRequest {
            messages: spec["messages"].as_array().unwrap().clone(),
            tools: spec["tools"].as_array().cloned(),
            stream: false,
            timeout: spec["timeout"].as_f64().unwrap(),
            options: JsonMap::new(),
        };
        let mut record = json!({"chunks": [], "response": null, "error": null});
        if spec["operation"] == "generate" {
            match provider.generate(request).await {
                Ok(response) => record["response"] = response_view(&response),
                Err(failure) => record["error"] = json!([failure.kind.class_name(), failure.message]),
            }
        } else {
            let mut stream = provider.generate_stream(request);
            let mut chunks = Vec::new();
            while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                match item {
                    Ok(chunk) => chunks.push(chunk_view(&chunk)),
                    Err(failure) => record["error"] = json!([failure.kind.class_name(), failure.message]),
                }
            }
            record["chunks"] = Value::Array(chunks);
        }
        record["kept"] = json!(sylvia_provider::claude::process::kept_processes().len());
        record["figures"] = figures(provider.model_info().unwrap());
        results.push(record);
    }
    provider.close().await;
    let log_text = std::fs::read_to_string(home.join("standin-log.jsonl")).unwrap_or_default();
    let log: Vec<Value> = log_text.lines().map(|line| serde_json::from_str(line).unwrap()).collect();
    let home_text = home.to_string_lossy().into_owned();
    let mut ours = normalise(
        &json!({"results": results, "audits": *recorder.events.lock().unwrap(), "log": log}),
        &home_text,
    );
    let mut theirs = normalise(
        &json!({"results": case["results"], "audits": case["audits"], "log": case["log"]}),
        "\u{0}",
    );
    if !cfg!(windows) {
        // `write_text` wrote the per-step transcript with Windows line endings.
        for entry in theirs["log"].as_array_mut().unwrap() {
            if let Some(Value::String(history)) = entry.get_mut("history") {
                *history = history.replace("\r\n", "\n");
            }
        }
    }
    let listed = listed_result_size(&mut ours["log"]);
    assert_eq!(listed, tool_lists(&theirs["log"]), "{name}: tools/list answers");
    let (ours_results, theirs_results) =
        (ours["results"].as_array().unwrap(), theirs["results"].as_array().unwrap());
    if ours_results.len() != theirs_results.len() {
        differences.push(format!("{} steps, Python {}", ours_results.len(), theirs_results.len()));
    }
    for (index, (a, b)) in ours_results.iter().zip(theirs_results).enumerate() {
        for key in ["error", "chunks", "response", "kept", "figures"] {
            if dumps(&a[key]) != dumps(&b[key]) {
                differences.push(format!(
                    "step {index} {key}: {} / Python {}",
                    dumps(&a[key]),
                    dumps(&b[key])
                ));
            }
        }
    }
    if dumps(&ours["audits"]) != dumps(&theirs["audits"]) {
        differences.push(format!("audits: {} / Python {}", dumps(&ours["audits"]), dumps(&theirs["audits"])));
    }
    let (our_log, their_log) = (ours["log"].as_array().unwrap(), theirs["log"].as_array().unwrap());
    if our_log.len() != their_log.len() || our_log.iter().zip(their_log).any(|(a, b)| sorted(a) != sorted(b))
    {
        let first = our_log.iter().zip(their_log).position(|(a, b)| sorted(a) != sorted(b));
        differences.push(format!(
            "stand-in log ({} lines, Python {}), first difference at {first:?}: {:?} / Python {:?}",
            our_log.len(),
            their_log.len(),
            first.map(|at| sorted(&our_log[at])),
            first.map(|at| sorted(&their_log[at]))
        ));
    }
    if json!(files(&home)) != case["files"] {
        differences.push(format!("files: {:?} / Python {}", files(&home), case["files"]));
    }
    let _ = std::fs::remove_dir_all(home.parent().unwrap());
    differences.into_iter().map(|difference| format!("{name}: {difference}")).collect()
}

fn run_cases() -> Vec<String> {
    let vectors = vectors();
    let now = vectors["now"].as_str().unwrap().to_owned();
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let mut failures = Vec::new();
    for case in vectors["cases"].as_array().unwrap() {
        let found = runtime.block_on(run_case(case, &now));
        println!(
            "case {} ... {}",
            case["name"].as_str().unwrap(),
            if found.is_empty() { "ok" } else { "DIFFERENT" }
        );
        failures.extend(found);
    }
    failures
}

// ── prepare_request and native_environment ──────────────────────────────────────────────

fn prepare_cases(vectors: &Value) -> Vec<String> {
    let now = vectors["now"].as_str().unwrap();
    let workspace = Path::new(vectors["workspace"].as_str().unwrap());
    let mut failures = Vec::new();
    for case in vectors["prepare"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let mut counter = 0u128;
        let mut uuid4 = || {
            counter += 1;
            counter.to_be_bytes()
        };
        let clock = || now.to_owned();
        let mut ids = RecordIds { uuid4: &mut uuid4, now: &clock };
        let tools = case["tools"].as_array().cloned();
        let ours = transcript::prepare_request(
            case["messages"].as_array().unwrap(),
            tools.as_deref(),
            "opus",
            workspace,
            None,
            &mut ids,
        );
        let found = match ours {
            Ok(prepared) => json!({"system": prepared.system, "records": prepared.records,
                                   "prompt": prepared.prompt, "native_tools": prepared.native_tools}),
            Err(ChatError::Provider(error)) => json!({"error": [error.kind.class_name(), error.message]}),
            Err(ChatError::Malformed(error)) => json!({"error": ["Malformed", error.0]}),
        };
        let expected = match case.get("error") {
            Some(error) => json!({"error": error}),
            None => json!({"system": case["system"], "records": case["records"], "prompt": case["prompt"],
                           "native_tools": case["native_tools"]}),
        };
        // Differences rows VPR3 and VPR4 (#628): a value Python wrote with `str()`/`repr()` is JSON.
        if dumps(&found) != dumps(&expected)
            && dumps(&found) != dumps(&py_literal::strings_as_sylvia_text(&expected))
        {
            failures.push(format!("prepare {name}: {} / Python {}", dumps(&found), dumps(&expected)));
        }
    }
    failures
}

fn pairs(value: &Value) -> Vec<(OsString, OsString)> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| (OsString::from(pair[0].as_str().unwrap()), OsString::from(pair[1].as_str().unwrap())))
        .collect()
}

fn environment_cases(vectors: &Value) -> Vec<String> {
    let mut failures = Vec::new();
    for case in vectors["environments"].as_array().unwrap() {
        let platform =
            Platform { linux: case["linux"].as_bool().unwrap(), windows: case["windows"].as_bool().unwrap() };
        let ours = process::native_environment_for(
            &pairs(&case["environ"]),
            OsString::from(case["home"].as_str().unwrap()).as_os_str(),
            case["separator"].as_str().unwrap(),
            platform,
        );
        if ours != pairs(&case["environment"]) {
            failures.push(format!(
                "native environment {}: {ours:?} / Python {}",
                case["name"], case["environment"]
            ));
        }
    }
    failures
}

/// Whether a process is still running, by its id (`tasklist` or `kill -0`).
fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        let listed = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH"])
            .output()
            .map(|output| String::from_utf8_lossy(&output.stdout).into_owned())
            .unwrap_or_default();
        listed.split_whitespace().any(|word| word == pid.to_string())
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|status| status.success())
    }
}

/// `test_owned_process_cancellation_does_not_touch_unrelated_process`: closing a connection
/// (twice) collects its own process and leaves another process of the same program running.
fn owned_process_check() -> Vec<String> {
    let me = std::env::current_exe().unwrap();
    let work = folder("owned");
    let marker = work.join("connection.pid");
    let mut other = std::process::Command::new(&me).arg("--sleep").spawn().unwrap();
    let connection = process::ClaudeConnection::new(
        &me,
        &work,
        vec![OsString::from("--sleep"), marker.clone().into_os_string()],
        std::env::vars_os().collect(),
    );
    connection.start().unwrap();
    // The child creates the file and then writes its id, so wait until it reads as one.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let pid: u32 = loop {
        let written = std::fs::read_to_string(&marker).ok().and_then(|text| text.trim().parse().ok());
        match written {
            Some(pid) => break pid,
            None if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            None => panic!("the connection's process wrote no id to {} within 20 s", marker.display()),
        }
    };
    assert!(alive(pid), "the connection's process is visible before it is closed");
    connection.close();
    connection.close();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while alive(pid) && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let mut failures = Vec::new();
    if alive(pid) {
        failures.push("owned process: the connection's process still runs after close".into());
    }
    if other.try_wait().unwrap().is_some() {
        failures.push("owned process: closing a connection ended an unrelated process".into());
    }
    let _ = other.kill();
    let _ = other.wait();
    let _ = std::fs::remove_dir_all(&work);
    failures
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.len() == 2 && arguments[1] == "--version" {
        println!("2.1.322 (Claude Code)");
        return;
    }
    // A process that only waits (for the owned-process check), writing its id when asked.
    if arguments.get(1).map(String::as_str) == Some("--sleep") {
        if let Some(marker) = arguments.get(2) {
            // Written beside it and renamed into place, so the file never holds part of the id.
            let partial = format!("{marker}.partial");
            std::fs::write(&partial, std::process::id().to_string()).unwrap();
            std::fs::rename(&partial, marker).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_secs(60));
        return;
    }
    if arguments.iter().any(|argument| argument == "--print") {
        std::process::exit(stand_in(&arguments[1..]));
    }
    if arguments.get(1).map(String::as_str) == Some("--cases") {
        let failures = run_cases();
        if !failures.is_empty() {
            eprintln!("{} differences:\n{}", failures.len(), failures.join("\n"));
            std::process::exit(1);
        }
        return;
    }
    if arguments.iter().any(|argument| argument == "--list") {
        println!("audit_claude_vectors: test");
        return;
    }
    let vectors = vectors();
    let mut failures = prepare_cases(&vectors);
    failures.extend(environment_cases(&vectors));
    failures.extend(owned_process_check());
    let me = std::env::current_exe().unwrap();
    let status = std::process::Command::new(&me)
        .arg("--cases")
        .env("SYLVIA_CLAUDE_PROCESS", "per-step")
        .status()
        .unwrap();
    if !status.success() {
        failures.push("the provider cases differ (above)".into());
    }
    if !failures.is_empty() {
        eprintln!("{}", failures.join("\n"));
        std::process::exit(1);
    }
    println!("\ntest result: ok. ClaudeProvider matches Python in the audit's cases");
}
