//! Rules-update situations against 0.4.1 (`tests/vectors/audit_rules_update/
//! audit_rules_update_runs.json`), replayed as `rules_update.rs` replays that file (the same
//! steps, plus `append`, one evidence message), each answer compared, then each final database
//! row for row: only an initial literal false retires a contract, a saved pending queue makes
//! the update incompatible without being rewritten, and string choices or guidance in a tool's
//! input are reviewed changes while other input changes conflict. The eight `published-*`
//! scenarios (a `panels` step reads the campaign's panels) take a starter Cleric's save on each
//! published Lite closure, Alpha4 to 0.3.28, through the review, adoption and its replay, the
//! refused reverse review and the projected panels.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::actions::{execute_action, resolve_mechanics_choice, ActionExecution};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, campaign_rules_update_options, preview_campaign_rules_update,
    RulesUpdateAdoption,
};
use sylvia_app::authority::content_reads::campaign_knowledge_catalog;
use sylvia_app::authority::knowledge::{read_campaign_reference, search_campaign_knowledge, KnowledgeSearch};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::authority::{
    ActionCommand, MechanicsChoiceRequest, ResolveMechanicsChoiceCommand, WriterRole,
};
use sylvia_domain::session::SessionMessageKind;
use sylvia_domain::DomainError;
use sylvia_store::store::Faults;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult, StoreThread};

mod intended;
mod shipped;
use shipped::SHIPPED_0_4_1;

/// The panels answer resolved effect instances under `effects`. The recorded answers name that
/// list `shot_effects` and every one is empty, so only the key's name differs.
fn with_effects(outcome: &Json) -> Json {
    let mut outcome = outcome.clone();
    if let Some(answer) = outcome.get_mut("ok").and_then(Json::as_object_mut) {
        if let Some(recorded) = answer.remove("shot_effects") {
            assert_eq!(recorded, json!([]), "a recorded panel answer played shots");
            answer.insert("effects".into(), recorded);
        }
    }
    outcome
}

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
        // armed fault raises one, and the generator's raises `RuntimeError`.
        ActionError::Store(StoreError::Other(message)) => ("RuntimeError".to_owned(), None, message),
        ActionError::Store(other) => ("RustStoreError".to_owned(), None, other.to_string()),
    };
    let authority = !matches!(
        class.as_str(),
        "ValueError" | "TypeError" | "KeyError" | "AttributeError" | "RuntimeError"
    );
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

