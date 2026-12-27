//! Guided Campaign Drafts through the store handle, against 0.4.1's recorded runs.
//!
//! The paired run (`tests/vectors/guided`) replays a Draft's creation on a new profile: identity
//! refusals, a first Draft, an exact replay, conflicting replays, a missing Builder session and a
//! reused one. A second run answers a Draft's Interview. Each outcome must be 0.4.1's, and the
//! database afterwards must match 0.4.1's.

mod installed_base;

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::guided;
use sylvia_base::Json;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

mod shipped;
use shipped::SHIPPED_0_4_1;

/// A fresh, empty folder under Cargo's per-test temporary root.
fn work_folder(name: &str) -> std::path::PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(name);
    // A folder left by an earlier run must go, or its files would look like this run's.
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).expect("work folder");
    folder
}

/// The bundled package sources of this checkout, as the owner builds them at launch.
fn bundled() -> std::sync::Arc<sylvia_app::bundled_packages::BundledPackages> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
        sylvia_app::bundled_packages::BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1)),
    ))
}

fn read_json(relative: &str) -> Json {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    serde_json::from_str(&std::fs::read_to_string(&path).expect("vector file")).expect("valid JSON")
}

fn gunzip(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/guided/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn text<'a>(op: &'a Json, key: &str) -> &'a str {
    op[key].as_str().unwrap_or_else(|| panic!("{key} in {op}"))
}

fn draft_json(draft: &sylvia_domain::authority::GuidedCampaignDraft) -> Json {
    json!({
        "campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id,
        "current_step": draft.current_step, "construction_revision": draft.construction_revision,
        "resulting_revision": draft.resulting_revision, "answer_message_id": draft.answer_message_id,
    })
}

/// The visible answer an operation names (a long one is stored as a repeat count).
fn visible(op: &Json) -> String {
    match &op["visible_answer"] {
        Json::String(text) => text.clone(),
        value => value["repeat"].as_str().unwrap().repeat(value["count"].as_u64().unwrap() as usize),
    }
}

async fn advance(handle: &StoreHandle, op: &Json, campaign_id: &str) -> StoreResult<Json> {
    let campaign = op["campaign_id"].as_str().unwrap_or(campaign_id);
    let draft = guided::advance_guided_campaign_draft(
        handle,
        &bundled(),
        &guided::AdvanceAnswer {
            operation_id: text(op, "operation_id"),
            campaign_id: campaign,
            builder_session_id: text(op, "builder_session_id"),
            expected_construction_revision: op["expected_construction_revision"].as_i64().unwrap(),
            current_step: text(op, "current_step"),
            visible_answer: &visible(op),
            answer: &op["answer"],
        },
    )
    .await?;
    Ok(draft_json(&draft))
}

async fn run(handle: &StoreHandle, op: &Json) -> StoreResult<Json> {
    assert_eq!(text(op, "op"), "create_guided_campaign_draft");
    let draft = guided::create_guided_campaign_draft(
        handle,
        text(op, "operation_id"),
        text(op, "display_name"),
        text(op, "builder_session_id"),
        text(op, "builder_provider_id"),
        text(op, "builder_model_id"),
    )
    .await?;
    Ok(json!({
        "campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id,
        "current_step": draft.current_step, "construction_revision": draft.construction_revision,
        "resulting_revision": draft.resulting_revision, "answer_message_id": draft.answer_message_id,
    }))
}

