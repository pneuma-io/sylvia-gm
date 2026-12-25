//! A saved character is read for the lists once, and again only when its files change.
//!
//! One test in this file: the lists remember one library at a time.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::character_chat::chat_catalog;
use sylvia_app::character_list::{saved_characters, ListedCharacter};
use sylvia_app::character_profiles::{load_character_profile, save_character_profile, CharacterProfile};

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn save(storage: &Path, name: &str) -> CharacterProfile {
    let character = json!({
        "format_id": "sylvia-gm-character-profile", "format_version": 2, "name": name, "summary": "Keeps the ferry.",
        "biography": {"description": "Never swims."}, "greetings": {"default": " You are late. "},
    });
    save_character_profile(storage, name, character.to_string().as_bytes()).unwrap()
}

#[cfg(windows)]
fn make_link(path: &Path, target: &Path) {
    let made = std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(path).arg(target).output();
    assert!(made.unwrap().status.success(), "mklink /J failed");
}

#[cfg(unix)]
fn make_link(path: &Path, target: &Path) {
    std::os::unix::fs::symlink(target, path).unwrap();
}

/// The characters listed, and the names of what was skipped.
fn list(storage: &Path) -> (Vec<Arc<ListedCharacter>>, Vec<String>) {
    let mut skipped = Vec::new();
    let listed = saved_characters(storage, &mut |name, _| skipped.push(name.to_owned())).unwrap();
    (listed, skipped)
}

#[test]
fn a_character_is_read_again_only_when_its_files_change() {
    let folder = Folder(std::env::temp_dir().join(format!("sylvia-list-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    let storage = &folder.0;
    let saved: Vec<_> = (0..40).map(|number| save(storage, &format!("Traveller {number}"))).collect();

    let (first, skipped) = list(storage);
    assert_eq!((first.len(), skipped.len()), (40, 0));
    let mut ids: Vec<_> = saved.iter().map(|character| character.artifact_id.clone()).collect();
    ids.sort();
    assert_eq!(first.iter().map(|listed| listed.artifact_id.clone()).collect::<Vec<_>>(), ids);
    for character in &saved {
        let listed = first.iter().find(|listed| listed.artifact_id == character.artifact_id).unwrap();
        assert_eq!(listed.item, character.catalog_payload());
        assert_eq!(listed.card["has_greeting"], true);
    }
    // The same characters again, not read again.
    let (again, _) = list(storage);
    assert!(first.iter().zip(&again).all(|(first, again)| Arc::ptr_eq(first, again)));

    // One more is the only one read.
    let wren = save(storage, "Wren");
    let (more, _) = list(storage);
    let new: Vec<_> =
        more.iter().filter(|listed| !first.iter().any(|before| Arc::ptr_eq(before, listed))).collect();
    assert_eq!(new.iter().map(|listed| &listed.artifact_id).collect::<Vec<_>>(), [&wren.artifact_id]);

    // A damaged one is skipped, though it was listed before; so is one with another file beside it.
    let library = storage.join("character-profiles");
    let damaged = library.join(&saved[0].artifact_id).join("profile.json");
    let whole = std::fs::read(&damaged).unwrap();
    std::fs::write(&damaged, &whole[..whole.len() - 1]).unwrap();
    std::fs::write(library.join(&saved[1].artifact_id).join("notes.txt"), "").unwrap();
    std::fs::remove_dir_all(library.join(&saved[2].artifact_id)).unwrap();
    let (left, mut skipped) = list(storage);
    skipped.sort();
    let mut expected = [saved[0].artifact_id.clone(), saved[1].artifact_id.clone()];
    expected.sort();
    assert_eq!((left.len(), skipped.as_slice()), (38, expected.as_slice()));
    assert_eq!(chat_catalog(storage).unwrap()["unreadable_count"], 2);

    // Mended, it is back.
    std::fs::write(&damaged, &whole).unwrap();
    assert_eq!(list(storage).0.len(), 39);

    // A folder that became a link (on Windows a junction) isn't followed, though the files behind it are
    // the same.
    let entry = library.join(&saved[3].artifact_id);
    let elsewhere = storage.join("elsewhere");
    std::fs::rename(&entry, &elsewhere).unwrap();
    make_link(&entry, &elsewhere);
    assert!(entry.join("profile.json").is_file(), "the link works");
    assert_eq!(list(storage).0.len(), 38);

    // A folder under another character's name is refused by its record, listed or loaded.
    let id = &saved[4].artifact_id;
    let renamed = format!("{}{}", &id[..id.len() - 1], if id.ends_with('0') { '1' } else { '0' });
    std::fs::rename(library.join(id), library.join(&renamed)).unwrap();
    let (left, skipped) = list(storage);
    assert_eq!((left.len(), skipped.contains(&renamed)), (37, true));
    assert!(load_character_profile(storage, &renamed, None).is_err());

    // What uses a character checks all of it, listed or not.
    std::fs::write(&damaged, &whole[..whole.len() - 1]).unwrap();
    assert!(load_character_profile(storage, &saved[0].artifact_id, None).is_err());
}