async fn run(store: &StoreHandle, bundled: &Arc<BundledPackages>, step: &Json) -> Result<Json, ActionError> {
    let text = |key: &str| step[key].as_str().unwrap_or_else(|| panic!("{key} in {step}")).to_owned();
    // `with owner._campaign_work(campaign_id)`, around the step.
    let _work = match step["holding_work"].as_str() {
        Some(campaign) => {
            let campaign = campaign.to_owned();
            let lifecycle = campaign.clone();
            Some(
                store
                    .lanes()
                    .work
                    .begin(&campaign, || async move {
                        store.call(move |store| store.campaign_lifecycle(&lifecycle)).await
                    })
                    .await?,
            )
        }
        None => None,
    };
    match step["op"].as_str().unwrap() {
        "options" => {
            Ok(Json::Object(campaign_rules_update_options(store, bundled, &text("campaign")).await?))
        }
        "preview" => Ok(Json::Object(
            preview_campaign_rules_update(store, &text("campaign"), &text("candidate")).await?,
        )),
        "panels" => Ok(Json::Object(
            sylvia_app::authority::campaign_panels::campaign_panels(store, &text("campaign"), None).await?,
        )),
        "open_turn" => {
            sylvia_app::authority::turns::open_turn(store, &text("campaign"), &text("turn")).await?;
            Ok(Json::Null)
        }
        "complete_turn" => {
            sylvia_app::authority::turns::complete_turn(store, &text("campaign"), &text("turn")).await?;
            Ok(Json::Null)
        }
        "rename" => {
            let result = sylvia_app::authority::lifecycle::rename_campaign(
                store,
                &text("operation_id"),
                &text("campaign"),
                &text("display_name"),
                step["expected_revision"].as_i64().unwrap(),
            )
            .await?;
            Ok(json!({
                "campaign_id": result.campaign_id,
                "lifecycle": result.lifecycle.as_str(),
                "writer": result.writer.as_str(),
                "resulting_revision": result.resulting_revision,
                "session_id": result.session_id,
            }))
        }
        "adopt" => {
            let (campaign, candidate, activation, lock, confirmation) = (
                text("campaign_id"),
                text("candidate_id"),
                text("activation_id"),
                text("expected_lock_id"),
                text("confirmation"),
            );
            let result = adopt_campaign_rules_update(
                store,
                &RulesUpdateAdoption {
                    campaign_id: &campaign,
                    candidate_id: &candidate,
                    activation_id: &activation,
                    expected_revision: step["expected_revision"].as_i64().unwrap(),
                    expected_lock_id: &lock,
                    confirmation: &confirmation,
                },
            )
            .await?;
            Ok(json!({
                "campaign_id": result.campaign_id,
                "activation_id": result.activation_id,
                "status": result.status.as_str(),
                "old_lock_id": result.old_lock_id,
                "new_lock_id": result.new_lock_id,
                "resulting_revision": result.resulting_revision,
                "payload_sha256": result.payload_sha256,
                "replayed": result.replayed,
                "resolution": result.resolution,
            }))
        }
        "append" => {
            let content = step["content"].as_object().unwrap();
            store
                .append_agent_message(
                    &text("session"),
                    &text("message_id"),
                    SessionMessageKind::Evidence,
                    content,
                )
                .await?;
            Ok(Json::Null)
        }
        other => panic!("unknown op {other}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hotfix_rules_updates_answer_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_rules_update");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("audit_rules_update_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled =
        Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1))));
    let scenarios = record["scenarios"].as_array().unwrap();
    // Six hotfix scenarios, then the eight published Lite closures.
    assert_eq!(scenarios.len(), 14);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("sylvia-app")
            .join(format!("audit-rules-update-{name}"));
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
        let armed: Arc<Mutex<bool>> = Arc::new(Mutex::new(false));
        let fault = Arc::clone(&armed);
        let path = database.clone();
        let (store, thread) = StoreHandle::spawn(move || {
            let mut store = AuthorityStore::open_for_application_owner(&path, None)?;
            store.set_faults(Faults {
                before_activation_commit: Some(Box::new(move || -> StoreResult<()> {
                    if *fault.lock().unwrap() {
                        return Err(StoreError::Other("precommit failed".into()));
                    }
                    Ok(())
                })),
                ..Faults::default()
            });
            Ok(store)
        })
        .unwrap();
        for (index, item) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let step = &item["step"];
            *armed.lock().unwrap() = step["fault"] == "before";
            let got = match run(&store, &bundled, step).await {
                Ok(value) => json!({"ok": value}),
                Err(error) => failure(error),
            };
            *armed.lock().unwrap() = false;
            let case = format!("{name} #{index}");
            let expected =
                with_effects(&intended::expected("audit_rules_update", &case, &got, &item["outcome"]));
            if let Some(difference) = json_difference(&got, &expected) {
                failures
                    .push(format!("{name} #{index} {} {}: {difference}", step["op"], step["activation_id"]));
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
    assert!(failures.is_empty(), "{} rules update steps differ:\n{}", failures.len(), failures.join("\n"));
    intended::assert_all_met("audit_rules_update", 0);
}

// The action and choice helpers are `choice_resolution.rs`'s.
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

/// Drop `__class__` at every depth: `generate_rules_update_runs.plain` records dataclasses without it.
fn without_class(value: &mut Json) {
    match value {
        Json::Object(map) => {
            map.shift_remove("__class__");
            map.values_mut().for_each(without_class);
        }
        Json::Array(items) => items.iter_mut().for_each(without_class),
        _ => {}
    }
}

fn text(value: &Json, key: &str) -> String {
    text_of(value, key)
}

fn text_of(value: &Json, key: &str) -> String {
    value[key].as_str().unwrap_or_else(|| panic!("{key} in {value}")).to_owned()
}

fn open_plain(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap()
}

