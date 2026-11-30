//! Python test audit (`test_native_gemini_provider.py::
//! test_native_cancel_closes_http_stream_without_resubmitting`): a consumer that stops a native
//! Gemini stream after its first chunk closes the HTTP body (Python's `aclose`), and the
//! provider never sends the request again.
//!
//! The Python test's server sends one SSE event (`partial`) and then waits forever; the test
//! reads the first chunk, closes the stream, and checks the body was closed once and one request
//! was made. Here the body is a script of that event and a hold, and closing it is its drop.

use futures_util::StreamExt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use sylvia_base::JsonMap;
use sylvia_provider::gemini::GeminiProvider;
use sylvia_provider::http::{BodyStream, HttpRequest, HttpResponse, HttpTransport, TransportError};
use sylvia_provider::provider::BoxFuture;
use sylvia_provider::types::ModelInfo;
use sylvia_provider::{Provider, ProviderRequest};

/// One SSE event, then nothing more until the body is dropped.
struct WaitingBody {
    sent: bool,
    closed: Arc<AtomicUsize>,
}

impl BodyStream for WaitingBody {
    fn next_piece(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>> {
        Box::pin(async move {
            if !self.sent {
                self.sent = true;
                return Some(Ok(br#"data: {"candidates":[{"content":{"parts":[{"text":"partial"}]}}]}"#
                    .iter()
                    .chain(b"\n\n")
                    .copied()
                    .collect()));
            }
            std::future::pending().await
        })
    }
}

impl Drop for WaitingBody {
    fn drop(&mut self) {
        self.closed.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Default)]
struct Waiting {
    requests: Mutex<Vec<HttpRequest>>,
    closed: Arc<AtomicUsize>,
}

impl HttpTransport for Waiting {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        self.requests.lock().unwrap().push(request);
        let body = WaitingBody { sent: false, closed: Arc::clone(&self.closed) };
        Box::pin(async move {
            Ok(HttpResponse {
                status: 200,
                headers: vec![("content-type".into(), "text/event-stream".into())],
                body: Box::new(body),
            })
        })
    }
}

#[tokio::test]
async fn closing_a_native_stream_closes_its_body_without_resending() {
    let transport = Arc::new(Waiting::default());
    let mut info = ModelInfo::new("test/gemini-2.5-flash", "Model", "Test Provider", "byok", "byok");
    info.transport = "gemini_generate_content".into();
    let provider = GeminiProvider::new(
        "https://standin.test/v1beta",
        "test-key-not-a-secret",
        info.post_init(),
        Vec::new(),
        transport.clone(),
    );
    let request = ProviderRequest {
        messages: vec![serde_json::json!({"role": "user", "content": "Test"})],
        tools: None,
        stream: true,
        timeout: 30.0,
        options: JsonMap::new(),
    };
    let mut stream = provider.generate_stream(request);
    let first = stream.next().await.expect("a first chunk").expect("not an error");
    assert_eq!(first.content, "partial");
    assert_eq!(transport.closed.load(Ordering::SeqCst), 0, "the body is still open while the stream is");
    // Python's `await stream.aclose()`.
    drop(stream);
    assert_eq!(transport.closed.load(Ordering::SeqCst), 1, "closing the stream closes the body once");
    assert_eq!(transport.requests.lock().unwrap().len(), 1, "the request is not sent again");
    provider.close().await;
    assert_eq!(transport.requests.lock().unwrap().len(), 1);
}
