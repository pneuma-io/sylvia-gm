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
    let entities: Vec<&JsonMap> = records
        .iter()
        .filter(|item| item.contains_key("entity_kind") && player_known(item))
        .filter(|item| text(item, "record_id") != Some(INVENTORY_RECORD_ID))
        .collect();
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
        surface(
            "sylvia-world",
            "World",
            "\u{25ce}",
            20,
            420,
            serde_json::json!({
                "view": "world",
                "sections": sections,
                "empty": "People, places and items appear here as the story records them.",
            }),
        )?,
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

    #[test]
    fn an_empty_campaign_has_empty_panels() {
        let surfaces = record_surfaces(&[]).unwrap();
        assert_eq!(surfaces.len(), 2);
        assert_eq!(surfaces[0]["data"]["records"], json!([]));
        assert_eq!(surfaces[0]["renderer"], RENDERER);
    }
}
