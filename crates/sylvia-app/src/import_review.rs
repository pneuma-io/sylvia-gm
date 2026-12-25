//! Many files at once, from a folder or the player's choice: read into a list the player reviews,
//! held as read until they decide, then saved one by one.
//!
//! - [`ImportReviews::open`]: the files listed, those in a ZIP too, and counted against the limits. None
//!   is read yet.
//! - [`ImportReviews::read_on`]: the next few read, by the reader a single file goes through.
//! - [`ImportReviews::save`]: one item saved from the held copy, so what the player reviewed is what
//!   comes in, whatever has happened to their file since.
//! - [`ImportReviews::close`]: the held copies removed. The next start removes what a killed app left.
//!
//! The player's files are only ever read. A file of keys is never opened, and nothing of a file that
//! isn't a character, a persona or a lorebook is kept, returned or logged.

use crate::card_file::{size_text, MAX_CARD_BYTES, PICTURE_ONLY};
use crate::card_shape::{
    MARINARA_CHARACTER, MARINARA_PERSONA, NOT_A_CHARACTER, NO_NAME, SILLYTAVERN_PERSONA,
};
use crate::character_card_import::{
    confirmation, is_hex64, lexists, preview_characters, preview_item, preview_reply, read_capped,
    save_decided, save_named_lorebook, write_synced, CardPreview, Decided,
};
use crate::character_chat::grouped;
use crate::character_profiles::is_saved_by;
use crate::import_zip::{places, Place, Zip};
use crate::lorebook_library::{is_saved_from, preview_lorebook};
use crate::plan_bundle::TemporaryDirectory;
use crate::reusable_library_deletion::is_link_or_reparse;
use crate::workspace_files::os_error;
use std::collections::{HashSet, VecDeque};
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
/// Free space left untouched by the held copies.
const SPARE_BYTES: u64 = 200 * 1024 * 1024;
/// How much one [`ImportReviews::read_on`] reads before it answers.
const BATCH_FILES: usize = 20;
const BATCH_BYTES: usize = 16 * 1024 * 1024;
/// Where the held copies are, one folder for each review.
const HELD: &str = "import-reviews";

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
    "There is no character, persona or lorebook in this file. Export it again from its app.";
const CLOSED: &str = "This list is closed. Choose the files again.";

fn refused(message: impl Into<String>) -> DomainError {
    DomainError::value(message)
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One file to read.
struct Found {
    /// Its path, or its name inside `zip`.
    path: PathBuf,
    size: u64,
    /// The ZIP it is in, and its number there.
    zip: Option<(Arc<Zip>, usize)>,
    /// Whether the player chose this very file: it then always gets an answer of its own.
    chosen: bool,
    /// Whether it is in SillyTavern's own data folder.
    sillytavern: bool,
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
    /// Whether SillyTavern's own data folder was among them, whose personas are in its settings file.
    sillytavern: bool,
}

#[derive(Default)]
struct Listing {
    files: Vec<Found>,
    unread: Vec<Json>,
    counts: Counts,
    looked_at: usize,
}

fn file_name(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
}

fn extension(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().to_lowercase()).unwrap_or_default()
}

fn key_file(name: &str) -> Option<&'static str> {
    KEY_FILES.iter().find(|(key_file, _)| name.eq_ignore_ascii_case(key_file)).map(|(_, why)| *why)
}

