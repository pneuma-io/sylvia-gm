//! The provider error hierarchy, from `provider/_exceptions.py`.
//!
//! Python models these as exception classes with single inheritance, and callers branch with
//! `isinstance`. Rust keeps one error type with a [`ErrorKind`] naming the concrete class;
//! [`ProviderError::is`] answers `isinstance` by walking the same class tree. The message is
//! `str(error)` and is behaviour: it is copied byte for byte and never reworded.

use crate::sign_in::{may_be_credits, Refusal, RequestRefused};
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
    /// The enum's Python value.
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

/// The concrete Python exception class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// `ProviderError` itself.
    Provider,
    /// `AuthenticationError`.
    Authentication,
    /// `RateLimitError`.
    RateLimit,
    /// `ModelNotFoundError`.
    ModelNotFound,
    /// `ProviderTimeoutError`.
    Timeout,
    /// `StaleConnectionError` (a `ProviderTimeoutError`).
    StaleConnection,
    /// `ProviderConnectionError`.
    Connection,
    /// `InvalidResponseError`.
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
    /// `TokenLimitError`.
    TokenLimit,
    /// `ContextCompactionRequiredError` (a `TokenLimitError`).
    ContextCompactionRequired,
    /// `ProviderOutputLimitError`.
    OutputLimit,
    /// `ProviderContinuationRequiredError` (a `ProviderOutputLimitError`).
    ContinuationRequired,
    /// `ProviderUnavailableError`.
    Unavailable,
    /// `ModelCapacityError` (a `ProviderUnavailableError`).
    ModelCapacity,
    /// Not a `ProviderError`: a plain Python exception that escapes the provider unconverted
    /// (for example `TypeError` from an unknown request keyword in the streaming path). The owner
    /// answers it with `internal_error`. It is outside the class tree: `is(Provider)` is false.
    Internal,
    /// Not a `ProviderError`: `asyncio.CancelledError`, raised inside provider work once its
    /// control was cancelled (the working context's `_check_cancelled`). Outside the class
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

    /// The Python class name (`type(error).__name__`), which the owner records in diagnostics.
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

    /// The Python base class, or `None` for `ProviderError`.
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

    /// `issubclass(self, other)`.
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
            // `Internal` and `Cancelled` have no category in Python; they never reach retry or
            // category checks.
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

/// One provider failure: the class, `str(error)` and the attributes Python attaches.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{message}")]
pub struct ProviderError {
    /// The concrete Python class.
    pub kind: ErrorKind,
    /// `str(error)`.
    pub message: String,
    /// `retry_after` for `RateLimitError`, `ProviderConnectionError` and a busy service
    /// ([`Self::busy`]); `None` elsewhere.
    pub retry_after: Option<f64>,
    /// Set by the session loop once the player's message was durably accepted.
    pub accepted_message_id: Option<String>,
    /// Only for `ProviderContinuationRequiredError`.
    pub continuation: Option<Continuation>,
    /// Set by a provider whose base URL is a model server on this machine or its local network
    /// ([`crate::endpoints::local_server`]), so a connection failure can suggest checking that
    /// the server is running (#261). Not in Python, which gave everyone that advice.
    pub local_server: bool,
    /// A connection failure because the network or the server's name was unreachable
    /// (a transport's `Unreachable` failure).
    pub unreachable: bool,
    /// Set by a provider whose runtime runs on this machine (Claude Code) when that runtime could
    /// not be found, checked or started, so the player reads the error's own sentence instead of
    /// a network one.
    pub local_runtime: bool,
    /// The service said it is busy or overloaded ([`BUSY_STATUSES`], [`reports_busy`]), whatever
    /// the kind: it is waited for as a rate limit is, and the player is told it is busy.
    pub busy: bool,
    /// Set on a rate limit that is the account's allowance used up, not a short pause.
    pub allowance: Option<UsedAllowance>,
    /// Set on a rate limit whose answer may as well mean that the credits have run out: it is waited for,
    /// and the player is told what else to check.
    pub may_be_credits: bool,
    /// Set on an authentication failure when nobody is signed in to the account, which is not the
    /// service refusing a sign-in.
    pub signed_out: bool,
    /// The connection that needs a sign-in or a new key, for an authentication failure of a
    /// connection the owner knows.
    pub sign_in: Option<Box<crate::sign_in::SignInNeeded>>,
    /// Set when the service refused this one request and may still accept the sign-in or key, whatever
    /// the kind: the player is told so, and the connection is not marked.
    pub request_refused: Option<RequestRefused>,
    /// Set when what failed was a campaign's opening, which the player wrote nothing of.
    pub opening: bool,
    /// The connection of a service that asked for a wait ([`Self::asked_wait`]), for a connection the
    /// owner knows.
    pub waited_on: Option<Box<WaitedOn>>,
}

/// A wait that a player is told the end of: one a service asked for, of this many seconds or more.
pub const TOLD_WAIT_SECONDS: f64 = 60.0;

/// The connection whose service asked for a wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitedOn {
    pub provider_id: String,
    /// The connection's name as the player knows it.
    pub name: String,
}

/// An account allowance that is used up, with what the provider said of when it resets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsedAllowance {
    /// Seconds since the Unix epoch; `None` when the provider gave no time.
    pub resets_at: Option<i64>,
}

/// HTTP statuses that say the service is busy, overloaded or down for the moment: a gateway
/// without a working server behind it, "Service Unavailable", and Anthropic's "Overloaded".
pub const BUSY_STATUSES: [u16; 3] = [502, 503, 529];

/// Names for the same in an error body's `code` or `type`: Anthropic's, and OpenAI's Responses.
const BUSY_NAMES: [&str; 2] = ["overloaded_error", "server_is_overloaded"];

