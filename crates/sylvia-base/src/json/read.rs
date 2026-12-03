//! Reading JSON text. `serde_json` reads every value; the locator (`super::locate`) says why and
//! where text is refused, in the wording the model and authors are shown.
//!
//! Sylvia's reading rules, on top of JSON itself:
//! - integers stay integers and floats stay floats; `-0` is the integer `0`;
//! - an integer outside `i64`/`u64`, an escaped lone surrogate and nesting of 128 levels or more
//!   are refused (`docs/rust-port/differences.md` rows 1, 3 and 4);
//! - a key repeated in one object keeps its first position and its last value, unless the caller
//!   refuses duplicates;
//! - [`loads`] refuses `NaN`, `Infinity`, `-Infinity` and numbers beyond the float range;
//!   [`loads_hooked`] and [`raw_decode`] read them as `null` and say so ([`Hooked::non_finite`]),
//!   or refuse the literals when the caller asks.

use super::locate::{line_and_column, locate, Located, Refusal};
use crate::{CodedError, Json};
use std::borrow::Cow;

/// Which refusals a hooked read adds: a key repeated in one object, and the `NaN`, `Infinity`
/// and `-Infinity` literals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HookPolicy {
    pub refuse_duplicates: bool,
    pub refuse_constants: bool,
}

/// Text that is not JSON: the reason, its character position, and that position's line and
/// column (from 1). `Display` gives `<reason>: line L column C (char P)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonDecodeError {
    pub msg: &'static str,
    /// The character index in the text.
    pub pos: usize,
    pub lineno: usize,
    pub colno: usize,
}

impl std::fmt::Display for JsonDecodeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}: line {} column {} (char {})", self.msg, self.lineno, self.colno, self.pos)
    }
}

