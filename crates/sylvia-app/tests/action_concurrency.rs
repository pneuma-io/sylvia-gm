//! `test_concurrent_same_campaign_commands_serialize_before_revision_admission`, on the Riichi
//! game Python's action runs play (`tests/vectors/action_execution`): two copies of Python's first
//! legal move, each with its own action and key, race at the same revision. The campaign's work
//! serializes them before revision admission, so exactly one commits (Python's receipt) and the
//! other is `StaleRevision`, and the campaign advances once.

use flate2::read::GzDecoder;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_base::Json;
use sylvia_domain::authority::{ActionCommand, WriterRole};
use sylvia_store::{AuthorityStore, StoreHandle};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

fn racer(value: &Json, name: &str) -> ActionCommand {
    let text = |key: &str| value[key].as_str().unwrap().to_owned();
    ActionCommand {
        campaign_id: text("campaign_id"),
        action_id: format!("racer-{name}"),
        idempotency_key: format!("key-racer-{name}"),
        owner_id: text("owner_id"),
        writer: WriterRole::parse(value["writer"].as_str().unwrap()).unwrap(),
        expected_revision: value["expected_revision"].as_i64().unwrap(),
        turn_id: text("turn_id"),
        package_id: text("package_id"),
        tool_name: text("tool_name"),
        parameters: value["parameters"].as_object().unwrap().clone(),
        initiating_session_id: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_moves_at_one_revision_serialize_and_one_is_stale() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors");
    let record: Json = serde_json::from_str(
        &std::fs::read_to_string(vectors.join("action_execution/action_execution_runs.json")).unwrap(),
    )
    .unwrap();
    let first = &record["runs"][0];
    assert_eq!(first["name"], "legal move");
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("action-concurrency");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip(&vectors.join("snapshots/riichi_started.sqlite3.gz"))).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    sylvia_engine::exec::handlers::set_identity_shuffle_everywhere_for_vectors(true);
    let (a, b) = (racer(&first["command"], "a"), racer(&first["command"], "b"));
    let (left, right) = tokio::join!(
        tokio::spawn({
            let (handle, owner_id) = (handle.clone(), owner_id.clone());
            async move { execute_action(&handle, &owner_id, &a).await }
        }),
        tokio::spawn({
            let (handle, owner_id) = (handle.clone(), owner_id.clone());
            async move { execute_action(&handle, &owner_id, &b).await }
        }),
    );
    sylvia_engine::exec::handlers::set_identity_shuffle_everywhere_for_vectors(false);
    let mut committed = Vec::new();
    let mut stale = 0;
    for outcome in [left.unwrap(), right.unwrap()] {
        match outcome {
            Ok(ActionExecution::Receipt(receipt)) => committed.push(receipt),
            Err(error) => {
                let coded = error.into_coded();
                assert_eq!(
                    (coded.error_type, coded.code.as_str(), coded.message.as_str()),
                    (Some("StaleRevision"), "stale_revision", "Expected campaign revision is stale")
                );
                stale += 1;
            }
            Ok(ActionExecution::AwaitingChoice(_)) => panic!("the move does not await a choice"),
        }
    }
    assert_eq!((committed.len(), stale), (1, 1));
    let receipt = committed.remove(0);
    let want = &first["outcome"]["ok"];
    assert_eq!(Json::Object(receipt.result), want["result"]);
    assert_eq!(receipt.resulting_revision, want["resulting_revision"].as_i64().unwrap());
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let connection = rusqlite::Connection::open(&database).unwrap();
    let (revision, racers): (i64, i64) = connection
        .query_row(
            "SELECT (SELECT revision FROM campaigns WHERE campaign_id = 'campaign-table'), \
             (SELECT count(*) FROM actions WHERE action_id LIKE 'racer-%')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!((revision, racers), (want["resulting_revision"].as_i64().unwrap(), 1));
}
