//! Compaction between turns: it runs while the player reads and types, and the player's next
//! input never waits for it. A new turn or a pressed button cancels it at once, a cancelled compaction
//! saves no checkpoint, the next request shortens what it has to itself, and below its line it calls no
//! model at all.

mod common;

use common::Recorded;
use serde_json::{json, Value as J};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sylvia_agent::provider_turn::TurnFailure;
use sylvia_agent::session_loop::campaign::{CampaignSessionLoop, LoopHooks};
use sylvia_agent::session_loop::{
    SessionEvents, SessionFailure, SessionProvider, SessionProviderError, SessionProviderInput,
    SessionRunRequest,
};
use sylvia_agent::working_context::{
    compact_ahead_provider, estimate_tokens, CompactMessages, LedgerHooks, WorkingContextOptions,
    WorkingContextProvider,
};
use sylvia_base::JsonMap;
use sylvia_domain::authority::LifecycleState;
use sylvia_provider::error::ProviderResult;
use sylvia_provider::hooks::{HookContext, HookManager, ProviderHook};
use sylvia_provider::token_estimate::token_estimator;
use sylvia_provider::types::{ModelInfo, ProviderResponse, TokenUsage};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest};
use tokio::sync::{oneshot, Notify};

const SESSION: &str = "session-x";
const BUSY: &str = "Agent session already has active provider work";
/// Long enough for a test that would otherwise hang on a compaction the turn waited for.
const PROMPT: Duration = Duration::from_secs(5);

/// The session as the owner answers it.
fn session() -> J {
    json!({
        "session": {"session_id": SESSION, "campaign_id": "campaign-x", "role": "dm"},
        "messages": [],
    })
}

fn held_session() -> J {
    json!({"name": "agent_session_yielding_work", "args": [SESSION], "result": session()})
}

/// The turn's own read of the session, refused as a transient storage error: the turn has been
/// admitted, and its refusal is the owner's, never the busy refusal.
fn refused_turn_read() -> J {
    json!({
        "name": "agent_session_work",
        "args": [SESSION],
        "raised": {"class": "CommandRejected", "code": "internal_error", "message": "database is locked"},
    })
}

fn refusal<T: std::fmt::Debug>(outcome: Result<T, SessionFailure>) -> String {
    match outcome {
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => error.message,
        other => panic!("the turn must reach the owner's read, not {other:?}"),
    }
}

fn player_turn() -> SessionRunRequest {
    SessionRunRequest::new(SESSION, "turn-2", "attempt-2", "message-2", "I open the door")
}

/// A compaction that never finishes by itself: it says when it has started, then waits.
struct Endless {
    started: Mutex<Option<oneshot::Sender<()>>>,
}

impl SessionProvider for Endless {
    fn run<'a>(
        &'a self,
        _input: SessionProviderInput,
        _events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        let started = self.started.lock().unwrap().take().expect("the compaction starts once");
        Box::pin(async move {
            started.send(()).unwrap();
            std::future::pending::<()>().await;
            Ok(())
        })
    }
}

#[tokio::test]
async fn the_players_next_turn_cancels_a_compaction_between_turns_at_once() {
    let owner = Arc::new(Recorded::from_reads(vec![held_session(), refused_turn_read()]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (started_tx, started_rx) = oneshot::channel();
    let endless: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(Some(started_tx)) });
    let compaction = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_maintenance(SESSION, "ahead-1", endless, None).await }
    });
    started_rx.await.expect("the compaction reaches its provider");
    assert!(session_loop.maintenance_running(SESSION));
    assert_eq!(session_loop.run_state(SESSION), json!("idle"), "the player is never shown it as busy");

    let unreached: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(None) });
    let turn = tokio::time::timeout(PROMPT, session_loop.run(player_turn(), unreached))
        .await
        .expect("the turn does not wait for the compaction");
    let message = refusal(turn);
    assert_ne!(message, BUSY);
    assert_eq!(message, "database is locked");

    let ran = compaction.await.unwrap().expect("a cancelled compaction is not a failure");
    assert!(!ran, "the compaction was cancelled, not finished");
    assert!(!session_loop.maintenance_running(SESSION));
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("the_players_next_turn_cancels_a_compaction_between_turns_at_once");
}

/// A model with a 32,768-token window that answers the first summary piece, then says when the
/// second has started and never answers it.
struct Pieces {
    model: ModelInfo,
    calls: AtomicUsize,
    second: Mutex<Option<oneshot::Sender<()>>>,
}