/// Why a hooked read refused the text, the first reason found (`super::locate`).
#[derive(Debug, Clone, PartialEq)]
pub enum HookFailure {
    /// The text is not JSON.
    Decode(JsonDecodeError),
    /// A refused literal (`"NaN"`, `"Infinity"` or `"-Infinity"`).
    Constant(&'static str),
    /// This key appears twice in one object, and duplicates are refused.
    Duplicate(String),
    /// JSON a `serde_json` value cannot hold (differences rows 1, 3 and 4).
    Unsupported(CodedError),
}

/// A hooked read that succeeded.
#[derive(Debug, Clone, PartialEq)]
pub struct Hooked {
    pub value: Json,
    /// A number overflowed to infinity (`1e999`), or an accepted `NaN`/`Infinity` literal was
    /// read. `value` holds `null` in its place, and the caller refuses it with its own message.
    pub non_finite: bool,
}

/// `text` as one JSON value, for the inputs Sylvia accepts (module documentation).
///
/// Text that is not JSON gets the locator's refusal (`error_type` `JSONDecodeError`), such as
/// `Expecting value: line 1 column 1 (char 0)`; JSON Sylvia does not read gets `Invalid JSON: ...`.
pub fn loads(text: &str) -> Result<Json, CodedError> {
    let parsed = integer_rules(text).and_then(|rewritten| {
        serde_json::from_str(&rewritten)
            .map_err(|error| CodedError::rejected(format!("Invalid JSON: {error}")))
    });
    parsed.map_err(|error| match locate(text, HookPolicy::default(), false) {
        Err(Refusal::Decode(reason, position)) => {
            CodedError::rejected(decode_error(text, reason, position).to_string())
                .with_error_type("JSONDecodeError")
        }
        _ => error,
    })
}

/// `text` as one JSON value with the refusals `policy` adds.
pub fn loads_hooked(text: &str, policy: HookPolicy) -> Result<Hooked, HookFailure> {
    let located = locate(text, policy, false).map_err(|refusal| failure(text, refusal))?;
    let value = read_located(text, &located)?;
    Ok(Hooked { value, non_finite: located.non_finite })
}

/// The JSON value at the very start of `text` (no whitespace skipped first, no byte-order mark
/// checked) and the character index after it. Whatever follows is left alone.
pub fn raw_decode(text: &str) -> Result<(Hooked, usize), HookFailure> {
    let located = locate(text, HookPolicy::default(), true).map_err(|refusal| failure(text, refusal))?;
    let end = text.char_indices().nth(located.end).map_or(text.len(), |(offset, _)| offset);
    let value = read_located(&text[..end], &located)?;
    Ok((Hooked { value, non_finite: located.non_finite }, located.end))
}

/// The refusal at character `position` of `text`.
pub(super) fn decode_error(text: &str, reason: &'static str, position: usize) -> JsonDecodeError {
    let (lineno, colno) = line_and_column(text, position);
    JsonDecodeError { msg: reason, pos: position, lineno, colno }
}

fn failure(text: &str, refusal: Refusal) -> HookFailure {
    match refusal {
        Refusal::Decode(reason, position) => HookFailure::Decode(decode_error(text, reason, position)),
        Refusal::Constant(literal) => HookFailure::Constant(literal),
        Refusal::Duplicate(key) => HookFailure::Duplicate(key),
        Refusal::TooDeep => {
            HookFailure::Unsupported(CodedError::rejected("Invalid JSON: recursion limit exceeded"))
        }
    }
}

/// `serde_json`'s value for text the locator accepted, with its rewrites applied.
fn read_located(text: &str, located: &Located) -> Result<Json, HookFailure> {
    if let Some(reason) = &located.unsupported {
        return Err(HookFailure::Unsupported(CodedError::rejected(format!("Invalid JSON: {reason}"))));
    }
    let rewritten = if located.rewrites.is_empty() {
        Cow::Borrowed(text)
    } else {
        let mut out = String::with_capacity(text.len());
        let mut copied = 0;
        for &(start, end, with) in &located.rewrites {
            out.push_str(&text[copied..start]);
            out.push_str(with);
            copied = end;
        }
        out.push_str(&text[copied..]);
        Cow::Owned(out)
    };
    serde_json::from_str(&rewritten)
        .map_err(|error| HookFailure::Unsupported(CodedError::rejected(format!("Invalid JSON: {error}"))))
}

/// Sylvia's integer rules before `serde_json` reads text directly ([`loads`]):
///
/// - literals that do not fit `i64`/`u64` are refused (`serde_json` would read one as a float
///   and lose digits);
/// - `-0` is the integer zero (`serde_json` reads it as the float `-0.0`), so it becomes `0`.
fn integer_rules(text: &str) -> Result<Cow<'_, str>, CodedError> {
    let bytes = text.as_bytes();
    let mut rewritten: Option<String> = None;
    let mut copied = 0;
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'"' => {
                index += 1;
                while index < bytes.len() && bytes[index] != b'"' {
                    index += if bytes[index] == b'\\' { 2 } else { 1 };
                }
                index += 1;
            }
            b'-' | b'0'..=b'9' => {
                let start = index;
                index += 1;
                while index < bytes.len()
                    && matches!(bytes[index], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
                {
                    index += 1;
                }
                let token = &text[start..index];
                if token.contains(['.', 'e', 'E']) {
                    continue;
                }
                if token == "-0" {
                    let out = rewritten.get_or_insert_with(String::new);
                    out.push_str(&text[copied..start]);
                    out.push('0');
                    copied = index;
                } else if token.parse::<i64>().is_err() && token.parse::<u64>().is_err() {
                    return Err(CodedError::rejected(format!(
                        "Invalid JSON: integer {token} is outside the supported 64-bit range"
                    )));
                }
            }
            _ => index += 1,
        }
    }
    Ok(match rewritten {
        Some(mut out) => {
            out.push_str(&text[copied..]);
            Cow::Owned(out)
        }
        None => Cow::Borrowed(text),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::json::{dumps, Dump};
    use serde_json::json;

    #[test]
    fn wide_integers_are_refused_not_rounded() {
        assert!(loads("18446744073709551615").is_ok());
        assert!(loads("-9223372036854775808").is_ok());
        assert!(loads("18446744073709551616").is_err());
        assert!(loads(r#"{"a":[1,123456789012345678901234567890]}"#).is_err());
        // The same digits inside a string or as a float are fine.
        assert!(loads(r#""123456789012345678901234567890""#).is_ok());
        assert!(loads("123456789012345678901234567890.0").is_ok());
        assert!(loads(r#""escaped \" 99999999999999999999999""#).is_ok());
        let wide = loads_hooked("[1, 99999999999999999999]", HookPolicy::default());
        assert!(matches!(wide, Err(HookFailure::Unsupported(error)) if error.message.contains("64-bit")));
    }

    #[test]
    fn nesting_is_limited_to_127_levels() {
        let nested = |depth: usize| format!("{}{}", "[".repeat(depth), "]".repeat(depth));
        assert!(loads(&nested(127)).is_ok());
        assert!(loads(&nested(128)).is_err());
        let objects = |depth: usize| format!("{}1{}", "{\"a\":".repeat(depth), "}".repeat(depth));
        assert!(loads(&objects(127)).is_ok());
        assert!(loads(&objects(128)).is_err());
        assert!(loads_hooked(&nested(127), HookPolicy::default()).is_ok());
        // Too deep is refused where it starts, even before a later syntax error.
        let deep_then_broken = format!("{}x", nested(128));
        assert!(matches!(
            loads_hooked(&deep_then_broken, HookPolicy::default()),
            Err(HookFailure::Unsupported(error)) if error.message == "Invalid JSON: recursion limit exceeded"
        ));
    }

    #[test]
    fn negative_zero_integer_is_zero() {
        let text = "[-0, -0.0, \"-0\", {\"k\":-0}]";
        assert_eq!(dumps(&loads(text).unwrap(), Dump::WIRE), r#"[0,-0.0,"-0",{"k":0}]"#);
        let hooked = loads_hooked(text, HookPolicy::default()).unwrap();
        assert_eq!(dumps(&hooked.value, Dump::WIRE), r#"[0,-0.0,"-0",{"k":0}]"#);
    }

    #[test]
    fn duplicate_keys_keep_first_position_and_last_value() {
        let value = loads(r#"{"dup":1,"other":2,"dup":3}"#).unwrap();
        assert_eq!(dumps(&value, Dump::WIRE), r#"{"dup":3,"other":2}"#);
        let hooked = loads_hooked(r#"{"dup":1,"other":2,"dup":3}"#, HookPolicy::default()).unwrap();
        assert_eq!(dumps(&hooked.value, Dump::WIRE), r#"{"dup":3,"other":2}"#);
        let refused = HookPolicy { refuse_duplicates: true, refuse_constants: false };
        // Escapes are read before keys are compared.
        assert_eq!(loads_hooked(r#"{"a":1,"\u0061":2}"#, refused), Err(HookFailure::Duplicate("a".into())));
    }

    #[test]
    fn refusals_carry_reason_line_column_and_character() {
        let error = |text: &str| match loads_hooked(text, HookPolicy::default()) {
            Err(HookFailure::Decode(error)) => error.to_string(),
            other => panic!("{text:?}: {other:?}"),
        };
        assert_eq!(error(""), "Expecting value: line 1 column 1 (char 0)");
        assert_eq!(
            error("{\"a\": 1,}"),
            "Expecting property name enclosed in double quotes: line 1 column 9 (char 8)"
        );
        assert_eq!(error("[1,]"), "Expecting value: line 1 column 4 (char 3)");
        assert_eq!(error("{\"a\" 1}"), "Expecting ':' delimiter: line 1 column 6 (char 5)");
        assert_eq!(error("[1 2]"), "Expecting ',' delimiter: line 1 column 4 (char 3)");
        assert_eq!(error("\"abc"), "Unterminated string starting at: line 1 column 1 (char 0)");
        assert_eq!(error("\"a\u{1}\""), "Invalid control character at: line 1 column 3 (char 2)");
        assert_eq!(error("\"\\x\""), "Invalid \\escape: line 1 column 2 (char 1)");
        assert_eq!(error("\"\\u12\""), "Invalid \\uXXXX escape: line 1 column 3 (char 2)");
        assert_eq!(error("{} x"), "Extra data: line 1 column 4 (char 3)");
        assert_eq!(
            error("\u{feff}{}"),
            "Unexpected UTF-8 BOM (decode using utf-8-sig): line 1 column 1 (char 0)"
        );
        // Lines count line feeds, and positions count characters, not bytes.
        assert_eq!(error("{\n  \"é\": tru\n}"), "Expecting value: line 2 column 8 (char 9)");
        assert_eq!(
            loads("{\n  \"é\": tru\n}").unwrap_err().message,
            "Expecting value: line 2 column 8 (char 9)"
        );
        assert_eq!(loads("[1,]").unwrap_err().error_type, Some("JSONDecodeError"));
    }

    #[test]
    fn constants_and_overflow_read_as_null_or_are_refused() {
        let plain = loads_hooked("[NaN, 1e999, -Infinity, 2]", HookPolicy::default()).unwrap();
        assert_eq!(plain.value, json!([null, null, null, 2]));
        assert!(plain.non_finite);
        let refused = HookPolicy { refuse_duplicates: false, refuse_constants: true };
        assert_eq!(loads_hooked("[1e999, Infinity]", refused), Err(HookFailure::Constant("Infinity")));
        // An overflowing number is not a literal: read as null even when literals are refused.
        assert!(loads_hooked("[1e999]", refused).unwrap().non_finite);
        // A replaced value no longer counts.
        assert!(!loads_hooked(r#"{"a":NaN,"a":1}"#, HookPolicy::default()).unwrap().non_finite);
        // `loads` reads none of them.
        assert!(loads("[NaN]").is_err());
        assert!(loads("[1e999]").is_err());
    }

    #[test]
    fn refusals_come_in_the_order_the_pass_meets_them() {
        let both = HookPolicy { refuse_duplicates: true, refuse_constants: true };
        // A constant met before the object with the repeated key closes wins...
        assert_eq!(loads_hooked(r#"{"a":1,"a":2,"b":NaN}"#, both), Err(HookFailure::Constant("NaN")));
        // ...and a repeated key in an object that closed first wins over a later constant.
        assert_eq!(loads_hooked(r#"[{"a":1,"a":2},NaN]"#, both), Err(HookFailure::Duplicate("a".into())));
        // A syntax error before either wins; one after the closed object loses to it.
        assert!(matches!(loads_hooked(r#"[x,{"a":1,"a":2}]"#, both), Err(HookFailure::Decode(_))));
        assert_eq!(loads_hooked(r#"[{"a":1,"a":2},x]"#, both), Err(HookFailure::Duplicate("a".into())));
        // Values Rust cannot hold come last.
        assert!(matches!(
            loads_hooked(r#"["\ud800", x]"#, both),
            Err(HookFailure::Decode(error)) if error.msg == "Expecting value"
        ));
        assert!(matches!(loads_hooked(r#"["\ud800"]"#, both), Err(HookFailure::Unsupported(_))));
    }

    #[test]
    fn raw_decode_reads_one_value_and_leaves_the_rest() {
        let (hooked, end) = raw_decode("[1, \"é\"] and more").unwrap();
        assert_eq!(hooked.value, json!([1, "é"]));
        assert_eq!(end, 8);
        assert!(matches!(raw_decode(" [1]"), Err(HookFailure::Decode(error)) if error.pos == 0));
        let (hooked, end) = raw_decode("[NaN]x").unwrap();
        assert!(hooked.non_finite);
        assert_eq!(end, 5);
    }
}
