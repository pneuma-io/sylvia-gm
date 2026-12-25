//! Many files reviewed at once: what is found in a folder, what is left alone, and that nothing is
//! saved, kept or changed until the player says so. Every text here was written for these tests.

use serde_json::json;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;
use sylvia_app::character_card_import::{imported_portrait, Decided};
use sylvia_app::character_pictures::{shown_looks, CHOICES};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_app::chat_library::{chat_catalog, chat_page, delete_chat, PAGE_MESSAGES};
use sylvia_app::import_review::{ImportReviews, MAX_FILES};
use sylvia_app::lorebook_library::load_lorebook;
use sylvia_base::{b64, Json};
use sylvia_domain::package_archive::zipfile::ZIP_DEFLATED;
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};

const ROOM: u64 = u64::MAX;
/// Keys no known shape gives away, in a file of a shape Sylvia doesn't know.
const PLANTED: [&str; 3] = ["planted-one-4417", "planted-two-9920", "sk-planted0123456789abcdefABCDEF0123"];

fn chunk(kind: &[u8], data: &[u8]) -> Vec<u8> {
    let mut crc = flate2::Crc::new();
    crc.update(kind);
    crc.update(data);
    [&(data.len() as u32).to_be_bytes(), kind, data, &crc.sum().to_be_bytes()].concat()
}

/// A PNG, with a character in it when there is one. Nothing decodes it.
fn png(card: Option<&Json>) -> Vec<u8> {
    let header = [&64_u32.to_be_bytes()[..], &64_u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    let text = card.map(|card| {
        chunk(b"tEXt", format!("chara\0{}", b64::b64encode(card.to_string().as_bytes())).as_bytes())
    });
    [
        b"\x89PNG\r\n\x1a\n".to_vec(),
        chunk(b"IHDR", &header),
        text.unwrap_or_default(),
        chunk(b"IDAT", b"picture"),
        chunk(b"IEND", b""),
    ]
    .concat()
}

fn card(name: &str) -> Json {
    json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": name, "description": format!("{name} keeps the Saltmarsh ferry."),
    }})
}

fn lorebook() -> Json {
    json!({"entries": {"0": {"uid": 0, "key": ["bell"], "comment": "The drowned bell", "content": "It rings before a flood."}}})
}

/// SillyTavern's file of a chat with one reply, and keys beside it.
fn chat(text: &str) -> Vec<u8> {
    let header =
        json!({"user_name": "Wren", "character_name": "Tamsin Rook", "chat_metadata": {"vault": PLANTED[0]}});
    let reply = json!({"name": "Tamsin Rook", "is_user": false, "mes": text, "swipes": [text, "No."], "swipe_id": 0,
        "extra": {"reasoning": PLANTED[1]}});
    format!("{header}\n{reply}\n").into_bytes()
}

/// A ZIP of files by their names in it.
fn zip(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, bytes) in files {
        let member = ZipMember {
            filename: (*name).to_owned(),
            date_time: (2026, 12, 25, 8, 0, 0),
            compress_type: ZIP_DEFLATED,
            create_system: 0,
            external_attr: 0,
        };
        writer.writestr(member, bytes).unwrap();
    }
    writer.finish()
}

/// `archive` with the directory's fields of every file changed: from `at`, counted from the start of
/// each one's record.
fn with_directory(mut archive: Vec<u8>, at: usize, field: &[u8]) -> Vec<u8> {
    let records: Vec<usize> =
        archive.windows(4).enumerate().filter(|(_, four)| *four == b"PK\x01\x02").map(|(at, _)| at).collect();
    assert!(!records.is_empty());
    for record in records {
        archive[record + at..record + at + field.len()].copy_from_slice(field);
    }
    archive
}

/// The player's files and Sylvia's storage, removed at the end.
struct Folders(PathBuf);

impl Folders {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("sgrev-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("files")).unwrap();
        std::fs::create_dir_all(root.join("storage")).unwrap();
        Self(root)
    }

    fn files(&self) -> PathBuf {
        self.0.join("files")
    }

    fn storage(&self) -> PathBuf {
        self.0.join("storage")
    }

