//! The player's page reads again only when something it shows can have changed
//! (`sylvia_store::display_changes`): each kind of change moves its counter, reads move none, and
//! mechanics committed behind a held presentation point change nothing the page's reads return,
//! which is what lets them skip the reads.
//!
//! The counters are process-wide, so these tests run one at a time.

use flate2::read::GzDecoder;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::Path;
use std::sync::{Arc, Mutex};
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::narration_attempts as narration;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{ActionCommand, LifecycleState, ProseChannel, WriterRole};
use sylvia_domain::session::{ContentKind, SessionMessageKind};
use sylvia_store::display_changes::{
    display_changes, observe_commits, DisplayChanges, HISTORY_ONLY_EVIDENCE, HISTORY_ONLY_MESSAGE_KINDS,
};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "campaign";
const SESSION: &str = "gm";
const OWNER: &str = "owner";

static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A store on its own copy of the narration attempt base database (campaign `campaign`, DM
/// session `gm`).
fn open(name: &str) -> (StoreHandle, StoreThread) {
    let vectors = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/narration_attempt");
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join("display-changes").join(name);
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let mut base = Vec::new();
    GzDecoder::new(std::fs::File::open(vectors.join("base.sqlite3.gz")).unwrap())
        .read_to_end(&mut base)
        .unwrap();
    std::fs::write(&database, base).unwrap();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    store.narration().set_disconnect_grace(5.0).unwrap();
    (store, thread)
}

/// The page's four reads while a response runs, as text.
async fn page_reads(store: &StoreHandle) -> Vec<(&'static str, String)> {
    let history = store.call(|store| store.session_history_page(SESSION, None, 50)).await;
    let start = Json::from(0);
    let projection =
        sylvia_app::authority::player_projection::player_projection_page(store, CAMPAIGN, Some(&start)).await;
    let panels =
        sylvia_app::authority::campaign_panels::presented_campaign_panels(store, CAMPAIGN, None).await;
    let owner = sylvia_app::authority::sequence_owner::AuthoritySequences::new(store, OWNER);
    let sequence = sylvia_app::action_sequences::action_sequence(&owner, SESSION, None).await;
    vec![
        ("session_history_page", format!("{history:?}")),
        ("player_projection_page", format!("{projection:?}")),
        ("campaign_panels", format!("{panels:?}")),
        ("action_sequence", format!("{sequence:?}")),
    ]
}

/// How far each counter moved.
fn moved(before: DisplayChanges, after: DisplayChanges) -> (u64, u64, u64) {
    assert_eq!(before.epoch, after.epoch);
    (after.messages - before.messages, after.campaign - before.campaign, after.gated - before.gated)
}

async fn start(store: &StoreHandle, attempt_id: &str) {
    narration::start_narration_attempt(
        store,
        narration::NarrationStart {
            campaign_id: CAMPAIGN.into(),
            attempt_id: attempt_id.into(),
            turn_id: "turn".into(),
            cancel: Box::new(|| {}),
            last_action_id: None,
            interruption_id: None,
        },
    )
    .await
    .unwrap();
}

async fn say(store: &StoreHandle, attempt_id: &str, words: &str) {
    narration::emit_narration_token(store, CAMPAIGN, attempt_id, ProseChannel::Talk, words, None)
        .await
        .unwrap();
}

/// One `move_unit` mechanic at the campaign's current revision.
async fn move_operator(store: &StoreHandle, action_id: &str, destination: [i64; 2]) {
    let revision = store.call(|store| store.snapshot(CAMPAIGN)).await.unwrap().state.revision;
    let mut parameters = JsonMap::new();
    parameters.insert("actor".into(), "operator".into());
    parameters.insert("destination".into(), Json::from(destination.to_vec()));
    parameters.insert("mode".into(), "careful".into());
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: action_id.into(),
        idempotency_key: format!("idem-{action_id}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: "turn".into(),
        package_id: "synthetic.coordinate".into(),
        tool_name: "move_unit".into(),
        parameters,
        initiating_session_id: None,
    };
    match execute_action(store, OWNER, &command).await.unwrap() {
        ActionExecution::Receipt(_) => {}
        ActionExecution::AwaitingChoice(_) => panic!("move_unit asks no choice"),
    }
}

/// The tables each commit changed while `body` ran.
async fn commits_during<F: std::future::Future<Output = ()>>(body: F) -> Vec<BTreeSet<String>> {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    observe_commits(Some(Box::new(move |tables| sink.lock().unwrap().push(tables.clone()))));
    body.await;
    observe_commits(None);
    let commits = seen.lock().unwrap().clone();
    commits
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reading_moves_no_counter() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("reads");
    let first = page_reads(&store).await;
    let before = display_changes();
    for _ in 0..5 {
        assert_eq!(page_reads(&store).await, first);
    }
    let _ = store.call(|store| store.accepted_campaign_plan(CAMPAIGN)).await;
    assert_eq!(
        moved(before, display_changes()),
        (0, 0, 0),
        "an open campaign nobody changes reads nothing new"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_kind_of_change_moves_its_counter() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("kinds");
    let append = |message_id: &'static str, kind: SessionMessageKind, content: Json| {
        let content = match content {
            Json::Object(map) => map,
            _ => unreachable!(),
        };
        store.call(move |store| store.append_agent_message(SESSION, message_id, kind, &content, None))
    };

    // A message only the session history shows.
    let before = display_changes();
    append("journal-1", SessionMessageKind::Evidence, serde_json::json!({"kind": "gm_wire_journal"}))
        .await
        .unwrap();
    assert_eq!(moved(before, display_changes()), (1, 0, 0), "exchange evidence");

    // Messages the player's other reads look at: the player's input, a stopped attempt.
    for (message_id, kind, content) in [
        ("input-1", SessionMessageKind::User, serde_json::json!({"text": "Go north."})),
        (
            "terminal-1",
            SessionMessageKind::Evidence,
            serde_json::json!({"kind": "session_attempt_terminal", "attempt_id": "gone"}),
        ),
    ] {
        let before = display_changes();
        append(message_id, kind, content).await.unwrap();
        assert_eq!(moved(before, display_changes()), (0, 1, 0), "{message_id}");
    }

    // Activity: campaign work beginning and finishing.
    let before = display_changes();
    let work = store.lanes().work.begin(CAMPAIGN, || async { Ok(LifecycleState::Active) }).await.unwrap();
    assert_eq!(moved(before, display_changes()), (0, 1, 0), "work began");
    let before = display_changes();
    drop(work);
    assert_eq!(moved(before, display_changes()), (0, 1, 0), "work finished");

    // A provisional item: a live attempt's streamed words, each token of them.
    start(&store, "kinds").await;
    let before = display_changes();
    say(&store, "kinds", "The door ").await;
    say(&store, "kinds", "creaks.").await;
    assert_eq!(moved(before, display_changes()).1, 2, "each streamed token shows");

    // The campaign's state: a mechanic while nothing is held shows as it is played.
    let before = display_changes();
    move_operator(&store, "kinds-move", [4, 4]).await;
    let (_, campaign, gated) = moved(before, display_changes());
    assert!(campaign + gated >= 1, "a mechanic with no held point is read again");

    // The Retry offer: the attempt interrupted.
    let before = display_changes();
    narration::interrupt_narration(&store, CAMPAIGN, "kinds").await.unwrap();
    assert!(moved(before, display_changes()).1 >= 1, "an interruption and its Retry offer show");
}

/// The held-point exclusion: mechanics a live response commits behind its presentation point
/// change nothing the page's four reads return, so the page need not read again for them; moving
/// the point is itself a campaign change.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn mechanics_behind_a_held_point_change_no_read() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("held");
    // The campaign schema's one-time additions, which a first mechanic would otherwise commit
    // first (a campaign change).
    store.call(|store| store.ensure_campaign_schema(&*store.connect()?)).await.unwrap();
    start(&store, "held").await;
    say(&store, "held", "Before. ").await;
    narration::flush_narration(&store, CAMPAIGN, "held").await.unwrap();
    assert!(narration::present_narration(&store, CAMPAIGN, "held", &[]).await.unwrap().is_empty());
    assert!(store.narration().presentation(CAMPAIGN).is_some(), "the point is held");

    let shown = page_reads(&store).await;
    // The GM must see the move on its next tool discovery even while the player does not.
    let reads = sylvia_app::authority::campaign_reads::CampaignReads::new(store.clone());
    let head = reads.campaign_head(CAMPAIGN).await.unwrap();
    let visible = reads.model_context_snapshot(CAMPAIGN).await.unwrap();
    assert_eq!(reads.clone().campaign_head(CAMPAIGN).await.unwrap(), head);
    assert_eq!(reads.model_context_snapshot(CAMPAIGN).await.unwrap(), visible);
    let before = display_changes();
    let commits = commits_during(move_operator(&store, "held-move", [4, 4])).await;
    let after = display_changes();
    for ((read, was), (_, now)) in shown.iter().zip(page_reads(&store).await) {
        assert_eq!(*was, now, "{read} changed for a mechanic behind the held point");
    }
    assert_eq!(commits.len(), 1, "one commit: {commits:?}");
    assert_eq!(moved(before, after), (0, 0, 1), "a held mechanic is a gated change only: {commits:?}");

    let next = reads.campaign_head(CAMPAIGN).await.unwrap();
    assert!(next.state.revision > head.state.revision);
    assert_eq!(next, store.call(|s| s.campaign_head(CAMPAIGN)).await.unwrap());
    let projected = reads.model_context_snapshot(CAMPAIGN).await.unwrap();
    assert_ne!(visible, projected);
    assert_eq!(
        projected,
        sylvia_app::authority::snapshots::model_context_snapshot(&store, CAMPAIGN).await.unwrap()
    );

    // Presenting it moves the point: a campaign change, and the reads show the mechanic.
    let before = display_changes();
    narration::present_narration(&store, CAMPAIGN, "held", &[]).await.unwrap();
    assert!(moved(before, display_changes()).1 >= 1);
    assert_ne!(page_reads(&store).await[1], shown[1], "the presented mechanic shows");

    // The attempt's end drops the point.
    let before = display_changes();
    narration::complete_narration_attempt(&store, CAMPAIGN, "held").await.unwrap();
    assert!(moved(before, display_changes()).1 >= 1);
}

