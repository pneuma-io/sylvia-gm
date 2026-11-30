//! `tests/test_campaign_sequels.py`'s sequel situations that `campaign_sequel_runs.json` does not
//! reach, against Python (lane 1 test audit, `docs/rust-port/test-audit/lane-1.md`, gap M):
//! `tests/vectors/audit_sequels/audit_sequel_runs.json`, written by `generate_audit_sequel_runs.py`
//! beside `generate_campaign_sequel_runs.py`, replayed as `campaign_sequels.rs` replays that file
//! (its steps, plus the session's narrative options and knowledge catalog, a player message and a
//! Campaign File update, and a step run while the session's agent work is held), each answer
//! compared, then the final database row for row. Three scenarios offer a rules update adding one
//! knowledge fact (`test_campaign_rules_update_knowledge`, gap L), installed from the archive the
//! generator kept. A Rust test also sends two appends at once and
//! admits one adventure (`test_two_concurrent_requests_admit_one_adventure`).

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::campaign_file::{update_campaign_file, CampaignFileUpdate};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, preview_campaign_rules_update, RulesUpdateAdoption,
};
use sylvia_app::authority::campaign_sequels::{
    append_campaign_sequel, campaign_sequel_context, preview_campaign_sequel, CampaignSequelAppend,
};
use sylvia_app::authority::content_reads::campaign_knowledge_catalog;
use sylvia_app::authority::narration_attempts::{
    complete_narration_attempt, emit_narration_token, interrupt_narration, start_narration_attempt,
    NarrationStart,
};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_app::authority::snapshots::snapshot;
use sylvia_app::authority::turn_reads::campaign_narrative_options;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::authority::ProseChannel;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::StoreThread;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

/// The generator's owner identity.
const OWNER: &str = "sequel-test";

fn vectors() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_sequels")
}

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// The base library (every file but the database) copied under `folder`, as it is.
fn copy_library(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_library(&path, &target);
        } else if path.extension().is_none_or(|extension| extension != "gz") {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

fn store_failure(error: StoreError) -> Json {
    match error {
        StoreError::Coded(coded) => {
            let class = coded.error_type.unwrap_or("CommandRejected");
            let authority = !matches!(class, "ValueError" | "TypeError" | "KeyError" | "AttributeError");
            json!({"error": class, "code": if authority { Some(coded.code) } else { None }, "message": coded.message})
        }
        StoreError::Sqlite(rusqlite::Error::SqliteFailure(failure, message))
            if failure.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            json!({"error": "IntegrityError", "code": null, "message": message})
        }
        other => json!({"error": "RustStoreError", "code": null, "message": other.to_string()}),
    }
}

fn action_failure(error: ActionError) -> Json {
    match error {
        ActionError::Store(error) => store_failure(error),
        ActionError::Domain(error) => store_failure(error.into()),
    }
}

/// Every UUID (`8-4-4-4-12` hex digits) as `<uuid>`: the narration interruption's identity is
/// `uuid4()`, which the generator makes a counter, so it is compared by its shape.
fn without_uuids(text: &str) -> String {
    let bytes = text.as_bytes();
    let shape = [8, 4, 4, 4, 12];
    let (mut out, mut at) = (String::new(), 0);
    'scan: while at < bytes.len() {
        let mut end = at;
        for (index, width) in shape.iter().enumerate() {
            if bytes.len() < end + width || !bytes[end..end + width].iter().all(u8::is_ascii_hexdigit) {
                out.push(bytes[at] as char);
                at += 1;
                continue 'scan;
            }
            end += width;
            if index < shape.len() - 1 {
                if bytes.get(end) != Some(&b'-') {
                    out.push(bytes[at] as char);
                    at += 1;
                    continue 'scan;
                }
                end += 1;
            }
        }
        out.push_str("<uuid>");
        at = end;
    }
    out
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
                    Ok(without_uuids(&format!("{values:?}")))
                })
                .unwrap()
                .collect::<Result<_, _>>()
                .unwrap();
            rows.sort();
            (table, rows)
        })
        .collect()
}

struct Scenario<'a> {
    store: &'a StoreHandle,
    bundled: &'a Arc<BundledPackages>,
    database: &'a Path,
    facts: &'a Json,
    preview: Option<Json>,
    /// The scenario's name, which names its kept knowledge-variant archive.
    name: &'a str,
}

