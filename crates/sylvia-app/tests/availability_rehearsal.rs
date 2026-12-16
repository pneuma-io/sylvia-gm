//! An availability read that aims somewhere rehearses the action on a copy of the game: it takes no
//! roll from an installed roll source and stores nothing. The map's fire control on a TD cover map
//! rolls dice when it runs, so the read must leave the source untouched and every stored row as it
//! was, while firing for real takes its rolls from the source. Its own test file, so no other test
//! rolls while the source is installed.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use sylvia_app::authority::direct_actions::{player_action, player_action_availability, PlayerActionRequest};
use sylvia_base::Json;
use sylvia_store::{AuthorityStore, StoreHandle};

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// Every table's rows, sorted.
fn table_rows(path: &Path) -> BTreeMap<String, Vec<String>> {
    let connection = rusqlite::Connection::open(path).unwrap();
    let tables: Vec<String> = connection
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    tables
        .into_iter()
        .map(|table| {
            let mut statement = connection.prepare(&format!("SELECT * FROM \"{table}\"")).unwrap();
            let columns = statement.column_count();
            let mut rows: Vec<String> = statement
                .query_map([], |row| {
                    Ok((0..columns)
                        .map(|index| format!("{:?}", row.get_ref(index).unwrap()))
                        .collect::<Vec<_>>()
                        .join("|"))
                })
                .unwrap()
                .map(Result::unwrap)
                .collect();
            rows.sort();
            (table, rows)
        })
        .collect()
}

/// A scripted source counting the rolls it gives.
struct Counted(Arc<AtomicUsize>);

impl sylvia_engine::dice::RollSource for Counted {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(a)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_availability_read_takes_no_roll_and_stores_nothing() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit_td_native_panels");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("runs.json")).unwrap()).unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let scenario = record["scenarios"]
        .as_array()
        .unwrap()
        .iter()
        .find(|scenario| scenario["name"] == "cover-vertical-open")
        .unwrap();
    let fire = &scenario["runs"][1]["request"];
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("availability-rehearsal");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, gunzip(&vectors.join("cover-vertical-open").join("base.sqlite3.gz"))).unwrap();
    let before = table_rows(&database);

    let given = Arc::new(AtomicUsize::new(0));
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Counted(Arc::clone(&given)))).unwrap();
    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let campaign_id = fire["campaign_id"].as_str().unwrap();
    let requests = json!([
        {"source": fire["source"], "selection": fire["selection"]},
        {"source": fire["source"], "selection": fire["selection"]},
    ]);
    let read = player_action_availability(&handle, campaign_id, 0, &requests).await.unwrap();
    let rolls_after_read = given.load(Ordering::SeqCst);
    assert_eq!(read["revision"], json!(0));
    assert_eq!(read["results"][0]["available"], json!(true), "the fire control is available: {read:?}");

    // The same fire, for real: it takes its rolls from the installed source.
    let request = PlayerActionRequest {
        campaign_id: campaign_id.to_owned(),
        source: fire["source"].clone(),
        operation_id: fire["operation_id"].as_str().unwrap().to_owned(),
        expected_revision: 0,
        selection: fire["selection"].clone(),
        session_id: None,
        confirmation: fire["confirmation"].as_str().map(str::to_owned),
        preview_only: false,
    };
    let rolls_before_fire = given.load(Ordering::SeqCst);
    let before_fire_rows = {
        drop(handle);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        table_rows(&database)
    };
    assert_eq!(rolls_after_read, 0, "the availability read took no installed roll");
    assert_eq!(before_fire_rows, before, "the availability read stored nothing");

    let path = database.clone();
    let (handle, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let fired = player_action(&handle, &owner_id, &request).await;
    let rolls_after_fire = given.load(Ordering::SeqCst);
    drop(guard);
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    assert!(fired.is_ok(), "the fire runs: {fired:?}");
    assert!(
        rolls_after_fire > rolls_before_fire,
        "firing for real takes its rolls from the installed source ({rolls_before_fire} then {rolls_after_fire})"
    );
}
