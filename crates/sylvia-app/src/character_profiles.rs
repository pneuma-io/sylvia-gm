//! Validate and retain immutable, setting-independent character sources.
//!
//! Reading refuses duplicate members and NaN or Infinity through `json::loads_hooked`, then
//! walks depth and finiteness in a fixed order. Nesting of 128 levels or more is refused by the
//! declared limit with the walk's own depth correction; an integer beyond 64 bits or a lone
//! surrogate with the malformed-JSON one (`docs/rust-port/differences.md`).

use crate::card_shape::{MARINARA_PERSONA, SILLYTAVERN_PERSONA};
use crate::lorebook::entries_with_text;
use crate::reusable_library_deletion::{
    is_link_or_reparse, lexists, validate_owned_files, validated_library_entry,
};
use crate::workspace_files::os_error;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use sylvia_base::hash::sha256_hex;
use sylvia_base::json::{loads_hooked, HookFailure, HookPolicy};
use sylvia_base::text;
use sylvia_base::weburl::{http_asset_reference, AssetRefusal};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::content::{validate_content_shape, ContentShapeError};
use sylvia_domain::error::{DomainError, DomainResult, RulesetDiagnostic};
use sylvia_domain::package_library::canonical_json_bytes;

pub const MAX_PROFILE_BYTES: usize = 256 * 1024;
/// The most characters the library saves. Reading it has no limit: whatever is there is listed.
pub const MAX_SAVED_CHARACTERS: usize = 2_000;
pub(crate) const LIBRARY: &str = "character-profiles";
pub(crate) const FILES: [&str; 2] = ["profile.json", "record.json"];
const RECORD_FORMAT_ID: &str = "sylvia-gm-character-profile-record";
/// One save or deletion at a time in the owner process.
pub(crate) static LOCK: Mutex<()> = Mutex::new(());

fn lower_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// Whether `text` is `prefix`, 24 lowercase hex digits, `-` and 16 more.
pub(crate) fn is_library_id(prefix: &str, text: &str) -> bool {
    text.strip_prefix(prefix)
        .and_then(|rest| rest.split_once('-'))
        .is_some_and(|(operation, digest)| lower_hex(operation, 24) && lower_hex(digest, 16))
}

/// Whether `text` is a saved character's id.
pub fn is_profile_id(text: &str) -> bool {
    is_library_id("character-profile-", text)
}

fn is_sha256(text: &str) -> bool {
    lower_hex(text, 64)
}

/// Builder's procedural corrections through the shared diagnostic channel.
fn profile_error(code: &str, message: &str, path: &str) -> DomainError {
    ContentShapeError::new(vec![RulesetDiagnostic {
        code: code.into(),
        phase: "content".into(),
        message: message.into(),
        file: Some("character-profile.json".into()),
        path: Some(path.into()),
        ..Default::default()
    }])
    .into()
}

/// Why JSON from a file isn't read. Each reader says it in its own words.
pub(crate) enum JsonRefusal {
    /// Empty, or over the reader's limit.
    Size,
    At {
        line: usize,
        column: usize,
    },
    TooDeep,
    NotFinite,
    /// Not UTF-8, a member named twice, or a number JSON doesn't have.
    Malformed,
}

impl From<JsonRefusal> for DomainError {
    fn from(refusal: JsonRefusal) -> Self {
        let (code, message) = match refusal {
            JsonRefusal::Size => (
                "profile_bytes_invalid",
                "Supply a nonempty profile of at most 256 KiB; do not truncate.".to_owned(),
            ),
            JsonRefusal::At { line, column } => {
                ("profile_json_invalid", format!("Correct malformed JSON at line {line}, column {column}."))
            }
            JsonRefusal::TooDeep => ("profile_depth_invalid", "Use at most 32 nesting levels.".into()),
            JsonRefusal::NotFinite => ("profile_number_invalid", "Use finite JSON numbers.".into()),
            JsonRefusal::Malformed => (
                "profile_json_invalid",
                "Use unique-member UTF-8 JSON, finite numbers and at most 32 nesting levels.".into(),
            ),
        };
        profile_error(code, &message, "$")
    }
}

