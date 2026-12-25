//! What the player is told when a connection can't answer until they sign in or give a new key.
//!
//! These are the only copies of the words. A failed reply and the story's box read them from the
//! error ([`ProviderError::sign_in`](crate::error::ProviderError::sign_in)), and Settings from
//! the saved connection it marks
//! ([`provider_settings`](crate::config::provider_settings::provider_settings)).

use crate::types::transport;

/// Why a connection can't answer until the player does something about its sign-in or key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// Nobody is signed in to the account, by its name.
    SignedOut(&'static str),
    /// The account's service refused the saved sign-in.
    Refused(&'static str),
    /// The service refused the connection's own key.
    KeyRefused,
}

/// The account a connection of this kind signs in to; `None` for one that sends a key.
fn account(connection: &str) -> Option<&'static str> {
    match connection {
        transport::CODEX_APP_SERVER => Some("ChatGPT"),
        transport::CLAUDE_CODE => Some("Claude"),
        _ => None,
    }
}

impl SignIn {
    /// What a connection of this kind (its transport) needs once its service refused it.
    pub fn refused(connection: &str) -> Self {
        account(connection).map_or(Self::KeyRefused, Self::Refused)
    }

    /// The same when nobody is signed in to its account; `None` for a connection without one.
    pub fn signed_out(connection: &str) -> Option<Self> {
        account(connection).map(Self::SignedOut)
    }

    /// What happened, in one sentence.
    pub fn says(self) -> String {
        match self {
            Self::SignedOut(account) => format!("You’re not signed in to {account}."),
            Self::Refused(account) => format!("{account} refused this sign-in."),
            Self::KeyRefused => "The service refused this connection’s key.".into(),
        }
    }

    /// For a reply that failed: what happened and how to go on.
    pub fn after_a_reply(self) -> String {
        let next = match self {
            Self::SignedOut(_) => "Sign in from Settings",
            Self::Refused(_) => "Sign in again in Settings",
            Self::KeyRefused => "Enter a new key in Settings",
        };
        format!("{} {next}, then retry. Saved work is kept.", self.says())
    }

    /// For the connection's mark in Settings.
    pub fn in_settings(self) -> String {
        let until = match self {
            Self::SignedOut(_) => "sign in",
            Self::Refused(_) => "sign in again",
            Self::KeyRefused => "enter a new one",
        };
        format!("{} Its models can’t be used until you {until}.", self.says())
    }
}

/// The connection a failed reply came from, and what it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInNeeded {
    pub provider_id: String,
    pub sign_in: SignIn,
}