impl Scenario<'_> {
    async fn run(&mut self, step: &Json) -> Json {
        // `with owner.agent_session_work(session)` around the step.
        let _held = match step["holding_work"].as_str() {
            Some(session) => Some(self.store.agent_session_work(session).await.unwrap()),
            None => None,
        };
        let text = |key: &str| step[key].as_str().unwrap().to_owned();
        let result: Result<Json, Json> = match step["op"].as_str().unwrap() {
            "narrative_options" => campaign_narrative_options(self.store, &text("session"))
                .await
                .map(Json::Object)
                .map_err(store_failure),
            "knowledge_catalog" => campaign_knowledge_catalog(self.store, &text("session"))
                .await
                .map(Json::Object)
                .map_err(store_failure),
            "user_message" => self
                .store
                .append_agent_message(
                    &text("session"),
                    &text("message"),
                    SessionMessageKind::User,
                    step["content"].as_object().unwrap(),
                )
                .await
                .map(|message| json!({"message_id": message.message_id(), "sequence": message.sequence()}))
                .map_err(store_failure),
            "knowledge_variant" => {
                let archive = std::fs::read(vectors().join(format!("{}.archive", self.name))).unwrap();
                self.store
                    .call(move |store| {
                        Ok(sylvia_app::package_library::install_package_archive(
                            store,
                            &archive,
                            "knowledge-variant",
                        ))
                    })
                    .await
                    .unwrap()
                    .map(|candidate| json!([candidate.candidate_id(), candidate.closure_sha256()]))
                    .map_err(store_failure)
            }
            "complete_open_turn" => match step["turn"].as_str() {
                Some(turn) => {
                    sylvia_app::authority::turns::complete_turn(self.store, &text("campaign"), turn)
                        .await
                        .map(|()| Json::from(turn))
                        .map_err(store_failure)
                }
                None => Ok(Json::Null),
            },
            "rules_preview" => {
                preview_campaign_rules_update(self.store, &text("campaign"), &text("candidate"))
                    .await
                    .map(Json::Object)
                    .map_err(action_failure)
            }
            "rules_adopt" => adopt_campaign_rules_update(
                self.store,
                &RulesUpdateAdoption {
                    campaign_id: &text("campaign_id"),
                    candidate_id: &text("candidate_id"),
                    activation_id: &text("activation_id"),
                    expected_revision: step["expected_revision"].as_i64().unwrap(),
                    expected_lock_id: &text("expected_lock_id"),
                    confirmation: &text("confirmation"),
                },
            )
            .await
            .map(|result| {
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
            })
            .map_err(action_failure),
            "campaign_file" => {
                let update = CampaignFileUpdate {
                    session_id: text("session"),
                    update_id: text("update_id"),
                    updates: step["updates"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|item| item.as_object().unwrap().clone())
                        .collect(),
                    basis_message_ids: step["basis"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|item| item.as_str().unwrap().to_owned())
                        .collect(),
                    turn_id: step["turn"].as_str().map(str::to_owned),
                };
                update_campaign_file(self.store, OWNER, &update)
                    .await
                    .map(Json::Object)
                    .map_err(action_failure)
            }
            "context" => campaign_sequel_context(self.store, &text("campaign"), &text("session"))
                .await
                .map(Json::Object)
                .map_err(store_failure),
            "preview" => {
                let source = self.facts[format!("source:{}", text("source"))]
                    .as_str()
                    .map_or_else(|| format!("campaign-plan-{}", "0".repeat(24)), str::to_owned);
                let answer = preview_campaign_sequel(
                    self.store,
                    self.bundled,
                    &text("campaign"),
                    &text("session"),
                    &source,
                )
                .await
                .map(Json::Object)
                .map_err(store_failure);
                if let Ok(value) = &answer {
                    self.preview = Some(value.clone());
                }
                answer
            }
            "append" => {
                let preview = self.preview.as_ref().expect("a preview before an append");
                let basis = &preview["basis"];
                let mut expected_revision = basis["expected_revision"].clone();
                if let Some(value) = step.get("expected_revision") {
                    expected_revision = value.clone();
                }
                if let Some(offset) = step.get("expected_revision_offset") {
                    expected_revision =
                        json!(basis["expected_revision"].as_i64().unwrap() + offset.as_i64().unwrap());
                }
                let field =
                    |key: &str, default: &Json| step.get(key).unwrap_or(default).as_str().unwrap().to_owned();
                let command = CampaignSequelAppend {
                    campaign_id: field("campaign", &basis["campaign_id"]),
                    session_id: basis["session_id"].as_str().unwrap().to_owned(),
                    operation_id: field("operation_id", &json!("append-second")),
                    source_id: basis["source_id"].as_str().unwrap().to_owned(),
                    expected_revision,
                    preview_sha256: field("preview_sha256", &preview["preview_sha256"]),
                    review: step.get("review").cloned().unwrap_or_else(|| {
                        json!({
                            "connection": "The relay crew investigates the second signal after the saved future.",
                            "timeline": "after",
                            "reviewed": true,
                        })
                    }),
                };
                append_campaign_sequel(self.store, self.bundled, &command)
                    .await
                    .map(Json::Object)
                    .map_err(store_failure)
            }
            "message" => self
                .store
                .append_agent_message(
                    &text("session"),
                    &text("message"),
                    SessionMessageKind::Talk,
                    step["content"].as_object().unwrap(),
                )
                .await
                .map(|message| json!({"message_id": message.message_id(), "sequence": message.sequence()}))
                .map_err(store_failure),
            "interrupt" => {
                let (campaign, attempt) = (text("campaign"), text("attempt"));
                let turn = sylvia_app::authority::turns::current_open_turn(self.store, &campaign)
                    .await
                    .unwrap()
                    .expect("an open TURN");
                let start = NarrationStart {
                    campaign_id: campaign.clone(),
                    attempt_id: attempt.clone(),
                    turn_id: turn,
                    cancel: Box::new(|| {}),
                    last_action_id: None,
                    interruption_id: None,
                };
                async {
                    start_narration_attempt(self.store, start).await?;
                    emit_narration_token(
                        self.store,
                        &campaign,
                        &attempt,
                        ProseChannel::Talk,
                        "The relay crackles",
                        None,
                    )
                    .await?;
                    interrupt_narration(self.store, &campaign, &attempt).await?;
                    Ok(Json::Null)
                }
                .await
                .map_err(action_failure)
            }
            "sql" => {
                let connection = rusqlite::Connection::open(self.database).unwrap();
                connection.execute_batch(&text("sql")).unwrap();
                Ok(Json::Null)
            }
            other => panic!("unknown step {other}"),
        };
        match result {
            Ok(value) => json!({"ok": value}),
            Err(failure) => failure,
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn audit_sequels_answer_as_pythons_owner() {
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors().join("audit_sequel_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 5);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder =
            Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("audit-sequels-{name}"));
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            assert_eq!(
                error.kind(),
                std::io::ErrorKind::NotFound,
                "cannot clear {}: {error}",
                folder.display()
            );
        }
        std::fs::create_dir_all(&folder).unwrap();
        copy_library(&vectors().join("base"), &folder);
        let database = folder.join("campaigns.sqlite3");
        std::fs::write(&database, gunzip(&vectors().join("base/campaigns.sqlite3.gz"))).unwrap();
        let path = database.clone();
        let (handle, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
        // `AuthorityOwner.open(..., disconnect_grace_seconds=1.0)`, as the generator opens it.
        handle.narration().set_disconnect_grace(1.0).unwrap();
        let mut state = Scenario {
            store: &handle,
            bundled: &bundled,
            database: &database,
            facts: &record["facts"],
            preview: None,
            name,
        };
        for (index, item) in scenario["runs"].as_array().unwrap().iter().enumerate() {
            let got = state.run(&item["step"]).await;
            if let Some(difference) = json_difference(&got, &item["outcome"]) {
                let shown: String = got.to_string().chars().take(300).collect();
                failures.push(format!("{name} #{index} {}: {difference} (Rust: {shown})", item["step"]));
            }
        }
        drop(handle);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let python = folder.join("python.sqlite3");
        std::fs::write(&python, gunzip(&vectors().join(format!("{name}.final.sqlite3.gz")))).unwrap();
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
    assert!(failures.is_empty(), "{} sequel steps differ:\n{}", failures.len(), failures.join("\n"));
}

/// `test_two_concurrent_requests_admit_one_adventure`: two appends of one reviewed preview under
/// different operations, sent at once, admit exactly one adventure; the other is refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_concurrent_appends_admit_one_adventure() {
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors().join("audit_sequel_runs.json")).unwrap())
            .unwrap();
    let facts = &record["facts"];
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("audit-sequels-concurrent");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    copy_library(&vectors().join("base"), &folder);
    let database = folder.join("campaigns.sqlite3");
    std::fs::write(&database, gunzip(&vectors().join("base/campaigns.sqlite3.gz"))).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let (campaign, session) = (facts["campaign"].as_str().unwrap(), facts["session"].as_str().unwrap());
    let source = facts["source:Second Signal"].as_str().unwrap();
    let preview = preview_campaign_sequel(&handle, &bundled, campaign, session, source).await.unwrap();
    let basis = &preview["basis"];
    let command = |operation: &str| CampaignSequelAppend {
        campaign_id: campaign.to_owned(),
        session_id: session.to_owned(),
        operation_id: operation.to_owned(),
        source_id: basis["source_id"].as_str().unwrap().to_owned(),
        expected_revision: basis["expected_revision"].clone(),
        preview_sha256: preview["preview_sha256"].as_str().unwrap().to_owned(),
        review: json!({
            "connection": "The relay crew investigates the second signal after the saved future.",
            "timeline": "after",
            "reviewed": true,
        }),
    };
    let (one, two) = (command("one"), command("two"));
    let (first, second) = tokio::join!(
        append_campaign_sequel(&handle, &bundled, &one),
        append_campaign_sequel(&handle, &bundled, &two)
    );
    let admitted = [&first, &second].iter().filter(|result| result.is_ok()).count();
    for result in [&first, &second] {
        if let Err(error) = result {
            assert!(matches!(error, StoreError::Coded(_)), "a refusal, not a failure: {error}");
        }
    }
    assert_eq!(admitted, 1, "{first:?} / {second:?}");
    let context = campaign_sequel_context(&handle, campaign, session).await.unwrap();
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    // Python's `campaign_adventures`: the accepted lineage; an appended adventure's Plan is a
    // `campaign-sequel-...` revision.
    let appended: i64 = rusqlite::Connection::open(&database)
        .unwrap()
        .query_row(
            "SELECT COUNT(*) FROM campaign_plans WHERE campaign_id = ?1 \
             AND plan_id LIKE 'campaign-sequel-%' AND acceptance_status = 'accepted'",
            [campaign],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(appended, 1, "one appended adventure: {context:?}");
}

