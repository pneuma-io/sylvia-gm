//! Many files at once, from a folder or the player's choice: read into a list the player reviews,
//! held as read until they decide, then saved one by one.
//!
//! - [`ImportReviews::open`]: the files listed, those in a ZIP too, and counted against the limits. None
//!   is read yet.
//! - [`ImportReviews::read_on`]: the next few read, by the reader a single file goes through.
//! - [`ImportReviews::list_folder`] and [`ImportReviews::receive`]: the same for a folder chosen in a
//!   browser, which sends its names first and then only the files the review wants.
//! - [`ImportReviews::save`]: one item saved from the held copy, so what the player reviewed is what
//!   comes in, whatever has happened to their file since.
//! - [`ImportReviews::close`]: the held copies removed. The next start removes what a killed app left.
//!
//! The player's files are only ever read. A file of keys is never opened, and nothing of a file that
//! isn't a character, a persona, a lorebook or a chat is kept, returned or logged.

use crate::card_file::{size_text, MAX_CARD_BYTES, PICTURE_ONLY};
use crate::card_shape::{
    saved_name, MARINARA_CHARACTER, MARINARA_PERSONA, NOT_A_CHARACTER, NO_NAME, SILLYTAVERN_PERSONA,
};
use crate::character_card_import::{
    confirmation, is_hex64, lexists, preview_characters, preview_item, preview_reply, read_capped,
    save_decided, save_named_lorebook, write_synced, CardPreview, Decided, HELD, KEY_LEFT_OUT,
};
use crate::character_chat::grouped;
use crate::character_profiles::is_saved_by;
use crate::chat_file::{read_chat, Message, Voice};
use crate::chat_library::{self, save_chat};
use crate::import_zip::{extension, places, Place, Zip, SILLYTAVERN_PARTS};
use crate::lorebook_library::{is_saved_from, preview_lorebook};
use crate::plan_bundle::TemporaryDirectory;
use crate::reusable_library_deletion::is_link_or_reparse;
use crate::workspace_files::os_error;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::{DomainError, DomainResult};

/// Files one review reads, and their size together.
pub const MAX_FILES: usize = 2_000;
const MAX_TOTAL_BYTES: u64 = 1024 * 1024 * 1024;
/// The most entries looked at while listing a folder, and how deep.
const MAX_LISTED: usize = 100_000;
const MAX_DEPTH: usize = 16;
/// What a chat's row shows of it: its first messages, and the numbers of the first damaged lines.
const SHOWN_MESSAGES: usize = 4;
const SHOWN_CHARACTERS: usize = 400;
const SHOWN_LINES: usize = 20;
/// Free space left untouched by the held copies.
const SPARE_BYTES: u64 = 200 * 1024 * 1024;
/// How much one [`ImportReviews::read_on`] reads before it answers.
const BATCH_FILES: usize = 20;
const BATCH_BYTES: usize = 16 * 1024 * 1024;

/// Files that hold an app's keys, wherever they are, and what a player who chose one is told.
const KEY_FILES: [(&str, &str); 2] = [
    ("secrets.json", "Sylvia never opens this file: an app keeps your keys in it."),
    (
        "settings.json",
        "Sylvia never opens this file, because it can hold keys. For your personas, open Persona Management in \
         SillyTavern and choose Backup, then choose that file.",
    ),
];
const NOTHING_TO_BRING_IN: &str =
    "There is no character, persona, lorebook or chat in this file. Export it again from its app.";
const CLOSED: &str = "This list is closed. Choose the files again.";
const TOO_LARGE_TO_SEND: &str = "This file is too large to send from a browser.";
const ZIP_TOO_LARGE_TO_SEND: &str =
    "This ZIP is too large to send from a browser. Unpack it and choose the folder.";

fn refused(message: impl Into<String>) -> DomainError {
    DomainError::value(message)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn too_many() -> DomainError {
    refused(format!(
        "This folder holds more than {} files and folders. Choose the one your characters are in.",
        grouped(MAX_LISTED)
    ))
}

/// Where a file's bytes are.
enum Source {
    /// At its own path.
    Disk,
    /// In a ZIP, by its number there.
    Zip(Arc<Zip>, usize),
    /// In the copy a browser sent.
    Sent(PathBuf),
}

/// What a held copy is, which says how it is saved.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Characters,
    Lorebook,
    Chat,
}

