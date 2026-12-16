//! A page that keeps its projection and asks only for what follows (#1012) shows what a whole
//! read of its window shows, buttons and speaker labels included.
//!
//! - Every step of the saved-card clicks (`card_action` vectors) changes what the card's buttons
//!   allow. After each one, the kept page merged with `player_projection_update` must equal
//!   `player_projection_page` read whole, so a kept button that went stale fails here.
//! - A speaker the GM reveals relabels a kept line, so the update must answer `Stale` (the page
//!   then reads its window again), and the read after that must carry on from the new key.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::direct_actions::{player_action, PlayerActionRequest};
use sylvia_app::authority::narration_attempts::{self as narration, NarrationStart};
use sylvia_app::authority::player_projection::{
    player_projection_page, player_projection_update, KeptCard, ProjectionUpdate,
};
use sylvia_base::Json;
use sylvia_domain::authority::{
    CampaignContinuityCommand, PlayerProjection, PlayerProjectionKind, ProseChannel,
};
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";

fn database(vector: &str, name: &str) -> std::path::PathBuf {
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("projection-update-{name}"));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors").join(vector);
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(source).unwrap()).read_to_end(&mut bytes).unwrap();
    let database = folder.join("authority.sqlite3");
    std::fs::write(&database, bytes).unwrap();
    database
}

/// What the page keeps: its items, the newest event they cover and the owner's key.
struct Kept {
    items: Vec<PlayerProjection>,
    through: i64,
    key: String,
}

/// The page's first read: the window after `after`, as a whole page.
async fn whole(store: &StoreHandle, after: i64) -> Kept {
    match player_projection_update(store, CAMPAIGN, Some(&json!(after)), None, &json!([])).await.unwrap() {
        ProjectionUpdate::Page { items, through, key, cards } => {
            assert!(cards.is_empty(), "a whole read checks no kept cards");
            Kept { items, through, key }
        }
        ProjectionUpdate::Stale => panic!("a read without a key is never stale"),
    }
}

/// The kept cards the page asks about: each tool card with buttons, once (the page's
/// `keptProjectionCards`).
fn kept_cards(items: &[PlayerProjection]) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for item in items {
        let buttons = item.safe_payload.get("result_card_action_availability").and_then(Json::as_array);
        if item.kind == PlayerProjectionKind::ToolCard && buttons.is_some_and(|buttons| !buttons.is_empty()) {
            if let Some(id) = item.action_id.clone().filter(|id| !ids.contains(id)) {
                ids.push(id);
            }
        }
    }
    ids
}

/// The page's `mergeProjectionUpdate`: the kept chronology with its cards' buttons as they are now,
/// then the update's items.
fn merged(
    kept: &[PlayerProjection],
    items: Vec<PlayerProjection>,
    cards: &[KeptCard],
) -> Vec<PlayerProjection> {
    let mut page: Vec<PlayerProjection> = kept
        .iter()
        .filter(|item| item.sequence.is_some())
        .cloned()
        .map(|mut item| {
            let card = cards.iter().find(|(id, _)| {
                item.kind == PlayerProjectionKind::ToolCard && item.action_id.as_ref() == Some(id)
            });
            if let Some((_, controls)) = card {
                item.safe_payload.insert(
                    "result_card_action_availability".into(),
                    Json::Array(controls.iter().map(|(available, _)| Json::Bool(*available)).collect()),
                );
                item.safe_payload.insert(
                    "result_card_action_reasons".into(),
                    Json::Array(controls.iter().map(|(_, reason)| reason.clone()).collect()),
                );
            }
            item
        })
        .collect();
    page.extend(items);
    page
}

fn shown(items: &[PlayerProjection]) -> String {
    serde_json::to_string_pretty(
        &items
            .iter()
            .map(|item| {
                json!({
                    "kind": item.kind.as_str(),
                    "sequence": item.sequence,
                    "text": item.text,
                    "safe_payload": Json::Object(item.safe_payload.clone()),
                    "collapsed_by_default": item.collapsed_by_default,
                    "provisional": item.provisional,
                    "action_id": item.action_id,
                    "attempt_id": item.attempt_id,
                })
            })
            .collect::<Vec<_>>(),
    )
    .unwrap()
}

/// The buttons of every tool card on a page, in order.
fn buttons(items: &[PlayerProjection]) -> Vec<Json> {
    items
        .iter()
        .filter(|item| item.kind == PlayerProjectionKind::ToolCard)
        .map(|item| {
            json!([
                item.safe_payload.get("result_card_action_availability"),
                item.safe_payload.get("result_card_action_reasons"),
            ])
        })
        .collect()
}

