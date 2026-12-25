//! The owner with a damaged campaign in the profile (`docs/design/campaign-repair.md` section 3,
//! "Sylvia refusing to start"): every command for it is refused with the card's own words but the
//! ones that repair, keep or delete it, the rest goes on, and a damaged rules file Sylvia ships is
//! put back from the installation at start-up.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::{b64, Json};
use sylvia_owner::damaged_campaigns::CAMPAIGN_DAMAGED;
use sylvia_owner::dispatch::{dispatch, DispatchContext, DispatchResult, Failure};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

#[path = "support/picture.rs"]
mod picture;

const STORY: &str = "campaign-story";
const CARD: &str =
    "This campaign's saved data is damaged, so it can't be opened. Your other campaigns are fine.";
const DAMAGE: &str = "UPDATE campaign_state SET value_json = '{' WHERE campaign_id = 'campaign-story'";

struct Owner {
    root: PathBuf,
    context: Option<DispatchContext>,
    thread: Option<StoreThread>,
}

impl Owner {
    /// The recovery vectors' `fresh` profile (three campaigns, two on one package) with `sql` done to
    /// it, and an owner over it.
    fn new(name: &str, sql: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("damaged-owner").join(name);
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        std::fs::create_dir_all(&root).unwrap();
        let vector = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../sylvia-app/tests/vectors/recovery/fresh.sqlite3.gz");
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(vector).unwrap()).read_to_end(&mut bytes).unwrap();
        let database = root.join("authority.sqlite3");
        std::fs::write(&database, bytes).unwrap();
        damage(&database, sql);
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_setting_damaged_aside(&database, None)).unwrap();
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
        let context = DispatchContext::new(format!("owner-{name}"), root.clone(), store, bundled);
        Self { root, context: Some(context), thread: Some(thread) }
    }

    fn context(&self) -> &DispatchContext {
        self.context.as_ref().unwrap()
    }

    async fn ask(&self, method: Method, request: Json) -> DispatchResult {
        dispatch(self.context(), method, request.as_object().unwrap()).await
    }

    /// The command is refused because the campaign is damaged, in the card's words.
    async fn refused_as_damaged(&self, method: Method, request: Json) {
        let answer = self.ask(method, request.clone()).await;
        assert!(
            matches!(&answer, Err(Failure::Rejected(error)) if error.code == CAMPAIGN_DAMAGED && error.message == CARD),
            "{request}: {answer:?}"
        );
    }

    /// The campaign list: each campaign's id and what its card says when it is damaged.
    async fn listed(&self) -> Vec<(String, Option<String>)> {
        let answer = self.ask(Method::CampaignIndex, json!({})).await.unwrap();
        let entries = answer.as_array().or_else(|| answer["campaigns"].as_array()).expect("the list");
        let mut listed: Vec<_> = entries
            .iter()
            .map(|entry| {
                let damage = entry.get("damage").and_then(Json::as_str).map(str::to_owned);
                assert_eq!(entry["availability"] == "damaged", damage.is_some(), "{entry}");
                (entry["campaign_id"].as_str().unwrap().to_owned(), damage)
            })
            .collect();
        listed.sort();
        listed
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        drop(self.context.take());
        // The owner's own clones may outlive the context, so the thread isn't waited for.
        drop(self.thread.take());
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// Change saved rows past Sylvia, in ways Sylvia never does.
fn damage(database: &Path, sql: &str) {
    let connection = rusqlite::Connection::open(database).unwrap();
    connection.execute_batch("PRAGMA foreign_keys = OFF; PRAGMA ignore_check_constraints = ON").unwrap();
    connection.execute_batch(sql).unwrap();
}

fn listed(damaged: bool) -> Vec<(String, Option<String>)> {
    vec![
        ("campaign-b".into(), None),
        ("campaign-clockwork".into(), None),
        (STORY.into(), damaged.then(|| CARD.into())),
    ]
}

/// Found at start-up: the card is in the list, opening or playing the campaign is refused by
/// campaign and by session, the others open, and the player can keep a copy or delete it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_damaged_campaign_is_listed_refused_kept_and_deleted() {
    let owner = Owner::new("started", DAMAGE);
    assert_eq!(owner.listed().await, listed(true));
    owner.refused_as_damaged(Method::Snapshot, json!({"campaign_id": STORY})).await;
    owner
        .refused_as_damaged(
            Method::RenameCampaign,
            json!({"campaign_id": STORY, "operation_id": "rename", "display_name": "New", "expected_revision": 8}),
        )
        .await;
    let input = json!({"session_id": "dm-1", "text": "I open the door", "operation_id": "op-input"});
    owner.refused_as_damaged(Method::SubmitSessionInput, input).await;
    owner.ask(Method::Snapshot, json!({"campaign_id": "campaign-clockwork"})).await.unwrap();

    let backup = owner.ask(Method::BackupDatabase, json!({"backup_id": "everything"})).await.unwrap();
    assert_eq!(backup["damaged_campaigns"].as_array().unwrap().len(), 1, "{backup}");

    let export = json!({"export_id": "kept", "campaign_id": STORY});
    let kept = owner.ask(Method::ExportCampaignFile, export).await.unwrap();
    assert_eq!(kept["damaged"], json!(true), "{kept}");
    assert!(owner.root.join("exports/kept.sylvia-gm-campaign").is_file());

    let purge = json!({"campaign_id": STORY, "operation_id": "delete-damaged", "expected_revision": 0,
        "confirmation": format!("permanently purge {STORY}")});
    owner.ask(Method::PurgeCampaign, purge).await.unwrap();
    assert_eq!(owner.listed().await, listed(true)[..2]);
}

