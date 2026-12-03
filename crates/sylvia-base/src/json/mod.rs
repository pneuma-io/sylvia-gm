//! Sylvia's JSON: the text it writes and hashes, and how it reads text.
//!
//! - [`text`]: canonical JSON v1 ([`canonical_bytes`]), the format every stored and checked hash
//!   is computed over, and the other styles Sylvia writes ([`Dump`]). Anything hashed or stored
//!   goes through it, never through `serde_json::to_string`.
//! - [`read`]: [`loads`], [`loads_hooked`] and [`raw_decode`]. `serde_json` reads the values;
//!   the locator (`locate`) gives the refusal and its position, in the wording the model and
//!   authors are shown.
//! - [`bytes`]: JSON from bytes in UTF-8, UTF-16 or UTF-32 ([`loads_bytes`]).

pub mod bytes;
mod locate;
pub mod read;
pub mod text;

pub use bytes::{decode_detected, detect_encoding, loads_bytes};
pub use read::{loads, loads_hooked, raw_decode, HookFailure, HookPolicy, Hooked, JsonDecodeError};
pub use text::{canonical_bytes, dump_bytes, dumps, float_repr, Dump};
