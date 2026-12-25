//! Deleting a saved character or lorebook, and the kept file it came from once nothing else needs that.
//!
//! A campaign keeps its own copy of a character, but reads the picture from the kept file
//! ([`crate::character_card_import`]), and so does a Character File made from the character. So the
//! file stays while one of them shows the picture, or while another character or lorebook from it is
//! saved. It goes with the last of them: each deletion releases it ([`release_leaving`]).

use crate::character_card_import::{is_hex64, preview_root, read_pending_preview, ORIGINALS, ORIGINALS_LOCK};
use crate::character_pictures::shown_looks;
use crate::character_profiles::{
    is_profile_id, library_names, library_root, load_character_profile, FILES, IMPORTED_ART, LIBRARY, LOCK,
};
use crate::lorebook_library::{self, is_saved_from};
use crate::reusable_library_deletion::{delete_exact_library_entry, lexists, validated_library_entry};
use crate::reusable_participants::{keep_pictures, shows_picture};
use crate::workspace_files::os_error;
use std::path::Path;
use std::sync::PoisonError;
use sylvia_domain::{DomainError, DomainResult};

/// The checksum of the kept file an imported picture is read from.
pub fn picture_original(art_id: &str) -> Option<&str> {
    art_id.strip_prefix(IMPORTED_ART).filter(|digest| is_hex64(digest))
}

/// Delete one saved character. `false` when it is already gone. `in_a_campaign` says whether a
/// campaign shows its picture.
///
/// The character goes last, so a deletion that failed part way can be asked for again.
pub fn delete_character_profile(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
    confirmation: &str,
    in_a_campaign: bool,
) -> DomainResult<bool> {
    if !is_profile_id(artifact_id) {
        return Err(DomainError::value("Character profile identity is invalid"));
    }
    if confirmation != format!("permanently delete {artifact_id}") {
        return Err(DomainError::value("Confirm deleting this exact character"));
    }
    if validated_library_entry(storage_root, LIBRARY, artifact_id)?.is_none() {
        return Ok(false);
    }
    let character = load_character_profile(storage_root, artifact_id, Some(expected_content_sha256))?;
    // A picture the player took off isn't kept with them: it would come back once the choice goes.
    if let Some(art) = shown_looks(storage_root, &character).portrait {
        keep_pictures(storage_root, artifact_id, &art)?;
    }
    if let Some(digest) = character.profile["import_source"]["sha256"].as_str() {
        release_leaving(storage_root, digest, artifact_id, in_a_campaign)?;
    }
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    delete_exact_library_entry(storage_root, LIBRARY, artifact_id, &FILES)
}

/// Delete one saved lorebook. `false` when it is already gone. Campaigns that use it keep their own
/// copy. The file it came from goes too, once nothing else needs that.
pub fn delete_lorebook(
    storage_root: &Path,
    artifact_id: &str,
    expected_content_sha256: &str,
    confirmation: &str,
) -> DomainResult<bool> {
    if !lorebook_library::is_lorebook_id(artifact_id) {
        return Err(DomainError::value("Lorebook identity is invalid"));
    }
    if confirmation != format!("permanently delete {artifact_id}") {
        return Err(DomainError::value("Confirm deleting this exact lorebook"));
    }
    if validated_library_entry(storage_root, lorebook_library::LIBRARY, artifact_id)?.is_some() {
        let lorebook =
            lorebook_library::load_lorebook(storage_root, artifact_id, Some(expected_content_sha256))?;
        release_leaving(storage_root, &lorebook.source_sha256, artifact_id, false)?;
    }
    let _guard = lorebook_library::LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    delete_exact_library_entry(storage_root, lorebook_library::LIBRARY, artifact_id, &lorebook_library::FILES)
}

/// Remove the kept file with this checksum unless a saved character or lorebook, a Character File or a
/// campaign (`in_a_campaign`) still needs it.
pub fn release_import_original(storage_root: &Path, digest: &str, in_a_campaign: bool) -> DomainResult<()> {
    release_leaving(storage_root, digest, "", in_a_campaign)
}

/// [`release_import_original`] while the character or lorebook `leaving` is being deleted.
pub(crate) fn release_leaving(
    storage_root: &Path,
    digest: &str,
    leaving: &str,
    in_a_campaign: bool,
) -> DomainResult<()> {
    if !is_hex64(digest) {
        return Ok(());
    }
    let _guard = ORIGINALS_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    if in_a_campaign
        || shows_picture(storage_root, &format!("{IMPORTED_ART}{digest}"))
        || another_character_from(storage_root, digest, leaving)?
        || is_saved_from(storage_root, digest, leaving)?
    {
        return Ok(());
    }
    delete_exact_library_entry(storage_root, ORIGINALS, digest, &["source.bin", "record.json"])?;
    // The same file, if it was picked again and never saved.
    let preview = preview_root(storage_root)?.join(digest);
    if lexists(&preview) && read_pending_preview(&preview, digest).is_ok() {
        std::fs::remove_file(&preview).map_err(|error| os_error(&error, &preview))?;
    }
    Ok(())
}

/// Whether a saved character other than `leaving` came from the file with this checksum. A damaged
/// one that names it counts.
fn another_character_from(storage_root: &Path, digest: &str, leaving: &str) -> DomainResult<bool> {
    let root = library_root(storage_root)?;
    if !root.exists() {
        return Ok(false);
    }
    Ok(library_names(&root)?.iter().filter(|name| *name != leaving).any(|name| {
        std::fs::read_to_string(root.join(name).join("profile.json"))
            .is_ok_and(|profile| profile.contains(digest))
    }))
}
