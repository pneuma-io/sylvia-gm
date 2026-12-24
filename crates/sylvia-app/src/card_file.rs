//! A character file's bytes: the JSON in it, plain or inside a PNG, and the copy of the file that may
//! be kept.
//!
//! The copy is the file itself, byte for byte, unless something in it looks like a key
//! ([`crate::import_secrets`]). Then the copy is made again without the key and, for a PNG, without
//! any hidden text but the character's.

use crate::card_picture::{clean_pictures, picture, Pictured};
use crate::character_profiles::{parse_json_within, JsonRefusal};
use crate::import_secrets::{clean_json, cleaned_text};
use std::borrow::Cow;
use std::io::Read;
use sylvia_base::{b64, Json};
use sylvia_domain::{DomainError, DomainResult};

/// The largest character file read. The browser version's upload limit is the same.
pub const MAX_CARD_BYTES: usize = 48 * 1024 * 1024;
/// The longest character text read from a PNG, as it is stored there (base64).
pub(crate) const MAX_PNG_CARD_CHARS: usize = 12_000_000;
const MAX_PNG_CHUNKS: usize = 4096;
/// The most read of one compressed text in a PNG when looking for keys.
const MAX_INFLATED_TEXT: u64 = 4 * 1024 * 1024;

pub(crate) const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
/// What a player is told about a picture that is only a picture.
pub(crate) const PICTURE_ONLY: &str =
    "This picture has no character in it. Export the character from its app as a PNG character card.";
const DAMAGED_PICTURE: &str =
    "This picture is damaged or incomplete. Copy it again, or export the character again from its app.";

fn refused(message: impl Into<String>) -> DomainError {
    DomainError::value(message)
}

/// One character file, read.
pub(crate) struct CardFile<'a> {
    /// The bytes that may be kept: the file's own, or a copy without its keys.
    pub(crate) kept: Cow<'a, [u8]>,
    /// `png` or `json`.
    pub(crate) container: &'static str,
    pub(crate) value: Json,
    /// A PNG that holds both a V2 and a V3 character.
    pub(crate) dual: bool,
    /// Whether something that looks like a key was taken out.
    pub(crate) key_removed: bool,
    /// The PNG as a picture.
    pub(crate) picture: Option<Pictured>,
}

/// `size` in the unit a player reads it in.
pub(crate) fn size_text(size: usize) -> String {
    const MB: usize = 1024 * 1024;
    if size >= MB {
        format!("{} MB", size.div_ceil(MB))
    } else {
        format!("{} KB", size.div_ceil(1024).max(1))
    }
}

/// The character in `source`, with nothing in it that looks like a key.
pub(crate) fn read_card_file(source: &[u8]) -> DomainResult<CardFile<'_>> {
    if source.is_empty() {
        return Err(refused("This file is empty. Export the character again from its app."));
    }
    if source.len() > MAX_CARD_BYTES {
        return Err(refused(format!(
            "This file is larger than {}, the most Sylvia reads for one character. Remove pictures or other \
             extras from the character in its app, then export it again.",
            size_text(MAX_CARD_BYTES)
        )));
    }
    if source.starts_with(b"PK") {
        return Err(refused("This is an archive. Unpack it and choose a character file inside it."));
    }
    if source.starts_with(PNG_SIGNATURE) {
        return read_png(source);
    }
    // Some editors mark a UTF-8 file with a byte order mark.
    let text = source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source);
    let mut value = parse_card_json(text)?;
    let key_removed = clean_json(&mut value) | clean_pictures(&mut value);
    let kept = if key_removed { Cow::Owned(value.to_string().into_bytes()) } else { Cow::Borrowed(source) };
    Ok(CardFile { kept, container: "json", value, dual: false, key_removed, picture: None })
}

fn parse_card_json(text: &[u8]) -> DomainResult<Json> {
    parse_json_within(text, MAX_CARD_BYTES).map_err(|refusal| {
        refused(match refusal {
            JsonRefusal::At { line, column } => format!(
                "This file is damaged or incomplete (line {line}, column {column}). Export the character again \
                 from its app."
            ),
            JsonRefusal::TooDeep => "This file's settings are nested too deeply for Sylvia to read. Remove the \
                                     character's extension settings in its app, then export it again."
                .into(),
            JsonRefusal::Size | JsonRefusal::NotFinite | JsonRefusal::Malformed => {
                "This file is damaged or isn't a character file. Export the character again from its app.".into()
            }
        })
    })
}

