//! A chat another app exported, one message on each line, read into messages a player can read again.
//!
//! [`read_chat`] reads SillyTavern's file and Marinara Engine's. From the first line come the names and
//! nothing else, and from a message its text, who said it and whether it was hidden: both keep settings
//! beside those, and settings can hold keys.

use crate::card_file::{size_text, MAX_CARD_BYTES};
use crate::card_shape::SHORT_TEXT;
use crate::character_chat::grouped;
use crate::character_profiles::parse_json_within;
use crate::import_secrets::cleaned_text;
use crate::lorebook::Names;
use std::borrow::Cow;
use std::sync::OnceLock;
use sylvia_base::{text, Json};
use sylvia_domain::{DomainError, DomainResult};

/// Messages one chat may hold.
pub const MAX_MESSAGES: usize = 20_000;

/// Who a message is from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voice {
    Player,
    Character,
    Narrator,
    /// The player's own comment, or something the app itself said.
    Note,
}

/// One message, as it stood in the chat.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Message {
    pub voice: Voice,
    pub name: String,
    pub text: String,
    /// Whether the player had hidden it from the model.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

impl Message {
    /// Whether it is part of the story a model may be given.
    pub fn is_story(&self) -> bool {
        !self.hidden && self.voice != Voice::Note
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chat {
    /// The player's name in it, blank when it has none.
    pub player: String,
    /// The characters who speak in it, in the order they first do.
    pub characters: Vec<String>,
    pub messages: Vec<Message>,
}

/// A chat read from a file, and what stayed behind.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ReadChat {
    pub chat: Chat,
    /// Replies the player had not chosen.
    pub other_versions: usize,
    pub attachments: usize,
    /// The numbers of the lines that couldn't be read, the first line being 1.
    pub damaged_lines: Vec<usize>,
    pub key_removed: bool,
}

fn refused(message: impl Into<String>) -> DomainError {
    DomainError::value(message)
}

/// The lines of a file that hold something, each with its number.
fn lines(source: &[u8]) -> impl Iterator<Item = (usize, &[u8])> {
    let source = source.strip_prefix(b"\xef\xbb\xbf").unwrap_or(source);
    let numbered = source.split(|byte| *byte == b'\n').zip(1..);
    numbered.map(|(line, number)| (number, line.trim_ascii())).filter(|(_, line)| !line.is_empty())
}

fn parsed(line: &[u8]) -> Option<Json> {
    parse_json_within(line, MAX_CARD_BYTES).ok().filter(Json::is_object)
}

/// The first line of a chat's file, which says whose chat it is.
fn header(source: &[u8]) -> Option<Json> {
    let first = parsed(lines(source).next()?.1)?;
    let names = first.get("user_name").is_some() && first.get("character_name").is_some();
    (first.get("mes").is_none() && (names || first.get("chat_metadata").is_some())).then_some(first)
}

/// Whether `source` is a chat's file, by its first line.
pub fn is_chat(source: &[u8]) -> bool {
    header(source).is_some()
}

/// A name in the first line. `unused` is what SillyTavern writes there now.
fn header_name<'a>(header: &'a Json, key: &str) -> Option<&'a str> {
    named(text::strip(header.get(key)?.as_str()?)).filter(|name| *name != "unused")
}

fn named(name: &str) -> Option<&str> {
    (!name.is_empty()).then_some(name)
}

/// A flag the apps write as `true`, as text, or leave blank.
fn is_set(value: Option<&Json>) -> bool {
    value.is_some_and(|value| value.as_bool().unwrap_or_else(|| value.as_str() == Some("true")))
}

/// Pictures written into a message as text.
fn drawn_pictures() -> &'static regex::Regex {
    static PICTURES: OnceLock<regex::Regex> = OnceLock::new();
    PICTURES.get_or_init(|| regex::Regex::new(r"!\[[^\]]*\]\(\s*data:[^)]*\)").expect("a valid pattern"))
}

/// The pictures and files beside a message.
fn attachments(extra: &Json) -> usize {
    let listed = ["media", "files", "attachments"].iter().filter_map(|key| extra.get(key)?.as_array());
    let single = ["image", "video", "file"].iter().filter(|key| {
        extra.get(key).is_some_and(|one| one.is_object() || one.as_str().is_some_and(|text| !text.is_empty()))
    });
    listed.map(Vec::len).sum::<usize>() + single.count()
}

/// Who `line` is from. Marinara Engine says it in `role`, SillyTavern in `is_user` and `extra.type`.
fn voice(line: &Json, extra: &Json) -> Voice {
    let kind = |value: Option<&Json>| value.and_then(Json::as_str).map(str::to_owned).unwrap_or_default();
    match (kind(line.get("role")).as_str(), kind(extra.get("type")).as_str()) {
        ("narrator", _) | (_, "narrator") => Voice::Narrator,
        ("user", _) => Voice::Player,
        ("system", _) => Voice::Note,
        ("assistant", _) => Voice::Character,
        _ if extra.get("tool_invocations").is_some_and(Json::is_array) => Voice::Note,
        (_, "" | "assistant_message") if is_set(line.get("is_user")) => Voice::Player,
        (_, "" | "assistant_message") => Voice::Character,
        // A comment, or one of the app's own cards.
        _ => Voice::Note,
    }
}

