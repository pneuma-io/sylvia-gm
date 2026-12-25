//! Every character a shipped Ruleset's corrections name is a character this version ships, and holds
//! the corrected values already: a new campaign never starts with what an update puts right.

mod selection_owner;

use selection_owner::{fresh_work, key, Archive};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::bundled_starter_characters::{bundled_starter_participants, starter_file_prefixes};
use sylvia_base::Json;
use sylvia_domain::authority::PackageRole;
use sylvia_domain::campaign_plan::PackageBinding;
use sylvia_domain::character_corrections::{
    field_path, parse_character_corrections, CharacterCorrection, Place, PlacedValue, VersionCorrections,
    CHARACTER_CORRECTIONS_PATH,
};
use sylvia_domain::corrections::value_at;

/// A character's sheet and entity, as a new campaign takes them from its file.
#[derive(Debug, Clone)]
struct Shipped {
    sheet: Json,
    state: Json,
}

impl Shipped {
    fn held(&self, place: Place, field: &str) -> Option<&Json> {
        let record = match place {
            Place::Sheet => &self.sheet,
            Place::State => &self.state,
        };
        value_at(record, &field_path(field))
    }
}

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &str) -> Json {
    serde_json::from_slice(&std::fs::read(repository().join(path)).unwrap()).unwrap()
}

fn rows(value: &Json) -> &[Json] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn from_file(file: &Json) -> Shipped {
    Shipped { sheet: file["participant"].clone(), state: file["entity_state"].clone() }
}

/// Every character this version ships, by the name a correction uses, and every version's corrections.
fn shipped() -> (BTreeMap<String, Shipped>, Vec<Vec<VersionCorrections>>) {
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let mut characters = BTreeMap::new();
    let mut corrections = BTreeMap::new();

    let mut starters = Vec::new();
    for row in bundled.bundled_plan_catalog().unwrap() {
        let plan_id = row["id"].as_str().unwrap();
        let plan = bundled.bundled_plan(plan_id).unwrap().unwrap();
        let archive = Archive::new(&plan.package_snapshot.unwrap());
        for (identity, files) in &archive.files {
            for (path, bytes) in files {
                if path == CHARACTER_CORRECTIONS_PATH {
                    corrections.insert(identity.clone(), parse_character_corrections(bytes).unwrap());
                }
                let Some(file) = path.strip_prefix("characters/").and_then(|name| name.strip_suffix(".json"))
                else {
                    continue;
                };
                let character: Json = serde_json::from_slice(bytes).unwrap();
                characters.insert(format!("{plan_id}/{file}"), from_file(&character));
            }
        }
        if starters.is_empty() {
            let primary =
                archive.lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary).unwrap();
            let primary_key = key(primary.package_id(), primary.version(), primary.sha256());
            let Some(declaration) = archive.declarations[&primary_key].first() else { continue };
            let setting = &plan.plan.payload["bindings"]["campaign_setting"];
            let text = |field: &str| setting[field].as_str().unwrap().to_owned();
            let binding = PackageBinding {
                package_id: text("id"),
                version: text("version"),
                content_sha256: text("content_sha256"),
            };
            let storage = fresh_work("shipped-character-corrections");
            starters = bundled_starter_participants(&storage, &bundled, primary, declaration, &binding, None)
                .unwrap();
        }
    }
    for row in rows(&read("app-data/campaign/srd-starters.json")) {
        let id = row["id"].as_str().unwrap();
        let [as_player, _] = starter_file_prefixes(id);
        let saved = starters.iter().find(|item| item.artifact_id.starts_with(&as_player)).unwrap();
        let (sheet, state) = (saved.participant.clone(), saved.entity_state.clone());
        characters.insert(id.to_owned(), Shipped { sheet: Json::Object(sheet), state: Json::Object(state) });
    }
    for campaign in rows(&read("app-data/campaign/ready-campaigns.json")["campaigns"]) {
        for member in rows(&campaign["party"]) {
            if let Some(id) = member["character"]["id"].as_str() {
                let name = format!("{}/{id}", campaign["id"].as_str().unwrap());
                characters.insert(name, from_file(&member["character"]));
            }
        }
    }
    let rift = read("app-data/campaign/the-rift-awakening.json");
    for character in rows(&rift["player_archetypes"]).iter().chain(rows(&rift["companions"])) {
        let id = character["id"].as_str().unwrap();
        characters.insert(format!("{}/{id}", rift["template_id"].as_str().unwrap()), from_file(character));
    }
    (characters, corrections.into_values().collect())
}

