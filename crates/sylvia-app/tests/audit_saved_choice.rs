//! A saved mechanics choice committed, narrated and reopened, against 0.4.1. From 0.4.1's base: the
//! opening narration through a narration attempt, the action awaiting its choice, the answer
//! committing once and its retry, the response narration, a reopen, and the player's projection
//! after each stage. Each answer and projection must be 0.4.1's, and the final database 0.4.1's,
//! row for row. The receipt helpers are `choice_resolution.rs`'s.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::narration_attempts as narration;
use sylvia_app::authority::player_projection::player_projection;
use sylvia_base::Json;
use sylvia_domain::authority::{
    ActionCommand, MechanicsChoiceRequest, ResolveMechanicsChoiceCommand, WriterRole,
};
use sylvia_domain::authority::{PlayerProjection, ProseChannel};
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

/// The generator's projection: every field, in its order.
fn projection(item: &PlayerProjection) -> Json {
    json!({
        "kind": item.kind.as_str(),
        "sequence": item.sequence,
        "text": item.text,
        "safe_payload": Json::Object(item.safe_payload.clone()),
        "collapsed_by_default": item.collapsed_by_default,
        "provisional": item.provisional,
        "action_id": item.action_id,
        "attempt_id": item.attempt_id,
    })
}

/// The store as 0.4.1 opens it for the steps (`disconnect_grace_seconds=1`).
fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_path_buf();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    handle.narration().set_disconnect_grace(1.0).unwrap();
    (handle, thread)
}

async fn narrate(handle: &StoreHandle, command: &Json) -> Result<(), ActionError> {
    let text = |key: &str| command[key].as_str().unwrap().to_owned();
    let campaign = "campaign-runtime";
    narration::start_narration_attempt(
        handle,
        narration::NarrationStart {
            campaign_id: campaign.into(),
            attempt_id: text("attempt_id"),
            turn_id: text("turn_id"),
            cancel: Box::new(|| {}),
            last_action_id: command["last_action_id"].as_str().map(str::to_owned),
            interruption_id: None,
        },
    )
    .await?;
    narration::emit_narration_token(
        handle,
        campaign,
        &text("attempt_id"),
        ProseChannel::Talk,
        &text("text"),
        None,
    )
    .await?;
    narration::complete_narration_attempt(handle, campaign, &text("attempt_id")).await?;
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_saved_choice_commits_narrates_and_reopens_as_in_python() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_saved_choice");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("runs.json")).unwrap()).unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("audit-saved-choice");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip(&vectors.join("base.sqlite3.gz"))).unwrap();
    let (mut handle, mut thread) = open(&database);
    let mut failures = Vec::new();
    for (index, step) in record["steps"].as_array().unwrap().iter().enumerate() {
        let command = &step["command"];
        let got = match step["kind"].as_str().unwrap() {
            "reopen" => {
                drop(handle);
                tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
                (handle, thread) = open(&database);
                continue;
            }
            "narrate" => match narrate(&handle, command).await {
                Ok(()) => json!({"ok": null}),
                Err(error) => failure(error),
            },
            "projection" => match player_projection(&handle, "campaign-runtime").await {
                Ok(mut items) => {
                    // The question is asked after a roll, and its card now says that the roll stands
                    // (`differences/question-set-aside.md`).
                    for item in items.iter_mut().filter(|item| item.kind.as_str() == "mechanics_choice") {
                        let noted = item.safe_payload.shift_remove("roll_stands");
                        assert_eq!(noted, Some(Json::Bool(true)), "#{index} {}", step["name"]);
                    }
                    json!({"ok": items.iter().map(projection).collect::<Vec<_>>()})
                }
                Err(error) => failure(error),
            },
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
        if got != step["outcome"] {
            failures.push(format!("#{index} {}: Rust {got}, Python {}", step["name"], step["outcome"]));
        }
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip(&vectors.join("final.sqlite3.gz"))).unwrap();
    let (rust_rows, python_rows) = (table_rows(&database), table_rows(&python));
    for (table, rows) in &python_rows {
        if rust_rows.get(table) != Some(rows) {
            failures.push(format!("the final {table} rows differ from Python's"));
        }
    }
    if rust_rows.len() != python_rows.len() {
        failures.push(format!("Rust has tables {:?}, Python {:?}", rust_rows.keys(), python_rows.keys()));
    }
    assert!(failures.is_empty(), "{} differ: {failures:#?}", failures.len());
}
