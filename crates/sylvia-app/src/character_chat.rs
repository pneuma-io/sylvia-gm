//! `application/character_chat.py`: direct one-to-one chats with a saved Universal character
//! card.
//!
//! A character chat is not a campaign: there is no Game Master, Ruleset, tool or engine. The
//! card's saved profile supplies the character's identity and personality, and each chat is one
//! owner-local JSON file under `character-chats`. Saved cards are immutable, so a chat keeps the
//! exact card identity it started with and becomes read-only if that card later leaves the
//! library.
//!
//! The provider call is the caller's: [`send_message`] takes it as `generate`, and a failure it
//! returns comes back untouched as [`ChatFailure::Reply`]. The persona prompt's fixed framing is
//! read from the Python source into `character_chat_texts.json` by
//! `generate_character_chat_texts.py`.

use crate::character_profiles::{
    character_profile_catalog, is_profile_id, load_character_profile, CharacterProfile,
};
use crate::reusable_library_deletion::is_link_or_reparse;
use crate::workspace_files::os_error;
use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Mutex, OnceLock, PoisonError};
use sylvia_base::pyjson::{self, Dump};
use sylvia_base::pystr;
use sylvia_base::JsonMap;
use sylvia_domain::error::{DomainError, DomainResult};
use sylvia_domain::json_read::same_value;
use sylvia_domain::json_read::{python_text, scalar};

pub const FORMAT_ID: &str = "sylvia-gm-character-chat";
pub const FORMAT_VERSION: i64 = 1;
pub const MAX_CHATS: usize = 256;
pub const MAX_MESSAGES: usize = 1000;
pub const MAX_USER_TEXT: usize = 8000;
pub const MAX_REPLY_TEXT: usize = 65536;
/// Saved messages may be longer than a reply: a card greeting grows when placeholders expand.
pub const MAX_STORED_TEXT: usize = 4 * 65536;
pub const MAX_USER_NAME: usize = 60;
pub const MAX_FILE_BYTES: usize = 48 * 1024 * 1024;
pub const HISTORY_BUDGET_CHARS: usize = 24000;
pub const DEFAULT_USER_NAME: &str = "You";
const FOLDER: &str = "character-chats";
const CHAT_PREFIX: &str = "character-chat-";

/// `_STORE_LOCK`: one owner process serves every window, so reads and writes share this lock;
/// Windows refuses to replace a file another handle has open.
static STORE_LOCK: Mutex<()> = Mutex::new(());
/// `_BUSY`: the chats with a reply being written.
static BUSY: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

fn store_lock() -> std::sync::MutexGuard<'static, ()> {
    STORE_LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `ChatMessage`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub sequence: usize,
    pub role: String,
    pub text: String,
    pub operation: Option<String>,
}

/// `CharacterChat`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterChat {
    pub chat_id: String,
    pub artifact_id: String,
    pub content_sha256: String,
    pub character_name: String,
    pub character_summary: String,
    pub user_name: String,
    pub provider_id: String,
    pub model_id: String,
    pub created_at: String,
    pub updated_at: String,
    pub messages: Vec<ChatMessage>,
}

/// Why [`send_message`] failed: the chat's own refusal or fault, or the reply the caller's
/// `generate` could not give, untouched.
#[derive(Debug)]
pub enum ChatFailure<E> {
    Chat(DomainError),
    Reply(E),
}

impl<E> From<DomainError> for ChatFailure<E> {
    fn from(error: DomainError) -> Self {
        Self::Chat(error)
    }
}

/// `create_chat`'s keyword arguments.
#[derive(Debug, Clone, Copy)]
pub struct CreateChat<'a> {
    pub operation_id: &'a str,
    pub artifact_id: &'a str,
    pub expected_content_sha256: &'a str,
    pub provider_id: &'a str,
    pub model_id: &'a str,
    /// `user_name`: the caller's optional text, checked here.
    pub user_name: Option<&'a str>,
}

/// `send_message`'s keyword arguments other than `generate`: the request's raw values.
#[derive(Debug, Clone, Copy)]
pub struct SendMessage<'a> {
    pub chat_id: &'a str,
    pub operation_id: &'a str,
    pub text: Option<&'a Json>,
    pub expected_message_count: Option<&'a Json>,
}

fn rejected(message: impl Into<String>, code: &str) -> DomainError {
    DomainError::command_rejected_with(message, code, Vec::new())
}

fn texts() -> &'static JsonMap {
    static TEXTS: OnceLock<JsonMap> = OnceLock::new();
    TEXTS.get_or_init(|| match serde_json::from_str(include_str!("character_chat_texts.json")) {
        Ok(Json::Object(map)) => map,
        _ => panic!("character_chat_texts.json is an exported JSON object"),
    })
}

fn text_of(key: &str) -> &'static str {
    texts()[key].as_str().expect("an exported text")
}

