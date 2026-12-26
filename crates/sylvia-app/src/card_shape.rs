//! What a character file holds, whichever app wrote it, brought to one shape: a V1, V2 or V3
//! character whose every field is of the right kind and size.
//!
//! Only a name is required. A field that is absent is `missing`; one that can't be used is taken out
//! and named in `left_out`, and the rest of the character goes on.
//!
//! A persona, the character a player is in another app, is read the same way. SillyTavern keeps all
//! of a player's personas in one file, so a file may hold several.

use sylvia_base::hash::sha256_hex;
use sylvia_base::weburl::http_asset_reference;
use sylvia_base::{text, Json, JsonMap};
use sylvia_domain::{DomainError, DomainResult};

use crate::import_secrets::cleaned_text;

/// The longest text in a character, and the longest short one (a tag, a creator's name).
pub(crate) const LONG_TEXT: usize = 65_536;
pub(crate) const SHORT_TEXT: usize = 500;
const MAX_NAME: usize = 160;
const MAX_LIST: usize = 256;
const MAX_ASSETS: usize = 64;
const MAX_ASSET_URI: usize = 4096;
/// The most problems named one by one.
const MAX_NAMED: usize = 40;

/// A character's own texts, in reading order: the field, what a player calls it, its longest length.
/// The first five are V1's; a V1 card has no others.
const TEXTS: [(&str, &str, usize); 8] = [
    ("description", "Description", LONG_TEXT),
    ("personality", "Personality", LONG_TEXT),
    ("scenario", "Scenario", LONG_TEXT),
    ("first_mes", "First message", LONG_TEXT),
    ("mes_example", "Example dialogue", LONG_TEXT),
    ("creator_notes", "Creator's notes", LONG_TEXT),
    ("creator", "Creator", SHORT_TEXT),
    ("character_version", "Version", SHORT_TEXT),
];
const V1_TEXTS: usize = 5;

/// Lists of texts: the field, what one of them is called, its longest length, and whether an absent
/// list is worth telling the player about.
const LISTS: [(&str, &str, usize, bool); 4] = [
    ("alternate_greetings", "Alternate greeting", LONG_TEXT, true),
    ("tags", "Tag", SHORT_TEXT, true),
    ("group_only_greetings", "Group greeting", LONG_TEXT, false),
    ("source", "Source", SHORT_TEXT, false),
];

/// The format of a character from Marinara Engine's own file.
pub(crate) const MARINARA_CHARACTER: &str = "marinara-character";
/// The format of a persona from each app. A saved character with one of these is the player's own.
pub(crate) const MARINARA_PERSONA: &str = "marinara-persona";
pub(crate) const SILLYTAVERN_PERSONA: &str = "sillytavern-persona";
/// The most personas read from one file.
const MAX_PERSONAS: usize = 256;

/// A character brought to shape.
pub(crate) struct Card {
    /// 1, 2 or 3.
    pub(crate) version: u8,
    /// The format's name in the saved character's provenance.
    pub(crate) format: String,
    /// The character's fields. `name` is there unless the file has none ([`Card::is_named`]).
    pub(crate) data: JsonMap,
    /// The file's fields beside the character, as they were.
    pub(crate) outer: JsonMap,
    /// Character fields the file doesn't have, by the names a player reads.
    pub(crate) missing: Vec<String>,
    /// What was taken out, and why.
    pub(crate) left_out: Vec<String>,
    /// Another app's own parts of its file, which only that app uses.
    pub(crate) app_parts: Vec<String>,
    /// Other names the character goes by.
    pub(crate) aliases: Vec<Json>,
    /// The address of the picture the file carries beside the character.
    pub(crate) avatar: Option<String>,
}

impl Card {
    /// Whether the file, or the player, gives the character a name.
    pub(crate) fn is_named(&self) -> bool {
        self.data.get("name").and_then(Json::as_str).is_some_and(|name| {
            let name = text::strip(name);
            !name.is_empty() && !name.contains('\0')
        })
    }

