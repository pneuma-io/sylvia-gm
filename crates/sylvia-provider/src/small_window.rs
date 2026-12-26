//! What the player reads when a model's context window is too small for what Sylvia has to send.
//!
//! The figures are the model's own window and the size of the real request, never fixed numbers.
//! Each sentence is one literal, because a problem report finds an error's words by the literals in
//! the source.

use crate::context_fit::grouped;

/// A size as the player reads it: up to the next thousand, so what they are told is enough.
fn about(tokens: i64) -> String {
    grouped(tokens.saturating_add(999).div_euclid(1000).saturating_mul(1000))
}

/// Before anything is sent: the campaign's first request is larger than the window.
pub fn before_start(window: i64, needed: i64) -> String {
    format!(
        "This model's context window holds {} tokens, and Sylvia needs about {} to start this campaign. Load the \
         model with a larger context window, or choose another model.",
        grouped(window),
        about(needed)
    )
}

/// The server refused the campaign's opening as too large, and nothing in it can be shortened.
pub fn opening_refused(window: Option<i64>, needed: i64) -> String {
    let about = about(needed);
    match window.map(|window| (grouped(window), needed > window)) {
        Some((window, true)) => format!(
            "This model's context window is too small to start the campaign. It holds {window} tokens, and Sylvia \
             needs about {about}. Your campaign is saved. Load the model with a larger context window or choose \
             another model, then press Retry."
        ),
        // The server counts more tokens than Sylvia expected, so no figure here would be true.
        Some((window, false)) => format!(
            "This model's context window is too small to start the campaign. It holds {window} tokens, and Sylvia \
             needs more than that. Your campaign is saved. Load the model with a larger context window or choose \
             another model, then press Retry."
        ),
        None => format!(
            "This model's context window is too small to start the campaign. Sylvia needs about {about} tokens. Your \
             campaign is saved. Load the model with a larger context window or choose another model, then press \
             Retry. Set this model's limit in Settings, Models: Model settings, Advanced model settings, and \
             Sylvia checks the size before a campaign starts."
        ),
    }
}

/// `/compact` on a chat with nothing that can be shortened.
pub const NOTHING_TO_SHORTEN: &str = "Nothing in this chat can be shortened yet. Everything is saved.";

/// How the player goes on after a refused reply, once the model has room for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AfterRefusal {
    /// A campaign's reply waits on its card, and a new message is held until it is settled.
    Retry,
    /// A Builder chat takes the next message.
    SendAgain,
}

/// The server refused a reply in progress as too large, and nothing in it can be shortened.
pub fn reply_refused(window: Option<i64>, next: AfterRefusal) -> String {
    let next = match next {
        AfterRefusal::Retry => "press Retry",
        AfterRefusal::SendAgain => "send your message again",
    };
    match window.map(grouped) {
        Some(window) => format!(
            "This reply has outgrown this model's context window ({window} tokens). Everything up to here is saved. \
             Load the model with a larger context window or choose another model, then {next}."
        ),
        None => format!(
            "This reply has outgrown this model's context window. Everything up to here is saved. Load the model \
             with a larger context window or choose another model, then {next}."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::{before_start, opening_refused, reply_refused, AfterRefusal, NOTHING_TO_SHORTEN};

    /// The needed size is rounded up, so it is never below what the request takes.
    #[test]
    fn sizes_are_grouped_and_the_needed_one_rounds_up() {
        let text = before_start(32_768, 35_001);
        assert!(text.contains("holds 32,768 tokens"), "{text}");
        assert!(text.contains("about 36,000 to start"), "{text}");
        assert!(before_start(8_192, 35_000).contains("about 35,000 to start"));
    }

    #[test]
    fn a_refused_opening_names_a_need_only_when_it_is_larger_than_the_window() {
        assert!(opening_refused(Some(32_768), 35_001)
            .contains("holds 32,768 tokens, and Sylvia needs about 36,000."));
        assert!(opening_refused(Some(32_768), 30_000).contains("needs more than that"));
        let unknown = opening_refused(None, 30_000);
        assert!(unknown.contains("Sylvia needs about 30,000 tokens."));
        assert!(unknown.contains("Set this model's limit in Settings"));
    }

    #[test]
    fn a_refused_reply_names_the_way_on_that_its_chat_has() {
        assert!(reply_refused(Some(65_536), AfterRefusal::Retry).ends_with("then press Retry."));
        assert!(reply_refused(None, AfterRefusal::SendAgain).ends_with("then send your message again."));
    }

    #[test]
    fn no_sentence_speaks_of_sources_or_exchanges() {
        for text in [
            before_start(1, 2),
            opening_refused(None, 1),
            reply_refused(None, AfterRefusal::Retry),
            reply_refused(Some(65_536), AfterRefusal::SendAgain),
            NOTHING_TO_SHORTEN.to_owned(),
        ] {
            for word in ["bounded", "exchange", "instructions", "source"] {
                assert!(!text.contains(word), "{text}");
            }
        }
    }
}
