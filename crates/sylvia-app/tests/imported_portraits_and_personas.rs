//! The picture and the persona in a character file: what the player sees of them, what is kept, and
//! that a model is told the same with a picture as without. Every text here was written for these
//! tests, and no picture shows anything.

use serde_json::json;
use std::path::PathBuf;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_card_import::{
    confirm_card_preview, imported_portrait, load_import_original, preview_character_card,
    preview_characters, save_character_card_import, stage_card_preview,
};
use sylvia_app::character_chat::{chat_catalog, persona_prompt};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_app::portraits::{portrait_image, portraits_for, Cast, CastMember};
use sylvia_base::{b64, Json, JsonMap};

fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    [&(data.len() as u32).to_be_bytes(), kind, data, &crc.sum().to_be_bytes()].concat()
}

/// A PNG `side` pixels a side with these hidden texts. Nothing decodes it.
fn png(side: u32, texts: &[&str]) -> Vec<u8> {
    let header = [&side.to_be_bytes()[..], &side.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    let texts = texts.iter().flat_map(|text| chunk(b"tEXt", text.as_bytes())).collect();
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &header),
        texts,
        chunk(b"IDAT", b"picture"),
        chunk(b"IEND", b""),
    ]
    .concat()
}

fn embedded(card: &Json) -> String {
    format!("chara\0{}", b64::b64encode(card.to_string().as_bytes()))
}

fn address(kind: &str, bytes: &[u8]) -> String {
    format!("data:image/{kind};base64,{}", b64::b64encode(bytes))
}

fn tavern_card() -> Json {
    json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": "Tamsin Rook", "description": "Keeps the Saltmarsh ferry.", "first_mes": "You're late.",
    }})
}

fn marinara_character(avatar: Option<String>) -> Json {
    let mut file = json!({"type": "marinara_character", "version": 1, "data": {
        "spec": "chara_card_v2", "spec_version": "2.0", "metadata": {"comment": ""},
        "data": {"name": "Corin Ashwell", "description": "Counts every boat."},
    }});
    if let Some(avatar) = avatar {
        file["data"]["avatar"] = avatar.into();
    }
    file
}

fn marinara_persona() -> Json {
    json!({
        "name": "Wren", "personaVersion": "1.1", "creator": "", "creatorNotes": "", "summary": "",
        "description": "A courier with a limp.", "personality": "Stubborn.", "scenario": "",
        "backstory": "Raised on the ferry.", "appearance": "Grey coat.", "mes_example": "",
        "tags": "[\"courier\"]", "nameAliases": "[\"Birdie\"]", "wardrobe": {"items": []}, "embedding": null,
    })
}

fn persona_backup() -> Json {
    json!({
        "personas": {"user-default.png": "Wren", "second.png": "Captain Hale", "third.png": " "},
        "persona_descriptions": {
            "user-default.png": {"description": "A courier with a sealed letter.", "position": 0},
            "second.png": {"description": "", "position": 0, "title": "Harbour watch"},
        },
        "default_persona": null,
    })
}

/// A storage folder and the player's files, removed at the end.
struct Folders(PathBuf);

impl Folders {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("sgpic-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("files")).unwrap();
        Self(root)
    }

    fn storage(&self) -> PathBuf {
        self.0.join("storage")
    }

    fn stage(&self, name: &str, bytes: &[u8]) -> JsonMap {
        let path = self.0.join("files").join(name);
        std::fs::write(&path, bytes).unwrap();
        stage_card_preview(&self.storage(), &path).unwrap_or_else(|error| panic!("{name}: {error:?}"))
    }

    fn import(&self, name: &str, bytes: &[u8]) -> Json {
        let staged = self.stage(name, bytes);
        let saved =
            confirm_card_preview(&self.storage(), staged["source_sha256"].as_str().unwrap(), None, None)
                .unwrap();
        let id = saved["profile"]["id"].as_str().unwrap();
        load_character_profile(&self.storage(), id, None).unwrap().profile
    }

