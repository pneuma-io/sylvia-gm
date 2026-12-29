//! A fresh ChatGPT runtime that fails before anything reaches the caller is started again
//! under the one retry policy, as the HTTP providers' streams are, and the wait is reported.
//!
//! This test runs without libtest's harness because it is also the scripted app-server: started
//! as `<this binary> app-server ...` in a runtime home's workspace, it plays `standin.json`'s
//! steps. Its position survives the process, so each runtime a retry starts goes on with the
//! script; each start appends the process id to `standin-pids`.

use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_provider::chatgpt::thread::close_all_kept_threads;
use sylvia_provider::chatgpt::{ChatGPTProvider, Reachability, RetrySleep};
use sylvia_provider::config::env::Environment;
use sylvia_provider::context_mode::{set_ledger_request, with_ledger_request_scope};
use sylvia_provider::error::UsedAllowance;
use sylvia_provider::hooks::{HookContext, ProviderHook};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::retry::{
    with_retry_notice, RetryReason, UNREACHABLE_GAP_SECONDS, UNREACHABLE_WINDOW_SECONDS,
};
use sylvia_provider::runtime_process::resolve_path;
use sylvia_provider::types::{transport, ModelInfo, RetryConfig};
use sylvia_provider::{Provider, ProviderRequest};

// ── The scripted app-server ──────────────────────────────────────────────────────────────

fn stand_in() -> i32 {
    let home = std::env::current_dir().unwrap().parent().unwrap().to_owned();
    let script: Value = serde_json::from_slice(&std::fs::read(home.join("standin.json")).unwrap()).unwrap();
    let steps = script["steps"].as_array().unwrap();
    let position_path = home.join("standin-position");
    let append = |name: &str, line: String| {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(home.join(name)).unwrap();
        file.write_all(format!("{line}\n").as_bytes()).unwrap();
    };
    append("standin-pids", std::process::id().to_string());
    let stdout = std::io::stdout();
    let write = |message: &Value| {
        let mut out = stdout.lock();
        out.write_all(format!("{message}\n").as_bytes()).unwrap();
        out.flush().unwrap();
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        let message: Value = serde_json::from_str(&line).unwrap();
        append("standin-log.jsonl", message.to_string());
        let Some(id) = message.get("id").cloned() else { continue };
        if message["method"] == json!("initialize") {
            write(&json!({"id": id, "result": {"userAgent": "standin"}}));
            continue;
        }
        let mut position: usize =
            std::fs::read_to_string(&position_path).ok().and_then(|text| text.parse().ok()).unwrap_or(0);
        let fallback = json!({"method": null, "error": {"message": "no step"}});
        let step = steps.get(position).unwrap_or(&fallback);
        position += 1;
        std::fs::write(&position_path, position.to_string()).unwrap();
        if step["method"] != message["method"] {
            append(
                "standin-log.jsonl",
                json!({"unexpected": message["method"], "step": position - 1}).to_string(),
            );
            write(&json!({"id": id, "error": {"message": "unexpected"}}));
        } else if step.get("drop") == Some(&json!(true)) {
            // The runtime goes away without replying.
            return 1;
        } else if let Some(error) = step.get("error") {
            write(&json!({"id": id, "error": error}));
        } else {
            write(&json!({"id": id, "result": step["result"]}));
        }
        for late in step.get("after").and_then(Value::as_array).into_iter().flatten() {
            write(late);
        }
    }
    0
}

// ── Script pieces ────────────────────────────────────────────────────────────────────────

fn account() -> Value {
    json!({"method": "account/read", "result": {"account": {"type": "chatgpt", "planType": "plus"}}})
}

/// `account/read` refused as Codex 0.177.3 refuses it with no network.
fn account_offline() -> Value {
    json!({"method": "account/read", "error": {"code": -32603, "message": "workspace routing discovery failed"}})
}

fn thread_start() -> Value {
    json!({"method": "thread/start", "result": {"thread": {"id": "th1"}, "model": "gpt-6-sol"}})
}

fn inject() -> Value {
    json!({"method": "thread/inject_items", "result": {}})
}

