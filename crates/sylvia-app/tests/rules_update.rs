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
use sylvia_app::library_sources::LibrarySourceReader;
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_app::setting_materializer::materialize_setting_draft;
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::package_library::PackageCandidate;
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

/// A campaign on the shipped SRD Lite takes a next version in which a newer control `replaces` the
/// map's first control that only gives the player words. A next version that rewords that control or
/// drops it, with nothing in its place, is still refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_shipped_campaign_takes_a_newer_control_beside_the_one_it_replaces() {
    use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let (ruleset, reference) = bundled.srd_drafts().unwrap();
    // The next version, after `edit` changes the map's controls.
    let next = |version: &str, edit: &dyn Fn(&mut Vec<Json>)| {
        let mut drafts = [ruleset.clone(), reference.clone()];
        for draft in &mut drafts {
            if let Some(Json::Array(dependencies)) = draft.record.get_mut("dependencies") {
                for item in dependencies.iter_mut().filter(|item| item["kind"] == "ruleset_snapshot") {
                    item["version"] = version.into();
                }
            }
        }
        let primary = drafts.iter_mut().find(|draft| draft.record["role"] == "primary").unwrap();
        primary.record.insert("version".into(), version.into());
        let panels = primary.record.get_mut("ui_surfaces").and_then(Json::as_array_mut).unwrap();
        let map = panels.iter_mut().find(|panel| panel["renderer"] == "coordinate_map").unwrap();
        edit(map["actions"].as_array_mut().unwrap());
        materialize_package_archive(&drafts).expect("it archives").archive
    };
    let words = |controls: &[Json]| {
        controls.iter().position(|control| control.get("intent").is_none()).expect("one gives words")
    };
    let archives = [
        materialize_package_archive(&[ruleset.clone(), reference.clone()]).unwrap().archive,
        next("90.0.0", &|controls| {
            let older = words(controls);
            controls[older]["label"] = "Reworded".into();
        }),
        next("91.0.0", &|controls| {
            let older = words(controls);
            controls.remove(older);
        }),
        next("92.0.0", &|controls| {
            let older = words(controls);
            let acts = |control: &&Json| {
                control["bindings"].as_object().is_some_and(|bound| {
                    !bound.is_empty() && bound.values().all(|selection| selection == "actor")
                })
            };
            let mut newer = controls.iter().find(acts).expect("one is the character's alone").clone();
            newer["id"] = "stands-in".into();
            newer["granted_when"] = "true".into();
            newer["replaces"] = controls[older]["id"].clone();
            controls.insert(older + 1, newer);
        }),
    ];
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("rules-update-stands-in");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let mut candidates = Vec::new();
    for (index, archive) in archives.into_iter().enumerate() {
        let install = format!("srd-{index}");
        let installed = store.call(move |store| install_package_archive(store, &archive, &install)).await;
        candidates.push(installed.unwrap());
    }
    let lock = candidates[0].package_lock().clone();
    let mut create = CampaignCreate::new("The map", sylvia_domain::authority::WriterRole::Dm, lock, "turn-0");
    // An update checks the starting state that the Ruleset requires: the shipped adventure's.
    let plan = bundled.bundled_rift_campaign_plan().unwrap();
    let starts = plan.payload["initial_state"]["mechanics"].as_array().unwrap().iter().map(|part| {
        let name = |key: &str| part[key].as_str().unwrap();
        sylvia_domain::authority::StateValue::new(name("namespace"), name("key"), part["value"].clone())
    });
    create.initial_state = starts.map(Result::unwrap).collect();
    let campaign = create_campaign(&store, &create).await.unwrap();
    let id = campaign.campaign_id.as_str();
    sylvia_app::authority::turns::complete_turn(&store, id, "turn-0").await.unwrap();
    for refused in &candidates[1..3] {
        let preview = preview_campaign_rules_update(&store, id, refused.candidate_id()).await.unwrap();
        assert_eq!(preview["compatible"], false);
        assert_eq!(
            preview["conflicts"][0]["message"],
            "An existing panel is removed or its saved view/binding becomes incompatible."
        );
    }
    let taken = &candidates[3];
    let preview = preview_campaign_rules_update(&store, id, taken.candidate_id()).await.unwrap();
    assert_eq!(preview["conflicts"], json!([]));
    let adoption = RulesUpdateAdoption {
        campaign_id: id,
        candidate_id: taken.candidate_id(),
        activation_id: "take-the-newer-control",
        expected_revision: preview["expected_revision"].as_i64().unwrap(),
        expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
        confirmation: preview["confirmation"].as_str().unwrap(),
    };
    adopt_campaign_rules_update(&store, &adoption).await.unwrap();
    let campaign_id = campaign.campaign_id.clone();
    let locked = store.call(move |store| store.current_package_lock(&campaign_id)).await.unwrap();
    assert_eq!(locked.closure_sha256, taken.closure_sha256());
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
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
/// tool it has dropped is refused when it is installed.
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

