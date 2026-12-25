//! What the player is told when a service turns a connection away: the connection can't answer until
//! they sign in or give a new key ([`SignIn`]), or only this request was refused ([`RequestRefused`]).
//!
//! These are the only copies of the words. A failed reply and the story's box read them from the
//! error ([`ProviderError::sign_in`](crate::error::ProviderError::sign_in),
//! [`ProviderError::request_refused`](crate::error::ProviderError::request_refused)), and Settings
//! from the saved connection it marks
//! ([`provider_settings`](crate::config::provider_settings::provider_settings)).
//!
//! [`Refusal::of`] tells the two apart for every service that is sent a key.

use crate::types::transport;
use sylvia_base::Json;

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

    /// For a reply that failed: what happened and how to go on. The page has said already that a campaign
    /// is saved when its `opening` failed.
    pub fn after_a_reply(self, opening: bool) -> String {
        let next = match self {
            Self::SignedOut(_) => "Sign in from Settings",
            Self::Refused(_) => "Sign in again in Settings",
            Self::KeyRefused => "Enter a new key in Settings",
        };
        format!("{} {next}, then retry.{}", self.says(), kept(opening))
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

/// How the reason of a failed reply ends.
fn kept(opening: bool) -> &'static str {
    if opening {
        ""
    } else {
        " Saved work is kept."
    }
}

/// The connection a failed reply came from, and what it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInNeeded {
    pub provider_id: String,
    pub sign_in: SignIn,
}

/// The kind of reason a service gave for refusing one request, while the connection's sign-in or key may
/// be good. What the service wrote is never shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestRefused {
    /// The service's check of what is written.
    Content,
    /// The account or its key may not use this model or a feature of it.
    NotAllowed,
    /// The credits are used up, or a spending limit is reached.
    Spending,
    /// The service isn't offered where the player is.
    Region,
    /// It gave no reason that Sylvia knows.
    Unsaid,
}

impl RequestRefused {
    /// What follows "refused this request:".
    pub fn because(self) -> &'static str {
        match self {
            Self::Content => "its content check stopped it",
            Self::NotAllowed => {
                "this connection’s sign-in or key isn’t allowed to use this model or one of its features"
            }
            Self::Spending => "this connection’s credits are used up, or its spending limit is reached",
            Self::Region => "it isn’t available where you are",
            Self::Unsaid => "it gave no reason that Sylvia knows",
        }
    }

    /// For a reply that failed: what happened and how to go on. The page has said already that a campaign
    /// is saved when its `opening` failed.
    pub fn after_a_reply(self, opening: bool) -> String {
        let next = match self {
            // The player has written nothing of an opening that could be reworded.
            Self::Content if opening => {
                return "The service’s content check stopped this request. Choose another model for this chat \
                        with the model button beside Send and press Manual Retry, or start a different \
                        campaign."
                    .into();
            }
            Self::Content => "Reword your message, or choose another model for this chat.",
            Self::NotAllowed => {
                "Choose another model for this chat, or allow this one on your account page with the service."
            }
            Self::Spending => {
                "Add credits or raise the limit on your account page with the service, or choose another \
                 model for this chat."
            }
            Self::Region => "Choose another model for this chat.",
            Self::Unsaid => {
                "Retry, or choose another model for this chat. If every request is refused, check this \
                 connection in Settings."
            }
        };
        format!("The service refused this request: {}. {next}{}", self.because(), kept(opening))
    }

    /// The kind of reason named in the words a runtime on this machine passes on.
    pub fn named_in(words: &str) -> Self {
        words
            .split(|letter: char| !letter.is_ascii_alphanumeric() && !matches!(letter, '_' | '.'))
            .find_map(|word| match named(word) {
                Some(Refusal::Request(why)) => Some(why),
                _ => None,
            })
            .unwrap_or(Self::Unsaid)
    }
}

/// What a service means by an answer that turns a request away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// The key itself is not accepted, so no request with it will be.
    Key,
    /// This request is refused, whatever the key.
    Request(RequestRefused),
    /// The service asks to be tried again after a while.
    Wait,
}