    /// The character's note, if it has one: a text its app repeats to the model beside the chat.
    /// Sylvia saves it only as the player leaves it in the preview.
    pub(crate) fn note(&self) -> Option<&str> {
        let note = &self.data.get("extensions")?["depth_prompt"]["prompt"];
        note.as_str().filter(|_| usable_text(note))
    }

    /// Add `note`, the character's note as the player left it, to the end of the description, where
    /// it is description like the rest. The file's own text of it is not kept beside the settings.
    pub(crate) fn describe(&mut self, note: &str) -> DomainResult<()> {
        if let Some(settings) = note_settings(&mut self.data) {
            settings.shift_remove("prompt");
        }
        let note = text::strip(note);
        if note.is_empty() {
            return Ok(());
        }
        let note = cleaned_text(note).unwrap_or_else(|| note.to_owned());
        let description = self.data.get("description").and_then(Json::as_str).unwrap_or_default();
        let whole =
            if text::strip(description).is_empty() { note } else { format!("{description}\n\n{note}") };
        let whole = Json::String(whole);
        if let Some(fault) = text_fault(&whole, LONG_TEXT) {
            return Err(refused(&format!(
                "The description and the character's note don't fit together ({fault}). Change the note, then save again."
            )));
        }
        self.data.insert("description".into(), whole);
        self.missing.retain(|name| name != "Description");
        Ok(())
    }
}

/// What the other app keeps about the character's note: its text, depth and role.
fn note_settings(data: &mut JsonMap) -> Option<&mut JsonMap> {
    data.get_mut("extensions")?.get_mut("depth_prompt")?.as_object_mut()
}

fn refused(message: &str) -> DomainError {
    DomainError::value(message)
}

/// What a player is told about a JSON file that is something else.
pub(crate) const NOT_A_CHARACTER: &str =
    "This file isn't a character card. Export the character from its app as a PNG or JSON character card.";
const LOREBOOK: &str =
    "This is a lorebook, not a character. Sylvia can't bring in a lorebook on its own yet.";
/// What a player is told about a character without a name.
pub(crate) const NO_NAME: &str = "This character has no name. Give it one in its app, then export it again.";
const NO_PERSONA: &str = "This file has no persona with a name. Name one in its app, then export it again.";

/// The characters in a file's JSON, at least one: several only when a file holds several personas.
/// A file's only one may have no name.
pub(crate) fn read_cards(mut value: Json) -> DomainResult<Vec<Card>> {
    if value.get("persona_descriptions").and_then(Json::as_object).is_some() {
        return read_persona_backup(&mut value);
    }
    Ok(vec![read_card(value)?])
}

fn read_card(value: Json) -> DomainResult<Card> {
    let Json::Object(mut value) = value else { return Err(refused(NOT_A_CHARACTER)) };
    match value.get("type").and_then(Json::as_str) {
        Some("marinara_character") => return read_native(value),
        Some("marinara_persona") => {
            return read_marinara_persona(value.shift_remove("data").unwrap_or_default());
        }
        Some("marinara_lorebook") => return Err(refused(LOREBOOK)),
        _ => {}
    }
    let version = match value.get("spec").and_then(Json::as_str) {
        Some("chara_card_v2") => 2,
        Some("chara_card_v3") => 3,
        Some(_) => {
            return Err(refused(
                "This character card is in a format Sylvia doesn't know. Export the character from its app as a V2 or V3 \
                 character card.",
            ))
        }
        // Some apps leave the format's name out.
        None if value.get("data").and_then(|data| data.get("name")).is_some_and(Json::is_string) => 2,
        None => return read_flat(value),
    };
    let Some(data) = value.get("data").and_then(Json::as_object).cloned() else {
        return Err(refused(
            "This character card has no character in it. Export the character again from its app.",
        ));
    };
    let outer = value
        .into_iter()
        .filter(|(key, _)| !matches!(key.as_str(), "spec" | "spec_version" | "data"))
        .collect();
    Ok(Card { outer, ..shaped(version, format!("character-card-v{version}"), data)? })
}