/// One file to read.
struct Found {
    /// Its path, or its name inside its ZIP or the browser's folder.
    path: PathBuf,
    size: u64,
    source: Source,
    /// Whether the player chose this very file: it then always gets an answer of its own.
    chosen: bool,
    /// Whether it is in SillyTavern's own data folder.
    sillytavern: bool,
}

impl Found {
    /// Whether it is one of the chats beside the characters in SillyTavern's own folder.
    fn is_side_chat(&self) -> bool {
        self.sillytavern && extension(&self.path) == "jsonl"
    }
}

/// What a review has seen, in numbers a player can read.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize)]
struct Counts {
    /// Files that are something else. None of them was kept.
    left_alone: usize,
    /// Pictures with no character in them.
    pictures: usize,
    /// ZIPs inside another ZIP, which aren't opened.
    archives: usize,
    /// Files with the same content as one already in the list.
    copies: usize,
    /// Chats in SillyTavern's own data folder that don't fit in one review.
    chats: usize,
    /// Whether SillyTavern's own data folder was among them, whose personas are in its settings file.
    sillytavern: bool,
}

#[derive(Default)]
struct Listing {
    files: Vec<Found>,
    /// The files and bytes of the same review listed before.
    before: (usize, u64),
    unread: Vec<Json>,
    counts: Counts,
    looked_at: usize,
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn key_file(name: &str) -> Option<&'static str> {
    KEY_FILES.iter().find(|(key_file, _)| name.eq_ignore_ascii_case(key_file)).map(|(_, why)| *why)
}

/// Whether a file is of a kind a review reads, by its name. A file of keys isn't.
fn readable(path: &Path) -> bool {
    matches!(extension(path).as_str(), "json" | "jsonl" | "png") && key_file(&file_name(path)).is_none()
}

fn unread(path: &Path, reason: &str) -> Json {
    serde_json::json!({"file": file_name(path), "reason": reason})
}

/// Whether `folder` is one of SillyTavern's data folders, by the folders in it.
fn is_sillytavern_data(folder: &Path) -> bool {
    ["characters", "worlds", "chats"].iter().all(|name| folder.join(name).is_dir())
}

impl Listing {
    /// A file the player chose by itself: one that can't be read says why.
    fn add_chosen(&mut self, path: PathBuf) {
        let reason = if is_link_or_reparse(&path).unwrap_or(true) || !path.is_file() {
            "This is a link, or it is no longer there. Choose the file itself."
        } else if let Some(reason) = key_file(&file_name(&path)) {
            reason
        } else if extension(&path) == "zip" {
            return self.add_zip(&path, true);
        } else if !readable(&path) {
            "Sylvia reads .json, .jsonl, .png and .zip files. Export it again from its app as one of those."
        } else {
            let size = std::fs::metadata(&path).map_or(0, |found| found.len());
            self.files.push(Found { path, size, source: Source::Disk, chosen: true, sillytavern: false });
            return;
        };
        self.unread.push(unread(&path, reason));
    }

    /// What a ZIP holds, by the rules a folder goes through. One that can't be read says why.
    fn add_zip(&mut self, path: &Path, chosen: bool) {
        let zip = match Zip::open(path, MAX_LISTED) {
            Ok(zip) => Arc::new(zip),
            Err(error) => return self.unread.push(unread(path, error.message())),
        };
        let before = self.files.len();
        let places = places(zip.files().iter().map(|file| file.filename.as_str()));
        for (index, (file, place)) in zip.files().iter().zip(places).enumerate() {
            let inside = PathBuf::from(&file.filename);
            let sillytavern = place == Place::SillyTavern;
            self.counts.sillytavern |= sillytavern;
            if file.is_dir() {
                continue;
            }
            if place == Place::Aside {
                self.counts.left_alone += 1;
            } else if extension(&inside) == "zip" {
                self.counts.archives += 1;
            } else if readable(&inside) {
                let source = Source::Zip(Arc::clone(&zip), index);
                self.files.push(Found {
                    path: inside,
                    size: file.file_size,
                    source,
                    chosen: false,
                    sillytavern,
                });
            } else {
                self.counts.left_alone += 1;
            }
        }
        if chosen && self.files.len() == before {
            self.unread.push(unread(path, "There is no character, persona, lorebook or chat in this ZIP."));
        }
    }