/// The bell ruleset as the Builder makes one, or its next version with one word more.
fn install_bell(store: &AuthorityStore, revised: bool, install: &str) -> StoreResult<PackageCandidate> {
    let mut source = BELL.to_owned();
    if revised {
        source = source.replacen("version: 1.0.0", "version: 1.0.1", 1);
        source = source.replacen("description: Ring the bell.", "description: Ring the bell once.", 1);
    }
    let draft = compile_ruleset_source(source.as_bytes()).expect("the bell ruleset compiles").draft;
    let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
    install_package_archive(store, &archive, install)
}

/// A Setting on the bell ruleset as the Builder makes one, or its next version with one word changed.
fn install_tower(store: &AuthorityStore, folder: &Path, revised: bool) -> StoreResult<PackageCandidate> {
    let (version, word, install) =
        if revised { ("1.0.1", "bronze", "tower-2") } else { ("1.0.0", "iron", "tower-1") };
    let rules = install_bell(store, false, &format!("{install}-rules"))?;
    let files = folder.join(install).join("setting-draft").join("files");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("world.md"), format!("# The tower\n\nThe {word} bell hangs in the tower.\n"))
        .unwrap();
    let workspace = folder.join(install);
    let (id, title) = ("example.bell-tower", "The Bell Tower");
    let built = materialize_setting_draft(store, &workspace, rules.candidate_id(), id, version, title)?;
    install_package_archive(store, &built.archive, install)
}