/// A Game Master session's presentation gives the session its references to what it
/// presents before it moves the point. The story is never behind the panels: when the session
/// cannot be given them, the point stays and the panels still show the earlier state.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_presentation_gives_the_story_its_references_before_the_panels_move() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("story-first");
    store.call(|store| store.ensure_campaign_schema(&*store.connect()?)).await.unwrap();
    start(&store, "story-first").await;
    say(&store, "story-first", "Before. ").await;
    narration::flush_narration(&store, CAMPAIGN, "story-first").await.unwrap();
    let first = narration::present_narration_to_session(&store, CAMPAIGN, "story-first", SESSION, &[]).await;
    assert!(first.unwrap().is_empty(), "the first presentation only sets the point");
    let point = store.narration().presentation(CAMPAIGN).expect("the point is held").sequence;

    // A mechanic and then words behind the point: what the next presentation shows.
    move_operator(&store, "story-first-move", [4, 4]).await;
    say(&store, "story-first", "The operator steps into the light.").await;
    let shown = page_reads(&store).await;

    // The story cannot be given the references: the point stays, and so do the panels.
    let refused =
        narration::present_narration_to_session(&store, CAMPAIGN, "story-first", "no-such-session", &[])
            .await;
    assert!(refused.is_err(), "{refused:?}");
    assert_eq!(store.narration().presentation(CAMPAIGN).unwrap().sequence, point, "the point stays");
    assert_eq!(page_reads(&store).await[2], shown[2], "the panels stay with the story");

    // Given them, the session has the words before the result card, and then the point moves.
    let presented =
        narration::present_narration_to_session(&store, CAMPAIGN, "story-first", SESSION, &[]).await.unwrap();
    let kinds: Vec<&str> = presented.iter().map(|event| event.event_type.as_str()).collect();
    assert_eq!(kinds.first(), Some(&"talk"), "the words lead: {kinds:?}");
    assert!(kinds.len() >= 2, "the words and the mechanic: {kinds:?}");
    let history = store.call(|store| store.session_history_page(SESSION, None, 50)).await.unwrap();
    let referenced: Vec<i64> = history
        .messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::CanonicalReference)
        .filter_map(|message| message.canonical_sequence())
        .collect();
    let expected: Vec<i64> = presented.iter().map(|event| event.sequence).collect();
    assert!(referenced.ends_with(&expected), "the session's references, in story order: {referenced:?}");
    let moved_to = store.narration().presentation(CAMPAIGN).unwrap().sequence;
    assert_eq!(moved_to, presented.iter().map(|event| event.sequence).max().unwrap());
    assert_ne!(page_reads(&store).await[2], shown[2], "the panels show the presented mechanic");
    narration::complete_narration_attempt(&store, CAMPAIGN, "story-first").await.unwrap();
}

