//! Character files as SillyTavern and Marinara Engine write them, and files that are wrong: what comes
//! over, what the player is told, and what is kept. Every text here was written for these tests.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::character_card_import::{
    confirm_card_preview, preview_character_card, stage_card_preview, CardPreview, MAX_CARD_BYTES,
};
use sylvia_app::character_profiles::{load_character_profile, CharacterProfile};
use sylvia_base::{b64, Json, JsonMap};

fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    [&(data.len() as u32).to_be_bytes(), kind, data, &crc.sum().to_be_bytes()].concat()
}

/// A PNG of `side` pixels a side holding these text chunks. Nothing decodes the picture.
fn png_sized(side: u32, texts: &[(&[u8], Vec<u8>)]) -> Vec<u8> {
    let header = [&side.to_be_bytes()[..], &side.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    let mut png = [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header)].concat();
    for (kind, data) in texts {
        png.extend(chunk(kind, data));
    }
    png.extend(chunk(b"IDAT", b"picture"));
    png.extend(chunk(b"IEND", b""));
    png
}

fn embedded(keyword: &str, card: &Json) -> (&'static [u8], Vec<u8>) {
    (b"tEXt", format!("{keyword}\0{}", b64::b64encode(card.to_string().as_bytes())).into_bytes())
}

/// A character as SillyTavern 1.20.1 exports one it made: V3 by name, V2's fields, its old fields beside.
fn sillytavern(book: Option<Json>) -> Json {
    let mut card = json!({
        "name": "Tamsin Rook", "description": "Keeps the Saltmarsh ferry.", "personality": "Wary, dry.",
        "scenario": "The last crossing before dark.", "first_mes": "You're late, {{user}}.",
        "mes_example": "<START>\n{{char}}: Mind the third plank.", "creatorcomment": "Notes", "avatar": "none",
        "talkativeness": "0.5", "fav": false, "tags": ["ferry"], "spec": "chara_card_v3", "spec_version": "3.0",
        "data": {
            "name": "Tamsin Rook", "description": "Keeps the Saltmarsh ferry.", "personality": "Wary, dry.",
            "scenario": "The last crossing before dark.", "first_mes": "You're late, {{user}}.",
            "mes_example": "<START>\n{{char}}: Mind the third plank.", "creator_notes": "Notes",
            "system_prompt": "", "post_history_instructions": "", "tags": ["ferry"], "creator": "Me",
            "character_version": "1.2", "alternate_greetings": ["Coin first."],
            "extensions": {"talkativeness": "0.5", "fav": false, "world": "Saltmarsh Ferry",
                "depth_prompt": {"prompt": "", "depth": 4, "role": "system"}},
        },
        "create_date": "2026-12-22T11:00:00.000Z",
    });
    if let Some(book) = book {
        card["data"]["character_book"] = book;
    }
    card
}

/// A lorebook as SillyTavern embeds it: no `extensions` of its own, many settings on each entry.
fn sillytavern_book(count: usize) -> Json {
    let entries: Vec<Json> = (0..count)
        .map(|index| {
            json!({
                "id": index, "keys": [format!("isle {index}")], "secondary_keys": [], "comment": format!("Isle {index}"),
                "content": format!("Isle {index} keeps its own tides."), "constant": index == 1, "selective": true,
                "insertion_order": 100, "enabled": index != 2, "position": "before_char", "use_regex": true,
                "extensions": {"position": 0, "exclude_recursion": false, "display_index": index, "probability": 100,
                    "useProbability": true, "depth": 4, "group": "", "group_weight": 100, "role": null,
                    "sticky": 0, "cooldown": 0, "delay": 0, "match_persona_description": false,
                    "notes": "Another app's own setting for this entry. ".repeat(10)},
            })
        })
        .collect();
    json!({"entries": entries, "name": "Hundred Isles"})
}