/// Whether a file is of a kind a review reads, by its name. A file of keys isn't.
fn readable(path: &Path) -> bool {
    matches!(extension(path).as_str(), "json" | "png") && key_file(&file_name(path)).is_none()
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
        } else if !matches!(extension(&path).as_str(), "json" | "png") {
            "Sylvia reads .json, .png and .zip files. Export it again from its app as one of those."
        } else {
            let size = std::fs::metadata(&path).map_or(0, |found| found.len());
            self.files.push(Found { path, size, zip: None, chosen: true, sillytavern: false });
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
        for (index, (file, place)) in zip.files().iter().zip(places(zip.files())).enumerate() {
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
                let zip = Some((Arc::clone(&zip), index));
                self.files.push(Found {
                    path: inside,
                    size: file.file_size,
                    zip,
                    chosen: false,
                    sillytavern,
                });
            } else {
                self.counts.left_alone += 1;
            }
        }
        if chosen && self.files.len() == before {
            self.unread.push(unread(path, "There is no character, persona or lorebook in this ZIP."));
        }
    }

    /// Everything in `folder` and the folders in it. No link is followed.
    fn add_folder(&mut self, folder: &Path, depth: usize) -> DomainResult<()> {
        if is_sillytavern_data(folder) {
            self.counts.sillytavern = true;
            for part in ["characters", "worlds"] {
                let part = folder.join(part);
                if !is_link_or_reparse(&part).unwrap_or(true) {
                    // The folders beside the characters hold their expression pictures.
                    self.add_entries(&part, true)?;
                }
            }
            return Ok(());
        }
        // SillyTavern's program folder comes with example characters and thousands of files of its own.
        let data = folder.join("data");
        if folder.join("server.js").is_file() && data.is_dir() && !is_link_or_reparse(&data).unwrap_or(true) {
            return self.add_folder(&data, depth + 1);
        }
        for inner in self.add_entries(folder, false)? {
            if depth < MAX_DEPTH {
                self.add_folder(&inner, depth + 1)?;
            }
        }
        Ok(())
    }

    /// The files right in `folder` added, and the folders in it.
    fn add_entries(&mut self, folder: &Path, sillytavern: bool) -> DomainResult<Vec<PathBuf>> {
        // A folder this user may not open is left alone.
        let Ok(entries) = std::fs::read_dir(folder) else { return Ok(Vec::new()) };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
        paths.sort();
        self.looked_at += paths.len();
        if self.looked_at > MAX_LISTED {
            return Err(refused(format!(
                "This folder holds more than {} files and folders. Choose the one your characters are in.",
                grouped(MAX_LISTED)
            )));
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
            } else if extension(&path) == "zip" {
                self.add_zip(&path, false);
            } else if readable(&path) {
                self.files.push(Found { path, size: found.len(), zip: None, chosen: false, sillytavern });
            } else {
                self.counts.left_alone += 1;
            }
        }
        Ok(folders)
    }

    fn within_limits(&self, free_bytes: u64) -> DomainResult<()> {
        if self.files.len() > MAX_FILES {
            return Err(refused(format!(
                "That is {} JSON and PNG files, and Sylvia reads up to {} at a time. Choose a smaller folder.",
                grouped(self.files.len()),
                grouped(MAX_FILES)
            )));
        }
        // A file over the limit for one is refused by itself, and isn't held.
        let total: u64 =
            self.files.iter().map(|file| file.size).filter(|size| *size <= MAX_CARD_BYTES as u64).sum();
        let size = |bytes: u64| size_text(usize::try_from(bytes).unwrap_or(usize::MAX));
        if total > MAX_TOTAL_BYTES {
            return Err(refused(format!(
                "Those files are {} together, and Sylvia reads up to 1 GB at a time. Choose a smaller folder.",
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
    /// The files that can't be read, until the page has been told.
    unread: Vec<Json>,
    counts: Counts,
    held: HashSet<String>,
}

struct Review {
    /// The held copies, each under its checksum. Removed with the review.
    folder: TemporaryDirectory,
    files: usize,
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
        let source = match &found.zip {
            Some((zip, index)) => zip.read(*index)?,
            None if is_link_or_reparse(&found.path).unwrap_or(true) => return Err(gone()),
            None => read_capped(&found.path).map_err(|_| gone())?,
        };
        let stem = found.path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let lorebook =
            if extension(&found.path) == "json" { preview_lorebook(&source, &stem)? } else { None };
        let (digest, mut rows) = if let Some(lorebook) = lorebook {
            let mut row = serde_json::json!(lorebook.reply());
            row["in_library"] = is_saved_from(storage_root, &lorebook.source_sha256, "")?.into();
            self.hold(&lorebook.source_sha256, &lorebook.kept, work)?;
            (lorebook.source_sha256, vec![row])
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
            (digest, rows)
        };
        if !work.held.insert(digest) {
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

    /// Hold a file's bytes until the player decides, the same content once.
    fn hold(&self, digest: &str, kept: &[u8], work: &Work) -> DomainResult<()> {
        if work.held.contains(digest) {
            return Ok(());
        }
        let target = self.folder.path.join(digest);
        write_synced(&target, kept, true).map_err(|_| {
            let _ = std::fs::remove_file(&target);
            refused("Sylvia couldn't keep a copy of this file. Check that the disk isn't full, then choose it again.")
        })
    }

    /// The reply for what has been read so far.
    fn reply(&self, items: Vec<Json>, work: &mut Work) -> Json {
        let mut reply = serde_json::json!({
            "status": if work.waiting.is_empty() { "ready" } else { "reading" },
            "review_id": self.id(),
            "files": self.files,
            "read": self.files - work.waiting.len(),
            "items": items,
            "unread": std::mem::take(&mut work.unread),
        });
        reply["counts"] = serde_json::to_value(work.counts).expect("numbers");
        reply
    }
}

/// The app a character's file is from, when the file says.
fn app_of(preview: &CardPreview) -> Option<&'static str> {
    match preview.profile["import_source"]["format"].as_str()? {
        MARINARA_CHARACTER | MARINARA_PERSONA => Some("Marinara Engine"),
        SILLYTAVERN_PERSONA => Some("SillyTavern"),
        _ => None,
    }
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
        listing.within_limits(free_bytes)?;
        let held = storage_root.join(HELD);
        if lexists(&held) && (is_link_or_reparse(&held)? || !held.is_dir()) {
            return Err(refused("Unsafe import storage"));
        }
        std::fs::create_dir_all(&held).map_err(|error| os_error(&error, &held))?;
        let review = Review {
            folder: TemporaryDirectory::new(&held, "review-")?,
            files: listing.files.len(),
            work: Mutex::new(Work {
                waiting: listing.files.into(),
                unread: listing.unread,
                counts: listing.counts,
                held: HashSet::new(),
            }),
        };
        let reply = review.reply(Vec::new(), &mut locked(&review.work));
        *open = Some(Arc::new(review));
        Ok(reply)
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
            let Some(found) = work.waiting.pop_front() else { break };
            files += 1;
            bytes += usize::try_from(found.size).unwrap_or(BATCH_BYTES);
            match review.read(storage_root, &found, &mut work) {
                Ok(rows) => items.extend(rows),
                Err(error) if !found.chosen && error.message() == NOT_A_CHARACTER => {
                    work.counts.left_alone += 1;
                }
                Err(error) if !found.chosen && error.message() == PICTURE_ONLY => work.counts.pictures += 1,
                Err(error) if error.message() == NOT_A_CHARACTER => {
                    work.unread.push(unread(&found.path, NOTHING_TO_BRING_IN));
                }
                Err(error) => work.unread.push(unread(&found.path, error.message())),
            }
        }
        Ok(review.reply(items, &mut work))
    }

    /// One item saved from its held copy, as the player decided. The same one again is the same item.
    pub fn save(
        &self,
        storage_root: &Path,
        review_id: &str,
        digest: &str,
        lorebook: bool,
        decided: Decided<'_>,
    ) -> DomainResult<Json> {
        let review = self.review(review_id)?;
        if !is_hex64(digest) || !locked(&review.work).held.contains(digest) {
            return Err(refused(CLOSED));
        }
        let source = read_capped(&review.folder.path.join(digest)).map_err(|_| refused(CLOSED))?;
        if sha256_hex(&source) != digest {
            return Err(refused(CLOSED));
        }
        if lorebook {
            let name = decided.name.unwrap_or_default();
            return save_named_lorebook(storage_root, digest, &source, name);
        }
        let saved = save_decided(storage_root, &confirmation(digest, decided.item), &source, decided)?;
        Ok(serde_json::json!({"status": "imported", "profile": saved}))
    }

    /// The review closed and its copies removed. Saved items stay.
    pub fn close(&self, review_id: &str) {
        let mut open = locked(&self.open);
        if open.as_ref().is_some_and(|review| review.id() == review_id) {
            *open = None;
        }
    }
}

/// The held file with this checksum, for a picture the player is looking at in an open review.
pub(crate) fn held_file(storage_root: &Path, digest: &str) -> Option<Vec<u8>> {
    let held = storage_root.join(HELD);
    let source = std::fs::read_dir(held)
        .ok()?
        .flatten()
        .find_map(|review| read_capped(&review.path().join(digest)).ok())?;
    (sha256_hex(&source) == digest).then_some(source)
}
