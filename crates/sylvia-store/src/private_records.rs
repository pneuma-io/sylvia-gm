//! The optional private provider member of a portable archive: row validation, the export's
//! encoding, and the decoding archive validation and recovery use.
//!
//! A continuation payload holding an integer past 64 bits is refused as an invalid member
//! (`docs/rust-port/differences.md`).

use crate::error::{StoreError, StoreResult};
use rusqlite::types::Value;
use std::collections::{HashMap, HashSet};
use sylvia_base::json::{self, Dump, HookPolicy};
use sylvia_base::RecordDiagnostic;
use sylvia_base::{Json, JsonMap};

pub const MEMBER_NAME: &str = "provider-private.jsonl";
pub const MAX_BYTES: usize = 67_108_864;
pub const MAX_ROW_BYTES: usize = 16_777_216;
pub const MAX_ROWS: usize = 250_000;
/// `FIELDS`, in the member's order.
pub const FIELDS: [&str; 11] = [
    "session_id",
    "attempt_id",
    "response_id",
    "turn_id",
    "basis_message_id",
    "source_order",
    "provider_id",
    "model_id",
    "kind",
    "payload",
    "status",
];

pub fn reject() -> StoreError {
    crate::error::rejected(
        "Invalid private provider archive member",
        "portable_export_invalid_private_records",
    )
}

/// The member's rows as a diagnostic names them: the `provider_private_records` table.
pub const TABLE: &str = "provider_private_records";
/// The columns that identify a private row, in key order.
const KEY: [&str; 3] = ["session_id", "attempt_id", "source_order"];

/// The private row at `index` (its line, from 1, is `index + 1`), keyed by whatever identity it
/// holds, with the field that refused it.
fn private_row(index: usize, row: Option<&Json>, field: Option<&str>) -> RecordDiagnostic {
    RecordDiagnostic {
        table: Some(TABLE.to_owned()),
        key: row
            .map(|row| KEY.iter().map(|name| row.get(*name).cloned().unwrap_or(Json::Null)).collect())
            .unwrap_or_default(),
        column: field.map(str::to_owned),
        line: Some(index as u64 + 1),
        ..RecordDiagnostic::default()
    }
}

/// [`reject`] at the private row `index`.
fn reject_at(index: usize, row: Option<&Json>, field: Option<&str>) -> StoreError {
    reject().at_record(|| private_row(index, row, field))
}

/// The rules each row meets, and what the rows seen so far share: the identities taken and each
/// attempt's status.
struct RowRules<'a> {
    session_ids: &'a HashSet<String>,
    identities: HashSet<(String, String, i64)>,
    attempts: HashMap<(String, String), String>,
}

impl<'a> RowRules<'a> {
    fn new(session_ids: &'a HashSet<String>) -> Self {
        Self { session_ids, identities: HashSet::new(), attempts: HashMap::new() }
    }

    /// The row at `index` in [`FIELDS`] order, or the refusal naming it and its field. A refused
    /// row's identity and status are not taken.
    fn check(&mut self, index: usize, value: &Json) -> StoreResult<Vec<(String, Json)>> {
        let refuse = |field: Option<&str>| reject_at(index, Some(value), field);
        let Json::Object(row) = value else { return Err(reject_at(index, None, None)) };
        if row.len() != FIELDS.len() || FIELDS.iter().any(|field| !row.contains_key(*field)) {
            return Err(refuse(None));
        }
        let text = |field: &str| match &row[field] {
            Json::String(text) if !text.is_empty() => Some(text.clone()),
            _ => None,
        };
        if let Some(field) = FIELDS.iter().find(|field| **field != "source_order" && text(field).is_none()) {
            return Err(refuse(Some(field)));
        }
        let (session_id, attempt_id) =
            (text("session_id").unwrap_or_default(), text("attempt_id").unwrap_or_default());
        // `type(order) is not int or order < 0`.
        let order = match &row["source_order"] {
            Json::Number(number) if number.is_i64() || number.is_u64() => number.as_i64(),
            _ => None,
        };
        let Some(order) = order.filter(|order| *order >= 0) else { return Err(refuse(Some("source_order"))) };
        if !self.session_ids.contains(&session_id) {
            return Err(refuse(Some("session_id")));
        }
        let kind = text("kind").unwrap_or_default();
        let status = text("status").unwrap_or_default();
        if !matches!(kind.as_str(), "thinking" | "continuation") {
            return Err(refuse(Some("kind")));
        }
        if !matches!(status.as_str(), "partial" | "completed" | "interrupted") {
            return Err(refuse(Some("status")));
        }
        let identity = (session_id.clone(), attempt_id.clone(), order);
        if self.identities.contains(&identity) {
            return Err(refuse(None));
        }
        if self.attempts.get(&(session_id.clone(), attempt_id.clone())).is_some_and(|seen| *seen != status) {
            return Err(refuse(Some("status")));
        }
        if kind == "continuation" {
            // Duplicate members are refused; `NaN` and `Infinity` are read.
            let policy = HookPolicy { refuse_duplicates: true, refuse_constants: false };
            match json::loads_hooked(&text("payload").unwrap_or_default(), policy) {
                Ok(read) if matches!(read.value, Json::Object(_)) => {}
                _ => return Err(refuse(Some("payload"))),
            }
        }
        self.identities.insert(identity);
        self.attempts.insert((session_id, attempt_id), status);
        Ok(FIELDS.iter().map(|field| ((*field).to_owned(), row[*field].clone())).collect())
    }
}

