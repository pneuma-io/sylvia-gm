//! The campaign commands' tests, against Python's recorded answers.

use super::common::*;
use super::library::*;
use super::ready::*;
use crate::commands::params::*;
use std::io::Read;
use sylvia_base::{Json, JsonMap};

fn workspace(path: &str) -> std::path::PathBuf {
    crate::util::source_root().join(path)
}

/// `test_dm_start_rejects_missing_or_empty_builder_plan` and the rest of
/// `_campaign_plan_text`'s refusals. Finalize reads the Plan before it writes anything, so a
/// refusal leaves the Builder the writer.
#[test]
fn the_campaign_plan_file_is_refused_as_python_refuses_it() {
    let root = std::env::temp_dir().join(format!("sylvia-campaign-plan-text-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("campaigns").join("campaign");
    std::fs::create_dir_all(&folder).unwrap();
    let plan = folder.join("campaign-plan.md");
    let answer = || match campaign_plan_text(&root, "campaign") {
        Ok(text) => Ok(text),
        Err(error) => {
            assert_eq!(error.code, "command_rejected");
            Err(error.message)
        }
    };
    assert_eq!(answer(), Err("Campaign plan file is missing".to_owned()));
    std::fs::create_dir(&plan).unwrap();
    assert_eq!(answer(), Err("Campaign plan file is missing".to_owned()), "a folder");
    std::fs::remove_dir(&plan).unwrap();
    for (bytes, message) in [
        (b"".to_vec(), "Campaign plan file is empty or unusable"),
        (b" \n\t\x0c\r\n".to_vec(), "Campaign plan file is empty or unusable"),
        (b"\xff plan".to_vec(), "Campaign plan file is not valid UTF-8"),
        (vec![b'x'; MAX_CAMPAIGN_PLAN_BYTES + 1], "Campaign plan file exceeds the usability limit"),
    ] {
        std::fs::write(&plan, &bytes).unwrap();
        assert_eq!(answer(), Err(message.to_owned()), "{message}");
    }
    std::fs::write(&plan, vec![b'x'; MAX_CAMPAIGN_PLAN_BYTES]).unwrap();
    assert_eq!(answer().map(|text| text.len()), Ok(MAX_CAMPAIGN_PLAN_BYTES), "at the limit");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn an_activation_result_is_written_as_python_writes_the_dataclass() {
    use sylvia_domain::package_library::{ActivationResult, ActivationStatus};
    let result = ActivationResult {
        campaign_id: "campaign-1".into(),
        activation_id: "activation-1".into(),
        status: ActivationStatus::Committed,
        old_lock_id: "lock-old".into(),
        new_lock_id: "lock-new".into(),
        resulting_revision: 5,
        payload_sha256: "ab".repeat(32),
        replayed: false,
        resolution: "confirmed_commit".into(),
    };
    let value = activation_value(&result);
    let keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
    assert_eq!(
        keys,
        [
            "campaign_id",
            "activation_id",
            "status",
            "old_lock_id",
            "new_lock_id",
            "resulting_revision",
            "payload_sha256",
            "replayed",
            "resolution"
        ]
    );
    assert_eq!(value["status"], "committed");
    assert_eq!(value["resulting_revision"], 5);
    assert_eq!(value["replayed"], false);
}

fn read_json(path: &str) -> Json {
    serde_json::from_str(&std::fs::read_to_string(workspace(path)).unwrap()).unwrap()
}

/// Without `model_guidance`, whose key order lane 3's vector writes as the persisted payload.
fn without_guidance(value: &Json) -> String {
    let mut value = value.clone();
    for session in value["sessions"].as_array_mut().unwrap() {
        session.as_object_mut().unwrap().insert("model_guidance".into(), Json::Null);
    }
    value.to_string()
}

#[test]
fn campaign_rail_entries_keep_pythons_field_order() {
    // Lane 3's Python-made seed and the entries Python's owner projects from it.
    let expected = read_json("crates/sylvia-store/tests/vectors/campaigns/campaign_index.json");
    let folder = std::env::temp_dir().join(format!("sylvia-owner-campaign-index-{}", std::process::id()));
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(workspace("crates/sylvia-store/tests/vectors/campaigns/seed.sqlite3.gz"))
            .unwrap(),
    )
    .read_to_end(&mut bytes)
    .unwrap();
    std::fs::write(&database, bytes).unwrap();
    let mut store = sylvia_store::AuthorityStore::open_for_application_owner(&database, None).unwrap();
    let entries = store.campaign_index_entries().unwrap();
    store.close();
    let want = expected["campaign_index_entries"].as_array().unwrap();
    assert_eq!(entries.len(), want.len());
    let mut guided = 0;
    for (entry, want) in entries.iter().zip(want) {
        let got = campaign_entry_value(entry);
        assert_eq!(without_guidance(&got), without_guidance(want), "entry {}", want["campaign_id"]);
        for (session, wanted) in
            got["sessions"].as_array().unwrap().iter().zip(want["sessions"].as_array().unwrap())
        {
            // Same values; the order is checked against the owner's own reply below.
            assert_eq!(session["model_guidance"], wanted["model_guidance"]);
            guided += usize::from(!session["model_guidance"].is_null());
        }
    }
    assert_eq!(guided, 1, "the seed has one guided session");
    let _ = std::fs::remove_dir_all(folder);
}

#[test]
fn model_guidance_keeps_the_dataclass_order_of_the_owners_reply() {
    // The Python owner's `campaign_index` reply recorded in `ruleless-turn`.
    let recording = read_json("crates/sylvia-compare/recordings/windows/ruleless-turn.recording.json");
    let reply = recording["steps"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|step| step["method"] == "campaign_index")
        .unwrap()["reply"]["result"]
        .clone();
    let recorded = &reply[0]["sessions"][0]["model_guidance"];
    let decision = sylvia_domain::model_capability::model_guidance_from_payload(recorded).unwrap();
    assert_eq!(model_guidance_value(&decision).to_string(), recorded.to_string());
}

/// The parameters Python's handler reads for one of lane 3's lifecycle runs.
fn lifecycle_params(run: &Json) -> JsonMap {
    let mut params = JsonMap::new();
    for key in [
        "operation_id",
        "campaign_id",
        "expected_revision",
        "display_name",
        "designated_session_id",
        "session_id",
    ] {
        if let Some(value) = run.get(key) {
            params.insert(key.into(), value.clone());
        }
    }
    params
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn lifecycle_commands_answer_as_pythons_runs() {
    // Lane 3's Python run of the five lifecycle operations (`generate_lifecycle_runs.py`),
    // through the owner's dispatch: each reply in Python's dataclass order, or Python's
    // refusal. The handler refuses an empty identity and a negative revision itself, as
    // Python's `_required_text` and `_required_nonnegative_int` do. Runs that need a commit
    // fault or held campaign work are proven by `sylvia-app/tests/lifecycle.rs` instead.
    let record = read_json("crates/sylvia-app/tests/vectors/lifecycle/lifecycle_runs.json");
    let folder = std::env::temp_dir().join(format!("sylvia-owner-lifecycle-{}", std::process::id()));
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(workspace("crates/sylvia-app/tests/vectors/lifecycle/seed.sqlite3.gz")).unwrap(),
    )
    .read_to_end(&mut bytes)
    .unwrap();
    std::fs::write(&database, bytes).unwrap();
    let path = database.clone();
    let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
        sylvia_store::AuthorityStore::open_for_application_owner(&path, None)
    })
    .unwrap();
    let context = crate::dispatch_types::DispatchContext {
        owner_id: "lifecycle-test".into(),
        storage_root: folder.clone(),
        handshake_verified: true,
        gm_system_prompt: None,
        leases: crate::leases::Leases::with_defaults(store.clone()),
        store,
        providers: None,
        campaign_loop: None,
        bundled: std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
            sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::source_root()),
        )),
        record_provider_warning: std::sync::Arc::new(|_: &str| {}),
    };
    let mut answered = 0;
    for run in record["runs"].as_array().unwrap() {
        if run.get("fault").is_some() || run.get("busy").is_some() {
            continue;
        }
        let method = run["op"].as_str().unwrap();
        let label = format!("{method} {}", run["operation_id"]);
        let reply = crate::dispatch::dispatch(
            &context,
            crate::method::Method::parse(method).expect("a known method"),
            &lifecycle_params(run),
        )
        .await;
        let want = &run["outcome"];
        let protocol = if run["operation_id"] == "" {
            Some("operation_id must be a nonempty string")
        } else if run["expected_revision"].as_i64().is_some_and(|revision| revision < 0) {
            Some("expected_revision must be a nonnegative integer")
        } else {
            None
        };
        match (reply, protocol) {
            (Err(crate::dispatch_types::Failure::Rejected(error)), Some(message)) => {
                assert_eq!(
                    (error.error_type, error.message.as_str()),
                    (Some("OwnerProtocolError"), message),
                    "{label}"
                );
            }
            (Ok(value), None) => assert_eq!(value.to_string(), want["ok"].to_string(), "{label}"),
            (Err(crate::dispatch_types::Failure::Rejected(error)), None) => {
                assert_eq!(error.error_type, want["error"].as_str(), "{label}: type {error:?}");
                assert_eq!(error.code, want["code"].as_str().unwrap(), "{label}: code");
                assert_eq!(error.message, want["message"].as_str().unwrap(), "{label}: message");
            }
            (other, _) => panic!("{label}: Rust {other:?}, Python {want}"),
        }
        answered += 1;
    }
    assert_eq!(answered, 43);
    // Python's `_optional_text`: present means a nonempty string.
    for (method, key, value) in [
        ("archive_campaign", "designated_session_id", Json::from("")),
        ("trash_campaign", "designated_session_id", Json::from(5)),
        ("restore_archived_campaign", "session_id", Json::from(false)),
    ] {
        let mut params = JsonMap::new();
        params.insert("operation_id".into(), "life-x".into());
        params.insert("campaign_id".into(), "campaign-story".into());
        params.insert("expected_revision".into(), 0.into());
        params.insert(key.into(), value);
        let Err(crate::dispatch_types::Failure::Rejected(error)) = crate::dispatch::dispatch(
            &context,
            crate::method::Method::parse(method).expect("a known method"),
            &params,
        )
        .await
        else {
            panic!("{method} must refuse {key}")
        };
        assert_eq!(error.message, format!("{key} must be a nonempty string"));
    }
    drop(context);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(folder);
}

