//! A campaign's own agent session against Python's owner (`tests/vectors/create_agent_session/
//! create_agent_session_runs.json`, written by `generate_create_agent_session_runs.py`): each step
//! replayed through `sylvia_app::authority::turns::create_agent_session`, each answer compared
//! with `json_difference`, then the final database row for row.
//!
//! A session named without an identity is `session-<uuid4 hex>` (seeded in the generator), so an
//! answer's generated identity is checked by its shape and takes Python's, and in the final rows
//! every `session-<32 hex>` is compared by its order of first appearance (and such a row's
//! `payload_sha256`, which hashes that identity, as a digest).

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::turns::create_agent_session;
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::SessionRecord;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn failure(error: StoreError) -> Json {
    let (class, code, message) = match error {
        StoreError::Coded(coded) => {
            (coded.error_type.unwrap_or("CommandRejected").to_owned(), Some(coded.code), coded.message)
        }
        other => ("RustStoreError".to_owned(), None, other.to_string()),
    };
    let authority = !matches!(class.as_str(), "ValueError" | "TypeError" | "KeyError" | "IntegrityError");
    json!({"error": class, "code": if authority { code } else { None }, "message": message})
}

/// `_plain(SessionRecord)`: its fields in declaration order.
fn record(session: &SessionRecord) -> Json {
    let fields = session.fields();
    json!({
        "session_id": fields.session_id,
        "campaign_id": fields.campaign_id,
        "role": fields.role.as_str(),
        "provider_id": fields.provider_id,
        "model_id": fields.model_id,
        "status": fields.status.as_str(),
        "parent_session_id": fields.parent_session_id,
        "selected_skill": fields.selected_skill,
        "scope": fields.scope,
        "reasoning_effort": fields.reasoning_effort,
        "reasoning_effort_once": fields.reasoning_effort_once,
    })
}

/// Whether `text` is `session-` and 32 lowercase hex digits.
fn generated(text: &str) -> bool {
    text.strip_prefix("session-").is_some_and(|hex| {
        hex.len() == 32 && hex.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

/// `text` with each generated `session-<32 hex>` replaced by its order of first appearance.
fn normalized(text: &str, seen: &mut Vec<String>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("session-") {
        out.push_str(&rest[..at]);
        let candidate = rest.get(at..at + 40).unwrap_or("");
        if generated(candidate) {
            let index = seen.iter().position(|item| item == candidate).unwrap_or_else(|| {
                seen.push(candidate.to_owned());
                seen.len() - 1
            });
            out.push_str(&format!("session#{index}"));
            rest = &rest[at + 40..];
        } else {
            out.push_str("session-");
            rest = &rest[at + 8..];
        }
    }
    out.push_str(rest);
    // A row's `payload_sha256` hashes its generated identity, so on such a row it is compared as
    // a digest only; the row with a given identity keeps its digest and proves the hashing.
    if out.contains("session#") {
        out = digests_hidden(&out);
    }
    out
}

/// `text` with each 64-hex-digit run replaced by `<sha256>`.
fn digests_hidden(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        let run = bytes[at..].iter().take_while(|byte| hex(**byte)).count();
        if run == 64 && (at == 0 || !hex(bytes[at - 1])) {
            out.push_str("<sha256>");
            at += 64;
        } else if run > 0 {
            out.push_str(&text[at..at + run]);
            at += run;
        } else {
            let next = text[at..].chars().next().unwrap();
            out.push(next);
            at += next.len_utf8();
        }
    }
    out
}

fn table_rows(path: &Path) -> BTreeMap<String, Vec<String>> {
    let mut seen = Vec::new();
    let connection = rusqlite::Connection::open(path).unwrap();
    let tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let mut statement =
                connection.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid")).unwrap();
            let width = statement.column_count();
            let rows: Vec<String> = statement
                .query_map([], |row| {
                    let values: Vec<rusqlite::types::Value> =
                        (0..width).map(|index| row.get(index)).collect::<Result<_, _>>()?;
                    Ok(format!("{values:?}"))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            let mut rows: Vec<String> = rows.iter().map(|row| normalized(row, &mut seen)).collect();
            rows.sort();
            (table, rows)
        })
        .collect()
}

fn text(value: &Json) -> Option<&str> {
    value.as_str()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_agent_session_answers_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/create_agent_session");
    let record_json: Json = serde_json::from_str(
        &std::fs::read_to_string(vectors.join("create_agent_session_runs.json")).unwrap(),
    )
    .unwrap();
    let runs = record_json["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 9);
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("create-agent-session");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip(&vectors.join("base.sqlite3.gz"))).unwrap();
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut failures = Vec::new();
    for item in runs {
        let step = &item["step"];
        let name = step["name"].as_str().unwrap();
        let answer = create_agent_session(
            &store,
            text(&step["campaign_id"]).unwrap(),
            WriterRole::parse(step["role"].as_str().unwrap()).unwrap(),
            text(&step["provider_id"]).unwrap(),
            text(&step["model_id"]).unwrap(),
            text(&step["session_id"]),
            text(&step["parent_session_id"]),
            text(&step["selected_skill"]),
        )
        .await;
        let mut got = match answer {
            Ok(session) => json!({"ok": record(&session)}),
            Err(error) => failure(error),
        };
        if !step["session_id"].as_str().is_some_and(|id| !id.is_empty()) {
            if let (Some(ours), Some(theirs)) =
                (got["ok"]["session_id"].as_str(), item["outcome"]["ok"]["session_id"].as_str())
            {
                assert!(generated(ours), "{name}: a generated identity: {ours}");
                got["ok"]["session_id"] = Json::from(theirs);
            }
        }
        if let Some(difference) = json_difference(&got, &item["outcome"]) {
            failures.push(format!("{name}: {difference}"));
        }
    }
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip(&vectors.join("final.sqlite3.gz"))).unwrap();
    let (rust_rows, python_rows) = (table_rows(&database), table_rows(&python));
    if rust_rows.keys().ne(python_rows.keys()) {
        failures.push("the final tables differ from Python's".into());
    }
    for (table, rows) in &python_rows {
        if rust_rows.get(table) != Some(rows) {
            failures.push(format!("the final {table} rows differ from Python's"));
        }
    }
    assert!(failures.is_empty(), "{} session steps differ:\n{}", failures.len(), failures.join("\n"));
}