/// The shape of a read document for the walk: containers in member order, and where a number
/// overflowed to infinity (`json` holds `null` there).
enum Shape {
    Container(Vec<Shape>),
    Infinite,
    Other,
}

/// Re-scan text `loads_hooked` has already read (so it is valid JSON, nested under 128 levels)
/// for its structure and its overflowing numbers.
fn shape(text: &[u8], index: &mut usize) -> Shape {
    let skip = |index: &mut usize| {
        while text.get(*index).is_some_and(|byte| matches!(byte, b' ' | b'\t' | b'\n' | b'\r')) {
            *index += 1;
        }
    };
    skip(index);
    match text[*index] {
        open @ (b'{' | b'[') => {
            let close = if open == b'{' { b'}' } else { b']' };
            *index += 1;
            let mut children = Vec::new();
            loop {
                skip(index);
                if text[*index] == close {
                    *index += 1;
                    return Shape::Container(children);
                }
                if text[*index] == b',' {
                    *index += 1;
                    continue;
                }
                if open == b'{' {
                    let _key = shape(text, index);
                    skip(index);
                    *index += 1; // ':'
                }
                children.push(shape(text, index));
            }
        }
        b'"' => {
            *index += 1;
            while text[*index] != b'"' {
                *index += if text[*index] == b'\\' { 2 } else { 1 };
            }
            *index += 1;
            Shape::Other
        }
        b'-' | b'0'..=b'9' => {
            let start = *index;
            while text
                .get(*index)
                .is_some_and(|byte| matches!(byte, b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9'))
            {
                *index += 1;
            }
            let token = std::str::from_utf8(&text[start..*index]).unwrap_or_default();
            let is_float = token.contains(['.', 'e', 'E']);
            if is_float && token.parse::<f64>().is_ok_and(f64::is_infinite) {
                Shape::Infinite
            } else {
                Shape::Other
            }
        }
        _ => {
            // `true`, `false` or `null`.
            while text.get(*index).is_some_and(u8::is_ascii_alphabetic) {
                *index += 1;
            }
            Shape::Other
        }
    }
}

/// The shape walk: a stack popped from the end, children pushed in order; depth is checked
/// before finiteness on each item.
fn walk_shape(root: &Shape) -> Result<(), JsonRefusal> {
    let mut pending = vec![(root, 0usize)];
    while let Some((item, depth)) = pending.pop() {
        if depth > 32 {
            return Err(JsonRefusal::TooDeep);
        }
        match item {
            Shape::Infinite => return Err(JsonRefusal::NotFinite),
            Shape::Container(children) => pending.extend(children.iter().map(|child| (child, depth + 1))),
            Shape::Other => {}
        }
    }
    Ok(())
}

/// Without an infinite number the walk can only find depth, wherever it looks first.
fn deeper_than_32(value: &Json) -> bool {
    let mut pending = vec![(value, 0usize)];
    while let Some((item, depth)) = pending.pop() {
        if depth > 32 {
            return true;
        }
        match item {
            Json::Object(map) => pending.extend(map.values().map(|child| (child, depth + 1))),
            Json::Array(items) => pending.extend(items.iter().map(|child| (child, depth + 1))),
            _ => {}
        }
    }
    false
}

/// Bound both decoding and recursive JSON before structural validation.
fn parse(data: &[u8]) -> DomainResult<Json> {
    Ok(parse_json_within(data, MAX_PROFILE_BYTES)?)
}

/// The same unique-member, bounded-depth JSON read for a file of at most `limit` bytes.
pub(crate) fn parse_json_within(data: &[u8], limit: usize) -> Result<Json, JsonRefusal> {
    if data.is_empty() || data.len() > limit {
        return Err(JsonRefusal::Size);
    }
    let Ok(text) = std::str::from_utf8(data) else { return Err(JsonRefusal::Malformed) };
    let hooked = match loads_hooked(text, HookPolicy { refuse_duplicates: true, refuse_constants: true }) {
        Ok(hooked) => hooked,
        Err(HookFailure::Decode(error)) => {
            return Err(JsonRefusal::At { line: error.lineno, column: error.colno })
        }
        Err(HookFailure::Constant(_) | HookFailure::Duplicate(_)) => return Err(JsonRefusal::Malformed),
        // Too deep: the walk's own depth refusal.
        Err(HookFailure::Unsupported(error)) if error.message == "Invalid JSON: recursion limit exceeded" => {
            return Err(JsonRefusal::TooDeep)
        }
        Err(HookFailure::Unsupported(_)) => return Err(JsonRefusal::Malformed),
    };
    if hooked.non_finite {
        walk_shape(&shape(text.as_bytes(), &mut 0))?;
    } else if deeper_than_32(&hooked.value) {
        return Err(JsonRefusal::TooDeep);
    }
    Ok(hooked.value)
}

/// A JSON integer (never a bool or float) equal to `expected`.
fn is_int(value: Option<&Json>, expected: i64) -> bool {
    matches!(value, Some(Json::Number(number)) if number.as_i64() == Some(expected))
}

fn items(value: Option<&Json>) -> &[Json] {
    value.and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default()
}

fn text_of<'a>(value: &'a Json, key: &str) -> &'a str {
    value.get(key).and_then(Json::as_str).unwrap_or_default()
}