impl Pieces {
    fn new(second: Option<oneshot::Sender<()>>) -> Self {
        let mut model = ModelInfo::new("test-model", "Test model", "Test", "test", "api");
        model.context_window = Some(32_768);
        model.max_output_tokens = Some(1_024);
        Self { model, calls: AtomicUsize::new(0), second: Mutex::new(second) }
    }
}

impl Provider for Pieces {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        let call = self.calls.fetch_add(1, Ordering::SeqCst);
        if call == 0 {
            return Box::pin(async {
                Ok(ProviderResponse {
                    content: Some("The party rested at the inn.".into()),
                    ..Default::default()
                })
            });
        }
        let second = self.second.lock().unwrap().take();
        Box::pin(async move {
            second.expect("a second piece is asked for once").send(()).unwrap();
            std::future::pending::<()>().await;
            unreachable!()
        })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        panic!("compaction asks for whole summaries")
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// The player presses a button: the campaign's work is asked for as a player's action asks for it.
async fn press(owner: &Recorded) {
    let active = || async { Ok(LifecycleState::Active) };
    let pressed = tokio::time::timeout(PROMPT, owner.work.begin_direct_action("campaign-x", active));
    pressed.await.expect("the press does not wait for the compaction").expect("the press goes through");
}

/// A compaction is stopped by a press while its provider runs, whether it reads the chat or waits for the
/// model.
#[tokio::test]
async fn a_pressed_button_cancels_a_compaction_between_turns_at_once() {
    let owner = Arc::new(Recorded::from_reads(vec![held_session()]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (started_tx, started_rx) = oneshot::channel();
    let endless: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(Some(started_tx)) });
    let compaction = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_maintenance(SESSION, "ahead-1", endless, None).await }
    });
    started_rx.await.expect("the compaction reaches its provider");
    assert!(!owner.work.busy("campaign-x"), "the player's buttons are on");
    press(&owner).await;
    assert!(!compaction.await.unwrap().expect("a cancelled compaction is not a failure"));
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("a_pressed_button_cancels_a_compaction_between_turns_at_once");
}

/// A model with the window of [`Pieces`] that answers everything and keeps what it was sent.
struct Answers {
    model: ModelInfo,
    sent: Mutex<Vec<Vec<J>>>,
}