/// A character as Marinara Engine 2.5.4 exports it for other apps: no lorebook is `null`.
fn marinara_compatible(name: &str) -> Json {
    json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": name, "summary": "", "description": "", "personality": "", "scenario": "", "first_mes": "",
        "mes_example": "", "creator_notes": "", "system_prompt": "", "post_history_instructions": "", "tags": [],
        "creator": "", "character_version": "1.0", "alternate_greetings": [], "character_book": null,
        "extensions": {"talkativeness": 0.5, "backstory": "", "appearance": ""},
    }})
}

fn marinara_native() -> Json {
    let mut data = marinara_compatible("Corin Ashwell")["data"].clone();
    data["description"] = "Counts every boat.".into();
    data["extensions"]["backstory"] = "Once a pilot.".into();
    data["extensions"]["appearance"] = "Ink on both cuffs.".into();
    json!({"type": "marinara_character", "version": 1, "exportedAt": "2026-12-22T12:12:00.633Z", "data": {
        "spec": "chara_card_v2", "spec_version": "2.0", "data": data, "spriteCatalog": {"version": 1},
        "avatar": "data:image/png;base64,iVBORw0KGgo=", "metadata": {"comment": ""},
    }})
}

fn read(card: &Json) -> CardPreview {
    let plain = preview_character_card(card.to_string().as_bytes()).expect("the JSON file reads");
    let png = preview_character_card(&png_sized(400, &[embedded("chara", card)])).expect("the PNG reads");
    for part in ["name", "biography", "portrayal", "greetings", "dialogue_examples", "lore", "metadata"] {
        assert_eq!(plain.profile.get(part), png.profile.get(part), "{part} is the same from either file");
    }
    plain
}

fn told(preview: &CardPreview, list: &str) -> String {
    preview.report().get(list).map(Json::to_string).unwrap_or_default()
}

fn refusal(source: &[u8]) -> String {
    preview_character_card(source).expect_err("the file is refused").message().to_owned()
}

/// A storage folder and a folder of the player's files, removed at the end.
struct Folders {
    root: PathBuf,
}

impl Folders {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("sgsrc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("storage")).unwrap();
        std::fs::create_dir_all(root.join("files")).unwrap();
        Self { root }
    }

    fn storage(&self) -> PathBuf {
        self.root.join("storage")
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.join("files").join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Every file's bytes under `folder`, joined.
fn everything(folder: &Path) -> Vec<u8> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        found.extend(if path.is_dir() { everything(&path) } else { std::fs::read(&path).unwrap() });
    }
    found
}

fn holds(bytes: &[u8], text: &str) -> bool {
    // As it is, and inside a longer base64 run at each alignment.
    let mut forms = vec![text.to_owned()];
    for shift in 0..3 {
        let run = b64::b64encode(&[&vec![b'x'; shift][..], text.as_bytes()].concat());
        forms.push(run[4..run.len() - 4].to_owned());
    }
    forms.iter().any(|form| bytes.windows(form.len()).any(|window| window == form.as_bytes()))
}

#[test]
fn a_sillytavern_character_comes_over_whole() {
    let preview = read(&sillytavern(None));
    let profile = Json::Object(preview.profile.clone());
    assert_eq!(profile["name"], "Tamsin Rook");
    assert_eq!(profile["biography"]["description"], "Keeps the Saltmarsh ferry.");
    assert_eq!(profile["biography"]["personality"], "Wary, dry.");
    assert_eq!(profile["portrayal"]["scenario"], "The last crossing before dark.");
    assert_eq!(profile["greetings"]["default"], "You're late, {{user}}.");
    assert_eq!(profile["greetings"]["alternatives"], json!(["Coin first."]));
    assert_eq!(profile["dialogue_examples"][0]["text"], "<START>\n{{char}}: Mind the third plank.");
    assert_eq!(profile["metadata"]["tags"], json!(["ferry"]));
    assert_eq!(profile["metadata"]["revision"], "1.2");
    assert_eq!((told(&preview, "missing"), told(&preview, "left_out")), (String::new(), String::new()));
}