/// The v2 checks the published schema cannot express: unique IDs per section and safe asset
/// references. The schema has already required each item's string `id` and `uri`.
fn validate_v2(value: &Json) -> DomainResult<()> {
    let sections = [
        ("relationships", items(value.get("relationships"))),
        ("dialogue_examples", items(value.get("dialogue_examples"))),
        ("assets", items(value.get("assets"))),
        ("lore.entries", items(value.get("lore").and_then(|lore| lore.get("entries")))),
    ];
    for (name, section) in sections {
        let mut seen: Vec<&Json> = Vec::new();
        for (index, item) in section.iter().enumerate() {
            let id = &item["id"];
            if seen.contains(&id) {
                return Err(profile_error(
                    "profile_id_duplicate",
                    "Use a unique ID within this section.",
                    &format!("$.{name}[{index}].id"),
                ));
            }
            seen.push(id);
        }
    }
    for (index, asset) in items(value.get("assets")).iter().enumerate() {
        let uri = text_of(asset, "uri");
        let path = format!("$.assets[{index}].uri");
        let invalid = |message: &str| Err(profile_error("profile_asset_invalid", message, &path));
        if uri.chars().any(text::is_space) {
            return invalid("Remove whitespace from the asset reference.");
        }
        if uri.starts_with("http://") || uri.starts_with("https://") {
            match http_asset_reference(uri) {
                Ok(()) => {}
                Err(AssetRefusal::Unreadable(_)) => return invalid("Use a valid HTTP(S) asset reference."),
                Err(AssetRefusal::HostOrCredentials) => {
                    return invalid("Supply a hostname and remove credentials from the asset reference.")
                }
            }
        } else if let Some(digest) = uri.strip_prefix("asset:sha256:") {
            if !is_sha256(digest) {
                return invalid("Use asset:sha256: followed by exactly 64 lowercase hexadecimal digits.");
            }
        } else if let Some(card) = uri.strip_prefix("card://") {
            if card.is_empty()
                || card.contains('\\')
                || card.starts_with('/')
                || card.split('/').any(|part| part == "..")
            {
                return invalid("Use a bounded relative card asset identity.");
            }
        }
    }
    Ok(())
}

/// The same published definition for checks, saves and retained-source reads.
pub fn validate_character_profile(source: &[u8]) -> DomainResult<Json> {
    validated(source).map(|(profile, _)| profile)
}

