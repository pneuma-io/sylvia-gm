//! JSON from bytes: the encoding found as RFC 4627 describes (a byte-order mark, or the pattern
//! of zero bytes in the first four), the text decoded strictly, then read as [`super::loads`].
//!
//! UTF-8 errors keep their wording: `'utf-8' codec can't decode byte 0x.. in position N: ...`.
//! A UTF-16 or UTF-32 text that does not decode is refused with the same pattern and the
//! encoding's name, for example `'utf-16-le' codec can't decode bytes in position 4-5: truncated
//! data`. Surrogates do not decode in any of them.

use crate::{pystr, CodedError, Json};

/// The encoding of JSON `data`: `utf-32`, `utf-16` or `utf-8-sig` after a byte-order mark;
/// otherwise `utf-16-be`, `utf-16-le`, `utf-32-be` or `utf-32-le` from where the zero bytes are,
/// or `utf-8`.
pub fn detect_encoding(data: &[u8]) -> &'static str {
    if data.starts_with(&[0, 0, 0xFE, 0xFF]) || data.starts_with(&[0xFF, 0xFE, 0, 0]) {
        return "utf-32";
    }
    if data.starts_with(&[0xFE, 0xFF]) || data.starts_with(&[0xFF, 0xFE]) {
        return "utf-16";
    }
    if data.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return "utf-8-sig";
    }
    if data.len() >= 4 {
        if data[0] == 0 {
            return if data[1] != 0 { "utf-16-be" } else { "utf-32-be" };
        }
        if data[1] == 0 {
            return if data[2] != 0 || data[3] != 0 { "utf-16-le" } else { "utf-32-le" };
        }
    } else if data.len() == 2 {
        if data[0] == 0 {
            return "utf-16-be";
        }
        if data[1] == 0 {
            return "utf-16-le";
        }
    }
    "utf-8"
}

fn position_text(name: &str, data: &[u8], start: usize, end: usize, reason: &str) -> String {
    if end - start == 1 {
        format!("'{name}' codec can't decode byte 0x{:02x} in position {start}: {reason}", data[start])
    } else {
        format!("'{name}' codec can't decode bytes in position {start}-{}: {reason}", end - 1)
    }
}

/// UTF-16 from `start` (after any byte-order mark); positions count from the start of `data`.
fn utf16(data: &[u8], start: usize, little: bool, name: &str) -> Result<String, String> {
    let unit = |index: usize| {
        let pair = [data[index], data[index + 1]];
        if little {
            u16::from_le_bytes(pair)
        } else {
            u16::from_be_bytes(pair)
        }
    };
    let mut text = String::new();
    let mut index = start;
    while index + 1 < data.len() {
        let first = unit(index);
        if (0xD800..0xDC00).contains(&first) && index + 3 < data.len() {
            let second = unit(index + 2);
            if (0xDC00..0xE000).contains(&second) {
                let code = 0x10000 + ((u32::from(first) - 0xD800) << 10) + (u32::from(second) - 0xDC00);
                text.push(char::from_u32(code).expect("a paired surrogate"));
                index += 4;
                continue;
            }
        }
        match char::from_u32(u32::from(first)) {
            Some(character) => text.push(character),
            None => return Err(position_text(name, data, index, index + 2, "unpaired surrogate")),
        }
        index += 2;
    }
    if index < data.len() {
        return Err(position_text(name, data, index, data.len(), "truncated data"));
    }
    Ok(text)
}

/// UTF-32 from `start` (after any byte-order mark).
fn utf32(data: &[u8], start: usize, little: bool, name: &str) -> Result<String, String> {
    let mut text = String::new();
    let mut index = start;
    while index + 3 < data.len() {
        let quad = [data[index], data[index + 1], data[index + 2], data[index + 3]];
        let code = if little { u32::from_le_bytes(quad) } else { u32::from_be_bytes(quad) };
        if code > 0x10FFFF {
            return Err(position_text(name, data, index, index + 4, "code point not in range(0x110000)"));
        }
        match char::from_u32(code) {
            Some(character) => text.push(character),
            None => return Err(position_text(name, data, index, index + 4, "unpaired surrogate")),
        }
        index += 4;
    }
    if index < data.len() {
        return Err(position_text(name, data, index, data.len(), "truncated data"));
    }
    Ok(text)
}