#[test]
fn a_sillytavern_lorebook_comes_with_its_character() {
    let preview = read(&sillytavern(Some(sillytavern_book(4))));
    let lore = &preview.profile["lore"];
    assert_eq!(lore["name"], "Hundred Isles");
    let entries = lore["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 4);
    assert_eq!(entries[3]["content"], "Isle 3 keeps its own tides.");
    assert_eq!(entries[3]["keys"], json!(["isle 3"]));
    assert_eq!((&entries[1]["constant"], &entries[2]["enabled"]), (&json!(true), &json!(false)));
}

/// 420 entries are far past a saved character's 256 KiB with the other app's settings, and fit without.
#[test]
fn a_large_lorebook_keeps_its_entries_before_the_other_apps_settings() {
    let card = sillytavern(Some(sillytavern_book(420)));
    assert!(card.to_string().len() > 256 * 1024);
    let preview = read(&card);
    assert_eq!(preview.profile["lore"]["entries"].as_array().unwrap().len(), 420);
    assert!(!preview.profile.contains_key("foreign_configuration"));
    assert!(told(&preview, "left_out").contains("Settings of the other app"));
}

#[test]
fn a_lorebook_with_no_room_is_named_and_the_character_still_comes() {
    let preview = read(&sillytavern(Some(sillytavern_book(900))));
    assert_eq!(preview.profile["name"], "Tamsin Rook");
    assert!(!preview.profile.contains_key("lore"));
    assert!(told(&preview, "left_out").contains("Lorebook (900 entries"), "{}", told(&preview, "left_out"));
    assert!(!told(&preview, "imported").contains("character_book"));
    assert!(preview.profile.contains_key("foreign_configuration"), "the settings still fit");
}

/// New Campaign offers a character's own lorebook when it has something to use, and only then.
#[test]
fn only_a_lorebook_a_campaign_can_use_is_offered() {
    let offered = |book: Json| {
        let preview = read(&sillytavern(Some(book)));
        let character = CharacterProfile {
            artifact_id: String::new(),
            content_sha256: String::new(),
            profile: Json::Object(preview.profile.clone()),
        };
        let mut item = json!({});
        character.add_lorebooks_to(&mut item);
        (item["lorebook_entry_count"].as_u64(), told(&preview, "left_out"))
    };
    let blank = |count: usize| {
        let mut book = sillytavern_book(count);
        for entry in book["entries"].as_array_mut().unwrap() {
            entry["content"] = " ".into();
        }
        book
    };
    assert_eq!(offered(blank(2)).0, None);
    assert_eq!(offered(sillytavern_book(900)).0, Some(900));
    let mut one = blank(900);
    one["entries"][7]["content"] = "Isle 7 keeps its own tides.".into();
    assert_eq!(offered(one).0, Some(1));
    let (count, left_out) = offered(sillytavern_book(4_001));
    assert_eq!(count, None);
    assert!(left_out.contains("split it into smaller lorebooks"), "{left_out}");
}

#[test]
fn a_marinara_character_comes_over_from_each_export() {
    let only_a_name = read(&marinara_compatible("Plain Jory"));
    assert_eq!(only_a_name.profile["name"], "Plain Jory");
    assert!(!only_a_name.profile.contains_key("lore"));

    let native = read(&marinara_native());
    let biography = &native.profile["biography"];
    assert_eq!(biography["description"], "Counts every boat.");
    assert_eq!(
        (&biography["history"], &biography["appearance"]),
        (&json!("Once a pilot."), &json!("Ink on both cuffs."))
    );
    assert_eq!(native.profile["import_source"]["format"], "marinara-character");
    assert!(!Json::Object(native.profile.clone()).to_string().contains("iVBOR"), "its picture isn't text");
}

#[test]
fn a_name_is_all_a_character_needs() {
    for (card, version) in [
        (json!({"spec": "chara_card_v2", "data": {"name": "Bram"}}), "v2"),
        (json!({"spec": "chara_card_v3", "spec_version": "3.1", "data": {"name": "Bram"}}), "v3"),
        (json!({"data": {"name": "Bram"}}), "v2"),
        (json!({"name": "Bram", "first_mes": "Aye?"}), "v1"),
    ] {
        let preview = read(&card);
        assert_eq!(preview.profile["name"], "Bram");
        assert_eq!(preview.profile["import_source"]["format"], format!("character-card-{version}"));
        assert!(told(&preview, "missing").contains("Personality"), "{version}");
        assert_eq!(told(&preview, "left_out"), "", "{version}: what is absent isn't a fault");
    }
}

/// The two steps the page takes, for a card with nothing but a name.
#[test]
fn a_card_with_only_a_name_is_previewed_and_saved() {
    let folders = Folders::new("name");
    let path = folders.file("bram.json", br#"{"spec": "chara_card_v2", "data": {"name": "Bram"}}"#);
    let staged = stage_card_preview(&folders.storage(), &path).unwrap();
    assert_eq!((&staged["name"], &staged["summary"]), (&json!("Bram"), &json!("")));
    let digest = staged["source_sha256"].as_str().unwrap();
    let saved = confirm_card_preview(&folders.storage(), digest, None, None).unwrap();
    assert_eq!(saved["profile"]["name"], "Bram");
}

/// Each field the wrong kind, one at a time: that field is named, and everything else is as it was.
#[test]
fn a_field_of_the_wrong_kind_is_left_out_alone() {
    let whole = sillytavern(Some(sillytavern_book(2)));
    let fields: Vec<String> =
        whole["data"].as_object().unwrap().keys().filter(|key| *key != "name").cloned().collect();
    let extra = [
        "nickname",
        "creation_date",
        "source",
        "group_only_greetings",
        "creator_notes_multilingual",
        "assets",
    ];
    for field in fields.iter().map(String::as_str).chain(extra) {
        for wrong in [json!(true), json!({"a": [1]}), json!([[], 7])] {
            let mut card = whole.clone();
            card["data"][field] = wrong.clone();
            let preview = read(&card);
            assert_eq!(preview.profile["name"], "Tamsin Rook", "{field} = {wrong}");
            let used_by_sylvia =
                !matches!(field, "system_prompt" | "post_history_instructions" | "extensions");
            assert_eq!(!preview.conversion.left_out.is_empty(), used_by_sylvia, "{field} = {wrong}");
        }
    }
}

#[test]
fn one_bad_lorebook_entry_is_named_and_the_others_come() {
    let mut book = sillytavern_book(5);
    book["entries"][1]["content"] = json!(12);
    book["entries"][3].as_object_mut().unwrap().shift_remove("content");
    book["entries"][4] = json!("not an entry");
    let preview = read(&sillytavern(Some(book)));
    let entries = preview.profile["lore"]["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let left_out = told(&preview, "left_out");
    for named in ["Isle 1", "Isle 3", "Lorebook entry 5"] {
        assert!(left_out.contains(named), "{named}: {left_out}");
    }
}

#[test]
fn entries_by_number_and_keywords_on_one_line_are_read() {
    let book = json!({"entries": {"0": {"keys": "tide, bell", "content": "The bell rings."}, "7": {"content": "Kelp."}}});
    let preview = read(&sillytavern(Some(book)));
    let entries = &preview.profile["lore"]["entries"];
    assert_eq!(entries[0]["keys"], json!(["tide", "bell"]));
    assert_eq!(entries[1]["content"], "Kelp.");
}

#[test]
fn a_name_too_long_to_save_is_shortened_and_said() {
    let mut card = sillytavern(None);
    card["data"]["name"] = "Tamsin of the Ferry ".repeat(12).into();
    let preview = read(&card);
    assert!(preview.profile["name"].as_str().unwrap().chars().count() <= 160);
    assert!(told(&preview, "transformed").contains("shortened"));
}

#[test]
fn a_v3_character_is_used_before_the_v2_copy_beside_it() {
    let (mut old, new) = (sillytavern(None), sillytavern(None));
    old["spec"] = "chara_card_v2".into();
    old["data"]["description"] = "An older text.".into();
    let png = png_sized(400, &[embedded("chara", &old), embedded("ccv3", &new)]);
    let preview = preview_character_card(&png).unwrap();
    assert_eq!(preview.profile["biography"]["description"], "Keeps the Saltmarsh ferry.");
}

#[test]
fn a_picture_too_large_to_show_leaves_the_character() {
    let preview = preview_character_card(&png_sized(9000, &[embedded("chara", &sillytavern(None))])).unwrap();
    assert!(told(&preview, "left_out").contains("Portrait"));
    assert!(!preview.profile.contains_key("assets"));
}

/// What a file that can't be used says, and that it says what to do.
#[test]
fn a_file_that_cannot_be_used_says_what_to_do() {
    let card = sillytavern(None);
    let png = png_sized(400, &[embedded("chara", &card)]);
    let mut flipped = png.clone();
    let middle = flipped.len() / 2;
    flipped[middle] ^= 1;
    let text = card.to_string();
    let mut nameless = card.clone();
    nameless["data"]["name"] = "  ".into();
    let twice = png_sized(400, &[embedded("chara", &card), embedded("chara", &card)]);
    let cases: Vec<(&str, Vec<u8>, &str, &str)> = vec![
        ("a picture only", png_sized(400, &[]), "no character in it", "Export"),
        ("a cut-off picture", png[..png.len() - 20].to_vec(), "damaged or incomplete", "export"),
        ("a damaged picture", flipped, "damaged or incomplete", "export"),
        ("two characters in a picture", twice, "more than once", "Export"),
        (
            "cut-off JSON",
            text.as_bytes()[..text.len() / 2].to_vec(),
            "damaged or incomplete (line 1",
            "Export",
        ),
        ("not text", vec![0xff, 0xfe, 0x00, 0x41], "isn't a character file", "Export"),
        ("empty", Vec::new(), "empty", "Export"),
        (
            "another kind of JSON",
            br#"{"name": "a-package", "description": "x", "version": "1"}"#.to_vec(),
            "isn't a character card",
            "Export",
        ),
        ("a list", b"[1]".to_vec(), "isn't a character card", "Export"),
        ("no name", nameless.to_string().into_bytes(), "no name", "Give it one"),
        (
            "an unknown format",
            br#"{"spec": "chara_card_v9", "data": {"name": "A"}}"#.to_vec(),
            "format Sylvia doesn't know",
            "V2 or V3",
        ),
        ("an archive", b"PK\x03\x04".to_vec(), "archive", "Unpack"),
        (
            "a lorebook",
            br#"{"entries": {"0": {"content": "x"}}}"#.to_vec(),
            "a lorebook, not a character",
            "yet",
        ),
        (
            "a Marinara lorebook",
            br#"{"type": "marinara_lorebook", "data": {}}"#.to_vec(),
            "a lorebook, not a character",
            "yet",
        ),
        (
            "a persona backup",
            br#"{"personas": {}, "persona_descriptions": {}}"#.to_vec(),
            "no persona with a name",
            "Name one",
        ),
        (
            "a Marinara persona",
            br#"{"type": "marinara_persona"}"#.to_vec(),
            "no persona with a name",
            "Name one",
        ),
        ("too large", vec![b' '; MAX_CARD_BYTES + 1], "larger than 48 MB", "Remove pictures"),
    ];
    for (name, source, what, do_this) in cases {
        let message = refusal(&source);
        assert!(message.contains(what) && message.contains(do_this), "{name}: {message}");
    }
    let mut long = card;
    long["data"]["alternate_greetings"] =
        (0..6).map(|_| Json::from("A long greeting. ".repeat(3000))).collect();
    let message = refusal(long.to_string().as_bytes());
    assert!(message.contains("saves up to 256 KB") && message.contains("Shorten"), "{message}");
}

/// The player's file is the same, to the byte and the minute, whatever became of the import.
#[test]
fn a_source_file_is_never_changed() {
    let folders = Folders::new("same");
    let png = png_sized(400, &[embedded("chara", &sillytavern(Some(sillytavern_book(3))))]);
    let files = [
        ("card.png", png.clone()),
        ("card.json", marinara_native().to_string().into_bytes()),
        ("broken.png", png[..png.len() - 9].to_vec()),
        ("key.json", with_key(&planted()).to_string().into_bytes()),
    ];
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(90_000);
    for (name, bytes) in &files {
        let path = folders.file(name, bytes);
        std::fs::File::options().write(true).open(&path).unwrap().set_modified(past).unwrap();
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        if let Ok(staged) = stage_card_preview(&folders.storage(), &path) {
            confirm_card_preview(&folders.storage(), staged["source_sha256"].as_str().unwrap(), None, None)
                .unwrap();
        }
        assert_eq!(&std::fs::read(&path).unwrap(), bytes, "{name}");
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before, "{name}");
    }
    assert_eq!(std::fs::read_dir(folders.storage().join("character-profiles")).unwrap().count(), 3);
}

/// Put together here, so no key-shaped text sits in the repo.
fn planted() -> String {
    format!("sk-{}", "Zq7".repeat(9))
}

fn with_key(key: &str) -> Json {
    let mut card = sillytavern(Some(sillytavern_book(2)));
    card["data"]["extensions"]["a_tool"] =
        json!({"apiKey": "plainword-0042", "log": format!("used {key} today"), "seat": "unnamed-0077"});
    card["data"]["character_book"]["entries"][0]["extensions"]["auth_token"] = "0123456789abcdef".into();
    card
}

/// A key in a file is in nothing Sylvia saves or answers, however the file holds it.
#[test]
fn a_key_in_a_file_is_never_kept() {
    let key = planted();
    let card = with_key(&key);
    // `seat` isn't a name we know: it goes with the settings block a key was found in.
    let secrets = [key.as_str(), "plainword-0042", "unnamed-0077", "0123456789abcdef"];
    let mut squeezed = b"parameters\0\0".to_vec();
    squeezed.extend({
        use std::io::Write;
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(format!("api_key: {key}").as_bytes()).unwrap();
        encoder.finish().unwrap()
    });
    let clean = sillytavern(None);
    let sources = [
        ("plain.json", card.to_string().into_bytes()),
        ("both.png", png_sized(400, &[embedded("chara", &card), embedded("ccv3", &card)])),
        ("unused.png", png_sized(400, &[embedded("chara", &card), embedded("ccv3", &clean)])),
        (
            "beside.png",
            png_sized(400, &[(b"tEXt", format!("note\0{key}").into_bytes()), embedded("chara", &clean)]),
        ),
        ("squeezed.png", png_sized(400, &[(b"zTXt", squeezed), embedded("chara", &clean)])),
    ];
    for (name, source) in sources {
        let folders = Folders::new(name);
        let path = folders.file(name, &source);
        let staged = stage_card_preview(&folders.storage(), &path).unwrap();
        let warned = staged["conversion_preview"]["warnings"].to_string();
        assert!(
            warned.contains("looks like a key") && warned.contains("before you share"),
            "{name}: {warned}"
        );
        assert_eq!(staged["name"], "Tamsin Rook", "{name}: the character still comes");
        let mut kept = everything(&folders.storage());
        kept.extend(Json::Object(staged.clone()).to_string().bytes());
        let saved: JsonMap =
            confirm_card_preview(&folders.storage(), staged["source_sha256"].as_str().unwrap(), None, None)
                .unwrap();
        kept.extend(everything(&folders.storage()));
        kept.extend(Json::Object(saved).to_string().bytes());
        for secret in secrets {
            assert!(!holds(&kept, secret), "{name} keeps {secret}");
        }
        assert!(holds(&source, &key) || name == "squeezed.png", "{name}: the check itself finds keys");
    }
}

/// The character's note is shown before anything is saved, joins the description as the player leaves
/// it, and has the limits and the key search of any other text.
#[test]
fn the_characters_note_is_read_and_changed_before_it_is_saved() {
    let key = planted();
    let noted = |note: Json| {
        let mut card = sillytavern(None);
        card["data"]["extensions"]["depth_prompt"]["prompt"] = note;
        card.to_string().into_bytes()
    };
    let folders = Folders::new("note");
    let stage = |name: &str, bytes: &[u8]| {
        stage_card_preview(&folders.storage(), &folders.file(name, bytes)).unwrap()
    };
    let staged = stage("note.json", &noted("{{char}} never swims.".into()));
    assert_eq!(staged["character_note"], "{{char}} never swims.");
    assert!(!staged["summary"].to_string().contains("never swims"), "the preview shows the note apart");
    let digest = staged["source_sha256"].as_str().unwrap();
    let confirm = |note: Option<&str>| confirm_card_preview(&folders.storage(), digest, None, note);
    let description = |reply: &JsonMap| {
        let id = reply["profile"]["id"].as_str().unwrap();
        let saved = load_character_profile(&folders.storage(), id, None).unwrap();
        saved.profile["biography"]["description"].as_str().unwrap().to_owned()
    };

    // Together with the description it has to fit one text. The preview stays, to change it.
    let refused = confirm(Some(&"a".repeat(65_536))).unwrap_err().message().to_owned();
    assert!(refused.contains("longer than 65536 characters"), "{refused}");
    let saved = confirm(Some(&format!("Keeps a spare: {key}"))).unwrap();
    assert!(description(&saved).ends_with("\n\nKeeps a spare: [key removed]"), "{}", description(&saved));
    // The preview is done with, and the same answer again gives the same character.
    assert_eq!(std::fs::read_dir(folders.storage().join("character-card-previews")).unwrap().count(), 0);
    assert_eq!(confirm(Some(&format!("Keeps a spare: {key}"))).unwrap(), saved);

    // One nobody could use is named, and one that is blank isn't offered.
    let staged = stage("long.json", &noted("a".repeat(65_537).into()));
    assert!(staged["conversion_preview"]["left_out"].to_string().contains("Character's note (longer than"));
    assert!(!staged.contains_key("character_note"));
    assert!(!stage("blank.json", &noted(" ".into())).contains_key("character_note"));
}

/// An app's file of keys, in a shape we know or not, is refused: nothing of it is saved or repeated.
#[test]
fn a_file_of_keys_is_never_saved_whatever_its_shape() {
    let word = "plainword-0042";
    for (index, source) in [
        json!({"api_key_openai": [{"id": "a", "value": word, "label": "Main", "active": true}]}),
        json!({"vault": {"first": word}, "version": 9}),
        json!({"name": "My keys", "slots": [word, word]}),
        json!([word]),
        json!(word),
    ]
    .iter()
    .enumerate()
    {
        let folders = Folders::new(&format!("keys-{index}"));
        let path = folders.file("secrets.json", source.to_string().as_bytes());
        let message = stage_card_preview(&folders.storage(), &path).unwrap_err().to_string();
        assert!(!message.contains(word), "{source}: {message}");
        assert!(!holds(&everything(&folders.storage()), word), "{source}");
    }
}

/// A file with a key that can't be read says nothing of what is in it.
#[test]
fn a_refusal_never_repeats_the_files_text() {
    let key = planted();
    for source in [
        format!("{{\"api_key\": \"{key}\""),
        format!("{{\"api_key\": \"{key}\"}}"),
        format!("{{\"spec\": \"{key}\", \"data\": {{\"name\": \"A\"}}}}"),
        format!("{{\"{key}\": 1, \"{key}\": 2}}"),
    ] {
        assert!(!refusal(source.as_bytes()).contains(&key), "{source}");
    }
}
