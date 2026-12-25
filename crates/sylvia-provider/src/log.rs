//! Warnings the Python modules write with `logging`, and coded warnings for the owner's runtime
//! log.
//!
//! The Python owner configures no logging handler, so a `WARNING` record reaches stderr through
//! `logging.lastResort` as the bare message. This keeps that one observable effect.

use std::sync::{Arc, OnceLock};

/// The runtime log's code for a request whose saved conversation was put right before it was sent.
pub const HISTORY_REPAIRED: &str = "provider_history_repaired";

/// Where coded warnings go: the owner's runtime log, set once at start-up.
pub type WarningSink = Arc<dyn Fn(&str) + Send + Sync>;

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
