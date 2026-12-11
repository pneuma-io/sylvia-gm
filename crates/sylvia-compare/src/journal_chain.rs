//! The context ledger's journal chain, checked in a recording's database.
//!
//! Each `gm_wire_journal` record saved in `agent_session_messages` names the head it extends
//! (`previous_head`) and the head after its entries (`head`). The heads hash fresh identities,
//! so two runs never share them and the comparison ignores their values (`diff::Rules::defaults`).
//! What it compares instead is this verdict, worked out on the run as recorded, before any
//! `scrub` rewrites an entry: for each session, epoch and generation, the first record extends
//! the generation's starting head, every later one extends the head of the record before it, and
//! each `head` is the hash of its entries after `previous_head`. The hash is the ledger's own
//! (`sylvia_agent::context_ledger::journal::{genesis, chain}`), pinned by this module's tests.

use std::collections::HashMap;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;

/// The journal record kind.
const JOURNAL_KIND: &str = "gm_wire_journal";

/// A generation's starting head: `_genesis(epoch, generation)`.
fn genesis(version: &Json, epoch: &str, generation: &Json) -> String {
    let generation = match generation {
        Json::String(text) => text.clone(),
        other => sylvia_base::text::repr_json(other),
    };
    sha(&format!("{JOURNAL_KIND}/v{version}|{epoch}|{generation}"))
}

/// The head after `entries`, one link each: `_chain(head, entries)`.
fn chain(head: &str, entries: &[Json]) -> String {
    entries
        .iter()
        .fold(head.to_owned(), |head, entry| sha(&format!("{head}\n{}", json::dumps(entry, Dump::CANONICAL))))
}

fn sha(text: &str) -> String {
    sylvia_base::hash::sha256_hex(text.as_bytes())
}

/// The verdict for a dumped database (`dbdump::dump`): `None` when it holds no journal record,
/// else the number of records and every broken link, by session message sequence.
pub fn verdict(database: &Json) -> Option<Json> {
    let rows = database.pointer("/tables/agent_session_messages/rows")?.as_array()?;
    let mut heads: HashMap<(String, String, String), String> = HashMap::new();
    let mut records = 0usize;
    let mut broken: Vec<Json> = Vec::new();
    for row in rows {
        let Some(record) = row.pointer("/content_json/$json").and_then(Json::as_object) else { continue };
        if record.get("kind").and_then(Json::as_str) != Some(JOURNAL_KIND) {
            continue;
        }
        records += 1;
        let sequence = row.get("sequence").cloned().unwrap_or(Json::Null);
        let mut fault =
            |problem: &str| broken.push(serde_json::json!({"sequence": sequence, "problem": problem}));
        let session = row.get("session_id").and_then(Json::as_str).unwrap_or_default();
        let epoch = record.get("epoch").and_then(Json::as_str).unwrap_or_default();
        let generation = record.get("generation").unwrap_or(&Json::Null);
        let key = (session.to_owned(), epoch.to_owned(), generation.to_string());
        let version = record.get("version").unwrap_or(&Json::Null);
        let expected = heads.get(&key).cloned().unwrap_or_else(|| genesis(version, epoch, generation));
        let previous = record.get("previous_head").and_then(Json::as_str);
        if previous != Some(expected.as_str()) {
            fault("previous_head is not the head before it");
        }
        let head = record.get("head").and_then(Json::as_str);
        match (previous, record.get("entries").and_then(Json::as_array)) {
            (Some(previous), Some(entries)) if head == Some(chain(previous, entries).as_str()) => {}
            _ => fault("head is not the hash of its entries"),
        }
        heads.insert(key, head.unwrap_or_default().to_owned());
    }
    (records > 0).then(|| serde_json::json!({"records": records, "broken": broken}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Python's `_genesis("epoch-1", 0)` and `_chain` over two entries, one with non-ASCII text.
    const GENESIS: &str = "e95948b8011e6e9f2daf1ee89b7062305d0a19c26cdf0c75905c098b2c80aea3";
    const AFTER_TWO: &str = "5235f50bb456f3e544b0fdd1695c11ee10c80b18358ee4124e1f0e3f56c1fe41";

    fn entries() -> Vec<Json> {
        vec![
            json!({"c": "data", "m": {"role": "user", "content": "é"}}),
            json!({"m": {"role": "assistant", "content": "x"}}),
        ]
    }

    fn row(sequence: i64, previous: &str, head: &str, entries: &[Json]) -> Json {
        json!({"session_id": "s", "sequence": sequence, "content_json": {"$json": {
            "kind": JOURNAL_KIND, "version": 1, "epoch": "epoch-1", "generation": 0,
            "previous_head": previous, "head": head, "entries": entries}}})
    }

    fn database(rows: Vec<Json>) -> Json {
        json!({"tables": {"agent_session_messages": {"rows": rows}}})
    }

    #[test]
    fn the_hash_is_the_ledgers() {
        assert_eq!(genesis(&json!(1), "epoch-1", &json!(0)), GENESIS);
        assert_eq!(chain(GENESIS, &entries()), AFTER_TWO);
        // A recorded Rust journal's first head (ledger-fixed-turn).
        assert_eq!(
            genesis(&json!(1), "35ca11a4c37fd53518367940", &json!(0)),
            "d428311b82b4a16da8eeb79de985e650f5bf7761f954841612cbd34433e5d9db"
        );
    }

    #[test]
    fn an_intact_chain_has_no_broken_link() {
        let [first, second] = [entries()[..1].to_vec(), entries()[1..].to_vec()];
        let middle = chain(GENESIS, &first);
        let rows = vec![
            json!({"session_id": "s", "sequence": 1, "content_json": {"$json": {"kind": "other"}}}),
            row(2, GENESIS, &middle, &first),
            row(3, &middle, AFTER_TWO, &second),
        ];
        assert_eq!(verdict(&database(rows)), Some(json!({"records": 2, "broken": []})));
        assert_eq!(verdict(&database(Vec::new())), None);
        assert_eq!(verdict(&Json::Null), None);
    }

    #[test]
    fn a_broken_link_or_hash_is_named() {
        let [first, second] = [entries()[..1].to_vec(), entries()[1..].to_vec()];
        let middle = chain(GENESIS, &first);
        // The second record skips the first's head; the first's head is not its entries' hash.
        let rows = vec![row(2, GENESIS, AFTER_TWO, &first), row(3, &middle, AFTER_TWO, &second)];
        assert_eq!(
            verdict(&database(rows)),
            Some(json!({"records": 2, "broken": [
                {"sequence": 2, "problem": "head is not the hash of its entries"},
                {"sequence": 3, "problem": "previous_head is not the head before it"},
            ]}))
        );
        // A first record that does not start from the generation's head.
        let rows = vec![row(2, &middle, AFTER_TWO, &second)];
        assert_eq!(
            verdict(&database(rows)),
            Some(
                json!({"records": 1, "broken": [{"sequence": 2, "problem": "previous_head is not the head before it"}]})
            )
        );
    }
}
