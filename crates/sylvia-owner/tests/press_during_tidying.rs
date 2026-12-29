//! Between two replies Sylvia works on the chat by itself. What the player does in that moment goes
//! through on a real campaign: on a dealt Mahjong hand a click on the table, a queued move, archiving the
//! campaign and updating its rules; on a made-up Ruleset the answer to a question the rules ask. The work
//! is stopped, saves nothing more, and loses nothing the chat already held.

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_agent::session_loop::campaign::{CampaignSessionLoop, LoopHooks};
use sylvia_agent::session_loop::provider::{SessionEvents, SessionProvider, SessionProviderError};
use sylvia_agent::session_loop::{SessionInputKind, SessionProviderInput, SessionRunRequest};
use sylvia_agent::working_context::{compact_ahead_provider, CompactMessages};
use sylvia_app::action_sequences::{compose_action_sequence, ComposeRequest};
use sylvia_app::action_sequences::{PlayerActionAnswer, PlayerActionRequest};
use sylvia_app::authority::actions::{execute_action, resolve_mechanics_choice, ActionExecution};
use sylvia_app::authority::campaign_panels::campaign_panels;
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, campaign_rules_update_options, preview_campaign_rules_update,
    RulesUpdateAdoption,
};
use sylvia_app::authority::direct_actions::player_action;
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::{lifecycle, snapshots::snapshot, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, LifecycleState, ResolveMechanicsChoiceCommand, WriterRole};
use sylvia_domain::session::{SessionMessage, SessionStatus};
use sylvia_owner::owner_reads::OwnerReads;
use sylvia_owner::ruleset_test_worker::scenario_owner;
use sylvia_provider::error::ProviderResult;
use sylvia_provider::types::{ModelInfo, ProviderResponse};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest};
use sylvia_store::{AuthorityStore, StoreHandle};
use tokio::sync::oneshot;

const RULES: &str = "pneuma.riichi-mahjong";
const CAMPAIGN: &str = "scenario-campaign";
const SESSION: &str = "scenario-session";
const OWNER: &str = "scenario-owner";
/// What the player does must not wait for the work on the chat, which here never ends by itself.
const PROMPT: Duration = Duration::from_secs(60);

/// A scenario's dice are the process's, so the campaigns are dealt one after the other.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// A model that says when it has been asked and never answers; with nobody to tell, it answers.
struct Scripted {
    model: ModelInfo,
    asked: Mutex<Option<oneshot::Sender<()>>>,
}

