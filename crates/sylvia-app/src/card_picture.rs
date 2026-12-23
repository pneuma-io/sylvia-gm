//! The picture in a character file: the PNG that holds the character, or the one a Marinara Engine
//! file carries beside its texts. It is shown from the kept original and saved nowhere else, always
//! without the text hidden in it.

use crate::card_file::{is_hidden_text, png_chunks, png_without_text, text_holds_key, PNG_SIGNATURE};
use sylvia_base::{b64, Json};

/// The largest picture shown, and its largest side and area.
const MAX_PICTURE_BYTES: usize = 16 * 1024 * 1024;
const MAX_SIDE: u64 = 8192;
const MAX_PIXELS: u64 = 16_777_216;
const PNG_URL: &str = "data:image/png;base64,";

/// A picture that can be shown.
pub(crate) struct Picture {
    media_type: &'static str,
    bytes: Vec<u8>,
}

impl Picture {
    pub(crate) fn data_url(&self) -> String {
        format!("data:{};base64,{}", self.media_type, b64::b64encode(&self.bytes))
    }
}

/// A file's picture, or why it can't be shown, in words a player can read.
pub(crate) type Pictured = Result<Picture, &'static str>;

const DAMAGED: &str = "damaged";

/// The picture in `source`, an image file's bytes.
pub(crate) fn picture(source: &[u8]) -> Pictured {
    let (media_type, width, height) = kind_and_size(source).ok_or("not a PNG, JPEG or WebP picture")?;
    if width == 0 || height == 0 {
        return Err(DAMAGED);
    }
    if width > MAX_SIDE || height > MAX_SIDE || width * height > MAX_PIXELS {
        return Err("larger than 8,192 pixels a side or 16.7 million in all");
    }
    let bytes = if media_type == "image/png" {
        png_without_text(&png_chunks(source).map_err(|_| DAMAGED)?)
    } else {
        source.to_vec()
    };
    if bytes.len() > MAX_PICTURE_BYTES {
        return Err("larger than 16 MB");
    }
    Ok(Picture { media_type, bytes })
}

/// The picture in a kept original.
pub(crate) fn picture_in_file(source: &[u8]) -> Option<Pictured> {
    if source.starts_with(PNG_SIGNATURE) {
        return Some(picture(source));
    }
    let file: Json = serde_json::from_slice(source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source)).ok()?;
    let address = file.get("data").unwrap_or(&file).get("avatar")?.as_str()?;
    Some(picture_in_address(address))
}

/// The picture in a `data:` address. Nothing is ever fetched.
pub(crate) fn picture_in_address(address: &str) -> Pictured {
    let encoded = address
        .strip_prefix("data:image/")
        .and_then(|rest| rest.split_once(";base64,"))
        .ok_or("not stored in the file")?
        .1;
    picture(&b64::a2b_base64(encoded.as_bytes(), false).map_err(|_| DAMAGED)?)
}

/// Every PNG inside `value` whose hidden text holds a key, without its hidden text. Whether there
/// were any.
pub(crate) fn clean_pictures(value: &mut Json) -> bool {
    match value {
        Json::String(text) => match without_key(text) {
            Some(cleaned) => {
                *text = cleaned;
                true
            }
            None => false,
        },
        // Counted, so a first picture with a key does not end the search for a second.
        Json::Array(items) => items.iter_mut().map(clean_pictures).filter(|found| *found).count() > 0,
        _ => value
            .as_object_mut()
            .is_some_and(|map| map.values_mut().map(clean_pictures).filter(|found| *found).count() > 0),
    }
}

fn without_key(address: &str) -> Option<String> {
    let source = b64::a2b_base64(address.strip_prefix(PNG_URL)?.as_bytes(), false).ok()?;
    let chunks = png_chunks(&source).ok()?;
    let holds_key = chunks.iter().any(|chunk| is_hidden_text(chunk) && text_holds_key(chunk));
    holds_key.then(|| format!("{PNG_URL}{}", b64::b64encode(&png_without_text(&chunks))))
}

