//! The chats a player has brought in from another app, each kept whole under `imported-chats`, to read.
//!
//! What is kept is the chat as Sylvia read it, not the other app's file, which can hold keys and
//! settings beside the messages. Nothing here is given to a model.

use crate::character_card_import::lexists;
use crate::character_profiles::{is_library_id, parse_json_within, publish, reported_in_catalog};
use crate::chat_file::Chat;
use crate::reusable_library_deletion::{
    delete_exact_library_entry, is_link_or_reparse, validate_owned_files, validated_library_entry,
};
use crate::workspace_files::os_error;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::{DomainError, DomainResult};

const LIBRARY: &str = "imported-chats";
const FILES: [&str; 2] = ["chat.json", "record.json"];
const RECORD_FORMAT_ID: &str = "sylvia-gm-imported-chat-record";
/// One chat's size when saved: a file of the most Sylvia reads, with the names on each line.
const MAX_CHAT_BYTES: usize = 64 * 1024 * 1024;
const MAX_RECORD_BYTES: usize = 1024 * 1024;
const MAX_CHATS: usize = 256;
/// The most messages one reply holds.
pub const PAGE_MESSAGES: usize = 200;

static LOCK: Mutex<()> = Mutex::new(());

/// What the library lists of a chat. The messages are read when the player opens it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatRecord {
    format_id: String,
    format_version: i64,
    pub artifact_id: String,
    /// The checksum of the kept chat.
    pub content_sha256: String,
    pub name: String,
    pub player: String,
    pub characters: Vec<String>,
    pub message_count: usize,
}

impl ChatRecord {
    pub fn catalog_payload(&self) -> Json {
        serde_json::json!({
            "kind": "imported_chat",
            "id": self.artifact_id,
            "name": self.name,
            "player": self.player,
            "characters": self.characters,
            "message_count": self.message_count,
            "content_sha256": self.content_sha256,
        })
    }
}

/// The bytes a chat is kept as.
pub(crate) fn encoded(chat: &Chat) -> Vec<u8> {
    canonical_json_bytes(&serde_json::to_value(chat).expect("texts and flags"))
}

fn is_chat_id(text: &str) -> bool {
    is_library_id("imported-chat-", text)
}

fn chat_id(name: &str, digest: &str) -> String {
    format!("imported-chat-{}-{}", &digest[..24], &sha256_hex(name.as_bytes())[..16])
}

fn library_root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join(LIBRARY);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(DomainError::value("Chat library path is unsafe"));
    }
    Ok(root)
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

/// Whether the chat kept as the bytes with this checksum is in the library, under any name.
pub(crate) fn is_saved(storage_root: &Path, digest: &str) -> DomainResult<bool> {
    let prefix = format!("imported-chat-{}-", digest.get(..24).unwrap_or(digest));
    Ok(names(storage_root)?
        .iter()
        .any(|name| name.starts_with(&prefix) && read_record(storage_root, name).is_ok()))
}

/// The chat saved once: the same one under the same name is the same entry.
pub fn save_chat(storage_root: &Path, name: &str, chat: &Chat) -> DomainResult<ChatRecord> {
    let content = encoded(chat);
    if content.len() > MAX_CHAT_BYTES {
        return Err(DomainError::value("This chat is too large to keep. Export a part of it from its app."));
    }
    let digest = sha256_hex(&content);
    let artifact_id = chat_id(name, &digest);
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let root = library_root(storage_root)?;
    let target = root.join(&artifact_id);
    if !lexists(&target) {
        std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
        if names(storage_root)?.len() >= MAX_CHATS {
            return Err(DomainError::value(format!(
                "Sylvia keeps up to {MAX_CHATS} chats from other apps. Delete one you no longer read, then bring \
                 this one in."
            )));
        }
        let record = ChatRecord {
            format_id: RECORD_FORMAT_ID.into(),
            format_version: 1,
            artifact_id: artifact_id.clone(),
            content_sha256: digest,
            name: name.to_owned(),
            player: chat.player.clone(),
            characters: chat.characters.clone(),
            message_count: chat.messages.len(),
        };
        let record = canonical_json_bytes(&serde_json::to_value(record).expect("texts and numbers"));
        let files: [(&str, &[u8]); 2] = [("chat.json", &content), ("record.json", &record)];
        publish(storage_root, ".chat-save-", &target, &artifact_id, files)?;
    }
    read_record(storage_root, &artifact_id)
}