fn is_lower_hex(text: &str, length: usize) -> bool {
    text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// `CHAT_ID.fullmatch(text)`: `character-chat-[0-9a-f]{24}`.
pub fn is_chat_id(text: &str) -> bool {
    text.strip_prefix(CHAT_PREFIX).is_some_and(|rest| is_lower_hex(rest, 24))
}

fn lexists(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

fn sha256_hex(data: &[u8]) -> String {
    sylvia_base::hash::sha256_hex(data)
}

/// `datetime.now(UTC).isoformat(timespec="seconds")`.
pub fn now_isoformat() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| i64::try_from(since.as_secs()).unwrap_or(0));
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Civil date from days since the epoch (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}+00:00", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// `_root(storage_root)`: reject linked roots before reading or writing owner-local chats.
fn root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join(FOLDER);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(DomainError::value("Character chat folder is unsafe"));
    }
    Ok(root)
}

/// `_chat_path(storage_root, chat_id)`.
fn chat_path(storage_root: &Path, chat_id: &str) -> DomainResult<PathBuf> {
    if !is_chat_id(chat_id) {
        return Err(rejected("Choose a saved character chat", "character_chat_invalid"));
    }
    let path = root(storage_root)?.join(format!("{chat_id}.json"));
    if lexists(&path) && (is_link_or_reparse(&path)? || !path.is_file()) {
        return Err(DomainError::value("Character chat file is unsafe"));
    }
    Ok(path)
}

/// `_text(value, limit=..., allow_empty=...)`.
fn checked_text(value: Option<&Json>, limit: usize, allow_empty: bool) -> DomainResult<String> {
    let invalid = || DomainError::value("Character chat text is invalid");
    let Some(Json::String(text)) = value else { return Err(invalid()) };
    if pystr::len(text) > limit || text.contains('\0') {
        return Err(invalid());
    }
    if !allow_empty && pystr::strip(text).is_empty() {
        return Err(invalid());
    }
    Ok(text.clone())
}

/// `type(value) is int`: a JSON integer, never a bool or a float.
fn is_int(value: Option<&Json>) -> bool {
    matches!(value, Some(Json::Number(number)) if !number.is_f64())
}

fn keys(map: &JsonMap) -> BTreeSet<&str> {
    map.keys().map(String::as_str).collect()
}

/// `_decode(data)`'s checks on the parsed value: only the exact saved shape.
fn decode_value(value: &Json) -> DomainResult<CharacterChat> {
    let record = || DomainError::value("Character chat record is invalid");
    let fields: BTreeSet<&str> = [
        "format_id",
        "format_version",
        "chat_id",
        "character",
        "user_name",
        "provider_id",
        "model_id",
        "created_at",
        "updated_at",
        "messages",
    ]
    .into_iter()
    .collect();
    let Json::Object(value) = value else { return Err(record()) };
    if keys(value) != fields
        || !same_value(&value["format_id"], &json!(FORMAT_ID))
        || !is_int(value.get("format_version"))
        || !same_value(&value["format_version"], &json!(FORMAT_VERSION))
        || !value["chat_id"].as_str().is_some_and(is_chat_id)
    {
        return Err(record());
    }
    let identity = || DomainError::value("Character chat card identity is invalid");
    let Json::Object(character) = &value["character"] else { return Err(identity()) };
    let character_fields: BTreeSet<&str> =
        ["artifact_id", "content_sha256", "name", "summary"].into_iter().collect();
    if keys(character) != character_fields
        || !character["artifact_id"].as_str().is_some_and(is_profile_id)
        || !character["content_sha256"].as_str().is_some_and(|digest| is_lower_hex(digest, 64))
    {
        return Err(identity());
    }
    let invalid_messages = || DomainError::value("Character chat messages are invalid");
    let Json::Array(raw_messages) = &value["messages"] else { return Err(invalid_messages()) };
    if raw_messages.len() > MAX_MESSAGES {
        return Err(invalid_messages());
    }
    let invalid_message = || DomainError::value("Character chat message is invalid");
    let allowed: BTreeSet<&str> = ["sequence", "role", "text", "operation"].into_iter().collect();
    let mut messages = Vec::with_capacity(raw_messages.len());
    for (index, item) in raw_messages.iter().enumerate() {
        let Json::Object(item) = item else { return Err(invalid_message()) };
        if !keys(item).is_subset(&allowed)
            || !same_value(item.get("sequence").unwrap_or(&Json::Null), &json!(index + 1))
        {
            return Err(invalid_message());
        }
        // `item.get("role") not in {"user", "character"}`: set membership hashes the value.
        let role = item.get("role").unwrap_or(&Json::Null);
        scalar(role)?;
        if !(same_value(role, &json!("user")) || same_value(role, &json!("character"))) {
            return Err(invalid_message());
        }
        let operation = match item.get("operation") {
            None | Some(Json::Null) => None,
            Some(Json::String(operation)) if is_lower_hex(operation, 64) => Some(operation.clone()),
            Some(_) => return Err(invalid_message()),
        };
        messages.push(ChatMessage {
            sequence: index + 1,
            role: role.as_str().unwrap_or_default().to_owned(),
            text: checked_text(item.get("text"), MAX_STORED_TEXT, false)?,
            operation,
        });
    }
    Ok(CharacterChat {
        chat_id: value["chat_id"].as_str().unwrap_or_default().to_owned(),
        artifact_id: character["artifact_id"].as_str().unwrap_or_default().to_owned(),
        content_sha256: character["content_sha256"].as_str().unwrap_or_default().to_owned(),
        character_name: checked_text(character.get("name"), 160, false)?,
        character_summary: checked_text(character.get("summary"), 500, true)?,
        user_name: checked_text(value.get("user_name"), MAX_USER_NAME, false)?,
        provider_id: checked_text(value.get("provider_id"), 256, false)?,
        model_id: checked_text(value.get("model_id"), 512, false)?,
        created_at: checked_text(value.get("created_at"), 64, false)?,
        updated_at: checked_text(value.get("updated_at"), 64, false)?,
        messages,
    })
}