impl Provider for Scripted {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        if let Some(asked) = self.asked.lock().unwrap().take() {
            asked.send(()).unwrap();
            return Box::pin(std::future::pending());
        }
        let content = Some("The party walked on past the mill.".into());
        Box::pin(async { Ok(ProviderResponse { content, ..Default::default() }) })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        panic!("a summary is asked for whole")
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

impl Scripted {
    fn new(asked: Option<oneshot::Sender<()>>) -> Self {
        let mut model = ModelInfo::new("scripted", "Scripted", "Test", "test", "api");
        model.context_window = Some(32_768);
        model.max_output_tokens = Some(1_024);
        Self { model, asked: Mutex::new(asked) }
    }
}

/// Where the work on the chat stands when the player acts.
#[derive(Clone, Copy, Debug)]
enum Tidying {
    /// It still reads the chat: no model has been asked.
    Reading,
    /// It waits for the model's summary of a chat past its limit.
    Asking,
}

/// A dealt hand with the player to move, and the store the owner has it open in.
struct Table {
    store: StoreHandle,
    folder: PathBuf,
}

impl Table {
    /// The hand dealt by the Mahjong Ruleset 0.4.1 shipped; the other seats discard until it is the
    /// player's move.
    async fn dealt(name: &str) -> Self {
        let archive =
            "tests/fixtures/shipped-0.4.1/rulesets/riichi-mahjong/riichi-mahjong-0.1.1.sylvia-gm-package";
        let archive = std::fs::read(repository().join(archive)).unwrap();
        let scenario = json!({
            "id": name, "description": "A hand is dealt.", "covers": [], "initial_state": [], "rolls": [],
            "participants": [{"id": "you", "kind": "player", "schema_id": "pneuma.riichi-mahjong.player.v1",
                              "data": {"name": "You", "control": "player"}}],
            "steps": [{"kind": "gm_turn", "message": "Deal us in, East only.", "expect": [], "replies": [
                {"kind": "tool", "tool": "start_game",
                 "arguments": {"player": "you", "match_format": "east_only"}},
                {"kind": "narration", "text": "The tiles are dealt."}]}]
        });
        let table = Self::played(name, &archive, &scenario).await;
        for play in 0..40 {
            let (game, revision) = table.game().await;
            if game["actor"] == "you.seat" {
                return table;
            }
            let command = ActionCommand {
                campaign_id: CAMPAIGN.into(),
                action_id: format!("seat-{play}"),
                idempotency_key: format!("seat-{play}"),
                owner_id: OWNER.into(),
                writer: WriterRole::Dm,
                expected_revision: revision,
                turn_id: turns::current_open_turn(&table.store, CAMPAIGN)
                    .await
                    .unwrap()
                    .expect("an open turn"),
                package_id: RULES.into(),
                tool_name: "take_action".into(),
                parameters: JsonMap::from_iter([("choice".to_owned(), Self::a_move(&game))]),
                initiating_session_id: Some(SESSION.into()),
            };
            let done = execute_action(&table.store, OWNER, &command).await.unwrap();
            assert!(matches!(done, ActionExecution::Receipt(_)), "the move asks nothing");
        }
        panic!("the player never comes to move");
    }

    /// The campaign `scenario` leaves, open as the owner has it.
    async fn played(name: &str, archive: &[u8], scenario: &J) -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let played = run_scenario(archive, scenario.as_object().unwrap(), &folder, &scenario_owner).await;
        assert_eq!(played["status"], "passed", "{:#}", J::Object(played.clone()));
        let database = folder.join("campaign.sqlite3");
        let (store, _thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
        // As the owner sets it when it starts: without it no reply can begin.
        store.narration().set_disconnect_grace(5.0).unwrap();
        Self { store, folder }
    }

    /// The Game Master threw a die for the player, and the rules ask whether to throw again.
    async fn asked(name: &str) -> Self {
        let scenario = json!({
            "id": name, "description": "A thrown die.", "covers": [], "participants": [],
            "initial_state": [{"key": "state", "value": {"stones": 1, "shown": 0}}],
            "rolls": [{"sides": 6, "value": 2}],
            "steps": [{"kind": "gm_turn", "message": "I throw the die, then I look around.",
                       "replies": [{"kind": "tool", "tool": "throw_die", "arguments": {}}],
                       "expect": [{"subject": "receipt", "path": ["choice", "choice_id"],
                                   "equals": "throw-again"}]}]
        });
        Self::played(name, &throwing_rules(), &scenario).await
    }

    /// The game's state and the campaign's revision.
    async fn game(&self) -> (J, i64) {
        let state = snapshot(&self.store, CAMPAIGN).await.unwrap().state;
        (state.state[&format!("{RULES}.state")].clone(), state.revision)
    }

    fn a_move(game: &J) -> J {
        let choices = game["choices"].as_array().unwrap();
        let named = |op: &str| choices.iter().find(|choice| choice["op"] == op);
        named("pass").or_else(|| named("discard")).or(choices.first()).expect("a move")["id"].clone()
    }

    async fn messages(&self) -> Vec<SessionMessage> {
        self.store.session_context(SESSION).await.unwrap().messages
    }

