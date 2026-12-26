//! One damaged campaign never keeps the others from being played (`docs/design/campaign-repair.md`
//! section 3, "Sylvia refusing to start"): Sylvia starts with it put to one side, listed and named,
//! and the player can keep a copy of it or delete it. The profile is the recovery
//! vectors' `fresh`: three campaigns, two of them on one installed package.

use flate2::read::GzDecoder;
use rusqlite::types::Value;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::lifecycle::{purge_campaign, rename_campaign, trash_campaign};
use sylvia_app::authority::portable::export_package_candidate_on;
use sylvia_app::package_library::install_package_archive;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::authority::DAMAGED_AVAILABILITY;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult, StoreThread};

const STORY: &str = "campaign-story";
const CLOCKWORK: &str = "campaign-clockwork";
const BETA: &str = "campaign-b";
const PACKAGE: &str = "synthetic.actions";

/// One way a campaign's saved rows can be damaged: its name and the statements that do it.
const DAMAGE: &[(&str, &str)] = &[
    ("state-cut-off", "UPDATE campaign_state SET value_json = '{\"total\":' WHERE campaign_id = 'campaign-story'"),
    ("turn-lost", "DELETE FROM turns WHERE campaign_id = 'campaign-story' AND turn_id = 'turn-build'"),
    ("message-cut-off", "UPDATE agent_session_messages SET content_json = '{' WHERE session_id = 'dm-1' AND sequence = 1"),
    ("message-not-text", "UPDATE agent_session_messages SET content_json = CAST(X'7BFFFE7D' AS TEXT) WHERE session_id = 'dm-1' AND sequence = 1"),
    ("revision-lost", "UPDATE campaigns SET revision = 'eight' WHERE campaign_id = 'campaign-story'"),
    ("status-lost", "UPDATE campaigns SET lifecycle = 'act' WHERE campaign_id = 'campaign-story'"),
    ("lock-lost", "DELETE FROM campaign_locks WHERE campaign_id = 'campaign-story'"),
    ("lock-other-package", "UPDATE campaign_lock_memberships SET content_sha256 = replace(content_sha256, '5', '6') WHERE lock_id IN (SELECT lock_id FROM campaign_locks WHERE campaign_id = 'campaign-story')"),
    ("plan-changed", "UPDATE campaign_plans SET content_json = '{}' WHERE campaign_id = 'campaign-story'"),
    ("continuity-changed", "UPDATE campaign_continuity_records SET payload_json = '[' WHERE campaign_id = 'campaign-story'"),
    ("action-changed", "UPDATE actions SET result_json = 'nothing' WHERE campaign_id = 'campaign-story'"),
    ("event-lost", "DELETE FROM canonical_events WHERE campaign_id = 'campaign-story' AND sequence = 3"),
    ("session-lost", "DELETE FROM agent_sessions WHERE session_id = 'dm-1'"),
    ("handoff-lost", "UPDATE builder_dm_handoffs SET plan_id = 'plan-nowhere' WHERE campaign_id = 'campaign-story'"),
];

struct Profile {
    root: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
}

