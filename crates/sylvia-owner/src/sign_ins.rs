//! Which connections had their sign-in or key refused, for Settings to mark.
//!
//! A connection's own status only says that a sign-in is saved; whether the service still takes it
//! is known when a reply is asked for. So every provider a session gets is watched, whatever its
//! kind: a refusal is noted in the owner's settings file, which outlives a restart, and the first
//! answer after it takes the note away. The refusal itself says which connection it came from and
//! what that connection needs.

use futures_util::StreamExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_provider::error::{ErrorKind, ProviderError, ProviderResult, WaitedOn};
use sylvia_provider::hooks::HookManager;
use sylvia_provider::provider::{BoxFuture, ChunkStream, Provider, ProviderRequest};
use sylvia_provider::sign_in::{SignIn, SignInNeeded};
use sylvia_provider::types::{ModelInfo, ProviderResponse};

/// What the connection needs, for the reply that failed, the story and Settings to say.
fn needed(provider: &dyn Provider, failure: &ProviderError) -> Option<SignInNeeded> {
    let model = provider.model_info()?;
    let refused = SignIn::refused(&model.transport);
    let sign_in = match SignIn::signed_out(&model.transport) {
        Some(signed_out) if failure.signed_out => signed_out,
        _ => refused,
    };
    Some(SignInNeeded { provider_id: model.provider_key.clone(), sign_in })
}

/// Notes that this connection's sign-in was refused (`true`) or taken (`false`).
pub type Note = Box<dyn Fn(bool) + Send + Sync>;

/// A provider whose answers and refusals tell whether its sign-in works.
pub struct WatchedSignIn {
    provider: Arc<dyn Provider>,
    /// Whether the note says refused, so an answer writes nothing when there is nothing to take
    /// away.
    refused: AtomicBool,
    note: Note,
}

impl WatchedSignIn {
    /// Watch `provider`; `refused` is what the note says now.
    pub fn new(provider: Arc<dyn Provider>, refused: bool, note: Note) -> Self {
        Self { provider, refused: AtomicBool::new(refused), note }
    }

    /// An answer (`None`) or a failure. Only a refused sign-in and an answer say anything about the
    /// sign-in; a lost connection, a used-up allowance or one refused request leaves the note as it
    /// is, and so does an account that nobody is signed in to, which says so itself.
    fn observed<T>(&self, outcome: ProviderResult<T>) -> ProviderResult<T> {
        match outcome {
            Ok(answer) => {
                if self.refused.swap(false, Ordering::Relaxed) {
                    (self.note)(false);
                }
                Ok(answer)
            }
            Err(error) if error.is(ErrorKind::Authentication) && error.request_refused.is_none() => {
                if !error.signed_out {
                    self.refused.store(true, Ordering::Relaxed);
                    (self.note)(true);
                }
                let sign_in = needed(self.provider.as_ref(), &error);
                Err(ProviderError { sign_in: sign_in.map(Box::new), ..error })
            }
            // A wait the service asked for is told by the connection's name.
            Err(error) if error.asked_wait().is_some() => {
                let waited_on = self.provider.model_info().map(|model| {
                    let (provider_id, name) = (model.provider_key.clone(), model.provider_name.clone());
                    Box::new(WaitedOn { provider_id, name })
                });
                Err(ProviderError { waited_on, ..error })
            }
            Err(error) => Err(error),
        }
    }
}

impl Provider for WatchedSignIn {
    fn model_info(&self) -> Option<&ModelInfo> {
        self.provider.model_info()
    }

    fn generate(&self, request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async move { self.observed(self.provider.generate(request).await) })
    }

    fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
        Box::pin(self.provider.generate_stream(request).map(|item| self.observed(item)))
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        self.provider.close()
    }

    fn release_idle(&self) -> BoxFuture<'_, ()> {
        self.provider.release_idle()
    }

    fn hooks(&self) -> Option<&HookManager> {
        self.provider.hooks()
    }

    fn wrapped(&self) -> Option<&dyn Provider> {
        Some(self.provider.as_ref())
    }

    fn request_representation(
        &self,
        messages: &[Json],
        tools: Option<&[Json]>,
        options: &JsonMap,
    ) -> Option<ProviderResult<JsonMap>> {
        self.provider.request_representation(messages, tools, options)
    }

    fn record_context_fit(&self, context: &JsonMap) -> bool {
        self.provider.record_context_fit(context)
    }

    fn set_audit_context(&self, context: &JsonMap) -> bool {
        self.provider.set_audit_context(context)
    }

    fn base_url(&self) -> Option<&str> {
        self.provider.base_url()
    }
}
