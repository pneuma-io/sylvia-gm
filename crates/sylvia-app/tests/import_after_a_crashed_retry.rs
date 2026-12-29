//! A campaign exported between a crash during a Retry and the next start brings in
//! (`docs/rust-port/differences/a-campaign-opens-after-a-crash-during-retry.md`): its stopped
//! attempt was moved to another turn with that Retry still named, which the integrity check of the
//! imported records refuses.

use flate2::read::GzDecoder;
use rusqlite::Connection;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "campaign-story";

fn open(database: &Path) -> (StoreHandle, StoreThread) {
    let path = database.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap()
}

async fn close(store: StoreHandle, thread: StoreThread) {
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

fn work_folder() -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("import-crashed-retry");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_exported_after_a_crash_during_a_retry_brings_in() {
    let folder = work_folder();
    let database = folder.join("authority.sqlite3");
    let seed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sylvia-store/tests/vectors/session_pages/seed.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    let (store, thread) = open(&database);
    // The Retry `att-2` spoke on `turn-2`; its stopped attempt was moved to `turn-build`.
    let connection = Connection::open(&database).unwrap();
    connection
        .execute_batch(
            "INSERT INTO narration_interruptions VALUES \
             ('campaign-story', 'int-1', 'turn-build', NULL, 'att-1', 'retryable', 'att-2', NULL)",
        )
        .unwrap();
    connection.close().unwrap();
    let archive = folder.join("story.sylvia-gm-campaign");
    export_campaign(&store, "export-1", CAMPAIGN, &archive, false).await.unwrap();
    close(store, thread).await;

    let imported = folder.join("imported.sqlite3");
    let (store, thread) = open(&imported);
    recover_campaign(&store, "import-1", &archive).await.unwrap();
    let interruption =
        store.call(|store| store.interruption(CAMPAIGN, "int-1")).await.expect("the stopped turn is there");
    assert!(interruption.retryable);
    assert_eq!(interruption.resolving_retry_id, None);
    close(store, thread).await;
    let (store, thread) = open(&imported);
    close(store, thread).await;
}
