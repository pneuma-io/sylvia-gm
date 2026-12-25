//! Bounded Character Card V1/V2/V3 JSON and PNG conversion into an unbound character profile, with
//! no prompt execution or asset fetching.
//!
//! - [`preview_character_card`]: the card read and mapped, with its checks in a fixed order and
//!   its conversion report.
//! - [`save_character_card_import`]: the original kept once under `character-card-imports`,
//!   then the profile saved.
//! - [`stage_card_preview`] and [`confirm_card_preview`]: the desktop's two steps, a captured
//!   pending preview under `character-card-previews` and its confirmation.

pub use crate::card_file::MAX_CARD_BYTES;
use crate::card_file::{read_card_file, size_text, CardFile};
use crate::card_picture::{picture_in_address, picture_in_file, Pictured};
use crate::card_shape::{
    asset_uri, read_cards, saved_name, usable_text, Card, MARINARA_CHARACTER, MARINARA_PERSONA, NO_NAME,
};
use crate::character_pictures::choose;
use crate::character_profiles::{
    is_saved_by, load_character_profile, parse_json_within, save_character_profile,
    validate_character_profile, PlayerLooks, IMPORTED_ART, LINKED_LOREBOOK, LOREBOOK_ENTRIES,
    MAX_PROFILE_BYTES, PORTRAIT_URI,
};
use crate::lorebook::{entries_with_text, is_lorebook, MAX_ENTRIES};
use crate::lorebook_library::{is_saved_from, preview_lorebook, save_lorebook, MAX_LOREBOOK_BYTES};
use crate::reusable_library_deletion::{is_link_or_reparse, validate_owned_files};
use crate::workspace_files::os_error;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{text, Json, JsonMap};
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::{DomainError, DomainResult};

pub const MAX_PENDING_PREVIEWS: usize = 64;
/// The summary an imported card gets: a placeholder, not a description of the character.
pub const IMPORTED_SUMMARY: &str = "Imported character source; explicit target adaptation required.";
/// What a player is told when a file held something that looks like a key.
pub(crate) const KEY_LEFT_OUT: &str =
    "This file holds something that looks like a key or password. Sylvia left it \
    out of its own copy. Your file still has it, so take it out before you share the file.";
/// One staging or confirmation at a time in this process.
static PREVIEW_LOCK: Mutex<()> = Mutex::new(());
/// Where an open review holds copies of its files, one folder for each review.
pub(crate) const HELD: &str = "import-reviews";
/// The kept files, by checksum.
pub(crate) const ORIGINALS: &str = "character-card-imports";
/// Held from keeping a file until its character or lorebook is saved, and while an unneeded one is removed.
pub(crate) static ORIGINALS_LOCK: Mutex<()> = Mutex::new(());

/// The lorebook entry fields a saved character has a place for.
const ENTRY_FIELDS: [&str; 14] = [
    "keys",
    "secondary_keys",
    "content",
    "enabled",
    "insertion_order",
    "case_sensitive",
    "name",
    "priority",
    "id",
    "comment",
    "selective",
    "constant",
    "position",
    "use_regex",
];

fn value_error(message: impl Into<String>) -> DomainError {
    DomainError::value(message)
}

fn foreign(value: Json, version: &str) -> Json {
    serde_json::json!({"status": "preserved_only", "format": version, "settings": value})
}

/// What went where, in words a player can read. The last three are there only when they say something.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize)]
pub struct Report {
    pub imported: Vec<String>,
    pub transformed: Vec<String>,
    pub preserved_only: Vec<String>,
    pub unsupported: Vec<String>,
    pub omitted: Vec<String>,
    /// The character's fields the file doesn't have.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub missing: Vec<String>,
    /// What can't be used or has no room, and why.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub left_out: Vec<String>,
    /// What the player should do about their own file.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

/// `CardPreview`: the converted profile, the source digest and the conversion report.
#[derive(Debug, Clone, PartialEq)]
pub struct CardPreview {
    pub profile: JsonMap,
    pub source_sha256: String,
    pub conversion: Report,
    /// The character's note in the file. No part of `profile`: the player reads it first.
    pub note: Option<String>,
    /// The bytes to keep when they aren't the file's own: a copy without its keys.
    kept: Option<Arc<Vec<u8>>>,
}

impl CardPreview {
    pub fn report(&self) -> Json {
        serde_json::to_value(&self.conversion).expect("lists of texts")
    }

    /// The bytes of `source` that may be saved; `source_sha256` is theirs.
    pub(crate) fn kept<'a>(&'a self, source: &'a [u8]) -> &'a [u8] {
        self.kept.as_ref().map_or(source, |kept| kept.as_slice())
    }
}

fn object(value: &mut Json) -> &mut JsonMap {
    value.as_object_mut().expect("an object")
}

/// `p.setdefault(key, {})` (or `[]`), as an object or list to fill.
fn setdefault<'a>(profile: &'a mut JsonMap, key: &str, empty: Json) -> &'a mut Json {
    profile.entry(key.to_owned()).or_insert(empty)
}