/// A valid profile and its canonical bytes.
fn validated(source: &[u8]) -> DomainResult<(Json, Vec<u8>)> {
    let value = parse(source)?;
    let v2 = value.is_object() && is_int(value.get("format_version"), 2);
    let definition = if v2 { "character_profile_v2" } else { "character_profile" };
    validate_content_shape(definition, &value, Some("character-profile.json"))?;
    if v2 {
        validate_v2(&value)?;
    }
    let canonical = canonical_json_bytes(&value);
    if canonical.len() > MAX_PROFILE_BYTES {
        return Err(profile_error(
            "profile_bytes_invalid",
            "Canonical profile must fit within 256 KiB; do not truncate.",
            "$",
        ));
    }
    Ok((value, canonical))
}

/// `CharacterProfile`: one exact unbound source and its safe catalog projection.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterProfile {
    pub artifact_id: String,
    pub content_sha256: String,
    pub profile: Json,
}

impl CharacterProfile {
    pub fn provenance(&self) -> Json {
        serde_json::json!({
            "artifact_id": self.artifact_id,
            "content_sha256": self.content_sha256,
            "name": self.profile["name"],
        })
    }

    pub fn snapshot(&self) -> Json {
        serde_json::json!({
            "artifact_id": self.artifact_id,
            "content_sha256": self.content_sha256,
            "profile": self.profile,
        })
    }

    pub fn looks(&self) -> PlayerLooks {
        PlayerLooks::of(|key| self.profile.get(key))
    }

    /// What New Campaign offers with this character: the name of the lorebook its app linked to it,
    /// and how many entries with a text came inside it. Each only when there is something to say.
    pub fn add_lorebooks_to(&self, item: &mut Json) {
        let Some(source) = self.profile.get("import_source") else { return };
        if let Some(name) = source[LINKED_LOREBOOK].as_str() {
            item[LINKED_LOREBOOK] = name.into();
        }
        let saved = || entries_with_text(&self.profile["lore"]["entries"]) as u64;
        let entries = source[LOREBOOK_ENTRIES].as_u64().unwrap_or_else(saved);
        if entries > 0 {
            item[LOREBOOK_ENTRIES] = entries.into();
        }
    }

    pub fn catalog_payload(&self) -> Json {
        serde_json::json!({
            "kind": "character_profile",
            "id": self.artifact_id,
            "name": self.profile["name"],
            "title": self.profile["name"],
            "summary": self.profile["summary"],
            "content_sha256": self.content_sha256,
            "reusable": true,
            "campaign_ready": false,
            "adaptation_required": true,
        })
    }

    /// What Character chat shows of it.
    pub fn chat_card(&self) -> Json {
        let mut card = serde_json::json!({
            "artifact_id": self.artifact_id,
            "content_sha256": self.content_sha256,
            "name": self.profile["name"],
            "summary": self.profile.get("summary").cloned().unwrap_or_else(|| "".into()),
            "has_greeting": !greeting(&self.profile).is_empty(),
        });
        self.looks().add_to(&mut card);
        card
    }
}

/// The words a character opens a chat with, or nothing.
pub(crate) fn greeting(profile: &Json) -> &str {
    if !is_int(profile.get("format_version"), 2) {
        return "";
    }
    profile["greetings"]["default"].as_str().map_or("", text::strip)
}

/// The asset that says a character's picture is in its kept original.
pub(crate) const PORTRAIT_URI: &str = "card://portrait";
/// An imported picture's art id: this, then its kept original's checksum.
pub(crate) const IMPORTED_ART: &str = "imported-";

/// In `import_source`: the name of the lorebook the other app linked to the character. Only New
/// Campaign reads it, to offer a lorebook the player has.
pub(crate) const LINKED_LOREBOOK: &str = "linked_lorebook";
/// In `import_source`: how many entries the character's own lorebook has, when it was too large to
/// save with the character.
pub(crate) const LOREBOOK_ENTRIES: &str = "lorebook_entry_count";

/// How a saved character is shown to the player. None of it is ever sent to a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlayerLooks {
    /// The art id of its picture, if it has one.
    pub portrait: Option<String>,
    /// Whether it came in as the player's own persona.
    pub persona: bool,
}

