//! The settings another app kept in a character file stay in the player's library. Each way a
//! saved character reaches a model, or a campaign, is given the character without them. Every
//! text here was written for these tests.

use serde_json::json;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_agent::builder::character_profile_tools::character_profile_tools;
use sylvia_app::character_card_import::{
    confirm_card_preview, save_character_card_import, stage_card_preview,
};
use sylvia_app::character_chat::persona_prompt;
use sylvia_app::character_profiles::{load_character_profile, CharacterProfile};
use sylvia_app::no_ruleset_party::{resolve_party, saved_card, PlayerChoice, PARTY_INPUT_KEY};
use sylvia_base::{Json, JsonMap};

/// In every setting of the test's file, and in nothing the character itself says.
const SETTING: &str = "Quillon setting";
/// In the text of the character and of its lorebook.
const STORY: &str = "Saltmarsh";

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-kept-settings-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(path.join("workspace")).unwrap();
        Self(path)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A character with a setting everywhere a file may hold one.
fn card() -> Vec<u8> {
    let setting = |place: &str| format!("{SETTING}: {place}");
    json!({
        "spec": "chara_card_v3", "spec_version": "3.0", "other_app": setting("beside the character"),
        "data": {
            "name": "Tamsin Rook", "description": "Keeps the Saltmarsh ferry.", "first_mes": "You're late.",
            "system_prompt": setting("system prompt"), "post_history_instructions": setting("after history"),
            "house_style": setting("unknown field"),
            "extensions": {"depth_prompt": {"prompt": setting("character's note"), "depth": 4},
                "world": setting("linked lorebook")},
            "character_book": {
                "name": "Saltmarsh", "extensions": {"window": setting("lorebook")},
                "entries": [{"keys": ["ferry"], "content": "The Saltmarsh ferry stops at dark.", "enabled": true,
                    "insertion_order": 1, "extensions": {"window": setting("lorebook entry")}}],
            },
        },
    })
    .to_string()
    .into_bytes()
}

fn saved(folder: &Folder) -> CharacterProfile {
    let saved = save_character_card_import(&folder.0, "kept-settings", &card(), None).unwrap();
    load_character_profile(&folder.0, saved["id"].as_str().unwrap(), None).unwrap()
}

/// `text` tells the story and holds none of the settings, by their words or their name.
fn tells_only_the_story(text: &str, place: &str) {
    assert!(text.contains(STORY), "{place} lost the character: {text}");
    holds_no_setting(text, place);
}

fn holds_no_setting(text: &str, place: &str) {
    assert!(!text.contains(SETTING) && !text.contains("foreign_configuration"), "{place}: {text}");
}

#[test]
fn the_library_keeps_the_settings_where_the_file_had_them() {
    let folder = Folder::new("library");
    let profile = saved(&folder).profile;
    let kept = |value: &Json, places: &[&str]| {
        let text = value.to_string();
        for place in places {
            assert!(text.contains(&format!("{SETTING}: {place}")), "{place} was not kept: {text}");
        }
    };
    kept(
        &profile["foreign_configuration"],
        &["beside the character", "system prompt", "after history", "unknown field", "character's note"],
    );
    kept(&profile["import_source"]["linked_lorebook"], &["linked lorebook"]);
    kept(&profile["lore"]["foreign_configuration"], &["lorebook"]);
    kept(&profile["lore"]["entries"][0]["foreign_configuration"], &["lorebook entry"]);
}

#[test]
fn the_builders_tools_show_none_of_the_settings() {
    let folder = Folder::new("builder");
    let profile = saved(&folder);
    let workspace = folder.0.join("workspace");
    std::fs::write(workspace.join("card.json"), card()).unwrap();
    let storage = folder.0.clone();
    let import_storage = folder.0.clone();
    let tools = character_profile_tools(
        &workspace,
        Arc::new(|_: &[u8]| Ok(JsonMap::new())),
        Arc::new(move |id: &str, digest: &str| load_character_profile(&storage, id, Some(digest))),
        Some(Arc::new(move |data: &[u8]| save_character_card_import(&import_storage, "again", data, None))),
    )
    .unwrap();
    let call = |name: &str, arguments: Json| {
        let tool = tools.iter().find(|tool| tool.name == name).unwrap();
        (tool.handler)(arguments.as_object().unwrap()).unwrap()
    };
    let source =
        json!({"artifact_id": profile.artifact_id, "expected_content_sha256": profile.content_sha256});
    let with = |more: Json| {
        let mut arguments = source.as_object().unwrap().clone();
        arguments.extend(more.as_object().unwrap().clone());
        Json::Object(arguments)
    };

    for section in profile.profile.as_object().unwrap().keys() {
        let answer = call("read_character_profile_section", with(json!({"section": section})));
        assert!(!answer.to_string().contains(SETTING), "{section}: {answer}");
        assert!(section != "foreign_configuration" || answer["success"] == false, "{answer}");
    }
    let lore = call("read_character_profile_section", with(json!({"section": "lore"})));
    tells_only_the_story(&lore.to_string(), "the lore section");
    let entry = profile.profile["lore"]["entries"][0]["id"].as_str().unwrap();
    let entry = call("read_character_profile_section", with(json!({"section": "lore", "entry_id": entry})));
    tells_only_the_story(&entry.to_string(), "one lore entry");

    // Where the character came from: its file, and nothing the file says.
    let origin = call("read_character_profile_section", with(json!({"section": "import_source"})));
    let origin: BTreeSet<&str> = origin["content"].as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(origin, BTreeSet::from(["byte_count", "container", "format", "sha256"]));

    let preview = call("preview_character_card_import", json!({"path": "card.json"}));
    tells_only_the_story(&preview["profile_preview"].to_string(), "the previewed character");
    assert!(!preview.to_string().contains(SETTING), "the preview's report: {preview}");
    let imported =
        call("import_character_card", json!({"path": "card.json", "expected_version": preview["version"]}));
    assert_eq!(imported["published"], true, "{imported}");
    assert!(!imported.to_string().contains(SETTING), "the import's answer: {imported}");

    let opened = call("open_character_profile", with(json!({"destination_path": "draft.json"})));
    assert_eq!(opened["success"], true, "{opened}");
    let draft = std::fs::read_to_string(workspace.join("draft.json")).unwrap();
    tells_only_the_story(&draft, "the opened draft");
    let checked = call("check_character_profile_draft", json!({"path": "draft.json"}));
    assert_eq!(checked["valid"], true, "{checked}");
}