/// Every row an object with exactly [`FIELDS`], its texts non-empty, its `source_order` a
/// non-negative integer, its session in `session_ids`, its identity unique and its attempt's status
/// consistent; each row comes back in [`FIELDS`] order. A refusal names the first row that breaks
/// a rule, by its line and identity.
pub fn validate_rows(rows: &[Json], session_ids: &HashSet<String>) -> StoreResult<Vec<JsonMap>> {
    let mut rules = RowRules::new(session_ids);
    let mut result = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        if result.len() >= MAX_ROWS {
            return Err(reject());
        }
        result.push(rules.check(index, row)?.into_iter().collect());
    }
    Ok(result)
}

/// Every row of the member `data` that breaks a rule, each with the field that refused it, read
/// against `session_ids`: a row that isn't JSON, breaks a rule on its own or against an earlier
/// accepted row, or is a last line without its line ending. The member's size and row count
/// bounds are about no one row, so they aren't listed.
pub fn invalid_rows(data: &[u8], session_ids: &HashSet<String>) -> Vec<RecordDiagnostic> {
    let mut rules = RowRules::new(session_ids);
    let mut invalid = Vec::new();
    let lines = member_lines(data);
    let last = lines.len().checked_sub(1).filter(|_| !data.ends_with(b"\n"));
    for (index, line) in lines.into_iter().enumerate() {
        let read = (line.len() <= MAX_ROW_BYTES).then(|| read_line(line)).flatten();
        let Some(value) = read else {
            invalid.push(private_row(index, None, None));
            continue;
        };
        match rules.check(index, &value) {
            Err(error) => invalid.extend(error.record().cloned()),
            // A cut-off last line can still read as a whole row.
            Ok(_) if Some(index) == last => invalid.push(private_row(index, Some(&value), None)),
            Ok(_) => {}
        }
    }
    invalid
}

/// One member line as a JSON object, decoded by its leading bytes.
fn read_line(line: &[u8]) -> Option<Json> {
    let text = json::decode_detected(line).ok()?;
    let policy = HookPolicy { refuse_duplicates: true, refuse_constants: false };
    json::loads_hooked(&text, policy).ok().map(|read| read.value).filter(|value| value.as_object().is_some())
}

/// A row of `provider_private_records` in [`FIELDS`] order, for validation: a value that is
/// neither text nor an integer is refused whatever it holds, so it stands as `null`.
fn row_json(row: &[Value]) -> Json {
    Json::Object(
        FIELDS
            .iter()
            .zip(row)
            .map(|(field, value)| {
                let value = match value {
                    Value::Text(text) => Json::String(text.clone()),
                    Value::Integer(number) => Json::from(*number),
                    _ => Json::Null,
                };
                ((*field).to_owned(), value)
            })
            .collect(),
    )
}

/// The member's JSONL bytes, for rows read from `provider_private_records` in [`FIELDS`] order.
pub fn encode(rows: &[Vec<Value>], session_ids: &HashSet<String>) -> StoreResult<Vec<u8>> {
    let rows: Vec<Json> = rows.iter().map(|row| row_json(row)).collect();
    let mut output = Vec::new();
    for row in validate_rows(&rows, session_ids)? {
        let mut line = json::dump_bytes(&Json::Object(row), Dump::CANONICAL.sorted(false));
        line.push(b'\n');
        if line.len() > MAX_ROW_BYTES || output.len() + line.len() > MAX_BYTES {
            return Err(reject());
        }
        output.extend(line);
    }
    Ok(output)
}