impl PlayerLooks {
    /// The looks of the profile whose fields `field` gives, from what it says about its file.
    pub fn of<'a>(field: impl Fn(&str) -> Option<&'a Json>) -> Self {
        let Some(source) = field("import_source") else { return Self::default() };
        let pictured = field("assets")
            .and_then(Json::as_array)
            .is_some_and(|assets| assets.iter().any(|asset| asset["uri"] == PORTRAIT_URI));
        Self {
            portrait: source["sha256"]
                .as_str()
                .filter(|_| pictured)
                .map(|digest| format!("{IMPORTED_ART}{digest}")),
            persona: matches!(source["format"].as_str(), Some(MARINARA_PERSONA | SILLYTAVERN_PERSONA)),
        }
    }

    /// `portrait` and `persona`, each only when there is something to say.
    pub fn add_to(self, item: &mut Json) {
        if let Some(portrait) = self.portrait {
            item["portrait"] = portrait.into();
        }
        if self.persona {
            item["persona"] = true.into();
        }
    }
}

/// In a workspace copy: the saved character it was opened from, in place of what [`for_a_model`] leaves out.
pub const OPENED_FROM: &str = "opened_from";

/// `profile` as a model reads it: without the kept settings of another app, and without which file and
/// picture the character came with, which only the player's screens show.
pub fn for_a_model(profile: &Json) -> Json {
    let mut told = without_kept_settings(profile);
    if let Some(members) = told.as_object_mut() {
        members.shift_remove("import_source");
        if let Some(assets) = members.get_mut("assets").and_then(Json::as_array_mut) {
            assets.retain(|asset| asset["uri"] != PORTRAIT_URI);
            if assets.is_empty() {
                members.shift_remove("assets");
            }
        }
    }
    told
}

/// A workspace copy of `source` for a model to read and change. One that came from a file names the saved
/// character, so [`draft_to_save`] can give an edited copy its picture back.
pub fn draft_of(source: &CharacterProfile) -> Json {
    let mut draft = for_a_model(&source.profile);
    if source.profile.get("import_source").is_some() {
        draft[OPENED_FROM] = serde_json::json!({
            "artifact_id": source.artifact_id,
            "content_sha256": source.content_sha256,
        });
    }
    draft
}

/// The profile a workspace copy is saved as: with the file and picture of the character it was opened
/// from, which `read` looks up. Once that character is deleted, the copy is saved without them. Anything
/// else wrong with `data` is left for the check of the profile to say.
pub fn draft_to_save(
    data: &[u8],
    read: impl Fn(&str, &str) -> DomainResult<CharacterProfile>,
) -> DomainResult<Vec<u8>> {
    let Ok(Json::Object(mut draft)) = parse(data) else { return Ok(data.to_vec()) };
    let Some(opened) = draft.shift_remove(OPENED_FROM) else { return Ok(data.to_vec()) };
    let (Some(id), Some(digest)) = (opened["artifact_id"].as_str(), opened["content_sha256"].as_str()) else {
        return Ok(data.to_vec());
    };
    match read(id, digest) {
        Ok(source) => {
            let whole = without_kept_settings(&source.profile);
            if let Some(origin) = whole.get("import_source") {
                draft.insert("import_source".into(), origin.clone());
            }
            let portrait = whole["assets"].as_array().into_iter().flatten();
            let mut portrait = portrait.filter(|asset| asset["uri"] == PORTRAIT_URI).peekable();
            if portrait.peek().is_some() {
                // Assets that aren't a list stay as they are, for the check to refuse.
                let assets = draft.entry("assets").or_insert_with(|| Json::Array(Vec::new()));
                if let Some(assets) = assets.as_array_mut() {
                    assets.retain(|asset| asset["uri"] != PORTRAIT_URI);
                    assets.extend(portrait.cloned());
                }
            }
        }
        Err(error) if error.python_class() == "CommandRejected" => {}
        Err(error) => return Err(error),
    }
    Ok(canonical_json_bytes(&Json::Object(draft)))
}