/// The rules Sylvia ships are told from the Builder's, and from another version of the same Ruleset.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rules_that_came_with_sylvia_are_known_by_their_contents() {
    use sylvia_app::authority::campaign_rules_update::rules_came_with_sylvia;
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("rules-came-with");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let packages = |root: &Path| Arc::new(BundledPackages::new(BundledSources::from_repository_root(root)));
    let (now, earlier) =
        (packages(&shipped::repository()), packages(&shipped::repository().join(SHIPPED_0_4_1)));
    let archives = [now.bundled_srd_archive().unwrap(), earlier.bundled_srd_archive().unwrap()];
    let installed = store
        .call(move |store| {
            let ours = install_package_archive(store, &archives[0], "ours")?;
            let old = install_package_archive(store, &archives[1], "old")?;
            Ok([ours, old, install_bell(store, false, "bell")?])
        })
        .await
        .unwrap();
    for (candidate, expected) in installed.iter().zip([true, false, false]) {
        let known = rules_came_with_sylvia(&store, &now, candidate.candidate_id()).await.unwrap();
        assert_eq!(known, expected, "{}", candidate.install_id());
    }
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A campaign on the first version of what `install` makes takes the revised one: no conflicts, its
/// lock on the new packages. The bell then rings on them.
async fn updates_and_rings(
    name: &str,
    install: fn(&AuthorityStore, &Path, bool) -> StoreResult<PackageCandidate>,
) {
    use sylvia_app::authority::actions::{execute_action, ActionExecution};
    use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
    use sylvia_domain::authority::{ActionCommand, WriterRole};
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let mut candidates = Vec::new();
    for revised in [false, true] {
        let folder = folder.clone();
        candidates.push(store.call(move |store| install(store, &folder, revised)).await.unwrap());
    }
    let lock = candidates[0].package_lock().clone();
    let writer = WriterRole::Dm;
    let campaign =
        create_campaign(&store, &CampaignCreate::new("The bell", writer, lock, "turn-0")).await.unwrap();
    let id = campaign.campaign_id.as_str();
    sylvia_app::authority::turns::complete_turn(&store, id, "turn-0").await.unwrap();
    let candidate = candidates[1].candidate_id();
    let preview = preview_campaign_rules_update(&store, id, candidate).await.unwrap();
    assert_eq!(preview["conflicts"], json!([]));
    assert_eq!(preview["compatible"], true);
    let adoption = RulesUpdateAdoption {
        campaign_id: id,
        candidate_id: candidate,
        activation_id: "revise",
        expected_revision: preview["expected_revision"].as_i64().unwrap(),
        expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
        confirmation: preview["confirmation"].as_str().unwrap(),
    };
    adopt_campaign_rules_update(&store, &adoption).await.unwrap();
    let (campaign_id, closure) = (campaign.campaign_id.clone(), candidates[1].closure_sha256().to_owned());
    let locked = store.call(move |store| store.current_package_lock(&campaign_id)).await.unwrap();
    assert_eq!(locked.closure_sha256, closure);
    sylvia_app::authority::turns::open_turn(&store, id, "turn-1").await.unwrap();
    let revision = sylvia_app::authority::snapshots::snapshot(&store, id).await.unwrap().state.revision;
    let ring = ActionCommand {
        campaign_id: id.into(),
        action_id: "ring-1".into(),
        idempotency_key: "ring-1".into(),
        owner_id: "test-owner".into(),
        writer,
        expected_revision: revision,
        turn_id: "turn-1".into(),
        package_id: "example.bell-rules".into(),
        tool_name: "ring_bell".into(),
        parameters: sylvia_base::JsonMap::new(),
        initiating_session_id: None,
    };
    let rung = execute_action(&store, "test-owner", &ring).await.unwrap();
    let ActionExecution::Receipt(rung) = rung else { panic!("ringing asks nothing") };
    assert_eq!(rung.result["status"], "committed", "{:?}", rung.result);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A ruleset compiled from `ruleset-source.yaml` names that file with its version and hash, and both
/// are new in every revision.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revised_ruleset_source_updates_its_campaign() {
    let install = |store: &AuthorityStore, _: &Path, revised: bool| {
        install_bell(store, revised, if revised { "bell-2" } else { "bell-1" })
    };
    updates_and_rings("rules-update-revised-source", install).await;
}

/// The bell ruleset at `version`, its source with `changes` as `player_changes`.
fn bell_with_lines(version: &str, changes: Json) -> NormalizedPackageDraft {
    let mut source = BELL.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    if !changes.is_null() {
        source.push_str(&format!("player_changes: {changes}\n"));
    }
    compile_ruleset_source(source.as_bytes()).expect("the bell ruleset compiles").draft
}

/// `draft` with one more file, linked in its content declarations as every file is.
fn with_file(mut draft: NormalizedPackageDraft, path: &str, bytes: &[u8]) -> NormalizedPackageDraft {
    let declarations = "content/content-declarations.json";
    let (_, declared) = draft.payloads.iter_mut().find(|(name, _)| name == declarations).unwrap();
    let mut value: Json = serde_json::from_slice(declared).unwrap();
    let linked = value["inclusions"][0]["links"]["artifacts"].as_array_mut().unwrap();
    linked.push(path.into());
    linked.sort_by_key(|item| item.as_str().unwrap().to_owned());
    *declared = sylvia_domain::package_library::canonical_json_bytes(&value);
    draft.payloads.push((path.into(), bytes.to_vec()));
    draft
}

