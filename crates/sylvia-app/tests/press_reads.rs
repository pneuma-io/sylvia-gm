//! A press reads as much of the saved campaign late in a long fight as early in it (#1295).
//!
//! The same press runs near the start of a campaign and after many more turns, presses and session
//! messages. `sylvia_store::read_meter` counts SQLite's own steps in each, so a read of the whole
//! history fails here, and so does a search through it that returns one row; a busy machine
//! changes nothing. The count is process-wide: this file keeps to one test.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::action_sequences::{
    action_sequence, compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
};
use sylvia_app::authority::narration_attempts::{self as narration, NarrationStart};
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::turns;
use sylvia_base::Json;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::read_meter::{self, Steps};
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";

/// The presses between the two counts, each with its share of a GM exchange's saved messages.
const PRESSES: usize = 60;
const MESSAGES_PER_PRESS: usize = 12;
const PRESSES_PER_TURN: usize = 4;

struct Fight<'a> {
    store: &'a StoreHandle,
    owner: AuthoritySequences<'a>,
    turn: String,
    presses: usize,
}

/// What each call of one press cost.
type Press = Vec<(&'static str, Steps)>;

impl Fight<'_> {
    /// Compose two moves (there and back), run them and read the queue, as the page does. With
    /// `answering`, the GM makes the press inside the narration of a player's message.
    async fn press(&mut self, answering: bool) -> Press {
        self.presses += 1;
        let sequence = format!("press-{}", self.presses);
        let attempt = format!("attempt-{}", self.presses);
        let campaign = CAMPAIGN.to_owned();
        let revision =
            self.store.call(move |store| store.campaign_head(&campaign)).await.unwrap().state.revision;
        let _work = if answering {
            let start = NarrationStart {
                campaign_id: CAMPAIGN.into(),
                attempt_id: attempt.clone(),
                turn_id: self.turn.clone(),
                cancel: Box::new(|| {}),
                last_action_id: None,
                interruption_id: None,
            };
            narration::start_narration_attempt(self.store, start).await.unwrap();
            let input = json!({"text": "Go on.", "attempt_id": attempt, "canonical_start_sequence": 0});
            self.store
                .append_agent_message(
                    GM,
                    &format!("input-{attempt}"),
                    SessionMessageKind::User,
                    input.as_object().unwrap(),
                )
                .await
                .unwrap();
            Some(self.store.agent_session_work(GM).await.unwrap())
        } else {
            None
        };
        let step = |id: &str, to: i64| {
            json!({
                "step_id": id,
                "source": {"kind": "panel", "surface_id": "operations.map", "action_id": "move"},
                "selection": {"actor": "operator", "destination": [to, to], "map_revision": 7},
            })
        };
        let mut press = Press::new();

        read_meter::start();
        let compose = ComposeRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: GM.into(),
            sequence_id: sequence.clone(),
            expected_revision: revision.into(),
            steps: json!([step("there", 4), step("back", 3)]),
            expected_version: 0.into(),
        };
        let queue = compose_action_sequence(&self.owner, &compose, answering).await.unwrap();
        press.push(("compose", read_meter::finish()));

        read_meter::start();
        let execute = ExecuteRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: GM.into(),
            sequence_id: sequence.clone(),
            expected_version: queue["version"].clone(),
            confirmation: queue["confirmation"].as_str().map(str::to_owned),
        };
        let done = execute_action_sequence(&self.owner, &execute, answering).await.unwrap();
        press.push(("execute", read_meter::finish()));
        assert_eq!(done["status"], "completed", "{done:?}");
        assert_eq!(done["committed_action_ids"].as_array().map(Vec::len), Some(2));

        read_meter::start();
        let read = action_sequence(&self.owner, GM, Some(&sequence)).await.unwrap().unwrap();
        press.push(("read", read_meter::finish()));
        assert_eq!(read["status"], "completed");

        if answering {
            read_meter::start();
            let stopped = narration::interrupt_narration(self.store, CAMPAIGN, &attempt).await.unwrap();
            press.push(("stop the reply", read_meter::finish()));
            assert_eq!(stopped.last_action_id.as_ref().map(|id| Json::from(id.as_str())).as_ref(), {
                done["committed_action_ids"].as_array().unwrap().last()
            });
        }
        press
    }

    /// The rest of a long fight: presses, the GM's saved messages, and turns that end.
    async fn go_on(&mut self) {
        for index in 0..PRESSES {
            self.press(false).await;
            for message in 0..MESSAGES_PER_PRESS {
                let content = json!({"kind": "gm_wire_journal", "text": "x".repeat(200)});
                let id = format!("journal-{index}-{message}");
                self.store
                    .append_agent_message(GM, &id, SessionMessageKind::Evidence, content.as_object().unwrap())
                    .await
                    .unwrap();
            }
            if index % PRESSES_PER_TURN == PRESSES_PER_TURN - 1 {
                turns::complete_turn(self.store, CAMPAIGN, &self.turn).await.unwrap();
                self.turn = format!("turn-{index}");
                turns::open_turn(self.store, CAMPAIGN, &self.turn).await.unwrap();
            }
        }
    }
}

/// Every call that costs more late than early, with the store reads behind it.
fn grown(who: &str, early: &Press, late: &Press) -> Vec<String> {
    let mut grown = Vec::new();
    for ((call, before), (_, after)) in early.iter().zip(late) {
        let (first, last) = (before.values().sum::<u64>(), after.values().sum::<u64>());
        println!("{who} {call}: {first} steps early, {last} late");
        if last > first {
            grown.push(format!("{who} {call}: {first} steps early, {last} late"));
            for (read, steps) in after {
                let was = before.get(read).copied().unwrap_or_default();
                if *steps > was {
                    grown.push(format!("    {read}: {was} early, {steps} late"));
                }
            }
        }
    }
    grown
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_reads_no_more_late_in_a_fight_than_early() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("press-reads");
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/sequence_owner/base.sqlite3.gz");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(base).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();

    let owner = AuthoritySequences::new(&store, "owner");
    let mut fight = Fight { store: &store, owner, turn: "turn".into(), presses: 0 };
    // The first of each warms the kept package bytes and settles the schema.
    fight.press(false).await;
    fight.press(true).await;
    let (player, gm) = (fight.press(false).await, fight.press(true).await);
    fight.go_on().await;
    let (late_player, late_gm) = (fight.press(false).await, fight.press(true).await);
    let mut problems = grown("player", &player, &late_player);
    problems.extend(grown("GM", &gm, &late_gm));

    drop(fight);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
    assert!(problems.is_empty(), "a press reads more as the campaign grows:\n{}", problems.join("\n"));
}
