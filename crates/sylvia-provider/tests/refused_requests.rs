//! A service that turns a request away is told apart from one that doesn't accept the key, on every
//! way Sylvia sends a request over HTTP, streamed or whole. What the service wrote is never shown.

mod http_paths;

use futures_util::StreamExt;
use http_paths::{provider, PATHS};
use serde_json::{json, Value};
use std::sync::{Arc, Mutex};
use sylvia_provider::error::{ErrorCategory, ErrorKind};
use sylvia_provider::http::{Piece, ScriptedReply, ScriptedTransport};
use sylvia_provider::reply::provider_error_reply;
use sylvia_provider::retry::{with_retry_notice, RetryReason};
use sylvia_provider::{ProviderError, ProviderRequest};

const WRITTEN: &str = "words the service wrote";

/// What a request that meets this answer ends with. A refusal is final: it is asked for once.
async fn refused(path: &str, streamed: bool, status: u16, body: &str) -> ProviderError {
    let transport = ScriptedTransport::new(vec![ScriptedReply::Respond {
        status,
        headers: vec![("content-type".into(), "application/json".into())],
        pieces: vec![Piece::Bytes(body.as_bytes().to_vec())],
    }]);
    let provider = provider(path, &transport);
    let mut request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
    request.stream = streamed;
    let error = if streamed {
        provider.generate_stream(request).next().await.unwrap().unwrap_err()
    } else {
        provider.generate(request).await.unwrap_err()
    };
    assert_eq!(transport.requests().len(), 1, "{path} {status}");
    error
}

const CONTENT: &str = "The service refused this request: its content check stopped it. Reword your message, \
    or choose another model for this chat. Saved work is kept.";
const NOT_ALLOWED: &str =
    "The service refused this request: this connection’s sign-in or key isn’t allowed to \
    use this model or one of its features. Choose another model for this chat, or allow this one on your \
    account page with the service. Saved work is kept.";
const SPENDING: &str = "The service refused this request: this connection’s credits are used up, or its \
    spending limit is reached. Add credits or raise the limit on your account page with the service, or \
    choose another model for this chat. Saved work is kept.";
const REGION: &str = "The service refused this request: it isn’t available where you are. Choose another \
    model for this chat. Saved work is kept.";
const UNSAID: &str = "The service refused this request: it gave no reason that Sylvia knows. Retry, or \
    choose another model for this chat. If every request is refused, check this connection in Settings. \
    Saved work is kept.";

/// Each service's own answers, on the way its requests are sent.
fn answers() -> Vec<(&'static str, u16, Value, &'static str)> {
    let openrouter =
        |metadata: Value| json!({"error": {"code": 403, "message": WRITTEN, "metadata": metadata}});
    vec![
        ("chat_completions", 403, openrouter(json!({"reasons": ["x"], "flagged_input": WRITTEN})), CONTENT),
        ("chat_completions", 403, openrouter(json!({"limit_source": "key", "limit_usd": 5})), SPENDING),
        ("chat_completions", 402, json!({"error": {"code": 402, "message": WRITTEN}}), SPENDING),
        (
            "chat_completions",
            403,
            json!({"error": {"message": WRITTEN, "type": "permissions_error",
                             "code": "model_permission_blocked_project"}}),
            NOT_ALLOWED,
        ),
        (
            "responses",
            403,
            json!({"error": {"code": "unsupported_country_region_territory", "message": WRITTEN}}),
            REGION,
        ),
        (
            "responses",
            429,
            json!({"error": {"type": "insufficient_quota", "code": "credit_balance_exhausted",
                             "message": WRITTEN}}),
            SPENDING,
        ),
        (
            "chat_completions",
            429,
            json!({"error": {"type": "insufficient_quota", "code": "organization_spend_limit_exceeded",
                             "message": WRITTEN}}),
            SPENDING,
        ),
        (
            "anthropic_messages",
            403,
            json!({"type": "error", "error": {"type": "permission_error", "message": WRITTEN}}),
            NOT_ALLOWED,
        ),
        (
            "gemini_generate_content",
            403,
            json!({"error": {"code": 403, "status": "PERMISSION_DENIED", "message": WRITTEN}}),
            UNSAID,
        ),
    ]
}