/// Every entry under `campaigns/`, relative, with each file's SHA-256: the generator's `tree`.
fn workspace_tree(root: &std::path::Path) -> Json {
    fn walk(root: &std::path::Path, folder: &std::path::Path, entries: &mut Vec<(String, Json)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let relative = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                entries.push((relative.clone(), serde_json::json!([relative, "dir", null])));
                walk(root, &path, entries);
            } else {
                let digest = sylvia_base::hash::sha256_hex(std::fs::read(&path).unwrap());
                entries.push((relative.clone(), serde_json::json!([relative, "file", digest])));
            }
        }
    }
    let mut entries = Vec::new();
    if root.join("campaigns").exists() {
        walk(root, &root.join("campaigns"), &mut entries);
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    Json::Array(entries.into_iter().map(|(_, entry)| entry).collect())
}

/// Every table's rows, sorted, for comparing a database with Python's exactly.
fn table_rows(path: &std::path::Path) -> std::collections::BTreeMap<String, Vec<String>> {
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

fn gunzip_to(relative: &str, target: &std::path::Path) {
    let mut bytes = Vec::new();
    flate2::read::GzDecoder::new(std::fs::File::open(workspace(relative)).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    std::fs::write(target, bytes).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn purges_answer_and_leave_the_workspace_as_pythons_handler_does() {
    // Lane 3's Python run of `handle_purge_campaign` (`generate_purge_runs.py`): the owner's
    // purge with the Builder sources' quarantine, restore and finalize, and `trash_campaign`,
    // through the owner's dispatch. Each reply, the campaign workspace after each step, and
    // the database afterwards must be Python's.
    let record = read_json("crates/sylvia-app/tests/vectors/purge/purge_runs.json");
    let folder = std::env::temp_dir().join(format!("sylvia-owner-purge-{}", std::process::id()));
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    gunzip_to("crates/sylvia-app/tests/vectors/purge/seed.sqlite3.gz", &database);
    let armed: std::sync::Arc<std::sync::Mutex<Option<String>>> = Default::default();
    let seam = |name: &'static str| {
        let armed = std::sync::Arc::clone(&armed);
        Box::new(move || -> sylvia_store::StoreResult<()> {
            if armed.lock().unwrap().as_deref() == Some(name) {
                return Err(sylvia_store::StoreError::Other(format!("{name} lifecycle commit fault")));
            }
            Ok(())
        }) as Box<dyn Fn() -> sylvia_store::StoreResult<()> + Send>
    };
    let faults = sylvia_store::store::Faults {
        before_lifecycle_commit: Some(seam("before")),
        after_lifecycle_commit: Some(seam("after")),
        ..sylvia_store::store::Faults::default()
    };
    let path = database.clone();
    let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
        let mut store = sylvia_store::AuthorityStore::open_for_application_owner(&path, None)?;
        store.set_faults(faults);
        Ok(store)
    })
    .unwrap();
    let context = crate::dispatch_types::DispatchContext {
        owner_id: "purge-test".into(),
        storage_root: folder.clone(),
        handshake_verified: true,
        gm_system_prompt: None,
        leases: crate::leases::Leases::with_defaults(store.clone()),
        store,
        providers: None,
        campaign_loop: None,
        bundled: std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
            sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::source_root()),
        )),
        record_provider_warning: std::sync::Arc::new(|_: &str| {}),
    };
    for (index, run) in record["runs"].as_array().unwrap().iter().enumerate() {
        let method = run["op"].as_str().unwrap();
        let label = format!("#{index} {method}");
        let want = &run["outcome"];
        if method == "write" {
            let path = folder.join(run["path"].as_str().unwrap());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, run["text"].as_str().unwrap().as_bytes()).unwrap();
        } else {
            *armed.lock().unwrap() = run["fault"].as_str().map(str::to_owned);
            let params = run["params"].as_object().unwrap().clone();
            // `"work": true`: the campaign's work is held (a Builder turn running) for the step.
            let work = if run["work"] == true {
                let campaign_id = params["campaign_id"].as_str().unwrap().to_owned();
                let store = context.store.clone();
                let lifecycle =
                    || async move { store.call(move |store| store.campaign_lifecycle(&campaign_id)).await };
                Some(
                    context
                        .store
                        .lanes()
                        .work
                        .begin(params["campaign_id"].as_str().unwrap(), lifecycle)
                        .await
                        .unwrap(),
                )
            } else {
                None
            };
            let reply = crate::dispatch::dispatch(
                &context,
                crate::method::Method::parse(method).expect("a known method"),
                &params,
            )
            .await;
            drop(work);
            *armed.lock().unwrap() = None;
            match reply {
                // Export and recovery are recorded by the campaign they answer for.
                Ok(value) if matches!(method, "export_campaign" | "recover_campaign") => {
                    assert_eq!(
                        serde_json::json!({"campaign_id": value["campaign_id"]}),
                        want["ok"],
                        "{label}"
                    )
                }
                Ok(value) => assert_eq!(value.to_string(), want["ok"].to_string(), "{label}"),
                // The generator's own fault class, from a commit seam: the owner's internal error.
                Err(crate::dispatch_types::Failure::Internal { .. }) => {
                    assert_eq!(want["error"], "Fault", "{label}")
                }
                Err(crate::dispatch_types::Failure::Rejected(error)) => {
                    assert_eq!(error.error_type, want["error"].as_str(), "{label}: type {error:?}");
                    assert_eq!(
                        error.code,
                        want["code"].as_str().unwrap_or("command_rejected"),
                        "{label}: code"
                    );
                    assert_eq!(error.message, want["message"].as_str().unwrap(), "{label}: message");
                }
                Err(other) => panic!("{label}: Rust {other:?}, Python {want}"),
            }
        }
        assert_eq!(workspace_tree(&folder), run["tree"], "{label}: the campaign workspace");
    }
    drop(context);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let python = folder.join("python.sqlite3");
    gunzip_to("crates/sylvia-app/tests/vectors/purge/purge_runs.sqlite3.gz", &python);
    assert_eq!(table_rows(&database), table_rows(&python), "the database differs from Python's");
    let _ = std::fs::remove_dir_all(folder);
}

