//! The provider errors.
//!
//! The kinds form a tree with single inheritance (a stale connection is a timeout), and callers
//! ask whether an error is of a kind or below it. One error type carries an [`ErrorKind`] naming
//! the concrete kind; [`ProviderError::is`] walks the tree. The message is behaviour: it is
//! copied byte for byte and never reworded.

use sylvia_base::Json;

/// `ErrorCategory`: classifies a failure without authorising another request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCategory {
    RateLimit,
    AuthFailure,
    ContextOverflow,
    OutputLimit,
    ProviderUnavailable,
    Transient,
    InvalidRequest,
}

impl ErrorCategory {
    /// The category's stored name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RateLimit => "rate_limit",
            Self::AuthFailure => "auth_failure",
            Self::ContextOverflow => "context_overflow",
            Self::OutputLimit => "output_limit",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::Transient => "transient",
            Self::InvalidRequest => "invalid_request",
        }
    }
}

/// The concrete kind of a provider error; each has the class name diagnostics record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// `ProviderError` itself.
    Provider,
    /// Credentials were refused (`AuthenticationError`).
    Authentication,
    /// Too many requests (`RateLimitError`).
    RateLimit,
    /// The model doesn't exist at the endpoint (`ModelNotFoundError`).
    ModelNotFound,
    /// The request timed out (`ProviderTimeoutError`).
    Timeout,
    /// `StaleConnectionError` (a `ProviderTimeoutError`).
    StaleConnection,
    /// The connection failed (`ProviderConnectionError`).
    Connection,
    /// The response can't be used (`InvalidResponseError`).
    InvalidResponse,
    /// `ProviderRefusalError` (an `InvalidResponseError`).
    Refusal,
    /// `ProviderPausedError` (an `InvalidResponseError`).
    Paused,
    /// `InvalidRequestError` (an `InvalidResponseError`).
    InvalidRequest,
    /// `ContextCompactionError` (an `InvalidResponseError`).
    ContextCompaction,
    /// `IncompleteProviderStreamError` (an `InvalidResponseError`).
    IncompleteStream,
    /// `InvalidToolArgumentsError` (an `InvalidResponseError`).
    InvalidToolArguments,
    /// The request doesn't fit the model's context (`TokenLimitError`).
    TokenLimit,
    /// `ContextCompactionRequiredError` (a `TokenLimitError`).
    ContextCompactionRequired,
    /// The reply reached its output limit (`ProviderOutputLimitError`).
    OutputLimit,
    /// `ProviderContinuationRequiredError` (a `ProviderOutputLimitError`).
    ContinuationRequired,
    /// The provider is down or overloaded (`ProviderUnavailableError`).
    Unavailable,
    /// `ModelCapacityError` (a `ProviderUnavailableError`).
    ModelCapacity,
    /// Not a `ProviderError`: a failure inside the provider itself (for example an unknown
    /// request keyword in the streaming path). The owner answers it with `internal_error`. It is
    /// outside the class tree: `is(Provider)` is false.
    Internal,
    /// Not a `ProviderError`: `asyncio.CancelledError`, raised inside provider work once its
    /// control was cancelled (the working context's cancellation check). Outside the class
    /// tree, as [`ErrorKind::Internal`] is.
    Cancelled,
}

impl ErrorKind {
    /// Every `ProviderError` class, for tests and vectors (not [`ErrorKind::Internal`]).
    pub const ALL: [ErrorKind; 20] = [
        Self::Provider,
        Self::Authentication,
        Self::RateLimit,
        Self::ModelNotFound,
        Self::Timeout,
        Self::StaleConnection,
        Self::Connection,
        Self::InvalidResponse,
        Self::Refusal,
        Self::Paused,
        Self::InvalidRequest,
        Self::ContextCompaction,
        Self::IncompleteStream,
        Self::InvalidToolArguments,
        Self::TokenLimit,
        Self::ContextCompactionRequired,
        Self::OutputLimit,
        Self::ContinuationRequired,
        Self::Unavailable,
        Self::ModelCapacity,
    ];