/// The lines an installed bell ruleset already has, read as the Builder reads a file of one.
fn installed_lines(store: &AuthorityStore, candidate_id: &str) -> StoreResult<Json> {
    let reader =
        LibrarySourceReader { owner: store, ruleset_id: "example.bell-rules".into(), setting_id: None };
    let paths = reader.files(candidate_id)?["paths"].clone();
    let path = paths.as_array().unwrap().iter().filter_map(Json::as_str);
    let path = path.into_iter().find(|path| path.ends_with("ui/player-changes.json")).expect("it is listed");
    let file = reader.read(candidate_id, path)?;
    Ok(serde_json::from_str(file["content"].as_str().unwrap()).unwrap())
}

/// The preview tells a player what the versions their campaign hasn't had change, newest first, in the
/// author's words. A version without lines previews as it did before there were any, whether it never
/// had the file, drops it or damages it, and any other dropped file still stops the update. The third
/// version is revised from the installed second one, and carries its lines forward.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_says_what_it_changes_for_the_player() {
    use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("rules-update-lines");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let louder = json!({"version": "1.1.0", "lines": ["The bell rings louder.", "<b>Bold</b> rings too."]});
    let twice = json!({"version": "1.2.0", "lines": ["You can ring the bell twice."]});
    let lines = "ui/player-changes.json";
    let drafts = [
        bell_with_lines("1.0.0", Json::Null),
        bell_with_lines("1.1.0", json!([louder])),
        bell_with_lines("1.2.0", json!([twice])),
        bell_with_lines("1.3.0", Json::Null),
        with_file(bell_with_lines("1.4.0", Json::Null), lines, b"The bell rings."),
        with_file(bell_with_lines("1.5.0", Json::Null), "ui/notes.json", b"[]"),
        bell_with_lines("1.6.0", json!([])),
    ];
    let mut candidates = Vec::new();
    for (index, mut draft) in drafts.into_iter().enumerate() {
        if index == 2 {
            let installed = candidates.last().map(|last: &PackageCandidate| last.candidate_id().to_owned());
            let had = store.call(move |store| installed_lines(store, &installed.unwrap())).await.unwrap();
            assert_eq!(had, json!([louder]));
            draft = bell_with_lines("1.2.0", json!([twice, had[0]]));
        }
        let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
        let install = format!("bell-{index}");
        let candidate =
            store.call(move |store| install_package_archive(store, &archive, &install)).await.unwrap();
        candidates.push(candidate);
    }
    let lock = candidates[0].package_lock().clone();
    let create = CampaignCreate::new("The bell", sylvia_domain::authority::WriterRole::Dm, lock, "turn-0");
    let campaign = create_campaign(&store, &create).await.unwrap();
    let id = campaign.campaign_id.as_str();
    sylvia_app::authority::turns::complete_turn(&store, id, "turn-0").await.unwrap();
    let preview = |index: usize| preview_campaign_rules_update(&store, id, candidates[index].candidate_id());
    let adopt = |index: usize| {
        let candidate = candidates[index].candidate_id();
        let shown = preview(index);
        let store = &store;
        async move {
            let shown = shown.await.unwrap();
            let adoption = RulesUpdateAdoption {
                campaign_id: id,
                candidate_id: candidate,
                activation_id: &format!("take-{index}"),
                expected_revision: shown["expected_revision"].as_i64().unwrap(),
                expected_lock_id: shown["expected_lock_id"].as_str().unwrap(),
                confirmation: shown["confirmation"].as_str().unwrap(),
            };
            adopt_campaign_rules_update(store, &adoption).await.unwrap();
        }
    };
    let silent = |shown: &sylvia_base::JsonMap| {
        assert_eq!(shown["conflicts"], json!([]));
        assert!(!shown.contains_key("player_changes"), "{shown:?}");
    };

    let one = preview(1).await.unwrap();
    assert_eq!(one["conflicts"], json!([]));
    assert_eq!(one["player_changes"], json!([louder]));
    assert_eq!(preview(2).await.unwrap()["player_changes"], json!([twice, louder]), "a skipped version");
    for index in [3, 4, 6] {
        silent(&preview(index).await.unwrap());
    }

    adopt(1).await;
    assert_eq!(preview(2).await.unwrap()["player_changes"], json!([twice]), "it has had 1.1.0");
    silent(&preview(3).await.unwrap());

    adopt(5).await;
    let dropped = preview(3).await.unwrap();
    assert_eq!(dropped["conflicts"][0]["message"], "Existing content is removed.");
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A source's lines are refused where they break a limit, at the place in the source.
#[test]
fn a_source_with_wrong_lines_names_the_line() {
    let refused = |changes: Json| {
        let source = format!("{BELL}player_changes: {changes}\n");
        let error = compile_ruleset_source(source.as_bytes()).expect_err("the lines are wrong");
        error.diagnostics()[0].path.clone().unwrap()
    };
    let long = "x".repeat(201);
    assert_eq!(
        refused(json!([{"version": "1.0.0", "lines": ["Fine.", long]}])),
        "$.player_changes[0].lines[1]"
    );
    let late = json!([{"version": "0.9.0", "lines": ["Old."]}, {"version": "1.0.0", "lines": ["New."]}]);
    assert_eq!(refused(late), "$.player_changes[1].version");
}