/// Met while Sylvia runs: the command that met it is refused with the card's words, the next reply
/// carries that a campaign was put to one side, once, and the rest goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn damage_met_by_a_command_is_decided_before_its_answer() {
    let owner = Owner::new("met", "");
    assert_eq!(owner.listed().await, listed(false));
    damage(&owner.root.join("authority.sqlite3"), DAMAGE);
    owner.refused_as_damaged(Method::Snapshot, json!({"campaign_id": STORY})).await;
    assert_eq!(owner.context().damage.take().campaigns, 1);
    assert_eq!(owner.context().damage.take().campaigns, 0, "told once");
    assert_eq!(owner.listed().await, listed(true));
    owner.ask(Method::Snapshot, json!({"campaign_id": "campaign-clockwork"})).await.unwrap();
}

/// A command for a healthy campaign that another campaign's damage stops runs again by itself: the
/// player's campaign is deleted, and only the damaged one stays in the list.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_stopped_by_another_campaigns_damage_runs_again() {
    let owner = Owner::new("again", "");
    let revision =
        |answer: Json| answer["revision"].as_i64().or(answer["state"]["revision"].as_i64()).unwrap();
    let beta = owner.ask(Method::Snapshot, json!({"campaign_id": "campaign-b"})).await.unwrap();
    let trash =
        json!({"operation_id": "trash", "campaign_id": "campaign-b", "expected_revision": revision(beta)});
    owner.ask(Method::TrashCampaign, trash).await.unwrap();
    let trashed: i64 = rusqlite::Connection::open(owner.root.join("authority.sqlite3"))
        .unwrap()
        .query_row("SELECT revision FROM campaigns WHERE campaign_id = 'campaign-b'", [], |row| row.get(0))
        .unwrap();
    damage(&owner.root.join("authority.sqlite3"), DAMAGE);
    let purge = json!({"campaign_id": "campaign-b", "operation_id": "delete", "expected_revision": trashed,
        "confirmation": "permanently purge campaign-b"});
    owner.ask(Method::PurgeCampaign, purge).await.unwrap();
    assert_eq!(owner.context().damage.take().campaigns, 1);
    assert_eq!(owner.listed().await, listed(true)[1..]);
}