/// A turn that streams `text` and completes.
fn prose_turn(text: &str) -> Value {
    json!({"method": "turn/start", "result": {"turn": {"id": "tu1"}}, "after": [
        {"method": "item/agentMessage/delta", "params": {"threadId": "th1", "turnId": "tu1", "delta": text}},
        {"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "completed"}}},
    ]})
}

/// A turn whose connection to the service failed after Codex's own retries, after `deltas`.
fn turn_connection_failed(deltas: &[&str]) -> Value {
    let mut after: Vec<Value> = deltas
        .iter()
        .map(|delta| json!({"method": "item/agentMessage/delta", "params": {"threadId": "th1", "turnId": "tu1", "delta": delta}}))
        .collect();
    after.push(json!({"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "failed",
        "error": {"message": "stream disconnected before completion",
                  "codexErrorInfo": {"responseStreamConnectionFailed": {"httpStatusCode": null}}}}}}));
    json!({"method": "turn/start", "result": {"turn": {"id": "tu1"}}, "after": after})
}

/// A turn the service was too busy to answer, after `deltas`.
fn turn_overloaded(deltas: &[&str]) -> Value {
    let mut step = turn_connection_failed(deltas);
    let failed = step["after"].as_array_mut().unwrap().last_mut().unwrap();
    failed["params"]["turn"]["error"] = json!({"message": "busy", "codexErrorInfo": "serverOverloaded"});
    step
}

/// The steps of a turn that answers "The door opens."
fn success() -> Vec<Value> {
    vec![account(), thread_start(), inject(), prose_turn("The door opens.")]
}

// ── Running a request ────────────────────────────────────────────────────────────────────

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

/// A runtime home holding `steps`, with this binary as its runtime.
struct Home {
    root: PathBuf,
    home: PathBuf,
    executable: PathBuf,
}

