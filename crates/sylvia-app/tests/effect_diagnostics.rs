//! An effect that can't play reaches the owner's safe mechanics diagnostics once, with its
//! campaign and action ids, while the page gets only the quiet unavailable flag.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_base::json::{dumps, Dump};
use sylvia_base::Json;
use sylvia_store::{AuthorityStore, StoreHandle};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_effect_that_cannot_play_is_logged_once() {
    let fixture =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/campaign_panels/response/base.sqlite3.gz");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("effect-diagnostics");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(fixture).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    // The fixture's one committed action, given an effect its Ruleset has no file for and a shot
    // cue that can't be read, stored as the canonical text the store accepts.
    let result = json!({
        "context": {}, "logs": [], "narrative_directives": [], "narrative_hooks": {}, "status": "committed",
        "tool": "move_unit",
        "effects": {"version": 1, "unavailable": false, "events": [{
            "recipe": "dash", "map_id": "map", "delay_ms": 0, "source": null, "targets": [],
            "point": [1.0, 1.0, 0.0], "area": null, "path": null, "params": {}
        }]},
        "shot_effects": {"shots": [{"map_id": 3}], "unavailable": false}
    });
    let connection = rusqlite::Connection::open(&database).unwrap();
    // The action, its idempotency record and its tool result event keep the same result, as the
    // store checks when it opens.
    let text = dumps(&result, Dump::CANONICAL);
    for table in ["actions", "idempotency_records"] {
        let update = format!("UPDATE {table} SET result_json = ?1 WHERE action_id = 'move'");
        let changed = connection.execute(&update, [&text]).unwrap();
        assert_eq!(changed, 1, "{table} has one row for the move");
    }
    let returned = dumps(&json!({"result": result, "status": "committed"}), Dump::CANONICAL);
    let changed = connection
        .execute(
            "UPDATE canonical_events SET safe_payload_json = ?1 \
             WHERE action_id = 'move' AND event_type = 'tool_result'",
            [&returned],
        )
        .unwrap();
    assert_eq!(changed, 1);
    drop(connection);

    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    let after = json!(0);
    for _ in 0..2 {
        let panels = campaign_panels(&store, "campaign", Some(&after)).await.unwrap();
        assert_eq!(
            panels["effects"],
            json!([{"action_id": "move", "revision": 1, "unavailable": true, "effects": []}])
        );
    }
    let logged: Vec<Json> = store
        .narration()
        .mechanics_diagnostics()
        .into_iter()
        .filter(|diagnostic| diagnostic["kind"] == "effect_unavailable")
        .collect();
    let entry = |index: usize, recipe: Option<&str>, code: &str| {
        json!({
            "kind": "effect_unavailable", "privacy": "safe_metadata_only", "campaign_id": "campaign",
            "action_id": "move", "effect_index": index, "recipe": recipe, "problem_code": code
        })
    };
    assert_eq!(
        logged,
        [entry(0, Some("dash"), "effects_file_unreadable"), entry(0, None, "shot_cue_unreadable")]
    );
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
