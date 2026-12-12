//! Configuration: `src/sylvia_gm/config`.
//!
//! - [`env`]: `_env.py`, the `SYLVIA_GM_` overrides, over an [`env::Environment`] snapshot.
//! - [`merge`]: `_merge.py`, `deep_merge`.
//! - [`resolver`]: `_resolver.py`, `${VAR}` resolution.
//! - [`protection`]: `_credential_protection.py`, current-user DPAPI on Windows and the
//!   AES-256-GCM key file on Linux.
//! - [`user_settings`]: `_user_settings.py`, the owner-local `config.yaml`.
//! - [`loader`]: `loader.py`, `load_config` and the configuration model.
//! - [`host_browser`]: `_host_browser.py`, opening an address in the person's browser.
//! - [`presets`] and [`provider_settings`]: the read-only part of `provider_settings.py`.
//!
//! Documents are [`Data`] trees, the values `yaml.safe_load` returns.

pub mod chatgpt_settings;
pub mod claude_settings;
pub(crate) mod data;
pub mod discovery;
pub mod env;
pub mod host_browser;
pub mod loader;
pub mod merge;
pub mod presets;
pub mod protection;
pub mod provider_settings;
pub mod provider_writes;
pub mod resolver;
mod typed;
pub mod user_settings;
pub mod validation;

pub use data::{from_json as data_from_json, reply_json};
pub use loader::{
    default_config_path, load_config, provider_credentials, ProviderDef, Secret, SylviaGMConfig,
};
pub use sylvia_base::yaml::Data;

use std::sync::{Condvar, Mutex};
use std::thread::ThreadId;

/// How loading or saving configuration fails. [`ConfigFailure::class_name`] names each the way
/// the owner records it (`error_type`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigFailure {
    /// A settings problem the person can fix (`ConfigError`).
    #[error("{0}")]
    Config(String),
    /// A value refused (`ValueError`): a number out of range, a NUL in text, a proxy variable or
    /// an address that cannot be used.
    #[error("{0}")]
    Invalid(String),
    /// An address the HTTP client cannot parse (`InvalidURL`).
    #[error("{0}")]
    InvalidUrl(String),
    /// A settings file that is not UTF-8 (`UnicodeDecodeError`).
    #[error("{0}")]
    NotUtf8File(String),
    /// An environment value that is not UTF-8 (`UnicodeError`).
    #[error("{0}")]
    NotUtf8Environment(String),
    /// Overrides that are not JSON (`JSONDecodeError`).
    #[error("{0}")]
    NotJson(String),
    /// A configuration file that does not exist (`FileNotFoundError`).
    #[error("{0}")]
    Missing(String),
    /// A configuration file that could not be read (`OSError`).
    #[error("{0}")]
    Unreadable(String),
    /// A document that contains itself (`RecursionError`).
    #[error("{0}")]
    SelfContaining(String),
    /// A value of a type that cannot be used here (`TypeError`), such as one JSON cannot hold.
    #[error("{0}")]
    WrongType(String),
    /// A JSON value that is not an object where one is read as one (`AttributeError`).
    #[error("{0}")]
    NotAnObject(String),
    /// What reading or writing YAML raised.
    #[error("{0}")]
    Yaml(sylvia_base::yaml::YamlError),
}

impl ConfigFailure {
    pub(crate) fn config(message: impl Into<String>) -> Self {
        Self::Config(message.into())
    }

    /// Whether this is a `ConfigError`.
    pub fn is_config_error(&self) -> bool {
        matches!(self, Self::Config(_))
    }

