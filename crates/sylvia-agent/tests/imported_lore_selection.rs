//! How a turn's imported lore is chosen beside the campaign's own records.

use serde_json::{json, Value as Json};
use sylvia_agent::campaign_memory::{select_with, KnowledgeReference};
use sylvia_base::{CodedResult, JsonMap};

/// Every record whose words hold the query, in order.
fn rank(query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    Ok(references
        .iter()
        .filter(|reference| reference.body.contains(query))
        .map(|reference| reference.result.clone())
        .collect())
}

fn record(value: Json) -> JsonMap {
    value.as_object().cloned().unwrap()
}

fn event(number: usize) -> JsonMap {
    record(json!({"record_id": format!("event-{number}"), "text": format!("Ansel crossed bridge {number}."),
        "visibility": "player_known", "origin": "gm_commit", "admitted_revision": number}))
}

fn lore(number: usize, always_on: bool, text: &str) -> JsonMap {
    record(json!({"record_id": format!("lore-{number}"), "title": format!("Note {number}"), "text": text,
        "keywords": [], "lorebook": "Harbour", "always_on": always_on, "visibility": "gm_private",
        "origin": "imported_lore", "admitted_revision": 1}))
}

fn chosen(records: &[JsonMap], query: &str) -> Vec<String> {
    let (selected, summary) = select_with(records, &[query.to_owned()], &rank).unwrap();
    assert!(selected.len() <= 128);
    assert!(serde_json::to_vec(&selected).unwrap().len() <= 48 * 1024);
    assert_eq!(summary["selected_records"], selected.len());
    selected.iter().map(|record| record["record_id"].as_str().unwrap().to_owned()).collect()
}

fn of<'a>(ids: &'a [String], kind: &str) -> Vec<&'a str> {
    ids.iter().map(String::as_str).filter(|id| id.starts_with(kind)).collect()
}

#[test]
fn lore_is_given_for_a_match_or_when_always_on_and_never_for_being_new() {
    let records = [
        event(1),
        lore(1, false, "Fog covers the harbour."),
        lore(2, true, "A bell rings."),
        lore(3, false, "Salt."),
    ];
    assert_eq!(chosen(&records, "Fog"), ["event-1", "lore-2", "lore-1"]);
    assert_eq!(chosen(&records, "nothing like it"), ["event-1", "lore-2"]);
}

#[test]
fn a_lorebook_where_every_entry_matches_leaves_the_campaigns_records() {
    let mut records: Vec<JsonMap> = (1..=80).map(event).collect();
    let long = format!("Fog. {}", "It is cold and wet here. ".repeat(20));
    records.extend((1..=1_000).map(|number| lore(number, number <= 100, &long)));
    let ids = chosen(&records, "Fog");
    assert_eq!(of(&ids, "event-").len(), 80);
    let given = of(&ids, "lore-").len();
    assert!((20..=48).contains(&given), "{given}");
}

#[test]
fn always_on_lore_has_its_own_limit_and_matched_lore_still_has_room() {
    let long = "Stone. ".repeat(140);
    let mut records: Vec<JsonMap> = (1..=40).map(|number| lore(number, true, &long)).collect();
    records.push(lore(99, false, "Fog."));
    let ids = chosen(&records, "Fog");
    assert_eq!(ids.last().unwrap(), "lore-99");
    let always = ids.len() - 1;
    assert!((5..=8).contains(&always), "{always} entries of about 1 KB in 8 KB");
}
