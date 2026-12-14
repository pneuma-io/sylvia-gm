//! An effect that can't play reaches the owner's safe mechanics diagnostics once, with its
//! campaign and action ids, while the page gets only the quiet unavailable flag.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::campaign_panels::{campaign_panels, record_effect_diagnostics};
use sylvia_app::effect_resolution::{resolve_action_effects, ActionResultParts, EffectDiagnostic};
use sylvia_base::Json;
use sylvia_store::{AuthorityStore, StoreHandle};

fn logged(store: &StoreHandle) -> Vec<Json> {
    store
        .narration()
        .mechanics_diagnostics()
        .into_iter()
        .filter(|diagnostic| diagnostic["kind"] == "effect_unavailable")
        .collect()
}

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
    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();

    // An action with nothing to draw sends no effects record and logs nothing.
    let panels = campaign_panels(&store, "campaign", Some(&json!(0))).await.unwrap();
    assert_eq!(panels["effects"], json!([]));
    assert_eq!(logged(&store), Vec::<Json>::new());

    // An effect its Ruleset has no file for, and a shot cue that can't be read.
    let effects = json!({"version": 1, "unavailable": false, "events": [{
        "recipe": "dash", "map_id": "map", "delay_ms": 0, "source": null, "targets": [],
        "point": [1.0, 1.0, 0.0], "area": null, "path": null, "params": {}
    }]});
    let shots = json!({"shots": [{"map_id": 3}], "unavailable": false});
    let parts = ActionResultParts { effects: Some(&effects), shot_effects: Some(&shots), result_card: None };
    let resolved = resolve_action_effects("move", 1, parts, None).unwrap();
    assert!(resolved.unavailable && resolved.effects.is_empty());
    let diagnostics: Vec<Json> = resolved
        .problems
        .iter()
        .map(|problem| serde_json::to_value(EffectDiagnostic::new("campaign", "move", problem)).unwrap())
        .collect();

    // Every panel read of the action reports the same problems; each is kept once.
    record_effect_diagnostics(&store, &diagnostics);
    record_effect_diagnostics(&store, &diagnostics);
    let entry = |index: usize, recipe: Option<&str>, code: &str| {
        json!({
            "kind": "effect_unavailable", "privacy": "safe_metadata_only", "campaign_id": "campaign",
            "action_id": "move", "effect_index": index, "recipe": recipe, "problem_code": code
        })
    };
    assert_eq!(
        logged(&store),
        [entry(0, Some("dash"), "effects_file_unreadable"), entry(0, None, "shot_cue_unreadable")]
    );
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
