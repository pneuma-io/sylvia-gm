//! The campaign rules update against 0.4.1: each scenario's steps replayed through
//! `sylvia_app::authority::campaign_rules_update` (options, preview, adopt) and the TURN and rename
//! operations between them, each answer compared with `json_difference`, then each final database
//! row for row.

mod installed_base;

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, campaign_rules_update_options, preview_campaign_rules_update,
    RulesUpdateAdoption,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::DomainError;
use sylvia_store::store::Faults;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

mod shipped;
use shipped::SHIPPED_0_4_1;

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
        other => panic!("unknown op {other}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_updates_answer_as_pythons_owner() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/rules_update");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("rules_update_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled =
        Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1))));
    let scenarios = record["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 5);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("rules-update-{name}"));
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
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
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
}

/// `srd_runs.json` and `rift_runs.json`: a campaign on an older SRD Lite (the bundled drafts, with
/// the Rift's Setting for `rift`, the primary at the recorded version with one guide line added and
/// the Setting bound to it), built at test time (`installed_base`): every installed table's digest
/// checked against 0.4.1's, the setup rows written back, the steps replayed (its options install
/// and offer the shipped SRD Lite, rebinding the campaign's Setting for `rift`), then every final
/// table's digest checked against 0.4.1's.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_srd_lite_campaign_adopts_the_shipped_one_as_pythons_owner() {
    installed_update("srd").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_older_rift_campaign_adopts_the_shipped_rules_with_its_own_setting_as_pythons_owner() {
    installed_update("rift").await;
}

async fn installed_update(name: &str) {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/rules_update");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join(format!("{name}_runs.json"))).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled =
        Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1))));
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("rules-update-{name}"));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    installed_base::seed_copy(&database);
    let variant = &record["variant"];
    let mut drafts = if record["rift"] == true {
        let (ruleset, reference, setting) = bundled.rift_drafts().unwrap();
        vec![ruleset, reference, setting]
    } else {
        let (ruleset, reference) = bundled.srd_drafts().unwrap();
        vec![ruleset, reference]
    };
    for draft in &mut drafts {
        if let Some(Json::Array(dependencies)) = draft.record.get_mut("dependencies") {
            for item in dependencies.iter_mut().filter(|item| item["kind"] == "ruleset_snapshot") {
                item["version"] = variant["version"].clone();
            }
        }
    }
    let primary = drafts.iter_mut().find(|draft| draft.record["role"] == "primary").unwrap();
    primary.record.insert("version".into(), variant["version"].clone());
    let guide = variant["guide"].as_str().unwrap();
    let payload = primary.payloads.iter_mut().find(|(path, _)| path == guide).unwrap();
    payload.1.extend_from_slice(variant["clarification"].as_str().unwrap().as_bytes());
    let archive = sylvia_app::package_materialization::materialize_package_archive(&drafts).unwrap().archive;
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    installed_base::install(&store, archive, record["install_id"].as_str().unwrap()).await;
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let mismatched =
        installed_base::check_digests(&database, record["installed_table_digests"].as_object().unwrap());
    assert!(mismatched.is_empty(), "the Rust install differs from Python's:\n{}", mismatched.join("\n"));
    installed_base::write_rows(&database, record["setup_tables"].as_object().unwrap());
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut failures = Vec::new();
    for (index, item) in record["runs"].as_array().unwrap().iter().enumerate() {
        let got = match run(&store, &bundled, &item["step"]).await {
            Ok(value) => json!({"ok": value}),
            Err(error) => failure(error),
        };
        if let Some(difference) = json_difference(&got, &item["outcome"]) {
            failures.push(format!("{name} #{index} {}: {difference}", item["step"]["op"]));
        }
    }
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    failures
        .extend(installed_base::check_digests(&database, record["final_table_digests"].as_object().unwrap()));
    assert!(
        failures.is_empty(),
        "{name}: {} rules update steps or tables differ:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// A one-action ruleset whose action calls a tool of its own.
const BELL: &str = "format: 1
id: example.bell-rules
version: 1.0.0
label: Bell Rules
publisher: Example author
mechanic_families:
  ring:
    parameters: []
    pre_conditions: []
    effects:
    - call: swing
    narrative: {}
  swing:
    parameters: []
    pre_conditions: []
    effects:
    - set: {field: _swung, value: 'true'}
    narrative: {}
public_actions:
- name: ring_bell
  family: ring
  description: Ring the bell.
  configure: {}
  capability: example.bell-rules.ring
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics:
- name: swing
  family: swing
  description: Swing the clapper.
  configure: {}
definitions: {}
participant_artifacts: []
operating_guide: null
";

/// A rules update can only choose an installed package, and a package whose action still calls a
/// tool it no longer has is refused when it is installed.
#[test]
fn a_package_that_calls_a_tool_it_dropped_never_becomes_a_candidate() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("rules-update-dropped-tool");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let store = AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).unwrap();
    let install = |edit: &dyn Fn(&str) -> String, install_id: &str| {
        let mut draft = compile_ruleset_source(BELL.as_bytes()).expect("the bell ruleset compiles").draft;
        let (_, runtime) =
            draft.payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml").expect("a runtime");
        *runtime = edit(std::str::from_utf8(runtime).unwrap()).into_bytes();
        let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
        install_package_archive(&store, &archive, install_id)
    };
    let dropped = |text: &str| {
        let renamed = text.replacen("\n  swing:\n", "\n  sway:\n", 1);
        assert_ne!(renamed, text, "the runtime has the tool:\n{text}");
        renamed
    };
    let error = install(&dropped, "dropped").expect_err("the call has no tool");
    assert!(format!("{error:?}").contains("package_runtime_invalid"), "{error:?}");
    assert!(store.package_candidates().unwrap().is_empty());
    install(&str::to_owned, "whole").expect("the package as written installs");
    assert_eq!(store.package_candidates().unwrap().len(), 1);
}