impl Home {
    fn new(name: &str, steps: Vec<Value>) -> Self {
        let root = std::env::temp_dir().join(format!("sylvia-chatgpt-retry-{}-{name}", std::process::id()));
        if root.exists() {
            std::fs::remove_dir_all(&root)
                .unwrap_or_else(|error| panic!("cannot clear {}: {error}", root.display()));
        }
        let root = {
            std::fs::create_dir_all(&root).unwrap();
            resolve_path(&root)
        };
        let home = root.join("chatgpt-runtime");
        std::fs::create_dir_all(home.join("workspace")).unwrap();
        std::fs::write(home.join("standin.json"), json!({"steps": steps}).to_string()).unwrap();
        let runtime = root.join("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        let executable = runtime.join(if cfg!(windows) { "codex.exe" } else { "codex" });
        std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
        Self { root, home, executable }
    }

    fn pids(&self) -> Vec<u32> {
        let text = std::fs::read_to_string(self.home.join("standin-pids")).unwrap_or_default();
        text.lines().map(|line| line.parse().unwrap()).collect()
    }

    fn unexpected(&self) -> Vec<String> {
        let text = std::fs::read_to_string(self.home.join("standin-log.jsonl")).unwrap_or_default();
        text.lines().filter(|line| line.contains("\"unexpected\"")).map(str::to_owned).collect()
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// What the provider did with one request.
#[derive(Default)]
struct Run {
    /// The text chunks, in order, and the final error as `[class, message, local_runtime]`.
    texts: Vec<String>,
    error: Option<(String, String, bool)>,
    /// The allowance the error says is used up.
    allowance: Option<UsedAllowance>,
    waits: Vec<f64>,
    notices: Vec<Option<RetryReason>>,
    /// How often the reachability check was asked.
    checks: usize,
    audits: Vec<Value>,
}

impl Run {
    fn lifecycle(&self) -> Value {
        self.audits
            .iter()
            .rev()
            .find(|audit| audit["method"] == json!("sylvia/provider_lifecycle"))
            .map(|audit| audit["params"].clone())
            .expect("a lifecycle receipt")
    }
}

/// The provider for `home`, with the given reachability answer and waits recorded, not slept.
fn provider(
    home: &Home,
    executable: &Path,
    unreachable: bool,
    record: &Arc<Mutex<(Vec<f64>, usize)>>,
) -> ChatGPTProvider {
    let mut model = ModelInfo::new(
        "chatgpt_subscription/gpt-6-sol",
        "GPT-6 Sol",
        "ChatGPT",
        "chatgpt_subscription",
        "subscription",
    );
    model.transport = transport::CODEX_APP_SERVER.into();
    model.max_output_tokens = None;
    let environment = Environment::of(&[("SYLVIA_CHATGPT_THREAD", "answer")]);
    let checks = Arc::clone(record);
    let reachability: Reachability = Arc::new(move || {
        checks.lock().unwrap().1 += 1;
        Box::pin(async move { unreachable })
    });
    let waits = Arc::clone(record);
    let sleep: RetrySleep = Arc::new(move |seconds| {
        waits.lock().unwrap().0.push(seconds);
        Box::pin(async {})
    });
    ChatGPTProvider::new(&home.home, model, Some(executable), &environment).with_retries(
        RetryConfig::default(),
        reachability,
        sleep,
    )
}

fn request() -> ProviderRequest {
    ProviderRequest {
        messages: vec![
            json!({"role": "system", "content": "You are the GM."}),
            json!({"role": "user", "content": "I open the door."}),
        ],
        tools: None,
        stream: true,
        timeout: 20.0,
        options: Default::default(),
    }
}

/// One marked request against `steps`, as the session loop sends it: inside a retry notice.
async fn play(home: &Home, executable: &Path, unreachable: bool) -> Run {
    let record = Arc::new(Mutex::new((Vec::new(), 0)));
    let provider = provider(home, executable, unreachable, &record);
    let recorder = Arc::new(Recorder::default());
    provider.hooks().unwrap().register(recorder.clone());
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let mut allowance = None;
    let (texts, error) = with_ledger_request_scope(with_retry_notice(
        Arc::new(move |wait| seen.lock().unwrap().push(wait.map(|wait| wait.reason))),
        async {
            set_ledger_request(Some("ex-1".into()));
            let mut texts = Vec::new();
            let mut error = None;
            let mut stream = provider.generate_stream(request());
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
        },
    ))
    .await;
    provider.close().await;
    close_all_kept_threads();
    let (waits, checks) = record.lock().unwrap().clone();
    let audits = recorder.audits.lock().unwrap().clone();
    let notices = notices.lock().unwrap().clone();
    Run { texts, error, allowance, waits, notices, checks, audits }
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

/// Every runtime the request started has gone.
fn none_alive(home: &Home) {
    for pid in home.pids() {
        let mut gone = false;
        for _ in 0..50 {
            if !alive(pid) {
                gone = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(gone, "runtime {pid} is still running");
    }
}

const OPENS: &str = "The door opens.";
const REJECTED: &str = "The Codex runtime rejected this operation. Check sign-in and runtime compatibility.";

// ── Cases ────────────────────────────────────────────────────────────────────────────────

/// `account/read` on a fresh runtime fails while the network is down, then the
/// network comes back. The turn completes; each wait was reported as an unreachable network.
async fn account_read_rides_out_an_outage() {
    let mut steps = vec![account_offline(); 3];
    steps.extend(success());
    let home = Home::new("account-read-outage", steps);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error, None);
    assert_eq!(run.texts, [OPENS], "nothing before the turn that completed");
    assert_eq!(run.waits.len(), 3, "{:?}", run.waits);
    assert!(run.waits.iter().all(|wait| *wait <= UNREACHABLE_GAP_SECONDS), "{:?}", run.waits);
    assert_eq!(run.checks, 3);
    assert_eq!(
        run.notices,
        [
            Some(RetryReason::Unreachable),
            Some(RetryReason::Unreachable),
            Some(RetryReason::Unreachable),
            None
        ]
    );
    assert_eq!(home.pids().len(), 4, "a fresh runtime for each attempt");
    let lifecycle = run.lifecycle();
    assert_eq!(lifecycle["status"], json!("completed"));
    assert_eq!(lifecycle["retries"], json!(3));
    assert_eq!(lifecycle["runtime_error_count"], json!(3));
    assert_eq!(
        lifecycle["runtime_errors"][0],
        json!({"method": "account/read", "code": -32603, "message": "workspace routing discovery failed"})
    );
    let reuse = run.audits.iter().find(|audit| audit["method"] == json!("sylvia/thread_reuse")).unwrap();
    assert_eq!(reuse["params"]["continued"], json!(false));
    assert!(home.unexpected().is_empty(), "{:?}", home.unexpected());
    none_alive(&home);
    println!("case account-read-rides-out-an-outage ... ok");
}

/// With the network reachable, the same failures take the ordinary backoff and are reported as
/// failed requests.
async fn reachable_failures_back_off() {
    let mut steps = vec![account_offline(); 2];
    steps.extend(success());
    let home = Home::new("reachable-backoff", steps);
    let run = play(&home, &home.executable, false).await;
    assert_eq!(run.error, None);
    assert_eq!(run.texts, [OPENS]);
    assert_eq!(run.waits.len(), 2);
    for (wait, backoff) in run.waits.iter().zip([2.0, 4.0]) {
        assert!((backoff..backoff * 1.25).contains(wait), "{:?}", run.waits);
    }
    assert_eq!(run.notices, [Some(RetryReason::Failed), Some(RetryReason::Failed), None]);
    println!("case reachable-failures-back-off ... ok");
}

/// `thread/start` losing its runtime and `turn/start` refused: each starts a fresh runtime again.
async fn later_start_up_calls_recover() {
    let steps = [
        vec![account(), json!({"method": "thread/start", "drop": true})],
        vec![
            account(),
            thread_start(),
            inject(),
            json!({"method": "turn/start", "error": {"code": -32603, "message": "upstream unavailable"}}),
        ],
        success(),
    ]
    .concat();
    let home = Home::new("later-calls", steps);
    let run = play(&home, &home.executable, false).await;
    assert_eq!(run.error, None);
    assert_eq!(run.texts, [OPENS]);
    assert_eq!(run.waits.len(), 2);
    assert_eq!(home.pids().len(), 3);
    let lifecycle = run.lifecycle();
    assert_eq!(lifecycle["retries"], json!(2));
    // The lost runtime gave no reason; the refused call did.
    assert_eq!(
        lifecycle["runtime_errors"],
        json!([{"method": "turn/start", "code": -32603, "message": "upstream unavailable"}])
    );
    assert!(home.unexpected().is_empty(), "{:?}", home.unexpected());
    println!("case later-start-up-calls-recover ... ok");
}

/// A turn whose connection failed before its first delta is served again on a fresh runtime.
async fn turn_connection_failure_before_output_recovers() {
    let steps = [vec![account(), thread_start(), inject(), turn_connection_failed(&[])], success()].concat();
    let home = Home::new("turn-connection", steps);
    let run = play(&home, &home.executable, false).await;
    assert_eq!(run.error, None);
    assert_eq!(run.texts, [OPENS]);
    assert_eq!(run.waits.len(), 1);
    println!("case turn-connection-failure-before-output-recovers ... ok");
}

const CAPACITY: &str = "The selected model is at capacity. Saved work is kept. Try again later or choose another model for this chat.";

/// A busy service is waited for as a rate limit is; one that stays busy ends with the
/// sentence that says so, and one that is busy partway through a reply is not retried.
async fn a_busy_service_is_waited_for() {
    let busy = vec![account(), thread_start(), inject(), turn_overloaded(&[])];
    let home = Home::new("busy", [busy.clone(), busy.clone(), success()].concat());
    let run = play(&home, &home.executable, true).await;
    assert_eq!((run.error, run.texts), (None, vec![OPENS.to_owned()]));
    assert_eq!(run.waits.len(), 2);
    assert!((2.0..2.5).contains(&run.waits[0]) && (4.0..5.0).contains(&run.waits[1]), "{:?}", run.waits);
    assert_eq!(run.notices, [Some(RetryReason::RateLimited), Some(RetryReason::RateLimited), None]);
    assert_eq!(run.checks, 0, "a busy service is reachable");

    let home = Home::new("stays-busy", vec![busy; 11].concat());
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error, Some(("ModelCapacityError".into(), CAPACITY.into(), false)));
    assert_eq!((run.waits.len(), home.pids().len()), (10, 11));
    assert_eq!(run.notices.last(), Some(&None));
    none_alive(&home);

    let steps = [vec![account(), thread_start(), inject(), turn_overloaded(&["The do"])], success()].concat();
    let home = Home::new("busy-after-output", steps);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.texts, ["The do"]);
    assert_eq!(run.error, Some(("ModelCapacityError".into(), CAPACITY.into(), false)));
    assert!(run.waits.is_empty() && run.notices.is_empty());
    println!("case a-busy-service-is-waited-for ... ok");
}

/// A kept thread whose next turn meets a busy service: the wait comes first, then a fresh thread
/// takes the request.
async fn a_kept_thread_waits_for_a_busy_service() {
    let next = vec![account(), inject(), turn_overloaded(&[])];
    let home = Home::new("kept-busy", [success(), next, success()].concat());
    let record = Arc::new(Mutex::new((Vec::new(), 0)));
    let provider = provider(&home, &home.executable, false, &record);
    let mut later = request();
    later.messages.extend([
        json!({"role": "assistant", "content": OPENS}),
        json!({"role": "user", "content": "I step inside."}),
    ]);
    for (mark, request, waits) in [("ex-1", request(), 0), ("ex-2", later, 1)] {
        let texts = with_ledger_request_scope(async {
            set_ledger_request(Some(mark.into()));
            let mut texts = Vec::new();
            let mut stream = provider.generate_stream(request);
            while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                texts.push(item.expect("the turn is answered").content);
            }
            texts.concat()
        })
        .await;
        assert_eq!(texts, OPENS, "{mark}");
        assert_eq!(record.lock().unwrap().0.len(), waits, "{mark}");
    }
    assert!(home.unexpected().is_empty(), "{:?}", home.unexpected());
    assert_eq!(home.pids().len(), 2, "the kept runtime, then a fresh one");
    provider.close().await;
    close_all_kept_threads();
    none_alive(&home);
    println!("case a-kept-thread-waits-for-a-busy-service ... ok");
}

/// Past the policy the request ends with the runtime's one-attempt error, after the policy's
/// ten retries, or after the unreachable hour and the ten.
async fn a_longer_failure_ends_with_the_runtime_error() {
    let home = Home::new("too-long", vec![account_offline(); 11]);
    let run = play(&home, &home.executable, false).await;
    assert_eq!(run.error, Some(("ProviderConnectionError".into(), REJECTED.into(), false)));
    assert!(run.texts.is_empty());
    assert_eq!(run.waits.len(), 10);
    assert_eq!(run.notices.last(), Some(&None), "the wait shown ends");
    assert_eq!(home.pids().len(), 11);
    let lifecycle = run.lifecycle();
    assert_eq!(lifecycle["status"], json!("error"));
    assert_eq!(lifecycle["runtime_error_count"], json!(11));
    assert_eq!(lifecycle["runtime_errors"].as_array().unwrap().len(), 8, "the first eight are listed");
    none_alive(&home);
    println!("case a-longer-failure-ends-with-the-runtime-error ... ok");

    // An outage longer than the hour: about 120 waits of up to 30 s, then the ten.
    let home = Home::new("too-long-unreachable", vec![account_offline(); 200]);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error, Some(("ProviderConnectionError".into(), REJECTED.into(), false)));
    let waited: f64 = run.waits.iter().sum();
    assert!(waited >= UNREACHABLE_WINDOW_SECONDS, "{waited}");
    assert!(waited < UNREACHABLE_WINDOW_SECONDS + UNREACHABLE_GAP_SECONDS + 10.0 * 12.5, "{waited}");
    assert_eq!(home.pids().len(), run.waits.len() + 1);
    println!("case an-outage-past-the-hour-ends-with-the-runtime-error ... ok");
}

/// Once the caller has seen output, a failure ends the turn: no retry.
async fn a_failure_after_output_is_not_retried() {
    let steps =
        [vec![account(), thread_start(), inject(), turn_connection_failed(&["The do"])], success()].concat();
    let home = Home::new("after-output", steps);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.texts, ["The do"]);
    let (class, message, _) = run.error.clone().unwrap();
    assert_eq!(class, "ProviderConnectionError");
    assert_eq!(message, "ChatGPT lost its connection. Saved work is retained.");
    assert!(run.waits.is_empty());
    assert!(run.notices.is_empty());
    assert_eq!(home.pids().len(), 1);
    println!("case a-failure-after-output-is-not-retried ... ok");
}

