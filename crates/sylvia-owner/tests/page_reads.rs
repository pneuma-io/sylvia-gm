//! What the player's page reads after a call to the rules hardly grows with the campaign.
//!
//! While a reply runs, the page asks twice a second whether anything changed, and after every call
//! to the rules it reads its part of the story, the panels and the buttons again. The Game Master's
//! next call waits for those reads. So a read that searches the whole chat makes every reply of a
//! long campaign slower.
//!
//! One campaign is counted early and again after ten times as much play. Only its history is
//! longer. The count is the bytes this process read (SQLite opens a new connection for each store
//! call, so it reads the pages it looks at from the file again) and SQLite's own steps. The bytes
//! are the process's, so this file holds one test.

use serde_json::json;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::construction_handoff::{
    admit_campaign_plan, handoff_builder_to_dm, AdmitPlan, HandoffRequest,
};
use sylvia_app::authority::narration_attempts::{
    complete_narration_attempt, emit_narration_token, start_narration_attempt, NarrationStart,
};
use sylvia_app::authority::{snapshots, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignContinuityCommand, ProseChannel, WriterRole};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::{
    BuilderEvidence, EvidenceSourceKind, PlanAcceptanceStatus, PlanValidationOutcome, SessionMessageKind,
};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_store::campaigns::current_lock_record;
use sylvia_store::read_meter::{self, Steps};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "campaign";
const GM: &str = "gm";
const TURN: &str = "opening-turn";

/// The rounds before the first count: more than a page of the story.
const EARLY: usize = 12;

/// The rounds before the second.
const LATE: usize = 120;

/// What a read may grow by for each round more. A round leaves small records some reads go through: the
/// player's queue, the thought, the facts. Measured, in bytes for each round: the panels 10,240, the
/// queue 9,823, the newest story 5,689, the story before it 5,651, what is told 455, the buttons 379.
/// A read that opens the round's request as well passes this by far.
const ROUND: u64 = 12 * 1024;

/// The record a Game Master's request leaves in the chat, in bytes: more than three times `ROUND`.
const REQUEST: usize = 40 * 1024;

/// A lantern anyone may light.
const SOURCE: &str = "format: 1
id: example.lantern
version: 1.0.0
label: Lantern walk
publisher: Tests
mechanic_families:
  light:
    parameters: []
    pre_conditions: []
    effects:
    - increment: {field: state.lit, amount: 1}
    narrative: {success: The lantern burns.}
    metadata: {model_behavior: resolves_player_intent, player_controls: {confirmation: required, response: automatic}}
public_actions:
- {name: light_lantern, family: light, description: Light the lantern., configure: {},
   capability: example.lantern.play, state_predicates: [], turn_statuses: [open], writers: [dm],
   reference_availability: included, gameplay_resolution: engine_family, deterministic_part: null,
   gm_part: null}
private_mechanics: []
definitions: {}
participant_artifacts: []
state_schemas:
- {key: state, schema: {type: object}, references: []}
ui_surfaces:
- id: camp
  capability: example.lantern.play
  renderer: unit_list
  source: {kind: literal, value: {}}
  actions:
  - {id: light-lantern, label: Light the lantern, intent: light_lantern, params: {}, granted_when: 'true'}
operating_guide: null
";

/// The campaign, open in an owner of its own; its folder goes with it.
struct Game {
    context: Option<DispatchContext>,
    thread: Option<StoreThread>,
    folder: PathBuf,
}

