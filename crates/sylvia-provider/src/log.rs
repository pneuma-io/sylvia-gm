//! Warnings the Python modules write with `logging`, and coded warnings for the owner's runtime
//! log.
//!
//! The Python owner configures no logging handler, so a `WARNING` record reaches stderr through
//! `logging.lastResort` as the bare message. This keeps that one observable effect.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// The runtime log's code for a request whose saved conversation was put right before it was sent.
pub const HISTORY_REPAIRED: &str = "provider_history_repaired";

/// Where coded warnings go: the owner's runtime log, set once at start-up.
pub type WarningSink = Arc<dyn Fn(&str) + Send + Sync>;

/// The runtime log's code for a reply told to its end that the owner refused to record as ended.
pub const REPLY_NOT_ENDED: &str = "reply_not_ended";

/// The runtime log's code for a reply that ended without an answer to the player's
/// out-of-character message, asked for after its closing scene.
pub const ANSWER_NOT_GIVEN: &str = "ooc_answer_not_given";

static WARNING_SINK: OnceLock<WarningSink> = OnceLock::new();

/// `logger.warning(message)` with no handler configured.
pub fn warning(message: &str) {
    eprintln!("{message}");
}

/// Send coded warnings to `sink` from now on (the owner's runtime log). Only the first sink set
/// in a process is kept.
pub fn set_warning_sink(sink: WarningSink) {
    let _ = WARNING_SINK.set(sink);
}

/// A content-free warning, by its code: to the sink when one is set, else to stderr.
pub fn warning_code(code: &str) {
    match WARNING_SINK.get() {
        Some(sink) => sink(code),
        None => warning(code),
    }
}

/// [`warning_code`] the first time `code` is said of the campaign (or session) `of` while the program runs:
/// for something that stays true from one request to the next.
pub fn warning_code_once(code: &'static str, of: &str) {
    static SAID: Mutex<Option<HashSet<(&'static str, String)>>> = Mutex::new(None);
    let first = SAID
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_with(HashSet::new)
        .insert((code, of.to_owned()));
    if first {
        warning_code(code);
    }
}