/// The generator's `tree`: `exports/` and everything under it, with each file's SHA-256.
fn exports_tree(root: &std::path::Path) -> Json {
    let exports = root.join("exports");
    if !exports.exists() {
        return Json::Array(Vec::new());
    }
    let mut entries: Vec<(String, Json)> = Vec::new();
    for entry in std::fs::read_dir(&exports).unwrap() {
        let path = entry.unwrap().path();
        let relative = format!("exports/{}", path.file_name().unwrap().to_string_lossy());
        let entry = if path.is_dir() {
            serde_json::json!([relative, "dir", null])
        } else {
            serde_json::json!([
                relative,
                "file",
                sylvia_base::hash::sha256_hex(std::fs::read(&path).unwrap())
            ])
        };
        entries.push((relative, entry));
    }
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut tree = vec![serde_json::json!(["exports", "dir", null])];
    tree.extend(entries.into_iter().map(|(_, entry)| entry));
    Json::Array(tree)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn exports_answer_and_publish_as_pythons_handler_does() {
    // Lane 3's Python run of `handle_export_campaign` (`generate_export_runs.py`): the
    // handler's and the owner's checks, then exports of the story and Builder campaigns,
    // through the owner's dispatch. Each reply and the exports folder after each call must be
    // Python's.
    let record = read_json("crates/sylvia-app/tests/vectors/export/export_runs.json");
    // A short root, as Python's run had (`tmpXXXXXXXX/storage`): the 128-character export
    // identity's claimed temporary then stays under `MAX_PATH`. A test binary carries no
    // `longPathAware` manifest; the owner executables do, so their Win32 file calls take long
    // paths exactly when Windows enables them, as Python's do.
    let folder = std::env::temp_dir().join(format!("sgx-{}", std::process::id()));
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    gunzip_to("crates/sylvia-store/tests/vectors/export_capture/story.sqlite3.gz", &database);
    let path = database.clone();
    let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
        sylvia_store::AuthorityStore::open_for_application_owner(&path, None)
    })
    .unwrap();
    let context = crate::dispatch_types::DispatchContext {
        owner_id: "export-test".into(),
        storage_root: folder.clone(),
        handshake_verified: true,
        gm_system_prompt: None,
        leases: crate::leases::Leases::with_defaults(store.clone()),
        store,
        providers: None,
        campaign_loop: None,
        bundled: std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
            sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::source_root()),
        )),
        record_provider_warning: std::sync::Arc::new(|_: &str| {}),
    };
    let root = resolve_strict(&folder).unwrap();
    for (index, run) in record["runs"].as_array().unwrap().iter().enumerate() {
        let method = run["op"].as_str().unwrap();
        let label = format!("#{index} {method}");
        let want = &run["outcome"];
        let asked = context.clone();
        let params = run["params"].as_object().unwrap().clone();
        match crate::dispatch::dispatch(
            &asked,
            crate::method::Method::parse(method).expect("a known method"),
            &params,
        )
        .await
        {
            Ok(mut value) => {
                if let Some(path) = value.get("artifact_path").and_then(Json::as_str).map(str::to_owned) {
                    // Python records the path relative to the resolved storage root.
                    let relative = std::path::Path::new(&path).strip_prefix(&root).unwrap().to_path_buf();
                    let parts: Vec<String> = relative
                        .components()
                        .map(|part| part.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    value["artifact_path"] = parts.join("/").into();
                }
                assert_eq!(value.to_string(), want["ok"].to_string(), "{label}");
            }
            Err(crate::dispatch_types::Failure::Rejected(error)) => {
                assert_eq!(error.error_type, want["error"].as_str(), "{label}: type {error:?}");
                assert_eq!(error.code, want["code"].as_str().unwrap_or("command_rejected"), "{label}: code");
                assert_eq!(error.message, want["message"].as_str().unwrap(), "{label}: message");
            }
            Err(other) => panic!("{label}: Rust {other:?}, Python {want}"),
        }
        assert_eq!(exports_tree(&folder), run["tree"], "{label}: the exports folder");
    }
    drop(context);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(folder);
}

