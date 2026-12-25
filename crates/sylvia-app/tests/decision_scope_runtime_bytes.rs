//! `decision_scope_declaration` reads its runtime from the owner's kept runtime bytes. For
//! every campaign of recorded databases, and one that does not exist:
//!
//! - the declaration is the one read straight from the package file, on the
//!   first read and again on later reads, and the same as `package_tool`'s kept bytes would give;
//! - after the first read the bytes are kept for that exact package identity, and later reads use
//!   that same allocation;
//! - a runtime blob that does not match its hash is refused on the first read.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::content_reads::decision_scope_declaration;
use sylvia_app::package_runtime::{
    package_model_decision_boundary, PackageRuntimeFailure, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH,
};
use sylvia_base::JsonMap;
use sylvia_domain::authority::{CampaignState, PackageRole};
use sylvia_store::{AuthorityStore, StoreResult};

const DATABASES: [&str; 5] = [
    "actor_decisions/final",
    "card_action/final",
    "player_reads/responses",
    "sequence_owner/final",
    "turn_reads/narrative",
];

fn database(name: &str, purpose: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/vectors/{name}.sqlite3.gz"));
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(&path).unwrap()).read_to_end(&mut bytes).unwrap();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("decision-scope-runtime-{purpose}-{}", name.replace('/', "-")));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("authority.sqlite3");
    std::fs::write(&file, bytes).unwrap();
    file
}

fn campaign_ids(file: &Path) -> Vec<String> {
    let connection = Connection::open(file).unwrap();
    let mut statement = connection.prepare("SELECT campaign_id FROM campaigns ORDER BY campaign_id").unwrap();
    let ids = statement.query_map([], |row| row.get::<_, String>(0)).unwrap().map(Result::unwrap).collect();
    ids
}

fn primary(state: &CampaignState) -> Option<(String, String, String)> {
    let entry = state.package_lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary)?;
    Some((entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned()))
}

/// The declaration from the runtime read straight from the package file.
fn read_from_the_file(store: &AuthorityStore, state: &CampaignState) -> StoreResult<Option<JsonMap>> {
    let Some((package_id, version, sha256)) = primary(state) else { return Ok(None) };
    let Some(bytes) = store.package_file_bytes(
        &package_id,
        &version,
        &sha256,
        PACKAGE_RUNTIME_PATH,
        PACKAGE_RUNTIME_BYTE_LIMIT as i64,
    )?
    else {
        return Ok(None);
    };
    match package_model_decision_boundary(&package_id, &bytes) {
        Ok(declared) => Ok(declared),
        Err(PackageRuntimeFailure::Rejected(_)) => {
            Err(sylvia_domain::DomainError::command_rejected("Ruleset decision boundary is invalid").into())
        }
        Err(PackageRuntimeFailure::Uncaught { class, message }) => {
            Err(sylvia_store::StoreError::Other(format!("{class}: {message}")))
        }
    }
}

/// An outcome as text, so a refusal compares by its message.
fn outcome(result: &StoreResult<Option<JsonMap>>) -> String {
    match result {
        Ok(declared) => format!("ok {}", serde_json::to_string(declared).unwrap()),
        Err(error) => format!("refused {error}"),
    }
}

fn kept(store: &AuthorityStore, package: &(String, String, String)) -> Option<Arc<Vec<u8>>> {
    store.tool_cache().with(|cache| cache.runtime_payload(package))
}

#[test]
fn a_declaration_from_the_kept_bytes_is_the_one_read_from_the_file() {
    let (mut campaigns, mut kept_reads, mut declared) = (0, 0, 0);
    let mut packages = std::collections::BTreeSet::new();
    for name in DATABASES {
        let file = database(name, "same");
        let store = AuthorityStore::open_for_application_owner(&file, None).unwrap();
        let mut ids = campaign_ids(&file);
        ids.push("campaign-never-recorded".to_owned());
        for campaign_id in &ids {
            let Ok(head) = store.campaign_head(campaign_id) else {
                assert_eq!(campaign_id, "campaign-never-recorded", "{name}: {campaign_id} has no head");
                continue;
            };
            campaigns += 1;
            let expected = outcome(&read_from_the_file(&store, &head.state));
            let first = decision_scope_declaration(&store, &head.state);
            assert_eq!(outcome(&first), expected, "{name}: {campaign_id}, first read");
            let Some(package) = primary(&head.state) else { continue };
            let Some(bytes) = kept(&store, &package) else {
                // Only a package without a runtime keeps nothing.
                assert_eq!(expected, "ok null", "{name}: {campaign_id} kept no runtime bytes");
                continue;
            };
            let again = decision_scope_declaration(&store, &head.state);
            assert_eq!(outcome(&again), expected, "{name}: {campaign_id}, later read");
            assert!(
                Arc::ptr_eq(&bytes, &kept(&store, &package).unwrap()),
                "{name}: {campaign_id}: a later read replaced the kept bytes"
            );
            kept_reads += 1;
            declared += usize::from(matches!(first, Ok(Some(_))));
            packages.insert(package);
        }
    }
    let counts =
        format!("{campaigns} campaigns, {kept_reads} from kept bytes, {declared} declaring, {packages:?}");
    println!("{counts}");
    assert!(campaigns >= 5 && kept_reads >= 3 && declared >= 1 && packages.len() >= 2, "{counts}");
}

#[test]
fn a_runtime_that_no_longer_matches_its_hash_is_refused_on_the_first_read() {
    let file = database("card_action/final", "corrupt");
    let store = AuthorityStore::open_for_application_owner(&file, None).unwrap();
    let campaign_id = campaign_ids(&file)
        .into_iter()
        .find(|id| store.campaign_head(id).is_ok_and(|head| primary(&head.state).is_some()))
        .expect("a campaign with a primary package");
    let head = store.campaign_head(&campaign_id).unwrap();
    let (package_id, version, sha256) = primary(&head.state).unwrap();
    {
        let connection = Connection::open(&file).unwrap();
        let blob: String = connection
            .query_row(
                "SELECT blob_sha256 FROM package_manifest_files \
                 WHERE package_id = ? AND version = ? AND content_sha256 = ? AND portable_path = ?",
                [&package_id, &version, &sha256, PACKAGE_RUNTIME_PATH],
                |row| row.get(0),
            )
            .unwrap();
        let changed = connection
            .execute(
                "UPDATE package_blob_chunks SET data = CAST(zeroblob(length(data)) AS BLOB) \
                 WHERE blob_sha256 = ? AND chunk_order = 0",
                [&blob],
            )
            .unwrap();
        assert_eq!(changed, 1);
    }
    let refused = outcome(&decision_scope_declaration(&store, &head.state));
    assert_eq!(refused, outcome(&read_from_the_file(&store, &head.state)));
    assert!(refused.contains("Exact package blob is corrupt"), "{refused}");
    assert!(kept(&store, &(package_id, version, sha256)).is_none(), "corrupt bytes were kept");
}
