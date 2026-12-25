//! The lorebooks a player has brought in, each kept whole under `lorebooks`, and the lorebook that
//! came inside a saved character.
//!
//! A character's own lorebook isn't saved a second time: it is read again from the character's kept
//! original, so characters imported by an earlier version have theirs too.

use crate::card_file::read_card_file;
use crate::card_shape::read_cards;
use crate::character_card_import::{lexists, load_import_original, KEY_LEFT_OUT};
use crate::character_deletion::release_leaving;
use crate::character_profiles::{
    self, is_library_id, is_profile_id, load_character_profile, parse_json_within, publish,
    reported_in_catalog, CharacterProfile,
};
use crate::lorebook::{is_lorebook, read_lorebook, LoreRecord, Lorebook, Names, ReadLorebook};
use crate::no_ruleset_party::PARTY_INPUT_KEY;
use crate::reusable_library_deletion::{
    delete_exact_library_entry, is_link_or_reparse, validate_owned_files, validated_library_entry,
};
use crate::workspace_files::os_error;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::{DomainError, DomainResult};

const LIBRARY: &str = "lorebooks";
const FILES: [&str; 2] = ["lorebook.json", "record.json"];
const RECORD_FORMAT_ID: &str = "sylvia-gm-lorebook-record";
/// One lorebook's size when saved.
pub const MAX_LOREBOOK_BYTES: usize = 8 * 1024 * 1024;
const MAX_LOREBOOKS: usize = 256;

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Clone, PartialEq)]
pub struct SavedLorebook {
    pub artifact_id: String,
    pub content_sha256: String,
    /// The checksum of the kept file it came from.
    pub source_sha256: String,
    pub lorebook: Lorebook,
}

impl SavedLorebook {
    /// What the player's library lists. The entries are read one lorebook at a time.
    pub fn catalog_payload(&self) -> Json {
        serde_json::json!({
            "kind": "lorebook",
            "id": self.artifact_id,
            "name": self.lorebook.name,
            "title": self.lorebook.name,
            "summary": self.lorebook.description,
            "content_sha256": self.content_sha256,
            "entry_count": self.lorebook.entries.len(),
            "always_on_count": self.lorebook.always_on_count(),
            "off_count": self.lorebook.off_count(),
            "reusable": true,
        })
    }
}

fn is_lorebook_id(text: &str) -> bool {
    is_library_id("lorebook-", text)
}

fn library_root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join(LIBRARY);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(DomainError::value("Lorebook library path is unsafe"));
    }
    Ok(root)
}

/// A lorebook's file before the player saves it.
pub struct LorebookPreview {
    pub read: ReadLorebook,
    pub source_sha256: String,
    /// The bytes that may be kept: the file's, without anything that looks like a key.
    pub kept: Vec<u8>,
    key_removed: bool,
}

impl LorebookPreview {
    /// What the page shows: the lorebook, its entries' titles, and what isn't used.
    pub fn reply(&self) -> JsonMap {
        let lorebook = &self.read.lorebook;
        let entries = &lorebook.entries;
        let titles: Vec<Json> = entries
            .iter()
            .map(|entry| serde_json::json!({"title": entry.title, "on": entry.on, "always_on": entry.always_on}))
            .collect();
        let patterns: Vec<&str> =
            entries.iter().flat_map(|entry| &entry.patterns).map(String::as_str).collect();
        let reply = serde_json::json!({
            "status": "preview",
            "kind": "lorebook",
            "source_sha256": self.source_sha256,
            "name": lorebook.name,
            "summary": lorebook.description.chars().take(320).collect::<String>(),
            "entries": titles,
            "always_on_count": lorebook.always_on_count(),
            "always_on_with_room": lorebook.always_on_with_room(),
            "off_count": lorebook.off_count(),
            "patterns": patterns,
            "left_out": self.read.left_out,
            "warnings": if self.key_removed { vec![KEY_LEFT_OUT] } else { Vec::new() },
        });
        reply.as_object().cloned().unwrap_or_default()
    }
}

