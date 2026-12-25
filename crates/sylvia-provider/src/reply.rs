//! The owner's player-facing sentence for a provider error.
//!
//! Python builds it in `interfaces/owner_process.py` (the `except (..., ProviderError, ...)`
//! branch of the command loop). Lane 5's owner calls [`provider_error_reply`] instead of keeping
//! a second copy. The checks run in the same order as Python's `isinstance` chain, because a
//! subclass must meet its own branch before its parent's.

use crate::error::{ErrorKind, ProviderError};

/// The owner's sentence for an internal fault (any exception that is not a provider error).
pub const INTERNAL_ERROR_MESSAGE: &str = "Sylvia encountered an internal error, not a confirmed provider \
     failure. Previously saved work is kept. Try the action again; \
     if it repeats, report this error with the action you were taking.";

/// The sentence for a connection failure of a hosted provider: a subscription (ChatGPT, Claude)
/// or an API on the internet, where there is no model server of the player's own to check
/// (#261; Python gave everyone [`LOCAL_CONNECTION_MESSAGE`]).
pub const CONNECTION_MESSAGE: &str = "Sylvia could not connect to the provider. Check your network \
     and this connection's settings in Settings, then retry. Saved work is kept.";

/// The sentence for a connection failure of a model server on this machine or its local network
/// ([`crate::endpoints::local_server`]): Python's sentence, which suggests checking the server.
pub const LOCAL_CONNECTION_MESSAGE: &str = "Sylvia could not connect to the provider. Check the \
     connection address, network, and whether your local model server is running, then retry. \
     Saved work is kept.";

/// The sentence once a busy service is still busy after the retries, or says so partway through
/// a reply. A model at capacity has its own.
pub const BUSY_MESSAGE: &str = "The provider's service is busy. Saved work is kept. \
     Try again later or choose another model for this chat.";

/// The `code` and `message` of the owner's error reply for a provider error. For
/// `internal_error` the owner's reply has no `diagnostics` member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderErrorReply {
    /// `provider_error`, or `context_compaction_failed` for a `ContextCompactionError`.
    pub code: &'static str,
    /// The sentence the player reads.
    pub message: String,
}

/// The filled-context refusal: with the player's message accepted, it says both are
/// intact instead of adding "Your message was saved."
pub const FILLED_CONTEXT: &str = "The model's context filled up, so Sylvia didn't trust its reply.";

