//! The application owner as the Builder's submit branch uses it
//! (`sylvia_agent::builder::turn::BuilderOwner`), over the dispatch context's store (lane 1's B3b,
//! reviewed by lane 5).

use crate::dispatch_types::DispatchContext;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_app::reusable_participants::ReusableParticipant;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};
use sylvia_provider::BoxFuture;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

/// The owner's store, storage root and bundled packages.
pub struct DispatchBuilderOwner {
    store: StoreHandle,
    storage_root: PathBuf,
    bundled: Arc<BundledPackages>,
}

impl DispatchBuilderOwner {
    pub fn new(ctx: &DispatchContext) -> Self {
        Self {
            store: ctx.store.clone(),
            storage_root: ctx.storage_root.clone(),
            bundled: Arc::clone(&ctx.bundled),
        }
    }
}

impl sylvia_agent::builder::turn::BuilderOwner for DispatchBuilderOwner {
    fn append_agent_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>> {
        Box::pin(async move {
            self.store
                .append_agent_message(session_id, message_id, kind, content)
                .await
                .map_err(crate::commands::params::store_error)
        })
    }

    fn store(&self) -> &StoreHandle {
        &self.store
    }

    fn storage_root(&self) -> &Path {
        &self.storage_root
    }

    fn bundled(&self) -> &Arc<BundledPackages> {
        &self.bundled
    }

    fn campaign_creation_catalog(&self, store: &AuthorityStore) -> StoreResult<Vec<JsonMap>> {
        crate::creation_catalog::campaign_creation_catalog(&self.storage_root, store, &self.bundled, true)
    }

    fn reusable_participant_catalog(&self, store: &AuthorityStore) -> StoreResult<Vec<ReusableParticipant>> {
        crate::creation_catalog::default_reusable_participant_catalog(
            &self.storage_root,
            store,
            &self.bundled,
        )
    }
}