    fn put(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.files().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn put_json(&self, name: &str, value: &Json) -> PathBuf {
        self.put(name, value.to_string())
    }
}

impl Drop for Folders {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Every file under `folder`: its bytes and when it was last changed.
fn tree(folder: &Path) -> BTreeMap<PathBuf, (Vec<u8>, SystemTime)> {
    let mut found = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(folder) else { return found };
    for path in entries.map(|entry| entry.unwrap().path()) {
        if path.is_dir() {
            found.extend(tree(&path));
        } else {
            let changed = std::fs::metadata(&path).unwrap().modified().unwrap();
            found.insert(path.clone(), (std::fs::read(&path).unwrap(), changed));
        }
    }
    found
}

fn saved_files(folders: &Folders) -> usize {
    tree(&folders.storage()).len()
}

/// A finished review: its id, its rows and its last reply, whose lists hold everything.
struct Reviewed {
    id: String,
    rows: Vec<Json>,
    unread: Vec<Json>,
    counts: Json,
}

fn review(reviews: &ImportReviews, folders: &Folders, paths: &[PathBuf], folder: bool) -> Reviewed {
    let mut reply = reviews.open(&folders.storage(), paths, folder, ROOM).unwrap();
    let id = reply["review_id"].as_str().unwrap().to_owned();
    let mut done = Reviewed {
        id,
        rows: Vec::new(),
        unread: reply["unread"].as_array().unwrap().clone(),
        counts: json!({}),
    };
    while reply["status"] == "reading" {
        reply = reviews.read_on(&folders.storage(), &done.id).unwrap();
        done.rows.extend(reply["items"].as_array().unwrap().clone());
        done.unread.extend(reply["unread"].as_array().unwrap().clone());
    }
    assert_eq!(reply["read"], reply["files"]);
    done.counts = reply["counts"].clone();
    done
}

/// The folder reviewed as a browser sends it: its names, then the files the review wants, each from a
/// copy that is gone after the answer. With the names of the files that were sent.
fn sent_by_a_browser(reviews: &ImportReviews, folders: &Folders, most: u64) -> (Reviewed, Vec<String>) {
    let files: Vec<(String, Vec<u8>)> = tree(&folders.files())
        .into_iter()
        .map(|(path, (bytes, _))| {
            let name = path.strip_prefix(&folders.0).unwrap().to_string_lossy().replace('\\', "/");
            (name, bytes)
        })
        .collect();
    let names: Vec<(String, u64)> =
        files.iter().map(|(name, bytes)| (name.clone(), bytes.len() as u64)).collect();
    let mut reply = reviews.list_folder(&folders.storage(), &names, most, ROOM).unwrap();
    let id = reply["review_id"].as_str().unwrap().to_owned();
    let (mut rows, mut sent) = (Vec::new(), Vec::new());
    let mut unread = reply["unread"].as_array().unwrap().clone();
    for group in reply["wanted"].as_array().unwrap().clone() {
        assert_eq!(reply["status"], "reading");
        let copies = folders.0.join("sent");
        let mut arrived = Vec::new();
        for index in group.as_array().unwrap() {
            let index = usize::try_from(index.as_u64().unwrap()).unwrap();
            let (name, bytes) = &files[index];
            let copy = copies.join(index.to_string()).join(name.rsplit('/').next().unwrap());
            std::fs::create_dir_all(copy.parent().unwrap()).unwrap();
            std::fs::write(&copy, bytes).unwrap();
            arrived.push((index, copy));
            sent.push(name.clone());
        }
        assert!(arrived.iter().map(|(index, _)| names[*index].1).sum::<u64>() <= most);
        reply = reviews.receive(&folders.storage(), &id, arrived, ROOM).unwrap();
        std::fs::remove_dir_all(&copies).unwrap();
        rows.extend(reply["items"].as_array().unwrap().clone());
        unread.extend(reply["unread"].as_array().unwrap().clone());
    }
    assert_eq!((&reply["status"], &reply["read"]), (&json!("ready"), &reply["files"]));
    (Reviewed { id, rows, unread, counts: reply["counts"].clone() }, sent)
}

impl Reviewed {
    /// What was found and what wasn't, in no order.
    fn sorted(&self) -> (Vec<String>, Vec<String>, &Json) {
        let mut rows: Vec<String> = self
            .rows
            .iter()
            .map(|row| format!("{} {} {} {}", row["kind"], row["name"], row["app"], digest(row)))
            .collect();
        let mut unread: Vec<String> = self.unread.iter().map(Json::to_string).collect();
        rows.sort_unstable();
        unread.sort_unstable();
        (rows, unread, &self.counts)
    }

    fn named(&self, name: &str) -> &Json {
        self.rows
            .iter()
            .find(|row| row["name"] == name)
            .unwrap_or_else(|| panic!("no {name}: {:?}", self.rows))
    }

