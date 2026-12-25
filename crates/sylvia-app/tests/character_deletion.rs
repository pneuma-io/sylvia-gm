//! Deleting a saved character leaves nothing of it in the player's folder, except the file its
//! picture is read from while something still shows that. Every text here was written for this test,
//! and the picture shows nothing.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_card_import::{
    confirm_card_preview, confirm_lorebook_preview, imported_portrait, stage_card_preview,
};
use sylvia_app::character_chat::{chat_projection, create_chat, CreateChat};
use sylvia_app::character_deletion::{
    delete_character_profile, delete_lorebook, picture_original, release_import_original,
};
use sylvia_app::lorebook_library::started_with_lore;
use sylvia_app::reusable_participants::{
    delete_reusable_participant, kept_picture, save_reusable_participant, ReusableParticipant,
};
use sylvia_base::{b64, Json, JsonMap};
use sylvia_domain::authority::{PackageLockEntry, PackageRole};

struct Folder(PathBuf);
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Folder {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("sylvia-delete-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("storage")).unwrap();
        Self(root)
    }

    fn storage(&self) -> PathBuf {
        self.0.join("storage")
    }

    /// The file previewed: what the preview says.
    fn preview(&self, file: &Json) -> Json {
        let path = self.0.join("chosen.json");
        std::fs::write(&path, file.to_string()).unwrap();
        Json::Object(stage_card_preview(&self.storage(), &path).unwrap())
    }

    fn import(&self, file: &Json, item: Option<usize>) -> Json {
        let digest = self.preview(file)["source_sha256"].as_str().unwrap().to_owned();
        confirm_card_preview(&self.storage(), &digest, item, None).unwrap()["profile"].clone()
    }

    fn delete(&self, character: &Json, in_a_campaign: bool) -> bool {
        let (id, sha) = (character["id"].as_str().unwrap(), character["content_sha256"].as_str().unwrap());
        let said = format!("permanently delete {id}");
        delete_character_profile(&self.storage(), id, sha, &said, in_a_campaign).unwrap()
    }

    /// Every file in the player's folder.
    fn files(&self) -> Vec<String> {
        fn walk(root: &Path, folder: &Path, files: &mut Vec<String>) {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(root, &path, files);
                } else {
                    files.push(path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/"));
                }
            }
        }
        let mut files = Vec::new();
        walk(&self.storage(), &self.storage(), &mut files);
        files.sort();
        files
    }
}

/// A character with a picture and a setting only its own app uses.
fn tamsin() -> Json {
    let header = [&40u32.to_be_bytes()[..], &40u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        [&(data.len() as u32).to_be_bytes(), kind, data, &crc.sum().to_be_bytes()].concat()
    };
    let picture = [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &header),
        chunk(b"IDAT", b"picture"),
        chunk(b"IEND", b""),
    ];
    json!({"type": "marinara_character", "version": 1, "data": {
        "spec": "chara_card_v2", "spec_version": "2.0",
        "avatar": format!("data:image/png;base64,{}", b64::b64encode(&picture.concat())),
        "data": {"name": "Tamsin Rook", "description": "Keeps the ferry.", "first_mes": "You're late.",
            "extensions": {"talkativeness": "0.4"}},
    }})
}

#[test]
fn a_deleted_character_leaves_nothing_and_can_come_back() {
    let folder = Folder::new("whole");
    let bram = json!({"spec": "chara_card_v2", "data": {"name": "Old Bram", "description": "Mends nets."}});
    folder.import(&bram, None);
    let before = folder.files();

    let saved = folder.import(&tamsin(), None);
    assert!(folder.files().len() > before.len());
    // The same file picked again, and not saved.
    folder.preview(&tamsin());
    assert!(folder.delete(&saved, false));
    assert_eq!(folder.files(), before);
    assert!(!folder.delete(&saved, false), "already gone");

    assert_eq!(folder.import(&tamsin(), None), saved, "the same file brings the same character back");
}

#[test]
fn only_the_confirmed_character_is_deleted() {
    let folder = Folder::new("confirmed");
    let saved = folder.import(&tamsin(), None);
    let (id, sha) = (saved["id"].as_str().unwrap(), saved["content_sha256"].as_str().unwrap());
    let said = format!("permanently delete {id}");
    let before = folder.files();
    for (id, sha, said) in [
        ("../character-profiles", sha, "permanently delete ../character-profiles"),
        (id, &"0".repeat(64)[..], &said[..]),
        (id, sha, "delete it"),
    ] {
        assert!(delete_character_profile(&folder.storage(), id, sha, said, false).is_err(), "{id} {said}");
    }
    assert_eq!(folder.files(), before);
}

