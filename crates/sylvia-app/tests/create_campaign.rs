//! Campaign creation against Python's owner (`tests/vectors/create_campaign/
//! create_campaign_runs.json`, written by `generate_create_campaign_runs.py`): each step replayed
//! through `sylvia_app::authority::campaign_creation::create_campaign`, each answer compared with
//! `json_difference`, then each final database row for row.
//!
//! An unnamed campaign's identity is a random UUID (seeded in the generator) and its lock
//! identity hashes it, so in the final rows every UUID and every `lock-<40 hex>` is compared by
//! its order of first appearance, as `campaign_creation.rs` compares them.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::authority::{LifecycleState, Participant, ParticipantFields, StateValue, WriterRole};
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
        // `sqlite3.IntegrityError` for a constraint the insert breaks, with SQLite's own text.
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, Some(message)))
            if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            ("IntegrityError".to_owned(), None, message)
        }
        other => ("RustStoreError".to_owned(), None, other.to_string()),
    };
    let authority = !matches!(class.as_str(), "ValueError" | "TypeError" | "KeyError" | "IntegrityError");
    json!({"error": class, "code": if authority { code } else { None }, "message": message})
}

/// The identities an unnamed campaign gets, by order of first appearance.
#[derive(Default)]
struct Seen {
    uuids: Vec<String>,
    locks: Vec<String>,
}

fn is_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)
}

fn uuid_at(bytes: &[u8], at: usize) -> bool {
    bytes.len() >= at + 36
        && (0..36).all(|index| match index {
            8 | 13 | 18 | 23 => bytes[at + index] == b'-',
            _ => is_hex(bytes[at + index]),
        })
        && (at == 0 || !is_hex(bytes[at - 1]))
}

fn lock_at(bytes: &[u8], at: usize) -> bool {
    bytes[at..].starts_with(b"lock-")
        && bytes.len() >= at + 45
        && bytes[at + 5..at + 45].iter().all(|byte| is_hex(*byte))
}

fn index_of(known: &mut Vec<String>, id: &str) -> usize {
    match known.iter().position(|item| item == id) {
        Some(index) => index,
        None => {
            known.push(id.to_owned());
            known.len() - 1
        }
    }
}

/// `text` with each UUID and each `lock-<40 hex>` replaced by its order of first appearance.
fn normalized(text: &str, seen: &mut Seen) -> String {
    let bytes = text.as_bytes();
    let mut out = String::new();
    let mut at = 0;
    while at < bytes.len() {
        if uuid_at(bytes, at) {
            out.push_str(&format!("uuid#{}", index_of(&mut seen.uuids, &text[at..at + 36])));
            at += 36;
        } else if lock_at(bytes, at) {
            out.push_str(&format!("lock#{}", index_of(&mut seen.locks, &text[at..at + 45])));
            at += 45;
        } else {
            let next = text[at..].chars().next().unwrap();
            out.push(next);
            at += next.len_utf8();
        }
    }
    out
}

fn table_rows(path: &Path) -> BTreeMap<String, Vec<String>> {
    let mut seen = Seen::default();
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

fn text(value: &Json) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn participant(item: &Json) -> Participant {
    Participant::new(ParticipantFields {
        participant_id: text(&item["participant_id"]).unwrap(),
        kind: text(&item["kind"]).unwrap(),
        package_id: text(&item["package_id"]).unwrap(),
        package_version: text(&item["package_version"]).unwrap(),
        data: item["data"].as_object().unwrap().clone(),
        package_sha256: text(&item["package_sha256"]),
        schema_id: text(&item["schema_id"]),
        schema_sha256: text(&item["schema_sha256"]),
        validation_status: text(&item["validation_status"]).unwrap(),
        adaptation_id: text(&item["adaptation_id"]),
    })
    .unwrap()
}

async fn run(store: &StoreHandle, step: &Json) -> Result<Json, StoreError> {
    let candidate_id = text(&step["candidate_id"]).unwrap();
    let lock = store.call(move |store| store.package_candidate(&candidate_id)).await?.package_lock().clone();
    let mut command = CampaignCreate::new(
        text(&step["display_name"]).unwrap(),
        WriterRole::parse(step["writer"].as_str().unwrap()).unwrap(),
        lock,
        text(&step["turn_id"]).unwrap(),
    );
    command.participants = step["participants"].as_array().unwrap().iter().map(participant).collect();
    command.initial_state = step["initial_state"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            StateValue::new(
                text(&item["namespace"]).unwrap(),
                text(&item["key"]).unwrap(),
                item["value"].clone(),
            )
            .unwrap()
        })
        .collect();
    command.lifecycle = LifecycleState::parse(step["lifecycle"].as_str().unwrap()).unwrap();
    command.campaign_id = text(&step["campaign_id"]);
    command.source_handoff_id = text(&step["source_handoff_id"]);
    command.session_id = text(&step["session_id"]);
    let campaign = create_campaign(store, &command).await?;
    Ok(json!({
        "campaign_id": campaign.campaign_id,
        "display_name": campaign.display_name,
        "lifecycle": campaign.lifecycle.as_str(),
        "writer": campaign.writer.as_str(),
        "revision": campaign.revision,
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn create_campaign_answers_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/create_campaign");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("create_campaign_runs.json")).unwrap())
            .unwrap();
    // Python's `uuid.uuid4` is seeded in the generator; the Rust owner makes its own, so an
    // unnamed campaign's identity is checked as a UUID and its answer takes Python's.
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 2);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("create-campaign-{name}"));
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotFound,
                "cannot clear {}: {error}",
                folder.display()
            );
        }
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        std::fs::write(&database, gunzip(&vectors.join(name).join("base.sqlite3.gz"))).unwrap();
        let path = database.clone();
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
        for (index, item) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let step = &item["step"];
            let mut got = match run(&store, step).await {
                Ok(value) => json!({"ok": value}),
                Err(error) => failure(error),
            };
            if step["campaign_id"].is_null() {
                if let (Some(ours), Some(theirs)) =
                    (got["ok"]["campaign_id"].as_str(), item["outcome"]["ok"]["campaign_id"].as_str())
                {
                    assert!(uuid_at(ours.as_bytes(), 0) && ours.len() == 36, "a uuid4: {ours}");
                    got["ok"]["campaign_id"] = Json::from(theirs);
                }
            }
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
                failures.push(format!("{name} #{index} {}: {difference}", step["campaign_id"]));
            }
        }
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let python = folder.join("python.sqlite3");
        std::fs::write(&python, gunzip(&vectors.join(name).join("final.sqlite3.gz"))).unwrap();
        let (rust_rows, python_rows) = (table_rows(&database), table_rows(&python));
        if rust_rows.keys().ne(python_rows.keys()) {
            failures.push(format!("{name}: the final tables differ from Python's"));
        }
        for (table, rows) in &python_rows {
            if rust_rows.get(table) != Some(rows) {
                failures.push(format!("{name}: the final {table} rows differ from Python's"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} campaign creation steps differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