/// A runtime that is not installed, and a runtime that does not know a call, are not waited for.
async fn what_waiting_cannot_fix_is_not_retried() {
    let home = Home::new("missing-runtime", success());
    let missing = home.root.join("nowhere").join(if cfg!(windows) { "codex.exe" } else { "codex" });
    let run = play(&home, &missing, true).await;
    let (class, message, local_runtime) = run.error.clone().unwrap();
    assert_eq!(class, "ProviderConnectionError");
    assert_eq!(message, "The Codex runtime could not be started.");
    assert!(local_runtime, "the player reads the runtime's own sentence");
    assert!(run.waits.is_empty());
    assert_eq!(run.checks, 0);
    println!("case a-missing-runtime-is-not-retried ... ok");

    for code in [-32600, -32601, -32602] {
        let home = Home::new(
            "protocol-refusal",
            vec![json!({"method": "account/read", "error": {"code": code, "message": "Method not found"}})],
        );
        let run = play(&home, &home.executable, true).await;
        assert_eq!(run.error, Some(("ProviderConnectionError".into(), REJECTED.into(), false)));
        assert!(run.waits.is_empty(), "{code}");
        assert_eq!(home.pids().len(), 1, "{code}");
    }
    println!("case a-protocol-refusal-is-not-retried ... ok");

    // Signed out, and the subscription's usage limit.
    let signed_out = json!({"method": "account/read", "result": {"account": null}});
    let home = Home::new("signed-out", vec![signed_out]);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error.unwrap().0, "AuthenticationError");
    assert!(run.waits.is_empty());
    let limit = json!({"method": "turn/start", "result": {"turn": {"id": "tu1"}}, "after": [
        {"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "failed",
            "error": {"message": "limit", "codexErrorInfo": "usageLimitExceeded"}}}}]});
    let home = Home::new("usage-limit", vec![account(), thread_start(), inject(), limit.clone()]);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error.unwrap().0, "RateLimitError");
    assert_eq!(run.allowance, Some(UsedAllowance { resets_at: None }));
    assert!(run.waits.is_empty());
    // Codex tells a refused sign-in from other failed turns.
    let refused = json!({"method": "turn/start", "result": {"turn": {"id": "tu1"}}, "after": [
        {"method": "turn/completed", "params": {"threadId": "th1", "turn": {"id": "tu1", "status": "failed",
            "error": {"message": "refused", "codexErrorInfo": "unauthorized"}}}}]});
    let home = Home::new("refused-sign-in", vec![account(), thread_start(), inject(), refused]);
    let run = play(&home, &home.executable, true).await;
    assert_eq!(run.error.unwrap().0, "AuthenticationError");
    assert!(run.waits.is_empty());
    // Codex reports the account's windows before the turn fails: the last of the used-up ones to reset.
    let window = |used: i64, resets_at: i64| json!({"usedPercent": used, "resetsAt": resets_at});
    for (primary, secondary, resets_at) in [
        (window(100, 1_800_000_000), window(40, 1_800_500_000), Some(1_800_000_000)),
        (window(100, 1_800_000_000), window(100, 1_800_500_000), Some(1_800_500_000)),
        (window(60, 1_800_000_000), Value::Null, None),
        (json!({"usedPercent": 100}), Value::Null, None),
    ] {
        let mut told = limit.clone();
        let report = json!({"method": "account/rateLimits/updated",
            "params": {"rateLimits": {"primary": primary, "secondary": secondary}}});
        told["after"].as_array_mut().unwrap().insert(0, report);
        let home = Home::new("usage-limit-told", vec![account(), thread_start(), inject(), told]);
        let run = play(&home, &home.executable, true).await;
        assert_eq!(run.allowance, Some(UsedAllowance { resets_at }));
    }
    println!("case refusals-are-not-retried ... ok");
}

