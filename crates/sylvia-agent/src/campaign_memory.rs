//! Bounded working memory selected from authoritative campaign records.
//!
//! Recency and relevance each get a turn, so neither unrelated recent events nor many older name
//! matches can starve the other; each cue is ranked on its own. The ranking is `sylvia_app`'s
//! knowledge search; [`select_with`] takes it as a function so the selection is proven on its
//! own.

use serde_json::{json, Value as Json};
use std::collections::HashSet;
use sylvia_app::lorebook::{is_imported_lore, ALWAYS_ON_BYTES, ALWAYS_ON_RECORDS};
use sylvia_base::{json, text, CodedResult, JsonMap};

/// The matched references' `result`s in rank order.
pub type RankReferences = dyn Fn(&str, &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> + Sync;

const MAX_MEMORY_RECORDS: usize = 128;
const MAX_MEMORY_BYTES: usize = 48 * 1024;
/// Imported lore's own shares of that room, so a lorebook where every entry matches still leaves
/// the campaign's records at least half the bytes and 80 records.
const ALWAYS_ON_LORE: Share = Share { records: ALWAYS_ON_RECORDS, bytes: ALWAYS_ON_BYTES };
const MATCHED_LORE: Share = Share { records: 32, bytes: 16 * 1024 };

struct Share {
    records: usize,
    bytes: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct KnowledgeReference {
    pub result: JsonMap,
    pub identity: String,
    pub body: String,
}

fn is_entity(record: &JsonMap) -> bool {
    record.get("record_kind").and_then(Json::as_str) == Some("entity") || record.contains_key("entity_kind")
}

/// The admitted chronology, or 0.
fn revision(record: &JsonMap) -> i64 {
    record.get("admitted_revision").filter(|value| !value.is_boolean()).and_then(Json::as_i64).unwrap_or(0)
}

/// A JSON value as text.
fn python_text(value: &Json) -> String {
    match value {
        Json::String(text) => text.clone(),
        other => text::repr_json(other),
    }
}

/// A record's field as text, or `default`'s.
fn text_or(record: &JsonMap, key: &str, default: &Json) -> String {
    python_text(record.get(key).unwrap_or(default))
}

/// The groups interleaved, one from each in turn, until all are used.
fn interleave(groups: &[Vec<usize>]) -> Vec<usize> {
    let longest = groups.iter().map(Vec::len).max().unwrap_or(0);
    (0..longest).flat_map(|row| groups.iter().filter_map(move |group| group.get(row).copied())).collect()
}

/// The records that match a query, best first, each query taking its turn.
fn matching(
    records: &[JsonMap],
    chosen: impl Fn(&JsonMap) -> bool,
    queries: &[String],
    rank: &RankReferences,
) -> CodedResult<Vec<usize>> {
    let references: Vec<KnowledgeReference> = records
        .iter()
        .enumerate()
        .filter(|(_, item)| chosen(item))
        .map(|(index, item)| {
            let index_json = Json::from(index);
            let record_id_or_index = item.get("record_id").cloned().unwrap_or_else(|| index_json.clone());
            let mut result = JsonMap::new();
            result.insert("source".into(), "campaign_state".into());
            result.insert("path".into(), python_text(&record_id_or_index).into());
            let label = if is_imported_lore(item) { "title" } else { "name" };
            result.insert("label".into(), text_or(item, label, &record_id_or_index).into());
            result.insert("kind".into(), if is_entity(item) { "entity" } else { "fact" }.into());
            result.insert("index".into(), index_json);
            KnowledgeReference {
                result,
                identity: text_or(item, "record_id", &Json::String(String::new())),
                body: String::from_utf8(json::canonical_bytes(&if is_imported_lore(item) {
                    // Its own words only: the lorebook's name is on every one of its entries.
                    json!([item.get("title"), item.get("keywords"), item.get("text")])
                } else {
                    Json::Object(item.clone())
                }))
                .expect("UTF-8 JSON"),
            }
        })
        .collect();
    let mut rankings: Vec<Vec<usize>> = Vec::new();
    for query in queries.iter().filter(|query| !text::strip(query).is_empty()) {
        let bounded: String = query.chars().take(2000).collect();
        rankings.push(
            rank(&bounded, &references)?
                .iter()
                .filter_map(|item| item.get("index").and_then(Json::as_u64).map(|index| index as usize))
                .collect(),
        );
    }
    let mut seen = HashSet::new();
    Ok(interleave(&rankings).into_iter().filter(|index| seen.insert(*index)).collect())
}

/// The bytes a record takes in a list that already holds others, or none.
fn size_after(record: &JsonMap, others: bool) -> usize {
    json::canonical_bytes(&Json::Object(record.clone())).len() + usize::from(others)
}

/// The imported lore a turn is given: the always-on entries in their lorebook's order, then the
/// ones that match, each kind within its share.
fn lore_with(records: &[JsonMap], queries: &[String], rank: &RankReferences) -> CodedResult<Vec<usize>> {
    if !records.iter().any(is_imported_lore) {
        return Ok(Vec::new());
    }
    let always: Vec<usize> = (0..records.len())
        .filter(|&i| {
            is_imported_lore(&records[i]) && records[i].get("always_on").and_then(Json::as_bool) == Some(true)
        })
        .collect();
    let matched = matching(records, is_imported_lore, queries, rank)?;
    let mut given: Vec<usize> = Vec::new();
    for (indexes, share) in [(always, ALWAYS_ON_LORE), (matched, MATCHED_LORE)] {
        let (mut count, mut bytes) = (0, 0);
        for index in indexes {
            let size = size_after(&records[index], true);
            if !given.contains(&index) && count < share.records && bytes + size <= share.bytes {
                given.push(index);
                count += 1;
                bytes += size;
            }
        }
    }
    Ok(given)
}

/// Working memory selected with the given ranking. Imported lore is chosen on its own, for a match
/// or because it is always on, never for being recent, and follows the campaign's own records.
pub fn select_with(
    facts: &[JsonMap],
    queries: &[String],
    rank: &RankReferences,
) -> CodedResult<(Vec<JsonMap>, JsonMap)> {
    let records: Vec<JsonMap> = facts.to_vec();
    let lore = lore_with(&records, queries, rank)?;
    let relevant = matching(&records, |record| !is_imported_lore(record), queries, rank)?;
    // `sorted(range(n), key=(revision, index), reverse=True)`.
    let mut recent: Vec<usize> = (0..records.len()).filter(|&i| !is_imported_lore(&records[i])).collect();
    recent.sort_by(|&a, &b| (revision(&records[b]), b).cmp(&(revision(&records[a]), a)));
    let lanes = [
        recent.iter().copied().filter(|&i| !is_entity(&records[i])).collect::<Vec<_>>(),
        relevant.iter().copied().filter(|&i| is_entity(&records[i])).collect(),
        relevant.iter().copied().filter(|&i| !is_entity(&records[i])).collect(),
        recent.iter().copied().filter(|&i| is_entity(&records[i])).collect(),
    ];
    let mut selected: Vec<JsonMap> = Vec::new();
    let mut seen = HashSet::new();
    let mut used_bytes = 2 + lore.iter().map(|&index| size_after(&records[index], true)).sum::<usize>();
    for index in interleave(&lanes) {
        if !seen.insert(index) {
            continue;
        }
        let record = &records[index];
        let size = size_after(record, !selected.is_empty());
        if selected.len() + lore.len() < MAX_MEMORY_RECORDS && used_bytes + size <= MAX_MEMORY_BYTES {
            selected.push(record.clone());
            used_bytes += size;
        }
    }
    selected.extend(lore.into_iter().map(|index| records[index].clone()));
    let summary = json!({
        "total_records": records.len(),
        "selected_records": selected.len(),
        "omitted_records": records.len() - selected.len(),
        "maximum_records": MAX_MEMORY_RECORDS,
        "maximum_bytes": MAX_MEMORY_BYTES,
        "meaning": concat!(
            "Partial selection of recent facts and relevant/current entities, not all memory. ",
            "admitted_revision orders when records were saved, not in-world time. Old plans and ",
            "relative dates may have later outcomes. Search and read exact records before denying ",
            "an earlier event or repeating a planned task. Omission or lookup failure is not ",
            "evidence that an event never happened. NPC knowledge remains limited by known_by."
        ),
    });
    let Json::Object(summary) = summary else { unreachable!() };
    Ok((selected, summary))
}
