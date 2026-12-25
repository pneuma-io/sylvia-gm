//! The GM's saved context records as they may leave the owner: only a marker, never the record,
//! which holds GM-private data. `sylvia_agent::context_ledger` writes and reads the records.

use sylvia_base::{CodedError, CodedResult, Json, JsonMap};

/// The session evidence the journal is saved as.
pub const JOURNAL_KIND: &str = "gm_wire_journal";
/// Claude Code's own context records, saved per request.
pub const NATIVE_KIND: &str = "gm_native_records";

fn get(value: &JsonMap, key: &str) -> Json {
    value.get(key).cloned().unwrap_or(Json::Null)
}

/// The count of a list or mapping; absent (`null`) counts nothing. Any other value is a damaged
/// record, the owner's internal fault.
fn length_or_empty(value: &Json) -> CodedResult<usize> {
    match value {
        Json::Null => Ok(0),
        Json::Array(items) => Ok(items.len()),
        Json::Object(map) => Ok(map.len()),
        other => Err(CodedError::new(
            "internal_error",
            format!("JSON {} has no length", sylvia_domain::json_read::json_type(other)),
        )
        .with_error_type("TypeError")),
    }
}

/// A record left out of an export keeps only its kind.
fn stub_marker(value: &JsonMap) -> Option<JsonMap> {
    if value.get("omitted_from_export") != Some(&Json::Bool(true)) {
        return None;
    }
    let mut stub = JsonMap::new();
    stub.insert("kind".into(), get(value, "kind"));
    stub.insert("omitted_from_export".into(), Json::Bool(true));
    Some(stub)
}

/// The only part of a native-records record that may leave the owner.
pub fn native_marker(value: &JsonMap) -> CodedResult<JsonMap> {
    if let Some(stub) = stub_marker(value) {
        return Ok(stub);
    }
    let mut marker = JsonMap::new();
    marker.insert("kind".into(), NATIVE_KIND.into());
    for key in ["native_record_id", "epoch", "generation", "boundary", "status"] {
        marker.insert(key.into(), get(value, key));
    }
    marker.insert("record_count".into(), length_or_empty(&get(value, "records"))?.into());
    Ok(marker)
}

/// The only part of a journal record that may leave the owner (it holds GM-private data).
pub fn journal_marker(value: &JsonMap) -> CodedResult<JsonMap> {
    if let Some(stub) = stub_marker(value) {
        return Ok(stub);
    }
    let mut marker = JsonMap::new();
    marker.insert("kind".into(), JOURNAL_KIND.into());
    for key in ["journal_record_id", "epoch", "generation", "base_count"] {
        marker.insert(key.into(), get(value, key));
    }
    marker.insert("entry_count".into(), length_or_empty(&get(value, "entries"))?.into());
    Ok(marker)
}
