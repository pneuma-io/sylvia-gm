//! A press reads as much of the saved campaign late in a long fight as early in it (#1295).
//!
//! The same press runs near the start of a campaign and after many more turns, presses and session
//! messages. `sylvia_store::read_meter` counts SQLite's own steps in each, so a read of the whole
//! history fails here, and so does a search through it that returns one row; a busy machine
//! changes nothing. The count is process-wide, so the tests here take turns.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::action_sequences::{
    action_sequence, compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
    SequenceOwner,
};
use sylvia_app::authority::narration_attempts::{self as narration, NarrationStart};
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::turns;
use sylvia_base::Json;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::handle::StoreThread;
use sylvia_store::read_meter::{self, Steps};
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";

/// The presses between the two counts, each with a GM exchange's share of saved messages.
const PRESSES: usize = 30;
const MESSAGES_PER_PRESS: usize = 25;

/// The turns that end after that. The store looks through a campaign's turns for the open one: one
/// short row a turn, which may cost a press this much and no more.
const TURNS: usize = 60;
const STEPS_PER_TURN: u64 = 300;

/// What a GM exchange saves beside the play itself.
async fn save_journal(store: &StoreHandle, part: &str, messages: usize) {
    let content = json!({"kind": "gm_wire_journal", "text": "x".repeat(200)});
    for message in 0..messages {
        let id = format!("journal-{part}-{message}");
        store
            .append_agent_message(GM, &id, SessionMessageKind::Evidence, content.as_object().unwrap())
            .await
            .unwrap();
    }
}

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

        // Not a press, so not counted: stopping the reply looks through the session's queues.
        if answering {
            let stopped = narration::interrupt_narration(self.store, CAMPAIGN, &attempt).await.unwrap();
            assert_eq!(stopped.last_action_id.as_ref().map(|id| Json::from(id.as_str())).as_ref(), {
                done["committed_action_ids"].as_array().unwrap().last()
            });
        }
        press
    }

    /// What a player's press and one by the GM read now.
    async fn count(&mut self) -> [(&'static str, Press); 2] {
        [("player", self.press(false).await), ("GM", self.press(true).await)]
    }

    /// The rest of a long fight: presses and the GM's saved messages.
    async fn go_on(&mut self) {
        for index in 0..PRESSES {
            self.press(false).await;
            save_journal(self.store, &index.to_string(), MESSAGES_PER_PRESS).await;
        }
    }

    async fn end_turns(&mut self) {
        for index in 0..TURNS {
            turns::complete_turn(self.store, CAMPAIGN, &self.turn).await.unwrap();
            self.turn = format!("turn-{index}");
            turns::open_turn(self.store, CAMPAIGN, &self.turn).await.unwrap();
        }
    }
}

/// Every call that costs more later than before by more than `allowed` steps, with the store reads
/// behind it.
fn grown(what: &str, before: &[(&str, Press)], after: &[(&str, Press)], allowed: u64) -> Vec<String> {
    let mut grown = Vec::new();
    for ((who, before), (_, after)) in before.iter().zip(after) {
        for ((call, before), (_, after)) in before.iter().zip(after) {
            let (first, last) = (before.values().sum::<u64>(), after.values().sum::<u64>());
            let line = format!("{what}, {who} {call}: {first} steps before, {last} after");
            println!("{line}");
            // SQLite reports its steps at the ends of its loops, so a count is off by a few.
            if last > first + first / 50 + 5 + allowed {
                grown.push(line);
                for (read, steps) in after {
                    let was = before.get(read).copied().unwrap_or_default();
                    if *steps > was {
                        grown.push(format!("    {read}: {was} before, {steps} after"));
                    }
                }
            }
        }
    }
    grown
}

/// The meter counts the whole process: one test at a time.
static METER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A stored campaign in a folder of its own, its store and the store's thread.
fn campaign(test: &str) -> (PathBuf, StoreHandle, StoreThread) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(test);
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
    // As the owner does when it starts.
    store.narration().set_disconnect_grace(1.0).unwrap();
    (folder, store, thread)
}

async fn close(folder: PathBuf, store: StoreHandle, thread: StoreThread) {
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    std::fs::remove_dir_all(&folder).unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_reads_no_more_late_in_a_fight_than_early() {
    let _meter = METER.lock().await;
    let (folder, store, thread) = campaign("press-reads");
    let owner = AuthoritySequences::new(&store, "owner");
    let mut fight = Fight { store: &store, owner, turn: "turn".into(), presses: 0 };
    // The first of each warms the kept package bytes and settles the schema.
    fight.press(false).await;
    fight.press(true).await;
    let early = fight.count().await;
    fight.go_on().await;
    let late = fight.count().await;
    fight.end_turns().await;
    let many_turns = fight.count().await;
    let mut problems = grown("a longer fight", &early, &late, 0);
    problems.extend(grown("more turns", &late, &many_turns, TURNS as u64 * STEPS_PER_TURN));

    drop(fight);
    close(folder, store, thread).await;
    assert!(problems.is_empty(), "a press reads more as the campaign grows:\n{}", problems.join("\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_queue_is_not_looked_for_in_every_saved_message() {
    let _meter = METER.lock().await;
    let (folder, store, thread) = campaign("new-queue-lookup");
    let owner = AuthoritySequences::new(&store, "owner");
    let look = || async {
        read_meter::start();
        let found = owner.latest_action_sequence(GM, Some("never-saved")).await.unwrap();
        assert!(found.1.is_none());
        read_meter::finish().values().sum::<u64>()
    };
    save_journal(&store, "early", 10).await;
    look().await;
    let early = look().await;
    save_journal(&store, "late", 1000).await;
    let late = look().await;
    println!("looking for a new queue: {early} steps early, {late} late");
    close(folder, store, thread).await;
    assert!(late <= early, "{early} steps with a short history, {late} with a long one");
}
