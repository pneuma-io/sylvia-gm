//! Package activation against 0.4.1: each scenario's steps replayed through
//! `sylvia_app::authority::activation::activate_package` with the migration and fault the step
//! names, each answer compared with `json_difference`, then each final database row for row.
//!
//! The commit faults stand in for the recording's: `before` and `after` raise before and after
//! the activation commit; `rolled-back`, `durable` and `incoherent` replace the commit (raise with
//! nothing committed; commit, then raise; roll back, change the campaign's state, then raise).

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::activation::activate_package;
use sylvia_base::testing::json_difference;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_library::{ActivationCommand, ActivationResult};
use sylvia_domain::DomainError;
use sylvia_store::activation::activation_hit;
use sylvia_store::store::Faults;
use sylvia_store::stored::verify_stored_authority;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn failure(error: ActionError) -> Json {
    let (class, code, message) = match error {
        ActionError::Domain(DomainError::Uncaught { error_type, message }) => {
            (error_type.to_owned(), None, message)
        }
        ActionError::Domain(error) => (
            error.python_class().to_owned(),
            error.rejection().map(|coded| coded.code),
            error.message().to_owned(),
        ),
        ActionError::Store(StoreError::Coded(coded)) => {
            (coded.error_type.unwrap_or("CommandRejected").to_owned(), Some(coded.code), coded.message)
        }
        // `StoreError::Other` keeps an uncaught exception's text, not its class; here only the
        // armed faults raise one, and the generator's raise `RuntimeError`.
        ActionError::Store(StoreError::Other(message)) => ("RuntimeError".to_owned(), None, message),
        ActionError::Store(other) => ("RustStoreError".to_owned(), None, other.to_string()),
    };
    let authority = !matches!(
        class.as_str(),
        "ValueError" | "TypeError" | "KeyError" | "AttributeError" | "RuntimeError"
    );
    json!({"error": class, "code": if authority { code } else { None }, "message": message})
}

fn result_json(result: &ActivationResult) -> Json {
    json!({
        "campaign_id": result.campaign_id,
        "activation_id": result.activation_id,
        "status": result.status.as_str(),
        "old_lock_id": result.old_lock_id,
        "new_lock_id": result.new_lock_id,
        "resulting_revision": result.resulting_revision,
        "payload_sha256": result.payload_sha256,
        "replayed": result.replayed,
        "resolution": result.resolution,
    })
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

/// The generator's migrations, by name.
fn migrate(name: &str, state: JsonMap) -> Result<Json, ActionError> {
    let mut state = state;
    let ready = || json!({"ready": true});
    match name {
        "plus100" => {
            let counter = state["clockwork.counter"].as_i64().unwrap();
            state.insert("clockwork.counter".into(), (counter + 100).into());
            Ok(Json::Object(state))
        }
        "identity" => Ok(Json::Object(state)),
        "raise" => Err(DomainError::uncaught("RuntimeError", "migration failed").into()),
        "flat" => Ok(json!({"counter": 1})),
        "undeclared" => {
            state.insert("other.counter".into(), 1.into());
            Ok(Json::Object(state))
        }
        "initialize" => Ok(json!({
            "synthetic.rules-core.v1.state": ready(),
            "synthetic.campaign-setting.v1.state": ready(),
        })),
        "unknown-package" => Ok(json!({"synthetic.unknown.state": {}})),
        "nested-package" => Ok(json!({"synthetic.rules.setting.state": {}})),
        other => panic!("unknown migration {other}"),
    }
}

fn raise(message: &str) -> StoreError {
    DomainError::uncaught("RuntimeError", message).into()
}

/// The commit faults, raising when `armed` names theirs.
fn faults(armed: &Arc<Mutex<Option<String>>>, campaign_id: &str) -> Faults {
    let named = |name: &'static str, message: &'static str| {
        let armed = Arc::clone(armed);
        Box::new(move || -> StoreResult<()> {
            if armed.lock().unwrap().as_deref() == Some(name) {
                return Err(raise(message));
            }
            Ok(())
        }) as Box<dyn Fn() -> StoreResult<()> + Send>
    };
    let (armed_commit, campaign) = (Arc::clone(armed), campaign_id.to_owned());
    Faults {
        before_activation_commit: Some(named("before", "precommit failed")),
        after_activation_commit: Some(named("after", "lost acknowledgement")),
        activation_commit: Some(Box::new(move |connection: &rusqlite::Connection| -> StoreResult<()> {
            let transport = || Err(StoreError::Other("synthetic commit transport detail".into()));
            match armed_commit.lock().unwrap().as_deref() {
                Some("rolled-back") => transport(),
                Some("durable") => {
                    connection.execute_batch("COMMIT")?;
                    transport()
                }
                Some("incoherent") => {
                    connection.execute_batch("ROLLBACK")?;
                    connection.execute(
                        "UPDATE campaign_state SET value_json = '999' WHERE campaign_id = ?",
                        [campaign.as_str()],
                    )?;
                    transport()
                }
                _ => Ok(connection.execute_batch("COMMIT")?),
            }
        })),
        ..Faults::default()
    }
}

async fn run(
    store: &StoreHandle,
    step: &Json,
    campaign_id: &str,
    turn_id: &str,
) -> Result<Json, ActionError> {
    if step["op"] == "complete" {
        sylvia_app::authority::turns::complete_turn(store, campaign_id, turn_id).await?;
        return Ok(Json::Null);
    }
    let text = |key: &str| step[key].as_str().unwrap().to_owned();
    let command = ActivationCommand::new(
        campaign_id,
        text("candidate"),
        text("activation_id"),
        step["expected_revision"].as_i64().unwrap(),
        text("expected_lock"),
        text("migration_id"),
    )
    .unwrap();
    let _held = match step["holding"].as_str() {
        Some(session) => Some(store.agent_session_work(session).await?),
        None => None,
    };
    let name = text("migration");
    let result = activate_package(store, &command, move |state| async move { migrate(&name, state) }).await?;
    Ok(result_json(&result))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn activation_answers_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/activation");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("activation_runs.json")).unwrap())
            .unwrap();
    let (campaign_id, turn_id) =
        (record["campaign_id"].as_str().unwrap(), record["turn_id"].as_str().unwrap());
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 8);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("activation-{name}"));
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
        let armed: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
        let (path, seams) = (database.clone(), faults(&armed, campaign_id));
        let (store, thread) = StoreHandle::spawn(move || {
            let mut store = AuthorityStore::open_for_application_owner(&path, None)?;
            store.set_faults(seams);
            Ok(store)
        })
        .unwrap();
        for (index, item) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let step = &item["step"];
            *armed.lock().unwrap() = step["fault"].as_str().map(str::to_owned);
            let got = match run(&store, step, campaign_id, turn_id).await {
                Ok(value) => json!({"ok": value}),
                Err(error) => failure(error),
            };
            *armed.lock().unwrap() = None;
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
                failures.push(format!("{name} #{index} {}: {difference}", step["activation_id"]));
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
    assert!(failures.is_empty(), "{} activation steps differ:\n{}", failures.len(), failures.join("\n"));
}

