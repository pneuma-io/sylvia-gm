//! Python test audit (lane 4): stream timing on the Chat Completions provider, ported over the
//! scripted transport.
//!
//! - `test_provider_official_spec_contracts.py`'s
//!   `test_stream_cancellation_closes_transport_without_resubmission`: a stream that has given one
//!   chunk and then waits is dropped by its consumer (Python cancels the task and closes the
//!   stream): the request was sent once and is never sent again.
//! - `test_alpha_f4_provider_session_adapter.py`'s
//!   `test_openai_compatible_timeout_detects_stream_inactivity`: nothing arrives within the
//!   request timeout, a `ProviderTimeoutError` after exactly that long;
//!   `test_openai_compatible_timeout_resets_when_stream_chunks_arrive`: four chunks four seconds
//!   apart under a ten-second timeout complete (sixteen seconds in all), and without a terminal
//!   chunk the stream is incomplete (both end with the wire's `[DONE]`, where Python's fake SDK
//!   iterator stopped). Paused tokio time stands in for Python's controlled clock.

use futures_util::StreamExt;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use sylvia_provider::error::ErrorKind;
use sylvia_provider::factory::{ClientBuilder, DefaultProviderFactory};
use sylvia_provider::http::{HttpTransport, Piece, ScriptedReply, ScriptedTransport};
use sylvia_provider::openai_compat::SdkEnvironment;
use sylvia_provider::registry::ProviderFactory;
use sylvia_provider::types::{ModelInfo, ProviderConfig, RetryConfig, TimeoutConfig};
use sylvia_provider::ProviderRequest;

fn chunk_bytes(content: &str, finish: Option<&str>) -> Vec<u8> {
    format!(
        "data: {}

",
        json!({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "test",
               "choices": [{"index": 0, "delta": {"content": content}, "finish_reason": finish}]})
    )
    .into_bytes()
}

/// A Chat Completions provider over `transport`, without retries, at a hosted address (a local
/// server may stay silent far longer: `LOCAL_SILENCE_SECONDS`).
fn provider_over(transport: &Arc<ScriptedTransport>) -> Arc<dyn sylvia_provider::Provider> {
    let shared = Arc::clone(transport);
    let client: Arc<ClientBuilder> =
        Arc::new(move |_: &TimeoutConfig| Ok(Arc::clone(&shared) as Arc<dyn HttpTransport>));
    let factory = DefaultProviderFactory::new(client, SdkEnvironment::default());
    let mut config = ProviderConfig::new("custom", "chat_completions", "https://fixture.test/v1");
    let mut model = ModelInfo::new("custom/test", "Test", "Test", "custom", "byok");
    model.transport = "chat_completions".into();
    config.models = vec![model.post_init()];
    config.api_key = "synthetic".into();
    config.retry_config = Some(RetryConfig { max_retries: 0, ..RetryConfig::default() });
    factory.create(config).unwrap()
}

fn stream_request(timeout: f64) -> ProviderRequest {
    ProviderRequest {
        messages: vec![json!({"role": "user", "content": "Hello"})],
        tools: None,
        stream: true,
        timeout,
        options: Default::default(),
    }
}

fn event_stream(pieces: Vec<Piece>) -> Arc<ScriptedTransport> {
    Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into())],
        pieces,
    }]))
}

#[tokio::test(start_paused = true)]
async fn timeout_detects_stream_inactivity() {
    let transport = event_stream(vec![Piece::Hold]);
    let provider = provider_over(&transport);
    let started = tokio::time::Instant::now();
    let mut stream = provider.generate_stream(stream_request(1.0));
    let error = loop {
        match stream.next().await {
            Some(Ok(_)) => continue,
            Some(Err(error)) => break error,
            None => panic!("the stream ended instead of timing out"),
        }
    };
    assert_eq!(error.kind, ErrorKind::Timeout, "{error:?}");
    assert!(error.message.ends_with("was inactive for 1.0s"), "{}", error.message);
    assert_eq!(started.elapsed(), Duration::from_secs(1));
    drop(stream);
    provider.close().await;
}