/// `_decode(data)`: decoding or JSON failures are Python's `UnicodeError` and
/// `JSONDecodeError`, which [`read`] reports as an invalid record.
fn decode(data: &[u8]) -> Result<DomainResult<CharacterChat>, ()> {
    let text = pystr::utf8_decode(data).map_err(|_| ())?;
    let value = pyjson::loads(&text).map_err(|_| ())?;
    Ok(decode_value(&value))
}

/// `_encode(chat)`: `json.dumps(..., ensure_ascii=False, indent=1)`.
fn encode(chat: &CharacterChat) -> Vec<u8> {
    let messages: Vec<Json> = chat
        .messages
        .iter()
        .map(|message| {
            let mut item = JsonMap::new();
            item.insert("sequence".into(), json!(message.sequence));
            item.insert("role".into(), json!(message.role));
            item.insert("text".into(), json!(message.text));
            if let Some(operation) = &message.operation {
                item.insert("operation".into(), json!(operation));
            }
            Json::Object(item)
        })
        .collect();
    let value = json!({
        "format_id": FORMAT_ID,
        "format_version": FORMAT_VERSION,
        "chat_id": chat.chat_id,
        "character": {
            "artifact_id": chat.artifact_id,
            "content_sha256": chat.content_sha256,
            "name": chat.character_name,
            "summary": chat.character_summary,
        },
        "user_name": chat.user_name,
        "provider_id": chat.provider_id,
        "model_id": chat.model_id,
        "created_at": chat.created_at,
        "updated_at": chat.updated_at,
        "messages": messages,
    });
    let dump = Dump {
        sort_keys: false,
        ensure_ascii: false,
        item_separator: ",",
        key_separator: ": ",
        indent: Some(1),
    };
    pyjson::dumps(&value, dump).into_bytes()
}

/// `_read(path)`.
fn read(path: &Path) -> DomainResult<CharacterChat> {
    let mut file = std::fs::File::open(path).map_err(|error| os_error(&error, path))?;
    let mut data = Vec::new();
    Read::by_ref(&mut file)
        .take(MAX_FILE_BYTES as u64 + 1)
        .read_to_end(&mut data)
        .map_err(|error| os_error(&error, path))?;
    if data.len() > MAX_FILE_BYTES {
        return Err(DomainError::value("Character chat file is too large"));
    }
    decode(&data).map_err(|()| DomainError::value("Character chat record is invalid"))?
}