/// A V1 card: the character's fields at the top of the file. Other files have a name and a
/// description too, so one of the fields only a character has must be there.
fn read_flat(value: JsonMap) -> DomainResult<Card> {
    if value.contains_key("personaVersion") {
        return read_marinara_persona(value.into());
    }
    if ["personality", "scenario", "first_mes", "mes_example"].iter().any(|key| value.contains_key(*key)) {
        return shaped(1, "character-card-v1".into(), value);
    }
    Err(refused(if value.contains_key("entries") { LOREBOOK } else { NOT_A_CHARACTER }))
}

/// Marinara Engine's own file: a V2 character in a wrapper, with two more texts and its pictures.
fn read_native(mut value: JsonMap) -> DomainResult<Card> {
    let mut wrapper = match value.shift_remove("data") {
        Some(Json::Object(wrapper)) => wrapper,
        _ => return Err(refused(NOT_A_CHARACTER)),
    };
    let Some(Json::Object(data)) = wrapper.shift_remove("data") else { return Err(refused(NOT_A_CHARACTER)) };
    let avatar = picture_address(wrapper.shift_remove("avatar"));
    let app_parts = wrapper
        .into_iter()
        .filter(|(key, _)| !matches!(key.as_str(), "spec" | "spec_version"))
        .map(|(key, _)| key)
        .collect();
    Ok(Card { app_parts, avatar, ..shaped(2, MARINARA_CHARACTER.into(), data)? })
}

/// The address a Marinara Engine file gives for its picture.
fn picture_address(avatar: Option<Json>) -> Option<String> {
    match avatar {
        Some(Json::String(address)) if !address.is_empty() => Some(address),
        _ => None,
    }
}

/// A persona's fields brought to shape. An app writes a text the player left empty as an empty one,
/// so an empty text counts as absent; only a description is worth missing.
fn persona(format: &str, mut fields: Json) -> DomainResult<Card> {
    let Some(mut fields) = fields.as_object_mut().map(std::mem::take) else {
        return Err(refused(NO_PERSONA));
    };
    fields.retain(|_, value| !is_blank(value));
    let mut card = shaped(2, format.into(), fields)?;
    card.missing.retain(|name| name == "Description");
    Ok(card)
}

fn is_blank(value: &Json) -> bool {
    match value {
        Json::Null => true,
        Json::String(value) => text::strip(value).is_empty(),
        Json::Array(items) => items.is_empty(),
        _ => false,
    }
}

/// A persona from Marinara Engine, its own file's or a compatible one's. Its lists are texts that
/// hold JSON.
fn read_marinara_persona(mut fields: Json) -> DomainResult<Card> {
    let Some(mut fields) = fields.as_object_mut().map(std::mem::take) else {
        return Err(refused(NO_PERSONA));
    };
    let avatar = picture_address(fields.shift_remove("avatar"));
    let mut list = |key: &str| match fields.shift_remove(key) {
        Some(Json::String(items)) => serde_json::from_str(&items).unwrap_or(Json::Null),
        Some(items) => items,
        None => Json::Null,
    };
    let (tags, aliases) = (list("tags"), list("nameAliases"));
    let mut data = serde_json::json!({"tags": tags, "extensions": {}});
    for (from, to) in [
        ("name", "name"),
        ("description", "description"),
        ("personality", "personality"),
        ("scenario", "scenario"),
        ("mes_example", "mes_example"),
        ("creator", "creator"),
        ("creatorNotes", "creator_notes"),
        ("personaVersion", "character_version"),
    ] {
        if let Some(value) = fields.shift_remove(from) {
            data[to] = value;
        }
    }
    for key in ["backstory", "appearance"] {
        if let Some(value) = fields.shift_remove(key) {
            data["extensions"][key] = value;
        }
    }
    let app_parts = fields.into_iter().filter(|(_, value)| !is_blank(value)).map(|(key, _)| key).collect();
    let mut card = Card { app_parts, avatar, ..persona(MARINARA_PERSONA, data)? };
    if let Json::Array(aliases) = aliases {
        card.aliases = aliases;
        keep_texts(&mut card.aliases, "Other name", SHORT_TEXT, &mut card.left_out);
    }
    Ok(card)
}

