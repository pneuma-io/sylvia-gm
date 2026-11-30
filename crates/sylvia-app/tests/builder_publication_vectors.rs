//! Compare `sylvia_app::authority::package_candidates::publish_builder_package_candidate` with
//! Python's `AuthorityOwner.publish_builder_package_candidate`, on the same sessions: each refusal
//! an owner can reach, an accepted standalone and campaign publication, a replay, and the final
//! rows of every table the run changed.
//!
//! Regenerate with `tests/vectors/generate_builder_publication_vectors.py` (needs the snapshot's
//! Python).

mod installed_base;

use std::path::Path;
use sylvia_base::{pyjson, Json};
use sylvia_store::{AuthorityStore, StoreError};

/// The generator's `failure`: class, message, code and diagnostics.
fn failure(error: &StoreError) -> Json {
    match error.rejection() {
        Some(coded) => serde_json::json!({
            "error": coded.error_type.unwrap_or("CommandRejected"),
            "message": coded.message,
            "code": coded.code,
            "diagnostics": coded.diagnostics,
        }),
        None => serde_json::json!({ "error": error.to_string() }),
    }
}

#[test]
fn builder_publication_matches_python() {
    let record = pyjson::loads(include_str!("vectors/builder_publication/vectors.json"))
        .expect("vector file is valid JSON");
    let folder = std::env::temp_dir().join(format!("sgbp-{}", std::process::id()));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert!(
            error.kind() == std::io::ErrorKind::NotFound,
            "cannot clear the old work folder {}: {error}",
            folder.display()
        );
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    installed_base::seed_copy(&database);
    installed_base::write_rows(&database, record["setup"].as_object().unwrap());
    let base = folder.join("base.sqlite3");
    std::fs::copy(&database, &base).unwrap();
    let archive = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/vectors/plan_snapshot_drafts/candidates/coin-rules.archive"),
    )
    .unwrap();
    let store = AuthorityStore::open_for_application_owner(&database, None).unwrap();
    let mut failures = Vec::new();
    for case in record["cases"].as_array().unwrap() {
        let got = match sylvia_app::authority::package_candidates::publish_builder_package_candidate(
            &store,
            case["session_id"].as_str().unwrap(),
            &archive,
            case["install_id"].as_str().unwrap(),
        ) {
            Ok(candidate) => serde_json::json!({"ok": [
                candidate.candidate_id(), candidate.install_id(), candidate.status().as_str(), candidate.closure_sha256(),
            ]}),
            Err(error) => failure(&error),
        };
        if let Some(difference) = sylvia_base::testing::json_difference(&got, &case["outcome"]) {
            failures.push(format!("{}: {difference}", case["name"]));
        }
    }
    drop(store);
    failures.extend(installed_base::changed_tables_differ(
        &database,
        &base,
        record["run"].as_object().unwrap(),
    ));
    let _ = std::fs::remove_dir_all(&folder);
    assert!(failures.is_empty(), "{} publication steps differ:\n{}", failures.len(), failures.join("\n"));
}