/// One file of a saved chat, when both are there and are plain files.
fn read_file(storage_root: &Path, artifact_id: &str, name: &str, limit: usize) -> DomainResult<Vec<u8>> {
    if !is_chat_id(artifact_id) {
        return Err(DomainError::value("Chat identity is invalid"));
    }
    library_root(storage_root)?;
    let Some(target) = validated_library_entry(storage_root, LIBRARY, artifact_id)? else {
        return Err(DomainError::command_rejected_with(
            "This chat is no longer in your library. Refresh the list and choose another.",
            "imported_chat_unavailable",
            Vec::new(),
        ));
    };
    validate_owned_files(&target, &FILES)?;
    let path = target.join(name);
    if std::fs::metadata(&path).map_err(|error| os_error(&error, &path))?.len() > limit as u64 {
        return Err(DomainError::value("Chat file is too large"));
    }
    std::fs::read(&path).map_err(|error| os_error(&error, &path))
}

fn read_record(storage_root: &Path, artifact_id: &str) -> DomainResult<ChatRecord> {
    let record = read_file(storage_root, artifact_id, "record.json", MAX_RECORD_BYTES)?;
    serde_json::from_value::<ChatRecord>(parse_json_within(&record, MAX_RECORD_BYTES)?)
        .ok()
        .filter(|record| {
            record.format_id == RECORD_FORMAT_ID
                && record.format_version == 1
                && record.artifact_id == artifact_id
                && record.content_sha256.get(..24).is_some()
                && chat_id(&record.name, &record.content_sha256) == artifact_id
        })
        .ok_or_else(|| DomainError::value("Chat record is invalid"))
}

/// One saved chat, checked against its record.
pub fn load_chat(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
) -> DomainResult<(ChatRecord, Chat)> {
    let record = read_record(storage_root, artifact_id)?;
    if record.content_sha256 != expected_content_sha256 {
        return Err(DomainError::command_rejected_with(
            "This chat has changed. Refresh the list and choose it again.",
            "stale_imported_chat",
            Vec::new(),
        ));
    }
    let content = read_file(storage_root, artifact_id, "chat.json", MAX_CHAT_BYTES)?;
    if sha256_hex(&content) != record.content_sha256 {
        return Err(DomainError::value("Chat content is invalid"));
    }
    Ok((record, decoded(&content)?))
}

/// The chat in the bytes [`encoded`] made.
pub(crate) fn decoded(content: &[u8]) -> DomainResult<Chat> {
    serde_json::from_value(parse_json_within(content, MAX_CHAT_BYTES)?)
        .map_err(|_| DomainError::value("Chat content is invalid"))
}

/// What the player reads at once: [`PAGE_MESSAGES`] messages from number `from` on.
pub fn chat_page(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
    from: usize,
) -> DomainResult<Json> {
    let (record, chat) = load_chat(storage_root, artifact_id, expected_content_sha256)?;
    let messages: Vec<_> = chat.messages.iter().skip(from).take(PAGE_MESSAGES).collect();
    let mut page = record.catalog_payload();
    page["from"] = from.into();
    page["messages"] = serde_json::to_value(messages).expect("texts and flags");
    Ok(page)
}

/// Every chat whose record can be read; `on_invalid` hears of the others.
pub fn chat_catalog(
    storage_root: &Path,
    on_invalid: &mut dyn FnMut(&str, &DomainError),
) -> DomainResult<Vec<ChatRecord>> {
    let mut chats = Vec::new();
    for name in names(storage_root)? {
        match read_record(storage_root, &name) {
            Ok(record) => chats.push(record),
            Err(error) if reported_in_catalog(&error) => {
                on_invalid(if is_chat_id(&name) { &name } else { "invalid-entry" }, &error);
            }
            Err(error) => return Err(error),
        }
    }
    Ok(chats)
}

/// Delete one saved chat. `false` when it is already gone.
pub fn delete_chat(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
    confirmation: &str,
) -> DomainResult<bool> {
    if !is_chat_id(artifact_id) {
        return Err(DomainError::value("Chat identity is invalid"));
    }
    if confirmation != format!("permanently delete {artifact_id}") {
        return Err(DomainError::value("Confirm deleting this exact chat"));
    }
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if validated_library_entry(storage_root, LIBRARY, artifact_id)?.is_some()
        && read_record(storage_root, artifact_id)?.content_sha256 != expected_content_sha256
    {
        return Err(DomainError::value("This chat has changed. Refresh the list and choose it again."));
    }
    delete_exact_library_entry(storage_root, LIBRARY, artifact_id, &FILES)
}