impl Profile {
    /// The recorded profile with `sql` done to it, not opened yet.
    fn damaged(name: &str, sql: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("damaged-campaigns").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let profile = Self { root, store: None };
        let vector = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/recovery/fresh.sqlite3.gz");
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(vector).unwrap()).read_to_end(&mut bytes).unwrap();
        std::fs::write(profile.path(), bytes).unwrap();
        profile.damage(sql);
        profile
    }

    fn path(&self) -> PathBuf {
        self.root.join("authority.sqlite3")
    }

    /// Change saved rows past Sylvia, in ways Sylvia never does.
    fn damage(&self, sql: &str) {
        let connection = Connection::open(self.path()).unwrap();
        connection.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON").unwrap();
        connection.execute_batch(sql).unwrap();
    }

    fn open(&mut self) -> StoreResult<()> {
        let path = self.path();
        self.store =
            Some(StoreHandle::spawn(move || AuthorityStore::open_setting_damaged_aside(&path, None))?);
        Ok(())
    }

    fn opened(name: &str, sql: &str) -> Self {
        let mut profile = Self::damaged(name, sql);
        profile.open().unwrap_or_else(|error| panic!("{name}: Sylvia didn't start: {error:?}"));
        profile
    }

    fn close(&mut self) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    fn set_aside(&self) -> Vec<String> {
        let set_aside = self.store().set_aside();
        set_aside.campaigns().iter().map(|damaged| damaged.campaign_id.clone()).collect()
    }

    /// The campaign list as it is shown: each campaign's id and whether it is damaged.
    async fn listed(&self) -> Vec<(String, bool)> {
        let entries = self.store().call(|store| store.campaign_index_entries()).await.unwrap();
        let mut listed: Vec<_> = entries
            .into_iter()
            .map(|entry| (entry.campaign_id, entry.availability == DAMAGED_AVAILABILITY))
            .collect();
        listed.sort();
        listed
    }

    /// `campaign_id` opens, takes a change and keeps it.
    async fn plays(&self, campaign_id: &str) {
        let before = sylvia_app::authority::snapshots::snapshot(self.store(), campaign_id).await.unwrap();
        let revision = before.state.revision;
        let operation = format!("operation-rename-{campaign_id}-{revision}");
        rename_campaign(self.store(), &operation, campaign_id, "Played on", revision).await.unwrap();
        if campaign_id == CLOCKWORK {
            let content = serde_json::from_value(serde_json::json!({"text": "I wind the clock."})).unwrap();
            self.store()
                .append_agent_message("dm-clockwork", &operation, SessionMessageKind::User, &content)
                .await
                .unwrap();
        }
        let after = sylvia_app::authority::snapshots::snapshot(self.store(), campaign_id).await.unwrap();
        assert_eq!(after.state.revision, revision + 1, "{campaign_id}");
    }

    async fn delete(&self, campaign_id: &str) -> StoreResult<()> {
        let confirmation = format!("permanently purge {campaign_id}");
        let operation = format!("operation-delete-{campaign_id}");
        purge_campaign(self.store(), &operation, campaign_id, 0, &confirmation, None, None).await.map(drop)
    }

    /// Every row of `tables`, exactly as it is saved.
    fn rows(&self, tables: &[&str]) -> Vec<Vec<Value>> {
        let connection = Connection::open(self.path()).unwrap();
        let mut found = Vec::new();
        for table in tables {
            let mut statement =
                connection.prepare(&format!("SELECT * FROM \"{table}\" ORDER BY rowid")).unwrap();
            let width = statement.column_count();
            let mut rows = statement.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                found.push(
                    (0..width)
                        .map(|index| match row.get_ref(index).unwrap() {
                            // Bytes that aren't text are compared too.
                            rusqlite::types::ValueRef::Text(bytes) => Value::Blob(bytes.to_vec()),
                            other => Value::try_from(other).unwrap(),
                        })
                        .collect(),
                );
            }
        }
        found
    }

    /// The installed package as a file a player could import.
    async fn package_archive(&self) -> Vec<u8> {
        self.store()
            .call(|store| {
                let candidate = store.package_candidates()?.remove(0);
                let mut archive = Vec::new();
                export_package_candidate_on(store, candidate.candidate_id(), &mut archive)?;
                Ok(archive)
            })
            .await
            .unwrap()
    }

    async fn import(&self, archive: Vec<u8>, install_id: &'static str) {
        self.store()
            .call(move |store| install_package_archive(&*store, &archive, install_id).map(drop))
            .await
            .unwrap();
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        self.close();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

const CAMPAIGN_ROWS: &[&str] =
    &["campaigns", "campaign_state", "turns", "agent_session_messages", "canonical_events"];

/// For every kind of damage: Sylvia starts, the campaign is listed as damaged and nothing it holds
/// has changed, the others play, and it can be deleted, after which nothing is damaged.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_damaged_campaign_is_put_to_one_side_and_can_be_deleted() {
    for (name, sql) in DAMAGE {
        let mut profile = Profile::damaged(name, sql);
        let saved = profile.rows(CAMPAIGN_ROWS);
        profile.open().unwrap_or_else(|error| panic!("{name}: Sylvia didn't start: {error:?}"));
        assert_eq!(profile.set_aside(), [STORY], "{name}");
        assert_eq!(
            profile.listed().await,
            [(BETA.to_owned(), false), (CLOCKWORK.to_owned(), false), (STORY.to_owned(), true)],
            "{name}"
        );
        assert_eq!(profile.rows(CAMPAIGN_ROWS), saved, "{name}: starting changed what is saved");
        profile.plays(CLOCKWORK).await;
        profile.plays(BETA).await;

        profile.delete(STORY).await.unwrap_or_else(|error| panic!("{name}: not deleted: {error:?}"));
        assert!(profile.set_aside().is_empty(), "{name}");
        assert_eq!(profile.listed().await.len(), 2, "{name}");
        profile.close();
        profile.open().unwrap_or_else(|error| panic!("{name}: Sylvia didn't start again: {error:?}"));
        assert!(profile.set_aside().is_empty(), "{name}");
        profile.plays(CLOCKWORK).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_damaged_campaigns_are_both_put_to_one_side() {
    let profile = Profile::opened(
        "two",
        "UPDATE campaign_state SET value_json = '{' WHERE campaign_id = 'campaign-story'; \
         UPDATE turns SET status = 'nearly' WHERE campaign_id = 'campaign-b'",
    );
    assert_eq!(profile.set_aside(), [BETA, STORY]);
    profile.plays(CLOCKWORK).await;
    // Deleting one leaves the other as it is.
    profile.delete(BETA).await.unwrap();
    assert_eq!(profile.set_aside(), [STORY]);
    profile.plays(CLOCKWORK).await;
}

/// Damage no campaign, package or import holds still refuses the start, with the refusal it had.
#[test]
fn damage_that_belongs_to_no_campaign_still_refuses_the_start() {
    let mut profile = Profile::damaged(
        "shared",
        "UPDATE campaign_operations SET semantic_payload_sha256 = 'nothing' WHERE campaign_id = 'campaign-workshop'",
    );
    let refused = profile.open().unwrap_err().at_startup();
    assert_eq!(refused.code, "schema_identity_mismatch");
}

/// "Back up all data" succeeds with a damaged campaign inside, its rows as they are, and names it.
/// Restored into an empty profile, the healthy campaigns play and the damaged one is put to one side
/// again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backup_holds_the_damaged_campaign_and_restores() {
    let mut profile = Profile::opened(
        "backup",
        "UPDATE campaign_state SET value_json = '{' WHERE campaign_id = 'campaign-story'",
    );
    let backups = profile.root.join("backups");
    std::fs::create_dir_all(&backups).unwrap();
    let target = backups.join("all.sqlite3");
    let written = target.clone();
    let named = profile.store().call(move |store| store.backup_database(&written)).await.unwrap();
    assert_eq!(named.campaigns().len(), 1);
    assert_eq!(named.campaigns()[0].campaign_id, STORY);
    let saved = profile.rows(CAMPAIGN_ROWS);

    let mut restored = Profile::damaged("backup-restored", "");
    std::fs::copy(&target, restored.path()).unwrap();
    assert_eq!(restored.rows(CAMPAIGN_ROWS), saved, "the backup holds every row as it is");
    restored.open().unwrap();
    assert_eq!(restored.set_aside(), [STORY]);
    restored.plays(CLOCKWORK).await;
    restored.plays(BETA).await;
    profile.close();
}

/// A player keeps a copy of the damaged campaign: a file of its own, without the providers' private
/// records unless they were asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_campaign_can_be_kept_as_a_file() {
    let profile = Profile::opened(
        "kept",
        "UPDATE campaign_state SET value_json = '{' WHERE campaign_id = 'campaign-story'",
    );
    for include_private in [false, true] {
        let target = profile.root.join(format!("kept-{include_private}.sylvia-gm-campaign"));
        sylvia_app::authority::portable::export_campaign_exact(
            profile.store(),
            STORY,
            &target,
            include_private,
        )
        .await
        .unwrap();
        let file = std::fs::File::open(&target).unwrap();
        let zip = sylvia_domain::package_archive::zipfile::ZipArchive::open_file(&file).unwrap();
        let private = zip.infos().iter().any(|info| info.filename == "provider-private.jsonl");
        assert_eq!(private, include_private);
    }
}