/// SillyTavern's persona backup: names and descriptions by picture file name, without the pictures.
fn read_persona_backup(value: &mut Json) -> DomainResult<Vec<Card>> {
    let mut described = value["persona_descriptions"].take();
    let mut cards = Vec::new();
    let mut unnamed = 0;
    let names = value.get("personas").and_then(Json::as_object);
    for (file, name) in names.into_iter().flatten() {
        let mut fields = match described.get_mut(file).map(Json::take) {
            Some(fields) if fields.as_object().is_some() => fields,
            _ => serde_json::json!({}),
        };
        fields["name"] = name.clone();
        match persona(SILLYTAVERN_PERSONA, fields) {
            Ok(card) if card.is_named() => cards.push(card),
            _ => unnamed += 1,
        }
    }
    if cards.is_empty() {
        return Err(refused(NO_PERSONA));
    }
    let over = cards.len().saturating_sub(MAX_PERSONAS);
    cards.truncate(MAX_PERSONAS);
    for (count, why) in [(unnamed, "without a name"), (over, "over the 256 read from one file")] {
        if count > 0 {
            for card in &mut cards {
                card.left_out.push(format!("Other personas {why} ({count})"));
            }
        }
    }
    Ok(cards)
}

/// Why a value can't be used as a text of at most `longest` characters, if it can't.
pub(crate) fn text_fault(value: &Json, longest: usize) -> Option<String> {
    match value.as_str() {
        None => Some("not text".into()),
        Some(value) if value.contains('\0') => Some("holds characters that aren't text".into()),
        Some(value) if text::len(value) > longest => Some(format!("longer than {longest} characters")),
        Some(_) => None,
    }
}

/// Whether an optional text is there, can be used and isn't blank.
pub(crate) fn usable_text(value: &Json) -> bool {
    text_fault(value, LONG_TEXT).is_none()
        && value.as_str().is_some_and(|value| !text::strip(value).is_empty())
}

/// `key` taken out of `data` when it is there but can't be used: null silently, anything else named.
fn take_unless(data: &mut JsonMap, key: &str, name: &str, fault: Option<String>, left_out: &mut Vec<String>) {
    if let Some(fault) = fault {
        if data.shift_remove(key).is_some_and(|value| !value.is_null()) {
            left_out.push(format!("{name} ({fault})"));
        }
    }
}

/// The usable texts of a list; each one that isn't is named.
fn keep_texts(items: &mut Vec<Json>, name: &str, longest: usize, left_out: &mut Vec<String>) {
    let mut index = 0;
    items.retain(|item| {
        index += 1;
        let fault = text_fault(item, longest)
            .or_else(|| (index > MAX_LIST).then(|| format!("only the first {MAX_LIST} are kept")));
        if let Some(fault) = &fault {
            left_out.push(format!("{name} {index} ({fault})"));
        }
        fault.is_none()
    });
}

