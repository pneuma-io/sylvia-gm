//! A reply that goes on from a stopped turn ends that turn whatever it saved last, and the
//! campaign reopens (`differences.md`).
//!
//! The owner calls are the session loop's on that path. A GM turn commits an action and the player
//! stops it (an interruption naming that action). The player sends new input, which redirects the
//! interruption to a new attempt started with the interruption's action (`run_dm_provider`). The
//! GM's first tool call then waits for a player choice: the loop flushes the attempt's prose and
//! completes it at once, with no TALK left and no new action bound (`DmEvents`,
//! `ActionExecution::AwaitingChoice`). The completion resolves the interruption by its action's
//! last event. 0.4.1's store refused that database on the next open.
//!
//! The same completion with no words left to save also ends a reply whose closing scene was shown
//! before its records. When that reply committed an action of its own, or followed a turn that had
//! committed none, its words end the stopped turn; until 0.5 the owner refused, and a reply told
//! to its end was called a failure. A button pressed after the stop goes on from it the same way.
//!
//! The base is the narration attempt vectors' database: campaign `campaign`, TURN `turn`, GM
//! session `gm`, and a synthetic `move_unit` tool that commits.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::narration_attempts as narration;
use sylvia_domain::authority::{ActionCommand, ProseChannel, WriterRole};
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign";

fn start(attempt: &str, last_action: Option<&str>, interruption: Option<&str>) -> narration::NarrationStart {
    narration::NarrationStart {
        campaign_id: CAMPAIGN.into(),
        attempt_id: attempt.into(),
        turn_id: "turn".into(),
        cancel: Box::new(|| {}),
        last_action_id: last_action.map(str::to_owned),
        interruption_id: interruption.map(str::to_owned),
    }
}

fn map(value: serde_json::Value) -> sylvia_base::JsonMap {
    value.as_object().unwrap().clone()
}

/// `move_unit` by the GM or, for a pressed button, the player, bound to nothing yet.
async fn act(store: &StoreHandle, owner_id: &str, action_id: &str, revision: i64) {
    let mut parameters = sylvia_base::JsonMap::new();
    parameters.insert("actor".into(), "operator".into());
    parameters.insert("destination".into(), json!([4 + revision, 4]));
    parameters.insert("mode".into(), "careful".into());
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: action_id.into(),
        idempotency_key: format!("idem-{action_id}"),
        owner_id: owner_id.into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: "turn".into(),
        package_id: "synthetic.coordinate".into(),
        tool_name: "move_unit".into(),
        parameters,
        initiating_session_id: None,
    };
    let ActionExecution::Receipt(_) = execute_action(store, owner_id, &command).await.unwrap() else {
        panic!("move_unit commits")
    };
}

/// How the player goes on from the stopped turn, and what the reply does.
struct GoesOn {
    name: &'static str,
    /// The stopped turn committed `act1`.
    stopped_after_action: bool,
    /// The player pressed a button (`act2`) instead of sending a message.
    pressed: bool,
    /// The reply commits an action of its own (`act3`) after its words.
    acts: bool,
    /// The event that ends the stopped turn: `act1`'s last, or the reply's words.
    ended_by_words: bool,
}

