//! The types every command handler uses: the dispatch context, a command's failure and result,
//! and the parameter check Python's dispatch shares with the handlers.
//!
//! A leaf, apart from the services it carries: the router ([`crate::dispatch`]) imports every
//! command file, so the handlers take these from here, not from the router.

use crate::services::{ProviderResolver, SessionLoop};
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_provider::error::ProviderError;
use sylvia_store::{StoreError, StoreHandle};

/// The code a known but unported command answers with.
pub const PORT_PENDING: &str = "rust_port_pending";

/// What handlers get: Python's `DispatchContext`, one handle per service.
///
/// Cloned per request with `method` set. A field is `None` until the lane that owns the service
/// lands it: the provider resolver and session loop (lane 4).
#[derive(Clone)]
pub struct DispatchContext {
    /// `owner_id` from the launch envelope.
    pub owner_id: String,
    /// The folder holding the database: Python's `storage_root`.
    pub storage_root: PathBuf,
    /// The launch handshake was verified (the supervisor's `handshake_verified`). The run loop
    /// only starts after it is, so this is true whenever a command runs.
    pub handshake_verified: bool,
    /// The command being answered: `ctx.method`.
    pub method: String,
    /// `gm_system_prompt`: a replacement GM system prompt, `None` in the product.
    pub gm_system_prompt: Option<Arc<str>>,
    /// The application owner's store (lane 3): Python's `application_owner` and the bus reads
    /// that go through it.
    pub store: StoreHandle,
    /// The supervisor's narration and provider-work leases (`LocalOwnerSupervisor`'s lease
    /// tracking), shared with the loop's lifecycle hooks.
    pub leases: crate::leases::Leases,
    /// `provider_resolver`, `model_choices` and `reload_provider_resolver` (lane 4).
    pub providers: Option<Arc<dyn ProviderResolver>>,
    /// `session_loop` (lane 4).
    pub session_loop: Option<Arc<dyn SessionLoop>>,
    /// `session_loop` as the commands use it: lane 4's `CampaignSessionLoop`, built at launch
    /// over the GM turn's owner reads. `None` only in a context a unit test builds by hand.
    pub campaign_loop: Option<Arc<sylvia_agent::session_loop::campaign::CampaignSessionLoop>>,
    /// The bundled package sources (the shipped Ruleset, Setting, Plan and archives), built once at
    /// launch from [`crate::util::source_root`].
    pub bundled: Arc<sylvia_app::bundled_packages::BundledPackages>,
    /// `record_provider_warning(code)`: a `provider_warning` record in local diagnostics.
    pub record_provider_warning: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for DispatchContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DispatchContext")
            .field("owner_id", &self.owner_id)
            .field("storage_root", &self.storage_root)
            .field("method", &self.method)
            .field("providers", &self.providers.is_some())
            .field("session_loop", &self.session_loop.is_some())
            .field("campaign_loop", &self.campaign_loop.is_some())
            .finish_non_exhaustive()
    }
}

/// Why a command failed, as the run loop needs it.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Python's `AuthorityError`, `ConfigError`, `OwnerProtocolError` or `ValueError` branch:
    /// the reply carries the error's code and message. Local diagnostics records the error's
    /// `error_type`, or `CommandRejected` when it names none.
    Rejected(CodedError),
    /// Python's `ProviderError` branch: the reply's code and player-facing sentence come from
    /// `sylvia_provider::reply::provider_error_reply`, and diagnostics records the class.
    Provider(ProviderError),
    /// Any other exception: the reply is the fixed `internal_error` text.
    Internal {
        /// The exception class name Python would record.
        error_type: &'static str,
    },
}

impl From<ProviderError> for Failure {
    fn from(error: ProviderError) -> Self {
        Self::Provider(error)
    }
}

impl From<StoreError> for Failure {
    /// A store failure as Python's owner sees it: a coded error is a rejection; a SQLite or
    /// other exception is an internal fault (Python's `except Exception`); a store path not
    /// ported yet is an internal fault too, never a Python outcome.
    fn from(error: StoreError) -> Self {
        // Lane 3's `rejection()` is the one place that decides which store failures Python's
        // owner catches.
        match error.rejection() {
            Some(error) => Failure::from(error),
            None => Self::Internal { error_type: "RuntimeError" },
        }
    }
}

impl Failure {
    /// `OwnerProtocolError(message)`: code `command_rejected`.
    pub fn protocol(message: impl Into<String>) -> Self {
        Self::Rejected(CodedError::rejected(message).with_error_type("OwnerProtocolError"))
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

/// `_required_text(payload, key)`.
pub fn required_text(params: &JsonMap, key: &str) -> Result<String, Failure> {
    match params.get(key) {
        Some(Json::String(value)) if !value.is_empty() => Ok(value.clone()),
        _ => Err(Failure::protocol(format!("{key} must be a nonempty string"))),
    }
}