/// What the player decided about one character of a file before saving it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Decided<'a> {
    /// Which character, when the file holds several.
    pub item: Option<usize>,
    /// Another name, or the name of a character whose file has none.
    pub name: Option<&'a str>,
    /// The character's note as the player left it, empty when they took it out. `None` when no
    /// player has read it: it then stays with the other app's settings.
    pub note: Option<&'a str>,
    /// Whether the player left its picture out: it is saved with it, and shown without.
    pub without_picture: bool,
}

/// The file's one character converted to an unbound profile, validated, with its report. Nothing is
/// executed, fetched or stored.
pub fn preview_character_card(source: &[u8]) -> DomainResult<CardPreview> {
    preview_item(source, Decided::default())
}

/// The character the player decided about, as they left it.
pub(crate) fn preview_item(source: &[u8], decided: Decided<'_>) -> DomainResult<CardPreview> {
    let mut previews = previews_with(source, decided)?;
    match decided.item {
        Some(item) if item < previews.len() => Ok(previews.swap_remove(item)),
        None if previews.len() == 1 => Ok(previews.swap_remove(0)),
        None => Err(value_error(format!(
            "This file holds {} personas. Import it in Settings, under Packages, where you choose which one to \
             bring in.",
            previews.len()
        ))),
        Some(_) => Err(value_error("Select the exact pending card preview")),
    }
}

/// Every character in the file, each converted and validated.
pub fn preview_characters(source: &[u8]) -> DomainResult<Vec<CardPreview>> {
    previews_with(source, Decided::default())
}

/// Every character in the file, the one `decided` is about as the player left it.
fn previews_with(source: &[u8], decided: Decided<'_>) -> DomainResult<Vec<CardPreview>> {
    let CardFile { kept, container, value, dual, key_removed, mut picture } = read_card_file(source)?;
    let digest = sha256_hex(&kept);
    let byte_count = kept.len();
    let kept = match kept {
        Cow::Borrowed(_) => None,
        Cow::Owned(copy) => Some(Arc::new(copy)),
    };
    read_cards(value)?
        .into_iter()
        .enumerate()
        .map(|(index, mut card)| {
            if index == decided.item.unwrap_or(0) {
                if let Some(name) = decided.name {
                    card.data.insert("name".into(), name.into());
                }
                if let Some(note) = decided.note {
                    card.describe(note)?;
                }
            }
            if !card.is_named() {
                return Err(value_error(NO_NAME));
            }
            let picture = picture.take().or_else(|| card.avatar.as_deref().map(picture_in_address));
            let import_source = serde_json::json!({
                "sha256": digest, "format": card.format, "container": container, "byte_count": byte_count,
            });
            let (profile, mut conversion) = fitted(&card, &import_source, dual, picture.as_ref())?;
            if key_removed {
                conversion.omitted.clear();
                conversion.warnings.push(KEY_LEFT_OUT.into());
            }
            let note = card.note().map(str::to_owned);
            Ok(CardPreview { profile, source_sha256: digest.clone(), conversion, note, kept: kept.clone() })
        })
        .collect()
}

/// A saved character's fields and the report of what went where.
type Converted = (JsonMap, Report);

/// The card converted with as much as a saved character has room for.
fn fitted(
    card: &Card,
    import_source: &Json,
    dual: bool,
    picture: Option<&Pictured>,
) -> DomainResult<Converted> {
    // Everything, then without the other app's settings, then with them but not the lorebook, then
    // without both: the first that a saved character has room for.
    for (settings, lore) in [(true, true), (false, true), (true, false), (false, false)] {
        let keeps = Keeps { settings, lore };
        let (profile, report) = convert(card, &keeps, import_source, dual, picture);
        match validate_character_profile(&canonical_json_bytes(&Json::Object(profile.clone()))) {
            Ok(_) => return Ok((profile, report)),
            Err(error) if !settings && !lore => {
                let size = canonical_json_bytes(&Json::Object(profile)).len();
                if size <= MAX_PROFILE_BYTES {
                    return Err(error);
                }
                return Err(value_error(format!(
                    "This character's own text is {}, and Sylvia saves up to {}. Shorten its greetings or example \
                     dialogue in its app, then export it again.",
                    size_text(size),
                    size_text(MAX_PROFILE_BYTES)
                )));
            }
            Err(_) => {}
        }
    }
    unreachable!("the last try returns")
}

/// Which of the card's larger parts the saved character holds. The kept original has them all.
struct Keeps {
    settings: bool,
    lore: bool,
}