/// `data` decoded in the encoding [`detect_encoding`] names; `false` beside it (kept for the
/// callers' shape: no lone surrogate is ever let through), or the decode error.
pub fn decode_detected(data: &[u8]) -> Result<(String, bool), String> {
    let text = match detect_encoding(data) {
        "utf-8" => pystr::utf8_decode(data),
        // Positions are after the byte-order mark.
        "utf-8-sig" => pystr::utf8_decode(&data[3..]),
        // After its byte-order mark, the byte order read is named.
        "utf-16" if data[0] == 0xFF => utf16(data, 2, true, "utf-16-le"),
        "utf-16" => utf16(data, 2, false, "utf-16-be"),
        "utf-16-le" => utf16(data, 0, true, "utf-16-le"),
        "utf-16-be" => utf16(data, 0, false, "utf-16-be"),
        "utf-32" if data[0] == 0xFF => utf32(data, 4, true, "utf-32-le"),
        "utf-32" => utf32(data, 4, false, "utf-32-be"),
        "utf-32-le" => utf32(data, 0, true, "utf-32-le"),
        "utf-32-be" => utf32(data, 0, false, "utf-32-be"),
        other => unreachable!("detect_encoding never names {other}"),
    }?;
    Ok((text, false))
}

/// JSON `data`: a `UnicodeDecodeError` when it does not decode, the locator's refusal
/// (`JSONDecodeError`) when it is not JSON, or the value.
pub fn loads_bytes(data: &[u8]) -> Result<Json, CodedError> {
    let (text, _) = decode_detected(data)
        .map_err(|message| CodedError::rejected(message).with_error_type("UnicodeDecodeError"))?;
    // A second byte-order mark, inside the decoded text, is where no value starts.
    if text.starts_with('\u{feff}') {
        let error = super::read::decode_error(&text, "Expecting value", 0);
        return Err(CodedError::rejected(error.to_string()).with_error_type("JSONDecodeError"));
    }
    super::loads(&text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_detected_encoding_reads() {
        let utf16le: Vec<u8> = "{\"é\":1}".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let utf16be: Vec<u8> = "[\"😀\"]".encode_utf16().flat_map(u16::to_be_bytes).collect();
        let utf32le: Vec<u8> = "[1]".chars().flat_map(|c| (c as u32).to_le_bytes()).collect();
        let mut bom16 = vec![0xFF, 0xFE];
        bom16.extend(&utf16le);
        assert_eq!(loads_bytes(&utf16le).unwrap(), json!({"é": 1}));
        assert_eq!(loads_bytes(&utf16be).unwrap(), json!(["😀"]));
        assert_eq!(loads_bytes(&utf32le).unwrap(), json!([1]));
        assert_eq!(loads_bytes(&bom16).unwrap(), json!({"é": 1}));
        assert_eq!(loads_bytes(b"\xEF\xBB\xBF[2]").unwrap(), json!([2]));
        assert_eq!(detect_encoding(&utf32le), "utf-32-le");
    }

    #[test]
    fn bytes_that_do_not_decode_are_refused() {
        let error = loads_bytes(b"[\"\xff\"]").unwrap_err();
        assert_eq!(error.error_type, Some("UnicodeDecodeError"));
        assert_eq!(error.message, "'utf-8' codec can't decode byte 0xff in position 2: invalid start byte");
        // A surrogate written straight into UTF-8 does not decode.
        assert_eq!(loads_bytes(b"[\"\xed\xa0\x80\"]").unwrap_err().error_type, Some("UnicodeDecodeError"));
        let lone: Vec<u8> = [0x5Bu16, 0xD800, 0x5D].iter().flat_map(|unit| unit.to_le_bytes()).collect();
        assert_eq!(
            loads_bytes(&lone).unwrap_err().message,
            "'utf-16-le' codec can't decode bytes in position 2-3: unpaired surrogate"
        );
        assert_eq!(
            loads_bytes(&[b'[', 0, b'1', 0, b']']).unwrap_err().message,
            "'utf-16-le' codec can't decode byte 0x5d in position 4: truncated data"
        );
        let error = loads_bytes(b"[1,]").unwrap_err();
        assert_eq!(
            (error.error_type, error.message.as_str()),
            (Some("JSONDecodeError"), "Expecting value: line 1 column 4 (char 3)")
        );
    }
}