    /// Everything in `folder` and the folders in it. No link is followed.
    fn add_folder(&mut self, folder: &Path, depth: usize) -> DomainResult<()> {
        if is_sillytavern_data(folder) {
            self.counts.sillytavern = true;
            for (part, deeper, kinds) in SILLYTAVERN_PARTS {
                let part = folder.join(part);
                if is_link_or_reparse(&part).unwrap_or(true) {
                    continue;
                }
                let inner = self.add_entries(&part, Some(kinds))?;
                for inner in inner.iter().take_while(|_| deeper > 0) {
                    self.add_entries(inner, Some(kinds))?;
                }
            }
            return Ok(());
        }
        // SillyTavern's program folder comes with example characters and thousands of files of its own.
        let data = folder.join("data");
        if folder.join("server.js").is_file() && data.is_dir() && !is_link_or_reparse(&data).unwrap_or(true) {
            return self.add_folder(&data, depth + 1);
        }
        for inner in self.add_entries(folder, None)? {
            if depth < MAX_DEPTH {
                self.add_folder(&inner, depth + 1)?;
            }
        }
        Ok(())
    }

    /// The files right in `folder` added, and the folders in it. A folder of SillyTavern's own holds
    /// only the `kinds` of file that belong there.
    fn add_entries(&mut self, folder: &Path, kinds: Option<&[&str]>) -> DomainResult<Vec<PathBuf>> {
        // A folder this user may not open is left alone.
        let Ok(entries) = std::fs::read_dir(folder) else { return Ok(Vec::new()) };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        self.looked_at += paths.len();
        if self.looked_at > MAX_LISTED {
            return Err(too_many());
        }
        let mut folders = Vec::new();
        for path in paths {
            let Ok(found) = std::fs::symlink_metadata(&path) else { continue };
            let name = file_name(&path);
            if is_link_or_reparse(&path).unwrap_or(true) {
                self.counts.left_alone += 1;
            } else if found.is_dir() {
                if !name.starts_with('.') && name != "node_modules" {
                    folders.push(path);
                }
            } else if kinds.is_some_and(|kinds| !kinds.contains(&extension(&path).as_str())) {
                self.counts.left_alone += 1;
            } else if extension(&path) == "zip" {
                self.add_zip(&path, false);
            } else if readable(&path) {
                self.files.push(Found {
                    path,
                    size: found.len(),
                    source: Source::Disk,
                    chosen: false,
                    sillytavern: kinds.is_some(),
                });
            } else {
                self.counts.left_alone += 1;
            }
        }
        Ok(folders)
    }

    /// The files and bytes this comes to, with those before it.
    fn sum(&self) -> (usize, u64) {
        // A file over the limit for one is refused by itself, and isn't held.
        let sizes = self.files.iter().map(|file| file.size).filter(|size| *size <= MAX_CARD_BYTES as u64);
        (self.before.0 + self.files.len(), self.before.1 + sizes.sum::<u64>())
    }

    /// The chats beside SillyTavern's characters left aside when they are too many for one review, so
    /// they never keep the characters out. Whether they were.
    fn leave_chats_aside(&mut self) -> bool {
        let (files, total) = self.sum();
        let over = files > MAX_FILES || total > MAX_TOTAL_BYTES;
        if over {
            let before = self.files.len();
            self.files.retain(|file| !file.is_side_chat());
            self.counts.chats += before - self.files.len();
        }
        over
    }

    fn within_limits(&self, free_bytes: u64) -> DomainResult<()> {
        let (files, total) = self.sum();
        if files > MAX_FILES {
            return Err(refused(format!(
                "That is {} files to read, and Sylvia reads up to {} at a time. \
                 Choose fewer files or a smaller folder.",
                grouped(files),
                grouped(MAX_FILES)
            )));
        }
        let size = |bytes: u64| size_text(usize::try_from(bytes).unwrap_or(usize::MAX));
        if total > MAX_TOTAL_BYTES {
            return Err(refused(format!(
                "Those files are {} together, and Sylvia reads up to 1 GB at a time. \
                 Choose fewer files or a smaller folder.",
                size(total)
            )));
        }
        if total + SPARE_BYTES > free_bytes {
            return Err(refused(format!(
                "Sylvia keeps a copy of what it reads until you decide, and there isn't room for it: it needs {} and \
                 this disk has {} free. Free some space, or choose fewer files.",
                size(total + SPARE_BYTES),
                size(free_bytes)
            )));
        }
        Ok(())
    }
}