    fn names(&self) -> Vec<&str> {
        self.rows.iter().map(|row| row["name"].as_str().unwrap()).collect()
    }
}

fn digest(row: &Json) -> &str {
    row["source_sha256"].as_str().unwrap()
}

#[test]
fn a_folder_of_everything_becomes_one_list_and_changes_nothing() {
    let folders = Folders::new("all");
    folders.put("tamsin.png", png(Some(&card("Tamsin Rook"))));
    folders.put_json("deep/er/corin.json", &card("Corin Ashwell"));
    folders.put_json("again/corin copy.json", &card("Corin Ashwell"));
    folders.put_json("worlds of mine/Saltmarsh.json", &lorebook());
    folders.put_json(
        "personas.json",
        &json!({"personas": {"a.png": "Wren", "b.png": "Captain Hale"}, "persona_descriptions": {}}),
    );
    folders.put_json(
        "nameless.json",
        &json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": " ", "description": "Nobody asked."}}),
    );
    folders.put("photo.png", png(None));
    folders.put("cut.png", &png(Some(&card("Cut")))[..60]);
    folders.put("cut.json", r#"{"spec": "chara_card_v2", "data": {"#);
    folders.put_json("preset.json", &json!({"temperature": 1, "top_p": 0.9}));
    folders.put("notes.txt", "Nothing.");
    folders.put("export.zip", zip(&[("Saltmarsh.json", lorebook().to_string().into_bytes())]));
    folders.put("cut.zip", "PK");
    folders.put_json("app/secrets.json", &json!({"api_key_somewhere": PLANTED[0]}));
    folders.put_json("app/Settings.JSON", &json!({"unknown": {"shape": PLANTED[1]}}));
    folders.put_json("app/keyring.json", &json!({"vault": [PLANTED[1], PLANTED[2]]}));
    let (before, nothing) = (tree(&folders.files()), saved_files(&folders));

    let reviews = ImportReviews::default();
    let done = review(&reviews, &folders, &[folders.files()], true);
    let mut names = done.names();
    names.sort_unstable();
    assert_eq!(names, ["", "Captain Hale", "Corin Ashwell", "Saltmarsh", "Tamsin Rook", "Wren"]);
    assert_eq!(done.named("Saltmarsh")["kind"], "lorebook");
    assert_eq!(done.named("Tamsin Rook")["kind"], "character");
    assert_eq!(
        (&done.named("Wren")["kind"], &done.named("Wren")["app"]),
        (&json!("persona"), &json!("SillyTavern"))
    );
    assert!(done.rows.iter().all(|row| row["in_library"] != true), "{:?}", done.rows);
    let mut unread: Vec<&str> = done.unread.iter().map(|file| file["file"].as_str().unwrap()).collect();
    unread.sort_unstable();
    assert_eq!(unread, ["cut.json", "cut.png", "cut.zip"]);
    // The preset, the text, the ring of keys and the two files of keys.
    let counts =
        json!({"left_alone": 5, "pictures": 1, "archives": 0, "copies": 2, "chats": 0, "sillytavern": false});
    assert_eq!(done.counts, counts);

    // No key is told or kept, and nothing is saved.
    let held = tree(&folders.storage());
    let told = format!("{:?}{:?}", done.rows, done.unread);
    for key in PLANTED {
        assert!(!told.contains(key));
        assert!(held.values().all(|(bytes, _)| !String::from_utf8_lossy(bytes).contains(key)));
    }
    assert!(!told.contains("keyring") && !told.contains("secrets"));
    let picture = done.named("Tamsin Rook")["portrait"].as_str().unwrap();
    assert!(imported_portrait(&folders.storage(), picture).is_some(), "the picture shows before saving");

    reviews.close(&done.id);
    assert_eq!(saved_files(&folders), nothing);
    assert_eq!(imported_portrait(&folders.storage(), picture), None);
    assert_eq!(tree(&folders.files()), before);
    let closed = reviews.read_on(&folders.storage(), &done.id).unwrap_err();
    assert_eq!(closed.message(), "This list is closed. Choose the files again.");

    // A browser that sends the folder gets the same list, and never sends the files of keys.
    let (browsed, sent) = sent_by_a_browser(&reviews, &folders, 2_000);
    assert_eq!(browsed.sorted(), done.sorted());
    assert!(sent.iter().all(|name| !name.to_lowercase().ends_with("secrets.json")), "{sent:?}");
    assert!(sent.iter().all(|name| !name.to_lowercase().ends_with("settings.json")), "{sent:?}");
    assert!(sent.iter().all(|name| !name.ends_with(".txt")), "{sent:?}");
    let unasked = reviews.receive(&folders.storage(), &browsed.id, vec![(0, folders.files())], ROOM);
    assert_eq!(unasked.unwrap_err().message(), "This list is closed. Choose the files again.");
}

#[test]
fn a_browser_is_told_which_file_is_too_large_to_send() {
    let folders = Folders::new("send");
    folders.put_json("tamsin.json", &card("Tamsin Rook"));
    folders.put("large.zip", vec![0; 3_000]);
    let (browsed, sent) = sent_by_a_browser(&ImportReviews::default(), &folders, 2_000);
    assert_eq!(browsed.names(), ["Tamsin Rook"]);
    assert_eq!(sent, ["files/tamsin.json"]);
    let reason = "This ZIP is too large to send from a browser. Unpack it and choose the folder.";
    assert_eq!(browsed.unread, [json!({"file": "large.zip", "reason": reason})]);
}

#[test]
fn only_what_the_player_brings_in_is_saved_as_they_reviewed_it() {
    let folders = Folders::new("saves");
    let source = folders.put_json("tamsin.json", &card("Tamsin Rook"));
    folders.put_json("corin.json", &card("Corin Ashwell"));
    folders.put_json("Saltmarsh.json", &lorebook());
    folders.put_json(
        "nameless.json",
        &json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {"name": ""}}),
    );
    folders.put_json(
        "personas.json",
        &json!({"personas": {"a.png": "Wren", "b.png": "Captain Hale"}, "persona_descriptions": {}}),
    );
    let storage = folders.storage();
    let reviews = ImportReviews::default();
    let done = review(&reviews, &folders, &[folders.files()], true);
    let save = |row: &Json, decided: Decided<'_>| reviews.save(&storage, &done.id, digest(row), decided);

