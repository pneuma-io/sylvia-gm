//! The player's choice to show a saved character without the picture it came with.
//!
//! A saved character never changes, so the choice is a small file of its own, named after the character,
//! that says only `no picture`. Everything that shows the character follows it: the lists, Character chat
//! and the campaigns it plays in. The picture itself is never touched, so the player can put it back. No
//! model is told of any of it.

use crate::character_profiles::{is_profile_id, library_root, CharacterProfile, PlayerLooks};
use crate::reusable_library_deletion::{is_link_or_reparse, lexists};
use crate::workspace_files::os_error;
use std::collections::BTreeSet;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use sylvia_domain::{DomainError, DomainResult};

/// The folder of the choices in the player's storage.
pub const CHOICES: &str = "character-pictures";
/// All a choice says; that it is there is what counts.
const NO_PICTURE: &str = "no picture";

static LOCK: Mutex<()> = Mutex::new(());

fn choices_root(storage_root: &Path) -> DomainResult<PathBuf> {
    let root = storage_root.join(CHOICES);
    if lexists(&root) && (is_link_or_reparse(&root)? || !root.is_dir()) {
        return Err(DomainError::value("Character picture choices path is unsafe"));
    }
    Ok(root)
}

/// The characters shown without their picture. A choice that can't be read is no choice.
pub(crate) fn removed(storage_root: &Path) -> BTreeSet<String> {
    let entries = choices_root(storage_root).ok().and_then(|root| std::fs::read_dir(root).ok());
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.file_name().to_string_lossy().into_owned()))
        .filter(|name| is_profile_id(name))
        .collect()
}

/// Whether the player took this character's picture off.
pub fn is_removed(storage_root: &Path, artifact_id: &str) -> bool {
    is_profile_id(artifact_id)
        && choices_root(storage_root).is_ok_and(|root| lexists(&root.join(artifact_id)))
}

/// Take a character's picture off, or put it back.
pub fn choose(storage_root: &Path, artifact_id: &str, shown: bool) -> DomainResult<()> {
    if !is_profile_id(artifact_id) {
        return Err(DomainError::value("Character profile identity is invalid"));
    }
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    let root = choices_root(storage_root)?;
    let choice = root.join(artifact_id);
    if shown {
        return match std::fs::remove_file(&choice) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(os_error(&error, &choice)),
            _ => Ok(()),
        };
    }
    if lexists(&choice) {
        return Ok(());
    }
    std::fs::create_dir_all(&root).map_err(|error| os_error(&error, &root))?;
    std::fs::write(&choice, NO_PICTURE).map_err(|error| os_error(&error, &choice))
}

/// Drop the choice for a character that is no longer saved, unless a campaign still plays it.
pub fn release_choice(storage_root: &Path, artifact_id: &str, in_a_campaign: bool) -> DomainResult<()> {
    if in_a_campaign || !is_profile_id(artifact_id) || lexists(&library_root(storage_root)?.join(artifact_id))
    {
        return Ok(());
    }
    choose(storage_root, artifact_id, true)
}

/// How a saved character is shown now, by the player's choice.
pub fn shown_looks(storage_root: &Path, character: &CharacterProfile) -> PlayerLooks {
    character.looks().chosen(is_removed(storage_root, &character.artifact_id))
}

/// Save an edited copy's choice: `copy` is shown without its picture when `source` is.
pub fn follow(storage_root: &Path, source: &str, copy: &str) -> DomainResult<()> {
    if is_removed(storage_root, source) {
        choose(storage_root, copy, false)?;
    }
    Ok(())
}
