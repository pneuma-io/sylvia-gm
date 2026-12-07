//! Python test audit (lane 4): `test_provider_release_on_stop.py`'s wrapper tests, ported.
//!
//! - `test_every_wrapper_forwards_release_once`: each provider wrapper the GM builds hands
//!   `release_idle` to the provider it wraps, once;
//! - `test_the_full_gm_chain_forwards_release_to_the_concrete_provider`: the whole chain, built in
//!   the test's order, reaches the concrete provider once;
//! - `test_the_default_release_does_nothing_and_leaves_the_provider_usable`: a provider that does
//!   not define `release_idle` gets the trait's default, which does nothing, and stays usable.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use sylvia_agent::working_context::{WorkingContextOptions, WorkingContextProvider};
use sylvia_provider::admin_audit::AdminAuditedProvider;
use sylvia_provider::context_fit::ContextFittingProvider;
use sylvia_provider::provider::{BoxFuture, ChunkStream, FakeProvider, Provider, ProviderRequest};
use sylvia_provider::reasoning::{ReasoningSelection, TurnReasoningProvider};
use sylvia_provider::request_metadata::SessionBoundRequestMetadataProvider;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::ProviderResult;

/// Python's `_KeepingProvider`: counts its releases.
#[derive(Default)]
struct Keeping {
    releases: AtomicUsize,
}

impl Provider for Keeping {
    fn model_info(&self) -> Option<&ModelInfo> {
        None
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("no request is sent")
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!("no request is sent")
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn release_idle(&self) -> BoxFuture<'_, ()> {
        self.releases.fetch_add(1, Ordering::SeqCst);
        Box::pin(async {})
    }
}

/// Python's `_SilentProvider`: no `release_idle` of its own.
struct Silent;

impl Provider for Silent {
    fn model_info(&self) -> Option<&ModelInfo> {
        None
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("no request is sent")
    }
    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        unreachable!("no request is sent")
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

fn selection() -> ReasoningSelection {
    ReasoningSelection {
        requested: None,
        effective: None,
        control: None,
        transport: None,
        scope: "mode_default".into(),
    }
}

fn working(inner: Arc<dyn Provider>) -> WorkingContextProvider {
    WorkingContextProvider::new(inner, WorkingContextOptions::new(Arc::new(|_| Box::pin(async { Ok(()) }))))
}

fn admin(inner: Arc<dyn Provider>, session: &str) -> AdminAuditedProvider {
    AdminAuditedProvider::new(inner, Arc::new(|_| {}), session, "dm", "", "", "")
}

/// Each wrapper the test lists, around `inner`.
fn wrappers(inner: Arc<dyn Provider>) -> Vec<(&'static str, Arc<dyn Provider>)> {
    vec![
        ("context_fit", Arc::new(ContextFittingProvider::new(Arc::clone(&inner), false))),
        ("turn_reasoning", Arc::new(TurnReasoningProvider::new(Arc::clone(&inner), selection(), None))),
        ("admin_audit", Arc::new(admin(Arc::clone(&inner), "session-wrap"))),
        (
            "session_request_metadata",
            Arc::new(SessionBoundRequestMetadataProvider::new(
                Arc::clone(&inner),
                vec![("x-example".into(), "1".into())],
            )),
        ),
        ("working_context", Arc::new(working(inner))),
    ]
}

#[tokio::test]
async fn every_wrapper_forwards_release_once() {
    for index in 0..5 {
        let inner = Arc::new(Keeping::default());
        let (name, outer) = wrappers(inner.clone() as Arc<dyn Provider>).swap_remove(index);
        outer.release_idle().await;
        assert_eq!(inner.releases.load(Ordering::SeqCst), 1, "{name}");
    }
}

#[tokio::test]
async fn the_full_gm_chain_forwards_release_to_the_concrete_provider() {
    let inner = Arc::new(Keeping::default());
    let mut chain: Arc<dyn Provider> = inner.clone();
    chain = Arc::new(SessionBoundRequestMetadataProvider::new(chain, vec![("x-example".into(), "1".into())]));
    chain = Arc::new(admin(chain, "s"));
    chain = Arc::new(TurnReasoningProvider::new(chain, selection(), None));
    chain = Arc::new(ContextFittingProvider::new(chain, false));
    chain = Arc::new(working(chain));
    chain.release_idle().await;
    assert_eq!(inner.releases.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn the_default_release_does_nothing_and_leaves_the_provider_usable() {
    Silent.release_idle().await;
    let fake = FakeProvider::new(
        vec![ProviderResponse { content: Some("still here".into()), ..Default::default() }],
        Vec::new(),
    );
    fake.release_idle().await;
    let response = fake
        .generate(ProviderRequest {
            messages: vec![serde_json::json!({"role": "user", "content": "hello"})],
            tools: None,
            stream: false,
            timeout: 60.0,
            options: Default::default(),
        })
        .await
        .unwrap();
    assert_eq!(response.content.as_deref(), Some("still here"));
}