/// An image file's media type, width and height, from its own header.
fn kind_and_size(source: &[u8]) -> Option<(&'static str, u64, u64)> {
    if source.starts_with(PNG_SIGNATURE) {
        let side = |at: usize| source.get(at..at + 4).map(big_endian);
        return Some(("image/png", side(16)?, side(20)?));
    }
    if source.starts_with(b"\xff\xd8\xff") {
        let (width, height) = jpeg_size(source)?;
        return Some(("image/jpeg", width, height));
    }
    if source.starts_with(b"RIFF") && source.get(8..12) == Some(b"WEBP") {
        let (width, height) = webp_size(source)?;
        return Some(("image/webp", width, height));
    }
    None
}

fn big_endian(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0, |value, byte| value << 8 | u64::from(*byte))
}

fn little_endian(bytes: &[u8]) -> u64 {
    bytes.iter().rev().fold(0, |value, byte| value << 8 | u64::from(*byte))
}

/// The size in a JPEG's frame header, found by stepping over the segments before it.
fn jpeg_size(source: &[u8]) -> Option<(u64, u64)> {
    let mut at = 2;
    loop {
        if *source.get(at)? != 0xff {
            return None;
        }
        let marker = *source.get(at + 1)?;
        match marker {
            // Fill bytes, and the markers without a length.
            0xff => at += 1,
            0x01 | 0xd0..=0xd8 => at += 2,
            0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf => {
                let sizes = source.get(at + 5..at + 9)?;
                return Some((big_endian(&sizes[2..]), big_endian(&sizes[..2])));
            }
            // The picture's data or its end, before any frame header.
            0xd9 | 0xda => return None,
            _ => at += 2 + big_endian(source.get(at + 2..at + 4)?) as usize,
        }
    }
}

fn webp_size(source: &[u8]) -> Option<(u64, u64)> {
    match source.get(12..16)? {
        b"VP8 " => {
            let sizes = source.get(26..30)?;
            Some((little_endian(&sizes[..2]) & 0x3fff, little_endian(&sizes[2..]) & 0x3fff))
        }
        b"VP8L" => {
            let bits = little_endian(source.get(21..25)?);
            Some(((bits & 0x3fff) + 1, (bits >> 14 & 0x3fff) + 1))
        }
        b"VP8X" => {
            let sizes = source.get(24..30)?;
            Some((little_endian(&sizes[..3]) + 1, little_endian(&sizes[3..]) + 1))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_come_from_each_formats_own_header() {
        let jpeg =
            [&b"\xff\xd8\xff\xe0\x00\x04ab"[..], b"\xff\xff\xc0\x00\x0b\x08\x01\x2c\x00\xc8\x01\x01\x11\x00"]
                .concat();
        assert_eq!(kind_and_size(&jpeg), Some(("image/jpeg", 200, 300)));
        let webp = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, b"\0\0\0\0", rest].concat();
        let lossy = webp(b"VP8 ", b"\0\0\0\x9d\x01\x2a\xc8\0\x2c\x01");
        assert_eq!(kind_and_size(&lossy), Some(("image/webp", 200, 300)));
        let lossless = webp(b"VP8L", &[&[0x2f][..], &(199u32 | 299 << 14).to_le_bytes()].concat());
        assert_eq!(kind_and_size(&lossless), Some(("image/webp", 200, 300)));
        let extended = webp(b"VP8X", b"\0\0\0\0\xc7\0\0\x2b\x01\0");
        assert_eq!(kind_and_size(&extended), Some(("image/webp", 200, 300)));
        for short in [&jpeg[..12], &lossy[..28], &lossless[..23], &extended[..29], b"GIF89a", b""] {
            assert_eq!(kind_and_size(short), None);
        }
    }

    #[test]
    fn a_picture_that_is_not_in_the_file_is_never_fetched() {
        for address in ["https://example.test/a.png", "/api/avatars/a.png", "data:text/html;base64,AAAA", ""]
        {
            assert_eq!(picture_in_address(address).err(), Some("not stored in the file"), "{address}");
        }
        assert_eq!(
            picture_in_address("data:image/svg+xml;base64,PHN2Zy8+").err(),
            Some("not a PNG, JPEG or WebP picture")
        );
        assert_eq!(
            picture_in_address("data:image/png;base64,iVBORw0KGgo=").err(),
            Some("not a PNG, JPEG or WebP picture")
        );
    }
}