#[test]
fn a_file_of_two_personas_stays_until_both_are_deleted() {
    let folder = Folder::new("two");
    let personas = json!({
        "personas": {"one.png": "Wren", "two.png": "Captain Hale"},
        "persona_descriptions": {
            "one.png": {"description": "A courier with a limp.", "position": 0},
            "two.png": {"description": "Watches the harbour.", "position": 0},
        },
        "default_persona": null,
    });
    let digest = folder.preview(&personas)["source_sha256"].as_str().unwrap().to_owned();
    let [first, second] = [0, 1].map(|item| {
        confirm_card_preview(&folder.storage(), &digest, Some(item), None).unwrap()["profile"].clone()
    });
    assert!(folder.delete(&first, false));
    let kept = format!("character-card-imports/{digest}/source.bin");
    assert!(folder.files().contains(&kept), "the other persona still has its file");
    assert!(folder.delete(&second, false));
    assert_eq!(folder.files(), Vec::<String>::new());
}

/// The file saved as a lorebook under this name.
fn import_lorebook(folder: &Folder, name: &str) -> Json {
    let file =
        json!({"entries": {"0": {"uid": 0, "comment": "The bell", "content": "It rings at low tide."}}});
    let digest = folder.preview(&file)["source_sha256"].as_str().unwrap().to_owned();
    confirm_lorebook_preview(&folder.storage(), &digest, name).unwrap()["lorebook"].clone()
}

#[test]
fn a_deleted_lorebook_leaves_nothing_once_no_other_came_from_its_file() {
    let folder = Folder::new("lorebook");
    folder.import(&tamsin(), None);
    let before = folder.files();
    let [first, second] = ["Saltmarsh", "Low Tide"].map(|name| import_lorebook(&folder, name));
    let delete = |book: &Json| {
        let (id, sha) = (book["id"].as_str().unwrap(), book["content_sha256"].as_str().unwrap());
        delete_lorebook(&folder.storage(), id, sha, &format!("permanently delete {id}")).unwrap()
    };
    assert!(delete(&first));
    let kept = folder.files().iter().filter(|file| file.starts_with("character-card-imports/")).count();
    assert_eq!(kept, 4, "the character's file and the other lorebook's, two parts each");
    assert!(delete(&second));
    assert_eq!(folder.files(), before);
    assert!(!delete(&second), "already gone");
}

/// A Start that was interrupted goes on without the lore of what the player has deleted since.
#[test]
fn an_interrupted_start_begins_without_a_deleted_lorebook() {
    let folder = Folder::new("start");
    let mut card = tamsin();
    card["data"]["data"]["character_book"] =
        json!({"entries": [{"keys": ["ferry"], "content": "It leaks."}]});
    let (character, book) = (folder.import(&card, None), import_lorebook(&folder, "Saltmarsh"));
    let input = json!({"lorebooks": [
        {"character_id": character["id"], "content_sha256": character["content_sha256"]},
        {"lorebook_id": book["id"], "content_sha256": book["content_sha256"]},
    ]});
    let input: JsonMap = input.as_object().unwrap().clone();
    let lore = || started_with_lore(&folder.storage(), &input).unwrap().len();
    assert_eq!(lore(), 2);
    folder.delete(&character, false);
    assert_eq!(lore(), 1);
    let id = book["id"].as_str().unwrap();
    let sha = book["content_sha256"].as_str().unwrap();
    delete_lorebook(&folder.storage(), id, sha, &format!("permanently delete {id}")).unwrap();
    assert_eq!(lore(), 0);
}