/// The runtime's text reaches the lifecycle receipt with sign-in material and private details
/// replaced, and nowhere else in the audit.
async fn the_runtime_text_is_scrubbed() {
    let text = "HTTP 403 fixture-revoked-secret token=abc123DEF for player@example.com at \
                https://user:pw@auth.example.test/oauth?code=SECRETCODE#frag Bearer sk0proj0123456789abcdefghij \
                eyJhbGciOiJub25lIn0.e30.sig";
    let mut steps = vec![json!({"method": "account/read", "error": {"code": -32000, "message": text}})];
    steps.extend(success());
    let home = Home::new("scrubbed", steps);
    let run = play(&home, &home.executable, false).await;
    assert_eq!(run.error, None);
    let listed = run.lifecycle()["runtime_errors"][0]["message"].as_str().unwrap().to_owned();
    assert_eq!(
        listed,
        "HTTP 403 <redacted> <redacted> for <email> at https://auth.example.test/oauth?<redacted> <redacted> <redacted> <redacted>"
    );
    let everything = serde_json::to_string(&run.audits).unwrap();
    for private in
        ["fixture-revoked-secret", "abc123DEF", "player@", "pw@", "SECRETCODE", "frag", "sk0proj", "eyJ"]
    {
        assert!(!everything.contains(private), "{private} reached the audit");
    }
    println!("case the-runtime-text-is-scrubbed ... ok");
}

