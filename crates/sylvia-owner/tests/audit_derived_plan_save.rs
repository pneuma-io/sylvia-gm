//! Saving a reviewed campaign-local Derived Plan as a reusable sibling through the owner's
//! `save_reusable_campaign_plan`, against Python (lane 1 test audit,
//! `docs/rust-port/test-audit/lane-1.md`, gap W2: `tests/test_guided_campaign_draft.py`'s
//! `test_reviewed_guided_subflow_can_save_a_reusable_plan_without_rebinding_draft`).
//!
//! `tests/vectors/audit_derived_plan_save/audit_derived_plan_save.json`, written by
//! `generate_audit_derived_plan_save.py`, records Python's state and answers. This test makes the
//! same state through the same calls: a guided draft answered through its boundaries, a
//! customization subflow whose child holds the publish and completion evidence, the campaign-local
//! Plan files (checked against Python's SHA-256), and the subflow used. Then it dispatches the
//! four saves (a stale revision, the save, its repeat, a missing title) and compares each answer,
//! the draft left unchanged, and every saved library file.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::guided::{
    advance_guided_campaign_draft, create_guided_campaign_draft, return_guided_creation_subflow,
    start_guided_creation_subflow, AdvanceAnswer, CreationSubflowReturn, CreationSubflowStart,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::session::SessionMessageKind;
use sylvia_owner::dispatch::{dispatch, DispatchContext, Failure};
use sylvia_store::{AuthorityStore, StoreHandle};

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The content 0.4.1 shipped (`tests/fixtures/shipped-0.4.1`), which Python's vectors were
/// recorded on; the live tree moves on with each package bump.
fn shipped_0_4_1() -> PathBuf {
    repository().join("tests/fixtures/shipped-0.4.1")
}