/// The member's rows, one JSON line each, decoded by its leading bytes (UTF-8, with or without
/// its byte order mark, UTF-16 or UTF-32), as 0.4.1 accepted them. Empty data is no rows. A lone
/// surrogate is refused.
pub fn decode(data: &[u8], session_ids: &HashSet<String>) -> StoreResult<Vec<JsonMap>> {
    if data.len() > MAX_BYTES {
        return Err(reject());
    }
    let lines = member_lines(data);
    if !data.is_empty() && !data.ends_with(b"\n") {
        return Err(reject_at(lines.len() - 1, None, None));
    }
    let mut rows = Vec::new();
    for (index, line) in lines.into_iter().enumerate() {
        if rows.len() >= MAX_ROWS {
            return Err(reject());
        }
        match (line.len() <= MAX_ROW_BYTES).then(|| read_line(line)).flatten() {
            Some(row) => rows.push(row),
            None => return Err(reject_at(index, None, None)),
        }
    }
    validate_rows(&rows, session_ids)
}

/// The member's lines, each with its ending: lines end at `\n`, `\r` or `\r\n`. A row's line
/// number is its place here, from 1.
pub fn member_lines(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < data.len() {
        let end = match data[index] {
            b'\n' => index + 1,
            b'\r' if data.get(index + 1) == Some(&b'\n') => index + 2,
            b'\r' => index + 1,
            _ => {
                index += 1;
                continue;
            }
        };
        lines.push(&data[start..end]);
        start = end;
        index = end;
    }
    if start < data.len() {
        lines.push(&data[start..]);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The size bound at its real limit; each answer was recorded from 0.4.1 on the same bytes.
    #[test]
    fn the_member_row_and_row_count_bounds_refuse_as_python_does() {
        let sessions: HashSet<String> = ["s".to_owned()].into();
        let line = |length: usize| {
            let mut bytes = vec![b'x'; length];
            bytes.push(b'\n');
            bytes
        };
        for (name, data) in [
            ("member over", line(MAX_BYTES)),
            ("row over", line(MAX_ROW_BYTES + 1)),
            ("row at the limit, not JSON", line(MAX_ROW_BYTES)),
            ("rows over", vec![b'\n'; MAX_ROWS + 1]),
        ] {
            let refused = decode(&data, &sessions).map(drop).expect_err(name);
            let coded = refused.rejection().unwrap_or_else(|| panic!("{name}: {refused:?}"));
            assert_eq!(
                (coded.code.as_str(), coded.message.as_str()),
                ("portable_export_invalid_private_records", "Invalid private provider archive member"),
                "{name}"
            );
        }
    }

    fn row(session: &str, attempt: &str, order: i64, status: &str) -> String {
        serde_json::json!({
            "session_id": session, "attempt_id": attempt, "response_id": "r", "turn_id": "t",
            "basis_message_id": "m", "source_order": order, "provider_id": "p", "model_id": "m",
            "kind": "thinking", "payload": "x", "status": status,
        })
        .to_string()
    }

    fn place(record: &RecordDiagnostic) -> (Option<u64>, Option<&str>, &[Json]) {
        assert_eq!(record.table.as_deref(), Some(TABLE));
        (record.line, record.column.as_deref(), &record.key)
    }

    #[test]
    fn a_refusal_names_the_first_damaged_row() {
        let sessions: HashSet<String> = ["s".to_owned()].into();
        let data = format!("{}\n{}\n", row("s", "a", 0, "completed"), row("gone", "a", 1, "completed"));
        let refused = decode(data.as_bytes(), &sessions).expect_err("an unknown session");
        let record = refused.record().expect("the refusal names its row");
        assert_eq!(
            place(record),
            (Some(2), Some("session_id"), &[Json::from("gone"), "a".into(), 1.into()][..])
        );
        let cut = format!("{}\n{}", row("s", "a", 0, "completed"), &row("s", "a", 1, "completed")[..20]);
        let refused = decode(cut.as_bytes(), &sessions).expect_err("a cut-off last line");
        assert_eq!(refused.record().and_then(|record| record.line), Some(2));
    }

    #[test]
    fn every_damaged_row_is_listed_and_the_rest_are_not() {
        let sessions: HashSet<String> = ["s".to_owned()].into();
        let lines = [
            row("s", "a", 0, "completed"),
            row("gone", "a", 0, "completed"),
            "{not json".to_owned(),
            row("s", "a", 0, "completed"),
            row("s", "a", 1, "partial"),
            row("s", "b", 0, "completed"),
        ];
        let invalid = invalid_rows((lines.join("\n") + "\n").as_bytes(), &sessions);
        let places: Vec<_> = invalid.iter().map(|record| (record.line, record.column.clone())).collect();
        assert_eq!(
            places,
            [
                (Some(2), Some("session_id".to_owned())),
                (Some(3), None),
                (Some(4), None),
                (Some(5), Some("status".to_owned())),
            ]
        );
        let cut = format!("{}\n{}", row("s", "a", 0, "completed"), row("s", "b", 0, "completed"));
        let invalid = invalid_rows(cut.as_bytes(), &sessions);
        assert_eq!(invalid.iter().map(|record| record.line).collect::<Vec<_>>(), [Some(2)]);
        assert!(invalid_rows(b"", &sessions).is_empty());
    }

    /// Every way a row is refused, with saved thinking in it: neither the refusal nor the list of
    /// damaged rows, which a repair shows to Builder's model, holds any of the payload.
    #[test]
    fn no_refusal_repeats_the_payload() {
        const THINKING: &str = "SAVED-THINKING";
        let sessions: HashSet<String> = ["s".to_owned()].into();
        let with = |edit: &dyn Fn(&mut JsonMap)| {
            let mut row: Json = serde_json::from_str(&row("s", "a", 0, "completed")).unwrap();
            let row = row.as_object_mut().unwrap();
            row.insert("payload".into(), THINKING.into());
            edit(row);
            serde_json::to_string(row).unwrap()
        };
        let set =
            |field: &'static str, value: Json| with(&|row| drop(row.insert(field.into(), value.clone())));
        let whole = with(&|_| {});
        let continuation = |payload: String| {
            with(&|row| {
                row.insert("kind".into(), "continuation".into());
                row.insert("payload".into(), payload.clone().into());
            })
        };
        let mut damaged: Vec<(String, Vec<u8>)> = vec![
            ("cut row".into(), whole[..whole.len() - 5].into()),
            ("not an object".into(), format!("[\"{THINKING}\"]").into()),
            ("extra field".into(), set("thinking", THINKING.into()).into()),
            ("missing field".into(), with(&|row| drop(row.remove("status"))).into()),
            (
                "repeated field".into(),
                whole.replacen('{', &format!("{{\"payload\":\"{THINKING}\","), 1).into(),
            ),
            ("not UTF-8".into(), [whole.as_bytes(), b"\xff"].concat()),
            ("lone surrogate".into(), whole.replace(THINKING, &format!("{THINKING}\\ud800")).into()),
            ("payload not text".into(), set("payload", serde_json::json!({"text": THINKING})).into()),
            ("order below zero".into(), set("source_order", (-1).into()).into()),
            ("order not an integer".into(), set("source_order", 1.5.into()).into()),
            ("unknown session".into(), set("session_id", "gone".into()).into()),
            ("unknown kind".into(), set("kind", "other".into()).into()),
            ("unknown status".into(), set("status", "other".into()).into()),
            ("continuation not JSON".into(), continuation(THINKING.into()).into()),
            ("continuation not an object".into(), continuation(format!("[\"{THINKING}\"]")).into()),
            (
                "continuation repeating a name".into(),
                continuation(format!("{{\"{THINKING}\":1,\"{THINKING}\":2}}")).into(),
            ),
            ("same identity twice".into(), format!("{whole}\n{whole}").into()),
            (
                "two statuses in one attempt".into(),
                format!(
                    "{whole}\n{}",
                    with(&|row| {
                        row.insert("source_order".into(), 1.into());
                        row.insert("status".into(), "partial".into());
                    })
                )
                .into(),
            ),
            ("row over its size".into(), set("payload", THINKING.repeat(MAX_ROW_BYTES / 10).into()).into()),
        ];
        for field in FIELDS.into_iter().filter(|field| !matches!(*field, "source_order" | "payload")) {
            damaged.push((format!("empty {field}"), set(field, "".into()).into()));
        }
        for (name, mut data) in damaged {
            let shown = |data: &[u8]| {
                let refused = decode(data, &sessions).map(drop).expect_err(&name);
                assert!(refused.record().is_some(), "{name}: the refusal names its row");
                let listed = invalid_rows(data, &sessions);
                assert!(!listed.is_empty(), "{name}");
                format!("{refused:?} {listed:?}")
            };
            let unfinished = shown(&data);
            data.push(b'\n');
            let finished = shown(&data);
            assert!(!format!("{unfinished}{finished}").contains(THINKING), "{name}: {unfinished} {finished}");
        }
    }
}