    /// `act`, done while the work on the chat stands at `tidying`, and what it answered. The work is over
    /// afterwards, every message the chat held is still there, and no checkpoint was saved.
    async fn during<T, F>(&self, tidying: Tidying, act: impl FnOnce(Arc<CampaignSessionLoop>) -> F) -> T
    where
        F: std::future::Future<Output = T>,
    {
        let before = self.messages().await;
        let owner = OwnerReads::for_owner(self.store.clone(), OWNER);
        let session_loop = Arc::new(CampaignSessionLoop::new(Arc::new(owner), LoopHooks::default()));
        let (reached_tx, reached) = oneshot::channel();
        let reached_tx = Arc::new(Mutex::new(Some(reached_tx)));
        let (asked, messages): (_, CompactMessages) = match tidying {
            Tidying::Reading => (
                None,
                Arc::new(move |_input| {
                    reached_tx.lock().unwrap().take().expect("it reads once").send(()).unwrap();
                    Box::pin(std::future::pending())
                }),
            ),
            Tidying::Asking => {
                let asked = reached_tx.lock().unwrap().take();
                (asked, Arc::new(|_input| Box::pin(async { Ok(a_long_chat()) })))
            }
        };
        let provider = compact_ahead_provider(Arc::new(Scripted::new(asked)), messages);
        let work = tokio::spawn({
            let session_loop = Arc::clone(&session_loop);
            async move { session_loop.run_maintenance(SESSION, "ahead", provider, None).await }
        });
        reached.await.expect("the work on the chat is under way");
        assert!(!self.store.lanes().work.busy(CAMPAIGN), "the player's buttons are on");

        let answer = tokio::time::timeout(PROMPT, act(Arc::clone(&session_loop))).await;
        let answer = answer.expect("the player does not wait for the work");
        let finished = tokio::time::timeout(PROMPT, work).await.expect("the work is over").unwrap();
        assert!(!finished.expect("stopped work is no failure"), "{tidying:?}: the work was stopped");
        assert!(!session_loop.maintenance_running(SESSION));

        let after = self.messages().await;
        let ids = |messages: &[SessionMessage]| {
            messages.iter().map(|message| message.message_id().to_owned()).collect::<Vec<_>>()
        };
        assert_eq!(ids(&before), ids(&after)[..before.len()], "the chat keeps what it held");
        let checkpoint = json!("working_context_checkpoint");
        assert!(after.iter().all(|message| message.content().get("kind") != Some(&checkpoint)));
        answer
    }

    /// The player clicks a tile.
    async fn click(&self, name: &str) -> PlayerActionAnswer {
        let (game, revision) = self.game().await;
        let request = PlayerActionRequest {
            campaign_id: CAMPAIGN.into(),
            source: json!({"kind": "panel", "surface_id": "riichi-table", "action_id": "play"}),
            operation_id: name.into(),
            expected_revision: revision,
            selection: json!({"piece": Self::a_move(&game)}),
            session_id: Some(SESSION.into()),
            confirmation: None,
            preview_only: false,
        };
        player_action(&self.store, OWNER, &request).await.expect("the click goes through")
    }
}

/// Rules of one action: a die is thrown, and the player may spend a stone to throw it again.
/// The question names no number: only the scenario's own dice are scripted, and an answer throws the die anew.
fn throwing_rules() -> Vec<u8> {
    let source = json!({
        "format": 1, "id": "example.thrown-die", "version": "1.0.0", "label": "A thrown die",
        "publisher": "Tests",
        "mechanic_families": {"throw": {
            "parameters": [], "pre_conditions": [],
            "effects": [
                {"dice": {"expression": "1d6"}, "store_as": "_roll"},
                {"request_choice": {
                    "choice_id": "throw-again", "prompt": "Throw again?",
                    "options": [{"id": "keep", "label": "Keep it"}, {"id": "again", "label": "Throw again"}],
                    "decline": "keep"
                }, "store_as": "_answer"},
                {"set": {"field": "state.shown", "value": "_roll.total"}}
            ],
            "narrative": {"success": "The die lies still."}
        }},
        "public_actions": [{
            "name": "throw_die", "family": "throw", "description": "Throw the die.", "configure": {},
            "capability": "example.thrown-die.play", "state_predicates": [], "turn_statuses": ["open"],
            "writers": ["dm"], "reference_availability": "included",
            "gameplay_resolution": "engine_family", "deterministic_part": null, "gm_part": null
        }],
        "private_mechanics": [], "definitions": {}, "participant_artifacts": [],
        "state_schemas": [{"key": "state", "schema": {"type": "object"}, "references": []}],
        "ui_surfaces": [], "procedures": {}, "operating_guide": "The die decides."
    });
    let compiled = compile_ruleset_source(&serde_json::to_vec(&source).unwrap())
        .unwrap_or_else(|error| panic!("the made-up Ruleset compiles: {error:?}"));
    materialize_package_archive(&[compiled.draft]).unwrap().archive
}

/// A Game Master that keeps what it is asked to answer.
#[derive(Default)]
struct Asked(Mutex<Option<JsonMap>>);

impl SessionProvider for Asked {
    fn run<'a>(
        &'a self,
        input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        let basis = input.basis_message_id.as_deref();
        let asked = input.history.messages.iter().find(|message| Some(message.message_id()) == basis);
        *self.0.lock().unwrap() = asked.map(|message| message.content().clone());
        Box::pin(async { Ok(()) })
    }
}

