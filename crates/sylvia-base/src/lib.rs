//! Shared foundations for the Sylvia GM Rust port.
//!
//! Owned by the rewrite manager. Every lane depends on this crate, so changes here go through
//! the manager, not through a lane's own pull request.
//!
//! - [`json`]: Sylvia's JSON: canonical JSON v1 and the other text styles it writes, and how it
//!   reads text. Anything hashed or stored must go through it, never through
//!   `serde_json::to_string`.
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
//! - [`winreg`]: reading the current user's registry values (read-only; the rule 9 module for
//!   the registry).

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

// The old module names, for `sylvia-provider` until its last clean-up piece lands; the final
// sweep (#636) moves it to the new names and removes these.
#[doc(hidden)]
pub use b64 as pybase64;
#[doc(hidden)]
pub use json as pyjson;
#[doc(hidden)]
pub use text as pystr;
#[doc(hidden)]
pub use yaml as pyyaml;

pub use error::{CodedError, CodedResult};

/// JSON value used at Sylvia's extension points (package-declared fields, provider payloads).
///
/// Object keys keep insertion order (`serde_json` is built with `preserve_order`), which is what
/// a Python `dict` does. Integers and floats stay distinct, as in Python: `1` and `1.0` encode
/// differently.
pub type Json = serde_json::Value;
/// Ordered JSON object, the counterpart of a Python `dict[str, Any]`.
pub type JsonMap = serde_json::Map<String, serde_json::Value>;
