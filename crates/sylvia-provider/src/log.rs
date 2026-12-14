//! Warnings for whoever reads the owner's stderr.
//!
//! A warning is written to stderr as the bare message, with no level or source.

/// Writes `message` to stderr as a warning.
pub fn warning(message: &str) {
    eprintln!("{message}");
}
