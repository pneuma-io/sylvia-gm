//! Lorebooks in the shapes SillyTavern and Marinara Engine export. The lore is written for these tests.

use serde_json::{json, Value as Json};
use sylvia_app::lorebook::{
    is_lorebook, read_lorebook, rewritten, Lorebook, Names, ReadLorebook, IMPORTED_LORE_ORIGIN,
};
use sylvia_app::lorebook_library::{campaign_lore, save_lorebook, ChosenLorebook};

fn world_info(entries: Json) -> Json {
    json!({ "entries": entries })
}

fn world_info_entry(title: &str, text: &str, keys: &[&str]) -> Json {
    json!({"uid": 0, "key": keys, "keysecondary": [], "comment": title, "content": text, "constant": false,
        "selective": true, "order": 100, "position": 0, "disable": false, "probability": 100, "depth": 4})
}

fn read(value: Json) -> ReadLorebook {
    assert!(is_lorebook(&value));
    read_lorebook(value, "Harbour").unwrap()
}

#[test]
fn a_sillytavern_lorebook_takes_its_name_from_its_file() {
    let mut always = world_info_entry("The bell", "The bell rings at each tide.", &[]);
    always["constant"] = true.into();
    let mut off = world_info_entry("Rumour", "Nobody has seen the fourth ferry.", &["ferry"]);
    off["disable"] = true.into();
    let read = read(world_info(json!({
        "0": world_info_entry("The ferry", "It crosses at slack water.", &["ferry", "/tide(s)?/i"]), "1": always, "2": off,
    })));
    assert_eq!((read.lorebook.name.as_str(), read.left_out.len()), ("Harbour", 0));
    let [ferry, bell, rumour] = read.lorebook.entries.as_slice() else { panic!("three entries") };
    assert_eq!((ferry.title.as_str(), ferry.text.as_str()), ("The ferry", "It crosses at slack water."));
    assert_eq!((ferry.keywords.join(","), ferry.patterns.join(",")), ("ferry".into(), "/tide(s)?/i".into()));
    assert_eq!((ferry.on, ferry.always_on), (true, false));
    assert_eq!((bell.on, bell.always_on), (true, true));
    assert_eq!((rumour.on, rumour.always_on), (false, false));
}

#[test]
fn a_marinara_lorebook_comes_over_from_each_export() {
    let native = json!({"type": "marinara_lorebook", "version": 1, "data": {
        "lorebook": {"name": "Tide Office", "description": "Harbour rules.", "tokenBudget": 2048},
        "entries": [{"name": "Slack water", "content": "Boats leave at slack water.", "keys": ["slack"],
            "secondaryKeys": ["tide"], "enabled": true, "constant": false, "useRegex": false, "role": "system"}],
        "folders": [],
    }});
    let compatible = json!({"name": "Tide Office", "extensions": {}, "entries": {"0": {
        "key": ["slack"], "keysecondary": ["tide"], "comment": "Slack water", "content": "Boats leave at slack water.",
        "disable": false, "constant": false}}});
    let (native, compatible) = (read(native), read(compatible));
    assert_eq!(native.lorebook.name, "Tide Office");
    assert_eq!(native.lorebook.entries, compatible.lorebook.entries);
    assert_eq!(native.lorebook.entries[0].keywords, ["slack", "tide"]);
}

/// SillyTavern marks every entry it puts in a card `use_regex`; its patterns are the ones in slashes.
#[test]
fn a_mark_for_patterns_does_not_make_a_word_one() {
    let words = ["Mirelle", "Mr. Rook", "Captain (retired)", "Who goes?", "C++", "$5"];
    let patterns = ["/tide(s)?/i", r"\bferry\b", "ferry|boat", "harbour(master)?", "old.+quay", "[Bb]ell"];
    let keys: Vec<&str> = words.iter().chain(&patterns).copied().collect();
    let entry = json!({"keys": keys, "content": "She keeps the only key.", "use_regex": true});
    let read = read(json!({"entries": [entry]}));
    let entry = &read.lorebook.entries[0];
    assert_eq!((entry.title.as_str(), entry.keywords.as_slice()), ("Mirelle", &words.map(String::from)[..]));
    assert_eq!(entry.patterns, patterns);
}