/// A Setting names its own files the same way.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revised_setting_updates_its_campaign() {
    updates_and_rings("rules-update-revised-setting", install_tower).await;
}

/// The starting state the bell ruleset declares, with a made-up example of it.
const BELL_STATE: &str = "state_schemas:
- key: tower
  example: {bell: iron}
  references: []
  schema:
    type: object
    properties:
      bell: {type: string}
    additionalProperties: false
";

/// The bell ruleset declaring `BELL_STATE`; the next version makes `change` to it.
fn install_bell_state(
    store: &AuthorityStore,
    revised: bool,
    change: [&str; 2],
) -> StoreResult<PackageCandidate> {
    let (mut source, mut install) = (format!("{BELL}{BELL_STATE}"), "bell-state-1");
    if revised {
        let version = source.replacen("version: 1.0.0", "version: 1.0.1", 1);
        source = version.replacen(change[0], change[1], 1);
        assert_ne!(source, version, "the declaration has {}", change[0]);
        install = "bell-state-2";
    }
    let draft = compile_ruleset_source(source.as_bytes()).expect("the bell ruleset compiles").draft;
    let archive = materialize_package_archive(&[draft]).expect("it archives").archive;
    install_package_archive(store, &archive, install)
}

const EXAMPLE_CHANGE: [&str; 2] = ["example: {bell: iron}", "example: {bell: bronze}"];

/// The example of a starting state is for the checks alone, so no saved campaign stops at one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_that_changes_only_a_starting_states_example_goes_through() {
    let install =
        |store: &AuthorityStore, _: &Path, revised: bool| install_bell_state(store, revised, EXAMPLE_CHANGE);
    updates_and_rings("rules-update-state-example", install).await;
}

/// Anything else in the same declaration is what the saved campaign was made to.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_that_changes_anything_else_in_a_starting_state_stops() {
    use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
    use sylvia_domain::authority::WriterRole;
    for (index, change) in [
        ["bell: {type: string}", "bell: {type: string, minLength: 1}"],
        ["- key: tower\n", "- key: tower\n  required: true\n"],
        ["- key: tower\n", "- key: belfry\n"],
    ]
    .into_iter()
    .enumerate()
    {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("sylvia-app")
            .join(format!("rules-update-state-contract-{index}"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        let mut candidates = Vec::new();
        for revised in [false, true] {
            candidates
                .push(store.call(move |store| install_bell_state(store, revised, change)).await.unwrap());
        }
        let lock = candidates[0].package_lock().clone();
        let create = CampaignCreate::new("The bell", WriterRole::Dm, lock, "turn-0");
        let campaign = create_campaign(&store, &create).await.unwrap();
        let id = campaign.campaign_id.as_str();
        sylvia_app::authority::turns::complete_turn(&store, id, "turn-0").await.unwrap();
        let preview = preview_campaign_rules_update(&store, id, candidates[1].candidate_id()).await.unwrap();
        assert_eq!(preview["compatible"], false, "{change:?}");
        assert!(
            preview["conflicts"].to_string().contains("example.bell-rules.state_schemas.tower"),
            "{change:?}: {}",
            preview["conflicts"]
        );
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }
}
