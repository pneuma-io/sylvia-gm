//! Sylvia's JSON text: canonical JSON v1, the format every stored and checked hash is computed
//! over, and the other text styles Sylvia writes.
//!
//! # Canonical JSON v1
//!
//! [`canonical_bytes`] writes a value as UTF-8 bytes with these rules. They are fixed: package
//! files, locks and receipts carry hashes of these bytes, so changing any rule would change
//! stored identities.
//!
//! - **Objects:** keys sorted by Unicode code point (the same order as their UTF-8 bytes),
//!   written `{"key":value,...}` with `,` between members and `:` after a key, no spaces.
//! - **Arrays:** `[value,...]` with `,` between items, no spaces.
//! - **Strings:** UTF-8, not escaped, except `"` as `\"`, `\` as `\\`, and the control
//!   characters below U+0020: `\n`, `\r`, `\t`, `\b`, `\f`, and `\u00xx` (lowercase hex) for
//!   the rest. U+007F and everything above is written as it is.
//! - **`null`, `true`, `false`** as written.
//! - **Integers and floats stay distinct:** `1` is an integer and `1.0` a float, and they hash
//!   differently. Integers are plain decimal.
//! - **Floats** ([`float_repr`]): the shortest decimal digits that read back as the same
//!   double, a tie rounded half to even. With the value written `d.ddd x 10^e`:
//!   - for `-4 <= e < 16`, positional notation that always has a fraction:
//!     `100.0`, `0.5`, `0.0001`, `123456789.125`, `1000000000000000.0`;
//!   - otherwise exponent notation with a sign and at least two exponent digits: `1e-05`,
//!     `1.5e-05`, `1e+16`, `5e-324`, `1.7976931348623157e+308`;
//!   - zero is `0.0` or `-0.0`. NaN and the infinities cannot be written: a value holding one
//!     is refused before it gets here.
//!
//! `serde_json`'s own writer, with sorted keys, gives the same bytes except for the float
//! spelling (`1e-6` against `1e-06`). The SRD Lite runtime's schemas contain `1e-06`, so every
//! package that ships it depends on this rule.
//!
//! # The other styles
//!
//! [`Dump`] names the options of one piece of text: key sorting, ASCII escaping (`\uxxxx`,
//! lowercase, a surrogate pair above U+FFFF, for every character outside U+0020..U+007E), the
//! two separators and indentation. The named styles keep their bytes in 0.4.2: a model reads
//! some of them (tool results), and prompt caching and the comparison sessions rely on that.
//!
//! - [`Dump::CANONICAL`]: canonical JSON v1, above.
//! - [`Dump::WIRE`]: one owner protocol line (compact, ASCII, keys in insertion order).
//! - [`Dump::DEFAULT`]: `", "` and `": "`, ASCII, keys in insertion order (text a model reads).
//! - [`Dump::INDENT2`]: two-space indentation, `","` and `": "` (files a person may read).
//!
//! Objects keep their insertion order unless sorted (`serde_json` is built with
//! `preserve_order`).

use crate::Json;
use std::fmt::Write as _;

/// The options of one piece of JSON text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Dump {
    /// Order object keys by Unicode code point.
    pub sort_keys: bool,
    /// Escape every character outside U+0020..U+007E.
    pub ensure_ascii: bool,
    /// Between array items and object members.
    pub item_separator: &'static str,
    /// After an object key.
    pub key_separator: &'static str,
    /// Spaces per nesting level, one item per line; `None` writes a single line.
    pub indent: Option<usize>,
}

impl Dump {
    /// `", "` and `": "`, ASCII, keys in insertion order.
    pub const DEFAULT: Dump = Dump {
        sort_keys: false,
        ensure_ascii: true,
        item_separator: ", ",
        key_separator: ": ",
        indent: None,
    };

    /// Canonical JSON v1 (the module documentation): sorted keys, `,` and `:`, UTF-8.
    pub const CANONICAL: Dump =
        Dump { sort_keys: true, ensure_ascii: false, item_separator: ",", key_separator: ":", indent: None };