    /// The picture a preview or a listed character names.
    fn picture(&self, shown: Option<&Json>) -> Option<(String, Vec<u8>)> {
        let image = imported_portrait(&self.storage(), shown?.as_str()?)?;
        let (kind, encoded) = image.split_once(";base64,").unwrap();
        Some((kind.to_owned(), b64::b64decode_validate(encoded).unwrap()))
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_picture_shows_before_the_character_is_saved_and_after_without_its_hidden_text() {
    let folders = Folders::new("shows");
    let jpeg = b"\xff\xd8\xff\xc0\x00\x0b\x08\x01\x2c\x00\xc8\x01\x01\x11\x00\xff\xd9".to_vec();
    let plain = png(400, &[]);
    let files = [
        (
            "card.png",
            png(400, &[&embedded(&tavern_card()), "note\0Drawn by hand"]),
            "image/png",
            plain.clone(),
        ),
        (
            "native.json",
            marinara_character(Some(address("png", &png(400, &["note\0Drawn by hand"])))).to_string().into(),
            "image/png",
            plain,
        ),
        (
            "jpeg.json",
            marinara_character(Some(address("jpeg", &jpeg))).to_string().into(),
            "image/jpeg",
            jpeg,
        ),
    ];
    for (name, source, kind, shown) in files {
        let staged = folders.stage(name, &source);
        let expected = Some((format!("data:{kind}"), shown));
        assert_eq!(folders.picture(staged.get("portrait")), expected, "{name}: in the preview");
        let digest = staged["source_sha256"].as_str().unwrap();
        confirm_card_preview(&folders.storage(), digest, None, None).unwrap();
        assert_eq!(folders.picture(staged.get("portrait")), expected, "{name}: once saved");
        assert_eq!(
            load_import_original(&folders.storage(), digest).unwrap(),
            source,
            "{name}: kept as it was"
        );
    }
    let cards = chat_catalog(&folders.storage()).unwrap()["cards"].as_array().unwrap().clone();
    assert_eq!(cards.len(), 3);
    assert!(cards.iter().all(|card| folders.picture(card.get("portrait")).is_some()), "{cards:?}");
}

#[test]
fn a_picture_that_cannot_be_shown_is_named_and_the_character_comes_in() {
    let folders = Folders::new("faults");
    let mut torn = png(400, &[]);
    torn.truncate(40);
    for (name, avatar, why) in [
        ("torn", address("png", &torn), "damaged"),
        ("vast", address("png", &png(9000, &[])), "8,192"),
        ("flat", address("png", &png(0, &[])), "damaged"),
        ("drawing", address("svg+xml", b"<svg/>"), "not a PNG, JPEG or WebP picture"),
        ("elsewhere", "https://example.test/corin.png".to_owned(), "not stored in the file"),
    ] {
        let source = marinara_character(Some(avatar)).to_string();
        let staged = folders.stage(&format!("{name}.json"), source.as_bytes());
        let left_out = staged["conversion_preview"]["left_out"].to_string();
        assert!(left_out.contains("Portrait (") && left_out.contains(why), "{name}: {left_out}");
        assert!(!staged.contains_key("portrait"), "{name}");
        let digest = staged["source_sha256"].as_str().unwrap();
        assert_eq!(imported_portrait(&folders.storage(), &format!("imported-{digest}")), None, "{name}");
        let saved = confirm_card_preview(&folders.storage(), digest, None, None).unwrap();
        assert_eq!(saved["profile"]["name"], "Corin Ashwell", "{name}");
    }
    let none = folders.stage("none.json", marinara_character(None).to_string().as_bytes());
    assert!(!none.contains_key("portrait") && !none["conversion_preview"].to_string().contains("Portrait"));
    for unknown in ["imported-", "imported-../x", "imported-ABC", "srd-starter-cleric", ""] {
        assert_eq!(imported_portrait(&folders.storage(), unknown), None, "{unknown}");
    }
}

/// Marinara Engine keeps a character's old card file as its picture, texts and all.
#[test]
fn a_key_hidden_in_a_picture_is_not_kept() {
    let folders = Folders::new("key");
    let key = ["sk-", &"a1B2".repeat(12)].concat();
    let mut old_card = tavern_card();
    old_card["data"]["extensions"] = json!({"helper": {"api_key": key}});
    for (name, hidden) in [("card", embedded(&old_card)), ("text", format!("note\0{key}"))] {
        let picture = address("png", &png(400, &[&hidden]));
        let mut file = marinara_character(Some(picture.clone()));
        // Two more after it, in a list and beside it: finding one does not end the search.
        file["data"]["gallery"] = json!([picture, picture]);
        file["data"]["zoomed"] = picture.into();
        let staged = folders.stage(&format!("{name}.json"), file.to_string().as_bytes());
        assert!(staged["conversion_preview"]["warnings"].to_string().contains("key or password"), "{name}");
        let digest = staged["source_sha256"].as_str().unwrap();
        confirm_card_preview(&folders.storage(), digest, None, None).unwrap();
        let kept: Json =
            serde_json::from_slice(&load_import_original(&folders.storage(), digest).unwrap()).unwrap();
        let data = &kept["data"];
        for (at, picture) in [&data["avatar"], &data["gallery"][0], &data["gallery"][1], &data["zoomed"]]
            .into_iter()
            .enumerate()
        {
            let picture = picture.as_str().unwrap().split_once(";base64,").unwrap().1;
            let bytes = b64::b64decode_validate(picture).unwrap();
            assert_eq!(bytes, png(400, &[]), "{name} {at}: only the picture is kept");
        }
        assert_eq!(folders.picture(staged.get("portrait")).unwrap().1, png(400, &[]), "{name}");
    }
}

#[test]
fn a_model_is_told_the_same_with_a_picture_as_without() {
    let folders = Folders::new("model");
    let with = folders.import("with.png", &png(400, &[&embedded(&tavern_card())]));
    let without = folders.import("without.json", tavern_card().to_string().as_bytes());
    assert_ne!(with["assets"], without["assets"], "only one has a picture");
    assert_eq!(persona_prompt(&with, "Wren"), persona_prompt(&without, "Wren"));
}

#[test]
fn a_marinara_persona_is_a_character_of_the_players_own() {
    let folders = Folders::new("marinara-persona");
    let mut fields = marinara_persona();
    fields["avatar"] = address("png", &png(400, &[])).into();
    let native = json!({"type": "marinara_persona", "version": 1, "data": fields}).to_string();
    let mut compatible = marinara_persona();
    compatible["extensions"] = json!({"marinara": {"source": "Marinara Engine compatibility export"}});
    for (name, source, pictured) in
        [("native.json", native, true), ("compatible.json", compatible.to_string(), false)]
    {
        let staged = folders.stage(name, source.as_bytes());
        assert_eq!(staged["persona"], true, "{name}");
        assert_eq!(folders.picture(staged.get("portrait")).is_some(), pictured, "{name}");
        assert!(staged["conversion_preview"].get("missing").is_none(), "{name}: {staged:?}");
        let profile = folders.import(name, source.as_bytes());
        assert_eq!(profile["name"], "Wren");
        assert_eq!(
            profile["biography"],
            json!({"description": "A courier with a limp.", "personality": "Stubborn.",
                "history": "Raised on the ferry.", "appearance": "Grey coat."}),
            "{name}"
        );
        assert_eq!(profile["identity"]["aliases"], json!(["Birdie"]), "{name}");
        assert_eq!(profile["metadata"]["tags"], json!(["courier"]), "{name}");
    }
    let cards = chat_catalog(&folders.storage()).unwrap()["cards"].as_array().unwrap().clone();
    assert!(cards.iter().all(|card| card["persona"] == true), "{cards:?}");
}

#[test]
fn a_persona_backup_offers_each_persona_and_saves_the_chosen_ones() {
    let folders = Folders::new("backup");
    let source = persona_backup().to_string();
    let staged = folders.stage("personas_backup.json", source.as_bytes());
    let items = staged["items"].as_array().unwrap();
    let names: Vec<&str> = items.iter().map(|item| item["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["Wren", "Captain Hale"]);
    for item in items {
        assert_eq!(item["persona"], true);
        assert!(item.get("portrait").is_none(), "the backup holds no pictures");
        assert!(item["conversion_preview"]["left_out"].to_string().contains("without a name (1)"), "{item}");
    }
    assert!(items[0]["conversion_preview"].get("missing").is_none());
    assert_eq!(items[1]["conversion_preview"]["missing"], json!(["Description"]));

    let digest = staged["source_sha256"].as_str().unwrap();
    let storage = folders.storage();
    assert!(confirm_card_preview(&storage, digest, None, None).is_err(), "one of several must be chosen");
    let first = confirm_card_preview(&storage, digest, Some(1), None).unwrap();
    assert_eq!(first["profile"]["name"], "Captain Hale");
    assert_eq!(
        confirm_card_preview(&storage, digest, Some(1), None).unwrap(),
        first,
        "asked again, answered again"
    );
    let second = confirm_card_preview(&storage, digest, Some(0), None).unwrap();
    assert_eq!(second["profile"]["name"], "Wren");
    assert!(confirm_card_preview(&storage, digest, Some(2), None).is_err());
    assert_eq!(chat_catalog(&storage).unwrap()["cards"].as_array().unwrap().len(), 2);

    // Where no one can choose, the file is refused with what to do.
    for refused in [
        preview_character_card(source.as_bytes()).err(),
        save_character_card_import(&storage, "builder", source.as_bytes(), None).err(),
    ] {
        assert!(refused.expect("several personas").message().contains("Settings"));
    }
    let mut one = persona_backup();
    one["personas"] = json!({"user-default.png": "Wren"});
    assert_eq!(preview_characters(one.to_string().as_bytes()).unwrap().len(), 1);
    assert_eq!(folders.import("one.json", one.to_string().as_bytes())["name"], "Wren");
}

/// A character given game stats keeps the way back to the import it was made from.
#[test]
fn a_party_member_made_from_an_import_shows_its_picture() {
    let folders = Folders::new("party");
    let staged = folders.stage("card.png", &png(400, &[&embedded(&tavern_card())]));
    let saved =
        confirm_card_preview(&folders.storage(), staged["source_sha256"].as_str().unwrap(), None, None)
            .unwrap();
    let saved = &saved["profile"];
    let made = format!("participant-{}-{}", "a".repeat(24), "b".repeat(16));
    let record = folders.storage().join("participants").join(&made);
    std::fs::create_dir_all(&record).unwrap();
    let source =
        json!({"artifact_id": saved["id"], "content_sha256": saved["content_sha256"], "name": saved["name"]});
    std::fs::write(record.join("record.json"), json!({"source_profile": source}).to_string()).unwrap();

    let member = |id: &str, file: &str| CastMember {
        id: id.into(),
        name: Some("Tamsin Rook".into()),
        character_file_id: Some(file.into()),
        id_only: true,
        ..CastMember::default()
    };
    let nobody = format!("participant-{}-{}", "c".repeat(24), "d".repeat(16));
    let cast =
        Cast { members: vec![member("tamsin", &made), member("stranger", &nobody)], ..Cast::default() };
    let bundled = BundledPackages::new(BundledSources {
        portraits_root: folders.0.join("no-portraits"),
        ..BundledSources::from_repository_root(
            &PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join(".."),
        )
    });
    let shown = portraits_for(&bundled, Some(&folders.storage()), cast.clone());
    let art = staged["portrait"].as_str().unwrap();
    assert_eq!(shown.actors.get("tamsin").map(String::as_str), Some(art));
    assert_eq!(shown.actors.get("stranger"), None);
    assert_eq!(shown.speakers.get("Tamsin Rook").map(String::as_str), Some(art));
    assert!(shown.frames.contains_key(art));

    // Where a player has no saved characters, as in the Combat Lab, no imported picture is looked for.
    assert!(portrait_image(&bundled, Some(&folders.storage()), art).is_some());
    assert_eq!(portrait_image(&bundled, None, art), None);
    assert!(portraits_for(&bundled, None, cast).actors.is_empty());
}