/// The card's fields in a saved character's places, and the report of what went where.
fn convert(
    card: &Card,
    keeps: &Keeps,
    import_source: &Json,
    dual: bool,
    picture: Option<&Pictured>,
) -> Converted {
    let Card { version, data, .. } = card;
    let label = &card.format;
    let mut report =
        Report { missing: card.missing.clone(), left_out: card.left_out.clone(), ..Report::default() };
    let name = data["name"].as_str().expect("a card has a name");
    let saved = saved_name(name);
    let mut p = serde_json::json!({
        "format_id": "sylvia-gm-character-profile",
        "format_version": 2,
        "name": saved,
        "summary": IMPORTED_SUMMARY,
        "biography": {},
        "portrayal": {},
        "greetings": {},
        "dialogue_examples": [],
        "import_source": import_source,
    });
    let p_map = object(&mut p);
    report.imported.push("name".into());
    if text::strip(name) != saved {
        report.transformed.push("name: shortened to fit; the kept original has all of it".into());
    } else if name != saved {
        report.transformed.push("name: removed outer whitespace; original retained".into());
    }
    let mut consumed = vec!["name"];
    for (key, section, field) in [
        ("description", "biography", "description"),
        ("personality", "biography", "personality"),
        ("scenario", "portrayal", "scenario"),
        ("first_mes", "greetings", "default"),
    ] {
        let Some(item) = data.get(key) else { continue };
        object(&mut p_map[section]).insert(field.into(), item.clone());
        consumed.push(key);
        report.imported.push(key.into());
    }
    if let Some(item) = data.get("mes_example") {
        p_map["dialogue_examples"] = serde_json::json!([{"id": "card-dialogue", "text": item}]);
        consumed.push("mes_example");
        report.imported.push("mes_example".into());
    }
    if *version > 1 {
        let mut metadata = JsonMap::new();
        for (key, field) in [
            ("creator", "creator"),
            ("creator_notes", "creator_notes"),
            ("tags", "tags"),
            ("character_version", "revision"),
        ] {
            let Some(item) = data.get(key) else { continue };
            metadata.insert(field.into(), item.clone());
            consumed.push(key);
            report.imported.push(key.into());
        }
        p_map.insert("metadata".into(), Json::Object(metadata));
        if let Some(item) = data.get("alternate_greetings") {
            object(&mut p_map["greetings"]).insert("alternatives".into(), item.clone());
            consumed.push("alternate_greetings");
            report.imported.push("alternate_greetings".into());
        }
    }
    // Marinara Engine keeps these two beside the card's own texts.
    for (key, field) in [("backstory", "history"), ("appearance", "appearance")] {
        let Some(item) = data.get("extensions").and_then(|extensions| extensions.get(key)) else { continue };
        if (label == MARINARA_CHARACTER || label == MARINARA_PERSONA) && usable_text(item) {
            object(&mut p_map["biography"]).insert(field.into(), item.clone());
            report.imported.push(key.into());
        }
    }
    for key in [
        "nickname",
        "source",
        "creator_notes_multilingual",
        "creation_date",
        "modification_date",
        "group_only_greetings",
    ] {
        let Some(item) = data.get(key) else { continue };
        match key {
            "nickname" => {
                p_map.insert("identity".into(), serde_json::json!({"aliases": [item]}));
            }
            "group_only_greetings" => {
                object(&mut p_map["greetings"]).insert("group_only".into(), item.clone());
            }
            _ => {
                let metadata = object(setdefault(p_map, "metadata", Json::Object(JsonMap::new())));
                metadata.insert(if key == "source" { "sources" } else { key }.into(), item.clone());
                if key == "creator_notes_multilingual" {
                    let languages: Vec<Json> = item
                        .as_object()
                        .expect("notes by language")
                        .keys()
                        .map(|key| key.as_str().into())
                        .collect();
                    metadata.insert("languages".into(), Json::Array(languages));
                }
            }
        }
        consumed.push(key);
        report.imported.push(key.into());
    }
    let linked = data.get("extensions").and_then(|extensions| extensions["world"].as_str()).map(text::strip);
    if let Some(name) = linked.filter(|name| !name.is_empty() && !name.contains('\0')) {
        p_map["import_source"][LINKED_LOREBOOK] = saved_name(name).into();
    }
    if !card.aliases.is_empty() {
        p_map.insert("identity".into(), serde_json::json!({"aliases": card.aliases}));
        report.imported.push("other names".into());
    }
    if let Some(Json::Object(book)) = data.get("character_book") {
        consumed.push("character_book");
        if keeps.lore {
            p_map.insert("lore".into(), Json::Object(lore(book, label, keeps)));
            report.imported.push("character_book: text, keys, source IDs, order and enabled flags".into());
            report.preserved_only.push(
                "lore activation, regex, insertion and extension settings: no scanning or prompt injection"
                    .into(),
            );
        } else {
            let count = book["entries"].as_array().map_or(0, Vec::len);
            if count > MAX_ENTRIES || canonical_json_bytes(&book["entries"]).len() > MAX_LOREBOOK_BYTES {
                report.left_out.push(format!(
                    "Lorebook ({count} entries, more than a campaign can use; split it into smaller lorebooks in \
                     its app, then export and import those)"
                ));
            } else {
                p_map["import_source"][LOREBOOK_ENTRIES] = entries_with_text(&book["entries"]).into();
                report.left_out.push(format!(
                    "Lorebook ({count} entries, too large to save with the character; the kept original has it)"
                ));
            }
        }
    }
    if let Some(Json::Array(assets)) = data.get("assets") {
        let mapped = assets
            .iter()
            .enumerate()
            .map(|(index, asset)| {
                serde_json::json!({
                    "id": format!("card-asset-{index}"),
                    "kind": asset["type"],
                    "name": asset["name"],
                    "format": asset["ext"],
                    "uri": asset["uri"].as_str().and_then(asset_uri),
                    "status": "reference_only",
                })
            })
            .collect();
        p_map.insert("assets".into(), Json::Array(mapped));
        report
            .transformed
            .push("assets: inert references; embedded/data URIs identify retained original content".into());
        // Retain full descriptors (including unknown asset metadata) as preserved-only.
    }
    if let Some(Err(fault)) = picture {
        report.left_out.push(format!("Portrait ({fault})"));
    } else if picture.is_some() {
        setdefault(p_map, "assets", Json::Array(Vec::new())).as_array_mut().expect("a list").push(
            serde_json::json!({
                "id": "card-portrait",
                "uri": PORTRAIT_URI,
                "kind": "icon",
                "status": "reference_only",
            }),
        );
        if import_source["container"] == "png" {
            report.preserved_only.push(
                "PNG portrait and auxiliary chunks retained in original; no image decode or asset loading"
                    .into(),
            );
        } else {
            report.imported.push("portrait".into());
        }
    }
    let settings = other_settings(card, &consumed, &mut report);
    if !settings.is_empty() {
        if keeps.settings {
            p_map.insert("foreign_configuration".into(), foreign(Json::Object(settings), label));
        } else {
            report.left_out.push("Settings of the other app (too large to save with the character; the kept original has them)".into());
        }
    }
    report.unsupported.push(
        "foreign prompt precedence, macros, scripts, automatic lore activation, external asset loading"
            .into(),
    );
    if dual {
        report
            .transformed
            .push("PNG has chara and ccv3: V3 selected per spec; V2 retained in original".into());
    }
    report.omitted.push("No source bytes discarded; unsupported behavior is not activated.".into());
    let Json::Object(mut profile) = p else { unreachable!("built as an object") };
    // An area the card has nothing for isn't there, rather than empty.
    profile.retain(|_, area| match area {
        Json::Object(area) => !area.is_empty(),
        _ => true,
    });
    if !data.contains_key("mes_example") {
        profile.shift_remove("dialogue_examples");
    }
    (profile, report)
}