fn check(label: &str, got: StoreResult<Json>, want: &Json) {
    match (got, want.get("error")) {
        (Ok(value), None) => assert_eq!(value, want["ok"], "{label}"),
        (Err(error), Some(kind)) => {
            let Some(coded) = error.rejection() else {
                panic!("{label}: Rust fault {error:?}, Python {want}")
            };
            assert_eq!(coded.error_type, kind.as_str(), "{label}: type");
            assert_eq!(coded.code, want["code"].as_str().unwrap_or("command_rejected"), "{label}: code");
            assert_eq!(coded.message, want["message"].as_str().unwrap(), "{label}: message");
        }
        (got, _) => panic!("{label}: Rust {got:?}, Python {want}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_drafts_match_python() {
    let record = read_json("tests/vectors/guided/draft_runs.json");
    let folder = work_folder("guided-draft-runs");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let operations = record["operations"].as_array().unwrap();
    for (index, (op, want)) in operations.iter().zip(record["outcomes"].as_array().unwrap()).enumerate() {
        let outcome = run(&handle, op).await;
        check(&format!("#{index} {}", op["operation_id"]), outcome, want);
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let rules = sylvia_compare::diff::Rules::defaults();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("draft_runs")).unwrap();
    let dump = |path: &Path| {
        sylvia_compare::diff::normalise(&sylvia_compare::dbdump::dump(path).unwrap(), &rules).unwrap()
    };
    let differences = sylvia_compare::diff::compare(&dump(&python), &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_interview_answers_match_python() {
    let record = read_json("tests/vectors/guided/advance_runs.json");
    let folder = work_folder("guided-advance-runs");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut campaign_id = String::new();
    let operations = record["operations"].as_array().unwrap();
    for (index, (op, want)) in operations.iter().zip(record["outcomes"].as_array().unwrap()).enumerate() {
        let label = format!("#{index} {}", op["operation_id"]);
        if op["op"] == "create_guided_campaign_draft" {
            let outcome = run(&handle, op).await;
            campaign_id = outcome.as_ref().unwrap()["campaign_id"].as_str().unwrap().to_owned();
            check(&label, outcome, want);
            continue;
        }
        let outcome = advance(&handle, op, &campaign_id).await;
        check(&label, outcome, want);
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let rules = sylvia_compare::diff::Rules::defaults();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("advance_runs")).unwrap();
    let dump = |path: &Path| {
        sylvia_compare::diff::normalise(&sylvia_compare::dbdump::dump(path).unwrap(), &rules).unwrap()
    };
    let differences = sylvia_compare::diff::compare(&dump(&python), &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

fn basis_json(basis: &sylvia_domain::authority::CampaignConstructionBasis) -> Json {
    json!({
        "campaign_id": basis.campaign_id, "display_name": basis.display_name, "lane": basis.lane,
        "canonical_input": basis.canonical_input, "canonical_plan": basis.canonical_plan,
        "authority_turn_id": basis.authority_turn_id, "package_lock_id": basis.package_lock_id,
        "package_candidate_id": basis.package_candidate_id, "builder_session_id": basis.builder_session_id,
        "begin_revision": basis.begin_revision, "completion_revision": basis.completion_revision,
        "canonical_representation_sha256": basis.canonical_representation_sha256,
    })
}

async fn start_step(
    handle: &StoreHandle,
    op: &Json,
    campaigns: &mut std::collections::HashMap<String, String>,
) -> StoreResult<Json> {
    let key = op["campaign"].as_str().unwrap_or_default();
    let campaign = campaigns.get(key).cloned().unwrap_or_else(|| key.to_owned());
    match text(op, "op") {
        "create_guided_campaign_draft" => {
            let value = run(handle, op).await?;
            campaigns.insert(
                text(op, "operation_id").to_owned(),
                value["campaign_id"].as_str().unwrap().to_owned(),
            );
            Ok(value)
        }
        "advance_guided_campaign_draft" => {
            let mut step = op.clone();
            step["campaign_id"] = Json::String(campaign);
            advance(handle, &step, "").await
        }
        "append_agent_message" => {
            let message = handle
                .append_agent_message(
                    text(op, "session_id"),
                    text(op, "message_id"),
                    sylvia_domain::session::SessionMessageKind::User,
                    op["content"].as_object().unwrap(),
                )
                .await?;
            Ok(json!({"message_id": message.message_id(), "sequence": message.sequence()}))
        }
        "bind_guided_campaign_basis" => {
            let lock = sylvia_domain::authority::PackageLock::new(Vec::new()).unwrap();
            let confirmation = guided::bind_guided_campaign_basis(
                handle,
                &bundled(),
                &guided::BindRequest {
                    operation_id: text(op, "operation_id"),
                    campaign_id: &campaign,
                    display_name: text(op, "display_name"),
                    package_lock: &lock,
                    turn_id: text(op, "turn_id"),
                    builder_session_id: text(op, "builder_session_id"),
                    package_candidate_id: None,
                    participants: &[],
                    initial_state: &[],
                },
            )
            .await?;
            Ok(
                json!({"campaign_id": confirmation.campaign_id, "resulting_revision": confirmation.resulting_revision}),
            )
        }
        "begin_campaign_construction" => {
            let begun = guided::begin_campaign_construction(
                handle,
                text(op, "operation_id"),
                &campaign,
                text(op, "lane"),
                op["expected_revision"].as_i64().unwrap(),
                &op["canonical_input"],
            )
            .await?;
            Ok(
                json!({"campaign_id": begun.campaign_id, "lane": begun.lane, "resulting_revision": begun.resulting_revision}),
            )
        }
        "campaign_construction_basis" => {
            Ok(basis_json(&guided::campaign_construction_basis(handle, &campaign).await?))
        }
        other => panic!("unknown operation {other}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_start_matches_python() {
    let record = read_json("tests/vectors/guided/start_runs.json");
    let folder = work_folder("guided-start-runs");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut campaigns = std::collections::HashMap::new();
    let operations = record["operations"].as_array().unwrap();
    for (index, (op, want)) in operations.iter().zip(record["outcomes"].as_array().unwrap()).enumerate() {
        let outcome = start_step(&handle, op, &mut campaigns).await;
        check(&format!("#{index} {} {}", op["op"], op["operation_id"]), outcome, want);
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let rules = sylvia_compare::diff::Rules::defaults();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("start_runs")).unwrap();
    let dump = |path: &Path| {
        sylvia_compare::diff::normalise(&sylvia_compare::dbdump::dump(path).unwrap(), &rules).unwrap()
    };
    let differences = sylvia_compare::diff::compare(&dump(&python), &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

async fn finalize_step(
    handle: &StoreHandle,
    op: &Json,
    campaigns: &mut std::collections::HashMap<String, String>,
) -> StoreResult<Json> {
    if op["op"] != "finalize_campaign_construction" {
        return start_step(handle, op, campaigns).await;
    }
    let key = op["campaign"].as_str().unwrap();
    let campaign = campaigns.get(key).cloned().unwrap_or_else(|| key.to_owned());
    let (completed, plan, handoff) = guided::finalize_campaign_construction(
        handle,
        &guided::FinalizeConstruction {
            campaign_id: &campaign,
            dm_provider_id: text(op, "dm_provider_id"),
            dm_model_id: text(op, "dm_model_id"),
            plan_artifact_text: text(op, "plan_artifact_text"),
            structured_plan: op["structured_plan"].as_object(),
            world: None,
            lore: &[],
        },
    )
    .await?;
    let plan_fields = plan.fields();
    let handoff_fields = handoff.fields();
    Ok(json!({
        "completed": {"campaign_id": completed.campaign_id, "lane": completed.lane,
                      "canonical_representation_sha256": completed.canonical_representation_sha256,
                      "resulting_revision": completed.resulting_revision},
        "plan": {"plan_id": plan_fields.plan_id, "content_sha256": plan_fields.content_sha256,
                 "plan_revision": plan_fields.plan_revision,
                 "resulting_campaign_revision": plan_fields.resulting_campaign_revision,
                 "payload_sha256": plan_fields.payload_sha256},
        "handoff": {"handoff_id": handoff_fields.handoff_id, "dm_session_id": handoff_fields.dm_session_id,
                    "resulting_campaign_revision": handoff_fields.resulting_campaign_revision,
                    "payload_sha256": handoff_fields.payload_sha256},
    }))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_finalize_matches_python() {
    let record = read_json("tests/vectors/guided/finalize_runs.json");
    let folder = work_folder("guided-finalize-runs");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut campaigns = std::collections::HashMap::new();
    let operations = record["operations"].as_array().unwrap();
    for (index, (op, want)) in operations.iter().zip(record["outcomes"].as_array().unwrap()).enumerate() {
        let outcome = finalize_step(&handle, op, &mut campaigns).await;
        check(&format!("#{index} {} {}", op["op"], op["operation_id"]), outcome, want);
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let rules = sylvia_compare::diff::Rules::defaults();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("finalize_runs")).unwrap();
    let dump = |path: &Path| {
        sylvia_compare::diff::normalise(&sylvia_compare::dbdump::dump(path).unwrap(), &rules).unwrap()
    };
    let differences = sylvia_compare::diff::compare(&dump(&python), &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

/// A bind operation's saved-library participants and initial state (`party_runs`); none in the
/// other runs.
fn party(
    op: &Json,
) -> (Vec<sylvia_domain::authority::Participant>, Vec<sylvia_domain::authority::StateValue>) {
    let text_of = |value: &Json| value.as_str().map(str::to_owned);
    let participants = op["participants"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            sylvia_domain::authority::Participant::new(sylvia_domain::authority::ParticipantFields {
                participant_id: text(item, "participant_id").to_owned(),
                kind: text(item, "kind").to_owned(),
                package_id: text(item, "package_id").to_owned(),
                package_version: text(item, "package_version").to_owned(),
                data: item["data"].as_object().unwrap().clone(),
                package_sha256: text_of(&item["package_sha256"]),
                schema_id: text_of(&item["schema_id"]),
                schema_sha256: text_of(&item["schema_sha256"]),
                validation_status: text(item, "validation_status").to_owned(),
                adaptation_id: text_of(&item["adaptation_id"]),
            })
            .unwrap()
        })
        .collect();
    let initial_state = op["initial_state"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            sylvia_domain::authority::StateValue::new(
                item[0].as_str().unwrap(),
                item[1].as_str().unwrap(),
                item[2].clone(),
            )
            .unwrap()
        })
        .collect();
    (participants, initial_state)
}

async fn ruleset_step(
    handle: &StoreHandle,
    op: &Json,
    campaigns: &mut std::collections::HashMap<String, String>,
) -> StoreResult<Json> {
    let key = op["campaign"].as_str().unwrap_or_default();
    let campaign = campaigns.get(key).cloned().unwrap_or_else(|| key.to_owned());
    match text(op, "op") {
        "create_guided_campaign_draft" => {
            let value = run(handle, op).await?;
            campaigns.insert(
                text(op, "operation_id").to_owned(),
                value["campaign_id"].as_str().unwrap().to_owned(),
            );
            Ok(value)
        }
        "advance_guided_campaign_draft" => {
            let mut step = op.clone();
            step["campaign_id"] = Json::String(campaign);
            advance(handle, &step, "").await
        }
        "append_agent_message" => start_step(handle, op, campaigns).await,
        "bind_guided_campaign_basis" => {
            let candidate_id = text(op, "candidate").to_owned();
            let candidate = {
                let id = candidate_id.clone();
                handle.call(move |store| store.package_candidate(&id)).await?
            };
            let (participants, initial_state) = party(op);
            let confirmation = guided::bind_guided_campaign_basis(
                handle,
                &bundled(),
                &guided::BindRequest {
                    operation_id: text(op, "operation_id"),
                    campaign_id: &campaign,
                    display_name: text(op, "display_name"),
                    package_lock: candidate.package_lock(),
                    turn_id: text(op, "turn_id"),
                    builder_session_id: text(op, "builder_session_id"),
                    package_candidate_id: Some(&candidate_id),
                    participants: &participants,
                    initial_state: &initial_state,
                },
            )
            .await?;
            Ok(
                json!({"campaign_id": confirmation.campaign_id, "resulting_revision": confirmation.resulting_revision}),
            )
        }
        "begin_campaign_construction" => start_step(handle, op, campaigns).await,
        "finalize_campaign_construction" => {
            let (completed, plan, handoff) = guided::finalize_campaign_construction(
                handle,
                &guided::FinalizeConstruction {
                    campaign_id: &campaign,
                    dm_provider_id: text(op, "dm_provider_id"),
                    dm_model_id: text(op, "dm_model_id"),
                    plan_artifact_text: text(op, "plan_artifact_text"),
                    structured_plan: op["structured_plan"].as_object(),
                    world: None,
                    lore: &[],
                },
            )
            .await?;
            Ok(json!({
                "completion_revision": completed.resulting_revision, "plan_id": plan.fields().plan_id,
                "plan_payload_sha256": plan.fields().payload_sha256, "handoff_id": handoff.fields().handoff_id,
                "handoff_payload_sha256": handoff.fields().payload_sha256,
                "handoff_revision": handoff.fields().resulting_campaign_revision,
            }))
        }
        other => panic!("unknown operation {other}"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_ruleset_matches_python() {
    let record = read_json("tests/vectors/guided/ruleset_runs.json");
    let folder = work_folder("guided-ruleset-runs");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("ruleset_seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut campaigns = std::collections::HashMap::new();
    let operations = record["operations"].as_array().unwrap();
    let outcomes = record["outcomes"].as_array().unwrap();
    // The Ruleset campaign's finalize without a go-ahead for an unrated model (16) starts it, as
    // 0.4.1's finalize with one (17) did, and 17 replays it (`differences.md`). Its handoff binds
    // guidance without a go-ahead, so the handoff's payload hash differs.
    let (without_go_ahead, with_go_ahead) = (16, 17);
    assert_eq!(operations[without_go_ahead]["model_guidance_override"], false);
    assert_eq!(operations[with_go_ahead]["model_guidance_override"], true);
    let old_sha = outcomes[with_go_ahead]["ok"]["handoff_payload_sha256"].as_str().unwrap().to_owned();
    let mut new_sha = None;
    for (index, (op, want)) in operations.iter().zip(outcomes).enumerate() {
        let outcome = ruleset_step(&handle, op, &mut campaigns).await;
        let mut want = want.clone();
        if index == without_go_ahead || index == with_go_ahead {
            want = outcomes[with_go_ahead].clone();
            let sha = outcome.as_ref().ok().and_then(|value| value["handoff_payload_sha256"].as_str());
            let sha = sha.unwrap_or_else(|| panic!("#{index} starts the campaign: {outcome:?}")).to_owned();
            assert_ne!(sha, old_sha, "#{index}: the hash binds no go-ahead");
            assert!(new_sha.is_none() || new_sha.as_ref() == Some(&sha), "#{index}: a replay");
            want["ok"]["handoff_payload_sha256"] = Json::from(sha.as_str());
            new_sha = Some(sha);
        }
        check(&format!("#{index} {} {}", op["op"], op["operation_id"]), outcome, &want);
    }
    let new_sha = new_sha.unwrap();
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let rules = sylvia_compare::diff::Rules::defaults();
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("ruleset_runs")).unwrap();
    let dump = |path: &Path| {
        sylvia_compare::diff::normalise(&sylvia_compare::dbdump::dump(path).unwrap(), &rules).unwrap()
    };
    // 0.4.1's rows, with that handoff's go-ahead and hash as the differences record them. The dump
    // reads a JSON column as JSON, so the go-ahead appears both quoted inside text and as a value.
    let python_text = dump(&python).to_string();
    let intended = python_text
        .replace(&old_sha, &new_sha)
        .replace(r#"override_accepted\":true"#, r#"override_accepted\":false"#)
        .replace(r#""override_accepted":true"#, r#""override_accepted":false"#);
    assert_ne!(intended, python_text, "Python's rows hold the go-ahead");
    let intended: Json = serde_json::from_str(&intended).unwrap();
    let differences = sylvia_compare::diff::compare(&intended, &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

/// A saved-library Start's participants and initial state through the guided binding: every
/// refusal, the binding, its replay and a conflicting replay, then a guided Interview that picks
/// the saved Plan from the owner's storage root.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn guided_party_matches_python() {
    let record = read_json("tests/vectors/guided/party_runs.json");
    let folder = work_folder("guided-party-runs");
    for (relative, contents) in record["files"].as_object().unwrap() {
        let path = folder.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, contents.as_str().unwrap()).unwrap();
    }
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("party_seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let mut campaigns = std::collections::HashMap::new();
    let operations = record["operations"].as_array().unwrap();
    for (index, (op, want)) in operations.iter().zip(record["outcomes"].as_array().unwrap()).enumerate() {
        let outcome = ruleset_step(&handle, op, &mut campaigns).await;
        check(&format!("#{index} {} {}", op["op"], op["operation_id"]), outcome, want);
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    // The package tables (the saved-Plan Interview installs the bundled Rift snapshot) must end
    // exactly as 0.4.1's, by digest.
    let is_package = |table: &str| table == "packages" || table.starts_with("package_");
    let digests = installed_base::table_digests(&database);
    let ours: std::collections::BTreeMap<&String, &String> =
        digests.iter().filter(|(table, _)| is_package(table)).collect();
    let want: std::collections::BTreeMap<&String, &str> = record["final_package_digests"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(table, digest)| (table, digest.as_str().unwrap()))
        .collect();
    let differing: Vec<&String> = want
        .iter()
        .filter(|(table, digest)| ours.get(*table).map(|d| d.as_str()) != Some(**digest))
        .map(|(table, _)| *table)
        .collect();
    assert!(
        ours.len() == want.len() && differing.is_empty(),
        "package tables differ from Python's: {differing:?}"
    );
    // Every other table: 0.4.1's database rebuilt from the base and the rows its run changed,
    // compared under the usual normalisation.
    let python = folder.join("python.sqlite3");
    std::fs::write(&python, gunzip("party_seed")).unwrap();
    installed_base::write_rows(&python, record["final_tables"].as_object().unwrap());
    let rules = sylvia_compare::diff::Rules::defaults();
    let dump = |path: &Path| {
        let mut dumped = sylvia_compare::dbdump::dump(path).unwrap();
        dumped["tables"].as_object_mut().unwrap().retain(|table, _| !is_package(table));
        sylvia_compare::diff::normalise(&dumped, &rules).unwrap()
    };
    let differences = sylvia_compare::diff::compare(&dump(&python), &dump(&database), 20);
    assert!(differences.is_empty(), "database differs from Python's: {differences:#?}");
}

/// One Interview answer on a Draft, returning the step the owner asks next.
async fn answer_step(
    handle: &StoreHandle,
    campaign_id: &str,
    session_id: &str,
    revision: i64,
    step: &str,
    answer: Json,
) -> String {
    let draft = guided::advance_guided_campaign_draft(
        handle,
        &bundled(),
        &guided::AdvanceAnswer {
            operation_id: &format!("{campaign_id}-{step}-{revision}"),
            campaign_id,
            builder_session_id: session_id,
            expected_construction_revision: revision,
            current_step: step,
            visible_answer: step,
            answer: &answer,
        },
    )
    .await
    .unwrap_or_else(|error| panic!("{step}: {error:?}"));
    draft.current_step
}

/// A No Ruleset answer in the structured shape asks for a Plan and a party; the 0.4.1 shape
/// keeps its five steps; and a 0.4.1 Draft moves onto the structured steps when its Ruleset step
/// is answered again in the new shape.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_structured_no_ruleset_interview_asks_for_a_plan_and_a_party() {
    let folder = work_folder("guided-no-ruleset-structured");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let draft = |operation: &'static str, session: &'static str| {
        guided::create_guided_campaign_draft(
            &handle,
            operation,
            "Lantern Road",
            session,
            "standin",
            "standin-model",
        )
    };

    let structured = draft("no-ruleset-structured", "session-structured").await.unwrap();
    let (id, session) = (structured.campaign_id.as_str(), structured.builder_session_id.as_str());
    let shape = json!({"candidate_id": null, "setup": "structured"});
    assert_eq!(answer_step(&handle, id, session, 0, "ruleset", shape.clone()).await, "plan");
    let open_story = json!({"plan_id": null, "plan_mode": "open_story"});
    assert_eq!(answer_step(&handle, id, session, 1, "plan", open_story).await, "name");
    assert_eq!(
        answer_step(&handle, id, session, 2, "name", json!({"display_name": "Lantern Road"})).await,
        "participants"
    );
    let party = json!({"player_character_id": null, "player_character": {"name": "Mara", "description": ""}, "companion_ids": []});
    assert_eq!(answer_step(&handle, id, session, 3, "participants", party).await, "boundaries_preferences");

    let legacy = draft("no-ruleset-legacy", "session-legacy").await.unwrap();
    let (id, session) = (legacy.campaign_id.as_str(), legacy.builder_session_id.as_str());
    assert_eq!(answer_step(&handle, id, session, 0, "ruleset", json!({"candidate_id": null})).await, "name");
    assert_eq!(
        answer_step(&handle, id, session, 1, "name", json!({"display_name": "Old Road"})).await,
        "boundaries_preferences"
    );
    // The resumed 0.4.1 Draft: its Ruleset step answered again in the structured shape.
    assert_eq!(answer_step(&handle, id, session, 2, "ruleset", shape).await, "plan");
    assert!(guided::is_structured_no_ruleset_draft(&handle, session).await.unwrap());

    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// A campaign still in its Interview has no rules saved with it yet. Its saved chat still loads, so nobody has
/// a level-up card and nothing fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_still_in_its_interview_has_no_level_up_cards() {
    use sylvia_app::authority::advancement::level_up_offers;
    let folder = work_folder("guided-interview-level-up-cards");
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip("seed")).unwrap();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let draft = guided::create_guided_campaign_draft(
        &handle,
        "interview-cards",
        "Lantern Road",
        "session-cards",
        "standin",
        "standin-model",
    )
    .await
    .unwrap();
    assert_eq!(level_up_offers(&handle, &draft.campaign_id).await.unwrap(), Vec::new());
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
