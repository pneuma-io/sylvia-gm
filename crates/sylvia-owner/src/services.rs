//! The provider resolver the dispatch context holds, a trait so tests can stand in for it.

use futures_util::future::BoxFuture;
use std::sync::Arc;
use sylvia_base::{CodedResult, Json};
use sylvia_domain::session::SessionRecord;
use sylvia_provider::provider::Provider;

pub trait ProviderResolver: Send + Sync {
    /// The provider that answers this session. A failure is a coded reply, never a provider
    /// error.
    fn resolve<'a>(&'a self, session: &'a SessionRecord) -> BoxFuture<'a, CodedResult<Arc<dyn Provider>>>;

    fn model_choices(&self) -> BoxFuture<'_, CodedResult<Vec<Json>>>;

    /// Rebuild from `storage_root/config.yaml`.
    fn reload(&self) -> BoxFuture<'_, CodedResult<()>>;
}