/// The player's Stop during a wait (the request's task dropped) and the provider's close during
/// a wait: no runtime is left running, nothing reached the caller, and no runtime starts after.
async fn stop_during_a_wait() {
    for closing in [false, true] {
        let mut steps = vec![account_offline()];
        steps.extend(success());
        let home = Home::new(if closing { "close-during-wait" } else { "stop-during-wait" }, steps);
        let mut model = ModelInfo::new(
            "chatgpt_subscription/gpt-6-sol",
            "GPT-6 Sol",
            "ChatGPT",
            "chatgpt_subscription",
            "subscription",
        );
        model.transport = transport::CODEX_APP_SERVER.into();
        let environment = Environment::of(&[("SYLVIA_CHATGPT_THREAD", "answer")]);
        let provider = Arc::new(
            ChatGPTProvider::new(&home.home, model, Some(&home.executable), &environment).with_retries(
                RetryConfig::default(),
                Arc::new(|| Box::pin(async { true })),
                // A wait far longer than the test.
                Arc::new(|_| Box::pin(tokio::time::sleep(Duration::from_secs(3_600)))),
            ),
        );
        let waiting = Arc::new(tokio::sync::Notify::new());
        let told = Arc::clone(&waiting);
        let streaming = Arc::clone(&provider);
        let chunks = Arc::new(Mutex::new(Vec::<String>::new()));
        let received = Arc::clone(&chunks);
        let task = tokio::spawn(with_ledger_request_scope(with_retry_notice(
            Arc::new(move |reason| {
                if reason.is_some() {
                    told.notify_one();
                }
            }),
            async move {
                set_ledger_request(Some("ex-1".into()));
                let mut stream = streaming.generate_stream(request());
                while let Some(item) = futures_util::StreamExt::next(&mut stream).await {
                    received.lock().unwrap().push(match item {
                        Ok(chunk) => chunk.content,
                        Err(error) => format!("error: {}", error.kind.class_name()),
                    });
                }
            },
        )));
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
        assert_eq!(home.pids().len(), 1, "no runtime starts after the stop");
        none_alive(&home);
        provider.close().await;
        close_all_kept_threads();
        println!("case {} ... ok", if closing { "close-during-a-wait" } else { "stop-during-a-wait" });
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.get(1).map(String::as_str) == Some("app-server") {
        std::process::exit(stand_in());
    }
    if arguments.iter().any(|argument| argument == "--list") {
        println!("chatgpt_retry: test");
        return;
    }
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    runtime.block_on(async {
        account_read_rides_out_an_outage().await;
        reachable_failures_back_off().await;
        later_start_up_calls_recover().await;
        turn_connection_failure_before_output_recovers().await;
        a_busy_service_is_waited_for().await;
        a_kept_thread_waits_for_a_busy_service().await;
        a_failure_after_output_is_not_retried().await;
        what_waiting_cannot_fix_is_not_retried().await;
        the_runtime_text_is_scrubbed().await;
        stop_during_a_wait().await;
        a_longer_failure_ends_with_the_runtime_error().await;
    });
    println!("\ntest result: ok. ChatGPT retries a fresh runtime under the one policy");
}