    /// The class name the owner records in diagnostics.
    pub fn class_name(self) -> &'static str {
        match self {
            Self::Provider => "ProviderError",
            Self::Authentication => "AuthenticationError",
            Self::RateLimit => "RateLimitError",
            Self::ModelNotFound => "ModelNotFoundError",
            Self::Timeout => "ProviderTimeoutError",
            Self::StaleConnection => "StaleConnectionError",
            Self::Connection => "ProviderConnectionError",
            Self::InvalidResponse => "InvalidResponseError",
            Self::Refusal => "ProviderRefusalError",
            Self::Paused => "ProviderPausedError",
            Self::InvalidRequest => "InvalidRequestError",
            Self::ContextCompaction => "ContextCompactionError",
            Self::IncompleteStream => "IncompleteProviderStreamError",
            Self::InvalidToolArguments => "InvalidToolArgumentsError",
            Self::TokenLimit => "TokenLimitError",
            Self::ContextCompactionRequired => "ContextCompactionRequiredError",
            Self::OutputLimit => "ProviderOutputLimitError",
            Self::ContinuationRequired => "ProviderContinuationRequiredError",
            Self::Unavailable => "ProviderUnavailableError",
            Self::ModelCapacity => "ModelCapacityError",
            Self::Internal => "Exception",
            Self::Cancelled => "CancelledError",
        }
    }

    /// The parent kind, or `None` for `ProviderError`.
    pub fn parent(self) -> Option<ErrorKind> {
        match self {
            Self::Provider | Self::Internal | Self::Cancelled => None,
            Self::StaleConnection => Some(Self::Timeout),
            Self::Refusal
            | Self::Paused
            | Self::InvalidRequest
            | Self::ContextCompaction
            | Self::IncompleteStream
            | Self::InvalidToolArguments => Some(Self::InvalidResponse),
            Self::ContextCompactionRequired => Some(Self::TokenLimit),
            Self::ContinuationRequired => Some(Self::OutputLimit),
            Self::ModelCapacity => Some(Self::Unavailable),
            _ => Some(Self::Provider),
        }
    }

    /// Whether this kind is `other` or below it.
    pub fn is_a(self, other: ErrorKind) -> bool {
        let mut current = Some(self);
        while let Some(kind) = current {
            if kind == other {
                return true;
            }
            current = kind.parent();
        }
        false
    }

    /// The class attribute `category`, inherited where a subclass does not set its own.
    pub fn category(self) -> ErrorCategory {
        match self {
            // `Internal` and `Cancelled` have no category of their own; they never reach retry
            // or category checks.
            Self::Provider
            | Self::Connection
            | Self::Unavailable
            | Self::ModelCapacity
            | Self::Internal
            | Self::Cancelled => ErrorCategory::ProviderUnavailable,
            Self::Authentication => ErrorCategory::AuthFailure,
            Self::RateLimit => ErrorCategory::RateLimit,
            Self::Timeout | Self::StaleConnection => ErrorCategory::Transient,
            Self::TokenLimit | Self::ContextCompactionRequired => ErrorCategory::ContextOverflow,
            Self::OutputLimit | Self::ContinuationRequired => ErrorCategory::OutputLimit,
            Self::ModelNotFound
            | Self::InvalidResponse
            | Self::Refusal
            | Self::Paused
            | Self::InvalidRequest
            | Self::ContextCompaction
            | Self::IncompleteStream
            | Self::InvalidToolArguments => ErrorCategory::InvalidRequest,
        }
    }

    /// Whether the class accepts a `retry_after` (only these two define the attribute).
    pub fn has_retry_after(self) -> bool {
        matches!(self, Self::RateLimit | Self::Connection)
    }
}

/// The opaque values a `ProviderContinuationRequiredError` keeps privately.
#[derive(Debug, Clone, PartialEq)]
pub struct Continuation {
    /// Never appears in the message or in `Debug` output of the message.
    pub continuation_token: String,
    /// Native parts the runtime returned.
    pub native_parts: Json,
}

