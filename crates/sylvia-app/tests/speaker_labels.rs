//! Saved NPC lines follow their speaker's current visibility in the player's story.
//!
//! A line spoken by a GM-private Campaign Entity is saved as "Unknown speaker" with the
//! speaker's identity. Once the Game Master makes that entity `player_known`, the complete and
//! paged projections label the earlier line with its name; while it stays private they never
//! do, and the identity itself never reaches the player, while the line is live or once saved.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::narration_attempts::{self as narration, NarrationStart};
use sylvia_app::authority::player_projection::{player_projection, player_projection_page};
use sylvia_base::Json;
use sylvia_domain::authority::{
    CampaignContinuityCommand, PlayerProjection, PlayerProjectionKind, ProseChannel,
};
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";

/// The player-projection vectors' base campaign: a DM session `gm` with the open turn `turn`.
fn base_database(name: &str) -> std::path::PathBuf {
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("speaker-labels-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let source =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/player_projection/card/base.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(source).unwrap()).read_to_end(&mut bytes).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    database
}

/// Record the harbourmaster as a Campaign Entity with `visibility`.
async fn record_harbourmaster(store: &StoreHandle, operation: &str, visibility: &str) {
    let operation = operation.to_owned();
    let visibility = visibility.to_owned();
    store
        .call(move |store| {
            let revision = store.snapshot(CAMPAIGN)?.state.revision;
            store.commit_campaign_continuity(&CampaignContinuityCommand {
                campaign_id: CAMPAIGN.into(),
                operation_id: operation,
                session_id: "gm".into(),
                expected_revision: revision,
                kind: "entity".into(),
                record_id: "harbourmaster-pell".into(),
                status: "active".into(),
                payload: json!({
                    "entity_kind": "npc",
                    "name": "Corwin Pell",
                    "attributes": {},
                    "visibility": visibility,
                    "known_by": [],
                })
                .as_object()
                .unwrap()
                .clone(),
                basis_message_ids: Vec::new(),
                turn_id: "turn".into(),
            })
        })
        .await
        .unwrap();
}

/// The saved TALK projections' payloads.
fn talks(items: &[PlayerProjection]) -> Vec<(Option<String>, Json)> {
    items
        .iter()
        .filter(|item| item.kind == PlayerProjectionKind::Talk && !item.provisional)
        .map(|item| (item.text.clone(), Json::Object(item.safe_payload.clone())))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn earlier_lines_take_the_name_once_the_speaker_is_known() {
    let path = base_database("revealed");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    store.narration().set_disconnect_grace(5.0).unwrap();
    record_harbourmaster(&store, "pell-private", "gm_private").await;

    // The GM's turn saves Pell's line while he is still private.
    narration::start_narration_attempt(
        &store,
        NarrationStart {
            campaign_id: CAMPAIGN.into(),
            attempt_id: "attempt-1".into(),
            turn_id: "turn".into(),
            cancel: Box::new(|| {}),
            last_action_id: None,
            interruption_id: None,
        },
    )
    .await
    .unwrap();
    let blocks = json!([
        {"kind": "npc_dialogue", "speaker_id": "harbourmaster-pell", "speaker_label": "Unknown speaker", "text": "Pell. Harbourmaster."},
        {"kind": "narration", "text": "He taps the ledger."},
    ]);
    let token = "Unknown speaker: Pell. Harbourmaster.\n\nHe taps the ledger.";
    narration::emit_narration_token(&store, CAMPAIGN, "attempt-1", ProseChannel::Talk, token, Some(&blocks))
        .await
        .unwrap();
    // While the response runs, the live line never carries the private speaker's identity.
    let whole = player_projection(&store, CAMPAIGN).await.unwrap();
    let page = player_projection_page(&store, CAMPAIGN, Some(&json!(0))).await.unwrap();
    for (read, items) in [("whole", &whole), ("page", &page)] {
        let live: Vec<_> = items
            .iter()
            .filter(|item| item.kind == PlayerProjectionKind::Talk && item.provisional)
            .map(|item| serde_json::to_string(&Json::Object(item.safe_payload.clone())).unwrap())
            .collect();
        assert_eq!(live.len(), 1, "{read}: the live line is shown: {live:?}");
        assert!(live[0].contains("Pell. Harbourmaster."), "{read}: {}", live[0]);
        assert!(!live[0].contains("harbourmaster-pell"), "{read}: a hidden speaker's identity: {}", live[0]);
    }
    narration::complete_narration_attempt(&store, CAMPAIGN, "attempt-1").await.unwrap();

    let hidden = json!({
        "text": token,
        "response_blocks": [
            {"kind": "npc_dialogue", "speaker_label": "Unknown speaker", "text": "Pell. Harbourmaster."},
            {"kind": "narration", "text": "He taps the ledger."},
        ],
    });
    let saved = talks(&player_projection(&store, CAMPAIGN).await.unwrap());
    assert_eq!(saved, vec![(Some(token.to_owned()), hidden.clone())], "a private speaker stays unknown");
    let paged = talks(&player_projection_page(&store, CAMPAIGN, Some(&json!(0))).await.unwrap());
    assert_eq!(paged, saved, "a page shows what the whole projection shows");

    // The GM reveals him: the earlier line now carries his name, in both reads, and his identity
    // for the page's portrait slot.
    record_harbourmaster(&store, "pell-known", "player_known").await;
    let named_text = "Corwin Pell: Pell. Harbourmaster.\n\nHe taps the ledger.";
    let named = json!({
        "text": named_text,
        "response_blocks": [
            {"kind": "npc_dialogue", "speaker_id": "harbourmaster-pell", "speaker_label": "Corwin Pell", "text": "Pell. Harbourmaster."},
            {"kind": "narration", "text": "He taps the ledger."},
        ],
    });
    let revealed = talks(&player_projection(&store, CAMPAIGN).await.unwrap());
    assert_eq!(revealed, vec![(Some(named_text.to_owned()), named)]);
    let paged = talks(&player_projection_page(&store, CAMPAIGN, Some(&json!(0))).await.unwrap());
    assert_eq!(paged, revealed);

    // Hidden again: the name is withdrawn rather than kept.
    record_harbourmaster(&store, "pell-hidden-again", "gm_private").await;
    let again = talks(&player_projection(&store, CAMPAIGN).await.unwrap());
    assert_eq!(again, vec![(Some(token.to_owned()), hidden)]);

    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