/// The archive validation vectors' archives, by case name.
fn validation_archives() -> std::collections::HashMap<String, Vec<u8>> {
    let record = read_json("crates/sylvia-store/tests/vectors/archive_validation/validation_runs.json");
    let mut data = Vec::new();
    flate2::read::GzDecoder::new(
        std::fs::File::open(workspace(
            "crates/sylvia-store/tests/vectors/archive_validation/archives.bin.gz",
        ))
        .unwrap(),
    )
    .read_to_end(&mut data)
    .unwrap();
    record["cases"]
        .as_array()
        .unwrap()
        .iter()
        .map(|case| {
            let (offset, length) =
                (case["offset"].as_u64().unwrap() as usize, case["length"].as_u64().unwrap() as usize);
            (case["name"].as_str().unwrap().to_owned(), data[offset..offset + length].to_vec())
        })
        .collect()
}

/// Lower-case hex to bytes.
fn from_hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn recoveries_answer_and_store_as_pythons_handlers_do() {
    // Lane 3's Python run of `handle_recover_campaign` and `handle_recover_campaign_file`
    // (`generate_recovery_runs.py`) on three storage roots: the handlers' checks, staging's
    // refusals, every damaged archive of the validation vectors, replays, collisions, purges
    // of recovered campaigns and both commit seams. Each reply and each final database must be
    // Python's.
    let record = read_json("crates/sylvia-app/tests/vectors/recovery/recovery_runs.json");
    let archives = validation_archives();
    let bases = [
        ("fresh", "crates/sylvia-store/tests/vectors/packages/seed_fresh.sqlite3.gz"),
        ("damaged", "crates/sylvia-store/tests/vectors/packages/seed_fresh.sqlite3.gz"),
        ("purged", "crates/sylvia-app/tests/vectors/purge/purged.sqlite3.gz"),
    ];
    let mut failures = Vec::new();
    for (name, base) in bases {
        // A short root, as in the export test.
        let folder = std::env::temp_dir().join(format!("sgr-{}-{name}", std::process::id()));
        // A folder left by an earlier run must go, or its files would look like this run's.
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotFound,
                "cannot clear the old work folder {}: {error}",
                folder.display()
            );
        }
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        gunzip_to(base, &database);
        let armed: std::sync::Arc<std::sync::Mutex<Option<String>>> = Default::default();
        let seam = |seam: &'static str| {
            let armed = std::sync::Arc::clone(&armed);
            Box::new(move || -> sylvia_store::StoreResult<()> {
                if armed.lock().unwrap().as_deref() == Some(seam) {
                    return Err(sylvia_store::StoreError::Other(format!("{seam} recovery commit fault")));
                }
                Ok(())
            }) as Box<dyn Fn() -> sylvia_store::StoreResult<()> + Send>
        };
        let faults = sylvia_store::store::Faults {
            before_recovery_commit: Some(seam("before")),
            after_recovery_commit: Some(seam("after")),
            ..sylvia_store::store::Faults::default()
        };
        let path = database.clone();
        let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
            let mut store = sylvia_store::AuthorityStore::open_for_application_owner(&path, None)?;
            store.set_faults(faults);
            Ok(store)
        })
        .unwrap();
        let context = crate::dispatch_types::DispatchContext {
            owner_id: "recovery-test".into(),
            storage_root: folder.clone(),
            handshake_verified: true,
            gm_system_prompt: None,
            leases: crate::leases::Leases::with_defaults(store.clone()),
            store,
            providers: None,
            campaign_loop: None,
            bundled: std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
                sylvia_app::bundled_packages::BundledSources::from_repository_root(
                    &crate::util::source_root(),
                ),
            )),
            record_provider_warning: std::sync::Arc::new(|_: &str| {}),
        };
        let root = folder.to_string_lossy().replace('\\', "/");
        for (index, run) in record["roots"][name].as_array().unwrap().iter().enumerate() {
            let method = run["op"].as_str().unwrap();
            let label = format!("{name} #{index} {method}");
            let want = &run["outcome"];
            match method {
                "write" => {
                    let path = folder.join(run["path"].as_str().unwrap());
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    let bytes = match run.get("hex") {
                        Some(hex) => from_hex(hex.as_str().unwrap()),
                        None => {
                            let mut bytes = archives[run["archive"].as_str().unwrap()].clone();
                            bytes.extend(from_hex(run["suffix"].as_str().unwrap()));
                            bytes
                        }
                    };
                    std::fs::write(&path, bytes).unwrap();
                    continue;
                }
                "mkdir" => {
                    std::fs::create_dir_all(folder.join(run["path"].as_str().unwrap())).unwrap();
                    continue;
                }
                _ => {}
            }
            let mut params = run["params"].as_object().unwrap().clone();
            for value in params.values_mut() {
                if let Some(text) = value.as_str() {
                    *value = text.replace("<root>", &root).into();
                }
            }
            let asked = context.clone();
            *armed.lock().unwrap() = run["fault"].as_str().map(str::to_owned);
            let reply = crate::dispatch::dispatch(
                &asked,
                crate::method::Method::parse(method).expect("a known method"),
                &params,
            )
            .await;
            *armed.lock().unwrap() = None;
            let got = match reply {
                Ok(value) => serde_json::json!({ "ok": value }),
                Err(crate::dispatch_types::Failure::Rejected(error)) => serde_json::json!({
                    "error": error.error_type,
                    "code": error.code,
                    "message": error.message,
                }),
                Err(crate::dispatch_types::Failure::Internal { error_type }) => {
                    serde_json::json!({ "error": error_type })
                }
                Err(other) => serde_json::json!({ "other": format!("{other:?}") }),
            };
            // Python's internal errors are compared by class (the generator's `Fault` is a
            // `RuntimeError`); its other failures by class, code and message. A protocol
            // refusal carries the owner's own code.
            let expected = match want["error"].as_str() {
                None => serde_json::json!({ "ok": want["ok"] }),
                Some("Fault") => serde_json::json!({ "error": "RuntimeError" }),
                Some(class @ ("FileNotFoundError" | "BadZipFile")) => {
                    serde_json::json!({ "error": class })
                }
                Some(class) => serde_json::json!({
                    "error": class,
                    "code": if class == "OwnerProtocolError" {
                        got["code"].clone()
                    } else {
                        want["code"].as_str().unwrap_or("command_rejected").into()
                    },
                    "message": want["message"],
                }),
            };
            // Damaged archives Python accepted and the store now refuses (#628; differences.md VS3).
            let expected = INTENDED_RECOVERIES
                .iter()
                .find(|(intended, _)| *intended == label)
                .map_or(expected, |(_, outcome)| serde_json::from_str(outcome).unwrap());
            let (got_text, expected_text) = (got.to_string(), expected.to_string());
            if got_text != expected_text {
                failures.push(format!("{label}\n  Rust   {got}\n  Python {expected}"));
            }
        }
        drop(context);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let python = folder.join("python.sqlite3");
        gunzip_to(&format!("crates/sylvia-app/tests/vectors/recovery/{name}.sqlite3.gz"), &python);
        if table_rows(&database) != table_rows(&python) {
            failures.push(format!("{name}: the final database differs from Python's"));
        }
        let _ = std::fs::remove_dir_all(folder);
    }
    assert!(failures.is_empty(), "{} recovery runs differ:\n{}", failures.len(), failures.join("\n"));
}

/// Recovery runs whose recorded Python outcome the store now deliberately differs from (#628;
/// `docs/rust-port/differences.md` VS3): a damaged archive with `true` for its manifest's
/// `format_version`, or a member size written as text, which Python accepted before failing on
/// the campaign collision, is refused as invalid first.
const INTENDED_RECOVERIES: &[(&str, &str)] = &[
    (
        "damaged #59 recover_campaign_file",
        r#"{"error":"PortableRecoveryFailure","code":"portable_export_invalid_manifest","message":"Portable campaign recovery failed (portable_export_invalid_manifest): Campaign file is invalid or unsupported. Try another export."}"#,
    ),
    (
        "damaged #71 recover_campaign_file",
        r#"{"error":"PortableRecoveryFailure","code":"portable_export_invalid_archive","message":"Portable campaign recovery failed (portable_export_invalid_archive): Campaign file is invalid or unsupported. Try another export."}"#,
    ),
];