/// One provider failure: its kind, its message and the details a kind carries.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    /// The concrete kind.
    pub kind: ErrorKind,
    /// The message, as shown.
    pub message: String,
    /// `retry_after` for `RateLimitError` and `ProviderConnectionError`; `None` elsewhere.
    pub retry_after: Option<f64>,
    /// Set by the session loop once the player's message was durably accepted.
    pub accepted_message_id: Option<String>,
    /// Only for `ProviderContinuationRequiredError`.
    pub continuation: Option<Continuation>,
    /// Set by a provider whose base URL is a model server on this machine or its local network
    /// ([`crate::endpoints::local_server`]), so a connection failure can suggest checking that
    /// the server is running. Other providers don't get that advice.
    pub local_server: bool,
    /// A connection failure because the network or the server's name was unreachable
    /// (a transport's `Unreachable` failure).
    pub unreachable: bool,
}

impl ProviderError {
    /// An error of `kind` with `message`.
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            retry_after: None,
            accepted_message_id: None,
            continuation: None,
            local_server: false,
            unreachable: false,
        }
    }

    /// The same error, marked as raised by a provider on a local model server.
    pub fn at_local_server(self) -> Self {
        Self { local_server: true, ..self }
    }

    /// Whether the error is of `kind` or below it.
    pub fn is(&self, kind: ErrorKind) -> bool {
        self.kind.is_a(kind)
    }

    /// The error's category.
    pub fn category(&self) -> ErrorCategory {
        self.kind.category()
    }

    /// A rate-limit error, with the seconds to wait when the provider said.
    pub fn rate_limit(message: impl Into<String>, retry_after: Option<f64>) -> Self {
        Self { retry_after, ..Self::new(ErrorKind::RateLimit, message) }
    }

    /// A connection error, with the seconds to wait when the provider said.
    pub fn connection(message: impl Into<String>, retry_after: Option<f64>) -> Self {
        Self { retry_after, ..Self::new(ErrorKind::Connection, message) }
    }

    /// An output limit the provider can continue past, with what the continuation needs.
    pub fn continuation_required(
        message: impl Into<String>,
        continuation_token: impl Into<String>,
        native_parts: Json,
    ) -> Self {
        Self {
            continuation: Some(Continuation { continuation_token: continuation_token.into(), native_parts }),
            ..Self::new(ErrorKind::ContinuationRequired, message)
        }
    }

    /// `TokenLimitError.provider_rejection()`: never reflects the provider's request text.
    pub fn token_limit_rejection() -> Self {
        Self::new(
            ErrorKind::TokenLimit,
            "The provider rejected this request because of a context or token limit. \
             Previously saved work is kept. Compact context, use a smaller step, or choose \
             a model with more context capacity before retrying.",
        )
    }

    /// The same error marked with the accepted player message.
    #[must_use]
    pub fn with_accepted_message_id(mut self, message_id: impl Into<String>) -> Self {
        self.accepted_message_id = Some(message_id.into());
        self
    }
}

/// Result alias for provider calls.
pub type ProviderResult<T> = Result<T, ProviderError>;

const CONTEXT_PHRASES: [&str; 11] = [
    "context_length_exceeded",
    "context exceeded",
    "context window",
    "context_window",
    "context limit",
    "maximum context length",
    "prompt is too long",
    "too many input tokens",
    "too many tokens",
    "input token limit",
    "context length exceeded",
];

/// `is_context_rejection(error)` applied to `str(error)`: casefolded, then searched for the
/// capacity phrases (unsupported token or schema options are not overflow).
pub fn is_context_rejection(text: &str) -> bool {
    let folded = sylvia_base::text::casefold(text);
    CONTEXT_PHRASES.iter().any(|phrase| folded.contains(phrase))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hierarchy_matches_isinstance() {
        assert!(ErrorKind::StaleConnection.is_a(ErrorKind::Timeout));
        assert!(ErrorKind::StaleConnection.is_a(ErrorKind::Provider));
        assert!(!ErrorKind::StaleConnection.is_a(ErrorKind::Connection));
        assert!(ErrorKind::ContextCompaction.is_a(ErrorKind::InvalidResponse));
        assert!(ErrorKind::ModelCapacity.is_a(ErrorKind::Unavailable));
        assert!(!ErrorKind::TokenLimit.is_a(ErrorKind::InvalidResponse));
    }
}
