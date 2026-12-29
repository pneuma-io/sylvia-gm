//! `ClaudeProvider` riding out Claude Code's connection failures: a scripted Claude Code that
//! reports a failure on some launches and then answers.
//!
//! This test runs without libtest's harness because it is also the stand-in Claude Code: copied
//! into each case's runtime home as `claude`, it plays the home's `standin.json`, one list of
//! items per launch, counting its launches in a file. The kept-process case runs in a child run
//! of this binary, since the provider reads its process switch from the environment.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_base::json::{self, Dump};
use sylvia_provider::claude::process;
use sylvia_provider::claude::transcript::{with_native_route, NativeRoute};
use sylvia_provider::claude::{AttemptTime, ClaudeProvider};
use sylvia_provider::error::UsedAllowance;
use sylvia_provider::hooks::{HookContext, ProviderHook};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::retry::{with_retry_notice, RetryReason, RetrySleep, UNREACHABLE_GAP_SECONDS};
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

const MODEL: &str = "claude-opus-5-5";

// ── The stand-in Claude Code ─────────────────────────────────────────────────────────────

/// Plays this launch's items: `await` reads Sylvia's lines up to a count, `emit` writes an
/// event, `session` writes the CLI's session records, `exit` ends the process. After its items
/// it reads until Sylvia closes it.
fn stand_in(arguments: &[String]) -> i32 {
    let home = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let script: Value = serde_json::from_slice(&std::fs::read(home.join("standin.json")).unwrap()).unwrap();
    let counter = home.join("standin-count");
    let launch: usize =
        std::fs::read_to_string(&counter).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
    std::fs::write(&counter, (launch + 1).to_string()).unwrap();
    let mut pids =
        std::fs::OpenOptions::new().create(true).append(true).open(home.join("standin-pids")).unwrap();
    writeln!(pids, "{}", std::process::id()).unwrap();
    let session = arguments
        .iter()
        .position(|argument| argument == "--session-id")
        .map(|position| arguments[position + 1].clone());
    let stdin = std::io::stdin();
    let mut lines = stdin.lock();
    let mut received = 0u64;
    let mut prompt = Value::Null;
    let mut read_line = |received: &mut u64, prompt: &mut Value| -> bool {
        let mut line = String::new();
        if lines.read_line(&mut line).unwrap_or(0) == 0 {
            return false;
        }
        *received += 1;
        let message: Value = serde_json::from_str(&line).unwrap();
        if message["type"] == "user" {
            *prompt = message["message"].clone();
        }
        true
    };
    let launches = script["launches"].as_array().unwrap();
    // A script shorter than the launches repeats its last launch.
    let items = launches.get(launch).or(launches.last()).and_then(Value::as_array).unwrap();
    let stdout = std::io::stdout();
    for item in items {
        if let Some(count) = item.get("await").and_then(Value::as_u64) {
            while received < count {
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
            return code as i32;
        }
    }
    while read_line(&mut received, &mut prompt) {}
    0
}

// ── Scripts ──────────────────────────────────────────────────────────────────────────────

fn emit(event: Value) -> Value {
    json!({ "emit": event })
}

/// The start of a launch without Sylvia tools: Sylvia's `initialize` and prompt, then `init`.
fn start() -> Vec<Value> {
    vec![json!({"await": 2}), emit(json!({"type": "system", "subtype": "init", "model": MODEL, "tools": []}))]
}

/// Claude Code waiting to retry its own request, as 2.1.346 reports it.
fn api_retry(attempt: u32, status: Value) -> Value {
    emit(json!({
        "type": "system", "subtype": "api_retry", "attempt": attempt, "max_retries": 10,
        "retry_delay_ms": 500, "error_status": status, "error": "unknown",
    }))
}

/// Claude Code giving up, as 2.1.346 ends a step: a synthetic message, then a failed result.
fn gives_up(said: &str, status: Value) -> Vec<Value> {
    vec![
        emit(json!({
            "type": "assistant",
            "message": {"model": "<synthetic>", "content": [{"type": "text", "text": said}]},
        })),
        emit(json!({
            "type": "result", "subtype": "success", "is_error": true, "api_error_status": status,
            "result": said,
        })),
    ]
}

/// The reply's text as Claude Code streams it.
fn says(text: &str, message: &str) -> Vec<Value> {
    vec![
        emit(
            json!({"type": "stream_event", "event": {"type": "message_start", "message": {"id": message, "model": MODEL, "usage": {"input_tokens": 10}}}}),
        ),
        emit(
            json!({"type": "stream_event", "event": {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}}),
        ),
        emit(
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}}),
        ),
    ]
}

