//! Appending an authored adventure against Python (`tests/vectors/campaign_sequels/campaign_sequel_runs.json`,
//! written by `generate_campaign_sequel_runs.py`): each scenario starts from a copy of the base (a
//! campaign played to an open-world ending, and a library of saved adventures beside its
//! database), replays Python's steps through `sylvia_app::authority::campaign_sequels` (and the
//! setup steps a scenario needs), compares each answer with `json_difference`, then the final
//! database row for row.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::campaign_sequels::{
    append_campaign_sequel, campaign_sequel_context, preview_campaign_sequel, CampaignSequelAppend,
};
use sylvia_app::authority::narration_attempts::{
    emit_narration_token, interrupt_narration, start_narration_attempt, NarrationStart,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::authority::ProseChannel;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

fn vectors() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/campaign_sequels")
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
}

impl Scenario<'_> {
    async fn run(&mut self, step: &Json) -> Json {
        let text = |key: &str| step[key].as_str().unwrap().to_owned();
        let result: Result<Json, Json> = match step["op"].as_str().unwrap() {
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
async fn sequels_answer_as_pythons_owner() {
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors().join("campaign_sequel_runs.json")).unwrap())
            .unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let scenarios = record["scenarios"].as_array().unwrap();
    assert_eq!(scenarios.len(), 4);
    let mut failures = Vec::new();
    for scenario in scenarios {
        let name = scenario["name"].as_str().unwrap();
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
            .join("sylvia-app")
            .join(format!("campaign-sequels-{name}"));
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
