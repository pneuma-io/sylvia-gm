//! A character library of any size lists its characters, and a full one says so.

use serde_json::json;
use std::path::PathBuf;
use sylvia_app::character_chat::chat_catalog;
use sylvia_app::character_deletion::delete_character_profile;
use sylvia_app::character_list::saved_characters;
use sylvia_app::character_profiles::{save_character_profile, MAX_SAVED_CHARACTERS};

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_full_library_still_lists_its_characters() {
    let folder = Folder(std::env::temp_dir().join(format!("sylvia-library-{}", std::process::id())));
    let _ = std::fs::remove_dir_all(&folder.0);
    let save = |name: &str| {
        let character = json!({
            "format_id": "sylvia-gm-character-profile", "format_version": 1, "name": name,
            "summary": "Keeps the ferry.", "authored_profile": format!("# {name}\n\nKeeps the ferry."),
        });
        save_character_profile(&folder.0, name, character.to_string().as_bytes())
    };
    let tamsin = save("Tamsin").unwrap();
    let library = folder.0.join("character-profiles");
    // Folders that count as saved characters and can't be read, up to one short of the limit.
    for number in 2..MAX_SAVED_CHARACTERS {
        std::fs::create_dir(library.join(format!("character-profile-{number:024x}-{number:016x}"))).unwrap();
    }
    // Something else in the folder takes no character's place.
    std::fs::write(library.join("desktop.ini"), "").unwrap();
    let corin = save("Corin").unwrap();
    let refused = save("Wren").unwrap_err();
    assert!(refused.message().starts_with("Your character library is full."), "{}", refused.message());
    assert_eq!(save("Corin").unwrap(), corin, "a character already saved is answered again");

    let mut skipped = 0;
    let listed = saved_characters(&folder.0, &mut |_, _| skipped += 1).unwrap();
    assert_eq!(listed.len(), 2);
    for character in [&tamsin, &corin] {
        assert!(listed.iter().any(|listed| listed.item == character.catalog_payload()));
    }
    // The unreadable folders and the other file.
    assert_eq!(skipped, MAX_SAVED_CHARACTERS - 2 + 1);
    let chat = chat_catalog(&folder.0).unwrap();
    assert_eq!(chat["cards"].as_array().unwrap().len(), 2);
    assert_eq!(chat["unreadable_count"], skipped);

    let said = format!("permanently delete {}", tamsin.artifact_id);
    delete_character_profile(&folder.0, &tamsin.artifact_id, &tamsin.content_sha256, &said, false).unwrap();
    save("Wren").expect("a deleted character makes room for one more");
}