#[tokio::test(start_paused = true)]
async fn a_refused_request_says_what_the_service_gave_as_its_kind_of_reason() {
    for (path, status, body, told) in answers() {
        for streamed in [true, false] {
            let error = refused(path, streamed, status, &body.to_string()).await;
            assert_eq!(provider_error_reply(&error, None).message, told, "{path} {body}");
            assert_eq!(error.category(), ErrorCategory::InvalidRequest, "{path} {body}");
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_refusal_without_a_known_reason_is_not_the_keys_fault() {
    for path in PATHS {
        for body in ["", "<html>Forbidden</html>", r#"{"error": {"message": "forbidden"}}"#] {
            for streamed in [true, false] {
                let error = refused(path, streamed, 403, body).await;
                assert_eq!(provider_error_reply(&error, None).message, UNSAID, "{path} {body}");
            }
        }
    }
}

/// OpenRouter holds back money for requests that run or have just finished, and says when to try again: the
/// reply waits that long and comes. So it does where a service uses the name of a used-up quota for too many
/// tokens in a minute.
#[tokio::test(start_paused = true)]
async fn a_short_pause_is_waited_for() {
    let held_back = json!({"error": {"code": 402, "message": WRITTEN, "metadata": {
        "reason": "in_flight_budget_exhausted", "limit_source": "openrouter_in_flight_budget"}}});
    let too_fast = json!({"error": {"type": "insufficient_quota", "code": "insufficient_quota",
        "message": WRITTEN}});
    waits_and_answers(402, &held_back).await;
    waits_and_answers(429, &too_fast).await;
}

/// Sylvia waits as long as the service asks, up to an hour. When it asks for longer, the request ends at once
/// and the player is told of the limit. When it doesn't say how long, or says it in a way that can't be read,
/// the first wait is Sylvia's own: two seconds, and up to a quarter more. So it is on every way a request is
/// sent.
#[tokio::test(start_paused = true)]
async fn a_pause_is_as_long_as_the_service_asks_up_to_an_hour() {
    let held_back = json!({"error": {"code": 402, "message": WRITTEN, "metadata": {
        "reason": "in_flight_budget_exhausted", "limit_source": "openrouter_in_flight_budget"}}});
    let answer = |status, asked: Option<&str>, body: &Value| {
        let mut headers = vec![("content-type".into(), "application/json".into())];
        headers.extend(asked.map(|asked| ("retry-after".into(), asked.into())));
        ScriptedReply::Respond { status, headers, pieces: vec![Piece::Bytes(body.to_string().into_bytes())] }
    };
    for path in PATHS {
        for (asked, waits) in [
            (Some("7"), Some(7.0..=7.0)),
            (Some("3600"), Some(3600.0..=3600.0)),
            (None, Some(2.0..=2.5)),
            (Some(""), Some(2.0..=2.5)),
            (Some("a little while"), Some(2.0..=2.5)),
            (Some("-7"), Some(2.0..=2.5)),
            (Some("59"), Some(59.0..=59.0)),
            (Some("3601"), None),
            (Some("86400"), None),
            (Some("1e300"), None),
            (Some("Fri, 31 Dec 9999 23:59:59 GMT"), None),
        ] {
            for streamed in [true, false] {
                // The second try is refused for good, which ends the request on every path alike.
                let transport = ScriptedTransport::new(vec![
                    answer(402, asked, &held_back),
                    answer(403, None, &json!({})),
                ]);
                let provider = provider(path, &transport);
                let mut request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
                request.stream = streamed;
                let started = tokio::time::Instant::now();
                let told = Arc::new(Mutex::new(Vec::new()));
                let seen = Arc::clone(&told);
                let asked_at =
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs()
                        as i64;
                let error = with_retry_notice(Arc::new(move |wait| seen.lock().unwrap().push(wait)), async {
                    if streamed {
                        provider.generate_stream(request).next().await.unwrap().unwrap_err()
                    } else {
                        provider.generate(request).await.unwrap_err()
                    }
                })
                .await;
                // The paused clock counts whole milliseconds.
                let waited = (started.elapsed().as_secs_f64() * 100.0).round() / 100.0;
                let which = format!("{path}, streamed {streamed}, {asked:?}: waited {waited} s");
                let said = provider_error_reply(&error, None).message;
                match &waits {
                    Some(waits) => {
                        assert!(waits.contains(&waited), "{which}");
                        assert_eq!(transport.requests().len(), 2, "{which}");
                        assert_eq!(said, UNSAID, "{which}");
                        // The player is told until when, once, for a wait worth planning by.
                        let told = told.lock().unwrap();
                        assert_eq!(told.len(), 2, "{which}: {told:?}");
                        assert_eq!(told[1], None, "{which}");
                        let wait = told[0].expect("the wait is shown");
                        assert_eq!(wait.reason, RetryReason::RateLimited, "{which}");
                        assert_eq!(wait.again_at.is_some(), waited >= 60.0, "{which}");
                        if let Some(again_at) = wait.again_at {
                            assert!((3600..3660).contains(&(again_at - asked_at)), "{which}: {again_at}");
                        }
                    }
                    None => {
                        assert_eq!(waited, 0.0, "{which}");
                        assert_eq!(transport.requests().len(), 1, "{which}");
                        assert!(told.lock().unwrap().is_empty(), "{which}");
                        // A wait of a week or more is no time a player can plan by.
                        let says = match asked {
                            Some("3601" | "86400") => said == format!(
                                "The service asked for a wait of about {}. Try again later, or choose another \
                                 model.",
                                if asked == Some("86400") { "24 hours" } else { "61 minutes" }
                            ),
                            _ => said.starts_with("The provider reported a rate or usage limit."),
                        };
                        assert!(says, "{which}: {said}");
                    }
                }
            }
        }
    }
}

/// When the waiting didn't help, a service that uses that name may mean the credits: the player is told to
/// check them too, and only then.
#[tokio::test(start_paused = true)]
async fn a_slow_down_that_may_be_used_up_credits_says_what_else_to_check() {
    const CHECK: &str = "If it keeps happening, check the plan and credits on the account with the provider.";
    for (body, told) in [
        (json!({"error": {"type": "insufficient_quota", "code": "insufficient_quota"}}), true),
        (json!({"error": {"type": "insufficient_quota"}}), true),
        (json!({"code": "insufficient_quota", "message": WRITTEN}), true),
        (json!({"error": {"type": "rate_limit_error", "code": "slow_down"}}), false),
        (json!({}), false),
    ] {
        for streamed in [true, false] {
            let answer = || ScriptedReply::Respond {
                status: 429,
                headers: vec![("content-type".into(), "application/json".into())],
                pieces: vec![Piece::Bytes(body.to_string().into_bytes())],
            };
            let transport = ScriptedTransport::new((0..20).map(|_| answer()).collect());
            let provider = provider("chat_completions", &transport);
            let mut request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
            request.stream = streamed;
            let error = if streamed {
                provider.generate_stream(request).next().await.unwrap().unwrap_err()
            } else {
                provider.generate(request).await.unwrap_err()
            };
            assert!(transport.requests().len() > 1, "{body}: it is waited for");
            assert_eq!(error.category(), ErrorCategory::RateLimit, "{body}");
            let said = provider_error_reply(&error, None).message;
            assert_eq!(said.ends_with(CHECK), told, "{body}: {said}");
            assert!(!said.contains("Retry delay"), "the service named none: {said}");
        }
    }
}

async fn waits_and_answers(status: u16, body: &Value) {
    let pause = || ScriptedReply::Respond {
        status,
        headers: vec![("content-type".into(), "application/json".into()), ("retry-after".into(), "7".into())],
        pieces: vec![Piece::Bytes(body.to_string().into_bytes())],
    };
    let whole = json!({"id": "c", "object": "chat.completion", "created": 1, "model": "m", "choices": [
        {"index": 0, "message": {"role": "assistant", "content": "Ready."}, "finish_reason": "stop"}]});
    let begun = json!({"id": "c", "object": "chat.completion.chunk", "created": 1, "model": "m", "choices": [
        {"index": 0, "delta": {"content": "Ready."}, "finish_reason": "stop"}]});
    for streamed in [true, false] {
        let ready = if streamed {
            ScriptedReply::ok(
                "text/event-stream",
                vec![format!("data: {begun}\n\ndata: [DONE]\n\n").into_bytes()],
            )
        } else {
            ScriptedReply::ok("application/json", vec![whole.to_string().into_bytes()])
        };
        let transport = ScriptedTransport::new(vec![pause(), ready]);
        let provider = provider("chat_completions", &transport);
        let mut request = ProviderRequest::new(vec![json!({"role": "user", "content": "Ready?"})]);
        request.stream = streamed;
        let started = tokio::time::Instant::now();
        let said = if streamed {
            let mut said = String::new();
            let mut stream = provider.generate_stream(request);
            while let Some(chunk) = stream.next().await {
                said.push_str(&chunk.unwrap().content);
            }
            said
        } else {
            provider.generate(request).await.unwrap().content.unwrap()
        };
        assert_eq!((said.as_str(), transport.requests().len()), ("Ready.", 2), "streamed: {streamed}");
        let waited = started.elapsed().as_secs_f64();
        assert!((7.0..7.1).contains(&waited), "streamed: {streamed}, {waited}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_key_that_is_not_accepted_is_the_keys_fault() {
    let leaked = json!({"error": {"code": 403, "status": "PERMISSION_DENIED",
        "message": "Your API key was reported as leaked. Please use another API key."}});
    let invalid = json!({"error": {"code": 400, "status": "INVALID_ARGUMENT", "message": "no",
        "details": [{"reason": "API_KEY_INVALID"}]}});
    let mut cases = PATHS.map(|path| (path, 401, json!({}))).to_vec();
    cases.push(("gemini_generate_content", 403, leaked));
    cases.push(("gemini_generate_content", 400, invalid));
    cases.push((
        "chat_completions",
        400,
        json!({"code": "Bad", "error": "Incorrect API key provided: ab***."}),
    ));
    for (path, status, body) in cases {
        for streamed in [true, false] {
            let error = refused(path, streamed, status, &body.to_string()).await;
            assert!(error.is(ErrorKind::Authentication), "{path} {body}: {error:?}");
            assert_eq!(error.request_refused, None, "{path} {body}");
        }
    }
}