/// A launch that answers `text`.
fn answers(text: &str) -> Vec<Value> {
    let mut items = start();
    items.extend(says(text, "msg_1"));
    items.extend(finished());
    items
}

fn finished() -> Vec<Value> {
    vec![
        emit(json!({"type": "stream_event", "event": {"type": "content_block_stop", "index": 0}})),
        emit(
            json!({"type": "stream_event", "event": {"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 4}}}),
        ),
        emit(json!({"type": "stream_event", "event": {"type": "message_stop"}})),
        emit(
            json!({"type": "result", "subtype": "success", "is_error": false, "usage": {"input_tokens": 10, "output_tokens": 4}}),
        ),
    ]
}

/// A launch whose own retries end in `said`, after `retries` `api_retry` events.
fn fails(said: &str, retries: u32) -> Vec<Value> {
    let mut items = start();
    items.extend((1..=retries).map(|attempt| api_retry(attempt, Value::Null)));
    items.extend(gives_up(said, Value::Null));
    items
}

const OFFLINE: &str = "API Error: Can't reach the API server — check your internet or DNS (ENOTFOUND)";
const REFUSED: &str = "API Error: Connection refused — a firewall or proxy may be blocking it (ECONNREFUSED)";
const SILENT: &str = "Request timed out. If the API is slow to answer, or a proxy or gateway holds responses, set API_TIMEOUT_MS above 4000.";
const LOST: &str = "Claude couldn't reach its service. Saved work is kept.";
const ANSWER: &str = "The door opens.";

// ── The provider runs ────────────────────────────────────────────────────────────────────

#[derive(Default)]
struct Recorder {
    audits: Mutex<Vec<Value>>,
}

impl ProviderHook for Recorder {
    fn name(&self) -> &str {
        "Recorder"
    }

    fn on_request<'a>(&'a self, context: &'a HookContext) -> BoxFuture<'a, Result<(), String>> {
        Box::pin(async move {
            self.audits.lock().unwrap().push(serde_json::to_value(&context.request_json).unwrap());
            Ok(())
        })
    }
}

/// A runtime home whose Claude Code is this binary, playing `launches`.
struct Home {
    root: PathBuf,
    home: PathBuf,
}

impl Home {
    fn new(name: &str, launches: Vec<Vec<Value>>) -> Self {
        let root = std::env::temp_dir().join(format!("sylvia-claude-retry-{}-{name}", std::process::id()));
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

    /// A home with no Claude Code installed.
    fn empty(name: &str) -> Self {
        let home = Self::new(name, Vec::new());
        std::fs::remove_dir_all(home.home.join("install")).unwrap();
        home
    }

    fn launches(&self) -> usize {
        std::fs::read_to_string(self.home.join("standin-count"))
            .ok()
            .and_then(|text| text.parse().ok())
            .unwrap_or(0)
    }

    fn pids(&self) -> Vec<u32> {
        let text = std::fs::read_to_string(self.home.join("standin-pids")).unwrap_or_default();
        text.lines().map(|line| line.parse().unwrap()).collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\""))
    } else {
        std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .status()
            .is_ok_and(|status| status.success())
    }
}

/// Every Claude Code the request started has gone.
fn none_alive(home: &Home) {
    for pid in home.pids() {
        let gone = (0..50).any(|_| {
            let gone = !alive(pid);
            if !gone {
                std::thread::sleep(Duration::from_millis(100));
            }
            gone
        });
        assert!(gone, "Claude Code {pid} is still running");
    }
}

/// What the provider did with one request.
#[derive(Default)]
struct Run {
    texts: Vec<String>,
    /// The final error as `[class, message, local_runtime]`.
    error: Option<(String, String, bool)>,
    /// The allowance the error says is used up.
    allowance: Option<UsedAllowance>,
    waits: Vec<f64>,
    notices: Vec<Option<RetryReason>>,
    audits: Vec<Value>,
}

impl Run {
    /// The `claude/runtime_error` audits' params.
    fn runtime_errors(&self) -> Vec<Value> {
        self.audits
            .iter()
            .filter(|audit| audit["method"] == "claude/runtime_error")
            .map(|audit| audit["params"].clone())
            .collect()
    }
}

fn model() -> ModelInfo {
    let mut model =
        ModelInfo::new(format!("claude_runtime/{MODEL}"), "Opus", "Claude", "claude_runtime", "subscription");
    model.transport = transport::CLAUDE_CODE.into();
    model.max_output_tokens = None;
    model
}

/// The provider for `home`, its waits recorded and not slept, each attempt counted as
/// `attempt_seconds` when given.
fn provider(home: &Home, waits: &Arc<Mutex<Vec<f64>>>, attempt_seconds: Option<f64>) -> ClaudeProvider {
    let recorded = Arc::clone(waits);
    let sleep: RetrySleep = Arc::new(move |seconds| {
        recorded.lock().unwrap().push(seconds);
        Box::pin(async {})
    });
    let attempt_time: AttemptTime = Arc::new(move |seconds| attempt_seconds.unwrap_or(seconds));
    ClaudeProvider::new(&home.home, model()).with_retries(RetryConfig::default(), sleep, attempt_time)
}

fn messages(more: bool) -> Vec<Value> {
    let mut messages = vec![
        json!({"role": "system", "content": "You are the GM."}),
        json!({"role": "user", "content": "I open the door."}),
    ];
    if more {
        messages.push(json!({"role": "assistant", "content": "It creaks."}));
        messages.push(json!({"role": "user", "content": "I step inside."}));
    }
    messages
}

fn request(more: bool) -> ProviderRequest {
    ProviderRequest {
        messages: messages(more),
        tools: None,
        stream: true,
        timeout: 20.0,
        options: Default::default(),
    }
}

/// One request on `provider`, inside a retry notice as the session loop sends it.
async fn request_on(provider: &ClaudeProvider, request: ProviderRequest, route: Option<NativeRoute>) -> Run {
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let mut allowance = None;
    let (texts, error) = with_retry_notice(
        Arc::new(move |wait| seen.lock().unwrap().push(wait.map(|wait| wait.reason))),
        with_native_route(route, async {
            let mut texts = Vec::new();
            let mut error = None;
            let mut stream = provider.generate_stream(request);
            while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                match item {
                    Ok(chunk) if !chunk.content.is_empty() => texts.push(chunk.content),
                    Ok(_) => {}
                    Err(failure) => {
                        allowance = failure.allowance;
                        error = Some((
                            failure.kind.class_name().to_owned(),
                            failure.message.clone(),
                            failure.local_runtime,
                        ))
                    }
                }
            }
            (texts, error)
        }),
    )
    .await;
    let notices = notices.lock().unwrap().clone();
    Run { texts, error, allowance, notices, ..Run::default() }
}

/// One request against `home`'s script.
async fn play(home: &Home, attempt_seconds: Option<f64>) -> Run {
    let waits = Arc::new(Mutex::new(Vec::new()));
    let provider = provider(home, &waits, attempt_seconds);
    let recorder = Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let mut run = request_on(&provider, request(false), None).await;
    provider.close().await;
    run.waits = waits.lock().unwrap().clone();
    run.audits = recorder.audits.lock().unwrap().clone();
    none_alive(home);
    run
}

fn failed(class: &str, message: &str) -> Option<(String, String, bool)> {
    Some((class.to_owned(), message.to_owned(), false))
}

use RetryReason::{Failed, RateLimited, Unreachable};

// ── Cases ────────────────────────────────────────────────────────────────────────────────

/// Claude Code cannot reach its service on three launches, retrying itself on each, and then
/// the network is back. The turn completes with only the last launch's reply; the player saw
/// Claude Code's own waits and Sylvia's, and none is left when the turn ends.
async fn an_outage_is_ridden_out() {
    let mut launches = vec![fails(OFFLINE, 2); 3];
    launches.push(answers(ANSWER));
    let home = Home::new("outage", launches);
    let run = play(&home, None).await;
    assert_eq!(run.texts, [ANSWER]);
    assert_eq!(run.error, None);
    assert_eq!(home.launches(), 4);
    assert_eq!(run.waits.len(), 3);
    assert!(run.waits.iter().all(|wait| *wait <= UNREACHABLE_GAP_SECONDS), "{:?}", run.waits);
    let mut expected = Vec::new();
    for _ in 0..3 {
        expected.extend([Some(Failed), Some(Failed), None, Some(Unreachable)]);
    }
    expected.push(None);
    assert_eq!(run.notices, expected);
    let errors = run.runtime_errors();
    assert_eq!(errors.len(), 3);
    for (index, error) in errors.iter().enumerate() {
        assert_eq!(
            *error,
            json!({"attempt": index + 1, "failure": "connection_lost", "runtime_error": OFFLINE, "retry": true})
        );
    }
    println!("case an-outage-is-ridden-out ... ok");
}

/// A refused connection takes the ordinary backoff, and a 429 in Claude Code's own retries
/// shows as the service asking Sylvia to slow down.
async fn a_refused_connection_backs_off() {
    let mut first = start();
    first.push(api_retry(1, json!(429)));
    first.extend(gives_up(REFUSED, Value::Null));
    let home = Home::new("refused", vec![first, fails(REFUSED, 0), answers(ANSWER)]);
    let run = play(&home, None).await;
    assert_eq!(run.texts, [ANSWER]);
    assert_eq!(home.launches(), 3);
    assert!((2.0..2.5).contains(&run.waits[0]) && (4.0..5.0).contains(&run.waits[1]), "{:?}", run.waits);
    assert_eq!(run.notices, [Some(RateLimited), None, Some(Failed), Some(Failed), None]);
    println!("case a-refused-connection-backs-off ... ok");
}

/// A busy service, by its status or by Anthropic's name for it: Claude Code's own waits
/// and Sylvia's show as the service asking Sylvia to slow down. One that stays busy ends the
/// request after the ten retries.
async fn a_busy_service_is_waited_for() {
    const NAMED: &str =
        r#"API Error: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
    let busy = |said: &str, status: Value| {
        let mut launch = start();
        launch.push(api_retry(1, json!(529)));
        launch.extend(gives_up(said, status));
        launch
    };
    let mut launches: Vec<_> =
        [529, 503, 502].iter().map(|status| busy("API Error", json!(status))).collect();
    launches.extend([busy(NAMED, Value::Null), answers(ANSWER)]);
    let home = Home::new("busy", launches);
    let run = play(&home, None).await;
    assert_eq!((run.texts.as_slice(), &run.error), ([ANSWER.to_owned()].as_slice(), &None));
    assert_eq!((home.launches(), run.waits.len()), (5, 4));
    let mut expected = [Some(RateLimited), None, Some(RateLimited)].repeat(4);
    expected.push(None);
    assert_eq!(run.notices, expected);
    assert!(run.runtime_errors().iter().all(|error| error["retry"] == true));

    let home = Home::new("stays-busy", vec![busy("API Error", json!(529))]);
    let run = play(&home, None).await;
    assert_eq!(
        run.error,
        failed("ProviderUnavailableError", "Claude's service is busy. Saved work is kept.")
    );
    assert_eq!((home.launches(), run.waits.len()), (11, 10));
    assert_eq!(run.notices.last(), Some(&None));
    println!("case a-busy-service-is-waited-for ... ok");
}

/// Claude Code's timeouts are retried three times; the fourth ends the request.
async fn timeouts_are_retried_three_times() {
    let home = Home::new("timeouts", vec![fails(SILENT, 0); 5]);
    let run = play(&home, None).await;
    assert_eq!(run.error, failed("ProviderTimeoutError", "Claude's request timed out. Saved work is kept."));
    assert_eq!((home.launches(), run.waits.len()), (4, 3));
    assert_eq!(run.notices.last(), Some(&None));
    let errors = run.runtime_errors();
    assert_eq!(
        errors.iter().map(|error| error["retry"].clone()).collect::<Vec<_>>(),
        [true, true, true, false]
    );
    assert!(errors.iter().all(|error| error["failure"] == "timeout"));
    println!("case timeouts-are-retried-three-times ... ok");
}

/// Ten retries, then the request ends with Sylvia's sentence for the failure.
async fn a_longer_failure_ends_after_ten_retries() {
    let home = Home::new("ten-retries", vec![fails(REFUSED, 0)]);
    let run = play(&home, None).await;
    assert_eq!(run.error, failed("ProviderConnectionError", LOST));
    assert_eq!((home.launches(), run.waits.len()), (11, 10));
    assert!(run.texts.is_empty());
    assert_eq!(run.notices.last(), Some(&None));
    println!("case a-longer-failure-ends-after-ten-retries ... ok");
}

/// Claude Code spends long on its own retries inside each attempt: the hour holds for the whole
/// request, attempts included, whatever the failure.
async fn the_hour_holds_whatever_the_failure() {
    // Ordinary failures, 400 s an attempt: the hour ends the request before its ten retries.
    let home = Home::new("hour-ordinary", vec![fails(REFUSED, 0)]);
    let run = play(&home, Some(400.0)).await;
    assert_eq!(run.error, failed("ProviderConnectionError", LOST));
    assert_eq!((home.launches(), run.waits.len()), (9, 8));
    assert!(
        400.0 * 8.0 + run.waits.iter().sum::<f64>() < 3_600.0,
        "the last attempt started within the hour"
    );
    // An unreachable network, 300 s an attempt.
    let home = Home::new("hour-unreachable", vec![fails(OFFLINE, 0)]);
    let run = play(&home, Some(300.0)).await;
    assert_eq!(run.error.as_ref().map(|error| error.0.as_str()), Some("ProviderConnectionError"));
    let attempts = home.launches();
    assert_eq!(run.waits.len(), attempts - 1);
    let started_last = 300.0 * (attempts - 1) as f64 + run.waits.iter().sum::<f64>();
    assert!(started_last < 3_600.0 && started_last + 300.0 + 30.0 >= 3_600.0, "{started_last}");
    println!("case the-hour-holds-whatever-the-failure ... ok");
}

/// Part of the reply reached the caller before the failure: nothing is retried.
async fn a_failure_after_output_is_not_retried() {
    let mut launch = start();
    launch.extend(says("The do", "msg_1"));
    launch.extend(gives_up(OFFLINE, Value::Null));
    let home = Home::new("after-output", vec![launch, answers(ANSWER)]);
    let run = play(&home, None).await;
    assert_eq!(run.texts, ["The do"]);
    assert_eq!(run.error, failed("ProviderConnectionError", LOST));
    assert_eq!((home.launches(), run.waits.len()), (1, 0));
    assert_eq!(run.runtime_errors()[0]["retry"], false);
    println!("case a-failure-after-output-is-not-retried ... ok");
}

/// What waiting cannot fix is not retried, and leaves no notice behind.
async fn what_waiting_cannot_fix_is_not_retried() {
    let home = Home::empty("missing");
    let run = play(&home, None).await;
    let (class, _, local) = run.error.clone().unwrap();
    assert_eq!((class.as_str(), local), ("ProviderConnectionError", true));
    assert!(run.waits.is_empty() && run.notices.is_empty());
    for (name, said, status, class) in [
        ("sign-in", "API Error: 401 (ECONNRESET)", json!(401), "AuthenticationError"),
        ("allowance", "API Error: 429", json!(429), "RateLimitError"),
        ("too-long", "Prompt is too long", Value::Null, "TokenLimitError"),
        ("server", "API Error: 500 upstream (ECONNRESET)", json!(500), "ProviderError"),
        ("other", "Claude did not finish (ENOTFOUNDATION)", Value::Null, "ProviderError"),
    ] {
        let mut launch = start();
        launch.push(api_retry(1, Value::Null));
        launch.extend(gives_up(said, status));
        let home = Home::new(name, vec![launch, answers(ANSWER)]);
        let run = play(&home, None).await;
        assert_eq!(run.error.as_ref().map(|error| error.0.as_str()), Some(class), "{name}");
        assert_eq!((home.launches(), run.waits.len()), (1, 0), "{name}");
        assert_eq!(run.notices, [Some(Failed), None], "{name}");
        assert!(run.runtime_errors().is_empty(), "{name}");
    }
    // The account's used-up allowance, with the reset Claude Code gives when it gives one.
    for resets_at in [Some(1_800_000_000), None] {
        let mut info = json!({"status": "rejected"});
        if let Some(at) = resets_at {
            info["resetsAt"] = json!(at);
        }
        let mut launch = start();
        launch.push(json!({"emit": {"type": "rate_limit_event", "rate_limit_info": info}}));
        let home = Home::new("used-up", vec![launch, answers(ANSWER)]);
        let run = play(&home, None).await;
        assert_eq!(run.error.as_ref().map(|error| error.0.as_str()), Some("RateLimitError"));
        assert_eq!(run.allowance, Some(UsedAllowance { resets_at }));
        assert_eq!((home.launches(), run.waits.len()), (1, 0));
    }
    // A process that exits without a result is not a reported failure.
    let mut launch = start();
    launch.push(json!({"exit": 1}));
    let home = Home::new("exits", vec![launch, answers(ANSWER)]);
    let run = play(&home, None).await;
    assert_eq!(run.error.as_ref().map(|error| error.0.as_str()), Some("IncompleteProviderStreamError"));
    assert_eq!(home.launches(), 1);
    println!("case what-waiting-cannot-fix-is-not-retried ... ok");
}

/// What Claude Code said is kept in the audit without sign-in material or private data; the
/// player reads only Sylvia's sentence.
async fn the_runtime_text_is_scrubbed() {
    let said = "API Error: Can't reach https://proxy.example.test/v1?key=abc for player@example.com with Bearer sk-ant-0123456789abcdefghijkl (ENOTFOUND)";
    let home = Home::new("scrubbed", vec![fails(said, 0), answers(ANSWER)]);
    let run = play(&home, None).await;
    assert_eq!(run.texts, [ANSWER]);
    assert_eq!(
        run.runtime_errors()[0]["runtime_error"],
        "API Error: Can't reach https://proxy.example.test/v1?<redacted> for <email> with <redacted> <redacted> (ENOTFOUND)"
    );
    let everything = serde_json::to_string(&run.audits).unwrap();
    for private in ["player@example.com", "sk-ant-0123456789", "key=abc"] {
        assert!(!everything.contains(private), "{private}");
    }
    println!("case the-runtime-text-is-scrubbed ... ok");
}

/// Stop (the stream dropped) and close during a wait: no Claude Code starts after it, none is
/// left running, nothing reached the caller, and no "retrying" is left behind.
async fn stop_and_close_during_a_wait() {
    for closing in [false, true] {
        let home = Home::new(
            if closing { "close-during-wait" } else { "stop-during-wait" },
            vec![fails(OFFLINE, 1), answers(ANSWER)],
        );
        let provider = Arc::new(ClaudeProvider::new(&home.home, model()).with_retries(
            RetryConfig::default(),
            // A wait far longer than the test.
            Arc::new(|_| Box::pin(tokio::time::sleep(Duration::from_secs(3_600)))),
            Arc::new(|seconds| seconds),
        ));
        let waiting = Arc::new(tokio::sync::Notify::new());
        let told = Arc::clone(&waiting);
        let notices = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&notices);
        let streaming = Arc::clone(&provider);
        let chunks = Arc::new(Mutex::new(Vec::<String>::new()));
        let received = Arc::clone(&chunks);
        let task = tokio::spawn(with_retry_notice(
            Arc::new(move |wait| {
                let reason = wait.map(|wait| wait.reason);
                seen.lock().unwrap().push(reason);
                if reason == Some(Unreachable) {
                    told.notify_one();
                }
            }),
            async move {
                let mut stream = streaming.generate_stream(request(false));
                while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                    received.lock().unwrap().push(match item {
                        Ok(chunk) => chunk.content,
                        Err(error) => format!("error: {}", error.kind.class_name()),
                    });
                }
            },
        ));
        tokio::time::timeout(Duration::from_secs(60), waiting.notified())
            .await
            .expect("the request waits to retry");
        if closing {
            provider.close().await;
            tokio::time::timeout(Duration::from_secs(10), task).await.expect("the request ends").unwrap();
            assert_eq!(*chunks.lock().unwrap(), ["error: CancelledError"]);
        } else {
            task.abort();
            let _ = task.await;
            assert!(chunks.lock().unwrap().is_empty(), "nothing reached the caller");
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(home.launches(), 1, "no Claude Code starts after the stop");
        none_alive(&home);
        assert_eq!(*notices.lock().unwrap(), [Some(Failed), None, Some(Unreachable), None]);
        provider.close().await;
        println!("case {} ... ok", if closing { "close-during-a-wait" } else { "stop-during-a-wait" });
    }
}