/// What is still to read, and what was seen.
struct Work {
    waiting: VecDeque<Found>,
    /// The files a browser is still to send, by their place in the list it gave.
    awaited: BTreeMap<usize, Found>,
    /// All the review's files, and their bytes.
    sum: (usize, u64),
    /// The files that can't be read, until the page has been told.
    unread: Vec<Json>,
    counts: Counts,
    held: HashMap<String, Held>,
}

struct Review {
    /// The held copies, each under its checksum. Removed with the review.
    folder: TemporaryDirectory,
    work: Mutex<Work>,
}

impl Review {
    fn id(&self) -> String {
        file_name(&self.folder.path)
    }

    /// The items in one file, as rows for the player, or why it has none.
    fn read(&self, storage_root: &Path, found: &Found, work: &mut Work) -> DomainResult<Vec<Json>> {
        let gone =
            || refused("Sylvia couldn't open this file. Check that it is still there, then choose it again.");
        let source = match &found.source {
            Source::Zip(zip, index) => zip.read(*index)?,
            Source::Sent(copy) => read_capped(copy).map_err(|_| gone())?,
            Source::Disk if is_link_or_reparse(&found.path).unwrap_or(true) => return Err(gone()),
            Source::Disk => read_capped(&found.path).map_err(|_| gone())?,
        };
        let stem = found.path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let kind = extension(&found.path);
        let lorebook = if kind == "json" { preview_lorebook(&source, &stem)? } else { None };
        let (digest, held, mut rows) = if kind == "jsonl" {
            let (digest, mut row) = self.read_chat(storage_root, &source, &stem, work)?;
            row["chosen"] = found.chosen.into();
            (digest, Held::Chat, vec![row])
        } else if let Some(lorebook) = lorebook {
            let mut row = serde_json::json!(lorebook.reply());
            row["in_library"] = is_saved_from(storage_root, &lorebook.source_sha256, "")?.into();
            self.hold(&lorebook.source_sha256, &lorebook.kept, work)?;
            (lorebook.source_sha256, Held::Lorebook, vec![row])
        } else {
            let unnamed = Decided { name: Some("?"), ..Decided::default() };
            let (previews, named) = match preview_characters(&source) {
                Err(error) if error.message() == NO_NAME => (vec![preview_item(&source, unnamed)?], false),
                previews => (previews?, true),
            };
            let digest = previews[0].source_sha256.clone();
            self.hold(&digest, previews[0].kept(&source), work)?;
            let several = previews.len() > 1;
            let row = |(index, preview): (usize, &CardPreview)| {
                let item = several.then_some(index);
                let mut row = preview_reply(preview);
                row["kind"] = if row["persona"] == true { "persona" } else { "character" }.into();
                row["in_library"] = is_saved_by(storage_root, &confirmation(&digest, item))?.into();
                if let Some(item) = item {
                    row["item"] = item.into();
                }
                if !named {
                    row["name"] = "".into();
                }
                if let Some(app) = app_of(preview) {
                    row["app"] = app.into();
                }
                Ok(row)
            };
            let rows = previews.iter().enumerate().map(row).collect::<DomainResult<Vec<Json>>>()?;
            (digest, Held::Characters, rows)
        };
        if work.held.insert(digest, held).is_some() {
            work.counts.copies += 1;
            return Ok(Vec::new());
        }
        for row in &mut rows {
            row["file"] = file_name(&found.path).into();
            if found.sillytavern && row.get("app").is_none() {
                row["app"] = "SillyTavern".into();
            }
        }
        Ok(rows)
    }

