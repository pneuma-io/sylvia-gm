//! What every command handler shares: the dispatch context, a command's failure and result,
//! and the required-text parameter check.
//!
//! Kept apart from [`crate::dispatch`], which imports every command file, so the handlers don't
//! import the router.

use crate::services::ProviderResolver;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_base::{CodedError, Json, JsonMap};
use sylvia_provider::error::ProviderError;
use sylvia_store::{StoreError, StoreHandle};

/// One handle per owner service, cloned for each request.
#[derive(Clone)]
pub struct DispatchContext {
    /// `owner_id` from the launch envelope.
    pub owner_id: String,
    /// The folder holding the database.
    pub storage_root: PathBuf,
    /// The run loop starts only after the launch handshake is verified, so this is true
    /// whenever a command runs.
    pub handshake_verified: bool,
    /// A replacement GM system prompt; `None` in the product.
    pub gm_system_prompt: Option<Arc<str>>,
    pub store: StoreHandle,
    /// Narration and provider-work leases, shared with the session loop's lifecycle hooks.
    pub leases: crate::leases::Leases,
    pub providers: Option<Arc<dyn ProviderResolver>>,
    /// Built at launch over the GM turn's owner reads. `None` only in a context a unit test
    /// builds by hand.
    pub campaign_loop: Option<Arc<sylvia_agent::session_loop::campaign::CampaignSessionLoop>>,
    /// The bundled package sources (the shipped Ruleset, Setting, Plan and archives), built
    /// once at launch.
    pub bundled: Arc<sylvia_app::bundled_packages::BundledPackages>,
    /// Writes a `provider_warning` record to local diagnostics.
    pub record_provider_warning: Arc<dyn Fn(&str) + Send + Sync>,
}

impl std::fmt::Debug for DispatchContext {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DispatchContext")
            .field("owner_id", &self.owner_id)
            .field("storage_root", &self.storage_root)
            .field("providers", &self.providers.is_some())
            .field("campaign_loop", &self.campaign_loop.is_some())
            .finish_non_exhaustive()
    }
}

/// Why a command failed, as the run loop replies to it and records it.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// The reply carries the error's code and message. Diagnostics records its `error_type`,
    /// or `CommandRejected` when it names none.
    Rejected(CodedError),
    /// The reply's code and player-facing sentence come from
    /// `sylvia_provider::reply::provider_error_reply`.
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

/// A parameter that must be a nonempty string.
pub fn required_text(params: &JsonMap, key: &str) -> Result<String, Failure> {
    match params.get(key) {
        Some(Json::String(value)) if !value.is_empty() => Ok(value.clone()),
        _ => Err(Failure::protocol(format!("{key} must be a nonempty string"))),
    }
}