/// A damaged package: the campaigns that use it are put to one side with the package named, the
/// others play, and importing the same package again brings every campaign back.
async fn a_package_is_imported_again(name: &str, sql: &str) {
    let archive = Profile::opened(&format!("{name}-healthy"), "").package_archive().await;
    let mut profile = Profile::opened(name, sql);
    assert_eq!(profile.set_aside(), [CLOCKWORK, STORY], "{name}");
    let set_aside = profile.store().set_aside();
    for damaged in set_aside.campaigns() {
        let named: Vec<_> = damaged.packages.iter().map(|package| package.package_id.as_str()).collect();
        assert_eq!(named, [PACKAGE], "{name}: {damaged:?}");
    }
    profile.plays(BETA).await;
    let candidates = profile.store().call(|store| store.package_candidates()).await.unwrap();
    assert!(candidates.is_empty(), "{name}: the damaged package isn't offered for a new campaign");

    profile.import(archive, "install-again").await;
    assert!(profile.set_aside().is_empty(), "{name}: {:?}", profile.store().set_aside());
    profile.plays(CLOCKWORK).await;
    profile.plays(STORY).await;
    profile.close();
    profile.open().unwrap();
    assert!(profile.set_aside().is_empty(), "{name}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_package_is_imported_again() {
    a_package_is_imported_again("package-file", "UPDATE package_blob_chunks SET data = X'00'").await;
    a_package_is_imported_again("package-facts", "UPDATE package_manifests SET canonical_json = '{'").await;
    a_package_is_imported_again(
        "package-file-lost",
        "DELETE FROM package_blob_chunks; DELETE FROM package_blobs",
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_missing_package_is_imported_again() {
    a_package_is_imported_again("package-lost", PACKAGE_LOST).await;
}

const PACKAGE_LOST: &str = "DELETE FROM packages WHERE package_id = 'synthetic.actions'; \
     DELETE FROM package_manifests; DELETE FROM package_manifest_files; DELETE FROM package_capabilities; \
     DELETE FROM package_tools; DELETE FROM package_blob_chunks; DELETE FROM package_blobs";

/// With the import itself gone too, only the campaign that names it can't be put right by importing
/// the package again: it isn't told so, and can still be deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_whose_import_is_gone_is_not_told_to_import_it_again() {
    let archive = Profile::opened("import-lost-healthy", "").package_archive().await;
    let import_lost = "DELETE FROM package_candidate_memberships; DELETE FROM package_candidates; \
        DELETE FROM package_staging_chunks; DELETE FROM package_staging";
    let profile = Profile::opened("import-lost", &format!("{PACKAGE_LOST}; {import_lost}"));
    let told: Vec<_> = profile
        .store()
        .set_aside()
        .campaigns()
        .iter()
        .map(|damaged| (damaged.campaign_id.clone(), damaged.packages.len()))
        .collect();
    assert_eq!(told, [(CLOCKWORK.to_owned(), 1), (STORY.to_owned(), 0)]);
    profile.import(archive, "install-again").await;
    assert_eq!(profile.set_aside(), [STORY]);
    profile.plays(CLOCKWORK).await;
    profile.delete(STORY).await.unwrap();
    assert!(profile.set_aside().is_empty());
}

/// An import that lost only its own row leaves the rest of it behind. The campaign that names it is
/// put to one side, and deleting it takes what was left along.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_is_left_of_a_lost_import_goes_with_the_last_damaged_campaign() {
    let mut profile = Profile::opened("import-row-lost", "DELETE FROM package_staging");
    assert_eq!(profile.set_aside(), [STORY]);
    profile.plays(CLOCKWORK).await;
    profile.delete(STORY).await.unwrap();
    assert!(profile.rows(&["package_candidates", "package_staging_chunks"]).is_empty());
    profile.close();
    profile.open().unwrap();
    assert!(profile.set_aside().is_empty());
    profile.plays(CLOCKWORK).await;
}

/// What is left of an import no campaign names damages no campaign, and a healthy one can still be
/// deleted.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healthy_campaign_can_be_deleted_beside_what_is_left_of_a_lost_import() {
    let profile = Profile::opened(
        "import-left-over",
        "INSERT INTO package_staging_chunks SELECT 'import-gone', file_order, chunk_order, package_id, \
         version, content_sha256, portable_path, chunk_sha256, data FROM package_staging_chunks; \
         INSERT INTO package_candidates SELECT 'candidate-gone', 'import-gone', status, closure_sha256, \
         report_json FROM package_candidates; \
         INSERT INTO package_candidate_memberships SELECT 'candidate-gone', closure_order, package_id, \
         version, content_sha256 FROM package_candidate_memberships",
    );
    assert!(profile.set_aside().is_empty());
    let revision =
        trash_campaign(profile.store(), "operation-trash-b", BETA, 0, None).await.unwrap().resulting_revision;
    let confirmation = format!("permanently purge {BETA}");
    purge_campaign(profile.store(), "operation-delete-b", BETA, revision, &confirmation, None, None)
        .await
        .unwrap();
    assert_eq!(profile.listed().await, [(CLOCKWORK.to_owned(), false), (STORY.to_owned(), false)]);
    assert_eq!(profile.rows(&["package_candidates"]).len(), 1);
    profile.plays(STORY).await;
}