#[test]
fn a_picture_stays_while_a_campaign_or_a_character_file_shows_it() {
    let folder = Folder::new("picture");
    let saved = folder.import(&tamsin(), None);
    let digest = saved["import_source_sha256"].as_str().unwrap();
    let art = format!("imported-{digest}");
    // A Character File made from her: only what says so is read here.
    let file = format!("participant-{}-{}", "a".repeat(24), "b".repeat(16));
    let record = folder.storage().join("participants").join(&file);
    std::fs::create_dir_all(&record).unwrap();
    let source =
        json!({"artifact_id": saved["id"], "content_sha256": saved["content_sha256"], "name": "Tamsin Rook"});
    std::fs::write(record.join("record.json"), json!({"source_profile": source}).to_string()).unwrap();

    assert!(folder.delete(&saved, true));
    assert_eq!(kept_picture(&folder.storage(), &file).as_deref(), Some(art.as_str()));
    let release = |in_a_campaign| {
        release_import_original(&folder.storage(), picture_original(&art).unwrap(), in_a_campaign).unwrap()
    };
    // The campaign goes, then the Character File.
    release(false);
    assert!(imported_portrait(&folder.storage(), &art).is_some(), "the Character File still shows it");
    std::fs::remove_dir_all(&record).unwrap();
    release(true);
    assert!(imported_portrait(&folder.storage(), &art).is_some(), "a campaign still shows it");
    release(false);
    assert_eq!(imported_portrait(&folder.storage(), &art), None);
    assert_eq!(folder.files(), Vec::<String>::new());
}

/// Repairing or adapting a Character File saves a new one, and so does copying it.
#[test]
fn a_file_made_from_a_character_file_after_the_character_is_deleted_has_its_picture() {
    let folder = Folder::new("later-file");
    let saved = folder.import(&tamsin(), None);
    let art = format!("imported-{}", saved["import_source_sha256"].as_str().unwrap());
    let source =
        json!({"artifact_id": saved["id"], "content_sha256": saved["content_sha256"], "name": "Tamsin Rook"});
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let authority = bundled.bundled_rift_authority().unwrap();
    let ruleset = &authority.ruleset;
    let package = PackageLockEntry::new(
        &ruleset.package_id,
        &ruleset.version,
        &ruleset.content_sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    let declaration = bundled.bundled_rift_participant_declaration().unwrap();
    let starters = std::fs::read_to_string(root.join("app-data/campaign/srd-starters.json")).unwrap();
    let starter = &serde_json::from_str::<Json>(&starters).unwrap()[0];
    let make = |operation: &str, source: &Json| {
        save_reusable_participant(
            &folder.storage(),
            operation,
            "player_character",
            starter["summary"].as_str().unwrap(),
            &starter["authored_profile"],
            &starter["participant"],
            &starter["entity_state"],
            &package,
            &declaration,
            &authority.setting,
            None,
            None,
            Some(source),
        )
        .unwrap()
    };
    let remove = |file: &ReusableParticipant| {
        let said = format!("permanently delete {}", file.artifact_id);
        delete_reusable_participant(&folder.storage(), &file.artifact_id, &file.content_sha256, &said)
            .unwrap();
        release_import_original(&folder.storage(), picture_original(&art).unwrap(), false).unwrap();
    };

    let first = make("first", &source);
    assert_eq!(kept_picture(&folder.storage(), &first.artifact_id), None, "the character still has it");
    assert!(folder.delete(&saved, false));
    let later = make("later", &source);
    assert_eq!(kept_picture(&folder.storage(), &later.artifact_id).as_deref(), Some(art.as_str()));
    // Made from another character, whose picture nobody keeps.
    let other = json!({"artifact_id": format!("character-profile-{}-{}", "c".repeat(24), "d".repeat(16)),
        "content_sha256": "d".repeat(64), "name": "Someone Else"});
    let stranger = make("stranger", &other);
    assert_eq!(kept_picture(&folder.storage(), &stranger.artifact_id), None);

    remove(&first);
    assert!(imported_portrait(&folder.storage(), &art).is_some(), "the later file still shows it");
    remove(&later);
    assert_eq!(imported_portrait(&folder.storage(), &art), None);
}

#[test]
fn a_chat_with_a_deleted_character_can_still_be_read() {
    let folder = Folder::new("chat");
    let saved = folder.import(&tamsin(), None);
    let chat = create_chat(
        &folder.storage(),
        &CreateChat {
            operation_id: "chat",
            artifact_id: saved["id"].as_str().unwrap(),
            expected_content_sha256: saved["content_sha256"].as_str().unwrap(),
            user_name: Some("Wren"),
            provider_id: "standin",
            model_id: "standin/one",
        },
    )
    .unwrap();
    assert_eq!(chat_projection(&folder.storage(), &chat).unwrap()["card_available"], true);
    folder.delete(&saved, false);
    let shown = chat_projection(&folder.storage(), &chat).unwrap();
    assert_eq!(shown["card_available"], false);
    assert_eq!(shown["character"]["name"], "Tamsin Rook");
    assert_eq!(shown["messages"][0]["text"], "You're late.");
}