/// A chat over twice as long as the model's window.
fn a_long_chat() -> Vec<JsonMap> {
    let mut messages = vec![json!({"role": "system", "content": "You are the GM."})];
    for index in 0..110 {
        let words = format!("Exchange {index}: the road winds on past the mill. ").repeat(60);
        messages.push(json!({"role": "user", "content": format!("I walk on. {index}")}));
        messages.push(json!({"role": "assistant", "content": words}));
    }
    messages.into_iter().map(|message| message.as_object().cloned().unwrap()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_click_goes_through_while_the_chat_is_tidied() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (name, tidying) in [("click-reading", Tidying::Reading), ("click-asking", Tidying::Asking)] {
        let table = Table::dealt(name).await;
        let (before, revision) = table.game().await;
        let answer = table.during(tidying, |_| table.click(name)).await;
        assert!(matches!(answer, PlayerActionAnswer::Receipt(_)), "{answer:?}");
        let (after, moved) = table.game().await;
        assert!(moved > revision && after != before, "the tile was played");
    }
}

/// The rules asked the player something in the Game Master's reply. The answer is saved, the panels offer
/// to go on from it at once, and the Game Master is asked to, without a word typed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_goes_on_from_an_answer_while_the_chat_is_tidied() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (name, tidying) in [("answer-reading", Tidying::Reading), ("answer-asking", Tidying::Asking)] {
        let table = Table::asked(name).await;
        let pending = table.store.call(|store| store.pending_mechanics_action(CAMPAIGN)).await.unwrap();
        let pending = pending.expect("the rules ask");
        let answer = ResolveMechanicsChoiceCommand {
            campaign_id: CAMPAIGN.into(),
            action_id: pending.action_id.clone(),
            resolution_id: "keeps-it".into(),
            owner_id: OWNER.into(),
            expected_revision: pending.basis_revision,
            choice_id: pending.choice.choice_id.clone(),
            option_id: "keep".into(),
            session_id: Some(SESSION.into()),
            choice_sequence: 0,
        };
        let gm = Arc::new(Asked::default());
        let failed = table
            .during(tidying, |session_loop| async {
                let session_loop = session_loop;
                let done = resolve_mechanics_choice(&table.store, OWNER, &answer).await;
                assert!(matches!(done.unwrap(), ActionExecution::Receipt(_)), "the answer is saved");
                let offer =
                    campaign_panels(&table.store, CAMPAIGN, None).await.unwrap()["response_action"].clone();
                let offered = (&offer["action_id"], &offer["automatic"], &offer["available"]);
                assert_eq!(offered, (&json!(pending.action_id), &json!(true), &json!(true)), "{offer:#}");
                let turn = offer["turn_id"].as_str().unwrap();
                let mut request = SessionRunRequest::new(SESSION, turn, "goes-on", "goes-on-message", "");
                request.input_kind = SessionInputKind::PlayerActionResponse;
                request.player_action_id = Some(pending.action_id.clone());
                request.automatic_response = true;
                // What this Game Master says to it, nothing, is not looked at.
                session_loop.run(request, Arc::clone(&gm) as Arc<dyn SessionProvider>).await.err()
            })
            .await;
        let asked = gm.0.lock().unwrap().take();
        let asked = asked.unwrap_or_else(|| panic!("the Game Master is not asked to go on: {failed:?}"));
        assert_eq!(asked["kind"], "player_action_response", "{asked:?}");
        assert_eq!(asked["player_action_id"], json!(pending.action_id));
    }
}