    // Their file changes, then goes, after the review: what they reviewed is what comes in.
    folders.put_json("tamsin.json", &card("Someone else"));
    let tamsin = done.named("Tamsin Rook");
    let named = Decided { name: Some("Tamsin of the Ferry"), ..Decided::default() };
    let saved = save(tamsin, named).unwrap();
    std::fs::remove_file(source).unwrap();
    assert_eq!(save(tamsin, named).unwrap(), saved, "the same one again is the same character");
    let id = saved["profile"]["id"].as_str().unwrap();
    let profile = load_character_profile(&storage, id, None).unwrap().profile;
    assert_eq!(profile["name"], "Tamsin of the Ferry");
    assert_eq!(profile["biography"]["description"], "Tamsin Rook keeps the Saltmarsh ferry.");

    let nameless = done.named("");
    let refusal = save(nameless, Decided::default()).unwrap_err();
    assert!(refusal.message().starts_with("This character has no name."), "{}", refusal.message());
    let named = Decided { name: Some("The Stranger"), ..Decided::default() };
    assert_eq!(save(nameless, named).unwrap()["profile"]["name"], "The Stranger");

    let hale = done.named("Captain Hale");
    let item = usize::try_from(hale["item"].as_u64().unwrap()).unwrap();
    let chosen = Decided { item: Some(item), ..Decided::default() };
    assert_eq!(save(hale, chosen).unwrap()["profile"]["name"], "Captain Hale");
    let none = Decided { item: Some(9), ..Decided::default() };
    assert!(save(hale, none).is_err());

    let book =
        save(done.named("Saltmarsh"), Decided { name: Some("The Marsh"), ..Decided::default() }).unwrap();
    let book = load_lorebook(&storage, book["lorebook"]["id"].as_str().unwrap(), None).unwrap();
    assert_eq!((book.lorebook.name.as_str(), book.lorebook.entries.len()), ("The Marsh", 1));
    for wrong in ["", "..", &"0".repeat(64)] {
        assert!(reviews.save(&storage, &done.id, wrong, Decided::default()).is_err());
    }

