//! A float from number text.

use super::int_parse::{decimal_and_space_to_ascii, is_ascii_c_space, ValueError};
use super::repr::repr;

/// A float from `text`: decimal digits of any script read as ASCII digits, underscores only
/// between two digits, ASCII whitespace around it ignored, then a decimal
/// (`[+-]digits[.digits][(e|E)[+-]digits]`, with a digit on at least one side of the point) or
/// `[+-]inf`, `[+-]infinity`, `[+-]nan` in any case: the grammar of Rust's `f64` parser, which
/// rounds correctly and overflows to an infinity. Any failure is
/// `could not convert string to float: ` and the quoted text, untruncated.
pub fn parse_float(text: &str) -> Result<f64, ValueError> {
    let error = || ValueError::new(format!("could not convert string to float: {}", repr(text)));
    let ascii = decimal_and_space_to_ascii(text);
    let mut body = String::with_capacity(ascii.len());
    let mut previous = 0u8;
    for &byte in &ascii {
        if byte == b'_' {
            if !previous.is_ascii_digit() {
                return Err(error());
            }
        } else {
            if previous == b'_' && !byte.is_ascii_digit() {
                return Err(error());
            }
            body.push(char::from(byte));
        }
        previous = byte;
    }
    if previous == b'_' {
        return Err(error());
    }
    body.trim_matches(|c: char| u8::try_from(c).is_ok_and(is_ascii_c_space)).parse().map_err(|_| error())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_cases() {
        assert_eq!(parse_float(" 1_0.5 "), Ok(10.5));
        assert_eq!(parse_float("1.e5"), Ok(100000.0));
        assert_eq!(parse_float(".5"), Ok(0.5));
        assert_eq!(parse_float("-InFiNiTy"), Ok(f64::NEG_INFINITY));
        assert!(parse_float("-nan").unwrap().is_nan());
        assert!(parse_float("-0").unwrap().is_sign_negative());
        assert_eq!(parse_float("1e999999999999"), Ok(f64::INFINITY));
        assert_eq!(parse_float("\u{0663}.\u{0665}"), Ok(3.5));
        for bad in
            ["", " ", ".", "e5", "1_", "_1", "1__0", "1_.5", "1._5", "infin", "nanx", "0x10", "1e", "1\x1c"]
        {
            assert_eq!(
                parse_float(bad).unwrap_err().message,
                format!("could not convert string to float: {}", repr(bad)),
                "{bad:?}"
            );
        }
    }
}
