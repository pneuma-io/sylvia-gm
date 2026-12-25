//! A repair of what is saved against the rules it is saved for (`docs/design/campaign-repair.md`
//! section 4, "Check this copy"): a rules update refuses the campaign, the repair names what
//! doesn't fit, and once it is applied the campaign takes that update. The campaigns are the
//! rules-update vectors' saved ones, whose packages and snapshots are really installed.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use serde_json::{json, Value};
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, preview_campaign_rules_update, RulesUpdateAdoption,
};
use sylvia_app::campaign_repair::{CheckStage, RepairCheck, RepairProblem};
use sylvia_app::campaign_repair_apply::{apply_campaign_repair, write_proposal, RepairProposal};
use sylvia_app::campaign_repair_sessions::{
    check_open_repair, check_scratch, repair_folder, start_campaign_repair, workspace, RepairEntry,
    RepairRecord,
};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

/// A profile whose database is the vector `base`, damaged before Sylvia opens it.
struct Profile {
    root: PathBuf,
    store: Option<(StoreHandle, StoreThread)>,
    campaign_id: String,
}

impl Profile {
    fn new(name: &str, base: &str, campaign_id: &str, damage: impl FnOnce(&Connection)) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("repair-update").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let vector =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors").join(base).join("base.sqlite3.gz");
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(vector).unwrap()).read_to_end(&mut bytes).unwrap();
        let database = root.join("authority.sqlite3");
        std::fs::write(&database, bytes).unwrap();
        damage(&Connection::open(&database).unwrap());
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        Self { root, store: Some((store, thread)), campaign_id: campaign_id.to_owned() }
    }

    fn store(&self) -> &StoreHandle {
        &self.store.as_ref().unwrap().0
    }

    async fn start(&self, entry: RepairEntry) -> RepairRecord {
        let store = self.store();
        start_campaign_repair(store, &self.root, &self.campaign_id, entry, "operation", "fixture", "model")
            .await
            .unwrap()
    }

    async fn check(&self, record: &RepairRecord, entry: &RepairEntry) -> RepairCheck {
        check_open_repair(
            self.store(),
            entry,
            &workspace(&self.root, &record.session_id),
            &repair_folder(&self.root, &self.campaign_id, &record.repair_id),
            &check_scratch(&self.root, &record.repair_id, "chat"),
        )
        .await
        .unwrap()
    }

    /// Replace the first `from` in a table of the repair copy, as Builder would.
    fn mend(&self, record: &RepairRecord, table: &str, from: &str, to: &str) {
        let path = workspace(&self.root, &record.session_id).join("authority").join(format!("{table}.jsonl"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains(from), "{table} has no {from:?}:\n{text}");
        std::fs::write(&path, text.replacen(from, to, 1)).unwrap();
    }

    async fn apply(&self, record: &RepairRecord, check: RepairCheck) {
        assert!(check.passes(), "{check:#?}");
        let proposal =
            RepairProposal { summary: "Mended".into(), archive_sha256: check.archive_sha256.unwrap() };
        let folder = repair_folder(&self.root, &self.campaign_id, &record.repair_id);
        write_proposal(&folder, &proposal).unwrap();
        apply_campaign_repair(self.store(), &self.root, &self.campaign_id).await.unwrap();
    }

    async fn preview(&self, candidate_id: &str) -> Value {
        preview_campaign_rules_update(self.store(), &self.campaign_id, candidate_id).await.unwrap().into()
    }

    /// Take the previewed update.
    async fn adopt(&self, candidate_id: &str) {
        let preview = self.preview(candidate_id).await;
        assert_eq!(preview["conflicts"], json!([]), "{preview:#}");
        let adoption = RulesUpdateAdoption {
            campaign_id: &self.campaign_id,
            candidate_id,
            activation_id: "adopt-after-repair",
            expected_revision: preview["expected_revision"].as_i64().unwrap(),
            expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
            confirmation: preview["confirmation"].as_str().unwrap(),
        };
        adopt_campaign_rules_update(self.store(), &adoption).await.unwrap();
    }

    async fn state(&self) -> sylvia_base::JsonMap {
        let snapshot = sylvia_app::authority::snapshots::snapshot(self.store(), &self.campaign_id).await;
        snapshot.unwrap().state.state
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if let Some((store, thread)) = self.store.take() {
            drop(store);
            thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// A problem's file, and the column and path in it.
fn place(problem: &RepairProblem) -> (&str, Option<&str>, Option<&str>) {
    let location = problem.location.as_ref().unwrap_or_else(|| panic!("no place: {problem:#?}"));
    (location.file.as_str(), location.column.as_deref(), location.path.as_deref())
}

/// The next rules declare the counter a number, and this campaign saved text there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_a_rules_update_refused_is_repaired_and_takes_it() {
    let update = "candidate-new";
    let profile = Profile::new("refused", "rules_update/unsafe", "unsafe", |_| {});
    let refused = profile.preview(update).await;
    assert_eq!(refused["compatible"], false, "{refused:#}");

    let entry = RepairEntry::RulesUpdate { snapshot: update.into() };
    let record = profile.start(entry.clone()).await;
    let check = profile.check(&record, &entry).await;
    let [problem] = check.problems.as_slice() else { panic!("one problem: {check:#?}") };
    assert_eq!((problem.stage, problem.code.as_str()), (CheckStage::Update, "repair_update_conflict"));
    assert_eq!(place(problem), ("authority/campaign_state.jsonl", Some("value_json"), Some("$")));
    assert_eq!(check.stages.last(), Some(&CheckStage::Update));
    // The rules it has now accept it, so only the update makes it a problem.
    let menu = RepairEntry::Menu { description: "The counter looks odd".into() };
    assert!(profile.check(&record, &menu).await.passes());
    // An update deleted since can't be taken, so it doesn't hold the repair up.
    let gone = RepairEntry::RulesUpdate { snapshot: "candidate-gone".into() };
    assert!(profile.check(&record, &gone).await.passes());

    profile.mend(
        &record,
        "campaign_state",
        r#""value_json":"\"invalid saved type\"""#,
        r#""value_json":"3""#,
    );
    profile.apply(&record, profile.check(&record, &entry).await).await;
    profile.adopt(update).await;
    assert_eq!(profile.state().await["example.panel-rules.counter"], 3);
}

/// Damage the campaign's own Ruleset refuses, in a character and in a rules value, is named at
/// each one's row together, and the mended campaign takes the update.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_character_and_rules_value_are_both_named_and_mended() {
    let update = "candidate-startup-current";
    let base = "audit_rules_update/published-lite-0.3.28";
    let profile = Profile::new("damaged", base, "casting", |database| {
        for (table, column, from, to) in [
            ("participants", "data_json", r#""wisdom":17"#, r#""wisdom":"seventeen""#),
            ("campaign_state", "value_json", r#""maximum_level":1"#, r#""maximum_level":"one""#),
        ] {
            let sql = format!(
                "UPDATE {table} SET {column} = replace({column}, ?1, ?2) WHERE instr({column}, ?1) > 0"
            );
            assert_eq!(database.execute(&sql, [from, to]).unwrap(), 1, "{table}");
        }
    });
    let entry = RepairEntry::RulesUpdate { snapshot: update.into() };
    let record = profile.start(entry.clone()).await;
    let check = profile.check(&record, &entry).await;
    let [character, value] = check.problems.as_slice() else { panic!("two problems: {check:#?}") };
    for problem in [character, value] {
        assert_eq!(
            (problem.stage, problem.code.as_str()),
            (CheckStage::Open, "repair_saved_data_invalid"),
            "{problem:#?}"
        );
    }
    assert_eq!(place(character), ("authority/participants.jsonl", Some("data_json"), None));
    assert!(character.message.contains("wisdom"), "it says what is wrong: {}", character.message);
    assert_eq!(
        place(value),
        ("authority/campaign_state.jsonl", Some("value_json"), Some("$.advancement.maximum_level"))
    );

    profile.mend(&record, "participants", r#"\"wisdom\":\"seventeen\""#, r#"\"wisdom\":17"#);
    profile.mend(&record, "campaign_state", r#"\"maximum_level\":\"one\""#, r#"\"maximum_level\":1"#);
    profile.apply(&record, profile.check(&record, &entry).await).await;
    profile.adopt(update).await;
}

/// The check asks nothing of a healthy campaign: the published starter saves pass as they are,
/// for the rules they have and for the next.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn healthy_published_campaigns_pass_the_check() {
    for (base, update) in [
        (
            "published-alpha4",
            "candidate-bundled-update-b5c6109ba9933374241cbc80b37e618629ebe2367feaa09beafdd36eb01c1e88",
        ),
        ("published-lite-0.3.28", "candidate-startup-current"),
    ] {
        let vector = format!("audit_rules_update/{base}");
        let profile = Profile::new(&format!("healthy-{base}"), &vector, "casting", |_| {});
        let entry = RepairEntry::RulesUpdate { snapshot: update.into() };
        let record = profile.start(entry.clone()).await;
        let check = profile.check(&record, &entry).await;
        assert!(check.passes(), "{base}: {check:#?}");
    }
}