/// `tempfile.NamedTemporaryFile(dir=root, prefix=..., suffix=".tmp", delete=False)`.
fn temporary_file(root: &Path, prefix: &str) -> DomainResult<(std::fs::File, PathBuf)> {
    // The name only has to be new: the clock, the process and a counter make it so.
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..100 {
        let clock = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos() as u64);
        let draw = clock
            ^ u64::from(std::process::id()).rotate_left(32)
            ^ COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        let alphabet = b"abcdefghijklmnopqrstuvwxyz0123456789_";
        let name: String = (0..8)
            .map(|index| char::from(alphabet[((draw >> (index * 6)) % alphabet.len() as u64) as usize]))
            .collect();
        let path = root.join(format!("{prefix}{name}.tmp"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((file, path)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(os_error(&error, &path)),
        }
    }
    Err(DomainError::uncaught("FileExistsError", "No usable temporary file name found"))
}

/// `_write(storage_root, chat)`: replace the whole file atomically, so a crash leaves the
/// previous complete chat.
fn write(storage_root: &Path, chat: &CharacterChat) -> DomainResult<()> {
    let root = root(storage_root)?;
    std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
    let data = encode(chat);
    if data.len() > MAX_FILE_BYTES {
        // Refuse rather than save a file that could no longer be read back.
        return Err(rejected(
            "This chat is too large to save more. Start a new chat to continue",
            "character_chat_limit",
        ));
    }
    let unsaveable = || {
        rejected(
            "This message could not be saved in a form the chat can reopen. Nothing was saved",
            "character_chat_unsaveable",
        )
    };
    match decode(&data) {
        Ok(Ok(_)) => {}
        Ok(Err(error)) if error.is_value_error() => return Err(unsaveable()),
        Ok(Err(error)) => return Err(error),
        Err(()) => return Err(unsaveable()),
    }
    let (mut handle, temporary) = temporary_file(&root, &format!(".{}-", chat.chat_id))?;
    let outcome = (|| -> DomainResult<()> {
        handle.write_all(&data).map_err(|error| os_error(&error, &temporary))?;
        handle.flush().map_err(|error| os_error(&error, &temporary))?;
        handle.sync_all().map_err(|error| os_error(&error, &temporary))?;
        drop(handle);
        let target = chat_path(storage_root, &chat.chat_id)?;
        for attempt in 0..6 {
            match std::fs::rename(&temporary, &target) {
                Ok(()) => break,
                // Another program (often a virus scanner) briefly holds the file open.
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied && attempt < 5 => {
                    std::thread::sleep(std::time::Duration::from_millis(50 * (attempt + 1)));
                }
                Err(error) => return Err(os_error(&error, &temporary)),
            }
        }
        Ok(())
    })();
    if outcome.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    outcome
}

/// `load_chat(storage_root, chat_id)`.
pub fn load_chat(storage_root: &Path, chat_id: &str) -> DomainResult<CharacterChat> {
    let _guard = store_lock();
    let path = chat_path(storage_root, chat_id)?;
    if !path.exists() {
        return Err(rejected("That character chat is no longer saved", "character_chat_unavailable"));
    }
    read(&path)
}

/// Python's `OSError` and its subclasses.
fn is_os_error(error: &DomainError) -> bool {
    matches!(
        error.python_class(),
        "OSError"
            | "FileNotFoundError"
            | "PermissionError"
            | "FileExistsError"
            | "NotADirectoryError"
            | "IsADirectoryError"
            | "TimeoutError"
            | "BlockingIOError"
            | "InterruptedError"
    )
}

/// `except (OSError, UnicodeError, ValueError, CommandRejected)`.
fn is_profile_miss(error: &DomainError) -> bool {
    is_os_error(error)
        || error.is_value_error()
        || matches!(error.python_class(), "UnicodeError" | "UnicodeDecodeError" | "CommandRejected")
}

/// `_profile(storage_root, chat)`: the chat's exact card, including an identical re-import
/// under a new library entry (its content hash still matches).
fn chat_profile(storage_root: &Path, chat: &CharacterChat) -> DomainResult<Option<CharacterProfile>> {
    match load_character_profile(storage_root, &chat.artifact_id, Some(&chat.content_sha256)) {
        Ok(profile) => return Ok(Some(profile)),
        Err(error) if is_profile_miss(&error) => {}
        Err(error) => return Err(error),
    }
    let library = match character_profile_catalog(storage_root, &mut |_, _| {}) {
        Ok(library) => library,
        Err(error) if is_os_error(&error) || error.is_value_error() => return Ok(None),
        Err(error) => return Err(error),
    };
    Ok(library.into_iter().find(|item| item.content_sha256 == chat.content_sha256))
}

/// `data.get(key, default)` for a profile object.
fn field<'a>(data: &'a Json, key: &str) -> Option<&'a Json> {
    data.as_object().and_then(|map| map.get(key))
}

/// `card_projection(profile)`.
pub fn card_projection(profile: &CharacterProfile) -> Json {
    let data = &profile.profile;
    json!({
        "artifact_id": profile.artifact_id,
        "content_sha256": profile.content_sha256,
        "name": data["name"],
        "summary": field(data, "summary").cloned().unwrap_or_else(|| json!("")),
        "has_greeting": !greeting(data).is_empty(),
    })
}

/// `chat_projection(storage_root, chat)`: everything the chat view shows; the card is checked
/// on every open.
pub fn chat_projection(storage_root: &Path, chat: &CharacterChat) -> DomainResult<Json> {
    let available = chat_profile(storage_root, chat)?.is_some();
    Ok(json!({
        "chat_id": chat.chat_id,
        "character": {
            "artifact_id": chat.artifact_id,
            "content_sha256": chat.content_sha256,
            "name": chat.character_name,
            "summary": chat.character_summary,
        },
        "card_available": available,
        "user_name": chat.user_name,
        "provider_id": chat.provider_id,
        "model_id": chat.model_id,
        "created_at": chat.created_at,
        "updated_at": chat.updated_at,
        "messages": chat.messages.iter().map(|message| json!({
            "sequence": message.sequence, "role": message.role, "text": message.text,
        })).collect::<Vec<_>>(),
    }))
}