/// Build the reply for `error`.
///
/// `submitted_message_id` is `params.get("message_id")` when the command is
/// `submit_session_input`, and `None` for every other command. When it equals the error's
/// `accepted_message_id`, the message starts with "Your message was saved. ".
pub fn provider_error_reply(error: &ProviderError, submitted_message_id: Option<&str>) -> ProviderErrorReply {
    if error.kind == ErrorKind::Internal {
        // The owner's `except Exception` branch: no prefix, and its reply has no `diagnostics`.
        return ProviderErrorReply { code: "internal_error", message: INTERNAL_ERROR_MESSAGE.into() };
    }
    let is = |kind| error.is(kind);
    let mut code = "provider_error";
    let mut message: String = if is(ErrorKind::ContextCompaction) {
        code = "context_compaction_failed";
        error.message.clone()
    } else if is(ErrorKind::TokenLimit) {
        error.message.clone()
    } else if is(ErrorKind::ContinuationRequired) {
        "The model requires a native continuation that Sylvia cannot perform \
         automatically. Previously saved work is kept. Choose a smaller step \
         or another model."
            .into()
    } else if is(ErrorKind::Refusal) {
        "The model declined this request. Previously saved work is kept. \
         Revise the request or choose another model."
            .into()
    } else if is(ErrorKind::Paused) {
        "The provider paused for a server-tool continuation that Sylvia does \
         not support. Previously saved work is kept. Choose a model or API \
         configuration that does not require server tools."
            .into()
    } else if is(ErrorKind::OutputLimit) {
        "The model reached its response limit. Saved work is kept. \
         Continue with a smaller step or increase the supported response budget."
            .into()
    } else if is(ErrorKind::Timeout) {
        "The selected provider timed out while responding. Saved work is kept, so Retry is safe.".into()
    } else if is(ErrorKind::ModelCapacity) && error.message.starts_with(crate::ollama_native::LOAD_REFUSAL) {
        // The window Sylvia asked Ollama for would not load, even at the least the campaign
        // needs: the numbers and what to change (D33).
        error.message.clone()
    } else if is(ErrorKind::ModelCapacity) {
        "The selected model is at capacity. Saved work is kept. \
         Try again later or choose another model for this chat."
            .into()
    } else if error.busy {
        // Before the kinds a busy service's error may have: a connection, a rate limit.
        BUSY_MESSAGE.into()
    } else if let Some(why) = error.request_refused {
        // Before the kinds it may have, which are for a refused key or a lost connection.
        why.after_a_reply(error.opening)
    } else if let Some(needed) = &error.sign_in {
        needed.sign_in.after_a_reply(error.opening)
    } else if is(ErrorKind::Authentication) {
        // Only an error that never passed through one of the owner's connections.
        "The provider rejected authentication. Sign in again or check the API key \
         for this connection in Settings. Saved work is kept."
            .into()
    } else if let Some(allowance) = error.allowance {
        allowance_text(allowance.resets_at.and_then(|at| at.checked_sub(crate::retry::now_seconds())))
    } else if is(ErrorKind::RateLimit) {
        let mut text = String::from(
            "The provider reported a rate or usage limit. Check your provider's \
             allowance or try again later. Saved work is kept.",
        );
        if let Some(delay) = error.retry_after {
            if 0.0 < delay && delay < 604_800.0 {
                text.push_str(&format!(" Retry delay: {} seconds.", seconds_text(delay)));
            }
        }
        if error.may_be_credits {
            text.push_str(&format!(" {}", crate::sign_in::CHECK_CREDITS));
        }
        text
    } else if is(ErrorKind::ModelNotFound) {
        "The selected model was not found or is unavailable to this connection. \
         Check the model selection in Settings. Saved work is kept."
            .into()
    } else if is(ErrorKind::Connection) && error.local_runtime {
        // A runtime on this machine (Claude Code) that could not be found, checked or started:
        // its own sentence says what happened and what to do; it is not a network problem.
        format!("{} Saved work is kept.", error.message.trim_end())
    } else if is(ErrorKind::Connection) && error.local_server {
        // Only a connection to a model server on this machine or its network (#261).
        LOCAL_CONNECTION_MESSAGE.into()
    } else if is(ErrorKind::Connection) {
        CONNECTION_MESSAGE.into()
    } else if is(ErrorKind::InvalidRequest) {
        "The provider rejected the request. Check this connection's model and \
         API settings. Previously saved work is kept. If it repeats, report \
         the action you were taking."
            .into()
    } else if is(ErrorKind::IncompleteStream) {
        "The provider's response ended before completion. Previously saved work \
         is kept. Retry or continue the interrupted action."
            .into()
    } else if is(ErrorKind::InvalidToolArguments) {
        "The model returned invalid tool arguments, so Sylvia could not apply \
         that operation. Previously saved work is kept. Retry or ask the model \
         to continue with a smaller step."
            .into()
    } else if is(ErrorKind::InvalidResponse) {
        "The provider returned an invalid response that Sylvia could not use. \
         Previously saved work is kept. Retry; if it repeats, check the \
         connection's API format and model support in Settings."
            .into()
    } else if is(ErrorKind::Unavailable) {
        "The provider is unavailable or could not complete the response. \
         Previously saved work is kept. Try again later."
            .into()
    } else {
        "The provider could not complete the request; no specific cause was \
         reported. Previously saved work is kept. Retry, and report the action \
         you were taking if it repeats."
            .into()
    };
    if let (Some(accepted), Some(submitted)) = (error.accepted_message_id.as_deref(), submitted_message_id) {
        if accepted == submitted {
            message = if message.starts_with(FILLED_CONTEXT) {
                message.replacen("Saved work is intact", "Your message and saved work are intact", 1)
            } else {
                format!("Your message was saved. {message}")
            };
        }
    }
    ProviderErrorReply { code, message }
}