/// Whether an error body's `error` object says the service is busy, for an error that arrives
/// inside a reply already answered with 200: its `code` is a busy status (OpenRouter sends the
/// status there), or its `code` or `type` is a busy name.
pub fn reports_busy(error: &Json) -> bool {
    let busy = |value: &Json| match value {
        Json::Number(status) => {
            status.as_u64().is_some_and(|status| BUSY_STATUSES.iter().any(|busy| u64::from(*busy) == status))
        }
        Json::String(name) => BUSY_NAMES.contains(&name.as_str()),
        _ => false,
    };
    ["code", "type"].iter().filter_map(|key| error.get(*key)).any(busy)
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
            local_runtime: false,
            busy: false,
            allowance: None,
            may_be_credits: false,
            signed_out: false,
            sign_in: None,
            request_refused: None,
            opening: false,
            waited_on: None,
        }
    }

    /// The same error, marked as a busy service's, with the wait it asked for.
    pub fn at_busy_service(self, retry_after: Option<f64>) -> Self {
        Self { busy: true, retry_after, ..self }
    }

    /// The same error, marked as raised by a provider on a local model server.
    pub fn at_local_server(self) -> Self {
        Self { local_server: true, ..self }
    }

    /// The same error, marked as a failure of a runtime on this machine to start.
    pub fn at_local_runtime(self) -> Self {
        Self { local_runtime: true, ..self }
    }

    /// The seconds a service that is busy or limits its pace asked Sylvia to wait, when a player can plan by
    /// them: a minute or more and less than a week.
    pub fn asked_wait(&self) -> Option<f64> {
        let paced = self.busy || self.is(ErrorKind::RateLimit);
        let otherwise = self.allowance.is_some() || self.request_refused.is_some();
        self.retry_after
            .filter(|seconds| paced && !otherwise && (TOLD_WAIT_SECONDS..604_800.0).contains(seconds))
    }

    /// `isinstance(error, kind)`.
    pub fn is(&self, kind: ErrorKind) -> bool {
        self.kind.is_a(kind)
    }

    /// `error.category`. A refused request is no failure of the sign-in, though it keeps the kind.
    pub fn category(&self) -> ErrorCategory {
        if self.request_refused.is_some() {
            return ErrorCategory::InvalidRequest;
        }
        self.kind.category()
    }

    /// `RateLimitError(message, retry_after)`.
    pub fn rate_limit(message: impl Into<String>, retry_after: Option<f64>) -> Self {
        Self { retry_after, ..Self::new(ErrorKind::RateLimit, message) }
    }

    /// An authentication failure because nobody is signed in to the account.
    pub fn signed_out(message: impl Into<String>) -> Self {
        Self { signed_out: true, ..Self::new(ErrorKind::Authentication, message) }
    }

    /// A rate limit that is the account's allowance used up, until `resets_at` when the provider said so.
    pub fn allowance_used(message: impl Into<String>, resets_at: Option<i64>) -> Self {
        Self { allowance: Some(UsedAllowance { resets_at }), ..Self::rate_limit(message, None) }
    }

    /// `ProviderConnectionError(message, retry_after=...)`.
    pub fn connection(message: impl Into<String>, retry_after: Option<f64>) -> Self {
        Self { retry_after, ..Self::new(ErrorKind::Connection, message) }
    }

    /// The same error for a request answered with HTTP `status`: marked as a busy service's
    /// ([`BUSY_STATUSES`]) when it is one, with the wait its `Retry-After` header asks for
    /// ([`retry_after_seconds`](crate::retry::retry_after_seconds)).
    pub fn answered_with(self, status: u16, retry_after: Option<f64>) -> Self {
        if BUSY_STATUSES.contains(&status) {
            self.at_busy_service(retry_after)
        } else {
            self
        }
    }

    /// The same error for a request turned away with this answer: the key's fault or the request's, by
    /// what the service said ([`Refusal::of`]). One that asks to be tried again is a rate limit, with the
    /// wait its `Retry-After` header asks for, as in [`answered_with`](Self::answered_with).
    pub fn refused_with(self, status: u16, body: &[u8], retry_after: Option<f64>) -> Self {
        match Refusal::of(status, body) {
            Some(Refusal::Request(why)) => self.refused_request(why),
            Some(Refusal::Key) => Self { kind: ErrorKind::Authentication, ..self },
            Some(Refusal::Wait) => Self { kind: ErrorKind::RateLimit, retry_after, ..self },
            None => Self { may_be_credits: may_be_credits(status, body), ..self },
        }
    }

    /// The same error for one request the service refused.
    pub fn refused_request(self, why: RequestRefused) -> Self {
        Self { request_refused: Some(why), ..self }
    }

    /// The same error as the end of a campaign's opening.
    pub fn in_an_opening(self) -> Self {
        Self { opening: true, ..self }
    }

    /// `ProviderContinuationRequiredError(message, continuation_token=..., native_parts=...)`.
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

    #[test]
    fn an_error_body_says_busy_by_status_or_name() {
        use serde_json::json;
        for busy in [
            json!({"code": 502, "message": "Provider disconnected"}),
            json!({"code": 503}),
            json!({"code": "server_is_overloaded"}),
            json!({"type": "overloaded_error", "message": "Overloaded"}),
        ] {
            assert!(reports_busy(&busy), "{busy}");
        }
        for other in [
            json!({"code": 500}),
            json!({"code": 400, "message": "503 overloaded_error"}),
            json!({"code": "server_error", "type": "api_error"}),
            json!({"message": "Overloaded"}),
            json!("overloaded_error"),
            Json::Null,
        ] {
            assert!(!reports_busy(&other), "{other}");
        }
    }
}