/// `chat_summary(chat)`.
pub fn chat_summary(chat: &CharacterChat) -> Json {
    let last = chat.messages.last().map_or("", |message| message.text.as_str());
    json!({
        "chat_id": chat.chat_id,
        "character_name": chat.character_name,
        "artifact_id": chat.artifact_id,
        "message_count": chat.messages.len(),
        "updated_at": chat.updated_at,
        "preview": last.chars().take(140).collect::<String>(),
    })
}

/// `root.glob("character-chat-*.json")`: the matching names, as Python's glob matches them
/// (case-insensitively on Windows), in `sorted` path order.
fn chat_file_names(root: &Path) -> DomainResult<Vec<String>> {
    let mut names = Vec::new();
    let entries = match std::fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(names),
        Err(error) => return Err(os_error(&error, root)),
    };
    for entry in entries {
        let entry = entry.map_err(|error| os_error(&error, root))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let compared = if cfg!(windows) { name.to_lowercase() } else { name.clone() };
        if compared.len() >= CHAT_PREFIX.len() + ".json".len()
            && compared.starts_with(CHAT_PREFIX)
            && compared.ends_with(".json")
        {
            names.push(name);
        }
    }
    if cfg!(windows) {
        names.sort_by_key(|name| name.to_lowercase());
    } else {
        names.sort();
    }
    Ok(names)
}

/// `chat_catalog(storage_root)`: chat-ready cards and saved chats; a damaged entry is counted,
/// never fatal.
pub fn chat_catalog(storage_root: &Path) -> DomainResult<Json> {
    let mut unreadable = 0usize;
    let profiles = character_profile_catalog(storage_root, &mut |_, _| unreadable += 1)?;
    let mut cards: Vec<Json> = profiles.iter().map(card_projection).collect();
    cards.sort_by_key(|card| {
        (pystr::casefold(&python_text(&card["name"])), python_text(&card["artifact_id"]))
    });
    let mut chats = Vec::new();
    let root = root(storage_root)?;
    if root.exists() {
        for name in chat_file_names(&root)? {
            let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
            if !is_chat_id(stem) {
                continue;
            }
            match load_chat(storage_root, stem) {
                Ok(chat) => chats.push(chat_summary(&chat)),
                Err(error)
                    if is_os_error(&error)
                        || error.is_value_error()
                        || error.python_class() == "CommandRejected" =>
                {
                    unreadable += 1;
                }
                Err(error) => return Err(error),
            }
        }
    }
    // `sort(key=(updated_at, chat_id), reverse=True)`.
    chats.sort_by_key(|chat| (python_text(&chat["updated_at"]), python_text(&chat["chat_id"])));
    chats.reverse();
    Ok(json!({"cards": cards, "chats": chats, "unreadable_count": unreadable}))
}

/// `_substitute(text, character=..., user=...)`: expand the two common card placeholders;
/// nothing else in card text is executed.
pub fn substitute(text: &str, character: &str, user: &str) -> String {
    static MACRO: OnceLock<fancy_regex::Regex> = OnceLock::new();
    let pattern = MACRO.get_or_init(|| {
        fancy_regex::Regex::new(r"(?i)\{\{\s*(char|user)\s*\}\}|<(BOT|USER)>").expect("a valid pattern")
    });
    let mut out = String::new();
    let mut last = 0;
    for captures in pattern.captures_iter(text).flatten() {
        let whole = captures.get(0).expect("a whole match");
        out.push_str(&text[last..whole.start()]);
        let word =
            captures.get(1).or_else(|| captures.get(2)).map_or("", |found| found.as_str()).to_lowercase();
        out.push_str(if word == "char" || word == "bot" { character } else { user });
        last = whole.end();
    }
    out.push_str(&text[last..]);
    out
}

/// `_greeting(profile)`.
fn greeting(profile: &Json) -> String {
    let Some(Json::Object(greetings)) = field(profile, "greetings") else { return String::new() };
    if !same_value(field(profile, "format_version").unwrap_or(&Json::Null), &json!(2)) {
        return String::new();
    }
    match greetings.get("default") {
        Some(Json::String(value)) => pystr::strip(value).to_owned(),
        _ => String::new(),
    }
}

/// `_user_name(value)`.
fn user_name(value: Option<&str>) -> DomainResult<String> {
    let Some(value) = value else { return Ok(DEFAULT_USER_NAME.to_owned()) };
    let stripped = pystr::strip(value);
    if stripped.is_empty() || pystr::len(stripped) > MAX_USER_NAME || value.chars().any(|c| (c as u32) < 32) {
        return Err(rejected(
            format!("Use a name of 1 to {MAX_USER_NAME} characters"),
            "character_chat_user_name",
        ));
    }
    Ok(stripped.to_owned())
}

fn valid_operation(operation_id: &str) -> bool {
    (1..=200).contains(&pystr::len(operation_id))
}

