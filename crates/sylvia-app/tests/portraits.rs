//! Matching a campaign's cast to the ready-made portraits, and reading one image, against a small
//! placeholder catalogue: ids first, a unique exact name last, initials when in doubt, and no image
//! for an unknown, missing, altered or oversized file. Then the shipped catalogue: every portrait
//! is found by its own subjects (each ready-made character, starter, Setting creature and NPC, SRD
//! form and Plan subject) and every shipped image reads whole.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::portraits::{portrait_image, resolve, Cast, CastMember, PortraitCatalogue};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};

const SEVERED: &str = "pneuma.severed-lands";

/// A storage folder that isn't there: nothing was imported.
const NO_IMPORTS: &str = "no-imports";

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn scratch(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("portraits-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A few placeholder bytes with a WebP header: not an image anyone drew.
fn placeholder_webp(tag: &str) -> Vec<u8> {
    let body = format!("VP8Lplaceholder {tag}");
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

fn entry(id: &str, name: &str, scope: Json, subjects: Json) -> Json {
    json!({
        "id": id, "name": name, "group": "test", "scope": scope, "subjects": subjects,
        "portrait": {"file": format!("{id}.webp"), "sha256": sha256_hex(placeholder_webp(id)),
                     "frame": {"x": 0.5, "y": 0.25, "zoom": 1.5}, "source_png_sha256": "0".repeat(64)},
    })
}

fn catalogue_json() -> Json {
    let severed = json!({"campaign_setting_id": SEVERED});
    let plan = |plan: &str| json!({"campaign_setting_id": SEVERED, "plan_id": plan});
    json!({
        "format_id": "sylvia-gm-portrait-catalogue", "format_version": 1,
        "image": {"media_type": "image/webp", "width": 384, "height": 384},
        "portraits": [
            entry("srd-starter-cleric", "Oren Reed", json!({}), json!([
                {"kind": "starter", "id": "cleric"},
                {"kind": "character_file", "id": "ready-cleric-1"}])),
            entry("severed-party-tavin-bell", "Tavin Bell", json!({}), json!([
                {"kind": "character_file", "id": "tavin-bell"}])),
            entry("severed-npc-iro", "Rift Seeker Iro", severed.clone(), json!([
                {"kind": "setting_file", "path": "npcs/rift-seeker-iro.md"}])),
            entry("severed-npc-lace-ada", "Ada Lace", severed.clone(), json!([
                {"kind": "setting_file", "path": "npcs/lace-brothers.md", "name": "Ada Lace"}])),
            entry("severed-npc-lace-bo", "Bo Lace", severed.clone(), json!([
                {"kind": "setting_file", "path": "npcs/lace-brothers.md", "name": "Bo Lace"}])),
            entry("severed-monster-rifthound", "Rifthound", severed.clone(), json!([
                {"kind": "setting_file", "path": "content/monsters/rifthound.md"}])),
            entry("severed-inherited-goblin", "Goblin", severed.clone(), json!([
                {"kind": "srd_form", "id": "goblin"}])),
            entry("severed-inherited-giant_rat", "Giant Rat", severed.clone(), json!([
                {"kind": "srd_form", "id": "giant_rat"}])),
            // Two Setting creatures with one name: a name alone matches neither.
            entry("severed-monster-ash-wolf-a", "Ash Wolf", severed.clone(), json!([
                {"kind": "setting_file", "path": "content/monsters/ash-wolf-a.md"}])),
            entry("severed-monster-ash-wolf-b", "Ash Wolf", severed.clone(), json!([
                {"kind": "setting_file", "path": "content/monsters/ash-wolf-b.md"}])),
            entry("severed-plan-debt-eda-venn", "Eda Venn", plan("a-debt-in-iron"), json!([
                {"kind": "plan_subject", "name": "Eda Venn"}])),
            // The same name as a Plan character and a Setting NPC: the Plan's comes first.
            entry("severed-plan-debt-marrow", "Marrow", plan("a-debt-in-iron"), json!([
                {"kind": "plan_subject", "name": "Marrow"}])),
            entry("severed-npc-marrow", "Marrow", severed, json!([
                {"kind": "setting_file", "path": "npcs/marrow.md"}])),
        ],
    })
}

fn catalogue() -> PortraitCatalogue {
    PortraitCatalogue::parse(&catalogue_json().to_string()).expect("the placeholder catalogue parses")
}

fn severed_cast(plan_id: Option<&str>, members: Vec<CastMember>) -> Cast {
    Cast { setting_ids: [SEVERED.to_owned()].into(), plan_id: plan_id.map(str::to_owned), members }
}

fn party(id: &str, name: &str, character_file_id: Option<&str>) -> CastMember {
    CastMember {
        id: id.into(),
        name: Some(name.into()),
        character_file_id: character_file_id.map(str::to_owned),
        id_only: true,
        ..CastMember::default()
    }
}

fn body(id: &str, name: Option<&str>) -> CastMember {
    CastMember { id: id.into(), name: name.map(str::to_owned), ..CastMember::default() }
}

/// The owner's answer for `cast`.
fn reply(catalogue: &PortraitCatalogue, cast: &Cast) -> Json {
    resolve(catalogue, cast).to_reply("campaign")
}

fn actors(answer: &Json) -> &JsonMap {
    answer["actors"].as_object().unwrap()
}

fn art_of<'a>(answer: &'a Json, id: &str) -> Option<&'a str> {
    actors(answer).get(id).and_then(Json::as_str)
}

fn starter_file_id(operation: &str, starter: &str) -> String {
    format!("participant-{}-0123456789abcdef", &sha256_hex(format!("{operation}-{starter}").as_bytes())[..24])
}

#[test]
fn party_members_match_by_their_character_file_only() {
    let cast = severed_cast(
        None,
        vec![
            party("participant-a", "Oren Reed", Some("ready-cleric-1")),
            party("participant-b", "Tavin Bell", Some("tavin-bell")),
            party("participant-c", "Anyone", Some(&starter_file_id("bundled-srd-starter", "cleric"))),
            party(
                "participant-d",
                "Anyone",
                Some(&starter_file_id("bundled-srd-starter-companion", "cleric")),
            ),
            // A player's own character that shares a starter's or an NPC's name keeps initials.
            party("participant-e", "Oren Reed", Some("participant-0000-1111")),
            party("participant-f", "Rift Seeker Iro", None),
            // A starter id with another suffix shape is not a starter's.
            party(
                "participant-g",
                "Anyone",
                Some(&format!("{}x", starter_file_id("bundled-srd-starter", "cleric"))),
            ),
        ],
    );
    let answer = reply(&catalogue(), &cast);
    assert_eq!(art_of(&answer, "participant-a"), Some("srd-starter-cleric"));
    assert_eq!(art_of(&answer, "participant-b"), Some("severed-party-tavin-bell"));
    assert_eq!(art_of(&answer, "participant-c"), Some("srd-starter-cleric"));
    assert_eq!(art_of(&answer, "participant-d"), Some("srd-starter-cleric"));
    for initials in ["participant-e", "participant-f", "participant-g"] {
        assert_eq!(art_of(&answer, initials), None, "{initials}");
    }
}

#[test]
fn creatures_and_npcs_match_by_id_before_name() {
    let mut by_source = body("riftwolf", Some("Riftwolf"));
    by_source.source_path = Some("content/monsters/rifthound.md".into());
    let mut by_form_source = body("gm-made-1", Some("Snarling thing"));
    by_form_source.kind_ids = vec!["The GM's own words".into(), "goblin".into()];
    let mut lace = body("lace-1", Some("Bo Lace"));
    lace.source_path = Some("npcs/lace-brothers.md".into());
    let mut lace_unnamed = body("lace-2", Some("A brother"));
    lace_unnamed.source_path = Some("npcs/lace-brothers.md".into());
    let cast = severed_cast(
        None,
        vec![
            by_source,
            by_form_source,
            body("giant_rat_2", None),
            body("goblin-3", Some("Not a goblin at all")),
            body("rifthound", None),
            body("severed-npc-iro", None),
            lace,
            lace_unnamed,
        ],
    );
    let answer = reply(&catalogue(), &cast);
    assert_eq!(art_of(&answer, "riftwolf"), Some("severed-monster-rifthound"));
    assert_eq!(art_of(&answer, "gm-made-1"), Some("severed-inherited-goblin"));
    assert_eq!(art_of(&answer, "giant_rat_2"), Some("severed-inherited-giant_rat"));
    assert_eq!(art_of(&answer, "goblin-3"), Some("severed-inherited-goblin"));
    assert_eq!(art_of(&answer, "rifthound"), Some("severed-monster-rifthound"));
    assert_eq!(art_of(&answer, "severed-npc-iro"), Some("severed-npc-iro"));
    assert_eq!(art_of(&answer, "lace-1"), Some("severed-npc-lace-bo"));
    // A file holding several people needs the person's name.
    assert_eq!(art_of(&answer, "lace-2"), None);
}

#[test]
fn a_name_matches_only_once_and_exactly_in_scope() {
    let cast = severed_cast(
        Some("a-debt-in-iron"),
        vec![
            body("npc-1", Some("  rift seeker IRO ")),
            body("goblin-boss", Some("Goblin 2")),
            body("eda", Some("Eda Venn")),
            body("creditor", Some("Marrow")),
            // An exact id comes before any name: this one is the Setting's Marrow file.
            body("marrow", Some("Marrow")),
            // Two same-named Setting creatures: no match.
            body("wolf", Some("Ash Wolf")),
            // A name the GM made up matches nothing.
            body("made-up", Some("Quillon the Unwritten")),
            // Partial names never match.
            body("partial", Some("Iro")),
            body("no-name", None),
        ],
    );
    let answer = reply(&catalogue(), &cast);
    assert_eq!(art_of(&answer, "npc-1"), Some("severed-npc-iro"));
    assert_eq!(art_of(&answer, "goblin-boss"), Some("severed-inherited-goblin"));
    assert_eq!(art_of(&answer, "eda"), Some("severed-plan-debt-eda-venn"));
    assert_eq!(art_of(&answer, "creditor"), Some("severed-plan-debt-marrow"));
    assert_eq!(art_of(&answer, "marrow"), Some("severed-npc-marrow"));
    for initials in ["wolf", "made-up", "partial", "no-name"] {
        assert_eq!(art_of(&answer, initials), None, "{initials}");
    }

    // Another Plan's characters are out of scope: Marrow is then the Setting's NPC.
    let other = severed_cast(
        Some("hold-the-rope"),
        vec![body("eda", Some("Eda Venn")), body("creditor", Some("Marrow"))],
    );
    let answer = reply(&catalogue(), &other);
    assert_eq!(art_of(&answer, "eda"), None);
    assert_eq!(art_of(&answer, "creditor"), Some("severed-npc-marrow"));
}

#[test]
fn another_setting_or_none_gets_no_setting_art() {
    // Trigger Discipline, a player-made Setting and a No Ruleset campaign hold none of the
    // Severed Lands' art, whatever their characters are called or numbered.
    for setting_ids in
        [vec!["pneuma-io.trigger-discipline".to_owned()], vec!["player.my-setting".to_owned()], vec![]]
    {
        let cast = Cast {
            setting_ids: setting_ids.into_iter().collect(),
            plan_id: Some("a-debt-in-iron".into()),
            members: vec![
                body("goblin-1", Some("Goblin")),
                body("rifthound", Some("Rift Seeker Iro")),
                body("eda", Some("Eda Venn")),
                party("participant-a", "Oren Reed", Some("ready-cleric-1")),
            ],
        };
        let answer = reply(&catalogue(), &cast);
        assert_eq!(actors(&answer).len(), 1, "{:?}", cast.setting_ids);
        // The SRD starters' own Character Files still show their portraits.
        assert_eq!(art_of(&answer, "participant-a"), Some("srd-starter-cleric"));
    }
}

#[test]
fn the_answer_carries_frames_and_speaker_names_but_no_images() {
    let cast = severed_cast(
        None,
        vec![
            party("participant-a", "Oren Reed", Some("ready-cleric-1")),
            body("goblin-1", Some("Goblin")),
            body("goblin-2", Some("Goblin")),
            // One name for two different portraits: not a speaker label anyone can trust.
            body("rifthound", Some("Shade")),
            body("severed-npc-iro", Some("Shade")),
        ],
    );
    let answer = reply(&catalogue(), &cast);
    assert_eq!(
        Json::Object(answer["speakers"].as_object().unwrap().clone()),
        json!({"Goblin": "severed-inherited-goblin", "Oren Reed": "srd-starter-cleric"})
    );
    let art = answer["art"].as_object().unwrap();
    assert_eq!(art.len(), 4);
    assert_eq!(art["srd-starter-cleric"], json!({"frame": {"x": 0.5, "y": 0.25, "zoom": 1.5}}));
    assert_eq!(answer["campaign_id"], json!("campaign"));
    let text = answer.to_string();
    assert!(!text.contains("base64") && !text.contains(".webp"), "{text}");
}

#[test]
fn a_catalogue_that_is_not_one_has_no_portraits() {
    for text in ["", "{}", "[]", r#"{"format_id":"other","format_version":1,"portraits":[]}"#] {
        assert!(PortraitCatalogue::parse(text).is_none_or(|catalogue| catalogue.is_empty()), "{text}");
    }
    // An entry naming another file than its own id, or an id that isn't plain, is left out.
    let mut value = catalogue_json();
    value["portraits"][0]["portrait"]["file"] = json!("../secret.webp");
    value["portraits"][1]["id"] = json!("../tavin");
    let parsed = PortraitCatalogue::parse(&value.to_string()).unwrap();
    assert_eq!(parsed.len(), catalogue().len() - 2);
    assert!(PortraitCatalogue::read(&scratch("absent").join("nothing-here")).is_empty());
}

fn bundled_with(folder: &Path) -> BundledPackages {
    BundledPackages::new(BundledSources {
        portraits_root: folder.to_owned(),
        ..BundledSources::from_repository_root(&repository_root())
    })
}

#[test]
fn an_image_is_read_by_art_id_and_anything_wrong_shows_initials() {
    let folder = scratch("images");
    std::fs::write(folder.join("catalogue.json"), catalogue_json().to_string()).unwrap();
    std::fs::write(folder.join("srd-starter-cleric.webp"), placeholder_webp("srd-starter-cleric")).unwrap();
    // Altered after the catalogue was made.
    std::fs::write(folder.join("severed-party-tavin-bell.webp"), placeholder_webp("changed")).unwrap();
    // Not a WebP file.
    let mut not_webp = placeholder_webp("severed-npc-iro");
    not_webp[8..12].copy_from_slice(b"WAVE");
    std::fs::write(folder.join("severed-npc-iro.webp"), not_webp).unwrap();
    // Too large to be a shipped portrait.
    std::fs::write(folder.join("severed-inherited-goblin.webp"), vec![0u8; 70 * 1024]).unwrap();
    let bundled = bundled_with(&folder);

    let image =
        portrait_image(&bundled, NO_IMPORTS.as_ref(), "srd-starter-cleric").expect("the placeholder image");
    let encoded = image.strip_prefix("data:image/webp;base64,").expect("a WebP data URL");
    assert_eq!(
        sylvia_base::b64::b64decode_validate(encoded).unwrap(),
        placeholder_webp("srd-starter-cleric")
    );
    for initials in [
        "severed-party-tavin-bell",
        "severed-npc-iro",
        "severed-inherited-goblin",
        // Named in the catalogue but missing from the folder.
        "severed-monster-rifthound",
        // Not in the catalogue, or not an id at all.
        "nobody",
        "../catalogue",
        "",
    ] {
        assert_eq!(portrait_image(&bundled, NO_IMPORTS.as_ref(), initials), None, "{initials}");
    }

    // No catalogue at all: no images, no error.
    let empty = scratch("no-catalogue");
    assert_eq!(portrait_image(&bundled_with(&empty), NO_IMPORTS.as_ref(), "srd-starter-cleric"), None);
    let _ = std::fs::remove_dir_all(&folder);
    let _ = std::fs::remove_dir_all(&empty);
}

/// The shipped catalogue, where the checkout has one: every entry is read, none is dropped.
#[test]
fn the_shipped_catalogue_is_read_whole() {
    let folder = repository_root().join("app-data").join("portraits");
    let Ok(text) = std::fs::read_to_string(folder.join("catalogue.json")) else { return };
    let entries = serde_json::from_str::<Json>(&text).unwrap()["portraits"].as_array().unwrap().len();
    assert_eq!(PortraitCatalogue::read(&folder).len(), entries);
}

/// The shipped catalogue, or None in a checkout without the art.
fn shipped() -> Option<(PathBuf, Json)> {
    let folder = repository_root().join("app-data").join("portraits");
    let text = std::fs::read_to_string(folder.join("catalogue.json")).ok()?;
    Some((folder, serde_json::from_str(&text).unwrap()))
}

#[test]
fn every_shipped_portrait_is_found_by_its_own_subjects() {
    let Some((folder, json)) = shipped() else { return };
    let catalogue = PortraitCatalogue::read(&folder);
    let entries = json["portraits"].as_array().unwrap();
    // How often each Plan subject's name occurs in its Plan: a name used twice matches neither.
    let mut plan_names = std::collections::BTreeMap::<(String, String), usize>::new();
    for entry in entries {
        for subject in entry["subjects"].as_array().unwrap() {
            if subject["kind"] == "plan_subject" {
                let plan = entry["scope"]["plan_id"].as_str().unwrap().to_owned();
                let name = subject["name"].as_str().unwrap().trim().to_lowercase();
                *plan_names.entry((plan, name)).or_default() += 1;
            }
        }
    }
    let mut checked = 0;
    for entry in entries {
        let art_id = entry["id"].as_str().unwrap();
        let plan_id = entry["scope"]["plan_id"].as_str();
        for (index, subject) in entry["subjects"].as_array().unwrap().iter().enumerate() {
            let text = |key: &str| subject[key].as_str().unwrap().to_owned();
            let member = match subject["kind"].as_str().unwrap() {
                "character_file" => party("member", "Anyone", Some(&text("id"))),
                "starter" => {
                    party("member", "Anyone", Some(&starter_file_id("bundled-srd-starter", &text("id"))))
                }
                "setting_file" => CastMember {
                    source_path: Some(text("path")),
                    name: subject["name"].as_str().map(str::to_owned),
                    ..body("member", None)
                },
                "srd_form" => CastMember { kind_ids: vec![text("id")], ..body("member", None) },
                "plan_subject" => {
                    let key = (plan_id.unwrap().to_owned(), text("name").trim().to_lowercase());
                    if plan_names[&key] > 1 {
                        continue;
                    }
                    body("member", Some(&text("name")))
                }
                other => panic!("{art_id}: unknown subject kind {other}"),
            };
            let answer = reply(&catalogue, &severed_cast(plan_id, vec![member]));
            assert_eq!(art_of(&answer, "member"), Some(art_id), "{art_id} subject {index}: {subject}");
            checked += 1;
        }
    }
    assert!(checked >= entries.len(), "every portrait was reached: {checked} of {}", entries.len());
}

#[test]
fn every_shipped_image_reads_whole() {
    let Some((folder, json)) = shipped() else { return };
    let bundled = bundled_with(&folder);
    for entry in json["portraits"].as_array().unwrap() {
        let art_id = entry["id"].as_str().unwrap();
        let image = portrait_image(&bundled, NO_IMPORTS.as_ref(), art_id)
            .unwrap_or_else(|| panic!("{art_id} has no image"));
        assert!(image.starts_with("data:image/webp;base64,"), "{art_id}");
    }
}