/// A lorebook that could be saved starts a campaign, whatever its long entries become.
#[test]
fn one_lorebook_always_starts_a_campaign_and_too_many_are_refused() {
    let folder = std::env::temp_dir().join(format!("sylvia-lorebooks-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let mut entries = vec![world_info_entry("a", "b", &[]); 4_000];
    entries[0]["content"] = "The ferry waits. ".repeat(600).into();
    let choose = |name: &str| {
        let book = Lorebook { name: name.into(), ..read(world_info(json!(entries))).lorebook };
        let saved = save_lorebook(&folder, &"a".repeat(64), &book).unwrap();
        ChosenLorebook {
            lorebook_id: Some(saved.artifact_id),
            character_id: None,
            content_sha256: saved.content_sha256,
        }
    };
    let (one, another) = (choose("One"), choose("Another"));
    assert!(campaign_lore(&folder, &[one.clone(), one.clone()], None).unwrap().len() > 4_000);
    let refused = campaign_lore(&folder, &[one, another], None).unwrap_err();
    assert!(refused.message().contains("Choose fewer lorebooks"), "{}", refused.message());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn one_bad_entry_is_named_and_the_others_come() {
    let mut silent = world_info_entry("The silent one", "", &["x"]);
    silent["content"] = Json::Null;
    let blank = world_info_entry("The blank one", " \n", &["y"]);
    let read =
        read(world_info(json!([silent, "not an entry", world_info_entry("", "Fog.", &["fog"]), blank])));
    assert_eq!(
        read.left_out,
        [
            "Lorebook entry \"The silent one\" (it has no text)",
            "Lorebook entry 2 (not an entry)",
            "Lorebook entry \"The blank one\" (it has no text)"
        ]
    );
    assert_eq!(read.lorebook.entries.len(), 1);
    assert_eq!(read.lorebook.entries[0].title, "fog");
}

#[test]
fn a_lorebook_with_nothing_to_use_or_too_much_says_what_to_do() {
    for (entries, told) in [
        (json!("none"), "no list of entries"),
        (json!([]), "no entry with a text"),
        (Json::Array(vec![world_info_entry("a", "b", &[]); 4_001]), "Split it into smaller lorebooks"),
    ] {
        let refused = read_lorebook(world_info(entries), "Harbour").unwrap_err();
        assert!(refused.message().contains(told), "{}", refused.message());
    }
}

#[test]
fn only_a_lorebook_is_taken_for_one() {
    assert!(!is_lorebook(&json!({"spec": "chara_card_v2", "data": {"name": "Wren"}})));
    assert!(!is_lorebook(&json!({"type": "marinara_character", "data": {}})));
    assert!(!is_lorebook(&json!({"name": "Wren", "first_mes": "Hello."})));
}

#[test]
fn each_entry_that_is_on_becomes_a_private_marked_record() {
    let mut off = world_info_entry("Rumour", "Nobody has seen it.", &[]);
    off["disable"] = true.into();
    let book = read(world_info(json!([
        world_info_entry("{{char}}'s licence", "{{char}} owes {{user}} a crossing.", &["licence"]),
        off
    ])))
    .lorebook;
    let records = book.records("abc", Names { player: Some("Ansel"), character: Some("Wren") });
    assert_eq!(records.len(), 1);
    let (id, kind, record) = &records[0];
    assert_eq!((id.as_str(), *kind), ("lore-abc-1", "fact"));
    assert_eq!(record["title"], "Wren's licence");
    assert_eq!(record["text"], "Wren owes Ansel a crossing.");
    assert_eq!((&record["visibility"], &record["known_by"]), (&json!("gm_private"), &json!([])));
    assert_eq!(record["origin"], IMPORTED_LORE_ORIGIN);
    let unnamed = book.records("abc", Names::default());
    assert_eq!(unnamed[0].2["text"], "{{char}} owes {{user}} a crossing.");
}

#[test]
fn a_rewritten_entry_is_still_imported_lore_and_still_private() {
    let book = read(world_info(json!([world_info_entry("Toll", "Two coins.", &["toll"])]))).lorebook;
    let (_, _, entry) = &book.records("abc", Names::default())[0];
    let own = json!({"text": "Three coins now.", "title": "Mine", "visibility": "player_known",
        "known_by": ["player"], "origin": "gm_commit"});
    let own = own.as_object().unwrap();
    let mut expected = entry.clone();
    expected["text"] = "Three coins now.".into();
    assert_eq!(rewritten(entry, own.clone()), expected);
    assert_eq!(&rewritten(own, own.clone()), own, "a record of the campaign's own is replaced whole");
}

#[test]
fn the_preview_says_how_many_always_on_entries_fit_a_turn() {
    let always = |text: &str| {
        let mut entry = world_info_entry("Quay", text, &[]);
        entry["constant"] = true.into();
        entry
    };
    let room = |entries: Vec<Json>| read(world_info(entries.into())).lorebook.always_on_with_room();
    assert_eq!(room(vec![always("Wet."); 20]), 16);
    // A larger one between them is passed over, whichever of its parts would fit.
    assert_eq!(room(vec![always("Wet."), always(&"Cold stones. ".repeat(900)), always("Old.")]), 2);
}

#[test]
fn a_long_entry_is_split_and_no_word_of_it_is_lost() {
    let long: String = (0..1_500).map(|n| format!("Stone {n} is wet. ")).collect();
    let solid = "\u{e9}".repeat(9_000);
    let book: Lorebook = read(world_info(json!([
        world_info_entry("Stones", &long, &[]),
        world_info_entry("Wall", &solid, &[])
    ])))
    .lorebook;
    let records = book.records("abc", Names::default());
    let text = |title: &str| -> String {
        records
            .iter()
            .filter(|(_, _, record)| record["title"].as_str().unwrap().starts_with(title))
            .map(|(_, _, record)| record["text"].as_str().unwrap())
            .collect()
    };
    assert_eq!((text("Stones"), text("Wall")), (long, solid));
    assert!(records.iter().all(|(_, _, record)| record["text"].as_str().unwrap().chars().count() <= 4_000));
    assert_eq!(records.last().unwrap().0, "lore-abc-2-part-3");
    assert_eq!(records.last().unwrap().2["title"], "Wall (part 3 of 3)");
}
