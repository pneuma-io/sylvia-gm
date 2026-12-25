//! The saved characters as New Campaign, the library and Character chat list them.
//!
//! A saved character never changes, so what the lists show of one is read and checked once and kept
//! while its files stay as they were. Whatever uses a character loads it, which checks all of it again.

use crate::character_pictures::removed;
use crate::character_profiles::{
    is_profile_id, library_names, library_root, load_character_profile, read_profile, reported_in_catalog,
    CharacterProfile, FILES,
};
use crate::reusable_library_deletion::is_link;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::SystemTime;
use sylvia_base::Json;
use sylvia_domain::{DomainError, DomainResult};

/// One saved character, as the lists show it.
#[derive(Debug, PartialEq)]
pub struct ListedCharacter {
    pub artifact_id: String,
    pub content_sha256: String,
    /// What a model may be shown of it.
    pub item: Json,
    /// The same with its picture, whether the player plays it, and its lorebooks: for the player.
    pub players_item: Json,
    /// Its entry in Character chat.
    pub card: Json,
}

impl ListedCharacter {
    fn of(character: &CharacterProfile, removed: bool) -> Self {
        let looks = character.looks().chosen(removed);
        let item = character.catalog_payload();
        let mut players_item = item.clone();
        looks.clone().add_to(&mut players_item);
        character.add_lorebooks_to(&mut players_item);
        Self {
            artifact_id: character.artifact_id.clone(),
            content_sha256: character.content_sha256.clone(),
            item,
            players_item,
            card: character.chat_card(looks),
        }
    }
}

/// The size and time of a saved character's two files, and whether the player took its picture off.
type Stamp = ([(u64, SystemTime); 2], bool);
type Known = HashMap<String, (Stamp, Arc<ListedCharacter>)>;

/// The characters of the library listed last.
static KNOWN: Mutex<Option<(PathBuf, Known)>> = Mutex::new(None);

/// `None` for anything but a folder with exactly the two files: loading it says what is wrong.
fn stamp(entry: &Path, removed: bool) -> Option<Stamp> {
    std::fs::symlink_metadata(entry).ok().filter(|folder| folder.is_dir() && !is_link(folder))?;
    let mut found = [None; FILES.len()];
    for file in std::fs::read_dir(entry).ok()? {
        let file = file.ok()?;
        let place = FILES.iter().position(|name| file.file_name() == *name)?;
        // Of the entry itself: a link here isn't followed.
        let metadata = file.metadata().ok().filter(|metadata| metadata.is_file() && !is_link(metadata))?;
        found[place] = Some((metadata.len(), metadata.modified().ok()?));
    }
    Some(([found[0]?, found[1]?], removed))
}

fn listed(
    storage_root: &Path,
    root: &Path,
    name: &str,
    known: &Known,
    removed: &BTreeSet<String>,
) -> DomainResult<(Option<Stamp>, Arc<ListedCharacter>)> {
    // Taken before reading, so a change meanwhile is seen the next time.
    let entry = root.join(name);
    let removed = removed.contains(name);
    let stamp = stamp(&entry, removed);
    if let Some((_, character)) = known.get(name).filter(|(before, _)| Some(*before) == stamp) {
        return Ok((stamp, Arc::clone(character)));
    }
    // The stamp has already found a real folder, no link, with only the two files.
    let character = match stamp {
        Some(_) if is_profile_id(name) => read_profile(&entry, name)?,
        _ => load_character_profile(storage_root, name, None)?,
    };
    Ok((stamp, Arc::new(ListedCharacter::of(&character, removed))))
}

/// Every saved character that can be read, in the order of their folders; one whose files haven't
/// changed since the last list is the same one again. `on_invalid` is told of the others.
pub fn saved_characters(
    storage_root: &Path,
    on_invalid: &mut dyn FnMut(&str, &DomainError),
) -> DomainResult<Vec<Arc<ListedCharacter>>> {
    let root = library_root(storage_root)?;
    if !root.exists() {
        return Ok(Vec::new());
    }
    let names = library_names(&root)?;
    let removed = removed(storage_root);
    let mut kept = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let known = kept.take().filter(|(of, _)| *of == root).map(|(_, known)| known).unwrap_or_default();
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let read = |names: &[String]| -> Vec<_> {
        names.iter().map(|name| listed(storage_root, &root, name, &known, &removed)).collect()
    };
    let results: Vec<_> = std::thread::scope(|scope| {
        let parts: Vec<_> = names
            .chunks(names.len().div_ceil(threads).max(1))
            .map(|part| scope.spawn(|| read(part)))
            .collect();
        parts.into_iter().flat_map(|part| part.join().expect("a character is read without a panic")).collect()
    });
    let mut characters = Vec::with_capacity(names.len());
    let mut now = Known::with_capacity(names.len());
    for (name, result) in names.into_iter().zip(results) {
        match result {
            Ok((stamp, character)) => {
                characters.push(Arc::clone(&character));
                if let Some(stamp) = stamp {
                    now.insert(name, (stamp, character));
                }
            }
            Err(error) if reported_in_catalog(&error) => {
                on_invalid(if is_profile_id(&name) { &name } else { "invalid-entry" }, &error);
            }
            Err(error) => return Err(error),
        }
    }
    *kept = Some((root, now));
    Ok(characters)
}
