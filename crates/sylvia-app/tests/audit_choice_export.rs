//! A pending two-choice sequence across a reopen, or across export and recovery, against 0.4.1. For
//! each variant, from 0.4.1's base: the action awaiting its first choice, the first answer awaiting
//! the second, replays and conflicting answers, then a reopen (`separate`) or Rust's own export and
//! a recovery into a fresh database (`repeated`), then the second answer committing once and every
//! replay after another reopen. Each answer must be 0.4.1's, and the final database 0.4.1's, row
//! for row. One declared difference (`differences/question-set-aside.md`): the questions are asked after
//! a roll, which the open question now notes, so the exported archive has another size and hash. The
//! recovery's receipt is compared without them, after checking that they are the archive's own. The
//! helpers are `choice_resolution.rs`'s.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::authority::{
    ActionCommand, MechanicsChoiceRequest, ResolveMechanicsChoiceCommand, WriterRole,
};
use sylvia_domain::DomainError;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn text(value: &Json, key: &str) -> String {
    value[key].as_str().unwrap().to_owned()
}

fn action(value: &Json) -> ActionCommand {
    ActionCommand {
        campaign_id: text(value, "campaign_id"),
        action_id: text(value, "action_id"),
        idempotency_key: text(value, "idempotency_key"),
        owner_id: text(value, "owner_id"),
        writer: WriterRole::parse(value["writer"].as_str().unwrap()).unwrap(),
        expected_revision: value["expected_revision"].as_i64().unwrap(),
        turn_id: text(value, "turn_id"),
        package_id: text(value, "package_id"),
        tool_name: text(value, "tool_name"),
        parameters: value["parameters"].as_object().unwrap().clone(),
        initiating_session_id: None,
    }
}

fn resolution(value: &Json) -> ResolveMechanicsChoiceCommand {
    ResolveMechanicsChoiceCommand {
        campaign_id: text(value, "campaign_id"),
        action_id: text(value, "action_id"),
        resolution_id: text(value, "resolution_id"),
        owner_id: text(value, "owner_id"),
        expected_revision: value["expected_revision"].as_i64().unwrap(),
        choice_id: text(value, "choice_id"),
        option_id: text(value, "option_id"),
        session_id: value["session_id"].as_str().map(str::to_owned),
        choice_sequence: value["choice_sequence"].as_i64().unwrap(),
    }
}

/// The generator's `failure`: class, code and message.
fn failure(error: ActionError) -> Json {
    match error {
        ActionError::Domain(DomainError::Rejected { error_type, code, message, .. }) => {
            json!({"error": error_type, "code": code, "message": message})
        }
        other => {
            let coded = other.into_coded();
            json!({"error": coded.error_type.unwrap_or("CommandRejected"), "code": coded.code, "message": coded.message})
        }
    }
}

fn request(choice: &MechanicsChoiceRequest) -> Json {
    let options: Vec<Json> = choice
        .options
        .iter()
        .map(|option| {
            json!({"__class__": "MechanicsChoiceOption", "option_id": option.option_id, "label": option.label})
        })
        .collect();
    json!({"__class__": "MechanicsChoiceRequest", "choice_id": choice.choice_id, "prompt": choice.prompt, "options": options})
}

/// The generator's `plain` of a receipt.
fn receipt(execution: ActionExecution) -> Json {
    match execution {
        ActionExecution::Receipt(receipt) => json!({"ok": {
            "__class__": "ActionReceipt",
            "campaign_id": receipt.campaign_id,
            "action_id": receipt.action_id,
            "status": receipt.status.as_str(),
            "result": Json::Object(receipt.result),
            "resulting_revision": receipt.resulting_revision,
        }}),
        ActionExecution::AwaitingChoice(receipt) => json!({"ok": {
            "__class__": "AwaitingChoiceReceipt",
            "campaign_id": receipt.campaign_id,
            "action_id": receipt.action_id,
            "basis_revision": receipt.basis_revision,
            "turn_id": receipt.turn_id,
            "choice": request(&receipt.choice),
            "choice_sequence": receipt.choice_sequence,
        }}),
    }
}

/// Every table's rows, sorted, for comparing a database with 0.4.1's.
fn table_rows(path: &Path) -> BTreeMap<String, Vec<String>> {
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
            let mut statement = connection.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let width = statement.column_count();
            let mut rows: Vec<String> = statement
                .query_map([], |row| {
                    let values: Vec<rusqlite::types::Value> =
                        (0..width).map(|index| row.get(index)).collect::<Result<_, _>>()?;
                    Ok(format!("{values:?}"))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            rows.sort();
            (table, rows)
        })
        .collect()
}