/// The embedded lorebook's entries, each with an id of its own and its source's.
fn lore(book: &JsonMap, label: &str, keeps: &Keeps) -> JsonMap {
    let mut lore = JsonMap::new();
    lore.insert("entries".into(), Json::Array(Vec::new()));
    for key in ["name", "description"] {
        if let Some(item) = book.get(key) {
            lore.insert(key.into(), item.clone());
        }
    }
    for (index, entry) in book["entries"].as_array().into_iter().flatten().enumerate() {
        let fields = entry.as_object().expect("an entry is an object");
        let mut mapped = JsonMap::new();
        mapped.insert("id".into(), format!("card-lore-{index}").into());
        for key in ENTRY_FIELDS {
            if let Some(item) = fields.get(key) {
                mapped.insert(if key == "id" { "source_id" } else { key }.into(), item.clone());
            }
        }
        let extra: JsonMap = fields
            .iter()
            .filter(|(key, _)| !ENTRY_FIELDS.contains(&key.as_str()))
            .map(|(key, item)| (key.clone(), item.clone()))
            .collect();
        if keeps.settings && !extra.is_empty() {
            mapped.insert("foreign_configuration".into(), foreign(Json::Object(extra), label));
        }
        lore["entries"].as_array_mut().expect("a list").push(Json::Object(mapped));
    }
    let settings: JsonMap = book
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "name" | "description" | "entries"))
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect();
    if keeps.settings && !settings.is_empty() {
        lore.insert("foreign_configuration".into(), foreign(Json::Object(settings), label));
    }
    lore
}