    // The same folder again: what was saved is marked, and Corin and Wren still aren't here.
    reviews.close(&done.id);
    folders.put_json("tamsin.json", &card("Tamsin Rook"));
    let again = review(&reviews, &folders, &[folders.files()], true);
    let mut waiting: Vec<&str> = again
        .rows
        .iter()
        .filter(|row| row["in_library"] != true)
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    waiting.sort_unstable();
    assert_eq!(waiting, ["Corin Ashwell", "Wren"]);
}

#[test]
fn a_picture_left_out_stays_with_the_character_until_they_are_brought_in_with_it() {
    let folders = Folders::new("without-picture");
    std::fs::write(folders.files().join("tamsin.png"), png(Some(&card("Tamsin Rook")))).unwrap();
    let storage = folders.storage();
    let reviews = ImportReviews::default();
    let done = review(&reviews, &folders, &[folders.files()], true);
    let bring_in = |without_picture: bool| {
        let decided = Decided { without_picture, ..Decided::default() };
        let row = done.named("Tamsin Rook");
        let saved = reviews.save(&storage, &done.id, digest(row), false, decided).unwrap();
        let character = load_character_profile(&storage, saved["profile"]["id"].as_str().unwrap(), None);
        character.unwrap()
    };
    let tamsin = bring_in(true);
    let looks = shown_looks(&storage, &tamsin);
    assert_eq!((looks.portrait, looks.picture_removed), (None, true));
    // The choice is all its file says.
    let choice = storage.join(CHOICES).join(&tamsin.artifact_id);
    assert_eq!(std::fs::read_to_string(&choice).unwrap(), "no picture");

    assert_eq!(bring_in(false), tamsin, "the same character");
    assert_eq!(shown_looks(&storage, &tamsin), tamsin.looks());
    assert!(tamsin.looks().portrait.is_some() && !choice.exists());
}

#[test]
fn a_killed_app_leaves_nothing_after_the_next_start() {
    let folders = Folders::new("killed");
    folders.put_json("tamsin.json", &card("Tamsin Rook"));
    let reviews = ImportReviews::default();
    let done = review(&reviews, &folders, &[folders.files()], true);
    assert!(saved_files(&folders) > 0, "the reviewed file is held");
    // Nothing of the review is tidied up, as when the process ends.
    std::mem::forget(reviews);
    let started = ImportReviews::starting(&folders.storage());
    assert_eq!(saved_files(&folders), 0);
    assert!(started.save(&folders.storage(), &done.id, digest(&done.rows[0]), Decided::default()).is_err());
}

#[test]
fn a_new_review_takes_the_place_of_the_last() {
    let folders = Folders::new("replaced");
    let tamsin = folders.put_json("tamsin.json", &card("Tamsin Rook"));
    let corin = folders.put_json("corin.json", &card("Corin Ashwell"));
    let reviews = ImportReviews::default();
    let first = review(&reviews, &folders, &[tamsin], false);
    let second = review(&reviews, &folders, &[corin], false);
    assert_eq!(second.names(), ["Corin Ashwell"]);
    assert_eq!(saved_files(&folders), 1);
    // The first list's page closing itself doesn't close the second.
    reviews.close(&first.id);
    reviews.save(&folders.storage(), &second.id, digest(&second.rows[0]), Decided::default()).unwrap();
}

#[test]
fn a_file_the_player_chose_always_gets_an_answer() {
    let folders = Folders::new("chosen");
    let paths = [
        folders.put("photo.png", png(None)),
        folders.put_json("preset.json", &json!({"temperature": 1})),
        folders.put_json("settings.json", &json!({"key": PLANTED[0]})),
        folders.put_json("SECRETS.json", &json!({"key": PLANTED[0]})),
        folders.put("notes.txt", "Nothing."),
        folders.files().join("gone.json"),
        folders.put_json("tamsin.json", &card("Tamsin Rook")),
    ];
    let done = review(&ImportReviews::default(), &folders, &paths, false);
    assert_eq!(done.names(), ["Tamsin Rook"]);
    let told: BTreeMap<&str, &str> = done
        .unread
        .iter()
        .map(|file| (file["file"].as_str().unwrap(), file["reason"].as_str().unwrap()))
        .collect();
    assert_eq!(told.len(), 6);
    assert!(told["photo.png"].starts_with("This picture has no character in it."));
    assert!(told["preset.json"].starts_with("There is no character, persona, lorebook or chat in this file."));
    assert!(told["settings.json"].contains("choose Backup"));
    assert!(told["SECRETS.json"].starts_with("Sylvia never opens this file"));
    assert!(told["notes.txt"].contains(".json, .jsonl, .png and .zip"));
    assert!(told["gone.json"].contains("no longer there"));
}

#[test]
fn only_characters_worlds_and_chats_are_read_in_sillytaverns_folder() {
    let folders = Folders::new("tavern");
    let user = "SillyTavern/data/default-user";
    folders.put("SillyTavern/server.js", "");
    folders.put_json("SillyTavern/default/content/example.json", &card("Example"));
    folders.put_json(&format!("{user}/characters/Tamsin.json"), &card("Tamsin Rook"));
    folders.put(&format!("{user}/characters/Tamsin/joy.png"), png(None));
    folders.put_json(&format!("{user}/worlds/Saltmarsh.json"), &lorebook());
    folders.put_json(&format!("{user}/chats/Tamsin/other.json"), &card("Not read"));
    folders.put(&format!("{user}/chats/Tamsin/At the ferry.jsonl"), chat("One."));
    folders.put(&format!("{user}/chats/Tamsin/deep/lost.jsonl"), chat("Not read."));
    folders.put(&format!("{user}/group chats/The crew.jsonl"), chat("Two."));
    folders.put(&format!("{user}/characters/stray.jsonl"), chat("Not read."));
    folders.put_json(&format!("{user}/backups/old.json"), &json!({"vault": PLANTED[0]}));
    folders.put_json(&format!("{user}/settings.json"), &json!({"vault": PLANTED[0]}));
    for chosen in ["SillyTavern", "SillyTavern/data", user] {
        let done = review(&ImportReviews::default(), &folders, &[folders.files().join(chosen)], true);
        assert_eq!(done.names(), ["Tamsin Rook", "Saltmarsh", "At the ferry", "The crew"], "{chosen}");
        assert!(done.rows.iter().all(|row| row["app"] == "SillyTavern"));
        assert_eq!(done.counts["sillytavern"], true);
        assert!(done.unread.is_empty());
    }
    // A browser is asked for those files, of everything in the program's folder.
    let (browsed, sent) = sent_by_a_browser(&ImportReviews::default(), &folders, 2_000);
    assert_eq!(browsed.names(), ["Tamsin Rook", "At the ferry", "The crew", "Saltmarsh"]);
    assert_eq!(browsed.counts["sillytavern"], true);
    let asked = [
        "characters/Tamsin.json",
        "chats/Tamsin/At the ferry.jsonl",
        "group chats/The crew.jsonl",
        "worlds/Saltmarsh.json",
    ];
    assert_eq!(sent, asked.map(|name| format!("files/{user}/{name}")));

    // Chats too many for one review leave the characters in it.
    for index in 0..MAX_FILES {
        folders.put(&format!("{user}/group chats/{index}.jsonl"), "");
    }
    let done = review(&ImportReviews::default(), &folders, &[folders.files().join(user)], true);
    assert_eq!(done.names(), ["Tamsin Rook", "Saltmarsh"]);
    assert_eq!(done.counts["chats"], MAX_FILES + 2);
    let (browsed, sent) = sent_by_a_browser(&ImportReviews::default(), &folders, 2_000);
    assert_eq!((browsed.names(), sent.len()), (vec!["Tamsin Rook", "Saltmarsh"], 2));
}

#[test]
fn a_link_out_of_the_folder_is_not_followed() {
    let folders = Folders::new("links");
    let outside = folders.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("hidden.json"), card("Hidden").to_string()).unwrap();
    folders.put_json("tamsin.json", &card("Tamsin Rook"));
    let link = folders.files().join("link");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        std::os::unix::fs::symlink(outside.join("hidden.json"), folders.files().join("file.json")).unwrap();
    }
    #[cfg(windows)]
    {
        // A junction, which needs no special right to make.
        let made =
            std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(&link).arg(&outside).output();
        assert!(made.unwrap().status.success());
    }
    assert!(link.join("hidden.json").is_file(), "the link works");
    // A Windows shortcut is a file of another kind.
    folders.put("shortcut.lnk", "outside");
    let done = review(&ImportReviews::default(), &folders, &[folders.files()], true);
    assert_eq!(done.names(), ["Tamsin Rook"]);
    #[cfg(windows)]
    std::fs::remove_dir(&link).unwrap();
}