/// The reads `test_export_recovery_and_backup_retain_both_adventures_without_library` compares:
/// the snapshot, the stored adventures and the session's campaign endings.
async fn portable_reads(
    store: &StoreHandle,
    campaign: &str,
    session: &str,
) -> (
    sylvia_domain::authority::CampaignSnapshot,
    Vec<sylvia_domain::session::CampaignPlan>,
    sylvia_domain::session::SessionHistoryPage,
) {
    let taken = snapshot(store, campaign).await.unwrap();
    let id = campaign.to_owned();
    let adventures = store.call(move |store| store.campaign_adventures(&id)).await.unwrap();
    let id = session.to_owned();
    let page = store.call(move |store| store.session_history_page(&id, None, 50)).await.unwrap();
    (taken, adventures, page)
}

fn open_store(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap()
}

/// `test_export_recovery_and_backup_retain_both_adventures_without_library` against Python
/// (`audit_sequels/portable_runs.json`, written by `generate_audit_sequel_portable_runs.py`): the
/// second adventure appended and the first finished as the test earns its ending, then Rust's own
/// export and backup; a fresh database recovers the export with the same snapshot, adventures and
/// endings, and the append replays to the same receipt; the backup opens with the same snapshot and
/// adventures. Each answer must be Python's, and the recovered and backed-up databases Python's, row
/// for row.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_two_adventure_campaign_survives_export_backup_and_recovery() {
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors().join("portable_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let campaign = record["facts"]["campaign"].as_str().unwrap().to_owned();
    let session = record["facts"]["session"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("audit-sequels-portable");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    copy_library(&vectors().join("base"), &folder);
    let database = folder.join("campaigns.sqlite3");
    std::fs::write(&database, gunzip(&vectors().join("base/campaigns.sqlite3.gz"))).unwrap();
    let (archive, backup) = (folder.join("expanded.sylvia-gm-campaign"), folder.join("backup.sqlite3"));
    let recovered = folder.join("clean").join("recovered.sqlite3");
    std::fs::create_dir_all(recovered.parent().unwrap()).unwrap();
    let (mut handle, mut thread) = open_store(&database);
    handle.narration().set_disconnect_grace(1.0).unwrap();
    let mut current = database.clone();
    let mut preview: Option<Json> = None;
    let mut remembered = None;
    let mut failures = Vec::new();
    for (index, item) in record["steps"].as_array().unwrap().iter().enumerate() {
        let step = &item["step"];
        let text = |key: &str| step[key].as_str().unwrap().to_owned();
        let got = match step["op"].as_str().unwrap() {
            "open_turn" => {
                sylvia_app::authority::turns::open_turn(&handle, &text("campaign"), &text("turn"))
                    .await
                    .unwrap();
                json!({"ok": null})
            }
            "narrate" => {
                start_narration_attempt(
                    &handle,
                    NarrationStart {
                        campaign_id: text("campaign"),
                        attempt_id: text("attempt"),
                        turn_id: text("turn"),
                        cancel: Box::new(|| {}),
                        last_action_id: None,
                        interruption_id: None,
                    },
                )
                .await
                .unwrap();
                emit_narration_token(
                    &handle,
                    &text("campaign"),
                    &text("attempt"),
                    ProseChannel::Talk,
                    &text("text"),
                    None,
                )
                .await
                .unwrap();
                let events =
                    complete_narration_attempt(&handle, &text("campaign"), &text("attempt")).await.unwrap();
                handle.append_session_canonical_references(&text("session"), &events).await.unwrap();
                remembered = Some(portable_reads(&handle, &campaign, &session).await);
                json!({"ok": events.len()})
            }
            "export" => {
                export_campaign(&handle, &text("operation"), &text("campaign"), &archive, false)
                    .await
                    .unwrap();
                json!({"ok": null})
            }
            "backup" => {
                let target = backup.clone();
                handle.call(move |store| store.backup_database(&target)).await.unwrap();
                json!({"ok": null})
            }
            "recover" | "open_backup" => {
                drop(handle);
                tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
                current = if step["op"] == "recover" { recovered.clone() } else { backup.clone() };
                (handle, thread) = open_store(&current);
                if step["op"] == "recover" {
                    recover_campaign(&handle, &text("recovery"), &archive).await.unwrap();
                }
                json!({"ok": null})
            }
            op @ ("same_snapshot" | "same_adventures" | "same_endings") => {
                let (taken, adventures, page) = portable_reads(&handle, &campaign, &session).await;
                let (was_taken, was_adventures, was_page) =
                    remembered.as_ref().expect("reads before the export");
                json!({"ok": match op {
                    "same_snapshot" => &taken == was_taken,
                    "same_adventures" => &adventures == was_adventures,
                    _ => page.campaign_endings == was_page.campaign_endings,
                }})
            }
            _ => {
                let mut scenario = Scenario {
                    store: &handle,
                    bundled: &bundled,
                    database: &current,
                    facts: &record["facts"],
                    preview: preview.take(),
                    name: "portable",
                };
                let answer = scenario.run(step).await;
                preview = scenario.preview.take();
                answer
            }
        };
        if let Some(difference) = json_difference(&got, &item["outcome"]) {
            let shown: String = got.to_string().chars().take(300).collect();
            failures.push(format!("#{index} {step}: {difference} (Rust: {shown})"));
        }
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    for (rust, python) in
        [(&recovered, "portable.recovered.sqlite3.gz"), (&backup, "portable.backup.sqlite3.gz")]
    {
        let reference = folder.join(format!("python-{python}.sqlite3"));
        std::fs::write(&reference, gunzip(&vectors().join(python))).unwrap();
        let (rust_rows, python_rows) = (table_rows(rust), table_rows(&reference));
        if rust_rows.keys().ne(python_rows.keys()) {
            failures.push(format!("{python}: the tables differ from Python's"));
        }
        for (table, rows) in &python_rows {
            if rust_rows.get(table) != Some(rows) {
                failures.push(format!("{python}: the {table} rows differ from Python's"));
            }
        }
    }
    assert!(failures.is_empty(), "{} portable steps differ:\n{}", failures.len(), failures.join("\n"));
}
