//! The Campaign Interview's Creation Subflow against Python's owner
//! (`tests/vectors/creation_subflow/creation_subflow_runs.json`, written by
//! `generate_creation_subflow_runs.py`): each step replayed through
//! `sylvia_app::authority::guided` (`start_guided_creation_subflow`,
//! `return_guided_creation_subflow`, `advance_guided_campaign_draft`) and the store handle's
//! `append_agent_message`, each answer compared with `json_difference`, then each final database
//! row for row.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use sylvia_app::authority::guided::{
    advance_guided_campaign_draft, return_guided_creation_subflow, start_guided_creation_subflow,
    AdvanceAnswer, CreationSubflowReturn, CreationSubflowStart,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::session::SessionMessageKind;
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
    let authority = !matches!(class.as_str(), "ValueError" | "TypeError" | "KeyError");
    json!({"error": class, "code": if authority { code } else { None }, "message": message})
}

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

fn subflow(result: sylvia_domain::authority::GuidedCreationSubflow) -> Json {
    json!({
        "campaign_id": result.campaign_id,
        "parent_session_id": result.parent_session_id,
        "child_session_id": result.child_session_id,
        "purpose": result.purpose,
        "current_step": result.current_step,
        "status": result.status,
        "construction_revision": result.construction_revision,
    })
}

async fn run(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    campaign_id: &str,
    session_id: &str,
    step: &Json,
) -> Result<Json, StoreError> {
    let text = |key: &str| step[key].as_str().unwrap().to_owned();
    match step["op"].as_str().unwrap() {
        "start" => {
            let (operation, purpose, visible, child) =
                (text("operation_id"), text("purpose"), text("visible_answer"), text("child_session_id"));
            let parent = step["parent_session_id"].as_str().unwrap_or(session_id).to_owned();
            let result = start_guided_creation_subflow(
                store,
                bundled,
                &CreationSubflowStart {
                    operation_id: &operation,
                    campaign_id,
                    parent_session_id: &parent,
                    expected_construction_revision: step["expected_construction_revision"].as_i64().unwrap(),
                    purpose: &purpose,
                    visible_answer: &visible,
                    child_session_id: &child,
                    trigger_message_id: step["trigger_message_id"].as_str(),
                },
            )
            .await?;
            Ok(subflow(result))
        }
        "return" => {
            let (operation, child) = (text("operation_id"), text("child_session_id"));
            let result = return_guided_creation_subflow(
                store,
                &CreationSubflowReturn {
                    operation_id: &operation,
                    campaign_id,
                    parent_session_id: session_id,
                    child_session_id: &child,
                    expected_construction_revision: step["expected_construction_revision"].as_i64().unwrap(),
                    use_result: step["use_result"].as_bool().unwrap(),
                },
            )
            .await?;
            Ok(subflow(result))
        }
        "append" => {
            let kind = SessionMessageKind::parse(step["kind"].as_str().unwrap()).unwrap();
            store
                .append_agent_message(
                    step["session_id"].as_str().unwrap(),
                    step["message_id"].as_str().unwrap(),
                    kind,
                    step["content"].as_object().unwrap(),
                )
                .await?;
            Ok(Json::Null)
        }
        "advance" => {
            let (operation, current, visible) =
                (text("operation_id"), text("current_step"), text("visible_answer"));
            let draft = advance_guided_campaign_draft(
                store,
                bundled,
                &AdvanceAnswer {
                    operation_id: &operation,
                    campaign_id,
                    builder_session_id: session_id,
                    expected_construction_revision: step["expected_construction_revision"].as_i64().unwrap(),
                    current_step: &current,
                    visible_answer: &visible,
                    answer: &step["answer"],
                },
            )
            .await?;
            Ok(json!({
                "campaign_id": draft.campaign_id,
                "builder_session_id": draft.builder_session_id,
                "current_step": draft.current_step,
                "construction_revision": draft.construction_revision,
                "resulting_revision": draft.resulting_revision,
                "answer_message_id": draft.answer_message_id,
            }))
        }
        other => panic!("unknown op {other}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn creation_subflows_answer_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/creation_subflow");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("creation_subflow_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 5);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let (campaign_id, session_id) =
            (scenario["campaign_id"].as_str().unwrap(), scenario["parent_session_id"].as_str().unwrap());
        let folder =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("subflow-{name}"));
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
            let got = match run(&store, &bundled, campaign_id, session_id, step).await {
                Ok(value) => json!({"ok": value}),
                Err(error) => failure(error),
            };
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
                failures
                    .push(format!("{name} #{index} {} {}: {difference}", step["op"], step["operation_id"]));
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
    assert!(failures.is_empty(), "{} subflow steps differ:\n{}", failures.len(), failures.join("\n"));
}