/// A roll is seen before the words that tell how it turned out: the beat's words lead, and each
/// line the Ruleset wrote follows the last event of its own action, in whatever order the lines
/// are given. A line for an action that shows nothing here comes last.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_line_the_ruleset_wrote_follows_its_own_result() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("lines-follow");
    store.call(|store| store.ensure_campaign_schema(&*store.connect()?)).await.unwrap();
    start(&store, "lines-follow").await;
    narration::present_narration_to_session(&store, CAMPAIGN, "lines-follow", SESSION, &[]).await.unwrap();
    move_operator(&store, "first-move", [4, 4]).await;
    move_operator(&store, "second-move", [5, 4]).await;
    say(&store, "lines-follow", "Two steps, one after the other.").await;
    let line =
        |action: &str, text: &str| narration::ResultLine { action_id: action.into(), text: text.into() };
    let lines = [
        line("second-move", "The second step lands."),
        line("no-such-action", "The dust settles."),
        line("first-move", "The first step lands."),
        line("first-move", "A board creaks."),
    ];
    let presented =
        narration::present_narration_to_session(&store, CAMPAIGN, "lines-follow", SESSION, &lines)
            .await
            .unwrap();
    let mut story: Vec<String> = Vec::new();
    for event in &presented {
        let step = match event.safe_payload.get("text").and_then(Json::as_str) {
            Some(text) if event.event_type.as_str() == "talk" => text.to_owned(),
            _ => event.action_id.clone().unwrap_or_default(),
        };
        if story.last() != Some(&step) {
            story.push(step);
        }
    }
    assert_eq!(
        story,
        [
            "Two steps, one after the other.",
            "first-move",
            "The first step lands.",
            "A board creaks.",
            "second-move",
            "The second step lands.",
            "The dust settles.",
        ]
    );
    let history = store.call(|store| store.session_history_page(SESSION, None, 50)).await.unwrap();
    let referenced: Vec<i64> =
        history.messages.iter().filter_map(|message| message.canonical_sequence()).collect();
    let expected: Vec<i64> = presented.iter().map(|event| event.sequence).collect();
    assert!(referenced.ends_with(&expected), "the session reads in the same order: {referenced:?}");
    narration::complete_narration_attempt(&store, CAMPAIGN, "lines-follow").await.unwrap();
}