#[test]
fn a_choice_over_a_limit_is_refused_before_anything_is_read() {
    let folders = Folders::new("limits");
    folders.put_json("tamsin.json", &card("Tamsin Rook"));
    let reviews = ImportReviews::default();
    let open = |free| reviews.open(&folders.storage(), &[folders.files()], true, free);
    let full = open(1024 * 1024).unwrap_err();
    assert!(full.message().contains("there isn't room for it"), "{}", full.message());
    assert_eq!(saved_files(&folders), 0);
    assert!(open(1024 * 1024 * 1024).is_ok());
    for index in 0..MAX_FILES {
        folders.put(&format!("many/{index}.json"), "");
    }
    let many = open(ROOM).unwrap_err();
    let words = "That is 2,001 files to read, and Sylvia reads up to 2,000 at a time.";
    assert!(many.message().starts_with(words), "{}", many.message());
}

#[test]
fn a_zip_is_reviewed_like_a_folder_and_writes_nothing_outside() {
    let folders = Folders::new("zip");
    let bytes = |value: &Json| value.to_string().into_bytes();
    let climbing = "deep/../../../climb.json";
    let archive = folders.put(
        "characters.zip",
        zip(&[
            ("Tamsin Rook.marinara.json", bytes(&card("Tamsin Rook"))),
            ("deep/corin.png", png(Some(&card("Corin Ashwell")))),
            ("Saltmarsh.json", bytes(&lorebook())),
            (climbing, bytes(&card("Climber"))),
            ("photo.png", png(None)),
            ("app/secrets.json", bytes(&json!({"api_key_somewhere": PLANTED[0]}))),
            ("app/SETTINGS.json", bytes(&json!({"unknown": PLANTED[1]}))),
            (".cache/old.json", bytes(&card("Hidden"))),
            ("more.zip", zip(&[("inner.json", bytes(&card("Inner")))])),
            ("notes.txt", b"Nothing.".to_vec()),
        ]),
    );
    let (before, everything) = (tree(&folders.files()), tree(&folders.0).len());
    let reviews = ImportReviews::default();
    let done = review(&reviews, &folders, &[archive], false);
    let mut names = done.names();
    names.sort_unstable();
    // A path that climbs is a label like any other: its file is read and goes nowhere.
    assert_eq!(names, ["Climber", "Corin Ashwell", "Saltmarsh", "Tamsin Rook"]);
    assert_eq!(done.named("Climber")["file"], "climb.json");
    assert_eq!(done.unread, Vec::<Json>::new());
    let counts =
        json!({"left_alone": 4, "pictures": 1, "archives": 1, "copies": 0, "chats": 0, "sillytavern": false});
    assert_eq!(done.counts, counts);
    for (path, (bytes, _)) in tree(&folders.0) {
        let folder = path.parent().unwrap();
        assert!(folder == folders.files() || folder.starts_with(folders.storage()), "{path:?}");
        if folder != folders.files() {
            let held = String::from_utf8_lossy(&bytes);
            assert!(PLANTED.iter().all(|key| !held.contains(key)), "{path:?}");
        }
    }

    let tamsin = Decided { name: Some("Tamsin Rook"), ..Decided::default() };
    let digest = digest(done.named("Tamsin Rook"));
    let saved = reviews.save(&folders.storage(), &done.id, digest, tamsin).unwrap();
    assert_eq!(saved["profile"]["name"], "Tamsin Rook");
    reviews.close(&done.id);
    assert_eq!(tree(&folders.files()), before);
    assert!(tree(&folders.0).len() > everything, "what was saved stays");
}