/// `value` without the settings of another app a profile keeps for the player (on the profile, its
/// lore and each lore entry) and without the name of the lorebook that app linked to it. A campaign
/// saves this form, and a model gets less ([`for_a_model`]); only the library holds them.
pub fn without_kept_settings(value: &Json) -> Json {
    fn remove(value: &mut Json) {
        if let Some(members) = value.as_object_mut() {
            members.shift_remove("foreign_configuration");
            members.shift_remove(LINKED_LOREBOOK);
            members.values_mut().for_each(remove);
        } else if let Some(items) = value.as_array_mut() {
            items.iter_mut().for_each(remove);
        }
    }
    let mut value = value.clone();
    remove(&mut value);
    value
}

/// `set(value) == expected` for a mapping.
fn has_exactly(map: &JsonMap, expected: &[&str]) -> bool {
    map.len() == expected.len() && expected.iter().all(|key| map.contains_key(*key))
}

/// Verify retained bytes without depending on a still-present library source.
pub fn profile_from_snapshot(value: &Json) -> DomainResult<CharacterProfile> {
    let Some(map) =
        value.as_object().filter(|map| has_exactly(map, &["artifact_id", "content_sha256", "profile"]))
    else {
        return Err(DomainError::value("Character profile snapshot is invalid"));
    };
    let (artifact_id, digest) = identity(&map["artifact_id"], &map["content_sha256"])?;
    let (profile, canonical) = validated(&canonical_json_bytes(&map["profile"]))?;
    confirmed(artifact_id, digest, profile, &canonical)
}

fn identity<'a>(artifact_id: &'a Json, digest: &'a Json) -> DomainResult<(&'a str, &'a str)> {
    match (artifact_id.as_str(), digest.as_str()) {
        (Some(artifact_id), Some(digest)) if is_profile_id(artifact_id) && is_sha256(digest) => {
            Ok((artifact_id, digest))
        }
        _ => Err(DomainError::value("Character profile identity is invalid")),
    }
}

/// The valid `profile` with these canonical bytes, if they are the ones its identity names.
fn confirmed(
    artifact_id: &str,
    digest: &str,
    profile: Json,
    canonical: &[u8],
) -> DomainResult<CharacterProfile> {
    if sha256_hex(canonical) != digest {
        return Err(DomainError::value("Character profile digest is invalid"));
    }
    if !artifact_id.ends_with(&format!("-{}", &digest[..16])) {
        return Err(DomainError::value("Character profile identity conflicts with its digest"));
    }
    Ok(CharacterProfile { artifact_id: artifact_id.into(), content_sha256: digest.into(), profile })
}

/// Check stored provenance without requiring an upstream artifact to exist.
pub fn validate_source_profile(value: &Json) -> DomainResult<Option<JsonMap>> {
    if value.is_null() {
        return Ok(None);
    }
    let invalid = || DomainError::value("Character source metadata is invalid");
    let Some(map) =
        value.as_object().filter(|map| has_exactly(map, &["artifact_id", "content_sha256", "name"]))
    else {
        return Err(invalid());
    };
    let (Some(artifact_id), Some(digest), Some(name)) =
        (map["artifact_id"].as_str(), map["content_sha256"].as_str(), map["name"].as_str())
    else {
        return Err(invalid());
    };
    if !is_profile_id(artifact_id)
        || !is_sha256(digest)
        || !artifact_id.ends_with(&format!("-{}", &digest[..16]))
        || name.is_empty()
        || name != text::strip(name)
        || text::len(name) > 160
        || name.contains('\0')
    {
        return Err(invalid());
    }
    Ok(Some(map.clone()))
}

/// At most one byte past the limit.
fn read(path: &Path) -> DomainResult<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_PROFILE_BYTES as u64 + 1).read_to_end(&mut data))
        .map_err(|error| os_error(&error, path))?;
    Ok(data)
}

