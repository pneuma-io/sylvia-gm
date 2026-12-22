//! A busy or overloaded service is waited for as a rate limit is, over every HTTP provider: the
//! same limits, the service's own `Retry-After`, the same "retrying" notice. One that stays busy
//! ends with a message that says so. The two runtimes' tests are in `chatgpt_retry` and
//! `claude_retry` beside this file.

use futures_util::StreamExt;
use serde_json::json;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_provider::anthropic::{AnthropicEnvironment, AnthropicProvider};
use sylvia_provider::gemini::GeminiProvider;
use sylvia_provider::http::{ScriptedReply, ScriptedTransport};
use sylvia_provider::openai_compat::{OpenAICompatProvider, SdkEnvironment};
use sylvia_provider::reply::{provider_error_reply, BUSY_MESSAGE};
use sylvia_provider::retry::{with_retry_notice, RetryReason};
use sylvia_provider::types::ModelInfo;
use sylvia_provider::{Provider, ProviderError, ProviderRequest};

const URL: &str = "https://models.example.test/v1";
const KEY: &str = "test-key-not-a-secret";
const PATHS: [&str; 4] = ["chat_completions", "responses", "anthropic_messages", "gemini_generate_content"];

fn provider(path: &str, transport: &ScriptedTransport) -> Box<dyn Provider> {
    let mut info = ModelInfo::new("test/model", "Model", "Test Provider", "custom", "byok");
    info.transport = path.into();
    let (info, transport) = (info.post_init(), Arc::new(transport.clone()));
    match path {
        "anthropic_messages" => Box::new(
            AnthropicProvider::new(
                URL,
                KEY,
                info,
                None,
                None,
                4096,
                Vec::new(),
                AnthropicEnvironment::default(),
                transport,
            )
            .expect("provider builds"),
        ),
        "gemini_generate_content" => Box::new(GeminiProvider::new(URL, KEY, info, Vec::new(), transport)),
        _ => Box::new(
            OpenAICompatProvider::new(
                URL,
                Some(KEY),
                Some(info),
                None,
                None,
                Vec::new(),
                SdkEnvironment::default(),
                transport,
            )
            .expect("provider builds"),
        ),
    }
}

fn events(events: &[serde_json::Value]) -> ScriptedReply {
    let text: String = events
        .iter()
        .map(|event| match event["type"].as_str() {
            Some(kind) => format!("event: {kind}\ndata: {event}\n\n"),
            None => format!("data: {event}\n\n"),
        })
        .collect();
    ScriptedReply::ok("text/event-stream", vec![text.into_bytes(), b"data: [DONE]\n\n".to_vec()])
}

/// The path's first piece of a reply that says "Ready.".
fn opening(path: &str) -> Vec<serde_json::Value> {
    match path {
        "chat_completions" => vec![json!({"id": "c-1", "object": "chat.completion.chunk", "created": 1,
            "model": "m", "choices": [{"index": 0, "delta": {"content": "Ready."}, "finish_reason": null}]})],
        "responses" => vec![json!({"type": "response.output_text.delta", "delta": "Ready."})],
        "anthropic_messages" => vec![
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}}),
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": "Ready."}}),
        ],
        _ => vec![json!({"candidates": [{"content": {"parts": [{"text": "Ready."}]}}]})],
    }
}

fn ready(path: &str) -> ScriptedReply {
    let ending = match path {
        "chat_completions" => vec![json!({"id": "c-1", "object": "chat.completion.chunk", "created": 1,
            "model": "m", "choices": [{"index": 0, "delta": {}, "finish_reason": "stop"}]})],
        "responses" => vec![json!({"type": "response.completed", "response": {"id": "r-1",
            "object": "response", "status": "completed", "output": []}})],
        "anthropic_messages" => vec![
            json!({"type": "content_block_stop", "index": 0}),
            json!({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 1}}),
            json!({"type": "message_stop"}),
        ],
        _ => vec![json!({"candidates": [{"content": {"parts": []}, "finishReason": "STOP"}]})],
    };
    let mut whole = opening(path);
    whole.extend(ending);
    if path == "gemini_generate_content" {
        // Gemini's stream has no `[DONE]`.
        let text: String = whole.iter().map(|event| format!("data: {event}\n\n")).collect();
        return ScriptedReply::ok("text/event-stream", vec![text.into_bytes()]);
    }
    events(&whole)
}