/// The card's fields Sylvia has no place for, and the file's own beside the card, each named in the
/// report.
fn other_settings(card: &Card, consumed: &[&str], report: &mut Report) -> JsonMap {
    let Card { version, data, outer, .. } = card;
    let mut settings: JsonMap = data
        .iter()
        .filter(|(key, _)| !consumed.contains(&key.as_str()))
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect();
    let prefix = if *version > 1 && !outer.is_empty() { "data." } else { "" };
    let mut names: Vec<String> = settings.keys().map(|key| format!("{prefix}{key}")).collect();
    names.sort();
    if !outer.is_empty() {
        // A card may itself contain any of these names. Never overwrite source fields.
        let mut outer_key = "outer_extensions".to_owned();
        if settings.contains_key(&outer_key) {
            outer_key = "outer_extensions_root".to_owned();
            let mut suffix = 0;
            while settings.contains_key(&outer_key) {
                suffix += 1;
                outer_key = format!("outer_extensions_root_{suffix}");
            }
            report.transformed.push(format!(
                    "Root fields grouped under foreign_configuration.settings.{outer_key}; colliding data fields retained unchanged"
                ));
        }
        let mut keys: Vec<&String> = outer.keys().collect();
        keys.sort();
        names.extend(
            keys.into_iter().map(|key| format!("root.{key}: foreign_configuration.settings.{outer_key}")),
        );
        settings.insert(outer_key, Json::Object(outer.clone()));
    }
    names.extend(card.app_parts.iter().map(|part| format!("Marinara Engine's {part}")));
    for name in names {
        report.preserved_only.push(name);
    }
    settings
}

pub(crate) fn lexists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

pub(crate) fn is_hex64(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// One retained original's folder, refused when linked or holding anything but its two files.
fn original_path(storage_root: &Path, digest: &str) -> DomainResult<PathBuf> {
    if !is_hex64(digest) {
        return Err(value_error("Invalid import source identity"));
    }
    let root = storage_root.join(ORIGINALS);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(value_error("Unsafe imported-source library"));
    }
    let target = root.join(digest);
    if lexists(&target) {
        if is_link_or_reparse(&target)? || !target.is_dir() {
            return Err(value_error("Unsafe imported-source entry"));
        }
        validate_owned_files(&target, &["source.bin", "record.json"])?;
    }
    Ok(target)
}

/// The retained original's record.
fn source_record(digest: &str, byte_count: usize) -> Json {
    serde_json::json!({
        "format_id": "sylvia-gm-character-card-source",
        "format_version": 1,
        "sha256": digest,
        "byte_count": byte_count,
    })
}

/// `handle.read(MAX_CARD_BYTES + 1)` of an opened file.
pub(crate) fn read_capped(path: &Path) -> DomainResult<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_CARD_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|error| os_error(&error, path))?;
    Ok(data)
}

/// The retained original, checked against its record and digest.
pub fn load_import_original(storage_root: &Path, digest: &str) -> DomainResult<Vec<u8>> {
    let target = original_path(storage_root, digest)?;
    let record_path = target.join("record.json");
    let record = parse_json_within(
        &std::fs::read(&record_path).map_err(|error| os_error(&error, &record_path))?,
        MAX_PROFILE_BYTES,
    )?;
    let source = read_capped(&target.join("source.bin"))?;
    if !same_value(&record, &source_record(digest, source.len()))
        || source.len() > MAX_CARD_BYTES
        || sha256_hex(&source) != digest
    {
        return Err(value_error("Imported original identity/checksum is invalid"));
    }
    Ok(source)
}

/// The picture `art_id` names, as a `data:` address: read from the kept original, or from the file
/// being previewed. `None` when there is none that can be shown.
pub fn imported_portrait(storage_root: &Path, art_id: &str) -> Option<String> {
    let digest = art_id.strip_prefix(IMPORTED_ART).filter(|digest| is_hex64(digest))?;
    let source = load_import_original(storage_root, digest)
        .or_else(|_| read_pending_preview(&preview_root(storage_root)?.join(digest), digest))
        .ok()
        .or_else(|| held_file(storage_root, digest))?;
    Some(picture_in_file(&source)?.ok()?.data_url())
}

/// The held file with this checksum, for a picture the player is looking at in an open review.
fn held_file(storage_root: &Path, digest: &str) -> Option<Vec<u8>> {
    let held = storage_root.join(HELD);
    let source = std::fs::read_dir(held)
        .ok()?
        .flatten()
        .find_map(|review| read_capped(&review.path().join(digest)).ok())?;
    (sha256_hex(&source) == digest).then_some(source)
}

/// A new file written and fsynced.
pub(crate) fn write_synced(path: &Path, data: &[u8], exclusive: bool) -> DomainResult<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if exclusive {
        options.create_new(true);
    } else {
        options.create(true).truncate(true);
    }
    let written = options.open(path).and_then(|mut file| {
        file.write_all(data)?;
        file.flush()?;
        file.sync_all()
    });
    written.map_err(|error| os_error(&error, path))
}