/// Update `kept` as the page does and check it against a whole read; returns whether the update
/// was a merge (not stale).
async fn follow(store: &StoreHandle, kept: &mut Kept, step: &str) -> bool {
    let cards = Json::from(kept_cards(&kept.items));
    let update =
        player_projection_update(store, CAMPAIGN, Some(&json!(kept.through)), Some(&kept.key), &cards)
            .await
            .unwrap();
    let merge = match update {
        ProjectionUpdate::Page { items, through, key, cards } => {
            assert!(
                through >= kept.through,
                "{step}: the update went back from {} to {through}",
                kept.through
            );
            *kept = Kept { items: merged(&kept.items, items, &cards), through, key };
            true
        }
        ProjectionUpdate::Stale => {
            *kept = whole(store, 0).await;
            false
        }
    };
    let want = player_projection_page(store, CAMPAIGN, Some(&json!(0))).await.unwrap();
    assert_eq!(shown(&kept.items), shown(&want), "{step}: the kept page differs from a whole read");
    merge
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn kept_card_buttons_follow_every_click() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/card_action");
    let record: Json =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("card_action_runs.json")).unwrap())
            .unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let path = database("card_action/base.sqlite3.gz", "cards");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();

    let mut kept = whole(&store, 0).await;
    assert_eq!(
        shown(&kept.items),
        shown(&player_projection_page(&store, CAMPAIGN, Some(&json!(0))).await.unwrap()),
        "a read without a key is the whole page"
    );
    assert!(!kept_cards(&kept.items).is_empty(), "the campaign starts with a card that has buttons");
    let (mut merges, mut changed_buttons, mut grew) = (0, 0, 0);
    for run in record["runs"].as_array().unwrap() {
        let request = &run["request"];
        if request.get("op").is_some() {
            continue; // the receipt and availability steps only read
        }
        let mut hold = match run["holding_session"].as_str() {
            Some(session) => Some(store.session_campaign_work(session).await.unwrap()),
            None => None,
        };
        let text = |key: &str| request[key].as_str().map(str::to_owned);
        let click = PlayerActionRequest {
            campaign_id: text("campaign_id").unwrap(),
            source: request["source"].clone(),
            operation_id: text("operation_id").unwrap(),
            expected_revision: request["expected_revision"].as_i64().unwrap(),
            selection: request["selection"].clone(),
            session_id: text("session_id"),
            confirmation: text("confirmation"),
            preview_only: request["preview_only"].as_bool().unwrap(),
        };
        let _ = player_action(&store, &owner_id, &click).await;
        let step = run["name"].as_str().unwrap().to_owned();
        // While the GM holds the campaign's work, and after it lets go.
        for phase in ["held", "released"] {
            if phase == "released" {
                drop(hold.take());
            }
            let (before, before_len) = (buttons(&kept.items), kept.items.len());
            merges += usize::from(follow(&store, &mut kept, &format!("{step} ({phase})")).await);
            // The cards the page already had, compared with themselves now.
            let after = buttons(&kept.items);
            changed_buttons += usize::from(after.iter().zip(&before).any(|(now, then)| now != then));
            grew += usize::from(kept.items.len() > before_len);
        }
    }
    // The clicks must have exercised what a kept page holds: buttons that changed under it and
    // later events merged onto it.
    assert!(merges >= 10, "{merges} updates merged");
    assert!(changed_buttons >= 2, "kept buttons changed {changed_buttons} times");
    assert!(grew >= 1, "the page grew {grew} times");

    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

/// Record the harbourmaster as a Campaign Entity with `visibility`.
async fn record_harbourmaster(store: &StoreHandle, operation: &str, visibility: &str) {
    let (operation, visibility) = (operation.to_owned(), visibility.to_owned());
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revealed_speaker_makes_the_kept_page_read_again() {
    let path = database("player_projection/card/base.sqlite3.gz", "speakers");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    store.narration().set_disconnect_grace(5.0).unwrap();
    record_harbourmaster(&store, "pell-private", "gm_private").await;
    let mut kept = whole(&store, 0).await;

    // The GM saves Pell's line while he is private: a merge, with the line unlabelled.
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
    assert!(follow(&store, &mut kept, "the live line").await, "a live line is merged");
    narration::complete_narration_attempt(&store, CAMPAIGN, "attempt-1").await.unwrap();
    assert!(follow(&store, &mut kept, "the saved line").await, "a saved line is merged");
    assert!(
        !shown(&kept.items).contains("harbourmaster-pell"),
        "a hidden speaker's identity reached the page"
    );
    assert!(!kept.key.contains("harbourmaster"), "the key is a digest");

    // The reveal relabels the kept line: the update is stale and the page reads its window again.
    record_harbourmaster(&store, "pell-known", "player_known").await;
    assert!(!follow(&store, &mut kept, "the reveal").await, "a reveal must make the kept page stale");
    assert!(shown(&kept.items).contains("Corwin Pell: Pell. Harbourmaster."));
    // Nothing else changed: the next update merges again.
    assert!(follow(&store, &mut kept, "after the reveal").await, "the page carries on from the new key");

    // Hidden again: stale again, and the name is withdrawn.
    record_harbourmaster(&store, "pell-hidden-again", "gm_private").await;
    assert!(
        !follow(&store, &mut kept, "hidden again").await,
        "hiding a speaker must make the kept page stale"
    );
    assert!(!shown(&kept.items).contains("Corwin Pell"));

    // A kept page needs its sequence, and the kept cards must be a list of action identities.
    for (after, cards) in [(json!(null), json!([])), (json!(0), json!("card")), (json!(0), json!([1]))] {
        let refused = player_projection_update(&store, CAMPAIGN, Some(&after), Some(&kept.key), &cards).await;
        assert!(refused.is_err(), "{after} {cards}: refused");
    }

    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