impl Provider for Answers {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn generate(&self, request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        self.sent.lock().unwrap().push(request.messages);
        let content = Some("The party walked on past the mill.".into());
        Box::pin(async { Ok(ProviderResponse { content, ..Default::default() }) })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        panic!("this test asks for whole answers")
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// Every compaction between turns is stopped by a press before it could save anything, on a chat over
/// twice as long as the model's window. The next request shortens the chat itself and fits the window.
#[tokio::test]
async fn presses_that_stop_every_compaction_leave_the_next_request_within_its_limit() {
    const PRESSES: usize = 5;
    let owner = Arc::new(Recorded::from_reads(vec![held_session(); PRESSES]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let chat = conversation(110);
    for number in 0..PRESSES {
        let (second_tx, second_rx) = oneshot::channel();
        let compact = compact_ahead_provider(Arc::new(Pieces::new(Some(second_tx))), Arc::clone(&chat));
        let compaction = tokio::spawn({
            let session_loop = Arc::clone(&session_loop);
            async move { session_loop.run_maintenance(SESSION, &format!("ahead-{number}"), compact, None).await }
        });
        second_rx.await.expect("the model is asked for a summary");
        press(&owner).await;
        assert!(!compaction.await.unwrap().expect("a cancelled compaction is not a failure"));
    }
    // A checkpoint append would have been an unrecorded call.
    owner.check("presses_that_stop_every_compaction_leave_the_next_request_within_its_limit");

    let model = Pieces::new(None).model;
    let window = model.context_window.unwrap();
    let model = Arc::new(Answers { model, sent: Mutex::default() });
    let saved = Arc::new(Mutex::new(Vec::new()));
    let options = WorkingContextOptions::new({
        let saved = Arc::clone(&saved);
        Arc::new(move |checkpoint: JsonMap| {
            saved.lock().unwrap().push(checkpoint);
            Box::pin(async { Ok(()) })
        })
    });
    let input = SessionProviderInput::new(
        common::session_context(&session()).session,
        common::session_context(&session()),
        Vec::new(),
        Arc::default(),
    );
    let mut messages: Vec<J> = (*chat)(input).await.unwrap().into_iter().map(J::Object).collect();
    messages.push(json!({"role": "user", "content": "I knock at the mill."}));
    let whole = estimate_tokens(&json!(messages));
    assert!(whole > 2 * window, "the chat is {whole} tokens, over the window's {window}");
    let provider = WorkingContextProvider::new(model.clone(), options);
    provider.generate(ProviderRequest::new(messages)).await.expect("the request is answered");
    assert!(!saved.lock().unwrap().is_empty(), "the request shortened the chat");
    let sent = model.sent.lock().unwrap();
    for request in sent.iter() {
        let tokens = estimate_tokens(&json!(request));
        assert!(tokens < window, "a request of {tokens} tokens for a window of {window}");
    }
    assert!(json!(sent.last()).to_string().contains("I knock at the mill."), "the player's words are sent");
}

/// A model with the window of [`Pieces`] that counts one token for every four bytes it is sent and reports
/// the count, as a server does. While `held`, it says that it was asked and never answers.
struct Counts {
    model: ModelInfo,
    hooks: HookManager,
    held: AtomicBool,
    asked: Notify,
    counted: Mutex<Vec<i64>>,
}

impl Provider for Counts {
    fn model_info(&self) -> Option<&ModelInfo> {
        Some(&self.model)
    }

    fn hooks(&self) -> Option<&HookManager> {
        Some(&self.hooks)
    }

    fn generate(&self, request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async move {
            if self.held.load(Ordering::SeqCst) {
                self.asked.notify_one();
                std::future::pending::<()>().await;
            }
            let body = json!({"messages": request.messages, "tools": request.tools});
            let tokens = body.to_string().len() as i64 / 4;
            self.counted.lock().unwrap().push(tokens);
            let response = ProviderResponse {
                content: Some("The party walked on past the mill.".into()),
                usage: TokenUsage::from_ints(tokens, 10, tokens + 10, None),
                usage_reported: Some(true),
                ..Default::default()
            };
            let reported = HookContext {
                provider_key: self.model.provider_key.clone(),
                model_id: self.model.id.clone(),
                request_json: body.as_object().cloned(),
                response: Some(response.clone()),
                ..Default::default()
            };
            token_estimator(self).hook().on_response(&reported).await.unwrap();
            Ok(response)
        })
    }

    fn generate_stream(&self, _request: ProviderRequest) -> ChunkStream<'_> {
        panic!("this test asks for whole answers")
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// A chat grows reply by reply, and presses stop two compactions after every one of them. The game offers
/// the model far more tools than a request is sent with. Every request still fits the window by the
/// server's own count, because the request itself shortens the chat in time.
#[tokio::test]
async fn no_request_goes_over_the_window_however_many_compactions_presses_stop() {
    const REPLIES: usize = 40;
    let owner = Arc::new(Recorded::from_reads(vec![held_session(); 2 * REPLIES]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let model = Arc::new(Counts {
        model: Pieces::new(None).model,
        hooks: HookManager::new(),
        held: AtomicBool::new(false),
        asked: Notify::new(),
        counted: Mutex::default(),
    });
    let window = model.model.context_window.unwrap();
    let rules = "Keep to the rules of the game. ".repeat(2_000);
    let mut chat = vec![json!({"role": "system", "content": rules})];
    let tools: Vec<J> = (0..100)
        .map(|index| json!({"name": format!("tool_{index}"), "description": "What it does. ".repeat(100)}))
        .collect();
    let saved: Arc<Mutex<Vec<JsonMap>>> = Arc::default();
    let mut stopped_before_a_shortening = 0;
    for reply in 0..REPLIES {
        let mut stopped = 0;
        for number in 0..2 {
            let held: Vec<JsonMap> =
                chat.iter().map(|message| message.as_object().cloned().unwrap()).collect();
            let messages: CompactMessages = Arc::new(move |_input| {
                let held = held.clone();
                Box::pin(async move { Ok(held) })
            });
            model.held.store(true, Ordering::SeqCst);
            let compact = compact_ahead_provider(model.clone(), messages);
            let mut compaction = tokio::spawn({
                let session_loop = Arc::clone(&session_loop);
                async move {
                    session_loop.run_maintenance(SESSION, &format!("ahead-{number}"), compact, None).await
                }
            });
            tokio::select! {
                () = model.asked.notified() => {
                    press(&owner).await;
                    assert!(!compaction.await.unwrap().expect("a cancelled compaction is not a failure"));
                    stopped += 1;
                }
                // Below its line it asks nothing.
                ran = &mut compaction => assert!(ran.unwrap().expect("it does not fail")),
            }
            model.held.store(false, Ordering::SeqCst);
        }

        let checkpoints = saved.lock().unwrap().len();
        let mut options = WorkingContextOptions::new({
            let saved = Arc::clone(&saved);
            Arc::new(move |checkpoint: JsonMap| {
                saved.lock().unwrap().push(checkpoint);
                Box::pin(async { Ok(()) })
            })
        });
        options.records = saved.lock().unwrap().clone();
        options.pin_first_user = false;
        options.ledger = LedgerHooks {
            wire_tools: Some(Arc::new(|tools: Option<Vec<J>>| tools.map(|tools| tools[..2].to_vec()))),
            ..LedgerHooks::default()
        };
        chat.push(json!({"role": "user", "content": format!("{reply}. {}", "I walk on. ".repeat(150))}));
        let mut request = ProviderRequest::new(chat.clone());
        request.tools = Some(tools.clone());
        let working = WorkingContextProvider::new(model.clone(), options);
        working.generate(request).await.expect("the request is answered");
        let counted = model.counted.lock().unwrap().iter().copied().max().unwrap();
        assert!(counted < window, "reply {reply}: {counted} tokens for a window of {window}");
        if stopped == 2 && saved.lock().unwrap().len() > checkpoints {
            stopped_before_a_shortening += 1;
        }
        let words = "The road winds on past the mill. ".repeat(50);
        chat.push(json!({"role": "assistant", "content": format!("{reply}. {words}")}));
    }
    assert!(stopped_before_a_shortening > 1, "the requests shortened the chat after two stopped compactions");
    owner.check("no_request_goes_over_the_window_however_many_compactions_presses_stop");
}

/// A saved conversation of `exchanges` player and GM exchanges, each about 3,000 characters.
fn conversation(exchanges: usize) -> CompactMessages {
    let mut messages: Vec<J> = vec![json!({"role": "system", "content": "You are the GM."})];
    for index in 0..exchanges {
        let words = format!("Exchange {index}: the road winds on past the mill. ").repeat(60);
        messages.push(json!({"role": "user", "content": format!("I walk on. {index}")}));
        messages.push(json!({"role": "assistant", "content": words}));
    }
    let messages: Vec<JsonMap> =
        messages.into_iter().map(|message| message.as_object().cloned().unwrap()).collect();
    Arc::new(move |_input| {
        let messages = messages.clone();
        Box::pin(async move { Ok(messages) })
    })
}

#[tokio::test]
async fn a_cancelled_compaction_between_turns_saves_no_checkpoint() {
    // Only the session reads are answered: a checkpoint append would be an unrecorded call.
    let owner = Arc::new(Recorded::from_reads(vec![held_session(), refused_turn_read()]));
    let session_loop = Arc::new(CampaignSessionLoop::new(owner.clone(), LoopHooks::default()));
    let (second_tx, second_rx) = oneshot::channel();
    let model = Arc::new(Pieces::new(Some(second_tx)));
    let compact = compact_ahead_provider(model.clone(), conversation(24));
    let compaction = tokio::spawn({
        let session_loop = Arc::clone(&session_loop);
        async move { session_loop.run_maintenance(SESSION, "ahead-1", compact, None).await }
    });
    second_rx.await.expect("the history needs a second summary piece");

    let unreached: Arc<dyn SessionProvider> = Arc::new(Endless { started: Mutex::new(None) });
    let turn = tokio::time::timeout(PROMPT, session_loop.run(player_turn(), unreached))
        .await
        .expect("the turn does not wait for the second piece");
    assert_eq!(refusal(turn), "database is locked");

    assert!(!compaction.await.unwrap().expect("a cancelled compaction is not a failure"));
    assert_eq!(model.calls.load(Ordering::SeqCst), 2, "the first piece's note stayed in memory");
    owner.check("a_cancelled_compaction_between_turns_saves_no_checkpoint");
}

#[tokio::test]
async fn below_its_line_a_compaction_between_turns_calls_no_model() {
    let owner = Arc::new(Recorded::from_reads(vec![held_session()]));
    let session_loop = CampaignSessionLoop::new(owner.clone(), LoopHooks::default());
    let model = Arc::new(Pieces::new(None));
    let compact = compact_ahead_provider(model.clone(), conversation(3));
    let ran = session_loop.run_maintenance(SESSION, "ahead-1", compact, None).await.expect("it runs");
    assert!(ran);
    assert_eq!(model.calls.load(Ordering::SeqCst), 0, "a short history is left as it is");
    session_loop.assert_idle(SESSION).expect("nothing is held afterwards");
    owner.check("below_its_line_a_compaction_between_turns_calls_no_model");
}