/// Start the built owner on `database` and close it again once it reports; its first line.
fn launched(database: &Path) -> String {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the owner starts");
    let mut stdin = child.stdin.take().unwrap();
    let envelope = json!({
        "type": "launch", "secret_hex": "00".repeat(32),
        "database_path": database, "owner_id": "damaged-packages-test",
    });
    stdin.write_all(format!("{envelope}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    drop(stdin);
    child.wait().unwrap();
    first
}

/// A damaged campaign may show a picture its damaged records no longer name, so deleting the saved
/// character it came from keeps the picture; without one, the picture goes with the character.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_picture_a_damaged_campaign_may_show_is_kept() {
    for (name, sql, kept) in [("picture-kept", DAMAGE, 1), ("picture-gone", "", 0)] {
        let owner = Owner::new(name, sql);
        let avatar = format!("data:image/png;base64,{}", b64::b64encode(&picture::png()));
        let persona = json!({"type": "marinara_persona", "version": 1, "data": {
            "name": "Wren", "personaVersion": "1.0", "description": "A courier.", "avatar": avatar}});
        let source = owner.root.join("wren.json");
        std::fs::write(&source, persona.to_string()).unwrap();
        let preview = json!({"source_path": source});
        let preview = owner.ask(Method::PreviewCharacterCardFile, preview).await.unwrap();
        let confirm = json!({"source_sha256": preview["source_sha256"]});
        let wren = owner.ask(Method::ConfirmCharacterCardImport, confirm).await.unwrap()["profile"].clone();
        let pictures = || std::fs::read_dir(owner.root.join("character-card-imports")).unwrap().count();
        assert_eq!(pictures(), 1);
        let id = wren["id"].as_str().unwrap();
        let delete = json!({"kind": "character_profile", "artifact_id": id,
            "expected_content_sha256": wren["content_sha256"],
            "confirmation": format!("permanently delete {id}")});
        owner.ask(Method::DeleteReusableLibraryEntry, delete).await.unwrap();
        assert_eq!(pictures(), kept, "{name}");
    }
}

/// Damaged or missing files of every package Sylvia ships are written back by the start itself, and
/// a campaign that uses one opens without having been put to one side.
#[test]
fn damaged_packages_sylvia_ships_are_put_back_at_start_up() {
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("damaged-owner").join("put-back");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository));
    let rules = bundled.bundled_riichi_archive().unwrap();
    // A campaign on a Ruleset Sylvia ships, played for one turn.
    let scenario = json!({
        "id": "put-back", "description": "A match on the bundled rules.",
        "covers": [], "initial_state": [], "rolls": [],
        "participants": [{"id": "you", "kind": "player", "schema_id": "pneuma.riichi-mahjong.player.v1",
                          "data": {"name": "You", "control": "player"}}],
        "steps": [{"kind": "gm_turn", "message": "How does the table look?",
                   "replies": [{"kind": "narration", "text": "The wall stands ready."}], "expect": []}]
    });
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let played = runtime.block_on(sylvia_agent::builder::ruleset_tests::run_scenario(
        &rules,
        scenario.as_object().unwrap(),
        &root,
        &sylvia_owner::ruleset_test_worker::scenario_owner,
    ));
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    assert_eq!(played["status"], "passed", "{played}");
    let database = root.join("authority.sqlite3");
    std::fs::rename(root.join("campaign.sqlite3"), &database).unwrap();
    // Installs the other packages Sylvia ships.
    let ready = r#""type":"ready""#;
    let first = launched(&database);
    assert!(first.contains(ready), "{first}");

    let opens = |after: &str| {
        let mut store = AuthorityStore::open_for_application_owner(&database, None)
            .unwrap_or_else(|error| panic!("{after}: {error:?}"));
        store.snapshot("scenario-campaign").unwrap_or_else(|error| panic!("{after}: {error:?}"));
        assert!(!store.package_candidates().unwrap().is_empty());
        store.close();
    };
    opens("before the damage");
    for sql in [
        "UPDATE package_blob_chunks SET data = X'00'",
        "DELETE FROM package_blob_chunks",
        "UPDATE package_manifests SET canonical_json = '{'",
    ] {
        damage(&database, sql);
        assert!(AuthorityStore::open_for_application_owner(&database, None).is_err(), "{sql} is damage");
        let first = launched(&database);
        assert!(first.contains(ready), "{sql}: {first}");
        opens(sql);
    }
    let _ = std::fs::remove_dir_all(&root);
}