/// A kept process whose next request fails as Claude Code cannot reach its service: the request
/// goes to a fresh process, as before, and that one is retried under the policy.
async fn a_kept_process_that_fails_goes_fresh_then_retries() {
    let mut first = start();
    first.extend(says("It creaks.", "msg_1"));
    first.push(json!({"session": ["$prompt", {"type": "api-request"}]}));
    first.extend(finished());
    // The next request's prompt, then the failure.
    first.push(json!({"await": 3}));
    first.extend(gives_up(OFFLINE, Value::Null));
    let mut last = start();
    last.extend(says("Inside.", "msg_2"));
    last.push(json!({"session": ["$prompt", {"type": "api-request"}]}));
    last.extend(finished());
    let home = Home::new("kept", vec![first, fails(OFFLINE, 0), last]);
    let waits = Arc::new(Mutex::new(Vec::new()));
    let provider = provider(&home, &waits, None);
    let recorder = Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let route = |entry_count, boundaries: Vec<usize>| NativeRoute {
        stable_count: 1,
        entry_count,
        boundaries,
        ..NativeRoute::default()
    };
    let run = request_on(&provider, request(false), Some(route(1, Vec::new()))).await;
    assert_eq!((run.texts.as_slice(), run.error.as_ref()), (["It creaks.".to_owned()].as_slice(), None));
    assert_eq!(process::kept_processes().len(), 1, "the first process is kept");
    let run = request_on(&provider, request(true), Some(route(3, vec![1]))).await;
    assert_eq!(run.texts, ["Inside."]);
    assert_eq!(run.error, None);
    assert_eq!(home.launches(), 3);
    assert_eq!(waits.lock().unwrap().len(), 1, "one wait, before the second fresh launch");
    let audits = recorder.audits.lock().unwrap().clone();
    let errors: Vec<Value> = audits
        .iter()
        .filter(|audit| audit["method"] == "claude/runtime_error")
        .map(|audit| audit["params"].clone())
        .collect();
    assert_eq!(errors.iter().map(|error| error["attempt"].clone()).collect::<Vec<_>>(), [1, 2]);
    assert!(errors.iter().all(|error| error["retry"] == true));
    let reuse: Vec<&Value> =
        audits.iter().filter(|audit| audit["method"] == "claude/process_reuse").collect();
    assert_eq!(reuse[1]["params"]["fresh_reason"], "runtime_error");
    assert_eq!(reuse[1]["params"]["retried_fresh"], true);
    provider.close().await;
    none_alive(&home);
    println!("case a-kept-process-that-fails-goes-fresh-then-retries ... ok");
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
        println!("claude_retry: test");
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    if arguments.get(1).map(String::as_str) == Some("--kept") {
        runtime.block_on(a_kept_process_that_fails_goes_fresh_then_retries());
        return;
    }
    runtime.block_on(async {
        an_outage_is_ridden_out().await;
        a_refused_connection_backs_off().await;
        a_busy_service_is_waited_for().await;
        timeouts_are_retried_three_times().await;
        a_longer_failure_ends_after_ten_retries().await;
        the_hour_holds_whatever_the_failure().await;
        a_failure_after_output_is_not_retried().await;
        what_waiting_cannot_fix_is_not_retried().await;
        the_runtime_text_is_scrubbed().await;
        stop_and_close_during_a_wait().await;
    });
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--kept")
        .env(process::PROCESS_SWITCH, process::PERSISTENT)
        .status()
        .unwrap();
    assert!(status.success(), "the kept-process case failed");
    println!("\ntest result: ok. ClaudeProvider retries Claude Code's connection failures");
}
