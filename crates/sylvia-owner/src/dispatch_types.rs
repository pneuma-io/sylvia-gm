//! What every command handler shares: the dispatch context and a command's failure and result.
//!
//! Kept apart from [`crate::dispatch`], which imports every command file, so the handlers don't
//! import the router.

use crate::services::ProviderResolver;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_agent::session_loop::campaign::CampaignSessionLoop;
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_base::{CodedError, Json};
use sylvia_commands::CommandHost;
use sylvia_provider::error::ProviderError;
use sylvia_store::{StoreError, StoreHandle};

/// One handle per owner service, cloned for each request.
#[derive(Clone)]
pub struct DispatchContext {
    /// What the player's commands run on, whose fields are this context's too: the `owner_id`
    /// from the launch envelope, the store and the bundled package sources.
    pub host: CommandHost,
    /// The folder holding the database.
    pub storage_root: PathBuf,
    pub(crate) reads: sylvia_app::authority::campaign_reads::CampaignReads,
    /// The files the player is choosing from to bring in.
    pub(crate) import_reviews: Arc<sylvia_app::import_review::ImportReviews>,
    /// Narration and provider-work leases, shared with the session loop's lifecycle hooks.
    pub leases: crate::leases::Leases,
    pub providers: Arc<dyn ProviderResolver>,
    /// The model names each service listed to this owner, by service.
    pub(crate) listed_models: Arc<std::sync::Mutex<std::collections::BTreeSet<(String, String)>>>,
    /// The GM turn's session loop over this owner's reads, with the leases as its hooks.
    pub campaign_loop: Arc<CampaignSessionLoop>,
    /// Writes a `provider_warning` record to local diagnostics.
    pub record_provider_warning: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::ops::Deref for DispatchContext {
    type Target = CommandHost;

    fn deref(&self) -> &CommandHost {
        &self.host
    }
}

impl DispatchContext {
    /// The owner `owner_id`'s context over `store`: providers from `storage_root/config.yaml`,
    /// default leases, and a session loop whose reads also execute this owner's mechanics.
    pub fn new(
        owner_id: String,
        storage_root: PathBuf,
        store: StoreHandle,
        bundled: Arc<BundledPackages>,
    ) -> Self {
        let leases = crate::leases::Leases::with_defaults(store.clone());
        let owner = crate::owner_reads::OwnerReads::for_owner(store.clone(), owner_id.clone());
        let reads = owner.reads.clone();
        let campaign_loop = Arc::new(CampaignSessionLoop::new(Arc::new(owner), leases.loop_hooks()));
        Self {
            providers: Arc::new(crate::providers::OwnerProviders::new(&storage_root)),
            import_reviews: Arc::new(sylvia_app::import_review::ImportReviews::starting(&storage_root)),
            listed_models: Arc::default(),
            host: CommandHost {
                owner_id,
                store,
                saved_characters: Some(storage_root.as_path().into()),
                bundled,
            },
            storage_root,
            reads,
            leases,
            campaign_loop,
            record_provider_warning: Arc::new(|_: &str| {}),
        }
    }
}

impl std::fmt::Debug for DispatchContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DispatchContext")
            .field("owner_id", &self.owner_id)
            .field("storage_root", &self.storage_root)
            .finish_non_exhaustive()
    }
}

/// Why a command failed, as the run loop replies to it and records it.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The reply carries the error's code and message. Diagnostics records its `error_type`,
    /// or `CommandRejected` when it names none.
    Rejected(CodedError),
    /// A provider failure: the reply's code and player-facing sentence come from the provider's
    /// error reply.
    Provider(ProviderError),
    /// The reply is the fixed `internal_error` text; diagnostics records `error_type`.
    Internal { error_type: &'static str },
}

impl From<ProviderError> for Failure {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

impl From<StoreError> for Failure {
    /// A coded store error is a rejection; anything else is an internal fault.
    fn from(error: StoreError) -> Self {
        match error.rejection() {
            Some(error) => Failure::from(error),
            None => Self::Internal { error_type: "RuntimeError" },
        }
    }
}

impl Failure {
    /// A malformed request: code `command_rejected`.
    pub fn protocol(message: impl Into<String>) -> Self {
        Self::Rejected(crate::commands::params::protocol(&message.into()))
    }
}

impl From<CodedError> for Failure {
    /// A handler's coded error. The code `internal_error` marks an internal fault.
    fn from(error: CodedError) -> Self {
        if error.code == "internal_error" {
            Self::Internal { error_type: error.error_type.unwrap_or("RuntimeError") }
        } else {
            Self::Rejected(error)
        }
    }
}

/// The outcome of one command.
pub type DispatchResult = Result<Json, Failure>;
