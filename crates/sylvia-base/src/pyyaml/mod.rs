//! Sylvia's YAML: one loader on libyaml's parser, with Sylvia's YAML 1.1 composer, resolver and
//! constructor, and the writer for user settings ([`safe_dump`]).
//!
//! libyaml (`libyaml-safer`, safe Rust) scans and parses YAML 1.1 into events (`events`). The
//! composer builds the node graph from them: one node per written node, an alias a reference to
//! its anchor's node, so a caller can check the graph's size and depth before anything is
//! expanded, as Sylvia's bounded loaders do ([`Hooks`]). The constructor then builds values with
//! YAML 1.1's implicit typing, kept so authored files do not change type:
//!
//! - booleans `yes`/`no`/`on`/`off`/`true`/`false` in any of their three spellings;
//! - null `~`, `null` and empty; integers with `_`, `0x`, `0b`, a leading-`0` octal and base 60
//!   (`1:30`); floats need a `.` (`1e5` is text), with `.inf` and `.nan`;
//! - merge keys (`<<`) and aliases; a repeated key keeps its first place and its last value,
//!   unless the caller refuses repeats;
//! - one document per text.
//!
//! The timestamp, binary, set, omap and pairs types are refused by [`load`] with a
//! `ConstructorError` naming the tag (an unquoted date such as `2026-01-01` resolves to a
//! timestamp), since no Sylvia value can hold them; quoting the value keeps it as text. Package
//! runtimes and Ruleset sources load that way. [`safe_load`] and [`safe_load_stream`], which read
//! Sylvia's configuration and the hand-edited provider settings file, build them instead
//! ([`Hooks::read_unread_types`]), so one such value is refused by the entry holding it and the
//! rest of the file still reads. Integers beyond the signed 64-bit range and
//! strings holding a lone surrogate are refused (`docs/rust-port/differences.md` rows 5 and 3).
//!
//! [`Loader`] remains for its callers: both values read the same way. `Loader::Pure` keeps
//! the composer's wording for an undefined alias or a repeated anchor, which names the anchor.
//! The old name `pyyaml` stays until the final clean-up sweep (#636).
//!
//! ```
//! use sylvia_base::pyyaml::{self, Hooks, Loader};
//! let mut composed = pyyaml::compose("a: [1, 2]\n", Loader::Pure).unwrap();
//! let loaded = pyyaml::construct(&mut composed, Hooks::default()).unwrap();
//! assert_eq!(loaded.to_json().unwrap(), serde_json::json!({"a": [1, 2]}));
//! ```

mod compose;
mod construct;
mod data;
mod emit;
mod error;
mod events;
mod value;

pub use compose::{resolve_scalar, Composed, Node, NodeGraph, NodeId, NodeKind, MAP_TAG, SEQ_TAG, STR_TAG};
pub use construct::{construct, Constructor, DocumentHook, FlattenHook, Hooks, MappingHook};
pub use data::{data_key_eq, Data, Recursive};
pub use emit::safe_dump;
pub use error::{Mark, MarkedError, MarkedKind, YamlError};
pub use value::{fresh_float, key_eq, Date, DateTime, Loaded, NotJson, Object, ObjectId, Value, SHARED_NAN};

use compose::Composer;
pub(crate) use events::EventSource;

/// Which caller's loader: both read with libyaml and the same constructor (module documentation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loader {
    /// Ruleset sources, configuration and user settings.
    Pure,
    /// Package runtimes.
    C,
}

/// The single document's node graph.
pub fn compose(text: &str, loader: Loader) -> Result<Composed, YamlError> {
    compose_named(text, None, loader)
}

fn compose_named(text: &str, stream_name: Option<&str>, loader: Loader) -> Result<Composed, YamlError> {
    Composer::new(EventSource::new(text, stream_name), loader).single_node()
}

/// The single document's value, with a caller's constructor overrides.
pub fn load(text: &str, loader: Loader, hooks: Hooks) -> Result<Loaded, YamlError> {
    let mut composed = compose(text, loader)?;
    construct(&mut composed, hooks)
}

/// [`load`] with marks that name `stream_name` (a stored file's bytes read as
/// `"<byte string>"`). Pass the bytes decoded as UTF-8.
pub fn load_named(text: &str, stream_name: &str, loader: Loader, hooks: Hooks) -> Result<Loaded, YamlError> {
    let mut composed = compose_named(text, Some(stream_name), loader)?;
    construct(&mut composed, hooks)
}

/// The value of a configuration or settings text: the unread types are built, for the caller to
/// refuse where they stand (module documentation).
pub fn safe_load(text: &str) -> Result<Loaded, YamlError> {
    load(text, Loader::Pure, Hooks { read_unread_types: true, ..Hooks::default() })
}

/// [`safe_load`] of a file's text (see [`read_text`]); marks name the file.
pub fn safe_load_stream(text: &str, stream_name: &str) -> Result<Loaded, YamlError> {
    let mut composed = compose_named(text, Some(stream_name), Loader::Pure)?;
    construct(&mut composed, Hooks { read_unread_types: true, ..Hooks::default() })
}

/// A file's text: UTF-8, with `\r\n` and `\r` read as `\n`. Invalid UTF-8 gives the
/// `UnicodeDecodeError` text (`'utf-8' codec can't decode byte ...`).
pub fn read_text(bytes: &[u8]) -> Result<String, String> {
    let text = String::from_utf8(bytes.to_vec()).map_err(|error| utf8_error_text(bytes, &error))?;
    Ok(if text.contains('\r') { text.replace("\r\n", "\n").replace('\r', "\n") } else { text })
}

/// The `UnicodeDecodeError` text for bytes that are not UTF-8.
pub(crate) fn utf8_error_text(codes: &[u8], error: &std::string::FromUtf8Error) -> String {
    let start = error.utf8_error().valid_up_to();
    let byte = codes[start];
    match error.utf8_error().error_len() {
        None if codes.len() - start > 1 => {
            format!(
                "'utf-8' codec can't decode bytes in position {start}-{}: unexpected end of data",
                codes.len() - 1
            )
        }
        None => format!(
            "'utf-8' codec can't decode byte 0x{byte:02x} in position {start}: unexpected end of data"
        ),
        Some(_) => {
            let reason = if (0x80..=0xC1).contains(&byte) || byte >= 0xF5 {
                "invalid start byte"
            } else {
                "invalid continuation byte"
            };
            format!("'utf-8' codec can't decode byte 0x{byte:02x} in position {start}: {reason}")
        }
    }
}