impl Drop for Game {
    fn drop(&mut self) {
        drop(self.context.take());
        if let Some(thread) = self.thread.take() {
            thread.join();
        }
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Game {
    fn context(&self) -> &DispatchContext {
        self.context.as_ref().unwrap()
    }

    fn store(&self) -> &StoreHandle {
        &self.context().store
    }

    async fn asks(&self, method: &str, params: Json) -> Json {
        let known = Method::parse(method).unwrap_or_else(|| panic!("no method {method}"));
        let answer = dispatch(self.context(), known, params.as_object().unwrap()).await;
        answer.unwrap_or_else(|failure| panic!("{method} was refused: {failure:?}"))
    }

    async fn revision(&self) -> i64 {
        snapshots::campaign_head(self.store(), CAMPAIGN).await.unwrap().state.revision
    }

    async fn says(&self, id: &str, kind: SessionMessageKind, content: Json) {
        let (id, content) = (id.to_owned(), content.as_object().unwrap().clone());
        let saved = self.store().call(move |store| store.append_agent_message(GM, &id, kind, &content, None));
        saved.await.unwrap();
    }

    /// One record in the Campaign File, on the word of message `basis`.
    async fn notes(&self, name: &str, kind: &str, record: &str, payload: Json, basis: &str) {
        let command = CampaignContinuityCommand {
            campaign_id: CAMPAIGN.into(),
            operation_id: name.into(),
            session_id: GM.into(),
            expected_revision: self.revision().await,
            kind: kind.into(),
            record_id: record.into(),
            status: "active".into(),
            payload: payload.as_object().unwrap().clone(),
            basis_message_ids: vec![basis.into()],
            turn_id: TURN.into(),
        };
        self.store().call(move |store| store.commit_campaign_continuity(&command)).await.unwrap();
    }

    async fn resolves(&self, item: &str, basis: &str) {
        let payload =
            json!({"plan_item_id": item, "status": "resolved", "summary": "Done.", "origin": "gm_commit"});
        self.notes(&format!("resolved-{item}"), "plan_progress", item, payload, basis).await;
    }

    /// A call to the rules, as the page's button makes it, with the record that ties it to `attempt`.
    async fn rule_call(&self, name: &str, attempt: &str) {
        let mut command = json!({"campaign_id": CAMPAIGN, "surface_id": "camp",
            "panel_action_id": "light-lantern", "operation_id": name,
            "expected_revision": self.revision().await, "selection": {}, "session_id": GM});
        let preview = self.asks("preview_panel_action", command.clone()).await;
        command["confirmation"] = preview["confirmation"].clone();
        let receipt = self.asks("execute_panel_action", command).await;
        let action = receipt["action_id"].as_str().unwrap();
        let link = json!({"kind": "mechanics_activity", "action_id": action,
            "activity": {"attempt_id": attempt, "source_order": 1}});
        self.says(&format!("mechanics-activity-{attempt}-{action}"), SessionMessageKind::Evidence, link)
            .await;
    }

    /// Two calls to the rules the player lined up and let go.
    async fn queue(&self, name: &str) {
        let step = |id: &str| {
            json!({"step_id": id, "selection": {},
                "source": {"kind": "panel", "surface_id": "camp", "action_id": "light-lantern"}})
        };
        let mut lined_up = json!({"campaign_id": CAMPAIGN, "session_id": GM, "sequence_id": name,
            "expected_version": 0});
        let mut command = lined_up.clone();
        command["expected_revision"] = self.revision().await.into();
        command["steps"] = json!([step("first"), step("second")]);
        let queue = self.asks("compose_action_sequence", command).await;
        lined_up["expected_version"] = queue["version"].clone();
        lined_up["confirmation"] = queue["confirmation"].clone();
        let done = self.asks("execute_action_sequence", lined_up).await;
        assert_eq!(done["status"], "completed", "{done}");
    }

    /// The player's message, the Game Master's request, thought and rule call, and the story told.
    async fn round(&self, number: usize) {
        let (attempt, message) = (format!("attempt-{number}"), format!("message-{number}"));
        let text = json!({"text": "I walk on.", "attempt_id": attempt});
        self.says(&message, SessionMessageKind::User, text).await;
        let request = json!({"kind": "gm_wire_journal", "attempt_id": attempt, "sent": "w".repeat(REQUEST)});
        self.says(&format!("wire-journal-{number}"), SessionMessageKind::Evidence, request).await;
        let thought = ProviderPrivateRecord {
            session_id: GM.into(),
            attempt_id: attempt.clone(),
            response_id: format!("response-{number}"),
            turn_id: TURN.into(),
            basis_message_id: message.clone(),
            source_order: 0,
            provider_id: "served".into(),
            model_id: "narrator".into(),
            kind: "thinking".into(),
            payload: "Where does the path go? ".repeat(100),
        };
        self.store().append_private_provider_record(&thought).await.unwrap();
        self.store().finish_private_provider_attempt(GM, &attempt, true).await.unwrap();
        self.rule_call(&format!("call-{number}"), &attempt).await;

        let telling = NarrationStart {
            campaign_id: CAMPAIGN.into(),
            attempt_id: attempt.clone(),
            turn_id: TURN.into(),
            cancel: Box::new(|| {}),
            last_action_id: None,
            interruption_id: None,
        };
        start_narration_attempt(self.store(), telling).await.unwrap();
        let line = "The path goes on past another marker. ".repeat(20);
        emit_narration_token(self.store(), CAMPAIGN, &attempt, ProseChannel::Talk, &line, None)
            .await
            .unwrap();
        let events = complete_narration_attempt(self.store(), CAMPAIGN, &attempt).await.unwrap();
        self.store().append_session_canonical_references(GM, &events).await.unwrap();

        let fact = json!({"category": "continuity", "text": "Another marker stands by the path.",
            "visibility": "player_known", "known_by": ["player"], "subjects": [], "origin": "gm_commit"});
        self.notes(&format!("fact-{number}"), "fact", &format!("marker-{number}"), fact, &message).await;
        if number.is_multiple_of(3) {
            self.queue(&format!("queue-{number}")).await;
        }
        if number.is_multiple_of(4) {
            let act = if number < 8 { "act-1" } else { "act-2" };
            let scene = json!({"act_id": act, "location_id": "path", "summary": "On the path.", "origin": "gm_commit"});
            self.notes(&format!("scene-{number}"), "scene", "current_scene", scene, &message).await;
        }
        // Both acts and the story's own end come early, and the player goes on after it.
        if number == 9 {
            for item in ["act-1", "act-2", "ending:home"] {
                self.resolves(item, &message).await;
            }
        }
        if number == 10 {
            let choice =
                json!({"text": "", "campaign_ending_choice": {"ending_id": "home", "choice": "continue"}});
            self.says("choice", SessionMessageKind::User, choice).await;
        }
    }

    /// Everything the page reads when it finds that a call to the rules changed the campaign.
    async fn page(&self) -> Vec<Read> {
        let story = json!({"session_id": GM, "before_sequence": null, "limit": 50});
        let shown = self.asks("session_history_page", story).await;
        assert!(shown["act_markers"].as_array().unwrap().len() >= 3, "{}", shown["act_markers"]);
        assert_eq!(shown["campaign_ending"]["choice"], "continue", "{}", shown["campaign_ending"]);
        let tied = |message: &&Json| message["content"]["activity"].is_object();
        assert!(
            shown["messages"].as_array().unwrap().iter().filter(tied).count() > 1,
            "calls keep their reply"
        );
        let first = shown["messages"].as_array().unwrap().iter();
        let first = first.filter_map(|message| message["canonical_sequence"].as_i64()).min().unwrap();
        let kept =
            json!({"campaign_id": CAMPAIGN, "after_sequence": first - 1, "key": null, "kept_cards": []});
        let kept = self.asks("player_projection_update", kept).await;

        self.rule_call(&format!("counted-{}", self.revision().await), "attempt-counted").await;
        let mut reads = Vec::new();
        for (name, method, params) in [
            ("anything new?", "display_changes", json!({"campaign_id": CAMPAIGN, "session_id": GM})),
            ("the panels", "campaign_panels", json!({"campaign_id": CAMPAIGN, "after_revision": null})),
            (
                "the newest story",
                "session_history_page",
                json!({"session_id": GM, "before_sequence": null, "limit": 12}),
            ),
            (
                "the story before it",
                "session_history_page",
                json!({"session_id": GM, "before_sequence": shown["latest_sequence"], "limit": 50}),
            ),
            (
                "what is told",
                "player_projection_update",
                json!({"campaign_id": CAMPAIGN, "after_sequence": kept["through"], "key": kept["key"],
                    "kept_cards": []}),
            ),
            ("the buttons", "player_options", json!({"campaign_id": CAMPAIGN, "queued": []})),
            ("the queue", "action_sequence", json!({"session_id": GM, "sequence_id": null})),
        ] {
            read_meter::start();
            let (before, started) = (bytes_read(), Instant::now());
            self.asks(method, params).await;
            let (bytes, took) = (bytes_read() - before, started.elapsed());
            reads.push(Read { name, bytes, steps: read_meter::finish(), took });
        }
        reads
    }
}

struct Read {
    name: &'static str,
    bytes: u64,
    steps: Steps,
    took: Duration,
}

/// What this process has read from files so far.
#[cfg(windows)]
#[expect(unsafe_code, reason = "Windows gives a process's read count only through this call")]
fn bytes_read() -> u64 {
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetProcessIoCounters, IO_COUNTERS};
    let mut counters = IO_COUNTERS::default();
    // SAFETY: the handle is this process's own and the structure is ours to fill.
    assert_ne!(unsafe { GetProcessIoCounters(GetCurrentProcess(), &mut counters) }, 0);
    counters.ReadTransferCount
}

#[cfg(target_os = "linux")]
fn bytes_read() -> u64 {
    let counters = std::fs::read_to_string("/proc/self/io").unwrap();
    counters.lines().find_map(|line| line.strip_prefix("rchar: ")).unwrap().parse().unwrap()
}

fn plan() -> Json {
    let act = |id: &str| json!({"id": id, "title": "A stretch of path", "objectives": []});
    json!({"campaign_plan": {"title": "The lantern walk", "structure": [act("act-1"), act("act-2")],
        "ending": {"mode": "finite", "outcomes": [{"id": "home", "outcome": "The walker is home.",
            "open_world": true, "after_story": "The path is still there."}]}}})
}

/// The walk's campaign, handed from its Builder to its Game Master as any campaign is.
async fn begin() -> Game {
    let folder = std::env::temp_dir().join(format!("sylvia-page-reads-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let opened = tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
    });
    let (store, thread) = opened.await.unwrap().unwrap();
    store.narration().set_disconnect_grace(30.0).unwrap();
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let context = DispatchContext::new("owner-page-reads".into(), folder.clone(), store.clone(), bundled);
    let game = Game { context: Some(context), thread: Some(thread), folder };

    let compiled = compile_ruleset_source(SOURCE.as_bytes()).expect("the ruleset compiles");
    let archive = materialize_package_archive(&[compiled.draft]).expect("it archives").archive;
    let scenario = json!({"participants": [], "initial_state": [{"key": "state", "value": {"lit": 0}}]});
    let mut create =
        prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.expect("prepared");
    create.campaign_id = Some(CAMPAIGN.into());
    create.writer = WriterRole::Builder;
    let building = create.turn_id.clone();
    create_campaign(&store, &create).await.expect("created");
    let (role, skill) = (WriterRole::Builder, Some("BUILD CAMPAIGN PLAN"));
    turns::create_agent_session(&store, CAMPAIGN, role, "served", "narrator", Some("builder"), None, skill)
        .await
        .expect("the Builder's chat");
    let content = plan();
    let sha256 = sha256_hex(canonical_json_bytes(&content));
    let evidence = BuilderEvidence {
        evidence_id: "evidence".into(),
        source_kind: EvidenceSourceKind::UserProvided,
        content_sha256: sha256.clone(),
        source_locator: None,
        safe_excerpt: "The plan's text.".into(),
        claims: vec!["construction-input".into()],
    };
    store.record_builder_evidence(evidence, "builder").await.expect("the evidence");
    let lock_of = |store: &AuthorityStore| Ok(current_lock_record(&*store.connect()?, CAMPAIGN)?.lock_id);
    let lock = store.call(move |store| lock_of(store)).await.unwrap();
    let candidates = store.call(|store| store.package_candidates()).await.unwrap();
    let suffix = &sha256_hex(CAMPAIGN.as_bytes())[..24];
    let admit = AdmitPlan {
        plan_id: &format!("campaign-plan-{suffix}"),
        campaign_id: CAMPAIGN,
        builder_session_id: "builder",
        expected_revision: game.revision().await,
        expected_package_lock_id: &lock,
        content: content.as_object().unwrap(),
        content_sha256: &sha256,
        provenance_evidence_ids: &["evidence".to_owned()],
        validation_outcome: PlanValidationOutcome::Valid,
        acceptance_status: PlanAcceptanceStatus::Accepted,
    };
    let plan = admit_campaign_plan(&store, &admit).await.expect("the plan");
    turns::complete_turn(&store, CAMPAIGN, &building).await.unwrap();
    let handoff = HandoffRequest {
        handoff_id: &format!("builder-dm-handoff-{suffix}"),
        campaign_id: CAMPAIGN,
        builder_session_id: "builder",
        dm_session_id: GM,
        dm_provider_id: "served",
        dm_model_id: "narrator",
        expected_writer: WriterRole::Builder,
        expected_revision: plan.fields().resulting_campaign_revision,
        expected_package_lock_id: &lock,
        expected_package_candidate_id: Some(candidates[0].candidate_id()),
        plan_id: &plan.fields().plan_id,
        expected_plan_revision: plan.fields().plan_revision,
        expected_plan_content_sha256: &plan.fields().content_sha256,
        completed_turn_id: &building,
    };
    handoff_builder_to_dm(&store, &handoff).await.expect("the handoff");
    turns::open_turn(&store, CAMPAIGN, TURN).await.unwrap();
    game
}

/// The store calls that took more steps than before, most first.
fn more(before: &Steps, after: &Steps) -> String {
    let mut calls: Vec<(u64, String)> = after
        .iter()
        .map(|(call, now)| (now.saturating_sub(before.get(call).copied().unwrap_or_default()), call, now))
        .filter(|(more, ..)| *more > 0)
        .map(|(more, call, now)| (more, format!("{call} {} -> {now}", now - more)))
        .collect();
    calls.sort_unstable_by(|one, other| other.cmp(one));
    calls.into_iter().take(4).map(|(_, call)| call).collect::<Vec<_>>().join(", ")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_page_does_not_read_a_long_campaigns_requests_again() {
    let game = begin().await;
    for number in 1..=EARLY {
        game.round(number).await;
    }
    let short = game.page().await;
    for number in EARLY + 1..=LATE {
        game.round(number).await;
    }
    let long = game.page().await;

    let mut table = String::from(
        "read | bytes, short | bytes, long | steps, short | steps, long | ms, short | ms, long\n",
    );
    let mut grown = Vec::new();
    for (was, now) in short.iter().zip(&long) {
        let steps = |read: &Read| read.steps.values().sum::<u64>();
        let (name, bytes) = (was.name, (was.bytes, now.bytes));
        let _ = writeln!(
            table,
            "{name} | {} | {} | {} | {} | {} | {}",
            bytes.0,
            bytes.1,
            steps(was),
            steps(now),
            was.took.as_millis(),
            now.took.as_millis()
        );
        if bytes.1 > bytes.0 + ROUND * (LATE - EARLY) as u64 {
            grown.push(format!(
                "{name}: {} -> {} bytes; steps {}",
                bytes.0,
                bytes.1,
                more(&was.steps, &now.steps)
            ));
        }
    }
    println!("{table}");
    assert!(
        grown.is_empty(),
        "the page reads too much of a longer campaign:\n{}\n\n{table}",
        grown.join("\n")
    );
}