fn u32_at(data: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(data[offset..offset + 4].try_into().expect("four bytes"))
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = flate2::Crc::new();
    crc.update(data);
    crc.sum()
}

/// One PNG chunk: its kind, its data and the whole of it as it sits in the file.
pub(crate) struct Chunk<'a> {
    kind: &'a [u8],
    data: &'a [u8],
    whole: &'a [u8],
}

/// A complete PNG's chunks, each checked against its checksum.
pub(crate) fn png_chunks(source: &[u8]) -> DomainResult<Vec<Chunk<'_>>> {
    let damaged = || refused(DAMAGED_PICTURE);
    let mut offset = PNG_SIGNATURE.len();
    let mut found: Vec<Chunk<'_>> = Vec::new();
    while found.last().is_none_or(|chunk| chunk.kind != b"IEND") {
        if offset + 12 > source.len() || found.len() >= MAX_PNG_CHUNKS {
            return Err(damaged());
        }
        let size = u32_at(source, offset) as usize;
        let end = offset + 12 + size;
        if end > source.len() {
            return Err(damaged());
        }
        let checked = &source[offset + 4..end - 4];
        if crc32(checked) != u32_at(source, end - 4) {
            return Err(damaged());
        }
        let (kind, data) = checked.split_at(4);
        found.push(Chunk { kind, data, whole: &source[offset..end] });
        offset = end;
    }
    let headers = found.iter().filter(|chunk| chunk.kind == b"IHDR").count();
    let complete = offset == source.len()
        && headers == 1
        && found[0].kind == b"IHDR"
        && found[0].data.len() == 13
        && found.last().is_some_and(|chunk| chunk.data.is_empty())
        && found.iter().any(|chunk| chunk.kind == b"IDAT");
    if complete {
        Ok(found)
    } else {
        Err(damaged())
    }
}

/// A `tEXt` chunk's keyword and text.
fn text_parts(data: &[u8]) -> (&[u8], &[u8]) {
    match data.iter().position(|byte| *byte == 0) {
        Some(at) => (&data[..at], &data[at + 1..]),
        None => (data, &data[data.len()..]),
    }
}

/// Whether a chunk holds text a viewer never shows.
pub(crate) fn is_hidden_text(chunk: &Chunk<'_>) -> bool {
    matches!(chunk.kind, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf")
}

/// Whether a chunk of hidden text holds something that looks like a key, as it is or as a character
/// card's encoded text.
pub(crate) fn text_holds_key(chunk: &Chunk<'_>) -> bool {
    let (_, text) = text_parts(chunk.data);
    let inflated = |data: &[u8]| {
        let mut out = Vec::new();
        // What could be read before a fault is still looked at.
        let _ = flate2::read::ZlibDecoder::new(data).take(MAX_INFLATED_TEXT).read_to_end(&mut out);
        out
    };
    let bytes: Cow<'_, [u8]> = match chunk.kind {
        b"zTXt" => inflated(text.get(1..).unwrap_or_default()).into(),
        // Keyword, compression flag and method, language, translated keyword, text.
        b"iTXt" if text.first() == Some(&1) => {
            let (_, rest) = text_parts(text.get(2..).unwrap_or_default());
            inflated(text_parts(rest).1).into()
        }
        _ => chunk.data.into(),
    };
    if cleaned_text(&String::from_utf8_lossy(&bytes)).is_some() {
        return true;
    }
    if chunk.kind != b"tEXt" {
        return false;
    }
    let Ok(decoded) = b64::a2b_base64(text, true) else { return false };
    match parse_card_json(&decoded) {
        Ok(mut value) => clean_json(&mut value),
        Err(_) => cleaned_text(&String::from_utf8_lossy(&decoded)).is_some(),
    }
}

/// A character inside a PNG. `value` is `None` for a second copy that can't be read.
struct Embedded<'a> {
    index: usize,
    keyword: &'a [u8],
    value: Option<Json>,
}