/// The saved profile's catalog payload, with the import source's SHA-256 and the conversion
/// preview.
fn imported_payload(
    saved: &crate::character_profiles::CharacterProfile,
    digest: &str,
    preview: &CardPreview,
) -> JsonMap {
    let mut payload = match saved.catalog_payload() {
        Json::Object(map) => map,
        _ => JsonMap::new(),
    };
    payload.insert("import_source_sha256".into(), digest.into());
    payload.insert("conversion_preview".into(), preview.report());
    payload
}

/// The original kept once, then its character saved: the one at `item`, or the file's only one. A
/// character's note no player has read stays with the other app's settings.
pub fn save_character_card_import(
    storage_root: &Path,
    operation_id: &str,
    source: &[u8],
    item: Option<usize>,
) -> DomainResult<JsonMap> {
    save_decided(storage_root, operation_id, source, Decided { item, ..Decided::default() })
}

/// [`save_character_card_import`], as the player decided.
pub(crate) fn save_decided(
    storage_root: &Path,
    operation_id: &str,
    source: &[u8],
    decided: Decided<'_>,
) -> DomainResult<JsonMap> {
    let preview = preview_item(source, decided)?;
    let _kept = keep_original(storage_root, &preview.source_sha256, preview.kept(source))?;
    let saved = save_character_profile(
        storage_root,
        operation_id,
        &canonical_json_bytes(&Json::Object(preview.profile.clone())),
    )?;
    // Bringing a character in again with its picture puts back one taken off before.
    if saved.looks().portrait.is_some() {
        choose(storage_root, &saved.artifact_id, !decided.without_picture)?;
    }
    Ok(imported_payload(&saved, &preview.source_sha256, &preview))
}

/// The file's bytes kept once, under their checksum. No kept file is removed while the answer is held:
/// hold it until what came from the file is saved.
#[must_use = "the kept file may be removed before anything is saved from it"]
fn keep_original(storage_root: &Path, digest: &str, source: &[u8]) -> DomainResult<MutexGuard<'static, ()>> {
    let guard = ORIGINALS_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let target = original_path(storage_root, digest)?;
    if target.exists() {
        if load_import_original(storage_root, digest)? != source {
            return Err(value_error("Original-source conflict"));
        }
    } else {
        let parent = target.parent().expect("a library folder");
        std::fs::create_dir_all(parent).map_err(|error| os_error(&error, parent))?;
        let temporary = crate::plan_bundle::TemporaryDirectory::new(storage_root, ".card-import-")?;
        let staged = temporary.path.join(digest);
        std::fs::create_dir(&staged).map_err(|error| os_error(&error, &staged))?;
        let record = canonical_json_bytes(&source_record(digest, source.len()));
        for (name, data) in [("source.bin", source), ("record.json", record.as_slice())] {
            write_synced(&staged.join(name), data, false)?;
        }
        match std::fs::rename(&staged, &target) {
            Ok(()) => {}
            // `except FileExistsError`: another save of the same original won the race.
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if load_import_original(storage_root, digest)? != source {
                    return Err(value_error("Original-source conflict"));
                }
            }
            Err(error) => return Err(os_error(&error, &staged)),
        }
    }
    Ok(guard)
}

pub(crate) fn preview_root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join("character-card-previews");
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(value_error("Unsafe preview storage"));
    }
    Ok(root)
}

pub(crate) fn read_pending_preview(target: &Path, digest: &str) -> DomainResult<Vec<u8>> {
    if is_link_or_reparse(target)? || !target.is_file() {
        return Err(value_error("Unsafe preview entry"));
    }
    let source = read_capped(target)?;
    if source.len() > MAX_CARD_BYTES || sha256_hex(&source) != digest {
        return Err(value_error("Pending preview changed; preview the source again"));
    }
    Ok(source)
}

/// The operation that saves a file's character: each of several has its own.
pub(crate) fn confirmation(digest: &str, item: Option<usize>) -> String {
    match item {
        Some(item) => format!("desktop-card:{digest}:{item}"),
        None => format!("desktop-card:{digest}"),
    }
}

/// A prior desktop confirmation verified without creating a profile on a retry.
fn confirmed_card_result(storage_root: &Path, digest: &str, decided: Decided<'_>) -> DomainResult<JsonMap> {
    let original = load_import_original(storage_root, digest)?;
    let preview = preview_item(&original, decided)?;
    let profile_digest = sha256_hex(canonical_json_bytes(&Json::Object(preview.profile.clone())));
    let operation_hash = &sha256_hex(confirmation(digest, decided.item).as_bytes())[..24];
    let profile_id = format!("character-profile-{operation_hash}-{}", &profile_digest[..16]);
    let saved = load_character_profile(storage_root, &profile_id, Some(&profile_digest))?;
    Ok(imported_payload(&saved, digest, &preview))
}

