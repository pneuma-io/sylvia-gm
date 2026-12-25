//! A service that turns a request away is told apart from one that doesn't accept the key, on every
//! way Sylvia sends a request over HTTP, streamed or whole. What the service wrote is never shown.

mod http_paths;

use futures_util::StreamExt;
use http_paths::{provider, PATHS};
use serde_json::{json, Value};
use sylvia_provider::error::{ErrorCategory, ErrorKind};
use sylvia_provider::http::{Piece, ScriptedReply, ScriptedTransport};
use sylvia_provider::reply::provider_error_reply;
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