/// The code of the reads the page skips when only history-only messages arrived: the player
/// projection, the campaign panels and the action sequence, and the store reads they make.
const SKIPPED_READERS: [&str; 15] = [
    "crates/sylvia-app/src/action_sequences.rs",
    "crates/sylvia-app/src/authority/campaign_panels.rs",
    "crates/sylvia-app/src/authority/content_reads.rs",
    "crates/sylvia-app/src/authority/direct_actions.rs",
    "crates/sylvia-app/src/authority/narration_attempts.rs",
    "crates/sylvia-app/src/authority/player_projection.rs",
    "crates/sylvia-app/src/authority/player_reads.rs",
    "crates/sylvia-app/src/authority/sequence_owner.rs",
    "crates/sylvia-app/src/authority/turn_reads.rs",
    "crates/sylvia-store/src/actions.rs",
    "crates/sylvia-store/src/interruptions.rs",
    "crates/sylvia-store/src/mechanics_choices.rs",
    "crates/sylvia-store/src/narration.rs",
    "crates/sylvia-store/src/player_reads.rs",
    "crates/sylvia-store/src/snapshots.rs",
];

/// Files that may name a history-only evidence kind, and why.
const NAMING_ALLOWED: [(&str, &str); 5] = [
    ("crates/sylvia-store/src/display_changes.rs", "the lists themselves"),
    ("crates/sylvia-store/src/sessions.rs", "the session history page itself"),
    ("crates/sylvia-store/src/export.rs", "a campaign export, which the page never polls"),
    ("crates/sylvia-commands/src/owner_json.rs", "how the session history shows them"),
    ("crates/sylvia-app/src/context_markers.rs", "the markers the session history shows for two of them"),
];