#[test]
fn a_campaign_and_its_game_master_get_the_character_without_the_settings() {
    let folder = Folder::new("campaign");
    let profile = saved(&folder);
    let player = PlayerChoice::Card(profile.artifact_id.clone());
    let party = resolve_party(&folder.0, &player, &[], 5, &BTreeSet::new()).unwrap();
    tells_only_the_story(&Json::Array(party.clone()).to_string(), "the campaign's saved party");

    // 0.4.2 saved the whole card, which the Game Master can look up in that campaign.
    let mut member = party[0].clone();
    member["card"] = profile.snapshot();
    let canonical_input = JsonMap::from_iter([(PARTY_INPUT_KEY.to_owned(), json!([member]))]);
    let card = saved_card(&canonical_input, member["record_id"].as_str().unwrap()).unwrap();
    tells_only_the_story(&card.to_string(), "the Game Master's look-up");
}

/// The character the player's import saves, with this answer to its note.
fn imported(name: &str, card: &Json, note: &str) -> (Folder, CharacterProfile) {
    let folder = Folder::new(name);
    let file = folder.0.join("workspace").join("card.json");
    std::fs::write(&file, card.to_string()).unwrap();
    let staged = stage_card_preview(&folder.0, &file).unwrap();
    let digest = staged["source_sha256"].as_str().unwrap();
    let reply = confirm_card_preview(&folder.0, digest, None, Some(note)).unwrap();
    let saved = load_character_profile(&folder.0, reply["profile"]["id"].as_str().unwrap(), None).unwrap();
    (folder, saved)
}

/// The character's note comes in only as the player leaves it, as the end of the description: the
/// saved character is the one a file with that description and no note gives, so nothing that
/// reads it can tell the two apart. Taken out, no word of it is saved with the character.
#[test]
fn the_characters_note_is_only_ever_description() {
    let with_note: Json = serde_json::from_slice(&card()).unwrap();
    let described = |description: &str| {
        let mut card = with_note.clone();
        card["data"]["description"] = description.into();
        card["data"]["extensions"]["depth_prompt"].as_object_mut().unwrap().shift_remove("prompt");
        card
    };
    for (name, note, description) in [
        ("note-kept", " Tamsin never swims. ", "Keeps the Saltmarsh ferry.\n\nTamsin never swims."),
        ("note-removed", "  ", "Keeps the Saltmarsh ferry."),
    ] {
        let (folder, saved) = imported(name, &with_note, note);
        let (_other, plain) = imported(&format!("{name}-plain"), &described(description), "");
        let without_source = |profile: &CharacterProfile| {
            let mut profile = profile.profile.clone();
            profile.as_object_mut().unwrap().shift_remove("import_source");
            profile
        };
        assert_eq!(without_source(&saved), without_source(&plain), "{name}");
        assert_eq!(saved.profile["biography"]["description"], description);
        assert!(!saved.profile.to_string().contains(&format!("{SETTING}: character's note")), "{name}");
        assert_eq!(
            saved.profile["foreign_configuration"]["settings"]["extensions"]["depth_prompt"],
            json!({"depth": 4})
        );

        // Where a model reads the character: Character chat, and a campaign's party.
        let told = |text: String, place: &str| {
            assert_eq!(
                text.matches("Tamsin never swims.").count(),
                usize::from(name == "note-kept"),
                "{place}: {text}"
            );
            tells_only_the_story(&text, place);
        };
        let chat = persona_prompt(&saved.profile, "Wren");
        assert_eq!(chat, persona_prompt(&plain.profile, "Wren"));
        told(chat, "Character chat");
        let player = PlayerChoice::Card(saved.artifact_id.clone());
        let party = resolve_party(&folder.0, &player, &[], 5, &BTreeSet::new()).unwrap();
        told(party[0]["card"].to_string(), "the campaign's saved party");
    }
}

#[test]
fn character_chat_is_given_none_of_the_settings() {
    let folder = Folder::new("chat");
    tells_only_the_story(&persona_prompt(&saved(&folder).profile, "Wren"), "Character chat");
}
