//! Base64 with the standard alphabet and `=` padding (the `base64` crate).
//!
//! - [`b64decode_validate`] and `a2b_base64(data, true)`: strict, for saved credential envelopes,
//!   uploaded package archives and character-card metadata. Every character must be in the
//!   alphabet and the padding complete; the unused low bits of the last character are not
//!   checked, as 0.4.1 did not check them.
//! - `a2b_base64(data, false)`: lenient, for YAML `!!binary` values: characters outside the
//!   alphabet are skipped and the first complete padding ends the data.
//! - [`b64encode`], [`b2a_base64`] and [`encodebytes`] (76-character lines).
//!
//! Errors are the `base64` crate's descriptions; every caller replaces them with its own message.
//! The old name stays until the final clean-up sweep (#636).

use base64::alphabet::STANDARD;
use base64::engine::general_purpose::{GeneralPurpose, GeneralPurposeConfig};
use base64::engine::DecodePaddingMode;
use base64::Engine as _;

/// Padded output; padded input required, its last character's spare bits not checked.
const STRICT: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireCanonical)
        .with_decode_allow_trailing_bits(true),
);

/// Input without its padding.
const UNPADDED: GeneralPurpose = GeneralPurpose::new(
    &STANDARD,
    GeneralPurposeConfig::new()
        .with_decode_padding_mode(DecodePaddingMode::RequireNone)
        .with_decode_allow_trailing_bits(true),
);

fn in_alphabet(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'+' || byte == b'/'
}

/// `data` decoded, strictly or leniently (module documentation).
pub fn a2b_base64(data: &[u8], strict: bool) -> Result<Vec<u8>, String> {
    if strict {
        return STRICT.decode(data).map_err(|error| error.to_string());
    }
    let mut kept = Vec::with_capacity(data.len());
    let mut pads = 0;
    for &byte in data {
        if byte == b'=' {
            // Padding counts once two data characters of the last group are in.
            if kept.len() % 4 >= 2 {
                pads += 1;
                if kept.len() % 4 + pads >= 4 {
                    break;
                }
            }
        } else if in_alphabet(byte) {
            pads = 0;
            kept.push(byte);
        }
    }
    UNPADDED.decode(&kept).map_err(|error| error.to_string())
}

/// `data` encoded, with a newline after it when `newline`.
pub fn b2a_base64(data: &[u8], newline: bool) -> String {
    let mut out = STRICT.encode(data);
    if newline {
        out.push('\n');
    }
    out
}

/// `data` encoded.
pub fn b64encode(data: &[u8]) -> String {
    STRICT.encode(data)
}

/// `data` encoded in lines of 76 characters (57 bytes), each ending in a newline; nothing for
/// empty input.
pub fn encodebytes(data: &[u8]) -> String {
    data.chunks(57).map(|line| b2a_base64(line, true)).collect()
}

/// `text` decoded strictly.
pub fn b64decode_validate(text: &str) -> Result<Vec<u8>, String> {
    a2b_base64(text.as_bytes(), true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        for length in 0..70 {
            let data: Vec<u8> = (0..length).map(|i| (i * 37 % 256) as u8).collect();
            assert_eq!(b64decode_validate(&b64encode(&data)).unwrap(), data);
            assert_eq!(a2b_base64(encodebytes(&data).as_bytes(), false).unwrap(), data);
        }
        assert_eq!(encodebytes(&[0u8; 60]).lines().map(str::len).collect::<Vec<_>>(), [76, 4]);
    }

    #[test]
    fn strict_refuses_what_lenient_skips() {
        for bad in ["aGk", "aGk=x", "aG k=", "=aGk", "aGk==", "a===", "aGk=\n"] {
            assert!(b64decode_validate(bad).is_err(), "{bad:?}");
        }
        assert_eq!(b64decode_validate("aGk=").unwrap(), b"hi");
        // Spare bits in the last character are not checked.
        assert_eq!(b64decode_validate("aGl=").unwrap(), b"hi");
        assert_eq!(a2b_base64(b"aG k=\n", false).unwrap(), b"hi");
        assert_eq!(a2b_base64(b"aGk=ignored", false).unwrap(), b"hi");
        assert_eq!(a2b_base64(b"aGk", false).unwrap(), b"hi");
        assert!(a2b_base64(b"a", false).is_err());
    }
}
