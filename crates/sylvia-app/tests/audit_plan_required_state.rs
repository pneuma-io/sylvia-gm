//! Plan admission against a Ruleset's required state, against Python (lane 1 test audit, P7:
//! `tests/vectors/audit_plan_required_state/runs.json`, written by
//! `generate_audit_plan_required_state_runs.py`): on an SRD Lite campaign written by its Builder,
//! a Plan without the required starting state is refused (`plan_required_state_invalid`), one with
//! the campaign's own state is admitted, and that admission replays. Each answer must be Python's,
//! and the final database Python's, row for row.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::construction_handoff::{self as handoff, AdmitPlan};
use sylvia_base::testing::json_difference;
use sylvia_base::Json;
use sylvia_domain::session::{CampaignPlan, PlanAcceptanceStatus, PlanValidationOutcome};
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn failure(error: StoreError) -> Json {
    let Some(coded) = error.rejection() else {
        return json!({"error": "RustFault", "code": null, "message": error.to_string()});
    };
    let class = coded.error_type.unwrap_or("CommandRejected").to_owned();
    let authority = !matches!(class.as_str(), "ValueError" | "TypeError" | "KeyError" | "AttributeError");
    json!({"error": class, "code": if authority { Some(coded.code) } else { None }, "message": coded.message})
}

fn plan_json(plan: &CampaignPlan) -> Json {
    let fields = plan.fields();
    json!({
        "plan_id": fields.plan_id, "campaign_id": fields.campaign_id, "package_lock_id": fields.package_lock_id,
        "source_session_id": fields.source_session_id, "content_sha256": fields.content_sha256,
        "content": Json::Object(plan.content().clone()), "provenance_evidence_ids": fields.provenance_evidence_ids,
        "plan_revision": fields.plan_revision, "resulting_campaign_revision": fields.resulting_campaign_revision,
        "payload_sha256": fields.payload_sha256,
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

async fn admit(store: &StoreHandle, step: &Json, campaigns: &Json) -> Result<Json, StoreError> {
    assert_eq!(step["op"], "admit");
    let text = |key: &str| step[key].as_str().unwrap().to_owned();
    let campaign = &campaigns[text("campaign")];
    let provenance: Vec<String> =
        step["provenance"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect();
    let plan = handoff::admit_campaign_plan(
        store,
        &AdmitPlan {
            plan_id: &text("plan_id"),
            campaign_id: campaign["campaign_id"].as_str().unwrap(),
            builder_session_id: &text("session"),
            expected_revision: step["expected_revision"].as_i64().unwrap(),
            expected_package_lock_id: campaign["lock_id"].as_str().unwrap(),
            content: step["content"].as_object().unwrap(),
            content_sha256: &text("content_sha256"),
            provenance_evidence_ids: &provenance,
            validation_outcome: PlanValidationOutcome::Valid,
            acceptance_status: PlanAcceptanceStatus::Accepted,
        },
    )
    .await?;
    Ok(plan_json(&plan))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plan_admission_enforces_required_state_as_python() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_plan_required_state");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("runs.json")).unwrap()).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("audit-plan-required-state");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip(&vectors.join("base.sqlite3.gz"))).unwrap();
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let runs = record["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0]["outcome"]["code"], "plan_required_state_invalid");
    let mut failures = Vec::new();
    for (index, item) in runs.iter().enumerate() {
        let got = match admit(&store, &item["step"], &record["campaigns"]).await {
            Ok(value) => json!({"ok": value}),
            Err(error) => failure(error),
        };
        if let Some(difference) = json_difference(&got, &item["outcome"]) {
            failures.push(format!("#{index} {}: {difference}", item["step"]["plan_id"]));
        }
    }
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip(&vectors.join("final.sqlite3.gz"))).unwrap();
    let (rust_rows, python_rows) = (table_rows(&database), table_rows(&python));
    if rust_rows.keys().ne(python_rows.keys()) {
        failures.push("the final tables differ from Python's".into());
    }
    for (table, rows) in &python_rows {
        let empty = Vec::new();
        let found = rust_rows.get(table).unwrap_or(&empty);
        if found != rows {
            failures.push(format!("the final {table} rows differ from Python's"));
        }
    }
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}