/// The lorebook in a JSON file, or `None` when the file is something else.
pub fn preview_lorebook(source: &[u8], file_name: &str) -> DomainResult<Option<LorebookPreview>> {
    let file = read_card_file(source)?;
    if !is_lorebook(&file.value) {
        return Ok(None);
    }
    let read = read_lorebook(file.value, file_name)?;
    let kept = file.kept.into_owned();
    Ok(Some(LorebookPreview { read, source_sha256: sha256_hex(&kept), kept, key_removed: file.key_removed }))
}

/// The names of the library's entries, sorted.
fn names(storage_root: &Path) -> DomainResult<Vec<String>> {
    let root = library_root(storage_root)?;
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in std::fs::read_dir(&root).map_err(|error| os_error(&error, &root))? {
        let entry = entry.map_err(|error| os_error(&error, &root))?;
        names.push(entry.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// The lorebook saved once: the same one from the same file is the same entry.
pub fn save_lorebook(
    storage_root: &Path,
    source_sha256: &str,
    lorebook: &Lorebook,
) -> DomainResult<SavedLorebook> {
    let value = serde_json::to_value(lorebook).expect("texts and flags");
    let encoded = canonical_json_bytes(&value);
    if encoded.len() > MAX_LOREBOOK_BYTES {
        return Err(DomainError::value(
            "This lorebook has more than 8 MB of text. Split it into smaller lorebooks in its app, then export them.",
        ));
    }
    let digest = sha256_hex(&encoded);
    let artifact_id = format!("lorebook-{}-{}", &source_sha256[..24], &digest[..16]);
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let root = library_root(storage_root)?;
    let target = root.join(&artifact_id);
    if !lexists(&target) {
        std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
        if names(storage_root)?.len() >= MAX_LOREBOOKS {
            return Err(DomainError::value(format!(
                "Sylvia keeps up to {MAX_LOREBOOKS} lorebooks. Delete one you no longer use, then import this one."
            )));
        }
        let record = canonical_json_bytes(&serde_json::json!({
            "format_id": RECORD_FORMAT_ID,
            "format_version": 1,
            "artifact_id": artifact_id,
            "content_sha256": digest,
            "source_sha256": source_sha256,
        }));
        let files: [(&str, &[u8]); 2] = [("lorebook.json", &encoded), ("record.json", &record)];
        publish(storage_root, ".lorebook-save-", &target, &artifact_id, files)?;
    }
    load_lorebook(storage_root, &artifact_id, Some(&digest))
}

/// One saved lorebook, checked against its record.
pub fn load_lorebook(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: Option<&str>,
) -> DomainResult<SavedLorebook> {
    if !is_lorebook_id(artifact_id) {
        return Err(DomainError::value("Lorebook identity is invalid"));
    }
    library_root(storage_root)?;
    let Some(target) = validated_library_entry(storage_root, LIBRARY, artifact_id)? else {
        return Err(DomainError::command_rejected_with(
            "This lorebook is no longer in your library. Refresh the list and choose another.",
            "lorebook_unavailable",
            Vec::new(),
        ));
    };
    validate_owned_files(&target, &FILES)?;
    let read = |name: &str| {
        let path = target.join(name);
        let size = std::fs::metadata(&path).map_err(|error| os_error(&error, &path))?.len();
        if size > MAX_LOREBOOK_BYTES as u64 {
            return Err(DomainError::value("Lorebook file is too large"));
        }
        std::fs::read(&path).map_err(|error| os_error(&error, &path))
    };
    let encoded = read("lorebook.json")?;
    let record = parse_json_within(&read("record.json")?, MAX_LOREBOOK_BYTES)?;
    let digest = sha256_hex(&encoded);
    if record["format_id"] != RECORD_FORMAT_ID
        || record["format_version"] != 1
        || record["artifact_id"] != artifact_id
        || record["content_sha256"] != digest.as_str()
    {
        return Err(DomainError::value("Lorebook record is invalid"));
    }
    if expected_content_sha256.is_some_and(|expected| expected != digest) {
        return Err(DomainError::command_rejected_with(
            "This lorebook has changed. Refresh the list and choose it again.",
            "stale_lorebook",
            Vec::new(),
        ));
    }
    let lorebook = serde_json::from_value(parse_json_within(&encoded, MAX_LOREBOOK_BYTES)?)
        .map_err(|_| DomainError::value("Lorebook content is invalid"))?;
    let source_sha256 = record["source_sha256"].as_str().unwrap_or_default().to_owned();
    Ok(SavedLorebook { artifact_id: artifact_id.to_owned(), content_sha256: digest, source_sha256, lorebook })
}

/// Every lorebook that can be read; `on_invalid` hears of the others.
pub fn lorebook_catalog(
    storage_root: &Path,
    on_invalid: &mut dyn FnMut(&str, &DomainError),
) -> DomainResult<Vec<SavedLorebook>> {
    let mut lorebooks = Vec::new();
    for name in names(storage_root)? {
        match load_lorebook(storage_root, &name, None) {
            Ok(lorebook) => lorebooks.push(lorebook),
            Err(error) if reported_in_catalog(&error) => {
                on_invalid(if is_lorebook_id(&name) { &name } else { "invalid-entry" }, &error);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(lorebooks)
}

/// Whether a lorebook other than `leaving` is saved from the file with this checksum.
pub fn is_saved_from(storage_root: &Path, source_sha256: &str, leaving: &str) -> DomainResult<bool> {
    let prefix = format!("lorebook-{}-", source_sha256.get(..24).unwrap_or(source_sha256));
    Ok(names(storage_root)?
        .iter()
        .filter(|name| *name != leaving)
        .any(|name| name.starts_with(&prefix) && load_lorebook(storage_root, name, None).is_ok()))
}

/// `false` when it is already gone. Campaigns that use it keep their own copy. The file it came from
/// goes too, once nothing else needs that.
pub fn delete_lorebook(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
    confirmation: &str,
) -> DomainResult<bool> {
    if !is_lorebook_id(artifact_id) {
        return Err(DomainError::value("Lorebook identity is invalid"));
    }
    if confirmation != format!("permanently delete {artifact_id}") {
        return Err(DomainError::value("Confirm deleting this exact lorebook"));
    }
    if validated_library_entry(storage_root, LIBRARY, artifact_id)?.is_some() {
        let lorebook = load_lorebook(storage_root, artifact_id, Some(expected_content_sha256))?;
        release_leaving(storage_root, &lorebook.source_sha256, artifact_id, false)?;
    }
    let _guard = LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    delete_exact_library_entry(storage_root, LIBRARY, artifact_id, &FILES)
}

/// The lorebook that came inside a saved character, whole, or `None` when it had none.
pub fn character_lorebook(
    storage_root: &Path,
    character: &CharacterProfile,
) -> DomainResult<Option<Lorebook>> {
    let name = character.profile["name"].as_str().unwrap_or_default();
    let Some(digest) = character.profile["import_source"]["sha256"].as_str() else { return Ok(None) };
    let source = load_import_original(storage_root, digest)?;
    let mut cards = read_cards(read_card_file(&source)?.value)?;
    // Only personas come several to a file, and they have no lorebook.
    let (1, Some(card)) = (cards.len(), cards.pop()) else { return Ok(None) };
    let Some(book) = card.data.get("character_book") else { return Ok(None) };
    if book["entries"].as_array().is_none_or(Vec::is_empty) {
        return Ok(None);
    }
    Ok(Some(read_lorebook(book.clone(), name)?.lorebook))
}

/// Where a campaign start keeps the lorebooks the player chose for it.
pub const LOREBOOKS_INPUT_KEY: &str = "lorebooks";
/// Lore records one campaign may start with, from all its lorebooks.
pub const MAX_CAMPAIGN_LORE: usize = 4_000;

/// One lorebook chosen for a campaign: from the library, or the one inside a saved character.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenLorebook {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lorebook_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_id: Option<String>,
    pub content_sha256: String,
}

impl ChosenLorebook {
    /// Whether the player has deleted it, or the character it came with, from their library.
    fn is_gone(&self, storage_root: &Path) -> DomainResult<bool> {
        let (library, id) = match (&self.lorebook_id, &self.character_id) {
            (Some(id), None) if is_lorebook_id(id) => (LIBRARY, id),
            (None, Some(id)) if is_profile_id(id) => (character_profiles::LIBRARY, id),
            _ => return Ok(false),
        };
        Ok(validated_library_entry(storage_root, library, id)?.is_none())
    }

    /// The lorebook itself, and the character it came with.
    fn load(&self, storage_root: &Path) -> DomainResult<(Lorebook, Option<String>)> {
        match (&self.lorebook_id, &self.character_id) {
            (Some(id), None) => {
                Ok((load_lorebook(storage_root, id, Some(&self.content_sha256))?.lorebook, None))
            }
            (None, Some(id)) => {
                let character = load_character_profile(storage_root, id, Some(&self.content_sha256))?;
                let book = character_lorebook(storage_root, &character)?.ok_or_else(|| {
                    DomainError::command_rejected_with(
                        "This character has no lorebook. Untick it, then start again.",
                        "lorebook_unavailable",
                        Vec::new(),
                    )
                })?;
                Ok((book, character.profile["name"].as_str().map(str::to_owned)))
            }
            _ => Err(DomainError::value("Choose a lorebook from the library, or a character's own")),
        }
    }
}

/// The lore records of the campaign whose start `input` describes, in either kind of campaign. One
/// the player deleted before an interrupted Start went on is left out, so the campaign can begin.
pub fn started_with_lore(storage_root: &Path, input: &JsonMap) -> DomainResult<Vec<LoreRecord>> {
    let Some(chosen) = input.get(LOREBOOKS_INPUT_KEY) else { return Ok(Vec::new()) };
    let chosen: Vec<ChosenLorebook> = serde_json::from_value(chosen.clone())
        .map_err(|_| DomainError::value("The campaign's chosen lorebooks can't be read"))?;
    let mut lorebooks = Vec::new();
    for lorebook in chosen {
        if !lorebook.is_gone(storage_root)? {
            lorebooks.push(lorebook);
        }
    }
    // A No Ruleset party's members have a `role`, a ruleset's a `party_role`.
    let player =
        [(PARTY_INPUT_KEY, "role"), ("selected_party", "party_role")].into_iter().find_map(|(key, role)| {
            let mut members = input.get(key)?.as_array()?.iter();
            members.find(|member| member[role] == "player_character")?["name"].as_str()
        });
    campaign_lore(storage_root, &lorebooks, player)
}

/// The records a campaign starts with from the lorebooks the player chose. `player` is the name of
/// the player's character.
pub fn campaign_lore(
    storage_root: &Path,
    chosen: &[ChosenLorebook],
    player: Option<&str>,
) -> DomainResult<Vec<LoreRecord>> {
    let mut records = Vec::new();
    for (index, choice) in chosen.iter().enumerate() {
        if chosen[..index].contains(choice) {
            continue;
        }
        let (lorebook, character) = choice.load(storage_root)?;
        let names = Names { player, character: character.as_deref() };
        let key = format!("{:?}{:?}{}", choice.lorebook_id, choice.character_id, choice.content_sha256);
        records.extend(lorebook.records(&sha256_hex(key.as_bytes())[..12], names));
        if records.len() > MAX_CAMPAIGN_LORE {
            return Err(DomainError::command_rejected_with(
                format!(
                    "These lorebooks have more than {MAX_CAMPAIGN_LORE} entries together, the most a campaign holds. \
                     Choose fewer lorebooks."
                ),
                "lorebooks_too_large",
                Vec::new(),
            ));
        }
    }
    Ok(records)
}