fn workspace() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn rust_files(folder: &Path, found: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The classifier's lists and the readers come from one definition: the player's reads match
/// session messages by [`ContentKind`] and by [`SessionMessageKind`], so a listed kind a reader
/// started to use would have to be a `ContentKind`, or be named in a reader's code.
#[test]
fn no_skipped_read_uses_a_history_only_kind() {
    for kind in ContentKind::ALL {
        assert!(
            !HISTORY_ONLY_EVIDENCE.contains(&kind.as_str()),
            "{kind} is a kind the player's reads match on, so it cannot be history-only"
        );
    }
    let root = workspace();
    for reader in SKIPPED_READERS {
        let code =
            std::fs::read_to_string(root.join(reader)).unwrap_or_else(|error| panic!("{reader}: {error}"));
        for kind in HISTORY_ONLY_MESSAGE_KINDS {
            let variant = format!("{kind:?}");
            for named in [format!("SessionMessageKind::{variant}"), format!("kind = '{}'", kind.as_str())] {
                assert!(!code.contains(&named), "{reader} reads {named}, which the page skips reading for");
            }
        }
    }
    let mut files = Vec::new();
    for name in ["sylvia-app", "sylvia-store", "sylvia-commands", "sylvia-owner"] {
        let crate_folder = format!("crates/{name}/src");
        rust_files(&root.join(crate_folder), &mut files);
    }
    for file in files {
        let relative = file.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if NAMING_ALLOWED.iter().any(|(allowed, _)| *allowed == relative) {
            continue;
        }
        let code = std::fs::read_to_string(&file).unwrap();
        for kind in HISTORY_ONLY_EVIDENCE {
            for named in [format!("\"{kind}\""), format!("'{kind}'")] {
                assert!(!code.contains(&named), "{relative} names {named}, which the page skips reading for");
            }
        }
    }
}

/// Append each of `rows` to the GM session and check it changes none of the reads the page then
/// skips and moves only the messages counter.
async fn append_history_only(store: &StoreHandle, rows: &[(SessionMessageKind, Json)], stage: &str) {
    for (index, (kind, content)) in rows.iter().enumerate() {
        let (kind, Json::Object(content)) = (*kind, content.clone()) else { unreachable!() };
        let label = format!("{stage}: {kind} {content:?}");
        let message_id = format!("{stage}-{index}").replace(' ', "-");
        let shown = page_reads(store).await;
        let before = display_changes();
        store
            .call(move |store| store.append_agent_message(SESSION, &message_id, kind, &content, None))
            .await
            .unwrap();
        let after = display_changes();
        for ((read, was), (_, now)) in shown.iter().zip(page_reads(store).await).skip(1) {
            assert_eq!(*was, now, "{label}: {read} changed");
        }
        assert_eq!(moved(before, after), (1, 0, 0), "{label}");
    }
}

/// The same, by what the reads return: a message of each listed kind leaves the projection,
/// panels and action sequence as they were, and moves only the messages counter, before and
/// while a Retry offer reads the interrupted attempt's messages.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn history_only_messages_change_no_skipped_read() {
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("history-only");
    let mut rows: Vec<(SessionMessageKind, Json)> = HISTORY_ONLY_MESSAGE_KINDS
        .iter()
        .map(|kind| (*kind, serde_json::json!({"text": "Words.", "attempt_id": "tie"})))
        .collect();
    rows.extend(HISTORY_ONLY_EVIDENCE.iter().map(|kind| {
        (
            SessionMessageKind::Evidence,
            serde_json::json!({"kind": kind, "attempt_id": "tie", "action_id": "tie"}),
        )
    }));
    append_history_only(&store, &rows, "no attempt").await;
    start(&store, "tie").await;
    say(&store, "tie", "The door ").await;
    narration::interrupt_narration(&store, CAMPAIGN, "tie").await.unwrap();
    assert!(
        page_reads(&store).await[1].1.contains("\"tie\""),
        "the projection shows the interrupted attempt's Retry offer"
    );
    append_history_only(&store, &rows, "retry offer").await;
}