/// The sentence for an account allowance that is used up. `resets_in` is the seconds until it resets;
/// a time that has passed says nothing of when play can go on, so it reads as none given.
fn allowance_text(resets_in: Option<i64>) -> String {
    let resets = match resets_in.filter(|seconds| *seconds > 0) {
        Some(seconds) => format!("It resets in {}.", time_left(seconds)),
        None => {
            "The provider didn't say when it resets; your account page with the provider can show it.".into()
        }
    };
    format!(
        "Your allowance with this provider is used up. {resets} To play on before then, choose another \
         model for this chat. Saved work is kept."
    )
}

/// A wait as players read it, never shorter than it is: minutes under an hour, hours and minutes under two
/// days, then days and hours.
fn time_left(seconds: i64) -> String {
    let count = |number: i64, unit: &str| format!("{number} {unit}{}", if number == 1 { "" } else { "s" });
    let two = |large: i64, large_unit: &str, small: i64, small_unit: &str| match small {
        0 => count(large, large_unit),
        _ => format!("{} {}", count(large, large_unit), count(small, small_unit)),
    };
    let minutes = seconds / 60 + i64::from(seconds % 60 > 0);
    if minutes < 60 {
        return count(minutes, "minute");
    }
    if minutes < 48 * 60 {
        return two(minutes / 60, "hour", minutes % 60, "minute");
    }
    let hours = minutes / 60 + i64::from(minutes % 60 > 0);
    two(hours / 24, "day", hours % 24, "hour")
}

/// A retry delay in seconds as players read it: six significant digits, without trailing zeros
/// (`30`, `1.5`, `2.33333`, `604800`). The delay is above 0 and below a week; from 0.0001 s up
/// this is the text 0.4.1 showed (Python's `:g`), and below it is written out in full.
fn seconds_text(delay: f64) -> String {
    let whole_digits = delay.log10().floor() as i32 + 1;
    let decimals = usize::try_from(6 - whole_digits).unwrap_or(0);
    let text = format!("{delay:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::{allowance_text, seconds_text, time_left};

    #[test]
    fn a_used_up_allowance_says_when_it_resets() {
        for (seconds, shown) in [
            (1, "1 minute"),
            (61, "2 minutes"),
            (3_599, "1 hour"),
            (3_660, "1 hour 1 minute"),
            (12_000, "3 hours 20 minutes"),
            (172_800, "2 days"),
            (180_001, "2 days 3 hours"),
            (561_600, "6 days 12 hours"),
        ] {
            assert_eq!(time_left(seconds), shown, "{seconds}");
        }
        assert!(allowance_text(Some(12_000)).contains("It resets in 3 hours 20 minutes."));
        for none in [None, Some(0), Some(-5)] {
            assert!(allowance_text(none).contains("didn't say when it resets"), "{none:?}");
        }
    }

    #[test]
    fn retry_delays_read_as_they_did() {
        // Python's f"{delay:g}" for each.
        for (delay, shown) in [
            (30.0, "30"),
            (1.5, "1.5"),
            (0.25, "0.25"),
            (2.0 / 3.0 * 3.5, "2.33333"),
            (120.0, "120"),
            (0.001, "0.001"),
            (0.0001, "0.0001"),
            (0.00012345, "0.00012345"),
            (9.999995, "10"),
            (59.9999999, "60"),
            (123456.7, "123457"),
            (604799.9, "604800"),
        ] {
            assert_eq!(seconds_text(delay), shown, "{delay}");
        }
    }
}