    /// The chat in `source`, held as Sylvia keeps it, and its row.
    fn read_chat(
        &self,
        storage_root: &Path,
        source: &[u8],
        name: &str,
        work: &Work,
    ) -> DomainResult<(String, Json)> {
        let read = read_chat(source)?.ok_or_else(|| refused(NOT_A_CHARACTER))?;
        let kept = chat_library::encoded(&read.chat);
        let digest = sha256_hex(&kept);
        self.hold(&digest, &kept, work)?;
        let messages = &read.chat.messages;
        let row = serde_json::json!({
            "kind": "chat",
            "name": name,
            "source_sha256": digest,
            "in_library": chat_library::is_saved(storage_root, &digest)?,
            "player": read.chat.player,
            "characters": read.chat.characters,
            "message_count": messages.len(),
            "hidden_count": messages.iter().filter(|message| message.hidden).count(),
            "note_count": messages.iter().filter(|message| message.voice == Voice::Note).count(),
            "other_versions": read.other_versions,
            "attachments": read.attachments,
            "damaged_count": read.damaged_lines.len(),
            "damaged_lines": read.damaged_lines.iter().take(SHOWN_LINES).collect::<Vec<_>>(),
            "opening": messages.iter().take(SHOWN_MESSAGES).map(shortened).collect::<Vec<_>>(),
            "warnings": if read.key_removed { vec![KEY_LEFT_OUT] } else { Vec::new() },
        });
        Ok((digest, row))
    }

    /// Hold a file's bytes until the player decides, the same content once.
    fn hold(&self, digest: &str, kept: &[u8], work: &Work) -> DomainResult<()> {
        if work.held.contains_key(digest) {
            return Ok(());
        }
        let target = self.folder.path.join(digest);
        write_synced(&target, kept, true).map_err(|_| {
            let _ = std::fs::remove_file(&target);
            refused("Sylvia couldn't keep a copy of this file. Check that the disk isn't full, then choose it again.")
        })
    }

    /// What a ZIP the browser sent holds, added to the review if it still fits.
    fn take_zip(&self, copy: &Path, sent: &Found, work: &mut Work, free_bytes: u64) {
        let (files, bytes) = work.sum;
        // Its files take the place of the ZIP itself.
        let before = (files - 1, bytes - sent.size);
        let mut listing = Listing { before, counts: work.counts, ..Listing::default() };
        listing.add_zip(copy, false);
        listing.leave_chats_aside();
        if let Err(error) = listing.within_limits(free_bytes) {
            listing = Listing { before, counts: work.counts, ..Listing::default() };
            listing.unread.push(unread(&sent.path, error.message()));
        }
        work.sum = listing.sum();
        work.counts = listing.counts;
        work.waiting.extend(listing.files);
        work.unread.extend(listing.unread);
    }

    /// The next file read into `items`. `None` when none is waiting, else its size.
    fn read_next(&self, storage_root: &Path, work: &mut Work, items: &mut Vec<Json>) -> Option<usize> {
        let found = work.waiting.pop_front()?;
        match self.read(storage_root, &found, work) {
            Ok(rows) => items.extend(rows),
            Err(error) if !found.chosen && error.message() == NOT_A_CHARACTER => work.counts.left_alone += 1,
            Err(error) if !found.chosen && error.message() == PICTURE_ONLY => work.counts.pictures += 1,
            Err(error) if error.message() == NOT_A_CHARACTER => {
                work.unread.push(unread(&found.path, NOTHING_TO_BRING_IN));
            }
            Err(error) => work.unread.push(unread(&found.path, error.message())),
        }
        Some(usize::try_from(found.size).unwrap_or(BATCH_BYTES))
    }

    /// The reply for what has been read so far.
    fn reply(&self, items: Vec<Json>, work: &mut Work) -> Json {
        let (files, left) = (work.sum.0, work.waiting.len() + work.awaited.len());
        let mut reply = serde_json::json!({
            "status": if left == 0 { "ready" } else { "reading" },
            "review_id": self.id(),
            "files": files,
            "read": files - left,
            "items": items,
            "unread": std::mem::take(&mut work.unread),
        });
        reply["counts"] = serde_json::to_value(work.counts).expect("numbers");
        reply
    }
}

/// A message as a row's opening lines show it.
fn shortened(message: &Message) -> Message {
    Message { text: message.text.chars().take(SHOWN_CHARACTERS).collect(), ..message.clone() }
}