/// Only a verified temporary duplicate is removed, after durable confirmation of a character in it.
fn retire_pending_preview(storage_root: &Path, digest: &str, source: &[u8]) -> DomainResult<()> {
    if load_import_original(storage_root, digest)? != source {
        return Err(value_error("Original-source conflict"));
    }
    if read_card_file(source).is_ok_and(|file| is_lorebook(&file.value)) {
        if !is_saved_from(storage_root, digest, "")? {
            return Err(value_error("Pending preview is not confirmed"));
        }
        return remove_pending_preview(storage_root, digest, source);
    }
    let count = preview_characters(source)?.len();
    let mut items = (0..count).map(|item| (count > 1).then_some(item));
    let confirmed = items.try_fold(false, |found, item| {
        Ok::<_, DomainError>(found || is_saved_by(storage_root, &confirmation(digest, item))?)
    })?;
    if !confirmed {
        return Err(value_error("Pending preview is not confirmed"));
    }
    remove_pending_preview(storage_root, digest, source)
}

fn remove_pending_preview(storage_root: &Path, digest: &str, source: &[u8]) -> DomainResult<()> {
    let target = preview_root(storage_root)?.join(digest);
    if read_pending_preview(&target, digest)? != source {
        return Err(value_error("Pending preview changed; preview the source again"));
    }
    std::fs::remove_file(&target).map_err(|error| os_error(&error, &target))
}

/// Whether a retirement failure is skipped: a file system, value or refusal error.
fn retirement_skipped(error: &DomainError) -> bool {
    error.is_value_error()
        || matches!(
            error.python_class(),
            "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "ValueError"
                | "JSONDecodeError"
                | "UnicodeError"
                | "UnicodeDecodeError"
                | "UnicodeEncodeError"
                | "ContentShapeError"
                | "CommandRejected"
                | "MechanicsRejected"
                | "RulesetPreconditionRejected"
                | "PortableRecoveryFailure"
                | "_BackupFailure"
                | "_ExportFailure"
        )
}

/// Old completed staging slots released; pending, unknown and unsafe entries kept.
fn retire_completed_previews(storage_root: &Path, root: &Path) -> DomainResult<()> {
    for entry in std::fs::read_dir(root).map_err(|error| os_error(&error, root))? {
        let target = entry.map_err(|error| os_error(&error, root))?.path();
        let name = target.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        if !is_hex64(&name) {
            continue;
        }
        let retired = (|| -> DomainResult<()> {
            if !original_path(storage_root, &name)?.exists() {
                return Ok(());
            }
            let source = read_pending_preview(&target, &name)?;
            retire_pending_preview(storage_root, &name, &source)
        })();
        match retired {
            Err(error) if !retirement_skipped(&error) => return Err(error),
            // Failed saves, tampered content and paths we do not own still consume a slot.
            _ => {}
        }
    }
    Ok(())
}

/// One desktop-selected local file captured as a pending preview, never trusted as executable
/// content.
pub fn stage_card_preview(storage_root: &Path, source_path: &Path) -> DomainResult<JsonMap> {
    let suffix = source_path.extension().map(|suffix| suffix.to_string_lossy().to_lowercase());
    let allowed = matches!(suffix.as_deref(), Some("json" | "png"));
    if !allowed || is_link_or_reparse(source_path)? || !source_path.is_file() {
        return Err(value_error("Select a regular local .json or .png character-card file"));
    }
    let source = read_capped(source_path)?;
    if suffix.as_deref() == Some("json") {
        let file_name = source_path.file_stem().map(|name| name.to_string_lossy().into_owned());
        if let Some(lorebook) = preview_lorebook(&source, &file_name.unwrap_or_default())? {
            hold_preview(storage_root, &lorebook.source_sha256, &lorebook.kept)?;
            return Ok(lorebook.reply());
        }
    }
    let previews = preview_characters(&source)?;
    let preview = &previews[0];
    hold_preview(storage_root, &preview.source_sha256, preview.kept(&source))?;
    let mut reply = preview_reply(preview);
    if previews.len() > 1 {
        reply["items"] = previews.iter().map(preview_reply).collect();
    }
    Ok(reply.as_object_mut().map(std::mem::take).expect("built as an object"))
}

/// The file's bytes held until the player confirms or chooses another file.
fn hold_preview(storage_root: &Path, digest: &str, source: &[u8]) -> DomainResult<()> {
    {
        let _lock = PREVIEW_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let root = preview_root(storage_root)?;
        std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
        retire_completed_previews(storage_root, &root)?;
        let target = root.join(digest);
        if lexists(&target) {
            if read_pending_preview(&target, digest)? != source {
                return Err(value_error("Preview identity conflict"));
            }
        } else {
            let count = std::fs::read_dir(&root).map_err(|error| os_error(&error, &root))?.count();
            if count >= MAX_PENDING_PREVIEWS {
                return Err(value_error(
                    "Preview capacity reached; confirm an existing pending preview before adding another",
                ));
            }
            write_synced(&target, source, true)?;
        }
    }
    Ok(())
}

