//! The settings another app kept in a character file stay in the player's library, and so does which
//! file and picture the character came with. Each way a saved character reaches a model is given the
//! character without them, and a campaign without the settings. Every text here was written for these
//! tests.

use serde_json::json;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_agent::builder::character_profile_tools::{card_import, character_profile_tools, OpenedDrafts};
use sylvia_agent::builder::evidence::{builder_tool_evidence, tool_call_details};
use sylvia_agent::builder::tools::handlers::{builder_workspace_tools, Workspace};
use sylvia_app::character_card_import::{
    confirm_card_preview, save_character_card_import, stage_card_preview,
};
use sylvia_app::character_chat::persona_prompt;
use sylvia_app::character_pictures::{choose, follow, shown_looks};
use sylvia_app::character_profiles::{load_character_profile, save_character_profile, CharacterProfile};
use sylvia_app::no_ruleset_party::{resolve_party, saved_card, PlayerChoice, PARTY_INPUT_KEY};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::AuthorityStore;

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
        OpenedDrafts::default(),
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

/// A picture of one pixel.
const PICTURE: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVR4nGNgAAIAAAUAAXpeqz8AAAAASUVORK5CYII=";

#[test]
fn the_builder_is_not_told_which_file_or_picture_a_character_came_with() {
    let folder = Folder::new("picture");
    let persona = |name: &str| {
        json!({"type": "marinara_persona", "version": 1, "data": {
            "name": name, "personaVersion": "1.0", "description": "Rows the Saltmarsh ferry.",
            "avatar": format!("data:image/png;base64,{PICTURE}"),
        }})
    };
    let file = persona("Wren");
    let workspace = folder.0.join("workspace");
    std::fs::write(workspace.join("wren.json"), file.to_string()).unwrap();
    let saved = save_character_card_import(&folder.0, "wren", file.to_string().as_bytes(), None).unwrap();
    let load = |id: &Json| load_character_profile(&folder.0, id.as_str().unwrap(), None).unwrap();
    let wren = load(&saved["id"]);
    let art = wren.looks().portrait.expect("Wren has a picture");
    let checksum = art.strip_prefix("imported-").unwrap();
    // Marsh's file was never in the workspace, so no answer at all may hold its checksum.
    let marsh = persona("Marsh").to_string();
    let marsh = load(&save_character_card_import(&folder.0, "marsh", marsh.as_bytes(), None).unwrap()["id"]);
    let marsh_art = marsh.looks().portrait.expect("Marsh has a picture");
    let marsh_checksum = marsh_art.strip_prefix("imported-").unwrap();
    // The tools of the first turn after Sylvia is closed and opened again, with what the chat saved.
    let open_sylvia = || {
        let mut store =
            AuthorityStore::open_for_application_owner(&folder.0.join("authority.sqlite3"), None).unwrap();
        store.prepare_new_campaign_storage().unwrap();
        store
    };
    open_sylvia().create_builder_chat("chat", "standin", "standin/model", "Wren").unwrap();
    let turn = || {
        let chat = open_sylvia().session_context("chat").unwrap();
        let opened = OpenedDrafts::from_receipts(chat.messages.iter().map(|message| message.content()));
        let (saving, reading) = (folder.0.clone(), folder.0.clone());
        let mut tools = character_profile_tools(
            &workspace,
            Arc::new(move |data, source| {
                let saved = save_character_profile(&saving, &format!("copy {}", data.len()), data)?;
                if let Some(source) = source {
                    follow(&saving, &source.artifact_id, &saved.artifact_id)?;
                }
                Ok(saved.catalog_payload().as_object().unwrap().clone())
            }),
            Arc::new(move |id: &str, digest: &str| load_character_profile(&reading, id, Some(digest))),
            Some(card_import(folder.0.clone(), "builder".into())),
            opened.clone(),
        )
        .unwrap();
        let files = builder_workspace_tools(&Arc::new(Workspace::new(&workspace, true)), false).unwrap();
        tools.extend(files.into_iter().map(|tool| opened.following(tool)));
        tools
    };
    // An answer's `version` is the checksum of a workspace file the Builder can read itself.
    let tools = RefCell::new(turn());
    let call = |name: &str, arguments: Json| {
        let handler = tools.borrow().iter().find(|tool| tool.name == name).unwrap().handler.clone();
        let mut answer = handler(arguments.as_object().unwrap()).unwrap();
        assert!(!answer.to_string().contains(marsh_checksum), "{name} tells of the file: {answer}");
        save_receipt(&open_sylvia(), name, &arguments, &answer);
        let version = answer.as_object_mut().unwrap().shift_remove("version");
        // The note about a field a draft wrote names that field, and nothing else.
        not_told(&answer.to_string().replace(LEFT_OUT, ""), checksum);
        (answer, version.unwrap_or(Json::Null))
    };
    let exact = |character: &CharacterProfile, more: Json| {
        let mut arguments = json!({"artifact_id": character.artifact_id,
            "expected_content_sha256": character.content_sha256});
        arguments.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        arguments
    };

    for character in [&wren, &marsh] {
        for section in character.profile.as_object().unwrap().keys() {
            call("read_character_profile_section", exact(character, json!({"section": section})));
        }
    }
    let (preview, version) = call("preview_character_card_import", json!({"path": "wren.json"}));
    tells_only_the_story(&preview.to_string(), "the preview");
    let (imported, _) =
        call("import_character_card", json!({"path": "wren.json", "expected_version": version}));
    assert_eq!(load(&imported["id"]).looks(), wren.looks(), "an import the Builder makes has the picture");

    let open_as = |file: &str, character: &CharacterProfile| {
        let (opened, version) =
            call("open_character_profile", exact(character, json!({"destination_path": file})));
        assert_eq!(opened["success"], true, "{opened}");
        not_told(&std::fs::read_to_string(workspace.join(file)).unwrap(), checksum);
        version
    };
    let open = |file: &str| open_as(file, &wren);
    let edit = |file: &str, version: &Json, old: &str, new: &str| {
        let arguments = json!({"path": file, "expected_version": version, "old_text": old, "new_text": new});
        let (edited, version) = call("edit_file", arguments);
        assert_eq!(edited["success"], true, "{edited}");
        version
    };
    let write = |file: &str, version: Option<&Json>, text: &str| {
        let mut arguments = json!({"path": file, "content": text});
        if let Some(version) = version {
            arguments["expected_version"] = version.clone();
        }
        let (written, version) = call("write_file", arguments);
        assert_eq!(written["success"], true, "{written}");
        version
    };
    let publish = |file: &str, version: &Json| {
        let (checked, _) = call("check_character_profile_draft", json!({"path": file}));
        assert_eq!(checked["valid"], true, "{checked}");
        let arguments = json!({"path": file, "expected_version": version});
        let (saved, _) = call("publish_character_profile", arguments);
        let wrote = std::fs::read_to_string(workspace.join(file)).unwrap().contains("import_source");
        let note = checked["message"].as_str().unwrap_or_default();
        assert_eq!(
            (note.ends_with(LEFT_OUT), saved["message"] == LEFT_OUT),
            (wrote, wrote),
            "{checked} {saved}"
        );
        assert!(wrote || saved.get("message").is_none(), "{saved}");
        (load(&saved["id"]), note.contains("written anew"))
    };

    // Renamed, she is still the character that was opened, so she keeps the picture.
    let version = open("draft.json");
    let version = edit("draft.json", &version, "\"Wren\"", "\"Rook\"");
    let (rook, _) = publish("draft.json", &version);
    assert_eq!((rook.profile["name"].as_str(), rook.looks()), (Some("Rook"), wren.looks()));

    // So she does after more edits once Sylvia was closed and opened again.
    *tools.borrow_mut() = turn();
    let version = edit("draft.json", &version, "Rows the", "Mends the");
    let (later, told) = publish("draft.json", &version);
    assert_eq!((later.looks(), told), (wren.looks(), false));
    assert_eq!(later.profile["biography"]["description"], "Mends the Saltmarsh ferry.");

    // The player takes her picture off: a copy of her has none either, and the Builder isn't told.
    choose(&folder.0, &wren.artifact_id, false).unwrap();
    call("read_character_profile_section", exact(&wren, json!({"section": "identity"})));
    let hidden = open("hidden.json");
    let hidden = edit("hidden.json", &hidden, "Rows the", "Paints the");
    let looks = shown_looks(&folder.0, &publish("hidden.json", &hidden).0);
    assert_eq!((looks.portrait, looks.picture_removed), (None, true));
    choose(&folder.0, &wren.artifact_id, true).unwrap();

    // Marsh's copy keeps the picture, and nothing on the way told of the file.
    let version = open_as("marsh.json", &marsh);
    let version = edit("marsh.json", &version, "Rows the", "Paints the");
    assert_eq!(publish("marsh.json", &version).0.looks(), marsh.looks());
    assert!(!std::fs::read_to_string(workspace.join("marsh.json")).unwrap().contains(marsh_checksum));

    // An edit that doesn't name the version it changes, or names another, is refused. A receipt of one
    // that worked all the same doesn't make its result the opened character: it has no picture.
    open("bare.json");
    let edits = [Json::Null, "0".repeat(64).into()].map(|expected| {
        json!({"path": "bare.json", "expected_version": expected, "old_text": "Rows the", "new_text": "Burns the"})
    });
    for arguments in &edits {
        let (refused, _) = call("edit_file", arguments.clone());
        assert_eq!((&refused["success"], &refused["error_code"]), (&json!(false), &json!("stale_file")));
    }
    let bare = std::fs::read_to_string(workspace.join("bare.json")).unwrap();
    std::fs::write(workspace.join("bare.json"), bare.replace("Rows the", "Burns the")).unwrap();
    let (_, version) = call("read_file", json!({"path": "bare.json"}));
    for arguments in &edits {
        let worked = json!({"success": true, "path": "bare.json", "version": version});
        save_receipt(&open_sylvia(), "edit_file", arguments, &worked);
    }
    *tools.borrow_mut() = turn();
    let (bare, told) = publish("bare.json", &version);
    assert_eq!((bare.looks().portrait, told), (None, true));

    // Someone else gets no picture, written over her draft or at another path. Neither does a draft that
    // says it came with her file, with the right checksum.
    let mut other = wren.profile.clone();
    other["name"] = "Old Bram".into();
    other["biography"]["description"] = "Keeps the Saltmarsh light.".into();
    let (bram, told) = publish("draft.json", &write("draft.json", Some(&version), &other.to_string()));
    assert_eq!((bram.looks().portrait, told), (None, true));
    let (bram, told) = publish("bram.json", &write("bram.json", None, &other.to_string()));
    assert_eq!((bram.looks().portrait, told), (None, false));

    // Once the character it was opened from is gone, the copy is saved without a picture.
    let version = open("late.json");
    let version = edit("late.json", &version, "Rows the", "Sold the");
    std::fs::remove_dir_all(folder.0.join("character-profiles").join(&wren.artifact_id)).unwrap();
    assert_eq!(publish("late.json", &version).0.looks().portrait, None);
}