/// The app a character's file is from, when the file says.
fn app_of(preview: &CardPreview) -> Option<&'static str> {
    match preview.profile["import_source"]["format"].as_str()? {
        MARINARA_CHARACTER | MARINARA_PERSONA => Some("Marinara Engine"),
        SILLYTAVERN_PERSONA => Some("SillyTavern"),
        _ => None,
    }
}

/// A review of what was listed, when it is within the limits.
fn begin(storage_root: &Path, mut listing: Listing, free_bytes: u64) -> DomainResult<Review> {
    listing.leave_chats_aside();
    listing.within_limits(free_bytes)?;
    let held = storage_root.join(HELD);
    if lexists(&held) && (is_link_or_reparse(&held)? || !held.is_dir()) {
        return Err(refused("Unsafe import storage"));
    }
    std::fs::create_dir_all(&held).map_err(|error| os_error(&error, &held))?;
    Ok(Review {
        folder: TemporaryDirectory::new(&held, "review-")?,
        work: Mutex::new(Work {
            sum: listing.sum(),
            waiting: listing.files.into(),
            awaited: BTreeMap::new(),
            unread: listing.unread,
            counts: listing.counts,
            held: HashMap::new(),
        }),
    })
}

/// The review the player has open: one at a time, and a new one closes the last.
#[derive(Default)]
pub struct ImportReviews {
    open: Mutex<Option<Arc<Review>>>,
}

impl ImportReviews {
    /// No review open, with what a killed app left in `storage_root` removed.
    pub fn starting(storage_root: &Path) -> Self {
        let held = storage_root.join(HELD);
        if lexists(&held) && !is_link_or_reparse(&held).unwrap_or(true) {
            // What can't be removed now is tried again at the next start.
            let _ = std::fs::remove_dir_all(&held);
        }
        Self::default()
    }

    /// The files at `paths` listed and counted: files the player chose, or everything in the folders
    /// they chose. `free_bytes` is the room on the disk the copies go to.
    pub fn open(
        &self,
        storage_root: &Path,
        paths: &[PathBuf],
        folder: bool,
        free_bytes: u64,
    ) -> DomainResult<Json> {
        let mut open = locked(&self.open);
        // Its copies go first, which makes room.
        *open = None;
        let mut listing = Listing::default();
        for path in paths {
            if folder {
                listing.add_folder(path, 0)?;
            } else {
                listing.add_chosen(path.clone());
            }
        }
        let review = begin(storage_root, listing, free_bytes)?;
        let reply = review.reply(Vec::new(), &mut locked(&review.work));
        *open = Some(Arc::new(review));
        Ok(reply)
    }

    /// The names and sizes in a folder the player chose in a browser, by the rules a folder on the
    /// disk goes through. The reply's `wanted` has the places of the files to send, in groups of up to
    /// `most_bytes`, for [`Self::receive`]. No other file has to leave the browser.
    pub fn list_folder(
        &self,
        storage_root: &Path,
        names: &[(String, u64)],
        most_bytes: u64,
        free_bytes: u64,
    ) -> DomainResult<Json> {
        let mut open = locked(&self.open);
        *open = None;
        if names.len() > MAX_LISTED {
            return Err(too_many());
        }
        let mut listing = Listing::default();
        let mut asked = Vec::new();
        for (index, ((name, size), place)) in
            names.iter().zip(places(names.iter().map(|(name, _)| name.as_str()))).enumerate()
        {
            let path = PathBuf::from(name);
            let sillytavern = place == Place::SillyTavern;
            listing.counts.sillytavern |= sillytavern;
            if place == Place::Aside || !(readable(&path) || extension(&path) == "zip") {
                listing.counts.left_alone += 1;
            } else if *size > most_bytes {
                let zip = extension(&path) == "zip";
                listing
                    .unread
                    .push(unread(&path, if zip { ZIP_TOO_LARGE_TO_SEND } else { TOO_LARGE_TO_SEND }));
            } else {
                asked.push(index);
                listing.files.push(Found {
                    path,
                    size: *size,
                    source: Source::Disk,
                    chosen: false,
                    sillytavern,
                });
            }
        }
        let mut stays: VecDeque<bool> = listing.files.iter().map(|file| !file.is_side_chat()).collect();
        if listing.leave_chats_aside() {
            asked.retain(|_| stays.pop_front() == Some(true));
        }
        let review = begin(storage_root, listing, free_bytes)?;
        let mut work = locked(&review.work);
        // None of them is on this disk: each waits until it is sent.
        let waiting = std::mem::take(&mut work.waiting);
        work.awaited = asked.into_iter().zip(waiting).collect();
        let mut wanted: Vec<Vec<usize>> = Vec::new();
        let mut room = 0;
        for (index, found) in &work.awaited {
            match wanted.last_mut().filter(|group| group.len() < BATCH_FILES && found.size <= room) {
                Some(group) => group.push(*index),
                None => {
                    room = most_bytes;
                    wanted.push(vec![*index]);
                }
            }
            room -= found.size;
        }
        let mut reply = review.reply(Vec::new(), &mut work);
        reply["wanted"] = serde_json::json!(wanted);
        drop(work);
        *open = Some(Arc::new(review));
        Ok(reply)
    }