fn busy(status: u16, retry_after: Option<&str>) -> ScriptedReply {
    let mut headers = vec![("content-type".to_owned(), "application/json".to_owned())];
    headers.extend(retry_after.map(|value| ("retry-after".to_owned(), value.to_owned())));
    let body = br#"{"error": {"message": "Service Unavailable"}}"#.to_vec();
    ScriptedReply::Respond { status, headers, pieces: vec![sylvia_provider::http::Piece::Bytes(body)] }
}

struct Run {
    text: String,
    error: Option<ProviderError>,
    notices: Vec<Option<RetryReason>>,
    requests: usize,
    waited: Duration,
}

/// One streamed request against `replies`, as a turn sends it: inside a retry notice.
async fn play(path: &str, replies: Vec<ScriptedReply>) -> Run {
    let transport = ScriptedTransport::new(replies);
    let provider = provider(path, &transport);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let started = tokio::time::Instant::now();
    let (text, error) = with_retry_notice(Arc::new(move |reason| seen.lock().unwrap().push(reason)), async {
        let mut request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
        request.stream = true;
        let (mut text, mut error) = (String::new(), None);
        let mut stream = provider.generate_stream(request);
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => text.push_str(&chunk.content),
                Err(failure) => error = Some(failure),
            }
        }
        (text, error)
    })
    .await;
    let notices = notices.lock().unwrap().clone();
    Run { text, error, notices, requests: transport.requests().len(), waited: started.elapsed() }
}

fn says_busy(run: &Run, label: &str) {
    let error = run.error.as_ref().unwrap_or_else(|| panic!("{label}: no error"));
    assert_eq!(provider_error_reply(error, None).message, BUSY_MESSAGE, "{label}: {error:?}");
}