/// A pending tool is a mechanic being played: while a live response holds the campaign's
/// presentation point the page does not show it yet (nor its result), so it changes no read and
/// moves no counter; with no point held it shows, and its coming and going are campaign changes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_held_point_hides_its_pending_tools() {
    use sylvia_domain::authority::{PlayerProjection, PlayerProjectionKind};
    let _one = ONE_AT_A_TIME.lock().await;
    let (store, _thread) = open("pending");
    let state = store.narration();
    let pending = PlayerProjection {
        kind: PlayerProjectionKind::PendingTool,
        sequence: None,
        text: None,
        safe_payload: JsonMap::new(),
        collapsed_by_default: true,
        provisional: true,
        action_id: Some("pending-move".into()),
        attempt_id: None,
    };
    let key = (CAMPAIGN.to_owned(), "pending-move".to_owned());
    let shows_pending = || {
        state
            .provisional_projection(CAMPAIGN)
            .iter()
            .any(|item| item.kind == PlayerProjectionKind::PendingTool)
    };

    let before = display_changes();
    state.with(|inner| inner.pending_tools.push((key.clone(), pending.clone())));
    assert!(shows_pending(), "with no point held a pending tool shows");
    state.with(|inner| inner.pending_tools.retain(|(known, _)| *known != key));
    assert_eq!(moved(before, display_changes()), (0, 2, 0), "it came and went");

    start(&store, "pending").await;
    say(&store, "pending", "Before. ").await;
    narration::flush_narration(&store, CAMPAIGN, "pending").await.unwrap();
    narration::present_narration(&store, CAMPAIGN, "pending", &[]).await.unwrap();
    assert!(state.presentation(CAMPAIGN).is_some(), "the point is held");
    let before = display_changes();
    state.with(|inner| inner.pending_tools.push((key.clone(), pending.clone())));
    assert!(!shows_pending(), "a held point hides the pending tool");
    state.with(|inner| inner.pending_tools.retain(|(known, _)| *known != key));
    assert_eq!(moved(before, display_changes()), (0, 0, 0), "nothing the page shows changed");
}