/// The character with only what can be used in it.
fn shaped(version: u8, format: String, data: JsonMap) -> DomainResult<Card> {
    let mut card = Card {
        version,
        format,
        data,
        outer: Default::default(),
        missing: Vec::new(),
        left_out: Vec::new(),
        app_parts: Vec::new(),
        aliases: Vec::new(),
        avatar: None,
    };
    let Card { data, missing, left_out, .. } = &mut card;
    let texts = if version == 1 { &TEXTS[..V1_TEXTS] } else { &TEXTS[..] };
    for (key, name, longest) in texts {
        if data.get(*key).is_none_or(Json::is_null) {
            missing.push((*name).to_owned());
        }
        let fault = data.get(*key).and_then(|value| text_fault(value, *longest));
        take_unless(data, key, name, fault, left_out);
    }
    for (key, name, longest, told) in LISTS {
        // A V1 card's extra fields are its own app's, whatever they are called.
        let known = version > 1 || matches!(key, "group_only_greetings" | "source");
        match data.get_mut(key) {
            _ if !known => {}
            None | Some(Json::Null) => {
                data.shift_remove(key);
                if told {
                    missing.push(format!("{name}s"));
                }
            }
            Some(Json::Array(items)) => keep_texts(items, name, longest, left_out),
            Some(_) => take_unless(data, key, &format!("{name}s"), Some("not a list".into()), left_out),
        }
    }

    if let Some(settings) = note_settings(data) {
        let fault = settings.get("prompt").and_then(|note| text_fault(note, LONG_TEXT));
        take_unless(settings, "prompt", "Character's note", fault, left_out);
    }
    let fault = data.get("nickname").and_then(|value| text_fault(value, SHORT_TEXT));
    take_unless(data, "nickname", "Nickname", fault, left_out);
    for (key, name) in [("creation_date", "Creation date"), ("modification_date", "Last change date")] {
        let fault = data.get(key).filter(|value| !value.is_number()).map(|_| "not a number".into());
        take_unless(data, key, name, fault, left_out);
    }
    let fault = data.get("creator_notes_multilingual").and_then(|notes| match notes.as_object() {
        Some(notes) => (notes.len() > 64
            || notes.iter().any(|(language, note)| {
                language.is_empty() || text::len(language) > 32 || text_fault(note, LONG_TEXT).is_some()
            }))
        .then(|| "not texts by language".to_owned()),
        None => Some("not texts by language".into()),
    });
    take_unless(data, "creator_notes_multilingual", "Creator's notes in other languages", fault, left_out);

    shape_book(&mut card);
    shape_assets(&mut card);

    let left_out = &mut card.left_out;
    if left_out.len() > MAX_NAMED {
        let more = left_out.len() - MAX_NAMED;
        left_out.truncate(MAX_NAMED);
        left_out.push(format!("{more} more like these"));
    }
    Ok(card)
}

/// The name a saved character gets: without outer spaces, and within a name's length limit.
pub(crate) fn saved_name(name: &str) -> String {
    let name = text::strip(name);
    if text::len(name) <= MAX_NAME {
        return name.to_owned();
    }
    let cut: String = name.chars().take(MAX_NAME).collect();
    text::strip(&cut).to_owned()
}

/// The embedded lorebook: a list of entries that each have a text. Apps write the entries as a list
/// or by number.
fn shape_book(card: &mut Card) {
    let Card { data, left_out, .. } = card;
    let entries = match data.get_mut("character_book") {
        None => return,
        Some(Json::Object(book)) => {
            for (key, longest) in [("name", SHORT_TEXT), ("description", LONG_TEXT)] {
                let fault = book.get(key).and_then(|value| text_fault(value, longest));
                take_unless(book, key, &format!("Lorebook {key}"), fault, left_out);
            }
            match book.shift_remove("entries") {
                Some(Json::Array(entries)) => Some(entries),
                Some(Json::Object(entries)) => Some(entries.into_iter().map(|(_, entry)| entry).collect()),
                _ => None,
            }
        }
        Some(_) => None,
    };
    let Some(entries) = entries else {
        let book = data.shift_remove("character_book");
        if book.is_some_and(|book| !book.is_null()) {
            left_out.push("Lorebook (it has no list of entries)".into());
        }
        return;
    };
    let entries: Vec<Json> = entries
        .into_iter()
        .enumerate()
        .filter_map(|(index, entry)| shape_entry(index, entry, left_out))
        .map(Json::Object)
        .collect();
    data["character_book"]["entries"] = Json::Array(entries);
}

/// What a player calls an entry: its title, or its place in the lorebook.
fn entry_label(index: usize, entry: &JsonMap) -> String {
    let title = ["name", "comment"]
        .iter()
        .filter_map(|key| entry.get(*key).and_then(Json::as_str))
        .map(text::strip)
        .find(|title| !title.is_empty() && !title.contains('\0'));
    match title {
        Some(title) => format!("Lorebook entry \"{}\"", title.chars().take(80).collect::<String>()),
        None => format!("Lorebook entry {}", index + 1),
    }
}