/// Every file under `root`, by its `/`-joined relative path, with its SHA-256, sorted.
fn files(root: &Path) -> Vec<Json> {
    fn walk(folder: &Path, root: &Path, found: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, root, found);
            } else {
                let relative: Vec<String> = path
                    .strip_prefix(root)
                    .unwrap()
                    .components()
                    .map(|part| part.as_os_str().to_string_lossy().into_owned())
                    .collect();
                found.push((relative.join("/"), sha256_hex(std::fs::read(&path).unwrap())));
            }
        }
    }
    let mut found = Vec::new();
    walk(root, root, &mut found);
    found.sort();
    found.into_iter().map(|(path, digest)| json!([path, digest])).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_used_customization_saves_a_reusable_sibling_as_pythons_owner() {
    let record: Json = serde_json::from_str(
        &std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/vectors/audit_derived_plan_save/audit_derived_plan_save.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let storage = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-derived-plan-save");
    let _ = std::fs::remove_dir_all(&storage);
    std::fs::create_dir_all(&storage).unwrap();
    let database = storage.join(record["database"].as_str().unwrap());
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&shipped_0_4_1())));

    // The test's state, made as Python makes it.
    let draft = create_guided_campaign_draft(
        &store,
        "create-guided-save-reusable",
        "Derived Rift",
        "session-guided-save-reusable",
        "test.provider",
        "test.model",
    )
    .await
    .unwrap();
    assert_eq!(json!(draft.campaign_id), record["campaign_id"]);
    let answers = [
        ("ruleset", "D&D 5e SRD 5.2.1", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
        ("setting", "Severed Lands", json!({"setting_id": "pneuma.severed-lands"})),
        ("plan", "The Rift Awakening", json!({"plan_id": "the-rift-awakening"})),
        ("name", "Derived Rift", json!({"display_name": "Derived Rift"})),
        ("participants", "Mara; 0 companions", json!({"archetype_id": "mara", "companion_ids": []})),
        (
            "boundaries_preferences",
            "Boundaries: None; Preferences: More mystery",
            json!({"boundaries": "", "preferences": "More mystery"}),
        ),
    ];
    let mut revision = 0;
    for (ordinal, (step, visible, answer)) in answers.iter().enumerate() {
        revision = advance_guided_campaign_draft(
            &store,
            &bundled,
            &AdvanceAnswer {
                operation_id: &format!("guided-save-answer-{ordinal}"),
                campaign_id: &draft.campaign_id,
                builder_session_id: &draft.builder_session_id,
                expected_construction_revision: revision,
                current_step: step,
                visible_answer: visible,
                answer,
            },
        )
        .await
        .unwrap()
        .construction_revision;
    }
    let subflow = start_guided_creation_subflow(
        &store,
        &bundled,
        &CreationSubflowStart {
            operation_id: "guided-save-customize",
            campaign_id: &draft.campaign_id,
            parent_session_id: &draft.builder_session_id,
            expected_construction_revision: revision,
            purpose: "campaign_customization",
            visible_answer: "Add more mystery",
            child_session_id: "session-guided-save-customize",
            trigger_message_id: None,
        },
    )
    .await
    .unwrap();
    let source = bundled.bundled_rift_campaign_plan().unwrap();
    let campaign_root = storage.join("campaigns").join(&draft.campaign_id);
    std::fs::create_dir_all(&campaign_root).unwrap();
    std::fs::write(
        campaign_root.join("campaign-plan.json"),
        canonical_json_bytes(&Json::Object(source.payload)),
    )
    .unwrap();
    std::fs::write(
        campaign_root.join("campaign-plan.md"),
        format!("{}\n\n## Player customization brief\n\nMira's private mystery.\n", source.readable_markdown),
    )
    .unwrap();
    assert_eq!(Json::Array(files(&storage.join("campaigns"))), record["plan_files"], "the same Plan files");
    for (message_id, content) in [
        (
            "guided-save-plan-ready",
            json!({"tool_name": "publish_campaign_plan",
                   "result": {"success": true, "status": "ready", "artifact_id": "derived"}}),
        ),
        (
            "guided-save-semantic-ready",
            json!({"tool_name": "complete_creation_subflow",
                   "result": {"success": true, "status": "ready", "summary": "The mystery-focused Plan is ready.",
                              "boundary_conflicts": []}}),
        ),
    ] {
        store
            .append_agent_message(
                &subflow.child_session_id,
                message_id,
                SessionMessageKind::Evidence,
                content.as_object().unwrap(),
            )
            .await
            .unwrap();
    }
    let returned = return_guided_creation_subflow(
        &store,
        &CreationSubflowReturn {
            operation_id: "guided-save-use-customize",
            campaign_id: &draft.campaign_id,
            parent_session_id: &draft.builder_session_id,
            child_session_id: &subflow.child_session_id,
            expected_construction_revision: subflow.construction_revision,
            use_result: true,
        },
    )
    .await
    .unwrap();
    assert_eq!(json!(returned.construction_revision), record["revision"]);

    // The four saves through the owner's dispatch.
    let context = DispatchContext {
        owner_id: record["owner_id"].as_str().unwrap().to_owned(),
        storage_root: storage.clone(),
        handshake_verified: true,
        method: String::new(),
        gm_system_prompt: None,
        leases: sylvia_owner::leases::Leases::with_defaults(store.clone()),
        store: store.clone(),
        providers: None,
        session_loop: None,
        campaign_loop: None,
        bundled: Arc::clone(&bundled),
        record_provider_warning: Arc::new(|_: &str| {}),
    };
    let before = format!(
        "{:?}",
        sylvia_app::authority::snapshots::snapshot(&store, &draft.campaign_id).await.unwrap()
    );
    let mut failures = Vec::new();
    for (index, run) in record["runs"].as_array().unwrap().iter().enumerate() {
        let params: JsonMap = run["params"].as_object().unwrap().clone();
        let got = match dispatch(&context, "save_reusable_campaign_plan", &params).await {
            Ok(value) => json!({"ok": value}),
            Err(Failure::Rejected(error)) => {
                json!({"error": error.error_type.unwrap_or("CommandRejected"), "code": error.code, "message": error.message})
            }
            Err(other) => json!({"error": format!("{other:?}")}),
        };
        if got != run["outcome"] {
            failures.push(format!("save #{index}: Python {}, Rust {got}", run["outcome"]));
        }
    }
    let after = format!(
        "{:?}",
        sylvia_app::authority::snapshots::snapshot(&store, &draft.campaign_id).await.unwrap()
    );
    assert_eq!(before == after, record["draft_unchanged"] == true, "the draft is not rebound");
    let library = Json::Array(files(&storage.join("campaign-plans")));
    if library != record["library_files"] {
        failures.push(format!("library: Python {}, Rust {library}", record["library_files"]));
    }
    let private = std::fs::read_dir(storage.join("campaign-plans")).unwrap().any(|entry| {
        std::fs::read_dir(entry.unwrap().path()).unwrap().any(|file| {
            String::from_utf8_lossy(&std::fs::read(file.unwrap().path()).unwrap()).contains("private mystery")
        })
    });
    assert_eq!(private, record["private_in_library"] == true, "the private brief stays out of the library");
    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&storage);
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}
