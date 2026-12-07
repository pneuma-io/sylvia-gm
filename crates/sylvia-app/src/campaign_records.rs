//! The Party and World panels of a No Ruleset campaign (#571, `docs/design/no-ruleset-campaigns.md`
//! section 6): player-known Campaign State records and their notes, drawn by the built-in
//! `campaign_records` renderer.
//!
//! Only `player_known` records and notes reach the projection. A note is shown under each visible
//! record it is about (its `subjects`), and under Notes when it is about none of them.

use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::owned_payload;
use sylvia_domain::inventory::INVENTORY_RECORD_ID;
use sylvia_domain::json_read::python_text;
use sylvia_domain::DomainResult;

/// The renderer both panels use.
pub const RENDERER: &str = "campaign_records";
/// The World panel's sections: id, title and the entity kinds it holds. Kinds not listed go to Other.
const WORLD_SECTIONS: [(&str, &str, &[&str]); 4] = [
    ("people", "People", &["person", "character", "npc", "creature"]),
    ("places", "Places", &["place", "location", "region", "building"]),
    ("items", "Items", &["object", "item"]),
    ("groups", "Groups", &["group", "faction", "organization", "organisation"]),
];
const PARTY_KINDS: [&str; 2] = ["player_character", "companion"];
/// Internal attributes the panels never show.
const HIDDEN_ATTRIBUTES: [&str; 1] = ["source_card"];
/// The most researched records (#722) the World panel lists: those Builder gathered for a
/// one-prompt campaign's world file, origin `researched_world`. Party records and records the
/// Game Master wrote are never capped; the count left out is the World surface's `omitted`.
pub const MAX_RESEARCHED_RECORDS: usize = 300;
const RESEARCHED_WORLD: &str = "researched_world";

/// `admitted_revision`, the record's latest change, or 0.
fn changed(item: &JsonMap) -> i64 {
    item.get("admitted_revision").filter(|value| !value.is_boolean()).and_then(Json::as_i64).unwrap_or(0)
}

fn text<'a>(item: &'a JsonMap, key: &str) -> Option<&'a str> {
    item.get(key).and_then(Json::as_str)
}

fn player_known(item: &JsonMap) -> bool {
    text(item, "visibility") == Some("player_known")
}

/// One note as the panels show it.
fn note(fact: &JsonMap) -> Json {
    serde_json::json!({
        "id": fact.get("record_id").map_or_else(String::new, python_text),
        "category": text(fact, "category").unwrap_or("continuity"),
        "text": text(fact, "text").unwrap_or(""),
    })
}

/// One record as the panels show it, with the notes about it.
fn record(entity: &JsonMap, notes: Vec<Json>) -> Json {
    let attributes: JsonMap = entity
        .get("attributes")
        .and_then(Json::as_object)
        .map(|attributes| {
            attributes
                .iter()
                .filter(|(key, _)| !HIDDEN_ATTRIBUTES.contains(&key.as_str()))
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "id": entity.get("record_id").map_or_else(String::new, python_text),
        "name": text(entity, "name").unwrap_or(""),
        "kind": text(entity, "entity_kind").unwrap_or(""),
        "attributes": attributes,
        "notes": notes,
    })
}

/// Records in name order, case-insensitively, then by identity.
fn sort_by_name(items: &mut [&JsonMap]) {
    items.sort_by_key(|entity| {
        (
            text(entity, "name").unwrap_or("").to_lowercase(),
            text(entity, "record_id").unwrap_or("").to_owned(),
        )
    });
}

fn surface(id: &str, title: &str, icon: &str, order: i64, size: i64, data: Json) -> DomainResult<JsonMap> {
    owned_payload(&serde_json::json!({
        "id": id,
        "title": title,
        "icon": icon,
        "renderer": RENDERER,
        "group": null,
        "order": order,
        "default_size": size,
        "minimum_size": 120,
        "default_placement": "docked",
        "allowed_placements": ["docked", "floating", "window"],
        "actions": [],
        "data": data,
    }))
}