/// Reject linked roots before traversing or writing owner-local content.
pub(crate) fn library_root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join(LIBRARY);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(DomainError::value("Character profile library path is unsafe"));
    }
    Ok(root)
}

/// Load only an exact, safe library entry and verify all retained bytes.
pub fn load_character_profile(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: Option<&str>,
) -> DomainResult<CharacterProfile> {
    if !is_profile_id(artifact_id) {
        return Err(DomainError::value("Character profile identity is invalid"));
    }
    library_root(storage_root)?;
    let Some(target) = validated_library_entry(storage_root, LIBRARY, artifact_id)? else {
        return Err(DomainError::command_rejected_with(
            "Refresh the library and select a saved profile",
            "character_profile_unavailable",
            Vec::new(),
        ));
    };
    validate_owned_files(&target, &FILES)?;
    let source = read_profile(&target, artifact_id)?;
    if expected_content_sha256.is_some_and(|expected| source.content_sha256 != expected) {
        return Err(DomainError::command_rejected_with(
            "Refresh the library; the selected profile does not match",
            "stale_character_profile",
            Vec::new(),
        ));
    }
    Ok(source)
}

/// The character in `target`, a folder the caller has checked, with all its bytes verified.
pub(crate) fn read_profile(target: &Path, artifact_id: &str) -> DomainResult<CharacterProfile> {
    let record = parse(&read(&target.join("record.json"))?)?;
    let valid = record.as_object().is_some_and(|map| {
        has_exactly(map, &["format_id", "format_version", "artifact_id", "content_sha256"])
            && map["format_id"] == RECORD_FORMAT_ID
            && is_int(map.get("format_version"), 1)
            && map["artifact_id"] == artifact_id
    });
    if !valid {
        return Err(DomainError::value("Character profile record is invalid"));
    }
    let saved = read(&target.join("profile.json"))?;
    let (mut profile, mut canonical) = validated(&saved)?;
    let (artifact_id, digest) = identity(&record["artifact_id"], &record["content_sha256"])?;
    // Sylvia saves the canonical bytes, so this is only for a file something else wrote.
    if canonical != saved {
        (profile, canonical) = validated(&canonical)?;
    }
    confirmed(artifact_id, digest, profile, &canonical)
}

/// A temporary folder name: the prefix and eight random characters.
fn temporary_name(prefix: &str, attempt: u32) -> String {
    const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or_default()
        ^ (u64::from(std::process::id()) << 32)
        ^ u64::from(attempt).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    let name: String = (0..8)
        .map(|_| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            CHARACTERS[(seed >> 33) as usize % CHARACTERS.len()] as char
        })
        .collect();
    format!("{prefix}{name}")
}

fn write_synced(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut handle = std::fs::File::create(path)?;
    handle.write_all(data)?;
    handle.flush()?;
    handle.sync_all()
}

/// Stage the entry in a fresh temporary folder in `storage_root`, rename it into place, and remove the
/// temporary folder either way.
pub(crate) fn publish(
    storage_root: &Path,
    prefix: &str,
    target: &Path,
    artifact_id: &str,
    files: [(&str, &[u8]); 2],
) -> DomainResult<()> {
    let mut attempt = 0;
    let temporary = loop {
        let candidate = storage_root.join(temporary_name(prefix, attempt));
        match std::fs::create_dir(&candidate) {
            Ok(()) => break candidate,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && attempt < 100 => attempt += 1,
            Err(error) => return Err(os_error(&error, &candidate)),
        }
    };
    let staged = temporary.join(artifact_id);
    let result = (|| -> DomainResult<()> {
        std::fs::create_dir(&staged).map_err(|error| os_error(&error, &staged))?;
        for (filename, data) in files {
            let path = staged.join(filename);
            write_synced(&path, data).map_err(|error| os_error(&error, &path))?;
        }
        std::fs::rename(&staged, target).map_err(|error| os_error(&error, &staged))
    })();
    let cleanup = std::fs::remove_dir_all(&temporary).map_err(|error| os_error(&error, &temporary));
    result.and(cleanup)
}