    /// The class the owner records for it (`error_type`).
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::Config(_) => "ConfigError",
            Self::Invalid(_) => "ValueError",
            Self::InvalidUrl(_) => "InvalidURL",
            Self::NotUtf8File(_) => "UnicodeDecodeError",
            Self::NotUtf8Environment(_) => "UnicodeError",
            Self::NotJson(_) => "JSONDecodeError",
            Self::Missing(_) => "FileNotFoundError",
            Self::Unreadable(_) => "OSError",
            Self::SelfContaining(_) => "RecursionError",
            Self::WrongType(_) => "TypeError",
            Self::NotAnObject(_) => "AttributeError",
            Self::Yaml(error) => error.class_name(),
        }
    }

    /// Whether the owner answers it as a rejection: a `ConfigError`, or a refused value
    /// (`ValueError` and its subclasses), YAML's included.
    fn rejected(&self) -> bool {
        match self {
            Self::Config(_)
            | Self::Invalid(_)
            | Self::NotUtf8File(_)
            | Self::NotUtf8Environment(_)
            | Self::NotJson(_) => true,
            Self::Yaml(error) => {
                matches!(
                    error.class_name(),
                    "ValueError" | "UnicodeError" | "UnicodeDecodeError" | "JSONDecodeError"
                )
            }
            Self::InvalidUrl(_)
            | Self::Missing(_)
            | Self::Unreadable(_)
            | Self::SelfContaining(_)
            | Self::WrongType(_)
            | Self::NotAnObject(_) => false,
        }
    }

    /// The owner's reply error for a rejection, `command_rejected` with its class as
    /// `error_type`; `None` for anything else, which the owner reports as an internal error.
    pub fn rejection(&self) -> Option<sylvia_base::CodedError> {
        self.rejected()
            .then(|| sylvia_base::CodedError::rejected(self.to_string()).with_error_type(self.class_name()))
    }

    /// The owner's reply error: the [rejection](Self::rejection), or else `internal_error` with
    /// its class.
    pub fn coded(&self) -> sylvia_base::CodedError {
        self.rejection().unwrap_or_else(|| {
            sylvia_base::CodedError::new("internal_error", self.to_string())
                .with_error_type(self.class_name())
        })
    }
}

impl From<crate::net::ClientError> for ConfigFailure {
    fn from(error: crate::net::ClientError) -> Self {
        match error {
            crate::net::ClientError::Proxy(error) => Self::Invalid(error.to_string()),
            crate::net::ClientError::Setup(message) => Self::InvalidUrl(message),
        }
    }
}

impl From<crate::openai_compat::BuildError> for ConfigFailure {
    fn from(error: crate::openai_compat::BuildError) -> Self {
        match error {
            crate::openai_compat::BuildError::Value(message) => Self::Invalid(message),
            crate::openai_compat::BuildError::InvalidUrl(message) => Self::InvalidUrl(message),
        }
    }
}

/// `CONFIG_LOCK`, Python's process-wide `threading.RLock` around every settings read and write.
/// It is reentrant: a settings write that loads the configuration takes it again.
pub struct ConfigLock {
    state: Mutex<(Option<ThreadId>, usize)>,
    released: Condvar,
}

/// Holding [`CONFIG_LOCK`]; released when dropped.
pub struct ConfigGuard<'a> {
    lock: &'a ConfigLock,
}

impl ConfigLock {
    const fn new() -> Self {
        Self { state: Mutex::new((None, 0)), released: Condvar::new() }
    }

    /// `with CONFIG_LOCK:`.
    pub fn acquire(&self) -> ConfigGuard<'_> {
        let me = std::thread::current().id();
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            match state.0 {
                None => {
                    *state = (Some(me), 1);
                    break;
                }
                Some(owner) if owner == me => {
                    state.1 += 1;
                    break;
                }
                Some(_) => {
                    state = self.released.wait(state).unwrap_or_else(std::sync::PoisonError::into_inner);
                }
            }
        }
        ConfigGuard { lock: self }
    }
}

impl Drop for ConfigGuard<'_> {
    fn drop(&mut self) {
        let mut state = self.lock.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        state.1 -= 1;
        if state.1 == 0 {
            state.0 = None;
            self.lock.released.notify_one();
        }
    }
}

/// The process-wide settings lock.
pub static CONFIG_LOCK: ConfigLock = ConfigLock::new();