/// The files of packages stay while any campaign is damaged: its own list of those it needs can't be
/// relied on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_package_file_is_removed_while_a_campaign_is_damaged() {
    let profile = Profile::opened(
        "files",
        "UPDATE campaign_state SET value_json = '{' WHERE campaign_id = 'campaign-story'; \
             UPDATE turns SET status = 'nearly' WHERE campaign_id = 'campaign-clockwork'",
    );
    let files = profile.rows(&["package_blobs", "package_blob_chunks"]);
    assert!(!files.is_empty());
    profile.delete(CLOCKWORK).await.unwrap();
    assert_eq!(profile.set_aside(), [STORY]);
    assert_eq!(profile.rows(&["package_blobs", "package_blob_chunks"]), files);
}

/// A profile from an older Sylvia is upgraded with its damaged campaign put to one side.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_campaign_from_an_older_sylvia_is_put_to_one_side() {
    let mut profile = Profile::damaged("older", "");
    let vector = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sylvia-store/tests/vectors/interview_upgrade/v9.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(vector).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(profile.path(), bytes).unwrap();
    profile
        .damage("UPDATE agent_session_messages SET content_json = '{'; UPDATE turns SET status = 'nearly'");
    profile.open().unwrap();
    assert_eq!(profile.set_aside().len(), 1);
    assert!(profile.listed().await.iter().all(|(_, damaged)| *damaged));
    let campaign_id = profile.set_aside().remove(0);
    profile.delete(&campaign_id).await.unwrap();
    assert!(profile.listed().await.is_empty());
}