/// The previewed lorebook saved under `name`, or a prior confirmation answered again.
pub fn confirm_lorebook_preview(storage_root: &Path, digest: &str, name: &str) -> DomainResult<Json> {
    if !is_hex64(digest) {
        return Err(value_error("Select the exact pending card preview"));
    }
    let _lock = PREVIEW_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let target = preview_root(storage_root)?.join(digest);
    let pending = lexists(&target);
    let source = if pending {
        read_pending_preview(&target, digest)?
    } else {
        load_import_original(storage_root, digest)
            .map_err(|_| value_error("Pending preview unavailable; select and preview the source again"))?
    };
    let reply = save_named_lorebook(storage_root, digest, &source, name)?;
    if pending {
        retire_pending_preview(storage_root, digest, &source)?;
    }
    Ok(reply)
}

/// The lorebook in `source` saved under `name`, or under its own when that is empty.
pub(crate) fn save_named_lorebook(
    storage_root: &Path,
    digest: &str,
    source: &[u8],
    name: &str,
) -> DomainResult<Json> {
    let Some(mut preview) = preview_lorebook(source, name)? else {
        return Err(value_error("This file isn't a lorebook"));
    };
    let named = text::strip(name);
    if !named.is_empty() {
        preview.read.lorebook.name = saved_name(named);
    }
    if preview.read.lorebook.name.is_empty() {
        return Err(value_error("Give the lorebook a name, then save it."));
    }
    let _kept = keep_original(storage_root, digest, source)?;
    let saved = save_lorebook(storage_root, digest, &preview.read.lorebook)?;
    Ok(serde_json::json!({"status": "imported", "lorebook": saved.catalog_payload()}))
}

/// What the page shows of one character before it is saved.
pub(crate) fn preview_reply(preview: &CardPreview) -> Json {
    let description =
        preview.profile.get("biography").and_then(|biography| biography["description"].as_str());
    let mut reply = serde_json::json!({
        "status": "preview",
        "source_sha256": preview.source_sha256,
        "name": preview.profile["name"],
        "summary": description.unwrap_or_default().chars().take(320).collect::<String>(),
        "conversion_preview": preview.report(),
        "campaign_ready": false,
        "adaptation_required": true,
    });
    if let Some(note) = &preview.note {
        reply["character_note"] = note.as_str().into();
    }
    PlayerLooks::of(|key| preview.profile.get(key)).add_to(&mut reply);
    reply
}

/// The exact pending preview imported and its slot retired, or a prior confirmation answered again.
/// `item` is the character the player chose when the file holds several. Once one is saved the file
/// is kept, and the others are saved from that. `note` is the character's note as the player left it
/// in the preview, empty when they took it out.
pub fn confirm_card_preview(
    storage_root: &Path,
    digest: &str,
    item: Option<usize>,
    note: Option<&str>,
) -> DomainResult<JsonMap> {
    let decided = Decided { item, note, ..Decided::default() };
    if !is_hex64(digest) {
        return Err(value_error("Select the exact pending card preview"));
    }
    let result = {
        let _lock = PREVIEW_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let target = preview_root(storage_root)?.join(digest);
        if lexists(&target) {
            let source = read_pending_preview(&target, digest)?;
            let result = save_decided(storage_root, &confirmation(digest, decided.item), &source, decided)?;
            retire_pending_preview(storage_root, digest, &source)?;
            result
        } else {
            let confirmed = confirmed_card_result(storage_root, digest, decided).or_else(|error| {
                let kept = decided.item.and_then(|_| load_import_original(storage_root, digest).ok());
                match kept {
                    Some(kept) => {
                        save_decided(storage_root, &confirmation(digest, decided.item), &kept, decided)
                    }
                    None => Err(error),
                }
            });
            match confirmed {
                Ok(result) => result,
                Err(error)
                    if matches!(
                        error.python_class(),
                        "FileNotFoundError"
                            | "CommandRejected"
                            | "MechanicsRejected"
                            | "RulesetPreconditionRejected"
                            | "PortableRecoveryFailure"
                            | "_BackupFailure"
                            | "_ExportFailure"
                    ) =>
                {
                    return Err(value_error(
                        "Pending preview unavailable; select and preview the source again",
                    ));
                }
                Err(error) => return Err(error),
            }
        }
    };
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "imported".into());
    reply.insert("profile".into(), Json::Object(result));
    Ok(reply)
}