#[test]
fn only_characters_worlds_and_chats_are_read_in_a_zip_of_sillytaverns_folder() {
    let folders = Folders::new("zip-tavern");
    let bytes = |value: &Json| value.to_string().into_bytes();
    let archive = folders.put(
        "backup.zip",
        zip(&[
            ("me/characters/Tamsin.png", png(Some(&card("Tamsin Rook")))),
            ("me/characters/Tamsin/joy.png", png(None)),
            ("me/worlds/Saltmarsh.json", bytes(&lorebook())),
            ("me/chats/Tamsin/today.json", bytes(&card("A chat"))),
            ("me/chats/Tamsin/At the ferry.jsonl", chat("One.")),
            ("me/backups/keys.json", bytes(&json!({"vault": PLANTED[0]}))),
            ("me/settings.json", bytes(&json!({"unknown": PLANTED[1]}))),
        ]),
    );
    let done = review(&ImportReviews::default(), &folders, &[archive], false);
    let mut names = done.names();
    names.sort_unstable();
    assert_eq!(names, ["At the ferry", "Saltmarsh", "Tamsin Rook"]);
    assert!(done.rows.iter().all(|row| row["app"] == "SillyTavern"), "{:?}", done.rows);
    let counts =
        json!({"left_alone": 4, "pictures": 0, "archives": 0, "copies": 0, "chats": 0, "sillytavern": true});
    assert_eq!(done.counts, counts);
}

#[test]
fn a_zip_that_is_not_plain_is_refused_whole() {
    let folders = Folders::new("zip-odd");
    let plain = || zip(&[("tamsin.json", card("Tamsin Rook").to_string().into_bytes())]);
    let cut = plain()[..40].to_vec();
    let mut damaged = plain();
    damaged[50] ^= 0x55;
    let unpack = "Unpack it and choose the folder.";
    let cases = [
        ("locked.zip", with_directory(plain(), 8, &[1, 0]), "This ZIP is locked with a password."),
        ("patched.zip", with_directory(plain(), 8, &[0x20, 0]), "Sylvia couldn't read this ZIP."),
        ("method.zip", with_directory(plain(), 10, &[14, 0]), "Sylvia couldn't read this ZIP."),
        ("cut.zip", cut, "Sylvia couldn't read this ZIP."),
        ("text.zip", b"Not a ZIP.".to_vec(), "Sylvia couldn't read this ZIP."),
        // Directories that lie about a file: smaller than what comes out, and larger.
        ("small.zip", with_directory(plain(), 24, &[9, 0, 0, 0]), "Sylvia couldn't read this ZIP."),
        ("large.zip", with_directory(plain(), 24, &[0, 0, 9, 0]), "Sylvia couldn't read this ZIP."),
        ("damaged.zip", damaged, "Sylvia couldn't read this ZIP."),
    ];
    for (name, archive, why) in cases {
        let path = folders.put(name, archive);
        let done = review(&ImportReviews::default(), &folders, &[path], false);
        assert_eq!(done.rows, Vec::<Json>::new(), "{name}");
        let reason = done.unread[0]["reason"].as_str().unwrap();
        assert_eq!((reason, done.unread.len()), (format!("{why} {unpack}").as_str(), 1), "{name}");
    }
    let empty = folders.put("empty.zip", zip(&[("notes.txt", b"Nothing.".to_vec())]));
    let done = review(&ImportReviews::default(), &folders, &[empty], false);
    assert_eq!(done.unread[0]["reason"], "There is no character, persona, lorebook or chat in this ZIP.");
}