pub(crate) fn shape_entry(index: usize, entry: Json, left_out: &mut Vec<String>) -> Option<JsonMap> {
    let Json::Object(mut entry) = entry else {
        left_out.push(format!("Lorebook entry {} (not an entry)", index + 1));
        return None;
    };
    let label = entry_label(index, &entry);
    let content = entry.get("content").unwrap_or(&Json::Null);
    if let Some(fault) = text_fault(content, LONG_TEXT) {
        let fault = if content.is_null() { "it has no text".into() } else { fault };
        left_out.push(format!("{label} ({fault})"));
        return None;
    }
    for key in ["keys", "secondary_keys"] {
        match entry.get_mut(key) {
            Some(Json::Array(items)) => {
                keep_texts(items, &format!("{label}, keyword"), SHORT_TEXT, left_out);
            }
            // One line of keywords.
            Some(Json::String(line)) if key == "secondary_keys" && !line.contains('\0') => {}
            Some(Json::String(line)) => {
                let mut items: Vec<Json> = line
                    .split(',')
                    .map(text::strip)
                    .filter(|word| !word.is_empty())
                    .map(Json::from)
                    .collect();
                keep_texts(&mut items, &format!("{label}, keyword"), SHORT_TEXT, left_out);
                entry[key] = Json::Array(items);
            }
            Some(_) => {
                entry.shift_remove(key);
            }
            None => {}
        }
    }
    // The rest says how the other app used the entry. One of the wrong kind is dropped.
    type Fits = fn(&Json) -> bool;
    let fields: [(&str, Fits); 12] = [
        ("name", |value| text_fault(value, SHORT_TEXT).is_none()),
        ("comment", |value| text_fault(value, LONG_TEXT).is_none()),
        ("position", |value| text_fault(value, SHORT_TEXT).is_none()),
        ("id", |value| value.is_number() || text_fault(value, SHORT_TEXT).is_none()),
        ("insertion_order", Json::is_number),
        ("priority", Json::is_number),
        ("enabled", Json::is_boolean),
        ("case_sensitive", Json::is_boolean),
        ("constant", Json::is_boolean),
        ("selective", Json::is_boolean),
        ("use_regex", Json::is_boolean),
        ("extensions", |value| value.as_object().is_some()),
    ];
    for (key, fits) in fields {
        if entry.get(key).is_some_and(|value| !fits(value)) {
            entry.shift_remove(key);
        }
    }
    Some(entry)
}

/// The card's list of pictures and sounds, each with an address Sylvia can keep. None is opened.
fn shape_assets(card: &mut Card) {
    let Card { data, left_out, .. } = card;
    match data.get_mut("assets") {
        None => {}
        Some(Json::Array(assets)) => {
            let mut index = 0;
            assets.retain(|asset| {
                index += 1;
                let short =
                    |key: &str| asset.get(key).is_some_and(|value| text_fault(value, SHORT_TEXT).is_none());
                let address = asset.get("uri").and_then(Json::as_str);
                let fits = index < MAX_ASSETS
                    && ["type", "name", "ext"].iter().all(|key| short(key))
                    && address.is_some_and(|uri| asset_uri(uri).is_some());
                if !fits {
                    left_out.push(format!("Asset {index} (its address or details can't be used)"));
                }
                fits
            });
        }
        Some(_) => take_unless(data, "assets", "Assets", Some("not a list".into()), left_out),
    }
}

/// An inert reference for one card asset, or `None` for an address Sylvia doesn't keep: another
/// scheme, sign-in details, or a path that leaves its folder.
pub(crate) fn asset_uri(uri: &str) -> Option<String> {
    if uri.starts_with("data:") {
        // Never decode or expose inline asset bytes as a prompt. Original retains them.
        return Some(format!("card://inline/{}", sha256_hex(uri.as_bytes())));
    }
    if text::len(uri) > MAX_ASSET_URI || uri.contains('\0') || uri.chars().any(text::is_space) {
        return None;
    }
    if uri.starts_with("http://") || uri.starts_with("https://") {
        return http_asset_reference(uri).ok().map(|()| uri.to_owned());
    }
    if let Some(path) = uri.strip_prefix("embeded://") {
        // Relative, inside the card's own folder.
        let parent = path.split('/').any(|part| part == "..");
        if path.is_empty() || path.starts_with('/') || parent || path.contains('\\') || path.contains(':') {
            return None;
        }
        return Some(format!("card://embedded/{path}"));
    }
    uri.starts_with("ccdefault:").then(|| format!("card://default/{}", sha256_hex(uri.as_bytes())))
}
