//! A redirected turn that stops at a player choice reopens (#467; differences.md row 61).
//!
//! The owner calls are the session loop's on that path. A GM turn commits an action and the
//! player stops it (an interruption naming that action). The player sends new input, which
//! redirects the interruption to a new attempt started with the interruption's action
//! (`run_dm_provider`). The GM's first tool call then waits for a player choice: the loop flushes
//! the attempt's prose and completes it at once, with no TALK left and no new action bound
//! (`DmEvents`, `ActionExecution::AwaitingChoice`). The completion resolves the interruption by
//! its action's last event. Python's store refused that database on the next open.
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

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redirect_that_stops_at_a_choice_reopens() {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/narration_attempt");
    let record: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(vectors.join("narration_attempt_runs.json")).unwrap())
            .unwrap();
    let owner_id = record["owner_id"].as_str().unwrap().to_owned();
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("narration-redirect-choice");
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

    // The GM narrates, commits an action, and the player presses Stop.
    narration::start_narration_attempt(&store, start("a1", None, None)).await.unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "a1", ProseChannel::Talk, "The gate groans.", None)
        .await
        .unwrap();
    narration::flush_narration(&store, CAMPAIGN, "a1").await.unwrap();
    let mut parameters = sylvia_base::JsonMap::new();
    parameters.insert("actor".into(), "operator".into());
    parameters.insert("destination".into(), json!([4, 4]));
    parameters.insert("mode".into(), "careful".into());
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: "act1".into(),
        idempotency_key: "idem-act1".into(),
        owner_id: owner_id.clone(),
        writer: WriterRole::Dm,
        expected_revision: 0,
        turn_id: "turn".into(),
        package_id: "synthetic.coordinate".into(),
        tool_name: "move_unit".into(),
        parameters,
        initiating_session_id: None,
    };
    let ActionExecution::Receipt(receipt) = execute_action(&store, &owner_id, &command).await.unwrap() else {
        panic!("move_unit commits")
    };
    narration::bind_narration_action(&store, CAMPAIGN, "a1", &receipt.action_id).await.unwrap();
    let stopped = narration::interrupt_narration(&store, CAMPAIGN, "a1").await.unwrap();
    assert_eq!(stopped.last_action_id.as_deref(), Some("act1"));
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

    // The player's new input redirects the stopped turn to `r1`.
    let input = map(json!({
        "text": "I wait by the gate.",
        "turn_id": "turn",
        "attempt_id": "r1",
        "redirect_interruption_id": stopped.interruption_id,
    }));
    narration::redirect_narration(&store, "gm", "m-redirect", &input, &stopped.interruption_id)
        .await
        .unwrap();
    narration::start_narration_attempt(&store, start("r1", Some("act1"), Some(&stopped.interruption_id)))
        .await
        .unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "r1", ProseChannel::Talk, "You hear steps.", None)
        .await
        .unwrap();
    // The GM's tool call: the loop flushes, the action awaits a choice, the loop completes.
    narration::flush_narration(&store, CAMPAIGN, "r1").await.unwrap();
    narration::complete_narration_attempt(&store, CAMPAIGN, "r1").await.unwrap();

    let resolved =
        narration::narration_interruption(&store, CAMPAIGN, &stopped.interruption_id).await.unwrap();
    let campaign = CAMPAIGN.to_owned();
    let events = store.call(move |store| store.snapshot(&campaign)).await.unwrap().events;
    let last_of_act1 = events.iter().rev().find(|event| event.action_id.as_deref() == Some("act1")).unwrap();
    assert!(!resolved.retryable);
    assert_eq!(resolved.resolved_sequence, Some(last_of_act1.sequence), "resolved by its action");
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();

    // The owner opens the campaign again.
    let mut reopened = AuthorityStore::open_for_application_owner(&database, None)
        .unwrap_or_else(|error| panic!("the campaign must reopen: {:?}", error.at_startup()));
    reopened.close();
    let _ = std::fs::remove_dir_all(folder);
}