    /// Files a browser sent for the review, each with its place in the list, read before the answer:
    /// the copies are gone after it.
    pub fn receive(
        &self,
        storage_root: &Path,
        review_id: &str,
        sent: Vec<(usize, PathBuf)>,
        free_bytes: u64,
    ) -> DomainResult<Json> {
        let review = self.review(review_id)?;
        let mut work = locked(&review.work);
        let mut items = Vec::new();
        for (index, copy) in sent {
            let found = work.awaited.remove(&index).ok_or_else(|| refused(CLOSED))?;
            if extension(&found.path) == "zip" {
                review.take_zip(&copy, &found, &mut work, free_bytes);
            } else {
                work.waiting.push_back(Found { source: Source::Sent(copy), ..found });
            }
            while review.read_next(storage_root, &mut work, &mut items).is_some() {}
        }
        Ok(review.reply(items, &mut work))
    }

    fn review(&self, review_id: &str) -> DomainResult<Arc<Review>> {
        let open = locked(&self.open);
        open.as_ref().filter(|review| review.id() == review_id).cloned().ok_or_else(|| refused(CLOSED))
    }

    /// The next few files read. `status` is `ready` after the last.
    pub fn read_on(&self, storage_root: &Path, review_id: &str) -> DomainResult<Json> {
        let review = self.review(review_id)?;
        let mut work = locked(&review.work);
        let (mut items, mut files, mut bytes) = (Vec::new(), 0, 0);
        while files < BATCH_FILES && bytes < BATCH_BYTES {
            let Some(read) = review.read_next(storage_root, &mut work, &mut items) else { break };
            files += 1;
            bytes += read;
        }
        Ok(review.reply(items, &mut work))
    }

    /// One item saved from its held copy, as the player decided. The same one again is the same item.
    pub fn save(
        &self,
        storage_root: &Path,
        review_id: &str,
        digest: &str,
        decided: Decided<'_>,
    ) -> DomainResult<Json> {
        let review = self.review(review_id)?;
        let held = locked(&review.work).held.get(digest).copied();
        let held = held.filter(|_| is_hex64(digest)).ok_or_else(|| refused(CLOSED))?;
        let source = read_capped(&review.folder.path.join(digest)).map_err(|_| refused(CLOSED))?;
        if sha256_hex(&source) != digest {
            return Err(refused(CLOSED));
        }
        let name = decided.name.unwrap_or_default();
        match held {
            Held::Lorebook => save_named_lorebook(storage_root, digest, &source, name),
            Held::Characters => {
                let saved =
                    save_decided(storage_root, &confirmation(digest, decided.item), &source, decided)?;
                Ok(serde_json::json!({"status": "imported", "profile": saved}))
            }
            Held::Chat => {
                let name = saved_name(name);
                if name.is_empty() {
                    return Err(refused("Give the chat a name, then bring it in."));
                }
                let saved = save_chat(storage_root, &name, &chat_library::decoded(&source)?)?;
                Ok(serde_json::json!({"status": "imported", "chat": saved.catalog_payload()}))
            }
        }
    }

    /// The review closed and its copies removed. Saved items stay.
    pub fn close(&self, review_id: &str) {
        let mut open = locked(&self.open);
        if open.as_ref().is_some_and(|review| review.id() == review_id) {
            *open = None;
        }
    }
}