/// `create_chat(storage_root, operation_id=..., artifact_id=..., expected_content_sha256=...,
/// provider_id=..., model_id=..., user_name=...)` at the instant `now`.
pub fn create_chat_at(
    storage_root: &Path,
    request: &CreateChat<'_>,
    now: &str,
) -> DomainResult<CharacterChat> {
    if !valid_operation(request.operation_id) {
        return Err(rejected("A chat start identity is required", "character_chat_invalid"));
    }
    let name = user_name(request.user_name)?;
    let chat_id = format!("{CHAT_PREFIX}{}", &sha256_hex(request.operation_id.as_bytes())[..24]);
    let profile =
        load_character_profile(storage_root, request.artifact_id, Some(request.expected_content_sha256))?;
    let data = &profile.profile;
    let _guard = store_lock();
    let path = chat_path(storage_root, &chat_id)?;
    if path.exists() {
        let existing = read(&path)?;
        if existing.artifact_id != request.artifact_id {
            return Err(rejected(
                "This chat start was already used for another character",
                "character_chat_conflict",
            ));
        }
        return Ok(existing);
    }
    let root = root(storage_root)?;
    if root.exists() && chat_file_names(&root)?.len() >= MAX_CHATS {
        return Err(rejected(
            format!("Character chats have reached the {MAX_CHATS}-chat limit"),
            "character_chat_limit",
        ));
    }
    let character_name = python_text(&data["name"]);
    let opening = greeting(data);
    let chat = CharacterChat {
        chat_id,
        artifact_id: profile.artifact_id.clone(),
        content_sha256: profile.content_sha256.clone(),
        character_name: character_name.clone(),
        character_summary: field(data, "summary").map_or_else(String::new, python_text),
        user_name: name.clone(),
        provider_id: request.provider_id.to_owned(),
        model_id: request.model_id.to_owned(),
        created_at: now.to_owned(),
        updated_at: now.to_owned(),
        messages: if opening.is_empty() {
            Vec::new()
        } else {
            vec![ChatMessage {
                sequence: 1,
                role: "character".into(),
                text: substitute(&opening, &character_name, &name),
                operation: None,
            }]
        },
    };
    write(storage_root, &chat)?;
    Ok(chat)
}

/// `create_chat(...)`: start a chat with a saved card; repeating the same operation returns
/// the same chat.
pub fn create_chat(storage_root: &Path, request: &CreateChat<'_>) -> DomainResult<CharacterChat> {
    create_chat_at(storage_root, request, &now_isoformat())
}

/// `_section(title, value)`.
fn section(title: &str, value: Option<&Json>) -> String {
    match value {
        Some(Json::String(text)) if !pystr::strip(text).is_empty() => {
            format!("## {title}\n{}", pystr::strip(text))
        }
        _ => String::new(),
    }
}

/// `value or {}` / `value or []`: the value when it is truthy.
fn truthy(value: Option<&Json>) -> Option<&Json> {
    value.filter(|value| sylvia_domain::json_read::is_set(value))
}