/// A hosted server has `RESPONSE_START_SECONDS` to answer with its headers, then may stay
/// silent for the request's whole timeout between chunks.
#[tokio::test(start_paused = true)]
async fn a_hosted_server_has_five_minutes_to_start_and_the_request_timeout_between_chunks() {
    use sylvia_provider::types::{RESPONSE_START_SECONDS, SILENCE_SECONDS};
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Hold]));
    let provider = provider_over(&transport);
    let started = tokio::time::Instant::now();
    let error = provider.generate_stream(stream_request(SILENCE_SECONDS)).next().await.unwrap().unwrap_err();
    assert_eq!(error.kind, ErrorKind::Timeout, "{error:?}");
    assert_eq!(started.elapsed(), Duration::from_secs_f64(RESPONSE_START_SECONDS));
    let transport = event_stream(vec![
        Piece::Delay(Duration::from_secs_f64(SILENCE_SECONDS - 1.0)),
        Piece::Bytes(chunk_bytes("token", Some("stop"))),
        Piece::Hold,
    ]);
    let provider = provider_over(&transport);
    let mut stream = provider.generate_stream(stream_request(SILENCE_SECONDS));
    assert_eq!(stream.next().await.unwrap().unwrap().content, "token");
    drop(stream);
    provider.close().await;
}

#[tokio::test(start_paused = true)]
async fn timeout_resets_when_stream_chunks_arrive() {
    for terminal in [true, false] {
        let mut pieces = Vec::new();
        for index in 0..4 {
            pieces.push(Piece::Delay(Duration::from_secs(4)));
            pieces.push(Piece::Bytes(chunk_bytes("token", (terminal && index == 3).then_some("stop"))));
        }
        // Python's test fakes the SDK iterator, which ends at the wire's `[DONE]`: both variants
        // end there, so only the finish reason differs.
        pieces.push(Piece::Bytes(
            b"data: [DONE]

"
            .to_vec(),
        ));
        let transport = event_stream(pieces);
        let provider = provider_over(&transport);
        let started = tokio::time::Instant::now();
        let mut stream = provider.generate_stream(stream_request(10.0));
        let mut contents = Vec::new();
        let mut failure = None;
        while let Some(item) = stream.next().await {
            match item {
                Ok(chunk) => contents.push(chunk.content),
                Err(error) => {
                    failure = Some(error);
                    break;
                }
            }
        }
        assert_eq!(started.elapsed(), Duration::from_secs(16), "terminal {terminal}");
        assert_eq!(contents, vec!["token"; 4], "terminal {terminal}");
        match failure {
            None => assert!(terminal),
            Some(error) => {
                assert!(!terminal, "{error:?}");
                assert_eq!(error.kind, ErrorKind::IncompleteStream, "{error:?}");
            }
        }
        drop(stream);
        provider.close().await;
    }
}

#[tokio::test]
async fn stream_cancellation_closes_transport_without_resubmission() {
    let partial = format!(
        "data: {}\n\n",
        json!({"id": "x", "object": "chat.completion.chunk", "created": 1, "model": "test",
               "choices": [{"index": 0, "delta": {"content": "partial"}, "finish_reason": null}]})
    );
    let transport = Arc::new(ScriptedTransport::new(vec![ScriptedReply::Respond {
        status: 200,
        headers: vec![("content-type".into(), "text/event-stream".into())],
        pieces: vec![Piece::Bytes(partial.into_bytes()), Piece::Hold],
    }]));
    let shared = Arc::clone(&transport);
    let client: Arc<ClientBuilder> =
        Arc::new(move |_: &TimeoutConfig| Ok(Arc::clone(&shared) as Arc<dyn HttpTransport>));
    let factory = DefaultProviderFactory::new(client, SdkEnvironment::default());
    let mut config = ProviderConfig::new("custom", "chat_completions", "https://synthetic.invalid/v1");
    let mut model = ModelInfo::new("custom/test", "Test", "Test", "custom", "byok");
    model.transport = "chat_completions".into();
    config.models = vec![model.post_init()];
    config.api_key = "synthetic".into();
    config.retry_config = Some(RetryConfig { max_retries: 2, ..RetryConfig::default() });
    let provider = factory.create(config).unwrap();
    let request = ProviderRequest {
        messages: vec![json!({"role": "user", "content": "Continue"})],
        tools: None,
        stream: true,
        timeout: 30.0,
        options: Default::default(),
    };
    let mut stream = provider.generate_stream(request);
    let first = stream.next().await.expect("a first chunk").expect("not an error");
    assert_eq!(first.content, "partial");
    // The consumer stops: Python's task is cancelled and the stream closed.
    drop(stream);
    tokio::task::yield_now().await;
    assert_eq!(transport.requests().len(), 1, "the request is never sent again");
    provider.close().await;
    assert_eq!(transport.requests().len(), 1);
}