/// Publish a complete immutable entry atomically; exact retries reuse it.
pub fn save_character_profile(
    storage_root: &Path,
    operation_id: &str,
    source: &[u8],
) -> DomainResult<CharacterProfile> {
    if operation_id.is_empty() {
        return Err(DomainError::value("Character profile save identity is required"));
    }
    let profile = validate_character_profile(source)?;
    let encoded = canonical_json_bytes(&profile);
    let digest = sha256_hex(&encoded);
    let operation_hash = sha256_hex(operation_id.as_bytes());
    let artifact_id = format!("character-profile-{}-{}", &operation_hash[..24], &digest[..16]);
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = library_root(storage_root)?;
    let target = root.join(&artifact_id);
    if lexists(&target) {
        return load_character_profile(storage_root, &artifact_id, Some(&digest));
    }
    std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
    if library_names(&root)?.iter().filter(|name| is_profile_id(name)).count() >= MAX_SAVED_CHARACTERS {
        return Err(DomainError::value(
            "Your character library is full. It holds 2,000 characters, the most Sylvia can save.",
        ));
    }
    let record = canonical_json_bytes(&serde_json::json!({
        "format_id": RECORD_FORMAT_ID,
        "format_version": 1,
        "artifact_id": artifact_id,
        "content_sha256": digest,
    }));
    publish(
        storage_root,
        ".character-profile-save-",
        &target,
        &artifact_id,
        [("profile.json", &encoded), ("record.json", &record)],
    )?;
    load_character_profile(storage_root, &artifact_id, Some(&digest))
}

/// Whether a character that `operation_id` saved is still in the library, whole.
pub(crate) fn is_saved_by(storage_root: &Path, operation_id: &str) -> DomainResult<bool> {
    let root = library_root(storage_root)?;
    if !root.exists() {
        return Ok(false);
    }
    let start = format!("character-profile-{}-", &sha256_hex(operation_id.as_bytes())[..24]);
    for entry in std::fs::read_dir(&root).map_err(|error| os_error(&error, &root))? {
        let name = entry.map_err(|error| os_error(&error, &root))?.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(&start) && load_character_profile(storage_root, &name, None).is_ok() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The classes [`crate::character_list::saved_characters`] reports and skips: `OSError` (and its subclasses),
/// `UnicodeError`, `ValueError` (and its subclasses) and `CommandRejected`.
pub(crate) fn reported_in_catalog(error: &DomainError) -> bool {
    error.is_value_error()
        || matches!(
            error.python_class(),
            "CommandRejected"
                | "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "UnicodeError"
        )
}

/// The names in the library folder, in order: saved characters, and anything else put there.
pub(crate) fn library_names(root: &Path) -> DomainResult<Vec<String>> {
    let mut names = std::fs::read_dir(root)
        .and_then(|entries| {
            entries
                .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
                .collect::<std::io::Result<Vec<_>>>()
        })
        .map_err(|error| os_error(&error, root))?;
    names.sort();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A save whose final rename fails leaves no entry in the library and no staging folder behind.
    #[test]
    fn a_failed_publish_leaves_no_partial_entry() {
        let storage = std::env::temp_dir().join(format!("sylvia-profile-publish-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&storage);
        let root = storage.join("character-profiles");
        std::fs::create_dir_all(&root).unwrap();
        // The rename's destination folder is missing, so the last step fails as a disk error would.
        let target = root.join("missing-parent").join("character-profile-failed");
        let result = publish(
            &storage,
            ".character-profile-save-",
            &target,
            "character-profile-failed",
            [("profile.json", b"{}"), ("record.json", b"{}")],
        );
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "no partial entry in the library");
        let leftovers: Vec<_> = std::fs::read_dir(&storage)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".character-profile-save-"))
            .collect();
        assert!(leftovers.is_empty(), "staging removed: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&storage);
    }
}