/// What is wrong with `versions`, the newest first, against the characters shipped now.
fn faults(versions: &[VersionCorrections], characters: &BTreeMap<String, Shipped>) -> Vec<String> {
    let mut faults = Vec::new();
    // The newest version that corrects a value says what it is now.
    let mut settled = BTreeSet::new();
    for correction in versions.iter().flat_map(|entry| &entry.corrections) {
        for name in &correction.characters {
            let Some(character) = characters.get(name) else {
                faults.push(format!("{name} isn't a shipped character"));
                continue;
            };
            for value in &correction.values {
                let holds = character.held(value.place, &value.field);
                let applies = value.only_while.iter().all(|(field, expected)| {
                    character.held(value.place, field).unwrap_or(&Json::Null) == expected
                });
                let newest = applies && settled.insert((name, value.place as u8, &value.field));
                let right = match (&value.now, &value.add) {
                    (Some(now), _) => holds == Some(now),
                    (None, Some(Json::Number(add))) => holds.and_then(Json::as_f64) >= add.as_f64(),
                    (None, Some(add)) => {
                        holds.and_then(Json::as_array).is_some_and(|list| list.contains(add))
                    }
                    (None, None) => true,
                };
                if newest && !right {
                    faults.push(format!("{name} is shipped with {holds:?} in {}", value.field));
                }
            }
        }
    }
    faults
}

#[test]
fn a_corrected_character_is_shipped_with_the_right_values() {
    let (characters, corrections) = shipped();
    for versions in &corrections {
        assert_eq!(faults(versions, &characters), Vec::<String>::new());
    }

    // The check itself, on the first field of every shipped character's sheet.
    let version = |id: &str, field: &str, was: Json, now: Json| {
        let value = PlacedValue {
            place: Place::Sheet,
            field: field.into(),
            was: Some(was),
            now: Some(now),
            add: None,
            keep: false,
            only_while: BTreeMap::new(),
        };
        let correction =
            CharacterCorrection { characters: vec![id.into()], reason: "Why.".into(), values: vec![value] };
        VersionCorrections { version: "1".into(), corrections: vec![correction] }
    };
    assert_eq!(faults(&[version("nobody", "name", json!(1), json!(2))], &characters).len(), 1);
    for (id, character) in &characters {
        let (field, held) = character.sheet.as_object().and_then(|sheet| sheet.iter().next()).unwrap();
        let right = version(id, field, json!("Another"), held.clone());
        let wrong = version(id, field, held.clone(), json!("Another"));
        assert!(faults(std::slice::from_ref(&right), &characters).is_empty(), "{id}");
        assert_eq!(faults(std::slice::from_ref(&wrong), &characters).len(), 1, "{id}");
        assert!(faults(&[right, wrong], &characters).is_empty(), "{id}: the newest version decides");
    }
    let mut more = version("cook", "ropes", Json::Null, Json::Null);
    let value = &mut more.corrections[0].values[0];
    (value.was, value.now, value.add) = (None, None, Some(json!(2)));
    let cook = |ropes: Json| {
        BTreeMap::from([("cook".to_owned(), Shipped { sheet: json!({"ropes": ropes}), state: json!({}) })])
    };
    assert!(
        faults(std::slice::from_ref(&more), &cook(json!(3))).is_empty(),
        "two of them are the added ones"
    );
    assert_eq!(faults(std::slice::from_ref(&more), &cook(json!(1))).len(), 1);
    more.corrections[0].values[0].add = Some(json!("hemp"));
    assert!(faults(std::slice::from_ref(&more), &cook(json!(["hemp"]))).is_empty());
    assert_eq!(faults(&[more], &cook(json!([]))).len(), 1);
    assert!(characters.len() > rows(&read("app-data/campaign/srd-starters.json")).len());
}
