//! #220 (differences row 72): a reopened session replays Claude Code's ToolSearch rounds and
//! kept-process answers with the same bytes as before the restart. Session evidence is saved as
//! canonical JSON, keys sorted, and Claude reads a tool call's input as written, so a reopened
//! replay that sorted `{"query", "max_results"}` into `{"max_results", "query"}` missed the
//! prompt cache. The test compares bytes, because key order is the point.

use serde_json::{json, Value as Json};
use sylvia_agent::context_ledger::journal::{
    chain, genesis, load_journal, native_answers, native_inputs, native_record,
};
use sylvia_agent::context_ledger::{JOURNAL_KIND, JOURNAL_VERSION};
use sylvia_base::json::{self, Dump};

const EPOCH: &str = "epoch-220";

fn entry(role: &str, text: &str) -> Json {
    json!({"m": {"role": role, "content": text}, "c": "conversation", "k": format!("{role}:{text}")})
}

/// One saved journal record appending `entries` after `base` entries ending at `previous`.
fn journal_record(base: usize, previous: &str, entries: &[Json]) -> (Json, String) {
    let head = chain(previous, entries);
    let record = json!({
        "kind": JOURNAL_KIND, "version": JOURNAL_VERSION, "epoch": EPOCH, "generation": 0,
        "base_count": base, "previous_head": previous, "head": head, "entries": entries,
    });
    (record, head)
}

/// What the owner's session evidence gives back: canonical JSON, keys sorted.
fn stored(record: &Json) -> Json {
    json::loads(&json::dumps(record, Dump::CANONICAL)).unwrap()
}

/// The bytes a fresh Claude Code process is given for `value`, keys as they are held.
fn wire(value: &Json) -> String {
    json::dumps(value, Dump::WIRE)
}

#[test]
fn a_reopened_journal_replays_native_records_in_claude_codes_key_order() {
    let first = [entry("user", "I attack the bandit."), entry("assistant", "Rolling.")];
    let second = [entry("user", "I keep fighting."), entry("assistant", "Again.")];
    let (record_one, head_one) = journal_record(0, &genesis(EPOCH, &json!(0)), &first);
    let (record_two, _) = journal_record(2, &head_one, &second);
    // Claude Code's order: `query` before `max_results`, `type` before `id`.
    let rounds = vec![
        json!({"type": "assistant", "message": {"id": "msg_round", "role": "assistant", "content": [
            {"type": "thinking", "thinking": "", "signature": "sig"},
            {"type": "tool_use", "id": "ts", "name": "ToolSearch",
             "input": {"query": "select:mcp__sylvia__attack", "max_results": 2}},
        ]}}),
        json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": "ts",
             "content": [{"type": "tool_reference", "tool_name": "mcp__sylvia__attack"}]},
        ]}}),
    ];
    let answer = json!({"role": "user", "content": [
        {"type": "tool_result", "tool_use_id": "call-1", "content": [{"type": "text", "text": "{\"hit\":true}"}]},
    ]});

    // The native record as the ledger saves it at boundary 2, then as the owner gives it back.
    let (before, _) = load_journal(std::slice::from_ref(&record_one), EPOCH, None, "seal").unwrap();
    let saved = native_record(&before, "native-1", None, 2, "collected", None, &rounds, answer.as_object());
    let reloaded = stored(&Json::Object(saved));
    assert_ne!(
        wire(&reloaded["records"]),
        wire(&Json::Array(rounds.clone())),
        "canonical evidence alone sorts the keys"
    );

    let records = vec![record_one, record_two, reloaded];
    let (after, reset) = load_journal(&records, EPOCH, None, "seal").unwrap();
    assert_eq!(reset, None);
    let inputs = native_inputs(&after).unwrap();
    assert_eq!(wire(&Json::Array(inputs.records[&2].clone())), wire(&Json::Array(rounds)));
    assert_eq!(wire(&Json::Object(native_answers(&after)[&2].clone())), wire(&answer));
}

/// A native record saved before this change has no `records_text`: it reads as before, from the
/// canonical copy; a text copy that does not hold the same values is not used.
#[test]
fn older_or_mismatched_native_records_read_from_the_canonical_copy() {
    let first = [entry("user", "Go."), entry("assistant", "Gone.")];
    let second = [entry("user", "On."), entry("assistant", "Onward.")];
    let (record_one, head_one) = journal_record(0, &genesis(EPOCH, &json!(0)), &first);
    let (record_two, _) = journal_record(2, &head_one, &second);
    let rounds = vec![
        json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "b": 1, "a": 2}]}}),
    ];
    let (before, _) = load_journal(std::slice::from_ref(&record_one), EPOCH, None, "seal").unwrap();
    let mut saved = native_record(&before, "native-1", None, 2, "collected", None, &rounds, None);

    let mut older = saved.clone();
    older.shift_remove("records_text");
    let (state, _) = load_journal(
        &[record_one.clone(), record_two.clone(), stored(&Json::Object(older))],
        EPOCH,
        None,
        "seal",
    )
    .unwrap();
    let canonical = stored(&Json::Array(rounds.clone()));
    assert_eq!(wire(&Json::Array(native_inputs(&state).unwrap().records[&2].clone())), wire(&canonical));

    saved.insert("records_text".into(), Json::String("[{\"type\":\"user\"}]".into()));
    let (state, _) =
        load_journal(&[record_one, record_two, stored(&Json::Object(saved))], EPOCH, None, "seal").unwrap();
    assert_eq!(wire(&Json::Array(native_inputs(&state).unwrap().records[&2].clone())), wire(&canonical));
}
