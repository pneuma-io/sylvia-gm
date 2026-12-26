//! The provider resolver the dispatch context holds. It is a trait because tests stand in for
//! it: `opening_preflights_match_python` (`tests/opening_preflight_vectors.rs`) and
//! `a_041_next_reply_choice_applies_to_one_more_reply_then_is_cleared` (`run.rs`).

use futures_util::future::BoxFuture;
use std::sync::Arc;
use sylvia_base::{CodedResult, Json};
use sylvia_domain::session::SessionRecord;
use sylvia_provider::provider::Provider;

pub trait ProviderResolver: Send + Sync {
    /// The provider that answers this session. A failure is a coded reply, never a provider
    /// error.
    fn resolve<'a>(&'a self, session: &'a SessionRecord) -> BoxFuture<'a, CodedResult<Arc<dyn Provider>>>;

    /// Whether this model's window is what its own server said when it was last asked for a
    /// reply. True for a model no local server answers for.
    fn window_was_read(&self, _model_id: &str) -> bool {
        true
    }

    /// Whether the connection's address for this model is this computer or its local network,
    /// whichever kind of connection it was saved as.
    fn at_home_address(&self, _model_id: &str) -> bool {
        false
    }

    fn model_choices(&self) -> BoxFuture<'_, CodedResult<Vec<Json>>>;

    /// Rebuild from `storage_root/config.yaml`.
    fn reload(&self) -> BoxFuture<'_, CodedResult<()>>;
}
