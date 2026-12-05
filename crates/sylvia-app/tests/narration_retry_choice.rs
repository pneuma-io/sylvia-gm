//! A Retry or redirected turn that stops at a player choice presents the choice's prompt as its
//! TALK and resolves its interruption by it (#696; differences.md row 63).
//!
//! The owner calls are the session loop's when a GM turn is stopped and the player's new input
//! redirects it: the stopped attempt's interruption is given to the new attempt (the redirect
//! sets `resolving_retry_id`, here through `reserve_retry`, which sets the same column), the new
//! attempt starts as its Retry with the interruption's action, streams prose, and its tool call
//! waits for a player choice. The loop flushes the prose before the tool call and completes the
//! attempt at once (`DmEvents`, `ActionExecution::AwaitingChoice`), with no TALK left. Python:
//! - refused the completion when the stopped turn had committed no action ("A successful Retry
//!   must produce TALK or an action result");
//! - refused it when the new attempt had committed its own action first ("Retry resolution does
//!   not name retry chronology");
//! - resolved by the stopped turn's action otherwise, which its store then refused on the next
//!   open (#467).
//!
//! The base is the choice resolution vectors' database: campaign `campaign-one` and the synthetic
//! clockwork package, whose `advance` waits for a choice (`signal-response`) before it commits.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::actions::{execute_action, resolve_mechanics_choice, ActionExecution};
use sylvia_app::authority::narration_attempts as narration;
use sylvia_domain::authority::{
    ActionCommand, CanonicalEventType, ProseChannel, ResolveMechanicsChoiceCommand, WriterRole,
};
use sylvia_store::{AuthorityStore, StoreHandle};

const CAMPAIGN: &str = "campaign-one";
const TURN: &str = "turn-campaign-one";
const OWNER: &str = "choice-runs";

fn start(attempt: &str, last_action: Option<&str>, interruption: Option<&str>) -> narration::NarrationStart {
    narration::NarrationStart {
        campaign_id: CAMPAIGN.into(),
        attempt_id: attempt.into(),
        turn_id: TURN.into(),
        cancel: Box::new(|| {}),
        last_action_id: last_action.map(str::to_owned),
        interruption_id: interruption.map(str::to_owned),
    }
}

/// The clockwork's `advance`, which waits for its choice.
async fn advance(store: &StoreHandle, action_id: &str, steps: i64, revision: i64) -> ActionExecution {
    let mut parameters = sylvia_base::JsonMap::new();
    parameters.insert("steps".into(), json!(steps));
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: action_id.into(),
        idempotency_key: format!("key-{action_id}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: TURN.into(),
        package_id: "synthetic.clockwork".into(),
        tool_name: "advance".into(),
        parameters,
        initiating_session_id: None,
    };
    execute_action(store, OWNER, &command).await.unwrap()
}

/// One committed action: `advance` with its choice answered.
async fn commit(store: &StoreHandle, action_id: &str, revision: i64) {
    let ActionExecution::AwaitingChoice(_) = advance(store, action_id, 2, revision).await else {
        panic!("advance waits for its choice")
    };
    let answer = ResolveMechanicsChoiceCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: action_id.into(),
        resolution_id: format!("res-{action_id}"),
        owner_id: OWNER.into(),
        expected_revision: revision,
        choice_id: "signal-response".into(),
        option_id: "echo".into(),
        session_id: None,
        choice_sequence: 0,
    };
    let ActionExecution::Receipt(_) = resolve_mechanics_choice(store, OWNER, &answer).await.unwrap() else {
        panic!("the answer commits")
    };
}

/// A stopped turn redirected to `r1`, which stops at a choice; the stopped turn and `r1` each
/// commit an action first when asked. `r1` completes with the choice's prompt as its TALK, which
/// resolves the interruption, and the campaign reopens.
async fn redirected_to_a_choice(name: &str, stopped_commits: bool, redirect_commits: bool) {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/choice_resolution");
    let folder =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(format!("retry-choice-{name}"));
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
    let mut revision = 0;

    // The GM's turn, stopped by the player.
    narration::start_narration_attempt(&store, start("a1", None, None)).await.unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "a1", ProseChannel::Talk, "The clock ticks.", None)
        .await
        .unwrap();
    narration::flush_narration(&store, CAMPAIGN, "a1").await.unwrap();
    if stopped_commits {
        commit(&store, "act-stopped", revision).await;
        revision += 1;
        narration::bind_narration_action(&store, CAMPAIGN, "a1", "act-stopped").await.unwrap();
    }
    let stopped = narration::interrupt_narration(&store, CAMPAIGN, "a1").await.unwrap();
    let interruption = stopped.interruption_id.clone();
    let (campaign, reserved) = (CAMPAIGN.to_owned(), interruption.clone());
    store.call(move |store| store.reserve_retry(&campaign, &reserved, "r1")).await.unwrap();

    // The redirected attempt streams prose, may commit, then stops at a choice.
    let last_action = stopped.last_action_id.as_deref();
    narration::start_narration_attempt(&store, start("r1", last_action, Some(&interruption))).await.unwrap();
    narration::emit_narration_token(&store, CAMPAIGN, "r1", ProseChannel::Talk, "Gears turn.", None)
        .await
        .unwrap();
    narration::flush_narration(&store, CAMPAIGN, "r1").await.unwrap();
    if redirect_commits {
        commit(&store, "act-redirect", revision).await;
        revision += 1;
        narration::bind_narration_action(&store, CAMPAIGN, "r1", "act-redirect").await.unwrap();
        narration::flush_narration(&store, CAMPAIGN, "r1").await.unwrap();
    }
    let steps = if revision == 0 { 2 } else { 4 };
    let ActionExecution::AwaitingChoice(choice) = advance(&store, "act-choice", steps, revision).await else {
        panic!("{name}: the tool call waits for a choice")
    };
    let events = narration::complete_narration_attempt(&store, CAMPAIGN, "r1")
        .await
        .unwrap_or_else(|error| panic!("{name}: the completion must succeed: {error:?}"));

    let prompt = events.last().unwrap_or_else(|| panic!("{name}: the attempt's events"));
    assert_eq!(prompt.event_type, CanonicalEventType::Talk, "{name}");
    assert_eq!(prompt.safe_payload.get("text"), Some(&json!(choice.choice.prompt)), "{name}");
    let resolved = narration::narration_interruption(&store, CAMPAIGN, &interruption).await.unwrap();
    assert!(!resolved.retryable, "{name}");
    assert_eq!(resolved.resolved_sequence, Some(prompt.sequence), "{name}: resolved by the prompt");
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let mut reopened = AuthorityStore::open_for_application_owner(&database, None)
        .unwrap_or_else(|error| panic!("{name}: the campaign must reopen: {:?}", error.at_startup()));
    reopened.close();
    let _ = std::fs::remove_dir_all(folder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turn_without_an_action() {
    redirected_to_a_choice("no-action", false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_redirect_that_commits_its_own_action_first() {
    redirected_to_a_choice("own-action", false, true).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_turn_with_an_action() {
    redirected_to_a_choice("stopped-action", true, false).await;
}
