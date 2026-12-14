//! The shipped character portraits (`app-data/portraits`), checked against the files and the
//! bundled content they belong to:
//!
//! - the catalogue names only files that exist, each file keeps its recorded bytes and is a
//!   384 × 384 WebP, and every shipped file is named (and listed for staging);
//! - every subject is real bundled content (a starter, a ready-made or Plan character, a Severed
//!   Lands file, an SRD Lite form, a Plan's named person), matched by id, never by content hash;
//! - only public bundled content has art: the Severed Lands Setting, the SRD starters and forms,
//!   and the bundled Plans;
//! - each starter and each ready-made party member has exactly one portrait.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::yaml::safe_load;
use sylvia_base::Json;

const SEVERED: &str = "pneuma.severed-lands";
const SIZE: u32 = 384;
const MAX_BYTES: usize = 64 * 1024;

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn folder() -> PathBuf {
    repository().join("app-data").join("portraits")
}

fn read_json(path: &Path) -> Json {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn catalogue() -> Json {
    read_json(&folder().join("catalogue.json"))
}

fn portraits() -> Vec<Json> {
    catalogue()["portraits"].as_array().expect("portraits").clone()
}

fn text(value: &Json, key: &str) -> String {
    value[key].as_str().unwrap_or_else(|| panic!("{key} is not text in {value}")).to_owned()
}

/// Width and height of a lossy (`VP8 `) or extended (`VP8X`) WebP, or `None`.
fn webp_size(raw: &[u8]) -> Option<(u32, u32)> {
    if raw.len() < 30 || &raw[..4] != b"RIFF" || &raw[8..12] != b"WEBP" {
        return None;
    }
    let little =
        |at: usize, n: usize| raw[at..at + n].iter().rev().fold(0u32, |v, b| (v << 8) | u32::from(*b));
    match &raw[12..16] {
        b"VP8 " if raw[23..26] == [0x9d, 0x01, 0x2a] => {
            Some((little(26, 2) & 0x3fff, little(28, 2) & 0x3fff))
        }
        b"VP8X" => Some((little(24, 3) + 1, little(27, 3) + 1)),
        _ => None,
    }
}

#[test]
fn the_catalogue_names_exactly_the_shipped_files() {
    let catalogue = catalogue();
    assert_eq!(catalogue["format_id"], "sylvia-gm-portrait-catalogue");
    assert_eq!(catalogue["format_version"], 1);
    assert_eq!(
        catalogue["image"],
        serde_json::json!({"media_type": "image/webp", "width": SIZE, "height": SIZE})
    );
    let mut ids = BTreeSet::new();
    let mut named = BTreeSet::from(["catalogue.json".to_owned(), "NOTICE.md".to_owned()]);
    for entry in portraits() {
        let id = text(&entry, "id");
        assert!(
            !id.is_empty()
                && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_'),
            "art id {id:?} is not a plain id"
        );
        assert!(ids.insert(id.clone()), "art id {id} is repeated");
        assert!(!text(&entry, "name").trim().is_empty(), "{id} has no name");
        let portrait = &entry["portrait"];
        let file = text(portrait, "file");
        assert_eq!(file, format!("{id}.webp"), "{id}'s file is not named by its art id");
        let raw = std::fs::read(folder().join(&file)).unwrap_or_else(|e| panic!("{file}: {e}"));
        assert_eq!(sha256_hex(&raw), text(portrait, "sha256"), "{file} differs from its record");
        assert_eq!(webp_size(&raw), Some((SIZE, SIZE)), "{file} is not a {SIZE} px WebP");
        assert!(raw.len() <= MAX_BYTES, "{file} is {} bytes", raw.len());
        let frame = &portrait["frame"];
        let x = frame["x"].as_f64().expect("frame x");
        let y = frame["y"].as_f64().expect("frame y");
        let zoom = frame["zoom"].as_f64().expect("frame zoom");
        assert!(
            (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y) && (1.0..=4.0).contains(&zoom),
            "{id}'s frame"
        );
        assert_eq!(text(portrait, "source_png_sha256").len(), 64, "{id} keeps its original's hash");
        named.insert(file);
    }
    let present: BTreeSet<String> = std::fs::read_dir(folder())
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(present, named, "every file in app-data/portraits is named by the catalogue");
    let inventory = read_json(&repository().join("src-tauri").join("sidecar-data-files.json"));
    let staged: BTreeSet<String> = inventory["files"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|name| name.as_str()?.strip_prefix("app-data/portraits/").map(str::to_owned))
        .collect();
    assert_eq!(staged, named, "sidecar-data-files.json stages every portrait file");
}

/// The bundled content a subject can name.
struct Content {
    starters: BTreeMap<String, String>,
    ready: BTreeMap<String, String>,
    forms: BTreeSet<String>,
    plans: BTreeMap<String, String>,
}

fn content() -> Content {
    let root = repository();
    let starters = read_json(&root.join("app-data/campaign/srd-starters.json"))
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (text(row, "id"), text(&row["participant"], "name")))
        .collect();
    let mut ready = BTreeMap::new();
    for campaign in
        read_json(&root.join("app-data/campaign/ready-campaigns.json"))["campaigns"].as_array().unwrap()
    {
        for member in campaign["party"].as_array().unwrap() {
            if let Some(id) = member["required_character_id"].as_str() {
                ready.entry(id.to_owned()).or_insert_with(String::new);
            } else {
                let character = &member["character"];
                ready.insert(text(character, "id"), text(&character["participant"], "name"));
            }
        }
    }
    let runtime = std::fs::read_to_string(root.join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let definitions = safe_load(&runtime).unwrap().to_json().unwrap()["definitions"].clone();
    let mut forms: BTreeSet<String> =
        definitions["beast_forms"].as_object().unwrap().keys().cloned().collect();
    let index = read_json(&root.join("rulesets/srd-lite/content/non-beast-form-index.json"));
    forms.extend(index["forms"].as_object().expect("non-beast forms by id").keys().cloned());
    let mut plans = BTreeMap::new();
    for item in std::fs::read_dir(root.join("campaign-plans")).unwrap() {
        let path = item.unwrap().path().join("plan.json");
        if path.is_file() {
            let id = path.parent().unwrap().file_name().unwrap().to_string_lossy().into_owned();
            plans.insert(id, std::fs::read_to_string(&path).unwrap().to_lowercase());
        }
    }
    Content { starters, ready, forms, plans }
}

#[test]
fn every_subject_is_bundled_public_content_named_by_id() {
    let content = content();
    let setting = repository().join("campaign-settings").join("severed-lands");
    let tavin = repository().join("campaign-plans/a-debt-in-iron/setting-files/characters/tavin-bell.json");
    let mut keys: BTreeMap<String, String> = BTreeMap::new();
    for entry in portraits() {
        let id = text(&entry, "id");
        let scope = entry["scope"].as_object().unwrap_or_else(|| panic!("{id} has no scope"));
        for key in scope.keys() {
            assert!(["campaign_setting_id", "plan_id"].contains(&key.as_str()), "{id}: scope {key}");
        }
        if let Some(setting_id) = scope.get("campaign_setting_id") {
            assert_eq!(setting_id, SEVERED, "{id}: only Severed Lands art ships");
        }
        let plan = scope.get("plan_id").and_then(Json::as_str);
        if let Some(plan) = plan {
            assert!(content.plans.contains_key(plan), "{id}: {plan} is not a bundled Plan");
            assert!(scope.contains_key("campaign_setting_id"), "{id}: a Plan's art is Setting art");
        }
        let subjects = entry["subjects"].as_array().unwrap_or_else(|| panic!("{id} has no subjects"));
        assert!(!subjects.is_empty(), "{id} has no subjects");
        for subject in subjects {
            let kind = text(subject, "kind");
            let key = match kind.as_str() {
                "starter" => {
                    let starter = text(subject, "id");
                    assert_eq!(
                        content.starters.get(&starter),
                        Some(&text(&entry, "name")),
                        "{id}: starter {starter}"
                    );
                    assert!(scope.is_empty(), "{id}: a starter shows in any campaign");
                    format!("starter:{starter}")
                }
                "character_file" => {
                    let character = text(subject, "id");
                    let name = content.ready.get(&character).unwrap_or_else(|| panic!("{id}: {character}"));
                    if character == "tavin-bell" {
                        assert!(tavin.is_file());
                    } else {
                        assert_eq!(
                            name,
                            &text(&entry, "name"),
                            "{id}: {character} is an edition of this starter"
                        );
                    }
                    format!("character_file:{character}")
                }
                "setting_file" => {
                    let path = text(subject, "path");
                    assert!(
                        path.starts_with("npcs/") || path.starts_with("content/monsters/"),
                        "{id}: {path}"
                    );
                    assert!(setting.join(&path).is_file(), "{id}: {path} is not in the Severed Lands");
                    assert_eq!(scope.get("campaign_setting_id").and_then(Json::as_str), Some(SEVERED));
                    let person = subject["name"].as_str().map(str::to_lowercase).unwrap_or_default();
                    format!("setting_file:{path}:{person}")
                }
                "srd_form" => {
                    let form = text(subject, "id");
                    assert!(content.forms.contains(&form), "{id}: {form} is not an SRD Lite form");
                    assert_eq!(scope.get("campaign_setting_id").and_then(Json::as_str), Some(SEVERED));
                    format!("srd_form:{form}")
                }
                "plan_subject" => {
                    let plan = plan.unwrap_or_else(|| panic!("{id}: a Plan subject needs its Plan"));
                    let name = text(subject, "name").to_lowercase();
                    assert!(content.plans[plan].contains(&name), "{id}: {name} is not in {plan}");
                    format!("plan_subject:{plan}:{name}")
                }
                other => panic!("{id}: subject kind {other}"),
            };
            if let Some(other) = keys.insert(key.clone(), id.clone()) {
                panic!("{key} names both {other} and {id}");
            }
        }
    }
    for starter in content.starters.keys() {
        assert!(keys.contains_key(&format!("starter:{starter}")), "starter {starter} has no portrait");
    }
    for character in content.ready.keys() {
        assert!(keys.contains_key(&format!("character_file:{character}")), "{character} has no portrait");
    }
}

#[test]
fn no_private_or_other_setting_art_ships() {
    let raw = std::fs::read_to_string(folder().join("catalogue.json")).unwrap().to_lowercase();
    for private in ["siren", "trigger-discipline", "trigger discipline", "pneuma-io."] {
        assert!(!raw.contains(private), "the catalogue mentions {private}");
    }
}