/// The names services give the kinds of refusal, in lower case.
///
/// - Key: Anthropic and OpenRouter (`authentication_error`, `authentication`), OpenAI and those that
///   answer as it does (`invalid_api_key`), Alibaba (`InvalidApiKey`), Google (`API_KEY_INVALID`).
/// - Request: Anthropic (`permission_error`, `billing_error`), Groq (`permissions_error`), OpenAI
///   (`unsupported_country_region_territory`, `misalignment_policy_violation`, `credit_balance_exhausted`,
///   the spend and usage limits),
///   OpenRouter (`content_policy_violation`, `payment_required`), Alibaba (the dotted names), Google
///   (`API_KEY_SERVICE_BLOCKED`, `BILLING_DISABLED`).
fn named(name: &str) -> Option<Refusal> {
    use RequestRefused::{Content, NotAllowed, Region, Spending};
    let why = match name.to_ascii_lowercase().as_str() {
        "authentication"
        | "authentication_error"
        | "invalid_api_key"
        | "invalidapikey"
        | "api_key_invalid" => return Some(Refusal::Key),
        "content_policy_violation" | "content_filter" | "misalignment_policy_violation" => Content,
        "permission_error"
        | "permissions_error"
        | "model_permission_blocked_org"
        | "model_permission_blocked_project"
        | "model.accessdenied"
        | "accessdenied.unpurchased"
        | "api_key_service_blocked" => NotAllowed,
        "billing_error"
        | "billing_disabled"
        | "payment_required"
        | "insufficient_quota"
        | "credit_balance_exhausted"
        | "organization_spend_limit_exceeded"
        | "project_spend_limit_exceeded"
        | "api_key_spend_limit_exceeded"
        | "organization_usage_limit_exceeded"
        | "allocationquota.freetieronly" => Spending,
        "unsupported_country_region_territory" => Region,
        _ => return None,
    };
    Some(Refusal::Request(why))
}

/// How a message that is about the key itself begins, for a service whose answer has no name for it: xAI,
/// and Google for a key it has shut because it was found in public.
const KEY_MESSAGES: [&str; 3] =
    ["Incorrect API key provided", "API key not valid", "Your API key was reported as leaked"];

/// A name that at 429 means used-up credits to one service and too many tokens in a minute to another
/// (Alibaba). It can't tell a refusal from a pause, so the request waits and goes again. OpenAI gives it
/// only as the wider `type`, with the exact reason in `code`.
const CREDITS_OR_PACE: &str = "insufficient_quota";

/// For a request that was waited for and still not answered, when `may_be_credits`: what else to check.
pub const CHECK_CREDITS: &str =
    "If it keeps happening, check the plan and credits on the account with the provider.";

/// Whether an answer that asks to slow down gives [`CREDITS_OR_PACE`] as its reason.
pub(crate) fn may_be_credits(status: u16, body: &[u8]) -> bool {
    let read = sylvia_base::json::loads(&String::from_utf8_lossy(body)).ok();
    let Some(body) = read.filter(|_| status == 429) else { return false };
    let error = body.get("error").unwrap_or(&body);
    let named = |value: Option<&Json>| value.and_then(Json::as_str) == Some(CREDITS_OR_PACE);
    named(error.get("code")) || named(error.get("type")) || named(body.get("code"))
}

impl Refusal {
    /// What an answer with this status and body says of the key; `None` when it isn't a refusal.
    ///
    /// The kind of reason comes first, then the status: 401 is about the key and 402 about money. 403
    /// alone says neither, so it is never taken for the key's fault. 429 asks to slow down, unless it names
    /// money that has run out: waiting doesn't bring that back.
    pub fn of(status: u16, body: &[u8]) -> Option<Self> {
        if !matches!(status, 400..=403 | 429) {
            return None;
        }
        let read = sylvia_base::json::loads(&String::from_utf8_lossy(body)).ok();
        let given = read.as_ref().and_then(|body| Self::given_by(body, status));
        match (status, given) {
            // A malformed request says 400 as well: only a named key makes it a refusal.
            (400, given) => given.filter(|refusal| *refusal == Self::Key),
            (429, given) => given.filter(|refusal| *refusal == Self::Request(RequestRefused::Spending)),
            (_, Some(refusal)) => Some(refusal),
            (401, None) => Some(Self::Key),
            (402, None) => Some(Self::Request(RequestRefused::Spending)),
            (_, None) => Some(Self::Request(RequestRefused::Unsaid)),
        }
    }