#[tokio::test(start_paused = true)]
async fn a_service_that_is_busy_twice_then_answers_gives_a_finished_reply() {
    for path in PATHS {
        for status in [502, 503, 529] {
            let run = play(path, vec![busy(status, None), busy(status, None), ready(path)]).await;
            let label = format!("{path} {status}");
            assert_eq!(run.error, None, "{label}");
            assert_eq!(run.text, "Ready.", "{label}");
            assert_eq!(run.requests, 3, "{label}");
            let slow = Some(RetryReason::RateLimited);
            assert_eq!(run.notices, [slow, slow, None], "{label}");
            // The policy's first two waits: 2 s and 4 s, each with up to a quarter more.
            let waited = run.waited.as_secs_f64();
            assert!((6.0..7.6).contains(&waited), "{label}: {waited}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_wait_a_busy_service_asks_for_is_the_wait_it_gets() {
    for path in PATHS {
        let run = play(path, vec![busy(503, Some("37")), ready(path)]).await;
        assert_eq!((run.error, run.text.as_str()), (None, "Ready."), "{path}");
        let waited = run.waited.as_secs_f64();
        assert!((37.0..37.1).contains(&waited), "{path}: {waited}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_that_stays_busy_ends_with_a_message_that_says_so() {
    for path in PATHS {
        for status in [502, 503, 529] {
            let run = play(path, vec![busy(status, None)]).await;
            let label = format!("{path} {status}");
            says_busy(&run, &label);
            assert_eq!(run.requests, 11, "{label}: the first and the policy's ten retries");
            assert_eq!(run.notices.last(), Some(&None), "{label}: no notice is left");
        }
    }
}

/// A request that is not streamed, as a summary of a long chat is.
#[tokio::test(start_paused = true)]
async fn a_whole_reply_from_a_service_that_stays_busy_says_so() {
    for path in PATHS {
        let transport = ScriptedTransport::new(vec![busy(503, None)]);
        let request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
        let error = provider(path, &transport).generate(request).await.unwrap_err();
        assert_eq!(provider_error_reply(&error, None).message, BUSY_MESSAGE, "{path}");
        assert_eq!(transport.requests().len(), 11, "{path}");
    }
}

/// Gemini's whole reply after a rate limit, a busy service, a lost connection and a timeout: each
/// is waited for with the notice a stream shows, and the chat goes on.
#[tokio::test(start_paused = true)]
async fn a_whole_reply_from_gemini_comes_through_after_failures_that_pass() {
    use sylvia_provider::http::TransportError;
    let answer =
        json!({"candidates": [{"content": {"parts": [{"text": "Ready."}]}, "finishReason": "STOP"}]});
    let transport = ScriptedTransport::new(vec![
        busy(429, Some("37")),
        busy(503, None),
        ScriptedReply::Fail(TransportError::Connection("reset".into())),
        ScriptedReply::Fail(TransportError::Timeout("timed out".into())),
        ScriptedReply::ok("application/json", vec![answer.to_string().into_bytes()]),
    ]);
    let provider = provider("gemini_generate_content", &transport);
    let notices = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&notices);
    let started = tokio::time::Instant::now();
    let request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
    let response = with_retry_notice(
        Arc::new(move |reason| seen.lock().unwrap().push(reason)),
        provider.generate(request),
    )
    .await
    .expect("the fifth attempt answers");
    assert_eq!(response.content.as_deref(), Some("Ready."));
    assert_eq!(transport.requests().len(), 5);
    let (slow, failed) = (Some(RetryReason::RateLimited), Some(RetryReason::Failed));
    assert_eq!(*notices.lock().unwrap(), [slow, slow, failed, failed, None]);
    assert!(started.elapsed() >= Duration::from_secs(37), "the wait Gemini asked for");
}

/// The three services that can say so inside a reply already answered with 200.
fn busy_events() -> [(&'static str, serde_json::Value); 4] {
    [
        ("chat_completions", json!({"error": {"code": 503, "message": "Provider is overloaded"}})),
        (
            "responses",
            json!({"type": "response.failed", "response": {"id": "r-1", "object": "response",
            "status": "failed", "output": [], "error": {"code": "server_is_overloaded", "message": "busy"}}}),
        ),
        ("responses", json!({"type": "error", "code": "server_is_overloaded", "message": "busy"})),
        (
            "anthropic_messages",
            json!({"type": "error", "error": {"type": "overloaded_error", "message": "Overloaded"}}),
        ),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_opens_with_a_busy_error_is_opened_again() {
    for (path, event) in busy_events() {
        let run = play(path, vec![events(std::slice::from_ref(&event)), ready(path)]).await;
        assert_eq!((run.error, run.text.as_str()), (None, "Ready."), "{event}");
        assert_eq!(run.notices, [Some(RetryReason::RateLimited), None], "{event}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_service_that_becomes_busy_partway_ends_the_reply_and_says_so() {
    for (path, event) in busy_events() {
        let mut partway = opening(path);
        partway.push(event);
        let run = play(path, vec![events(&partway), ready(path)]).await;
        assert_eq!(run.text, "Ready.", "{path}");
        says_busy(&run, path);
        assert_eq!((run.requests, run.notices.len()), (1, 0), "{path}: nothing shown is asked for again");
    }
}

/// Errors of the same kind that say nothing about a busy service still end at once.
#[tokio::test(start_paused = true)]
async fn an_error_that_is_not_a_busy_service_is_not_waited_for() {
    let failed = json!({"type": "error", "error": {"type": "api_error", "message": "Internal"}});
    let run = play("anthropic_messages", vec![events(&[failed]), ready("anthropic_messages")]).await;
    assert_eq!((run.requests, run.notices.len()), (1, 0));
    assert_ne!(provider_error_reply(&run.error.unwrap(), None).message, BUSY_MESSAGE);
    let failed = json!({"type": "error", "code": "server_error", "message": "Internal"});
    let run = play("responses", vec![events(&[failed]), ready("responses")]).await;
    assert_eq!((run.requests, run.notices.len()), (1, 0));
}
