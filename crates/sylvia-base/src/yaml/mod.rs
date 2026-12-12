//! Sylvia's YAML: one reader for every file, and the writer for user settings and Ruleset
//! runtimes ([`safe_dump`]).
//!
//! libyaml (`libyaml-safer`, safe Rust) reads YAML 1.1 into a node graph ([`parse`]): one node
//! per written node, an alias the same node as its anchor, so a caller can measure the graph
//! before anything expands (`sylvia_domain::yaml_bounds`). [`Document::construct`] then builds
//! values with YAML 1.1's implicit typing, kept so authored files do not change type:
//!
//! - booleans `yes`/`no`/`on`/`off`/`true`/`false` in any of their three spellings;
//! - null `~`, `null` and empty; integers with `_`, `0x`, `0b`, a leading-`0` octal and base 60
//!   (`1:30`); floats need a `.` (`1e5` is text), with `.inf` and `.nan`;
//! - merge keys (`<<`) and aliases; repeated keys as the caller's [`Keys`] say;
//! - one document per text.
//!
//! Dates and times, binary data, sets, omaps and pairs are refused unless the caller asks for
//! them ([`Options::unread_types`]): no Sylvia value can hold them, and quoting keeps the text.
//! Integers beyond the signed 64-bit range are refused: they could not be stored or hashed
//! unchanged.
//!
//! ```
//! use sylvia_base::yaml;
//! let loaded = yaml::load("a: [1, 2]\n", yaml::Options::default()).unwrap();
//! assert_eq!(loaded.to_json().unwrap(), serde_json::json!({"a": [1, 2]}));
//! ```

mod construct;
mod data;
mod emit;
mod error;
mod parse;
mod value;

pub use construct::{Keys, Options};
pub use data::{data_key_eq, Data, Recursive};
pub use emit::safe_dump;
pub use error::{At, YamlError};
pub use parse::{resolve_scalar, Document, Node, NodeGraph, NodeId, NodeKind, MAP_TAG, SEQ_TAG, STR_TAG};
pub use value::{fresh_float, key_eq, Date, DateTime, Loaded, NotJson, Object, ObjectId, Value, SHARED_NAN};

/// The node graph of a text's one document.
pub fn parse(text: &str) -> Result<Document, YamlError> {
    parse::parse_named(text, None)
}

/// The value of a text's one document.
pub fn load(text: &str, options: Options) -> Result<Loaded, YamlError> {
    parse(text)?.construct(options)
}

/// The value of a configuration or settings text: dates, binary data, sets, omaps and pairs
/// are built, for the caller to refuse where they stand.
pub fn safe_load(text: &str) -> Result<Loaded, YamlError> {
    load(text, Options { unread_types: true, ..Options::default() })
}

/// [`safe_load`] of a file's text (see [`read_text`]); messages name the file.
pub fn safe_load_stream(text: &str, file: &str) -> Result<Loaded, YamlError> {
    parse::parse_named(text, Some(file))?.construct(Options { unread_types: true, ..Options::default() })
}

/// A file's text: UTF-8, with `\r\n` and `\r` read as `\n`.
pub fn read_text(bytes: &[u8]) -> Result<String, String> {
    let text = crate::text::utf8_decode(bytes)?;
    Ok(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text })
}