/// A ZIP says how much it unpacks to, and no file gives more than it said: both are held to the limits.
#[test]
fn a_zip_that_expands_hugely_stops_at_the_limit() {
    let folders = Folders::new("zip-huge");
    let names: Vec<String> = (0..30).map(|number| format!("{number}.json")).collect();
    let files: Vec<(&str, Vec<u8>)> = names.iter().map(|name| (name.as_str(), b"{}".to_vec())).collect();
    let forty_mb = (40_u32 * 1024 * 1024).to_le_bytes();
    let archive = folders.put("huge.zip", with_directory(zip(&files), 24, &forty_mb));
    let refused = ImportReviews::default().open(&folders.storage(), &[archive], false, ROOM).unwrap_err();
    assert!(refused.message().contains("up to 1 GB at a time"), "{}", refused.message());

    // One file over the limit for a file, squeezed to almost nothing, is refused in its own words.
    let spaces = vec![b' '; 49 * 1024 * 1024];
    let archive = folders.put("spaces.zip", zip(&[("spaces.json", spaces)]));
    assert!(std::fs::metadata(&archive).unwrap().len() < 100_000);
    let done = review(&ImportReviews::default(), &folders, &[archive], false);
    assert!(done.unread[0]["reason"].as_str().unwrap().starts_with("This file is larger than 48 MB"));
}

#[test]
fn a_chat_comes_in_to_read_and_nothing_else_of_its_file() {
    let folders = Folders::new("chat");
    let mut long = chat("Mind the third plank.");
    let line = |index: usize| json!({"name": "Wren", "is_user": true, "is_system": index == 0, "mes": format!("Line {index}."), "extra": {}});
    for index in 0..PAGE_MESSAGES {
        long.extend(line(index).to_string().into_bytes());
        long.push(b'\n');
    }
    long.extend(b"{cut");
    let path = folders.put("At the ferry.jsonl", &long);
    let (reviews, storage) = (ImportReviews::default(), folders.storage());
    let done = review(&reviews, &folders, std::slice::from_ref(&path), false);
    let row = &done.rows[0];
    let seen = |key: &str| row[key].clone();
    assert_eq!(
        (seen("kind"), seen("name"), seen("chosen")),
        (json!("chat"), json!("At the ferry"), json!(true))
    );
    assert_eq!((seen("player"), seen("characters")), (json!("Wren"), json!(["Tamsin Rook"])));
    assert_eq!(
        (seen("message_count"), seen("hidden_count"), seen("note_count")),
        (json!(201), json!(1), json!(0))
    );
    assert_eq!(
        (seen("other_versions"), seen("damaged_count"), seen("damaged_lines")),
        (json!(1), json!(1), json!([203]))
    );
    assert_eq!(
        row["opening"][0],
        json!({"voice": "character", "name": "Tamsin Rook", "text": "Mind the third plank."})
    );

    let ferry = Decided { name: Some("The ferry"), ..Decided::default() };
    assert!(reviews.save(&storage, &done.id, digest(row), Decided::default()).is_err(), "it needs a name");
    let saved = reviews.save(&storage, &done.id, digest(row), ferry).unwrap()["chat"].clone();
    assert_eq!(reviews.save(&storage, &done.id, digest(row), ferry).unwrap()["chat"], saved);
    reviews.close(&done.id);
    for (path, (bytes, _)) in tree(&storage) {
        assert!(PLANTED.iter().all(|key| !String::from_utf8_lossy(&bytes).contains(key)), "{path:?}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), long);

    let listed = chat_catalog(&storage, &mut |_, error| panic!("{error:?}")).unwrap();
    assert_eq!(listed.iter().map(|chat| chat.catalog_payload()).collect::<Vec<_>>(), [saved.clone()]);
    let (id, sha) = (saved["id"].as_str().unwrap(), saved["content_sha256"].as_str().unwrap());
    let first = chat_page(&storage, id, sha, 0).unwrap();
    assert_eq!(
        (first["messages"].as_array().unwrap().len(), &first["message_count"]),
        (PAGE_MESSAGES, &json!(201))
    );
    let hidden = json!({"voice": "player", "name": "Wren", "text": "Line 0.", "hidden": true});
    assert_eq!(first["messages"][1], hidden);
    let last = chat_page(&storage, id, sha, PAGE_MESSAGES).unwrap();
    assert_eq!(last["messages"], json!([{"voice": "player", "name": "Wren", "text": "Line 199."}]));

    let again = review(&reviews, &folders, &[path], false);
    assert_eq!(again.rows[0]["in_library"], true);
    reviews.close(&again.id);
    assert!(delete_chat(&storage, id, &"0".repeat(64), &format!("permanently delete {id}")).is_err());
    assert!(delete_chat(&storage, id, sha, "yes").is_err());
    assert!(delete_chat(&storage, id, sha, &format!("permanently delete {id}")).unwrap());
    assert!(!delete_chat(&storage, id, sha, &format!("permanently delete {id}")).unwrap());
    assert_eq!(saved_files(&folders), 0);
}