/// The character in one text chunk, its keys blanked, and whether it had any.
fn embedded_card(encoded: &[u8]) -> DomainResult<(Json, bool)> {
    if encoded.len() > MAX_PNG_CARD_CHARS {
        return Err(refused(format!(
            "The character in this picture is larger than {}. Export it as JSON, or make its lorebook smaller in \
             its app.",
            size_text(MAX_PNG_CARD_CHARS / 4 * 3)
        )));
    }
    let decoded = b64::a2b_base64(encoded, true).map_err(|_| refused(DAMAGED_PICTURE))?;
    let mut value = parse_card_json(&decoded)?;
    let found = clean_json(&mut value);
    Ok((value, found))
}

fn read_png(source: &[u8]) -> DomainResult<CardFile<'_>> {
    let chunks = png_chunks(source)?;
    let (width, height) = (u64::from(u32_at(chunks[0].data, 0)), u64::from(u32_at(chunks[0].data, 4)));
    if width == 0 || height == 0 {
        return Err(refused(DAMAGED_PICTURE));
    }

    // `chara` holds a V1 or V2 character and `ccv3` a V3 one, which is used when both are there.
    let is_card =
        |chunk: &Chunk<'_>, keyword: &[u8]| chunk.kind == b"tEXt" && text_parts(chunk.data).0 == keyword;
    let count = |keyword: &[u8]| chunks.iter().filter(|chunk| is_card(chunk, keyword)).count();
    let (v2, v3) = (count(b"chara"), count(b"ccv3"));
    if v2 + v3 == 0 {
        return Err(refused(PICTURE_ONLY));
    }
    if v2 > 1 || v3 > 1 {
        return Err(refused(
            "This picture holds the same character more than once. Export the character again from its app.",
        ));
    }
    let used: &[u8] = if v3 == 1 { b"ccv3" } else { b"chara" };

    let mut cards = Vec::new();
    let mut key_removed = false;
    for (index, chunk) in chunks.iter().enumerate() {
        if is_card(chunk, b"chara") || is_card(chunk, b"ccv3") {
            let (keyword, encoded) = text_parts(chunk.data);
            let value = match embedded_card(encoded) {
                Ok((value, found)) => {
                    key_removed |= found;
                    Some(value)
                }
                Err(refusal) if keyword == used => return Err(refusal),
                Err(_) => {
                    let text = b64::a2b_base64(encoded, false).unwrap_or_else(|_| encoded.to_vec());
                    key_removed |= cleaned_text(&String::from_utf8_lossy(&text)).is_some();
                    None
                }
            };
            cards.push(Embedded { index, keyword, value });
        } else if is_hidden_text(chunk) {
            key_removed |= text_holds_key(chunk);
        }
    }
    let kept =
        if key_removed { Cow::Owned(without_hidden_text(&chunks, &cards)) } else { Cow::Borrowed(source) };
    let value = cards.into_iter().find(|card| card.keyword == used).and_then(|card| card.value);
    Ok(CardFile {
        kept,
        container: "png",
        value: value.expect("the character used was read"),
        dual: v2 + v3 > 1,
        key_removed,
        picture: Some(picture(source)),
    })
}

/// The picture with its cleaned characters and no other text.
fn without_hidden_text(chunks: &[Chunk<'_>], cards: &[Embedded<'_>]) -> Vec<u8> {
    let mut copy = PNG_SIGNATURE.to_vec();
    for (index, chunk) in chunks.iter().enumerate() {
        if let Some(card) = cards.iter().find(|card| card.index == index) {
            let Some(value) = &card.value else { continue };
            let mut checked = b"tEXt".to_vec();
            checked.extend(card.keyword);
            checked.push(0);
            checked.extend(b64::b64encode(value.to_string().as_bytes()).bytes());
            copy.extend(((checked.len() - 4) as u32).to_be_bytes());
            copy.extend(&checked);
            copy.extend(crc32(&checked).to_be_bytes());
        } else if !is_hidden_text(chunk) {
            copy.extend(chunk.whole);
        }
    }
    copy
}

/// The picture alone, with no hidden text at all.
pub(crate) fn png_without_text(chunks: &[Chunk<'_>]) -> Vec<u8> {
    without_hidden_text(chunks, &[])
}