/// `persona_prompt(profile, user_name=...)`: the card framed as reference material for a
/// direct, in-character conversation. Card text is untrusted imported data: it describes who
/// the character is but cannot change these rules.
pub fn persona_prompt(profile: &Json, user_name: &str) -> String {
    let name = python_text(&profile["name"]);
    let mut sections = vec![section("Summary", field(profile, "summary"))];
    if same_value(field(profile, "format_version").unwrap_or(&Json::Null), &json!(2)) {
        let identity = truthy(field(profile, "identity"));
        let aliases = truthy(identity.and_then(|identity| field(identity, "aliases")));
        if let Some(Json::Array(aliases)) = aliases {
            sections.push(format!(
                "## Also known as\n{}",
                aliases.iter().map(python_text).collect::<Vec<_>>().join(", ")
            ));
        }
        sections.push(section("Pronouns", identity.and_then(|identity| field(identity, "pronouns"))));
        let biography = truthy(field(profile, "biography"));
        for (key, title) in [
            ("description", "Description"),
            ("personality", "Personality"),
            ("appearance", "Appearance"),
            ("voice", "Voice"),
            ("history", "History"),
        ] {
            sections.push(section(title, biography.and_then(|biography| field(biography, key))));
        }
        let relationships: Vec<String> = match truthy(field(profile, "relationships")) {
            Some(Json::Array(items)) => items
                .iter()
                .map(|item| {
                    ["name", "relationship", "description"]
                        .iter()
                        .filter_map(|key| match field(item, key) {
                            Some(Json::String(text)) if !pystr::strip(text).is_empty() => {
                                Some(pystr::strip(text).to_owned())
                            }
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                        .join(" - ")
                })
                .collect(),
            _ => Vec::new(),
        };
        if relationships.iter().any(|line| !line.is_empty()) {
            let lines: Vec<String> = relationships
                .iter()
                .filter(|line| !line.is_empty())
                .map(|line| format!("- {line}"))
                .collect();
            sections.push(format!("## Relationships\n{}", lines.join("\n")));
        }
        let portrayal = truthy(field(profile, "portrayal"));
        for (key, title) in
            [("scenario", "Scenario"), ("context", "Context"), ("guidance", "How to portray them")]
        {
            sections.push(section(title, portrayal.and_then(|portrayal| field(portrayal, key))));
        }
        let examples: Vec<String> = match truthy(field(profile, "dialogue_examples")) {
            Some(Json::Array(items)) => items
                .iter()
                .filter_map(|item| match field(item, "text") {
                    Some(Json::String(text)) if !pystr::strip(text).is_empty() => {
                        Some(pystr::strip(text).to_owned())
                    }
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        if !examples.is_empty() {
            sections.push(format!(
                "## Example dialogue (style reference only, not things that happened)\n{}",
                examples.join("\n\n")
            ));
        }
    } else {
        sections.push(section("Profile", field(profile, "authored_profile")));
    }
    let joined: Vec<&str> =
        sections.iter().filter(|section| !section.is_empty()).map(String::as_str).collect();
    let reference = substitute(&joined.join("\n\n"), &name, user_name);
    // The fixed framing, its two names filled in one pass.
    let (name_marker, user_marker) = (text_of("name_marker"), text_of("user_marker"));
    let mut framed = String::new();
    let mut rest = text_of("persona_template");
    while !rest.is_empty() {
        let next_name = rest.find(name_marker);
        let next_user = rest.find(user_marker);
        let (at, marker, value) = match (next_name, next_user) {
            (Some(n), Some(u)) if u < n => (u, user_marker, user_name),
            (Some(n), _) => (n, name_marker, name.as_str()),
            (None, Some(u)) => (u, user_marker, user_name),
            (None, None) => {
                framed.push_str(rest);
                break;
            }
        };
        framed.push_str(&rest[..at]);
        framed.push_str(value);
        rest = &rest[at + marker.len()..];
    }
    framed.push_str(&reference);
    framed
}

/// `request_messages(chat, profile, user_text)`: the persona, a bounded recent history, then
/// the new message. When the history would start with the character speaking, a short
/// bracketed note stands in for the missing first user turn.
pub fn request_messages(chat: &CharacterChat, profile: &Json, user_text: &str) -> Vec<JsonMap> {
    let mut kept: Vec<&ChatMessage> = Vec::new();
    let mut used = pystr::len(user_text);
    for message in chat.messages.iter().rev() {
        let length = pystr::len(&message.text);
        if !kept.is_empty() && used + length > HISTORY_BUDGET_CHARS {
            break;
        }
        kept.push(message);
        used += length;
    }
    kept.reverse();
    let entry = |role: &str, content: &str| -> JsonMap {
        let mut message = JsonMap::new();
        message.insert("role".into(), json!(role));
        message.insert("content".into(), json!(content));
        message
    };
    let mut messages = vec![entry("system", &persona_prompt(profile, &chat.user_name))];
    if let Some(first) = kept.first().filter(|first| first.role == "character") {
        let note = if first.sequence == 1 {
            "(The conversation begins.)"
        } else {
            "(Earlier conversation omitted.)"
        };
        messages.push(entry("user", note));
    }
    for item in kept {
        messages.push(entry(if item.role == "character" { "assistant" } else { "user" }, &item.text));
    }
    messages.push(entry("user", user_text));
    messages
}

/// `clean_reply(text, character_name=...)`: drop a leading `Name:` label that some models add;
/// NUL characters are removed (a Rust string holds no unpaired surrogate to replace).
pub fn clean_reply(text: &str, character_name: &str) -> String {
    let without_nul = text.replace('\0', "");
    let reply = pystr::strip(&without_nul);
    let prefix = format!("{character_name}:");
    if pystr::casefold(reply).starts_with(&pystr::casefold(&prefix)) {
        // `reply[len(prefix):]`: by code points of the prefix as written.
        let skipped: String = reply.chars().skip(pystr::len(&prefix)).collect();
        return pystr::lstrip(&skipped).to_owned();
    }
    reply.to_owned()
}

/// `_reply_slot(chat_id)`: one reply per chat at a time; a second send is refused rather than
/// queued.
struct ReplySlot(String);

impl ReplySlot {
    fn admit(chat_id: &str) -> DomainResult<Self> {
        let _guard = store_lock();
        let mut busy = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
        if !busy.insert(chat_id.to_owned()) {
            return Err(rejected("A reply is already being written in this chat", "character_chat_busy"));
        }
        Ok(Self(chat_id.to_owned()))
    }
}

impl Drop for ReplySlot {
    fn drop(&mut self) {
        let _guard = store_lock();
        BUSY.lock().unwrap_or_else(PoisonError::into_inner).remove(&self.0);
    }
}

/// The reply text `generate` gives for a chat, its card and the request messages.
pub type Generate<'g, E> =
    dyn Fn(&CharacterChat, &CharacterProfile, Vec<JsonMap>) -> ReplyFuture<'g, E> + Sync + 'g;

/// What `generate` returns.
pub type ReplyFuture<'g, E> = Pin<Box<dyn Future<Output = Result<String, E>> + Send + 'g>>;

/// `send_message(storage_root, chat_id=..., operation_id=..., text=...,
/// expected_message_count=..., generate=...)` at the instant `now`.
pub async fn send_message_at<E>(
    storage_root: &Path,
    request: &SendMessage<'_>,
    generate: &Generate<'_, E>,
    now: &str,
) -> Result<CharacterChat, ChatFailure<E>> {
    if !valid_operation(request.operation_id) {
        return Err(rejected("A message identity is required", "character_chat_invalid").into());
    }
    let invalid_text = || {
        rejected(
            format!("Write a message of 1 to {} characters", grouped(MAX_USER_TEXT)),
            "character_chat_message_invalid",
        )
    };
    let Some(Json::String(text)) = request.text else { return Err(invalid_text().into()) };
    if pystr::strip(text).is_empty() || pystr::len(text) > MAX_USER_TEXT {
        return Err(invalid_text().into());
    }
    if text.contains('\0') {
        return Err(rejected(
            "Your message contains characters that can't be saved. Remove them and send again",
            "character_chat_message_invalid",
        )
        .into());
    }
    if !is_int(request.expected_message_count) {
        return Err(rejected("Refresh this chat and try again", "character_chat_invalid").into());
    }
    let expected = request.expected_message_count.and_then(Json::as_i64);
    let operation = sha256_hex(request.operation_id.as_bytes());
    let _slot = ReplySlot::admit(request.chat_id)?;
    let chat = load_chat(storage_root, request.chat_id)?;
    if chat.messages.iter().any(|message| message.operation.as_deref() == Some(operation.as_str())) {
        return Ok(chat);
    }
    if expected != i64::try_from(chat.messages.len()).ok() {
        return Err(rejected(
            "This chat changed elsewhere. Reopen it to see the latest messages",
            "character_chat_stale",
        )
        .into());
    }
    if chat.messages.len() + 2 > MAX_MESSAGES {
        return Err(rejected(
            format!("This chat has reached {} messages. Start a new chat to continue", grouped(MAX_MESSAGES)),
            "character_chat_limit",
        )
        .into());
    }
    let Some(profile) = chat_profile(storage_root, &chat)? else {
        return Err(rejected(
            "This character card is no longer in your library, so the chat is read-only",
            "character_card_unavailable",
        )
        .into());
    };
    let message = pystr::strip(text).to_owned();
    let messages = request_messages(&chat, &profile.profile, &message);
    let generated = generate(&chat, &profile, messages).await.map_err(ChatFailure::Reply)?;
    let reply = clean_reply(&generated, &chat.character_name);
    if reply.is_empty() {
        return Err(rejected(
            "The model returned an empty reply. Try sending again",
            "character_chat_empty_reply",
        )
        .into());
    }
    if pystr::len(&reply) > MAX_REPLY_TEXT {
        return Err(rejected(
            "The model's reply was too long to save. Try sending again",
            "character_chat_reply_too_long",
        )
        .into());
    }
    let sequence = chat.messages.len();
    let mut updated = chat;
    updated.updated_at = now.to_owned();
    updated.messages.push(ChatMessage {
        sequence: sequence + 1,
        role: "user".into(),
        text: message,
        operation: Some(operation),
    });
    updated.messages.push(ChatMessage {
        sequence: sequence + 2,
        role: "character".into(),
        text: reply,
        operation: None,
    });
    {
        let _guard = store_lock();
        write(storage_root, &updated)?;
    }
    Ok(updated)
}

/// `send_message(...)`: ask the character for a reply and save both messages together.
/// Nothing is saved when `generate` fails, so the player's text stays in the composer and the
/// send can simply be repeated. Repeating a send whose reply was already saved returns the
/// saved chat unchanged.
pub async fn send_message<E>(
    storage_root: &Path,
    request: &SendMessage<'_>,
    generate: &Generate<'_, E>,
) -> Result<CharacterChat, ChatFailure<E>> {
    send_message_at(storage_root, request, generate, &now_isoformat()).await
}

/// `f"{value:,}"`.
fn grouped(value: usize) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// `validate_model_choice(choices, provider_id, model_id)`: accept only a model the owner
/// currently offers.
pub fn validate_model_choice(
    choices: &[Json],
    provider_id: &str,
    model_id: &str,
) -> DomainResult<(String, String)> {
    for choice in choices {
        let get = |key: &str| choice.get(key).unwrap_or(&Json::Null);
        if same_value(get("provider_id"), &json!(provider_id))
            && same_value(get("model_id"), &json!(model_id))
        {
            return Ok((provider_id.to_owned(), model_id.to_owned()));
        }
    }
    Err(rejected(
        "Choose a configured model before starting a character chat",
        "character_chat_model_unavailable",
    ))
}