    /// One owner protocol line: `,` and `:`, ASCII, keys in insertion order.
    pub const WIRE: Dump =
        Dump { sort_keys: false, ensure_ascii: true, item_separator: ",", key_separator: ":", indent: None };

    /// Two-space indentation, `","` between items (the line break follows it) and `": "`.
    pub const INDENT2: Dump = Dump {
        sort_keys: false,
        ensure_ascii: true,
        item_separator: ",",
        key_separator: ": ",
        indent: Some(2),
    };

    /// Same options with `sort_keys` set.
    #[must_use]
    pub const fn sorted(mut self, sort_keys: bool) -> Self {
        self.sort_keys = sort_keys;
        self
    }

    /// Same options with `ensure_ascii` set.
    #[must_use]
    pub const fn ascii(mut self, ensure_ascii: bool) -> Self {
        self.ensure_ascii = ensure_ascii;
        self
    }

    /// Same options with these two separators.
    #[must_use]
    pub const fn separators(mut self, item: &'static str, key: &'static str) -> Self {
        self.item_separator = item;
        self.key_separator = key;
        self
    }
}

/// `value` as text in the style `options`.
pub fn dumps(value: &Json, options: Dump) -> String {
    let mut out = String::new();
    write_value(&mut out, value, options, 0);
    out
}

/// [`dumps`] as UTF-8 bytes.
pub fn dump_bytes(value: &Json, options: Dump) -> Vec<u8> {
    dumps(value, options).into_bytes()
}

/// Canonical JSON v1: the bytes Sylvia hashes for package, closure, payload and action identities.
pub fn canonical_bytes(value: &Json) -> Vec<u8> {
    dump_bytes(value, Dump::CANONICAL)
}
/// A float as canonical JSON v1 writes it (module documentation), which is also how Sylvia
/// shows a float as text.
///
/// Non-finite values give `NaN`, `Infinity` and `-Infinity`. A `serde_json::Value` cannot hold
/// them, so [`dumps`] never produces these.
pub fn float_repr(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "Infinity" } else { "-Infinity" }.to_owned();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0" } else { "0.0" }.to_owned();
    }
    let (digits, exponent) = shortest_digits(value.abs());
    let count = digits.len() as i32;
    // The value is 0.d1d2...dn x 10^decimal_point.
    let decimal_point = exponent + 1;

    let mut out = String::with_capacity(digits.len() + 8);
    if value < 0.0 {
        out.push('-');
    }
    if decimal_point <= -4 || decimal_point > 16 {
        out.push_str(&digits[..1]);
        if count > 1 {
            out.push('.');
            out.push_str(&digits[1..]);
        }
        let shown = decimal_point - 1;
        out.push('e');
        out.push(if shown < 0 { '-' } else { '+' });
        let _ = write!(out, "{:02}", shown.abs());
    } else if decimal_point <= 0 {
        out.push_str("0.");
        out.extend(std::iter::repeat_n('0', (-decimal_point) as usize));
        out.push_str(&digits);
    } else if decimal_point >= count {
        out.push_str(&digits);
        out.extend(std::iter::repeat_n('0', (decimal_point - count) as usize));
        out.push_str(".0");
    } else {
        let split = decimal_point as usize;
        out.push_str(&digits[..split]);
        out.push('.');
        out.push_str(&digits[split..]);
    }
    out
}