/// `record_surfaces(records)`: the Party and World panels over a campaign's current continuity
/// records (entities and facts together, as `CampaignContinuityView::facts` holds them).
pub fn record_surfaces(records: &[JsonMap]) -> DomainResult<Vec<JsonMap>> {
    let mut entities: Vec<&JsonMap> = records
        .iter()
        .filter(|item| item.contains_key("entity_kind") && player_known(item))
        .filter(|item| text(item, "record_id") != Some(INVENTORY_RECORD_ID))
        .collect();
    // A researched world can hold hundreds of records (#722): list at most
    // MAX_RESEARCHED_RECORDS of them, the most recently changed. The rest are left out entirely,
    // so their notes go under Notes (or under another record they name) and never reveal them.
    let researched = |entity: &&JsonMap| {
        text(entity, "origin") == Some(RESEARCHED_WORLD)
            && !PARTY_KINDS.contains(&text(entity, "entity_kind").unwrap_or("").to_lowercase().as_str())
    };
    let mut by_change: Vec<&JsonMap> = entities.iter().copied().filter(researched).collect();
    let omitted = by_change.len().saturating_sub(MAX_RESEARCHED_RECORDS);
    if omitted > 0 {
        // A world file's records share the revision they were seeded at, so ties fall back to
        // the record id, never to the store's row order.
        by_change.sort_by_key(|entity| {
            (std::cmp::Reverse(changed(entity)), text(entity, "record_id").unwrap_or(""))
        });
        let dropped: std::collections::HashSet<&str> = by_change[MAX_RESEARCHED_RECORDS..]
            .iter()
            .filter_map(|entity| text(entity, "record_id"))
            .collect();
        entities.retain(|entity| !text(entity, "record_id").is_some_and(|id| dropped.contains(id)));
    }
    let facts: Vec<&JsonMap> = records
        .iter()
        .filter(|item| !item.contains_key("entity_kind") && item.get("text").is_some_and(Json::is_string))
        .filter(|item| player_known(item))
        .collect();
    let visible_ids: Vec<&str> = entities.iter().filter_map(|entity| text(entity, "record_id")).collect();
    let subjects = |fact: &JsonMap| -> Vec<String> {
        fact.get("subjects")
            .and_then(Json::as_array)
            .map(|items| items.iter().filter_map(Json::as_str).map(str::to_owned).collect())
            .unwrap_or_default()
    };
    let notes_about = |id: &str| -> Vec<Json> {
        facts
            .iter()
            .filter(|fact| subjects(fact).iter().any(|subject| subject == id))
            .map(|fact| note(fact))
            .collect()
    };
    let unattached: Vec<Json> = facts
        .iter()
        .filter(|fact| !subjects(fact).iter().any(|subject| visible_ids.contains(&subject.as_str())))
        .map(|fact| note(fact))
        .collect();
    let shown = |mut items: Vec<&JsonMap>| -> Vec<Json> {
        sort_by_name(&mut items);
        items
            .into_iter()
            .map(|entity| record(entity, notes_about(text(entity, "record_id").unwrap_or(""))))
            .collect()
    };
    let kind_of = |entity: &JsonMap| text(entity, "entity_kind").unwrap_or("").to_lowercase();
    let mut party =
        shown(entities.iter().copied().filter(|entity| kind_of(entity) == "player_character").collect());
    party.extend(shown(entities.iter().copied().filter(|entity| kind_of(entity) == "companion").collect()));
    let mut sections = Vec::new();
    for (id, title, kinds) in WORLD_SECTIONS {
        let items = shown(
            entities.iter().copied().filter(|entity| kinds.contains(&kind_of(entity).as_str())).collect(),
        );
        sections.push(serde_json::json!({"id": id, "title": title, "records": items}));
    }
    let known: Vec<&str> =
        WORLD_SECTIONS.iter().flat_map(|(_, _, kinds)| kinds.iter().copied()).chain(PARTY_KINDS).collect();
    let other =
        shown(entities.iter().copied().filter(|entity| !known.contains(&kind_of(entity).as_str())).collect());
    sections.push(serde_json::json!({"id": "other", "title": "Other", "records": other}));
    sections.push(serde_json::json!({"id": "notes", "title": "Notes", "notes": unattached}));
    Ok(vec![
        surface(
            "sylvia-party",
            "Party",
            "\u{2691}",
            10,
            300,
            serde_json::json!({
                "view": "party",
                "records": party,
                "empty": "Your party will appear here once the Game Master records it.",
            }),
        )?,
        surface("sylvia-world", "World", "\u{25ce}", 20, 420, {
            let mut data = serde_json::json!({
                "view": "world",
                "sections": sections,
                "empty": "People, places and items appear here as the story records them.",
            });
            // Present only when the cap left records out, so existing panels read as before.
            if omitted > 0 {
                data["omitted"] = Json::from(omitted);
            }
            data
        })?,
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn item(value: Json) -> JsonMap {
        value.as_object().cloned().unwrap()
    }

    fn sample() -> Vec<JsonMap> {
        vec![
            item(json!({"record_id": "pc-mara", "entity_kind": "player_character", "name": "Mara",
                "visibility": "player_known", "attributes": {"carrying": ["lantern"], "source_card": {"artifact_id": "a"}}})),
            item(json!({"record_id": "companion-steve", "entity_kind": "companion", "name": "Steve",
                "visibility": "player_known", "attributes": {}})),
            item(json!({"record_id": "carmine", "entity_kind": "person", "name": "Carmine",
                "visibility": "player_known", "attributes": {"location": "the bridge"}})),
            item(json!({"record_id": "true-name", "entity_kind": "person", "name": "The Hollow King",
                "visibility": "gm_private", "attributes": {}})),
            item(json!({"record_id": "bridge", "entity_kind": "place", "name": "Old Bridge",
                "visibility": "player_known", "attributes": {}})),
            item(
                json!({"record_id": INVENTORY_RECORD_ID, "entity_kind": "inventory_ledger", "name": "Inventory",
                "visibility": "player_known", "attributes": {"holdings": []}}),
            ),
            item(json!({"record_id": "grudge", "category": "relationship", "visibility": "player_known",
                "text": "Steve resented Carmine's decision at the bridge.", "subjects": ["companion-steve", "carmine"]})),
            item(json!({"record_id": "plot", "category": "discovery", "visibility": "gm_private",
                "text": "Carmine serves the Hollow King.", "subjects": ["carmine"]})),
            item(json!({"record_id": "rumour", "category": "continuity", "visibility": "player_known",
                "text": "Storms are coming.", "subjects": []})),
            item(json!({"record_id": "secret-ref", "category": "continuity", "visibility": "player_known",
                "text": "Someone watches the road.", "subjects": ["true-name"]})),
        ]
    }

    /// Only player-known records and notes are shown; a note appears under every visible
    /// record it is about, and under Notes when it is about none of them.
    #[test]
    fn the_panels_show_only_what_the_player_knows() {
        let surfaces = record_surfaces(&sample()).unwrap();
        let text = serde_json::to_string(&surfaces).unwrap();
        assert!(!text.contains("Hollow King"), "a GM-private record or note leaked: {text}");
        assert!(!text.contains("source_card"));
        assert!(!text.contains(INVENTORY_RECORD_ID), "the inventory ledger is not a World record");
        let party = &surfaces[0]["data"]["records"];
        assert_eq!(party[0]["id"], "pc-mara");
        assert_eq!(party[0]["attributes"], json!({"carrying": ["lantern"]}));
        assert_eq!(party[1]["id"], "companion-steve");
        assert_eq!(party[1]["notes"][0]["id"], "grudge");
        let sections = surfaces[1]["data"]["sections"].as_array().unwrap();
        let section = |id: &str| sections.iter().find(|section| section["id"] == id).unwrap();
        assert_eq!(section("people")["records"].as_array().unwrap().len(), 1);
        assert_eq!(section("people")["records"][0]["notes"][0]["id"], "grudge");
        assert_eq!(section("places")["records"][0]["name"], "Old Bridge");
        let notes: Vec<&Json> =
            section("notes")["notes"].as_array().unwrap().iter().map(|note| &note["id"]).collect();
        assert_eq!(notes, vec![&json!("rumour"), &json!("secret-ref")]);
    }

    /// A researched world past the cap (#722): the most recently changed researched records are
    /// listed in name order, the count left out is `omitted`, the party and the GM's own
    /// records are never capped, and a note about a left-out record doesn't reveal it.
    #[test]
    fn a_large_researched_world_is_capped_without_revealing_what_is_left_out() {
        let mut records = sample();
        for n in 0..(MAX_RESEARCHED_RECORDS + 5) {
            records.push(item(json!({"record_id": format!("r{n:03}"), "entity_kind": "person",
                "name": format!("Researched {:03}", (MAX_RESEARCHED_RECORDS + 5) - n), "visibility": "player_known",
                "origin": "researched_world", "admitted_revision": n, "attributes": {}})));
        }
        records
            .push(item(json!({"record_id": "rumour-r000", "category": "lore", "visibility": "player_known",
            "text": "Researched 305 once sailed with Carmine.", "subjects": ["r000", "carmine"]})));
        records
            .push(item(json!({"record_id": "lone-r001", "category": "lore", "visibility": "player_known",
            "text": "The oldest record knows a secret.", "subjects": ["r001"]})));
        let surfaces = record_surfaces(&records).unwrap();
        let world = &surfaces[1]["data"];
        assert_eq!(world["omitted"], 5);
        let people: Vec<&str> = world["sections"][0]["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record["id"].as_str().unwrap())
            .collect();
        assert_eq!(people.len(), MAX_RESEARCHED_RECORDS + 1, "300 researched plus Carmine");
        for left_out in ["r000", "r001", "r002", "r003", "r004"] {
            assert!(!people.contains(&left_out), "{left_out} is among the oldest five");
        }
        let names: Vec<&str> = world["sections"][0]["records"]
            .as_array()
            .unwrap()
            .iter()
            .map(|record| record["name"].as_str().unwrap())
            .collect();
        let mut sorted = names.clone();
        sorted.sort_by_key(|name| name.to_lowercase());
        assert_eq!(names, sorted, "listed in name order, not by change");
        assert_eq!(surfaces[0]["data"]["records"].as_array().unwrap().len(), 2, "the party is never capped");
        let carmine = world["sections"][0]["records"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["id"] == "carmine")
            .unwrap();
        assert!(carmine["notes"].as_array().unwrap().iter().any(|note| note["id"] == "rumour-r000"));
        let loose: Vec<&str> = world["sections"][5]["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|note| note["id"].as_str().unwrap())
            .collect();
        assert!(loose.contains(&"lone-r001"), "a note about a left-out record goes under Notes");
        let text = serde_json::to_string(world).unwrap();
        assert!(!text.contains("\"r000\"") && !text.contains("\"r001\""), "left-out records are not named");
        // Under the cap nothing is omitted, and the key is absent.
        assert!(record_surfaces(&sample()).unwrap()[1]["data"].get("omitted").is_none());
    }

    /// Records seeded together share one revision: the ones kept are chosen by record id, so the
    /// panel is the same whatever order the store returns them in.
    #[test]
    fn records_with_one_revision_are_capped_by_id_not_row_order() {
        let researched = |n: usize| {
            item(
                json!({"record_id": format!("w{n:03}"), "entity_kind": "place", "name": format!("Place {n:03}"),
                "visibility": "player_known", "origin": "researched_world", "admitted_revision": 7, "attributes": {}}),
            )
        };
        let total = MAX_RESEARCHED_RECORDS + 3;
        let forward: Vec<JsonMap> = (0..total).map(researched).collect();
        let backward: Vec<JsonMap> = (0..total).rev().map(researched).collect();
        let kept = |records: &[JsonMap]| -> Vec<String> {
            let surfaces = record_surfaces(records).unwrap();
            assert_eq!(surfaces[1]["data"]["omitted"], 3);
            surfaces[1]["data"]["sections"][1]["records"]
                .as_array()
                .unwrap()
                .iter()
                .map(|record| record["id"].as_str().unwrap().to_owned())
                .collect()
        };
        let kept_forward = kept(&forward);
        assert_eq!(kept_forward, kept(&backward));
        assert_eq!(kept_forward.len(), MAX_RESEARCHED_RECORDS);
        assert_eq!(kept_forward.first().map(String::as_str), Some("w000"));
        assert!(!kept_forward.iter().any(|id| ["w300", "w301", "w302"].contains(&id.as_str())));
    }

    #[test]
    fn an_empty_campaign_has_empty_panels() {
        let surfaces = record_surfaces(&[]).unwrap();
        assert_eq!(surfaces.len(), 2);
        assert_eq!(surfaces[0]["data"]["records"], json!([]));
        assert_eq!(surfaces[0]["renderer"], RENDERER);
    }
}