/// The version of a message the player had chosen, and how many others it has.
fn chosen(line: &Json) -> (Option<&str>, usize) {
    let versions = line.get("swipes").and_then(Json::as_array).map(Vec::as_slice).unwrap_or_default();
    let shown = line.get("mes").and_then(Json::as_str);
    let picked = || {
        let index = line.get("swipe_id").and_then(Json::as_u64).unwrap_or(0);
        versions.get(usize::try_from(index).ok()?)?.as_str()
    };
    (shown.filter(|shown| !shown.is_empty()).or_else(picked).or(shown), versions.len().saturating_sub(1))
}

impl ReadChat {
    /// `text` without the keys in it.
    fn without_keys<'a>(&mut self, text: &'a str) -> Cow<'a, str> {
        match cleaned_text(text) {
            Some(cleaned) => {
                self.key_removed = true;
                Cow::Owned(cleaned)
            }
            None => Cow::Borrowed(text),
        }
    }

    /// One line's message added, unless it is blank. Whether it could be read.
    fn add(&mut self, line: &[u8]) -> bool {
        let Some(line) = parsed(line) else { return false };
        let (Some(shown), other_versions) = chosen(&line) else { return false };
        if shown.contains('\0') {
            return false;
        }
        let extra = line.get("extra").unwrap_or(&Json::Null);
        self.other_versions += other_versions;
        self.attachments += attachments(extra) + drawn_pictures().find_iter(shown).count();
        let shown = drawn_pictures().replace_all(shown, "");
        if text::strip(&shown).is_empty() {
            return true;
        }
        let voice = voice(&line, extra);
        let marked = voice != Voice::Note && is_set(line.get("is_system"));
        let hidden = marked || is_set(extra.get("hiddenFromAI")) || is_set(extra.get("hiddenFromUser"));
        let name = line.get("name").and_then(Json::as_str).unwrap_or_default();
        let name = text::strip(&self.without_keys(name)).chars().take(SHORT_TEXT).collect::<String>();
        let text = self.without_keys(&shown).into_owned();
        self.chat.messages.push(Message { voice, name, text, hidden });
        true
    }

    /// Everyone given their name: the player where the app only says "User", and whoever the text calls
    /// `{{user}}` and `{{char}}`.
    fn name_everyone(&mut self, player: Option<&str>, character: Option<&str>) {
        let messages = &mut self.chat.messages;
        let first = |voice: Voice| {
            let mut names =
                messages.iter().filter(|message| message.voice == voice && !message.name.is_empty());
            names.next().map(|message| message.name.clone())
        };
        let said = first(Voice::Player);
        let player = player.map(str::to_owned).or(said).unwrap_or_default();
        let character = character.map(str::to_owned).or_else(|| first(Voice::Character)).unwrap_or_default();
        for message in messages.iter_mut() {
            if message.voice == Voice::Player && matches!(message.name.as_str(), "" | "User") {
                message.name.clone_from(&player);
            }
            if message.voice == Voice::Character {
                if message.name.is_empty() {
                    message.name.clone_from(&character);
                }
                if !message.name.is_empty() && !self.chat.characters.contains(&message.name) {
                    self.chat.characters.push(message.name.clone());
                }
            }
            // In a group, a character's own line means that character.
            let speaker = if message.voice == Voice::Character { &message.name } else { &character };
            let names = Names { player: named(&player), character: named(speaker) };
            message.text = names.fill(&message.text);
        }
        self.chat.player = player;
    }
}

/// The chat in `source`, or `None` when the file is something else.
pub fn read_chat(source: &[u8]) -> DomainResult<Option<ReadChat>> {
    let Some(header) = header(source) else { return Ok(None) };
    if source.len() > MAX_CARD_BYTES {
        return Err(refused(format!(
            "This chat is {}, and Sylvia reads up to {}. Export a part of it from its app.",
            size_text(source.len()),
            size_text(MAX_CARD_BYTES)
        )));
    }
    let count = lines(source).count() - 1;
    if count > MAX_MESSAGES {
        return Err(refused(format!(
            "This chat has {} messages, and Sylvia reads up to {}. Export a part of it from its app.",
            grouped(count),
            grouped(MAX_MESSAGES)
        )));
    }
    let mut read = ReadChat::default();
    for (number, line) in lines(source).skip(1) {
        if !read.add(line) {
            read.damaged_lines.push(number);
        }
    }
    if read.chat.messages.is_empty() {
        return Err(refused("This chat has no message that can be read. Export it again from its app."));
    }
    let mut name = |key: &str| header_name(&header, key).map(|name| read.without_keys(name).into_owned());
    let (player, character) = (name("user_name"), name("character_name"));
    read.name_everyone(player.as_deref(), character.as_deref());
    Ok(Some(read))
}