/// Portable rules updates against 0.4.1 (`audit_rules_update/audit_rules_update_portable_runs.json`):
/// `level-up`, an SRD Lite level-up earned after an adopted update and kept when the original
/// rules are adopted back; `portable`, a compatible update's Plan consumers read before, from a
/// backup and after a recovery (Rust's own export, backup and recovery), and the adoption
/// replaying. Each answer must be 0.4.1's, and each resulting database 0.4.1's, row for row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_updates_survive_play_backup_export_and_recovery() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_rules_update");
    let record: Json = serde_json::from_str(
        &std::fs::read_to_string(vectors.join("audit_rules_update_portable_runs.json")).unwrap(),
    )
    .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled =
        Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1))));
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 2);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let owner_id = scenario["owner_id"].as_str().unwrap().to_owned();
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("sylvia-app")
            .join(format!("audit-rules-portable-{name}"));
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
        let (archive, backup, recovered) = (
            folder.join("export.sylvia-gm-campaign"),
            folder.join("backup.sqlite3"),
            folder.join("recovered.sqlite3"),
        );
        let (mut store, mut thread) = open_plain(&database);
        let mut current = database.clone();
        for (index, item) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let step = &item["step"];
            let got = match step["op"].as_str().unwrap() {
                "act" => match execute_action(&store, &owner_id, &action(&step["command"])).await {
                    Ok(execution) => receipt(execution),
                    Err(error) => failure(error),
                },
                "resolve" => {
                    match resolve_mechanics_choice(&store, &owner_id, &resolution(&step["command"])).await {
                        Ok(execution) => receipt(execution),
                        Err(error) => failure(error),
                    }
                }
                "reference" => match read_campaign_reference(
                    &store,
                    &text_of(step, "campaign"),
                    &step["source"],
                    &step["path"],
                    None,
                )
                .await
                {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => failure(error),
                },
                "search" => {
                    let request = KnowledgeSearch {
                        query: step["query"].clone(),
                        sources: Some(step["sources"].clone()),
                        limit: json!(5),
                        offset: json!(0),
                    };
                    match search_campaign_knowledge(&store, &text_of(step, "campaign"), &request).await {
                        Ok(value) => json!({"ok": value}),
                        Err(error) => failure(error),
                    }
                }
                "catalog" => match campaign_knowledge_catalog(&store, &text_of(step, "session")).await {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => json!({"error": "StoreError", "message": error.to_string()}),
                },
                "export" => {
                    export_campaign(
                        &store,
                        &text_of(step, "operation"),
                        &text_of(step, "campaign"),
                        &archive,
                        false,
                    )
                    .await
                    .unwrap();
                    json!({"ok": null})
                }
                "backup" => {
                    let target = backup.clone();
                    store.call(move |store| store.backup_database(&target)).await.unwrap();
                    json!({"ok": null})
                }
                op @ ("open_backup" | "recover") => {
                    drop(store);
                    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
                    current = if op == "recover" { recovered.clone() } else { backup.clone() };
                    (store, thread) = open_plain(&current);
                    if op == "recover" {
                        recover_campaign(&store, &text_of(step, "recovery"), &archive).await.unwrap();
                    }
                    json!({"ok": null})
                }
                _ => match run(&store, &bundled, step).await {
                    Ok(value) => json!({"ok": value}),
                    Err(error) => failure(error),
                },
            };
            // `generate_rules_update_runs.plain` records dataclasses without `__class__`.
            let mut got = got;
            without_class(&mut got);
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
                failures.push(format!("{name} #{index} {}: {difference}", step["op"]));
            }
        }
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let mut compared = vec![(current.clone(), "final.sqlite3.gz")];
        if name == "portable" {
            compared.push((backup.clone(), "backup.sqlite3.gz"));
        }
        for (rust, python) in compared {
            let reference = folder.join(format!("python-{python}.sqlite3"));
            std::fs::write(&reference, gunzip(&vectors.join(name).join(python))).unwrap();
            let (rust_rows, python_rows) = (table_rows(&rust), table_rows(&reference));
            if rust_rows.keys().ne(python_rows.keys()) {
                failures.push(format!("{name} {python}: the tables differ from Python's"));
            }
            for (table, rows) in &python_rows {
                if rust_rows.get(table) != Some(rows) {
                    failures.push(format!("{name} {python}: the {table} rows differ from Python's"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} differ:{}",
        failures.len(),
        failures.iter().map(|f| format!(" [{f}]")).collect::<String>()
    );
}
