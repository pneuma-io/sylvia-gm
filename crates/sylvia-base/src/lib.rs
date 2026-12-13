//! Shared foundations of every Sylvia GM crate.
//!
//! - [`json`]: Sylvia's JSON: canonical JSON v1 and the other text styles it writes, and how it
//!   reads text. Anything hashed or stored goes through it.
//! - [`hash`]: SHA-256 helpers (lowercase hex digests).
//! - [`error`]: the coded error every owner reply is built from.
//! - [`text`]: text helpers on Rust's Unicode support: trimming, case folding, code-point
//!   length, identifiers, quoting for messages, number text and case-insensitive search.
//! - [`b64`]: base64, strict for stored and uploaded data, lenient for YAML `!!binary`.
//! - [`weburl`]: URLs for security checks on the `url` crate, anchored to the text as written.
//! - [`yaml`]: Sylvia's YAML 1.1 reader on libyaml's parser, and the settings writer.
//! - [`resources`]: where a packaged build keeps the files it ships beside its programs.
//! - [`testing`]: test helpers for every crate's tests, such as [`testing::assert_same_json`],
//!   which checks JSON values and their key order (`assert_eq!` on `Value`s ignores order).
//! - [`winreg`]: reading the current user's registry values, read-only.

#![warn(unreachable_pub)]

pub mod b64;
pub mod error;
pub mod hash;
pub mod json;
pub mod resources;
pub mod testing;
pub mod text;
pub mod weburl;
pub mod winreg;
pub mod yaml;

pub use error::{CodedError, CodedResult, RecordDiagnostic};

/// JSON value used at Sylvia's extension points (package-declared fields, provider payloads).
///
/// Object keys keep insertion order (`serde_json` is built with `preserve_order`), and integers
/// and floats stay distinct: `1` and `1.0` encode differently. Hashes and stored text rely on
/// both.
pub type Json = serde_json::Value;
/// Ordered JSON object.
pub type JsonMap = serde_json::Map<String, serde_json::Value>;
