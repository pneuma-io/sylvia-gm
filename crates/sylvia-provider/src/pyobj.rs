//! The bits of Python semantics provider code still relies on: truthiness, `int(x or 0)`,
//! Python type names and `repr()` of text. (#628 moves the rest out; the Chat Completions
//! SDK's declared fields are in [`crate::chat_models`].)

use sylvia_base::Json;

/// Python truthiness of a plain JSON value. An SDK model is always truthy; callers that hold one
/// check for an object first.
fn truthy(value: &Json) -> bool {
    match value {
        Json::Null => false,
        Json::Bool(flag) => *flag,
        Json::Number(number) => number.as_f64().is_some_and(|n| n != 0.0),
        Json::String(text) => !text.is_empty(),
        Json::Array(items) => !items.is_empty(),
        Json::Object(map) => !map.is_empty(),
    }
}

/// Python's type name for a JSON value, as error messages show it.
pub fn type_name(value: &Json) -> &'static str {
    match value {
        Json::Null => "NoneType",
        Json::Bool(_) => "bool",
        Json::Number(number) if number.is_f64() => "float",
        Json::Number(_) => "int",
        Json::String(_) => "str",
        Json::Array(_) => "list",
        Json::Object(_) => "dict",
    }
}

/// A Python exception raised by accident of the data's shape (`AttributeError`, `TypeError`,
/// `KeyError`, `ValueError`), not a provider error. Callers convert it the way Python's
/// `except Exception` around them does. The message imitates Python's where it is cheap; it is
/// never stored or shown (the owner replaces it with a fixed sentence).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Incidental(pub String);

impl Incidental {
    /// `AttributeError: '<type>' object has no attribute '<name>'`.
    pub fn no_attribute(value: &Json, name: &str) -> Self {
        Self(format!("'{}' object has no attribute '{name}'", type_name(value)))
    }
}

/// The refusal for a provider number outside the 64-bit range. Python's integers are unbounded,
/// so Python would carry on; Rust refuses instead of storing a clamped value (`differences.md`).
pub const COUNT_OVERFLOW: &str = "Provider usage count is outside the supported integer range";

/// `int(value or 0)`, refusing a value outside the 64-bit range with [`COUNT_OVERFLOW`].
pub fn int_or_zero(value: &Json) -> Result<i64, Incidental> {
    if !truthy(value) {
        return Ok(0);
    }
    let overflow = || Incidental(COUNT_OVERFLOW.into());
    match value {
        Json::Bool(flag) => Ok(i64::from(*flag)),
        Json::Number(number) => {
            if let Some(whole) = number.as_i64() {
                return Ok(whole);
            }
            if !number.is_f64() {
                // An integer above i64::MAX.
                return Err(overflow());
            }
            let float = number.as_f64().unwrap_or(0.0);
            if !float.is_finite() {
                return Err(Incidental("cannot convert float infinity to integer".into()));
            }
            let whole = float.trunc();
            // i64 holds [-2^63, 2^63).
            if !(-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&whole) {
                return Err(overflow());
            }
            Ok(whole as i64)
        }
        Json::String(text) => match python_int_text(text) {
            IntText::Value(value) => Ok(value),
            IntText::Overflow => Err(overflow()),
            IntText::Invalid => {
                Err(Incidental(format!("invalid literal for int() with base 10: {}", py_repr_str(text))))
            }
        },
        other => Err(Incidental(format!(
            "int() argument must be a string, a bytes-like object or a real number, not '{}'",
            type_name(other)
        ))),
    }
}

/// What `int(text)` makes of a string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntText {
    Value(i64),
    /// Valid digits, but outside the 64-bit range.
    Overflow,
    Invalid,
}

/// `int(text)`, `None` where Python raises or the value does not fit in 64 bits.
pub(crate) fn parse_python_int(text: &str) -> Option<i64> {
    match python_int_text(text) {
        IntText::Value(value) => Some(value),
        _ => None,
    }
}

/// `int(text)` (`sylvia_base::pystr::parse_int`, Python's string rules).
pub fn python_int_text(text: &str) -> IntText {
    match sylvia_base::pystr::parse_int(text) {
        Ok(value) => IntText::Value(value),
        Err(sylvia_base::pystr::IntParseError::OutOfRange { .. }) => IntText::Overflow,
        Err(_) => IntText::Invalid,
    }
}

/// `type(value) is int and value >= 0` (a `bool` is not an `int` here).
pub fn observed_count(value: Option<&Json>) -> Option<i64> {
    match value? {
        Json::Number(number) if !number.is_f64() => number.as_i64().filter(|n| *n >= 0),
        _ => None,
    }
}

/// `repr(text)` for a `str` (`sylvia_base::pystr::repr`: Python's quote choice and escapes,
/// non-printable characters included).
pub fn py_repr_str(text: &str) -> String {
    sylvia_base::pystr::repr(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn int_or_zero_reads_python_int_text() {
        assert_eq!(int_or_zero(&json!("12")), Ok(12));
        assert_eq!(int_or_zero(&json!(3.9)), Ok(3));
        assert_eq!(int_or_zero(&json!(null)), Ok(0));
    }

    #[test]
    fn counts_outside_64_bits_are_refused_not_clamped() {
        let refused = Err(Incidental(COUNT_OVERFLOW.into()));
        assert_eq!(int_or_zero(&json!(18_446_744_073_709_551_615u64)), refused);
        assert_eq!(int_or_zero(&json!(1e19)), refused);
        assert_eq!(int_or_zero(&json!(-1e19)), refused);
        assert_eq!(int_or_zero(&json!("99999999999999999999")), refused);
        assert_eq!(int_or_zero(&json!(9.2e18)), Ok(9_200_000_000_000_000_000));
        assert_eq!(int_or_zero(&json!("-9223372036854775808")), Ok(i64::MIN));
        assert_eq!(int_or_zero(&json!(i64::MAX)), Ok(i64::MAX));
    }
}