fn compressed_databases(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            compressed_databases(&path, found);
        } else if path.to_string_lossy().ends_with(".sqlite3.gz") {
            found.push(path);
        }
    }
}

/// Every campaign these vectors saved after a rules update opens, and each of its updates reads
/// back, though none of their reports has a `corrections` entry.
#[test]
fn every_saved_rules_update_still_opens() {
    let mut databases = Vec::new();
    for name in ["activation", "rules_update", "audit_rules_update", "audit_sequels"] {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors").join(name);
        compressed_databases(&folder, &mut databases);
    }
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("saved-rules-updates");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut updated = 0;
    let mut failures = Vec::new();
    for (index, saved) in databases.iter().enumerate() {
        let database = folder.join(format!("{index}.sqlite3"));
        std::fs::write(&database, gunzip(saved)).unwrap();
        let connection = rusqlite::Connection::open(&database).unwrap();
        let updates: Vec<(String, String)> = connection
            .prepare("SELECT activation_id, result_json FROM package_activations")
            .and_then(|mut rows| rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?.collect())
            .unwrap_or_default();
        if !updates.is_empty() {
            updated += 1;
            let name = saved.display();
            if let Err(error) = verify_stored_authority(&connection) {
                failures.push(format!("{name}: {error}"));
            }
            for (activation_id, report) in updates {
                let report: Json = serde_json::from_str(&report).unwrap();
                assert!(report.get("corrections").is_none(), "{name}: {activation_id}");
                match activation_hit(&connection, &activation_id) {
                    Ok(Some(_)) => {}
                    other => failures.push(format!("{name}: {activation_id}: {other:?}")),
                }
            }
        }
        drop(connection);
        std::fs::remove_file(&database).unwrap();
    }
    assert!(updated >= 23, "only {updated} of {} databases hold a rules update", databases.len());
    assert!(failures.is_empty(), "{} saved updates no longer open:\n{}", failures.len(), failures.join("\n"));
}