/// Shortest decimal digits that read back as `value` (positive, finite, non-zero), and the
/// decimal exponent of the first digit.
///
/// Rust's `{:e}` prints the shortest such digits, but when the exact value lies exactly halfway
/// between two equally short candidates it takes the upper one. Canonical JSON v1 rounds the
/// tie half to even: `104902988213992.125` is `...992.12`, not `...992.13`.
fn shortest_digits(value: f64) -> (String, i32) {
    let split = |text: &str| -> (String, i32) {
        let (mantissa, exponent) = text.split_once('e').expect("LowerExp always has an exponent");
        (
            mantissa.chars().filter(|c| *c != '.').collect(),
            exponent.parse().expect("LowerExp exponent is an integer"),
        )
    };
    let (digits, exponent) = split(&format!("{value:e}"));
    let count = digits.len();
    // Cheap test first: one more correctly rounded digit. Only a 5 there can be a tie.
    let (wider, _) = split(&format!("{value:.count$e}"));
    if wider.as_bytes()[count] != b'5' {
        return (digits, exponent);
    }
    // The exact decimal expansion of a double has at most 767 significant digits.
    let (exact, exact_exponent) = split(&format!("{value:.780e}"));
    let exact = exact.trim_end_matches('0');
    if exact.len() != count + 1 || !exact.ends_with('5') {
        return (digits, exponent);
    }
    let lower = &exact[..count];
    let last_is_even = (lower.as_bytes()[count - 1] - b'0').is_multiple_of(2);
    let reads_back = format!("{}.{}e{exact_exponent}", &lower[..1], &lower[1..])
        .parse::<f64>()
        .is_ok_and(|parsed| parsed == value);
    if last_is_even && reads_back {
        (lower.to_owned(), exact_exponent)
    } else {
        (digits, exponent)
    }
}

fn write_value(out: &mut String, value: &Json, options: Dump, level: usize) {
    match value {
        Json::Null => out.push_str("null"),
        Json::Bool(true) => out.push_str("true"),
        Json::Bool(false) => out.push_str("false"),
        Json::Number(number) => write_number(out, number),
        Json::String(text) => write_string(out, text, options.ensure_ascii),
        Json::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            write_newline(out, options, level + 1);
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push_str(options.item_separator);
                    write_newline(out, options, level + 1);
                }
                write_value(out, item, options, level + 1);
            }
            write_newline(out, options, level);
            out.push(']');
        }
        Json::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut entries: Vec<(&String, &Json)> = map.iter().collect();
            if options.sort_keys {
                // Code-point order is the same as UTF-8 byte order.
                entries.sort_by(|left, right| left.0.as_bytes().cmp(right.0.as_bytes()));
            }
            out.push('{');
            write_newline(out, options, level + 1);
            for (index, (key, item)) in entries.into_iter().enumerate() {
                if index > 0 {
                    out.push_str(options.item_separator);
                    write_newline(out, options, level + 1);
                }
                write_string(out, key, options.ensure_ascii);
                out.push_str(options.key_separator);
                write_value(out, item, options, level + 1);
            }
            write_newline(out, options, level);
            out.push('}');
        }
    }
}

fn write_newline(out: &mut String, options: Dump, level: usize) {
    if let Some(width) = options.indent {
        out.push('\n');
        out.extend(std::iter::repeat_n(' ', width * level));
    }
}

fn write_number(out: &mut String, number: &serde_json::Number) {
    if let Some(value) = number.as_i64() {
        let _ = write!(out, "{value}");
    } else if let Some(value) = number.as_u64() {
        let _ = write!(out, "{value}");
    } else {
        out.push_str(&float_repr(number.as_f64().expect("a JSON number is an integer or a float")));
    }
}

fn write_string(out: &mut String, text: &str, ensure_ascii: bool) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            control if (control as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", control as u32);
            }
            // ASCII escaping covers everything outside space..tilde, DEL (0x7f) included.
            other if ensure_ascii && (other as u32) > 0x7e => {
                let mut units = [0u16; 2];
                for unit in other.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            other => out.push(other),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    // The tie cases are written out exactly on purpose.
    #[allow(clippy::excessive_precision)]
    fn float_spelling_follows_canonical_json_v1() {
        for (value, expected) in [
            (1.0, "1.0"),
            (0.1, "0.1"),
            (1e15, "1000000000000000.0"),
            (1e16, "1e+16"),
            (1.5e16, "1.5e+16"),
            (1e-4, "0.0001"),
            (1e-5, "1e-05"),
            (1.5e-5, "1.5e-05"),
            (-2.5, "-2.5"),
            (123456789.125, "123456789.125"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (0.1 + 0.2, "0.30000000000000004"),
            (-0.0, "-0.0"),
            // Exactly halfway between two 17-digit candidates: rounded half to even.
            (104902988213992.125, "104902988213992.12"),
            (1782137017160129.25, "1782137017160129.2"),
        ] {
            assert_eq!(float_repr(value), expected);
        }
    }
}