async fn goes_on(case: GoesOn) {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/narration_attempt");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("narration_attempt_runs.json")).unwrap())
            .unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("sylvia-app")
        .join(format!("narration-redirect-{}", case.name));
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("base.sqlite3.gz")).unwrap())
        .read_to_end(&mut bytes)
        .unwrap();
    std::fs::write(&database, bytes).unwrap();

    let path = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap();
    store.narration().set_disconnect_grace(5.0).unwrap();

    // The GM narrates, may commit an action, and the player presses Stop.
    let mut revision = 0;
    narration::start_narration_attempt(&store, start("a1", None, None)).await.unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "a1", ProseChannel::Talk, "The gate groans.", None)
        .await
        .unwrap();
    narration::flush_narration(&store, CAMPAIGN, "a1").await.unwrap();
    if case.stopped_after_action {
        act(&store, &owner_id, "act1", revision).await;
        revision += 1;
        narration::bind_narration_action(&store, CAMPAIGN, "a1", "act1").await.unwrap();
    }
    let stopped = narration::interrupt_narration(&store, CAMPAIGN, "a1").await.unwrap();
    assert_eq!(stopped.last_action_id.as_deref(), case.stopped_after_action.then_some("act1"));
    let terminal = map(json!({
        "kind": "session_attempt_terminal",
        "attempt_id": "a1",
        "failure_category": "user_cancelled",
    }));
    store
        .call(move |store| {
            store.append_agent_message("gm", "terminal-a1", SessionMessageKind::Evidence, &terminal, None)
        })
        .await
        .unwrap();

    // The player's new input, or the response to the button they pressed, goes on as `r1`.
    let mut last_action = stopped.last_action_id.clone();
    let mut input = map(json!({
        "text": "I wait by the gate.",
        "turn_id": "turn",
        "attempt_id": "r1",
        "redirect_interruption_id": stopped.interruption_id,
    }));
    if case.pressed {
        act(&store, &owner_id, "act2", revision).await;
        revision += 1;
        last_action = Some("act2".into());
        input.remove("text");
        input.insert("kind".into(), "player_action_response".into());
        input.insert("player_action_id".into(), "act2".into());
        input.insert("discarded_interruption".into(), true.into());
    }
    narration::redirect_narration(&store, "gm", "m-redirect", &input, &stopped.interruption_id)
        .await
        .unwrap();
    let context = store.call(|store| store.session_context("gm")).await.unwrap();
    let saved = context.messages.iter().find(|message| message.message_id() == "m-redirect").unwrap();
    let kind = if case.pressed { SessionMessageKind::Evidence } else { SessionMessageKind::User };
    assert_eq!(saved.kind(), kind, "a pressed button is never saved as the player's words");
    narration::start_narration_attempt(
        &store,
        start("r1", last_action.as_deref(), Some(&stopped.interruption_id)),
    )
    .await
    .unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "r1", ProseChannel::Talk, "You hear steps.", None)
        .await
        .unwrap();
    // The words are saved before the loop completes the attempt with none left.
    narration::flush_narration(&store, CAMPAIGN, "r1").await.unwrap();
    if case.acts {
        act(&store, &owner_id, "act3", revision).await;
        narration::bind_narration_action(&store, CAMPAIGN, "r1", "act3").await.unwrap();
    }
    narration::complete_narration_attempt(&store, CAMPAIGN, "r1").await.unwrap();

    let resolved =
        narration::narration_interruption(&store, CAMPAIGN, &stopped.interruption_id).await.unwrap();
    let campaign = CAMPAIGN.to_owned();
    let events = store.call(move |store| store.snapshot(&campaign)).await.unwrap().events;
    let last = |wanted: &dyn Fn(&sylvia_domain::authority::CanonicalEvent) -> bool| {
        events.iter().rev().find(|event| wanted(event)).map(|event| event.sequence)
    };
    let ended_by = if case.ended_by_words {
        last(&|event| event.attempt_id.as_deref() == Some("r1"))
    } else {
        last(&|event| event.action_id.as_deref() == Some("act1"))
    };
    assert!(!resolved.retryable, "{}", case.name);
    assert!(ended_by.is_some() && resolved.resolved_sequence == ended_by, "{}", case.name);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();

    // The owner opens the campaign again.
    let mut reopened = AuthorityStore::open_for_application_owner(&database, None)
        .unwrap_or_else(|error| panic!("{} must reopen: {:?}", case.name, error.at_startup()));
    reopened.close();
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redirect_that_stops_at_a_choice_reopens() {
    goes_on(GoesOn {
        name: "choice",
        stopped_after_action: true,
        pressed: false,
        acts: false,
        ended_by_words: false,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_that_acts_after_its_last_words_ends_the_stopped_turn() {
    for (name, stopped_after_action) in [("acts-after-action", true), ("acts-after-words", false)] {
        goes_on(GoesOn { name, stopped_after_action, pressed: false, acts: true, ended_by_words: true })
            .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reply_of_words_alone_ends_a_turn_stopped_before_any_action() {
    goes_on(GoesOn {
        name: "words-alone",
        stopped_after_action: false,
        pressed: false,
        acts: false,
        ended_by_words: true,
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_pressed_button_ends_the_stopped_turn() {
    for (name, stopped_after_action, acts) in
        [("pressed", false, false), ("pressed-after-action", true, false), ("pressed-and-acts", true, true)]
    {
        goes_on(GoesOn { name, stopped_after_action, pressed: true, acts, ended_by_words: true }).await;
    }
}