/// The recovery receipts' rows in `rows` with the archive's size and hash, and the hash of the payload
/// that holds both, put as names. `archive` is the file they must describe, where it is at hand.
fn name_the_archive(rows: &mut BTreeMap<String, Vec<String>>, database: &Path, archive: Option<&Path>) {
    let connection = rusqlite::Connection::open(database).unwrap();
    let mut receipts = connection
        .prepare(
            "SELECT archive_sha256, archive_byte_count, semantic_payload_sha256, semantic_payload_json \
             FROM campaign_recovery_receipts",
        )
        .unwrap();
    let receipts = receipts
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .unwrap();
    for receipt in receipts {
        let (hash, size, payload_hash, payload) = receipt.unwrap();
        assert_eq!(payload_hash, sha256_hex(&payload), "the receipt's payload has another hash");
        if let Some(archive) = archive {
            let bytes = std::fs::read(archive).unwrap();
            assert_eq!((&hash, size), (&sha256_hex(&bytes), bytes.len() as i64), "not the archive's");
        }
        for row in rows.get_mut("campaign_recovery_receipts").unwrap() {
            *row = row
                .replace(&hash, "<archive hash>")
                .replace(&payload_hash, "<payload hash>")
                .replace(&size.to_string(), "<archive size>");
        }
    }
}

fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_path_buf();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    (handle, thread)
}

async fn close(handle: StoreHandle, thread: StoreThread) {
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pending_choices_survive_reopen_export_and_recovery_as_in_python() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_choice_export");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("runs.json")).unwrap()).unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("audit-choice-export");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let variants = record["variants"].as_array().unwrap();
    assert_eq!(variants.len(), 2);
    let mut failures = Vec::new();
    for variant in variants {
        let name = variant["name"].as_str().unwrap();
        let mut database = folder.join(format!("{name}.sqlite3"));
        std::fs::write(&database, gunzip(&vectors.join(name).join("base.sqlite3.gz"))).unwrap();
        let archive = folder.join(format!("{name}.sylvia-gm-campaign"));
        let (mut handle, mut thread) = open(&database);
        for (index, step) in variant["steps"].as_array().unwrap().iter().enumerate() {
            let command = &step["command"];
            let got = match step["kind"].as_str().unwrap() {
                "reopen" => {
                    close(handle, thread).await;
                    (handle, thread) = open(&database);
                    continue;
                }
                "export" => {
                    let text = |key: &str| command[key].as_str().unwrap().to_owned();
                    match export_campaign(
                        &handle,
                        &text("operation_id"),
                        &text("campaign_id"),
                        &archive,
                        false,
                    )
                    .await
                    {
                        Ok(_) => json!({"ok": null}),
                        Err(error) => json!({"error": error.to_string()}),
                    }
                }
                "recover" => {
                    close(handle, thread).await;
                    database = folder.join(format!("{name}-recovered.sqlite3"));
                    (handle, thread) = open(&database);
                    match recover_campaign(&handle, command["recovery_id"].as_str().unwrap(), &archive).await
                    {
                        Ok(_) => json!({"ok": null}),
                        Err(error) => json!({"error": error.to_string()}),
                    }
                }
                "act" => match execute_action(&handle, &owner_id, &action(command)).await {
                    Ok(execution) => receipt(execution),
                    Err(error) => failure(error),
                },
                "resolve" => match resolve_mechanics_choice(&handle, &owner_id, &resolution(command)).await {
                    Ok(execution) => receipt(execution),
                    Err(error) => failure(error),
                },
                kind => panic!("unknown step kind {kind}"),
            };
            let (got, want) = (got.to_string(), step["outcome"].to_string());
            if got != want {
                failures.push(format!("{name} #{index} {}\n  Rust   {got}\n  Python {want}", step["name"]));
            }
        }
        close(handle, thread).await;
        let python = folder.join(format!("{name}-python.sqlite3"));
        std::fs::write(&python, gunzip(&vectors.join(name).join("final.sqlite3.gz"))).unwrap();
        let (mut rust_rows, mut python_rows) = (table_rows(&database), table_rows(&python));
        name_the_archive(&mut rust_rows, &database, Some(&archive));
        name_the_archive(&mut python_rows, &python, None);
        for (table, rows) in &python_rows {
            if rust_rows.get(table) != Some(rows) {
                failures.push(format!("{name}: the final {table} rows differ from Python's"));
            }
        }
        if rust_rows.len() != python_rows.len() {
            failures.push(format!(
                "{name}: Rust has tables {:?}, Python {:?}",
                rust_rows.keys(),
                python_rows.keys()
            ));
        }
    }
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}