/// Save the receipt of a tool's `answer` in the chat, as a Builder turn does.
fn save_receipt(store: &AuthorityStore, name: &str, arguments: &Json, answer: &Json) {
    let saved = store.session_context("chat").unwrap().messages.len();
    let call = json!({"role": "assistant", "tool_calls": [
        {"id": "call", "function": {"name": name, "arguments": arguments.to_string()}},
    ]});
    let result = json!({"role": "tool", "tool_call_id": "call", "content": answer.to_string()});
    let calls = tool_call_details(&[call.as_object().unwrap().clone()]);
    let receipt = builder_tool_evidence(result.as_object().unwrap(), &calls).unwrap();
    let id = format!("receipt-{saved}");
    store.append_agent_message("chat", &id, SessionMessageKind::Evidence, &receipt, None).unwrap();
}

/// What the Builder is told when a draft names the file the character came with.
const LEFT_OUT: &str = "Sylvia left import_source out: only Sylvia writes it. Remove it from this file.";

/// `text` holds neither the checksum of a character's file, which is its picture's id, nor a mention of
/// it, nor which character a draft was opened from in the draft's own words.
fn not_told(text: &str, checksum: &str) {
    for place in [checksum, "import_source", "card://", "opened_from", "picture_removed", "no picture"] {
        assert!(!text.contains(place), "the Builder is told of the file: {text}");
    }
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
