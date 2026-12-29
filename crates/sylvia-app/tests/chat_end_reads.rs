//! What the page asks about the newest part of a chat: which presses still wait for an answer, and
//! what a stopped or failed reply may offer. The answers are right all through a long campaign, and
//! late in it they read as much as early (`sylvia_store::read_meter`, which counts the whole process:
//! the tests here take turns).

use flate2::read::GzDecoder;
use rusqlite::Connection;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::action_sequences::{
    compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
};
use sylvia_app::authority::player_projection::{player_projection_update, ProjectionUpdate};
use sylvia_app::authority::player_reads::{player_action_context, player_action_response_basis};
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_base::Json;
use sylvia_domain::authority::PlayerProjectionKind;
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::handle::StoreThread;
use sylvia_store::read_meter;
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";
const TURN: &str = "turn";

static METER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Play {
    folder: PathBuf,
    store: StoreHandle,
    thread: StoreThread,
    /// For what a reply saves, written as the store would.
    direct: Connection,
    count: usize,
}

impl Play {
    /// A campaign whose Game Master has answered all there is so far.
    async fn begin(test: &str) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(test);
        if let Err(error) = std::fs::remove_dir_all(&folder) {
            assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}", folder.display());
        }
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/sequence_owner/base.sqlite3.gz");
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(base).unwrap()).read_to_end(&mut bytes).unwrap();
        std::fs::write(&database, bytes).unwrap();
        let path = database.clone();
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
        store.narration().set_disconnect_grace(1.0).unwrap();
        let direct = Connection::open(database).unwrap();
        let mut play = Self { folder, store, thread, direct, count: 0 };
        let (input, attempt) = play.says().await;
        play.tells(&attempt, &input).await;
        assert!(play.waiting().await.is_empty());
        play
    }

    async fn end(self) {
        drop((self.store, self.direct));
        tokio::task::spawn_blocking(move || self.thread.join()).await.unwrap();
        std::fs::remove_dir_all(&self.folder).unwrap();
    }

    fn name(&mut self, what: &str) -> String {
        self.count += 1;
        format!("{what}-{}", self.count)
    }

    async fn save(&self, id: &str, kind: SessionMessageKind, content: Json) {
        self.store.append_agent_message(GM, id, kind, content.as_object().unwrap()).await.unwrap();
    }

    /// What a Game Master's exchange saves beside the play itself.
    async fn journal(&mut self) {
        for _ in 0..12 {
            let id = self.name("journal");
            let content = json!({"kind": "gm_wire_journal", "text": "x".repeat(200)});
            self.save(&id, SessionMessageKind::Evidence, content).await;
        }
    }

    fn sequence(&self) -> i64 {
        let last = "SELECT MAX(sequence) FROM canonical_events WHERE campaign_id = ?";
        self.direct.query_row(last, [CAMPAIGN], |row| row.get(0)).unwrap()
    }

    /// The words of a reply, with the record that its attempt answered this input.
    async fn tells(&mut self, attempt: &str, input: &str) {
        let told = "INSERT INTO canonical_events VALUES (?, ?, 'talk', ?, NULL, '{\"text\":\"On.\"}', \
                    'player_safe', ?, 0)";
        self.direct.execute(told, rusqlite::params![CAMPAIGN, self.sequence() + 1, TURN, attempt]).unwrap();
        let id = self.name("activity");
        let content = json!({"kind": "gm_turn_activity", "activity": "turn_completed", "attempt_id": attempt,
            "basis_message_id": input});
        self.save(&id, SessionMessageKind::Evidence, content).await;
    }

    /// The player's own words. Gives the input's message and attempt.
    async fn says(&mut self) -> (String, String) {
        let (input, attempt) = (self.name("input"), self.name("attempt"));
        let content = json!({"text": "I wait.", "attempt_id": attempt, "turn_id": TURN,
            "canonical_start_sequence": self.sequence()});
        self.save(&input, SessionMessageKind::User, content).await;
        (input, attempt)
    }

    /// The request for an answer to these presses. Gives its message and attempt.
    async fn asks(&mut self, actions: &[String]) -> (String, String) {
        let (request, attempt) = (self.name("request"), self.name("attempt"));
        let content = json!({"kind": "player_action_response", "event": "player_action_response",
            "player_action_id": actions.last(), "player_action_ids": actions, "automatic_response": false,
            "attempt_id": attempt, "turn_id": TURN, "canonical_start_sequence": self.sequence()});
        self.save(&request, SessionMessageKind::Evidence, content).await;
        (request, attempt)
    }

    /// Two moves, there and back, as the player presses them.
    async fn presses(&mut self) -> Vec<String> {
        let owner = AuthoritySequences::new(&self.store, "owner");
        let campaign = CAMPAIGN.to_owned();
        let head = self.store.call(move |store| store.campaign_head(&campaign)).await.unwrap();
        self.count += 1;
        let step = |id: &str, to: i64| {
            json!({"step_id": id,
                "source": {"kind": "panel", "surface_id": "operations.map", "action_id": "move"},
                "selection": {"actor": "operator", "destination": [to, to], "map_revision": 7}})
        };
        let compose = ComposeRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: GM.into(),
            sequence_id: format!("press-{}", self.count),
            expected_revision: head.state.revision.into(),
            steps: json!([step("there", 4), step("back", 3)]),
            expected_version: 0.into(),
        };
        let queue = compose_action_sequence(&owner, &compose, false).await.unwrap();
        let execute = ExecuteRequest {
            campaign_id: CAMPAIGN.into(),
            session_id: GM.into(),
            sequence_id: compose.sequence_id.clone(),
            expected_version: queue["version"].clone(),
            confirmation: queue["confirmation"].as_str().map(str::to_owned),
        };
        let done = execute_action_sequence(&owner, &execute, false).await.unwrap();
        assert_eq!(done["status"], "completed", "{done:?}");
        let ids = done["committed_action_ids"].as_array().unwrap();
        ids.iter().map(|id| id.as_str().unwrap().to_owned()).collect()
    }

    async fn waiting(&self) -> Vec<String> {
        let records = player_action_context(&self.store, CAMPAIGN).await.unwrap();
        records.iter().map(|record| record["action_id"].as_str().unwrap().to_owned()).collect()
    }

    /// Why an answer to this press may not be asked for.
    async fn refusal(&self, action: &str) -> Option<(String, String)> {
        let asked = player_action_response_basis(&self.store, GM, action, false).await;
        asked.err().map(|error| {
            let coded = error.rejection().unwrap();
            (coded.code.to_string(), coded.message.clone())
        })
    }

    /// One stretch of play: presses and their answers, one of them failed and retried, then the
    /// player's own words. Presses left without an answer are over once the Game Master has gone on.
    async fn stretch(&mut self) {
        let first = self.presses().await;
        assert_eq!(self.waiting().await, first);
        let (request, attempt) = self.asks(&first).await;
        assert!(self.waiting().await.is_empty(), "asked for");
        assert_eq!(self.refusal(&first[0]).await.unwrap().0, "player_action_response_started");
        self.journal().await;
        self.tells(&attempt, &request).await;
        assert!(self.waiting().await.is_empty(), "answered");

        let second = self.presses().await;
        assert_eq!(self.waiting().await, second, "a response's words don't end what waits");
        let (request, _failed) = self.asks(&second).await;
        let retry = self.name("retry");
        let content = json!({"kind": "player_action_response_retry", "basis_message_id": request,
            "attempt_id": retry});
        self.save(&format!("player-response-retry-{retry}"), SessionMessageKind::Evidence, content).await;
        self.journal().await;
        let third = self.presses().await;
        self.tells(&retry, &request).await;
        assert_eq!(self.waiting().await, third, "nor do a retried response's");
        assert_eq!(self.refusal(&third[1]).await, None);

        let (input, attempt) = self.says().await;
        self.journal().await;
        assert_eq!(self.waiting().await, third);
        self.tells(&attempt, &input).await;
        assert!(self.waiting().await.is_empty(), "the Game Master's own reply does");
        let (code, words) = self.refusal(&third[0]).await.unwrap();
        assert_eq!(
            (code.as_str(), words.as_str()),
            ("command_rejected", "Sylvia has already responded to this action")
        );
        assert_eq!(self.refusal(&first[1]).await.unwrap().0, "player_action_response_started");
    }

    /// The offer of the one reply that waits, and the rows its page update read.
    async fn offer(&self) -> (Json, u64) {
        let after = Json::from(self.sequence());
        read_meter::start();
        let update = player_projection_update(&self.store, CAMPAIGN, Some(&after), None, &json!([])).await;
        read_meter::finish();
        let rows = read_meter::rows().values().sum();
        assert!(read_meter::whole_histories().is_empty(), "{:?}", read_meter::whole_histories());
        assert!(read_meter::whole_chats().is_empty(), "{:?}", read_meter::whole_chats());
        let ProjectionUpdate::Page { items, .. } = update.unwrap() else {
            panic!("a first page is never stale")
        };
        let mut offers = items.into_iter().filter(|item| item.kind == PlayerProjectionKind::Retry);
        let mut offer = offers.next().expect("the reply waits").safe_payload;
        assert!(offers.next().is_none());
        for identity in ["interruption_id", "failed_attempt_id"] {
            offer.remove(identity).unwrap();
        }
        (Json::Object(offer), rows)
    }

    /// Each way a reply can wait, one after another, and what reading its offer cost.
    async fn waiting_replies(&mut self) -> Vec<u64> {
        let mut costs = Vec::new();
        for (category, plays, mistake) in [
            ("user_cancelled", false, Json::Null),
            ("rate_limited", true, Json::Null),
            ("provider_turn_needs_player", false, json!("the rules rejected its tool call")),
        ] {
            let (input, attempt) = self.says().await;
            self.journal().await;
            if plays {
                self.presses().await;
            }
            let interruption = self.name("interruption");
            self.direct
                .execute(
                    "INSERT INTO narration_interruptions VALUES (?, ?, ?, NULL, ?, 'retryable', NULL, NULL)",
                    [CAMPAIGN, &interruption, TURN, &attempt],
                )
                .unwrap();
            let mut end = json!({"kind": "session_attempt_terminal", "attempt_id": attempt,
                "message_id": input, "turn_id": TURN, "status": "interrupted", "failure_category": category,
                "retryable": true});
            let mut expected = json!({"resolving_retry_id": null, "can_redirect": category == "user_cancelled",
                "saved_changes": plays});
            if !mistake.is_null() {
                end["mistake"] = mistake.clone();
                expected["failure_category"] = category.into();
                expected["mistake"] = mistake;
            }
            self.save(&format!("terminal-{attempt}"), SessionMessageKind::Evidence, end).await;
            let (offer, cost) = self.offer().await;
            assert_eq!(offer, expected, "{category}");
            costs.push(cost);

            // A Retry that fails too: its end names the first message the Retry saved.
            let (retry, first) = (self.name("retry"), self.name("evidence"));
            let content = json!({"kind": "gm_turn_activity", "activity": "turn_started",
                "attempt_id": retry, "basis_message_id": input});
            self.save(&first, SessionMessageKind::Evidence, content).await;
            let failed = "UPDATE narration_interruptions SET failed_attempt_id = ? WHERE interruption_id = ?";
            self.direct.execute(failed, [&retry, &interruption]).unwrap();
            let end = json!({"kind": "session_attempt_terminal", "attempt_id": retry, "message_id": first,
                "turn_id": TURN, "status": "interrupted", "failure_category": "rate_limited",
                "retryable": true});
            self.save(&format!("terminal-{retry}"), SessionMessageKind::Evidence, end).await;
            costs.push(self.offer().await.1);

            // The next Retry goes through, and its words answer what was pressed.
            self.tells(&retry, &input).await;
            let told = self.sequence();
            self.direct
                .execute(
                    "UPDATE narration_interruptions SET status = 'resolved', resolving_retry_id = ?1, \
                     resolved_sequence = ?2 WHERE interruption_id = ?1",
                    rusqlite::params![interruption, told],
                )
                .unwrap();
        }
        costs
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_press_waits_for_its_answer_all_through_a_campaign() {
    let _meter = METER.lock().await;
    let mut play = Play::begin("chat-end-presses").await;
    let rows = |play: &Play| {
        let store = play.store.clone();
        async move {
            read_meter::start();
            player_action_context(&store, CAMPAIGN).await.unwrap();
            read_meter::finish();
            read_meter::rows().values().sum::<u64>()
        }
    };
    for _ in 0..3 {
        play.stretch().await;
    }
    let early = rows(&play).await;
    for _ in 0..12 {
        play.stretch().await;
    }
    let late = rows(&play).await;
    println!("which presses wait: {early} rows early, {late} late");
    play.end().await;
    assert!(late <= early, "{early} rows early in a campaign, {late} late in it");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_waits_offers_the_same_all_through_a_campaign() {
    let _meter = METER.lock().await;
    let mut play = Play::begin("chat-end-replies").await;
    play.stretch().await;
    play.waiting_replies().await;
    let early = play.waiting_replies().await;
    for _ in 0..12 {
        play.stretch().await;
    }
    let late = play.waiting_replies().await;
    println!("what a waiting reply offers: rows {early:?} early, {late:?} late");
    play.end().await;
    // A resolved interruption is one short row more.
    for (early, late) in early.iter().zip(&late) {
        assert!(*late <= early + 40, "{early} rows early in a campaign, {late} late in it");
    }
}