/// Left alone, the work saves its checkpoint, also after a press stopped it before. The campaign is never
/// held for it, whenever one looks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_that_a_press_stopped_is_done_after_the_next_reply() {
    let _one = ONE_AT_A_TIME.lock().await;
    let table = Table::dealt("taken-up-again").await;
    table.during(Tidying::Asking, |_| table.click("stops-it")).await;
    let owner = Arc::new(OwnerReads::for_owner(table.store.clone(), OWNER));
    let session_loop = CampaignSessionLoop::new(owner, LoopHooks::default());
    let messages: CompactMessages = Arc::new(|_input| Box::pin(async { Ok(a_long_chat()) }));
    let provider = compact_ahead_provider(Arc::new(Scripted::new(None)), messages);
    let mut work = std::pin::pin!(session_loop.run_maintenance(SESSION, "again", provider, None));
    let finished = loop {
        tokio::select! {
            finished = &mut work => break finished,
            () = tokio::time::sleep(Duration::from_micros(100)) => {
                assert!(!table.store.lanes().work.busy(CAMPAIGN), "the player's buttons stay on");
            }
        }
    };
    assert!(finished.expect("it does not fail"), "it ran to its end");
    let checkpoint = json!("working_context_checkpoint");
    let kinds = table.messages().await;
    let saved = kinds.iter().filter(|message| message.content().get("kind") == Some(&checkpoint)).count();
    assert!(saved > 0, "its checkpoint is saved");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_is_queued_while_the_chat_is_tidied() {
    let _one = ONE_AT_A_TIME.lock().await;
    let table = Table::dealt("queue-asking").await;
    let (game, revision) = table.game().await;
    let request = ComposeRequest {
        campaign_id: CAMPAIGN.into(),
        session_id: SESSION.into(),
        sequence_id: "queue-1".into(),
        expected_revision: json!(revision),
        steps: json!([{"step_id": "step-1",
                       "source": {"kind": "panel", "surface_id": "riichi-table", "action_id": "play"},
                       "selection": {"piece": Table::a_move(&game)}}]),
        expected_version: json!(0),
    };
    // Making a queue plays nothing, so the work on the chat goes on beside it; the click then stops it.
    table
        .during(Tidying::Asking, |_| async {
            let sequences = AuthoritySequences::new(&table.store, OWNER);
            let queued = compose_action_sequence(&sequences, &request, false).await;
            let queued = J::Object(queued.expect("the queue is made"));
            assert_eq!(queued["steps"].as_array().map(Vec::len), Some(1), "{queued:#}");
            table.click("after-the-queue").await
        })
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_campaign_is_archived_whole_while_the_chat_is_tidied() {
    let _one = ONE_AT_A_TIME.lock().await;
    for (name, tidying) in [("archive-reading", Tidying::Reading), ("archive-asking", Tidying::Asking)] {
        let table = Table::dealt(name).await;
        let (game, revision) = table.game().await;
        let archive = lifecycle::archive_campaign(&table.store, name, CAMPAIGN, revision, Some(SESSION));
        let archived = table.during(tidying, |_| archive).await.expect("the campaign is archived");
        assert_eq!(archived.lifecycle, LifecycleState::Archived);
        assert_eq!(table.game().await, (game, archived.resulting_revision), "the hand is as it was");
        let session = table.store.session_record(SESSION).await.unwrap();
        assert_ne!(session.fields().status, SessionStatus::Active, "its chat is closed with it");
        let revision = archived.resulting_revision;
        let restored =
            lifecycle::restore_archived_campaign(&table.store, "back", CAMPAIGN, revision, Some(SESSION));
        assert_eq!(restored.await.expect("it comes back").lifecycle, LifecycleState::Active);
    }
}

/// The hand takes the rules this checkout's Mahjong source makes. While the chat is tidied the update can
/// be looked at, which says to stop the session first; the player stops it and updates at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_rules_are_updated_whole_while_the_chat_is_tidied() {
    let _one = ONE_AT_A_TIME.lock().await;
    let table = Table::dealt("update-tidying").await;
    let draft = table.folder.join("package/ruleset-draft");
    std::fs::create_dir_all(&draft).unwrap();
    let source = std::fs::read_to_string(repository().join("rulesets/riichi-mahjong/ruleset-source.yaml"));
    let source =
        source.unwrap().replace("\r\n", "\n").replacen("\nversion: 0.1.1\n", "\nversion: 0.1.2\n", 1);
    std::fs::write(draft.join("ruleset-source.yaml"), source).unwrap();
    let built = sylvia_app::package_materializer::materialize_ruleset_draft(&table.folder.join("package"));
    let riichi_archive = table.folder.join("update.sylvia-gm-package");
    std::fs::write(&riichi_archive, built.unwrap().archive).unwrap();
    let sources = BundledSources { riichi_archive, ..BundledSources::from_repository_root(&repository()) };
    let bundled = Arc::new(BundledPackages::new(sources));

    let options = campaign_rules_update_options(&table.store, &bundled, CAMPAIGN).await.unwrap();
    let candidate = options["candidates"][0]["candidate_id"].as_str().expect("an update").to_owned();
    let look = |_| preview_campaign_rules_update(&table.store, CAMPAIGN, &candidate);
    let looked = table.during(Tidying::Asking, look).await.expect("the update can be looked at");
    assert!(looked["conflicts"].to_string().contains("Use Stop Session"), "{:#}", looked["conflicts"]);
    let before = table.game().await.0;
    table
        .during(Tidying::Reading, |session_loop| async {
            let session_loop = session_loop;
            session_loop.stop_agent_session(SESSION).await.expect("the session stops");
            let turn = turns::current_open_turn(&table.store, CAMPAIGN).await.unwrap().expect("an open turn");
            turns::stop_turn(&table.store, CAMPAIGN, &turn).await.unwrap();
            let preview = preview_campaign_rules_update(&table.store, CAMPAIGN, &candidate).await;
            let preview = preview.expect("the update is reviewed");
            assert_eq!(preview["compatible"], true, "{:#}", preview["conflicts"]);
            let adoption = RulesUpdateAdoption {
                campaign_id: CAMPAIGN,
                candidate_id: &candidate,
                activation_id: "update",
                expected_revision: preview["expected_revision"].as_i64().unwrap(),
                expected_lock_id: preview["expected_lock_id"].as_str().unwrap(),
                confirmation: preview["confirmation"].as_str().unwrap(),
            };
            adopt_campaign_rules_update(&table.store, &adoption).await.expect("the update goes through");
        })
        .await;
    let lock = table.store.call(move |store| store.current_package_lock(CAMPAIGN)).await.unwrap();
    assert_eq!(lock.package_lock.primary().unwrap().version(), "0.1.2", "the campaign has the new rules");
    assert_eq!(table.game().await.0, before, "the hand is as it was");
}