    /// The kind of reason a body gives by name.
    fn given_by(body: &Json, status: u16) -> Option<Self> {
        let error = body.get("error").unwrap_or(body);
        let slow_down = status == 429;
        let name = |of: &Json, key: &str| {
            let given = of.get(key).and_then(Json::as_str)?;
            (!slow_down || given != CREDITS_OR_PACE).then(|| named(given)).flatten()
        };
        // At 429 these fields may describe the pace as well.
        if let Some(more) = error.get("metadata").filter(|_| !slow_down) {
            // OpenRouter: a moderation, a guardrail and a budget each bring their own field.
            let has = |key: &str| more.get(key).is_some_and(|value| !value.is_null());
            if ["reasons", "flagged_input", "patterns"].into_iter().any(has) {
                return Some(Self::Request(RequestRefused::Content));
            }
            // Money held back for requests still running, or just finished: the answer brings a `Retry-After`.
            if more.get("limit_source").and_then(Json::as_str) == Some("openrouter_in_flight_budget") {
                return Some(Self::Wait);
            }
            if has("limit_source") {
                return Some(Self::Request(RequestRefused::Spending));
            }
            if more.get("error_type").and_then(Json::as_str) == Some("permission_denied") {
                return Some(Self::Request(RequestRefused::NotAllowed));
            }
            if let Some(refusal) = name(more, "error_type") {
                return Some(refusal);
            }
        }
        let details = error.get("details").and_then(Json::as_array).into_iter().flatten();
        details
            .filter_map(|detail| name(detail, "reason"))
            .next()
            .or_else(|| name(error, "code"))
            .or_else(|| name(error, "type"))
            .or_else(|| name(body, "code"))
            .or_else(|| {
                let message = error.as_str().or_else(|| error.get("message").and_then(Json::as_str))?;
                KEY_MESSAGES.iter().any(|begins| message.starts_with(begins)).then_some(Self::Key)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Refusal, RequestRefused, RequestRefused::*};
    use serde_json::json;

    #[test]
    fn a_refusal_is_the_keys_or_the_requests() {
        let google = |status: &str, message: &str, reason: &str| {
            let details = json!([{"@type": "type.googleapis.com/google.rpc.ErrorInfo", "reason": reason}]);
            json!({"error": {"code": 403, "status": status, "message": message, "details": details}})
        };
        let openrouter = |metadata| json!({"error": {"code": 403, "message": "no", "metadata": metadata}});
        for (status, body, meant) in [
            // Anthropic
            (401, json!({"type": "error", "error": {"type": "authentication_error"}}), Refusal::Key),
            (
                403,
                json!({"type": "error", "error": {"type": "permission_error"}}),
                Refusal::Request(NotAllowed),
            ),
            (402, json!({"type": "error", "error": {"type": "billing_error"}}), Refusal::Request(Spending)),
            // OpenAI, and those that answer as it does
            (401, json!({"error": {"code": "invalid_api_key"}}), Refusal::Key),
            (
                403,
                json!({"error": {"code": "unsupported_country_region_territory", "type": "request_forbidden"}}),
                Refusal::Request(Region),
            ),
            (403, json!({"error": {"code": "misalignment_policy_violation"}}), Refusal::Request(Content)),
            (
                429,
                json!({"error": {"type": "insufficient_quota", "code": "credit_balance_exhausted"}}),
                Refusal::Request(Spending),
            ),
            (
                429,
                json!({"error": {"type": "insufficient_quota", "code": "project_spend_limit_exceeded"}}),
                Refusal::Request(Spending),
            ),
            // OpenRouter
            (
                403,
                openrouter(json!({"reasons": ["violence"], "flagged_input": "…"})),
                Refusal::Request(Content),
            ),
            (403, openrouter(json!({"patterns": ["…"]})), Refusal::Request(Content)),
            (403, openrouter(json!({"limit_source": "key", "limit_usd": 5})), Refusal::Request(Spending)),
            (402, openrouter(json!({"limit_source": "openrouter_credits"})), Refusal::Request(Spending)),
            (402, openrouter(json!({"limit_source": "openrouter_in_flight_budget"})), Refusal::Wait),
            (403, openrouter(json!({"error_type": "permission_denied"})), Refusal::Request(NotAllowed)),
            (401, openrouter(json!({"error_type": "authentication"})), Refusal::Key),
            // Groq
            (
                403,
                json!({"error": {"type": "permissions_error", "code": "model_permission_blocked_org"}}),
                Refusal::Request(NotAllowed),
            ),
            // Alibaba
            (403, json!({"error": {"code": "Model.AccessDenied"}}), Refusal::Request(NotAllowed)),
            (403, json!({"error": {"code": "AllocationQuota.FreeTierOnly"}}), Refusal::Request(Spending)),
            // Google: the status is the same whatever it means
            (400, google("INVALID_ARGUMENT", "API key not valid.", "API_KEY_INVALID"), Refusal::Key),
            (403, google("PERMISSION_DENIED", "no", "API_KEY_SERVICE_BLOCKED"), Refusal::Request(NotAllowed)),
            (403, google("PERMISSION_DENIED", "no", "CONSUMER_SUSPENDED"), Refusal::Request(Unsaid)),
            (
                403,
                json!({"error": {"status": "PERMISSION_DENIED",
                                 "message": "Your API key was reported as leaked. Please use another API key."}}),
                Refusal::Key,
            ),
            // xAI
            (400, json!({"code": "Bad", "error": "Incorrect API key provided: ab***."}), Refusal::Key),
            (
                403,
                json!({"code": "The caller does not have permission", "error": "no"}),
                Refusal::Request(Unsaid),
            ),
            // No kind of reason: the status decides, and 403 says nothing of the key
            (401, json!({"error": {"message": "no"}}), Refusal::Key),
            (402, json!({}), Refusal::Request(Spending)),
            (403, json!({"error": {"message": "forbidden"}}), Refusal::Request(Unsaid)),
        ] {
            assert_eq!(Refusal::of(status, body.to_string().as_bytes()), Some(meant), "{status} {body}");
        }
        assert_eq!(Refusal::of(403, b"<html>Blocked</html>"), Some(Refusal::Request(Unsaid)));
        assert_eq!(Refusal::of(401, b""), Some(Refusal::Key));
    }

    #[test]
    fn a_malformed_request_and_a_busy_service_refuse_nothing() {
        let invalid =
            json!({"error": {"type": "invalid_request_error", "code": "content_filter"}}).to_string();
        for (status, body) in [(400, invalid.as_bytes()), (404, b"{}"), (429, b"{}"), (500, b"{}")] {
            assert_eq!(Refusal::of(status, body), None, "{status}");
        }
        for body in [
            json!({"error": {"type": "rate_limit_error", "code": "slow_down"}}),
            // Too many tokens in a minute, at Alibaba
            json!({"error": {"type": "insufficient_quota", "code": "insufficient_quota"}}),
            json!({"error": {"code": 429, "metadata": {"limit_source": "key"}}}),
            json!({"error": {"type": "permission_error"}}),
        ] {
            assert_eq!(Refusal::of(429, body.to_string().as_bytes()), None, "{body}");
        }
    }

    #[test]
    fn a_runtimes_words_name_the_kind_of_reason() {
        let words = r#"api error: 403 {"type":"error","error":{"type":"permission_error","message":"no"}}"#;
        assert_eq!(RequestRefused::named_in(words), NotAllowed);
        assert_eq!(RequestRefused::named_in("api error: 403 forbidden"), Unsaid);
    }
}
