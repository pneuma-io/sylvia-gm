//! The session loop the owner's session commands and the Builder's submit run turns through.
//!
//! The loop is built once per owner process and held as `Arc<CampaignSessionLoop>`.
//!
//! - **The DM run:** `run` admits one DM input (or a campaign's opening) and drives its
//!   provider. Each event goes to the owner as it arrives (private records, narration tokens,
//!   mechanics through the stateless MCP client, evidence). The narration
//!   attempt then completes, or is interrupted with its terminal saved.
//! - **The live calls on a run:** `steer`, `stop`, `stop_agent_session`, `expire`, `disconnect`,
//!   `reconnect`, and the idle, hint, progress and provisional reads, over one active-run
//!   registry.
//! - **The Builder run and compaction:** `run_builder` drives a Builder chat's provider
//!   with provisional prose, private records and its terminal; `run_compaction` runs `/compact`,
//!   admitting only working-context checkpoints.
//! - **Retry** (T6a): `retry` runs the owner's `manual_retry` with the loop's narrator: a
//!   narration-only Retry goes to `for_retry`, one that still needs tools runs the turn's provider
//!   again from its basis. A failed Retry records its own terminal.
//!
//! This file holds the loop, its active-run registry, the helpers every run shares and the live
//! calls. Each run, with its event sink, is a child module: `run` (the DM run), `builder`,
//! `compaction` and `retry`.

use super::{
    ProviderControl, ProviderEvent, SessionEvents, SessionFailure, SessionInputKind, SessionProvider,
    SessionProviderError, SessionProviderInput, SessionRunRequest, SessionRunResult, SessionStopResult,
};
use crate::json_map::object;
use crate::owner_port::AuthorityFailure;
pub use crate::owner_port::NarrationStream;
use crate::owner_port::{ManualRetryCall, NarrationAttemptStart, RetryRefusal, TurnOwner};
use crate::provider_turn::TurnFailure;
use crate::refusals::missing_key;
use crate::refusals::rejected;
use crate::stateless_mcp;
use serde_json::{json, Value as Json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use sylvia_app::authority::actions::ActionExecution;
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{
    CanonicalEvent, CanonicalReplay, ManualRetryResult, MechanicsExecutionReceipt, NarrationInterruption,
    ProseChannel, RetryNarrationInput, WriterRole,
};
use sylvia_domain::json_read::python_text;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::{
    ContentKind, SessionContext, SessionMessage, SessionMessageKind, SessionRecord,
};
use sylvia_provider::BoxFuture;

mod builder;
mod compaction;
mod retry;
mod run;

/// `NarrationStarted` / `ProviderWorkStarted`: `(campaign_id, attempt_id, cancel)`. The
/// supervisor refuses new work while it shuts down or an update reserves it, and the refusal
/// leaves the run as a `CommandRejected` does.
pub type LifecycleStarted =
    Arc<dyn Fn(&str, &str, Arc<dyn Fn() + Send + Sync>) -> CodedResult<()> + Send + Sync>;
/// `NarrationFinished` / `ProviderWorkFinished`: `(campaign_id, attempt_id)`.
pub type LifecycleFinished = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// The loop's lifecycle callbacks; each `None` by default.
#[derive(Clone, Default)]
pub struct LoopHooks {
    pub on_narration_started: Option<LifecycleStarted>,
    pub on_narration_finished: Option<LifecycleFinished>,
    pub on_provider_work_started: Option<LifecycleStarted>,
    pub on_provider_work_finished: Option<LifecycleFinished>,
}

/// `run_builder`'s `persist`: called once, after the run, for the appended messages.
pub type BuilderPersist =
    Box<dyn FnOnce() -> BoxFuture<'static, CodedResult<Option<Vec<SessionMessage>>>> + Send>;

/// `provider_factory`: a session provider for one turn id (`adapter.for_turn`).
pub type ProviderFactory = Arc<dyn Fn(&str) -> Arc<dyn SessionProvider> + Send + Sync>;

/// One manual retry's narration (`adapter.for_retry`).
pub trait RetryNarrator: Send + Sync {
    fn narrate<'a>(
        &'a self,
        input: RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>>;
}

/// A manual Retry's arguments.
pub struct RetryRequest {
    pub retry_id: String,
    pub interruption_id: Option<String>,
    pub narrator: Arc<dyn RetryNarrator>,
    pub provider_factory: Option<ProviderFactory>,
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    pub control: Option<Arc<ProviderControl>>,
}

/// One admitted run's identity, control and provisional prose.
struct ActiveRun {
    campaign_id: String,
    attempt_id: String,
    control: Arc<ProviderControl>,
    basis_message_id: Option<String>,
    provisional: Mutex<Provisional>,
}

/// A run's provisional prose segments.
#[derive(Default)]
struct Provisional {
    items: Vec<JsonMap>,
    segment_ordinal: i64,
}

impl ActiveRun {
    fn provisional(&self) -> MutexGuard<'_, Provisional> {
        self.provisional.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Each non-empty provisional segment with its identity.
    fn take_completed_provisional(&self) -> CodedResult<Vec<(String, SessionMessageKind, JsonMap)>> {
        let mut provisional = self.provisional();
        let items = std::mem::take(&mut provisional.items);
        let mut completed = Vec::new();
        for projection in items {
            let text = projection.get("text").map_or_else(String::new, python_text);
            if text.is_empty() {
                continue;
            }
            provisional.segment_ordinal += 1;
            let raw_kind = projection.get("kind").map_or_else(|| "None".to_owned(), python_text);
            let kind = SessionMessageKind::parse(&raw_kind).ok_or_else(|| {
                CodedError::new("internal_error", format!("'{raw_kind}' is not a valid SessionMessageKind"))
                    .with_error_type("ValueError")
            })?;
            let mut content = JsonMap::new();
            content.insert("text".into(), text.into());
            completed.push((
                format!("{}-segment-{}", self.attempt_id, provisional.segment_ordinal),
                kind,
                content,
            ));
        }
        Ok(completed)
    }
}

/// The loop's registry of active, pending and preparing runs, Stop requests and each session's
/// last interruption.
#[derive(Default)]
struct LoopState {
    active: HashMap<String, Arc<ActiveRun>>,
    pending: HashSet<String>,
    preparing: HashSet<String>,
    stop_requested: HashSet<String>,
    last_interruption: HashMap<String, NarrationInterruption>,
    /// Compactions running between turns, which any new work for the session cancels first.
    maintenance: HashMap<String, Maintenance>,
}

/// A compaction running between turns: its control, and whether it has let go of the session.
struct Maintenance {
    control: Arc<ProviderControl>,
    finished: tokio::sync::watch::Receiver<bool>,
}

/// Removes a between-turns compaction from the registry and says it finished, however it ends.
struct MaintenanceGuard<'a> {
    state: &'a Mutex<LoopState>,
    session_id: String,
    finished: tokio::sync::watch::Sender<bool>,
}

impl Drop for MaintenanceGuard<'_> {
    fn drop(&mut self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).maintenance.remove(&self.session_id);
        let _ = self.finished.send(true);
    }
}

pub struct CampaignSessionLoop {
    owner: Arc<dyn TurnOwner>,
    hooks: LoopHooks,
    state: Mutex<LoopState>,
    /// The stateless MCP client's identities: random hex by default.
    ids: Arc<dyn Fn() -> String + Send + Sync>,
}

fn type_error(message: &str) -> CodedError {
    CodedError::new("internal_error", message).with_error_type("TypeError")
}

/// The refusal when the session has no live run.
fn no_active_run() -> CodedError {
    rejected("Agent session has no active provider work")
}

fn failure(error: CodedError) -> SessionFailure {
    SessionFailure::Turn(TurnFailure::Coded(error))
}

/// An owner refusal raised to the caller.
fn owner_failure(error: AuthorityFailure) -> SessionFailure {
    failure(error.into_coded())
}

/// What the player reads when the owner refuses to end a reply: its own reasons are about its
/// records, so they go to the log as a code. The unwind saves the words the reply still held.
fn ending_failure(error: AuthorityFailure) -> SessionFailure {
    let error = error.into_coded();
    // The store reports a fault of its own (a full disk) under this code, without a class.
    let fault = error.code == "internal_error";
    let refused = is_command_rejected(&error) || error.code == "idempotency_conflict";
    if fault || !refused {
        return failure(error);
    }
    sylvia_provider::log::warning_code(sylvia_provider::log::REPLY_NOT_ENDED);
    failure(rejected("The Game Master's reply was cut off. Everything up to here is saved."))
}

/// The message's content holds `value` as text under `key`.
fn content_is(message: &SessionMessage, key: &str, value: &str) -> bool {
    message.content().get(key).and_then(Json::as_str) == Some(value)
}

/// Whether the error is a `CommandRejected` or one of its subclasses.
fn is_command_rejected(error: &CodedError) -> bool {
    AuthorityFailure::Coded(error.clone()).is_command_rejected()
}

/// The one durable player input or opening message a retry chain resolves to.
pub fn resolve_retry_basis_message(
    context: &SessionContext,
    failed_attempt_id: &str,
) -> CodedResult<SessionMessage> {
    let ambiguous = || rejected("Retry input identity is unavailable or ambiguous");
    let is_input = |message: &SessionMessage| {
        matches!(message.kind(), SessionMessageKind::User | SessionMessageKind::Evidence)
            && !matches!(
                message.content().get("kind").and_then(Json::as_str),
                Some("session_attempt_terminal" | "player_action_response_retry")
            )
    };
    let direct: Vec<&SessionMessage> = context
        .messages
        .iter()
        .filter(|message| content_is(message, "attempt_id", failed_attempt_id) && is_input(message))
        .collect();
    if direct.len() == 1 {
        return Ok(direct[0].clone());
    }
    if !direct.is_empty() {
        return Err(ambiguous());
    }
    let terminals: Vec<&SessionMessage> = context
        .messages
        .iter()
        .filter(|message| {
            message.kind() == SessionMessageKind::Evidence
                && content_is(message, "kind", "session_attempt_terminal")
                && content_is(message, "attempt_id", failed_attempt_id)
        })
        .collect();
    if terminals.len() != 1 {
        return Err(ambiguous());
    }
    let Some(original_id) =
        terminals[0].content().get("message_id").and_then(Json::as_str).filter(|id| !id.is_empty())
    else {
        return Err(ambiguous());
    };
    let original: Vec<&SessionMessage> = context
        .messages
        .iter()
        .filter(|message| message.message_id() == original_id && is_input(message))
        .collect();
    if original.len() != 1 {
        return Err(ambiguous());
    }
    Ok(original[0].clone())
}

/// Held prose of this input that still needs its GM-screen write.
fn pending_campaign_file_checkpoint(context: &SessionContext, basis_message_id: &str) -> bool {
    let latest_held = context
        .messages
        .iter()
        .filter(|message| {
            message.kind() == SessionMessageKind::Evidence
                && content_is(message, "kind", "provider_held_narration")
                && content_is(message, "basis_message_id", basis_message_id)
        })
        .map(SessionMessage::sequence)
        .max();
    let Some(latest_held) = latest_held else { return false };
    !context
        .messages
        .iter()
        .any(|message| message.kind() == SessionMessageKind::Talk && message.sequence() > latest_held)
}

/// The accepted replacement input, or the failed attempt's own. The reserved Retry answers its own
/// replacement; with none reserved (Resume Session lets go of one that a crash ended) the next Retry
/// answers the latest.
pub fn resolve_interruption_basis(
    context: &SessionContext,
    interruption: &NarrationInterruption,
) -> CodedResult<SessionMessage> {
    let replacement = context.messages.iter().rev().find(|message| {
        (message.kind() == SessionMessageKind::User
            || message.content_kind() == Some(ContentKind::PlayerActionResponse))
            && interruption
                .resolving_retry_id
                .as_deref()
                .is_none_or(|retry_id| content_is(message, "attempt_id", retry_id))
            && content_is(message, "redirect_interruption_id", &interruption.interruption_id)
    });
    match replacement {
        Some(message) => Ok(message.clone()),
        None => resolve_retry_basis_message(context, &interruption.failed_attempt_id),
    }
}

/// The phase an interrupted GM turn resumes from.
fn recovery_kind(
    context: &SessionContext,
    basis: &SessionMessage,
    interruption: &NarrationInterruption,
) -> &'static str {
    if pending_campaign_file_checkpoint(context, basis.message_id()) {
        "campaign_file_checkpoint"
    } else if interruption.last_action_id.is_some() {
        "post_mechanics_narration"
    } else if content_is(basis, "kind", "campaign_start") {
        "opening"
    } else {
        "uncommitted_player_action"
    }
}

/// One safe stable category for a recoverable terminal attempt.
fn failure_category(error: &SessionFailure, cancelled: bool) -> String {
    if cancelled {
        return "user_cancelled".into();
    }
    match error {
        SessionFailure::Turn(TurnFailure::Provider(error)) => error.category().as_str().into(),
        SessionFailure::Turn(TurnFailure::Coded(error)) if is_command_rejected(error) => error.code.clone(),
        _ => "local_adapter_error".into(),
    }
}

/// What a failed turn's terminal keeps besides its category, so the story can say why it ended: the last
/// `mistake` of a turn that stopped to ask the player, or the `allowance_used` of an account whose allowance
/// is used up (`resets_at` is null when the provider gave no time), or the connection that needs a sign-in
/// or a new key (`sign_in`: its id, and what the player is told), or why the service refused this one
/// request (`request_refused`: what the player is told), or what else to check of a rate limit that may be
/// used-up credits (`also_check`).
fn terminal_detail(error: &SessionFailure) -> Option<(&'static str, Json)> {
    match error {
        SessionFailure::Turn(TurnFailure::Coded(error)) => {
            crate::provider_turn::mistakes::asked_player_about(error)
                .map(|mistake| ("mistake", json!(mistake)))
        }
        SessionFailure::Turn(TurnFailure::Provider(error)) => {
            if let Some(needed) = &error.sign_in {
                let says = needed.sign_in.after_a_reply(error.opening);
                return Some(("sign_in", json!({"provider_id": needed.provider_id, "says": says})));
            }
            if let Some(why) = error.request_refused {
                return Some(("request_refused", json!({"says": why.after_a_reply(error.opening)})));
            }
            if let Some(used) = error.allowance {
                return Some(("allowance_used", json!({"resets_at": used.resets_at})));
            }
            error.may_be_credits.then(|| ("also_check", json!(sylvia_provider::sign_in::CHECK_CREDITS)))
        }
        _ => None,
    }
}

/// `error` as an opening that failed is told, when it is one's: the player wrote nothing of it.
fn told_for(error: SessionFailure, opening: bool) -> SessionFailure {
    match error {
        SessionFailure::Turn(TurnFailure::Provider(error)) if opening => {
            SessionFailure::Turn(TurnFailure::Provider(error.in_an_opening()))
        }
        other => other,
    }
}

/// `"Application authority owner is closed"`: the owner's `RuntimeError` once it has shut down.
fn owner_closed(error: &CodedError) -> bool {
    error.message == "Application authority owner is closed"
}

/// The refusal a cancelled run's unwind answers when the owner shut down under it.
fn cancelled_during_shutdown() -> SessionFailure {
    failure(rejected("Agent session provider work was cancelled during owner shutdown"))
}

/// The identities an attempt's records carry: from a run's request, or a Retry's.
#[derive(Clone, Copy)]
struct AttemptIds<'a> {
    session_id: &'a str,
    attempt_id: &'a str,
    basis_message_id: &'a str,
    turn_id: &'a str,
}

impl SessionRunRequest {
    fn ids(&self) -> AttemptIds<'_> {
        AttemptIds {
            session_id: &self.session_id,
            attempt_id: &self.attempt_id,
            basis_message_id: &self.message_id,
            turn_id: &self.turn_id,
        }
    }
}

/// Clears the run's reservation (pending, Stop requested) when `run` ends.
struct Reservation<'a> {
    state: &'a Mutex<LoopState>,
    session_id: String,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.pending.remove(&self.session_id);
        state.stop_requested.remove(&self.session_id);
    }
}

impl ActiveRun {
    /// Safe prose held until it completes.
    fn emit_provisional(&self, kind: SessionMessageKind, text: &str) -> CodedResult<()> {
        if !matches!(kind, SessionMessageKind::SafeThink | SessionMessageKind::Talk) {
            return Err(type_error("Only safe prose can enter a provisional session projection"));
        }
        // No length cap: the model's own output limit bounds a reply.
        let mut provisional = self.provisional();
        let kind_value = kind.as_str();
        if let Some(current) = provisional.items.last_mut() {
            if current.get("kind").and_then(Json::as_str) == Some(kind_value) {
                let joined = current.get("text").map_or_else(String::new, python_text) + text;
                current.insert("text".into(), joined.into());
                return Ok(());
            }
        }
        provisional.items.push(object(vec![
            ("kind", json!(kind_value)),
            ("text", json!(text)),
            ("collapsed_by_default", json!(kind == SessionMessageKind::SafeThink)),
            ("provisional", json!(true)),
            ("attempt_id", json!(self.attempt_id)),
        ]));
        Ok(())
    }

    /// The kind of the latest provisional segment.
    fn provisional_kind(&self) -> Option<String> {
        self.provisional()
            .items
            .last()
            .map(|item| item.get("kind").map_or_else(|| "None".to_owned(), python_text))
    }
}

/// A coded refusal as the provider loop's error.
fn provider_failure(error: CodedError) -> SessionProviderError {
    error.into()
}

impl CampaignSessionLoop {
    pub fn new(owner: Arc<dyn TurnOwner>, hooks: LoopHooks) -> Self {
        Self {
            owner,
            hooks,
            state: Mutex::new(LoopState::default()),
            ids: Arc::new(crate::working_context::uuid4_hex),
        }
    }

    /// The stateless MCP client's identity source (tests pin it).
    pub fn with_ids(mut self, ids: Arc<dyn Fn() -> String + Send + Sync>) -> Self {
        self.ids = ids;
        self
    }

    fn state(&self) -> MutexGuard<'_, LoopState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reserve the session for new provider work. A compaction running between turns is
    /// cancelled and waited for first, so the new work never waits on it; then the session must
    /// have no admitted work.
    async fn reserve_session(&self, session_id: &str) -> Result<(), SessionFailure> {
        loop {
            let mut finished = {
                let mut state = self.state();
                if let Some(running) = state.maintenance.get(session_id) {
                    let _ = running.control.cancel();
                    running.finished.clone()
                } else {
                    if state.active.contains_key(session_id) || state.pending.contains(session_id) {
                        return Err(failure(rejected("Agent session already has active provider work")));
                    }
                    state.pending.insert(session_id.to_owned());
                    return Ok(());
                }
            };
            // A dropped sender also means the compaction has let go.
            let _ = finished.wait_for(|done| *done).await;
        }
    }

    /// Whether a compaction is running between turns for the session.
    pub fn maintenance_running(&self, session_id: &str) -> bool {
        self.state().maintenance.contains_key(session_id)
    }

    /// Cancel the session's between-turns compaction, if one runs; it lets go of the session
    /// at its next await.
    fn cancel_maintenance(state: &LoopState, session_id: &str) {
        if let Some(running) = state.maintenance.get(session_id) {
            let _ = running.control.cancel();
        }
    }

    fn active(&self, session_id: &str) -> Option<Arc<ActiveRun>> {
        self.state().active.get(session_id).cloned()
    }

    fn active_run(&self, session_id: &str) -> CodedResult<Arc<ActiveRun>> {
        self.active(session_id).ok_or_else(no_active_run)
    }

    /// Persist the run's completed provisional segments and the steering, then queue it while the
    /// provider still accepts it.
    pub async fn steer(&self, session_id: &str, text: &str, message_id: &str) -> CodedResult<()> {
        let active = self.active_run(session_id)?;
        let owner = Arc::clone(&self.owner);
        let run = Arc::clone(&active);
        active
            .control
            .admit_steering(text, || async move {
                for (segment_id, kind, content) in run.take_completed_provisional()? {
                    owner
                        .append_live_steering_message(session_id, &segment_id, kind, &content)
                        .await
                        .map_err(AuthorityFailure::into_coded)?;
                }
                let content = object(vec![("text", json!(text))]);
                owner
                    .append_live_steering_message(
                        session_id,
                        message_id,
                        SessionMessageKind::Steering,
                        &content,
                    )
                    .await
                    .map_err(AuthorityFailure::into_coded)?;
                Ok(())
            })
            .await
    }

    /// Archiving a Builder chat: refuse while the session has admitted or queued provider work
    /// (not while it is only preparing), else run `write` with the loop's state held, so no work
    /// is admitted in between. `write` runs under a std mutex, so it must not await: the owner
    /// calls it on a blocking thread.
    pub fn excluding_admitted_work<T>(
        &self,
        session_id: &str,
        write: impl FnOnce() -> CodedResult<T>,
    ) -> CodedResult<T> {
        excluding_admitted_work(&self.state(), session_id, write)
    }

    /// Where the session's run is (`active` with its attempt, `pending`, `preparing`, or `idle`),
    /// from the loop's registry alone.
    pub fn run_state(&self, session_id: &str) -> Json {
        let state = self.state();
        if let Some(run) = state.active.get(session_id) {
            return json!({"active": run.attempt_id});
        }
        if state.pending.contains(session_id) {
            return json!("pending");
        }
        if state.preparing.contains(session_id) {
            return json!("preparing");
        }
        json!("idle")
    }

    /// No run is pending, preparing or active.
    pub fn assert_idle(&self, session_id: &str) -> CodedResult<()> {
        let state = self.state();
        Self::cancel_maintenance(&state, session_id);
        if state.active.contains_key(session_id)
            || state.pending.contains(session_id)
            || state.preparing.contains(session_id)
        {
            return Err(rejected(
                "Agent session settings cannot change during pending or active provider work",
            ));
        }
        Ok(())
    }

    /// Stop Session, linearised against pending and active provider work.
    pub async fn stop_agent_session(&self, session_id: &str) -> CodedResult<SessionRecord> {
        let active = {
            let mut state = self.state();
            Self::cancel_maintenance(&state, session_id);
            let active = state.active.get(session_id).cloned();
            match &active {
                None if state.pending.contains(session_id) => {
                    state.stop_requested.insert(session_id.to_owned());
                }
                Some(active) => {
                    state.stop_requested.insert(session_id.to_owned());
                    active.control.cancel()?;
                }
                None => {}
            }
            active
        };
        if let Some(active) = active {
            let interruption =
                match self.owner.interrupt_narration(&active.campaign_id, &active.attempt_id).await {
                    Ok(interruption) => Some(interruption),
                    // Provider completion may win this race; stopping the now-idle session remains valid.
                    Err(error) if error.is_command_rejected() => None,
                    Err(error) => return Err(error.into_coded()),
                };
            if let Some(interruption) = interruption {
                self.state().last_interruption.insert(session_id.to_owned(), interruption.clone());
                self.record_interrupted_terminal(
                    session_id,
                    &interruption,
                    "user_cancelled",
                    None,
                    Some(&active),
                )
                .await
                .map_err(coded)?;
            }
        }
        self.owner.stop_agent_session(session_id).await.map_err(AuthorityFailure::into_coded)
    }

    /// Stop one active provider call through the interruption path.
    pub async fn stop(&self, session_id: &str) -> CodedResult<SessionStopResult> {
        let active = self.active_run(session_id)?;
        let interruption = self
            .owner
            .interrupt_narration(&active.campaign_id, &active.attempt_id)
            .await
            .map_err(AuthorityFailure::into_coded)?;
        self.state().last_interruption.insert(session_id.to_owned(), interruption.clone());
        self.record_interrupted_terminal(session_id, &interruption, "user_cancelled", None, Some(&active))
            .await
            .map_err(coded)?;
        self.owner.stop_agent_session(session_id).await.map_err(AuthorityFailure::into_coded)?;
        Ok(SessionStopResult { interruption, cancellation_count: active.control.cancellation_count() })
    }

    pub async fn expire(&self, session_id: &str, now: f64) -> CodedResult<SessionStopResult> {
        let active = self.active_run(session_id)?;
        let interruption = self
            .owner
            .expire_narration(&active.campaign_id, &active.attempt_id, now)
            .await
            .map_err(AuthorityFailure::into_coded)?;
        self.state().last_interruption.insert(session_id.to_owned(), interruption.clone());
        Ok(SessionStopResult { interruption, cancellation_count: active.control.cancellation_count() })
    }

    /// Live work, or its saved outcome.
    pub async fn builder_activity(
        &self,
        session_id: &str,
        attempt_id: Option<&str>,
    ) -> CodedResult<Option<JsonMap>> {
        let (active, pending) = {
            let state = self.state();
            (state.active.get(session_id).cloned(), state.pending.contains(session_id))
        };
        // Read after the live snapshot: terminal evidence is saved before live work is removed.
        let attempt_id =
            attempt_id.map(str::to_owned).or_else(|| active.as_ref().map(|run| run.attempt_id.clone()));
        let basis = self.owner.session_activity_basis(session_id, attempt_id.as_deref()).await?;
        let is_builder = basis.session.role() == WriterRole::Builder;
        if !is_builder && !basis.has_compaction {
            return Ok(None);
        }
        let attempt_id = match (attempt_id, &basis.accepted) {
            (Some(attempt_id), _) => attempt_id,
            // `str(basis.accepted.content["attempt_id"])`.
            (None, Some(accepted)) => {
                python_text(accepted.content().get("attempt_id").ok_or_else(|| missing_key("attempt_id"))?)
            }
            (None, None) => return Ok(None),
        };
        let mut activity = JsonMap::new();
        activity.insert("attempt_id".into(), Json::String(attempt_id.clone()));
        if let Some(terminal) = &basis.terminal {
            let status = terminal.content().get("status").cloned().ok_or_else(|| missing_key("status"))?;
            activity.insert("status".into(), status);
            return Ok(Some(activity));
        }
        if let Some(active) = active.filter(|run| run.attempt_id == attempt_id) {
            activity.insert("status".into(), json!("active"));
            activity.insert("status_hint".into(), json!(active.control.status_hint()));
            return Ok(Some(activity));
        }
        let status = match (&basis.accepted, pending) {
            (None, _) => "unavailable",
            (Some(_), true) => "active",
            (Some(_), false) => "interrupted",
        };
        activity.insert("status".into(), json!(status));
        Ok(Some(activity))
    }

    /// Live owner observations of the active run.
    pub async fn activity_progress(&self, session_id: &str) -> CodedResult<Option<JsonMap>> {
        let Some(active) = self.active(session_id) else { return Ok(None) };
        let mut progress = object(vec![
            ("attempt_id", json!(active.attempt_id)),
            ("basis_message_id", json!(active.basis_message_id)),
        ]);
        progress.extend(active.control.progress.snapshot());
        Ok(Some(progress))
    }

    /// Private-data-free progress of the active run.
    pub fn context_status_hint(&self, session_id: &str) -> Option<String> {
        self.active(session_id).and_then(|active| active.control.status_hint())
    }

    /// The active run's provisional prose.
    pub fn provisional_session_projection(&self, session_id: &str) -> Vec<JsonMap> {
        self.active(session_id).map(|active| active.provisional().items.clone()).unwrap_or_default()
    }

    pub async fn disconnect(&self, session_id: &str, now: f64) -> CodedResult<f64> {
        let active = self.active_run(session_id)?;
        self.owner
            .disconnect_narration(&active.campaign_id, &active.attempt_id, now)
            .await
            .map_err(AuthorityFailure::into_coded)
    }

    pub async fn reconnect(
        &self,
        session_id: &str,
        now: f64,
        acknowledged_sequence: i64,
    ) -> CodedResult<CanonicalReplay> {
        let active = self.active_run(session_id)?;
        self.owner
            .reconnect_narration(&active.campaign_id, &active.attempt_id, now, acknowledged_sequence)
            .await
            .map_err(AuthorityFailure::into_coded)
    }
}

/// A loop failure as a command's refusal.
fn coded(error: SessionFailure) -> CodedError {
    match error {
        SessionFailure::Turn(TurnFailure::Coded(error)) => error,
        SessionFailure::Turn(TurnFailure::Provider(error)) => {
            CodedError::new("internal_error", error.to_string())
        }
        SessionFailure::AgentLoop { reason, message } => CodedError::new(reason, message),
    }
}

/// [`CampaignSessionLoop::excluding_admitted_work`] over the held state.
fn excluding_admitted_work<T>(
    state: &LoopState,
    session_id: &str,
    write: impl FnOnce() -> CodedResult<T>,
) -> CodedResult<T> {
    if state.active.contains_key(session_id) || state.pending.contains(session_id) {
        return Err(CodedError::new(
            "builder_chat_work_in_progress",
            "Finish or stop this Builder's work before archiving it",
        )
        .with_error_type("CommandRejected"));
    }
    write()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The owner's reason for not ending a told reply is about its records: the log gets the code, the
    /// player gets what became of the reply. Any other failure stays as it is.
    #[test]
    fn a_reply_the_owner_will_not_end_leaves_its_code_in_the_log() {
        static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
        sylvia_provider::log::set_warning_sink(Arc::new(|code: &str| {
            SAID.lock().unwrap().push(code.to_owned());
        }));
        let told = |error: CodedError| match ending_failure(AuthorityFailure::Coded(error)) {
            SessionFailure::Turn(TurnFailure::Coded(error)) => error.message,
            _ => panic!("an ending the owner refuses is a coded failure"),
        };
        let said = || {
            SAID.lock().unwrap().iter().filter(|code| *code == sylvia_provider::log::REPLY_NOT_ENDED).count()
        };
        assert_eq!(told(CodedError::new("internal_error", "The disk is full")), "The disk is full");
        assert_eq!(said(), 0);
        assert_eq!(
            told(rejected("Record the scene's facts first")),
            "The Game Master's reply was cut off. Everything up to here is saved."
        );
        assert_eq!(said(), 1);
    }

    /// New input that a crash cut off is what the next Retry answers, not the input it replaced.
    #[test]
    fn a_retry_answers_the_latest_input_once_a_crashed_one_is_let_go() {
        let said = |sequence: i64, kind: SessionMessageKind, content: Json| {
            SessionMessage::new("session-1", sequence, format!("message-{sequence}"), kind, &content, None)
                .unwrap()
        };
        let session = SessionRecord::new(sylvia_domain::session::SessionRecordFields {
            session_id: "session-1".into(),
            campaign_id: Some("campaign-1".into()),
            role: sylvia_domain::authority::WriterRole::Dm,
            provider_id: "provider".into(),
            model_id: "provider/model".into(),
            status: sylvia_domain::session::SessionStatus::Active,
            parent_session_id: None,
            selected_skill: None,
            scope: Vec::new(),
            reasoning_effort: None,
            reasoning_effort_once: None,
        })
        .unwrap();
        let redirect = |attempt: &str| json!({"text": "Another way", "attempt_id": attempt, "redirect_interruption_id": "int-1"});
        let context = SessionContext {
            session,
            messages: vec![
                said(1, SessionMessageKind::User, json!({"text": "The first way", "attempt_id": "att-1"})),
                said(2, SessionMessageKind::User, redirect("retry-1")),
                said(3, SessionMessageKind::User, redirect("retry-2")),
            ],
        };
        let answered = |reserved: Option<&str>, interruption_id: &str| {
            let interruption = NarrationInterruption {
                campaign_id: "campaign-1".into(),
                interruption_id: interruption_id.into(),
                turn_id: "turn-2".into(),
                last_action_id: None,
                failed_attempt_id: "att-1".into(),
                retryable: true,
                resolving_retry_id: reserved.map(str::to_owned),
                resolved_sequence: None,
            };
            resolve_interruption_basis(&context, &interruption).unwrap().message_id().to_owned()
        };
        assert_eq!(answered(Some("retry-1"), "int-1"), "message-2", "a reserved Retry answers its own");
        assert_eq!(answered(None, "int-1"), "message-3", "with none reserved, the latest");
        assert_eq!(answered(Some("retry-3"), "int-1"), "message-1", "a plain Retry answers the first");
        assert_eq!(answered(None, "int-2"), "message-1", "another interruption's input is not its own");
    }

    fn refusal(state: &LoopState) -> CodedError {
        excluding_admitted_work(state, "session-1", || -> CodedResult<()> {
            panic!("refused work must not write")
        })
        .unwrap_err()
    }

    fn assert_refused(error: &CodedError) {
        assert_eq!(error.code, "builder_chat_work_in_progress");
        assert_eq!(error.message, "Finish or stop this Builder's work before archiving it");
        assert_eq!(error.error_type, Some("CommandRejected"));
    }

    #[test]
    fn a_used_up_allowance_is_kept_with_its_reset() {
        for (resets_at, kept) in [(Some(1_800_000_000), json!(1_800_000_000)), (None, Json::Null)] {
            let error = sylvia_provider::error::ProviderError::allowance_used("used up", resets_at);
            let failed = SessionFailure::Turn(TurnFailure::Provider(error));
            assert_eq!(terminal_detail(&failed), Some(("allowance_used", json!({"resets_at": kept}))));
        }
        // An allowance that is known to be used up says when it starts again, whatever else may be checked.
        let mut both = sylvia_provider::error::ProviderError::allowance_used("used up", Some(1_800_000_000));
        both.may_be_credits = true;
        let failed = SessionFailure::Turn(TurnFailure::Provider(both));
        assert_eq!(terminal_detail(&failed), Some(("allowance_used", json!({"resets_at": 1_800_000_000}))));
        let paused = sylvia_provider::error::ProviderError::rate_limit("a moment", Some(3.0));
        assert_eq!(terminal_detail(&SessionFailure::Turn(TurnFailure::Provider(paused.clone()))), None);
        let unclear = br#"{"error": {"code": "insufficient_quota"}}"#;
        let failed = SessionFailure::Turn(TurnFailure::Provider(paused.refused_with(429, unclear, None)));
        assert_eq!(
            terminal_detail(&failed),
            Some(("also_check", json!(sylvia_provider::sign_in::CHECK_CREDITS)))
        );
    }

    #[test]
    fn a_refused_sign_in_is_kept_with_its_connection_and_words() {
        use sylvia_provider::{error::ProviderError, sign_in::SignIn, sign_in::SignInNeeded};
        let mut error = ProviderError::signed_out("sign in");
        let sign_in = SignIn::Refused("Claude");
        error.sign_in = Some(Box::new(SignInNeeded { provider_id: "claude_runtime".into(), sign_in }));
        let says = "Claude refused this sign-in. Sign in again in Settings, then retry. Saved work is kept.";
        assert_eq!(
            terminal_detail(&SessionFailure::Turn(TurnFailure::Provider(error))),
            Some(("sign_in", json!({"provider_id": "claude_runtime", "says": says})))
        );
    }

    #[test]
    fn a_refused_request_is_kept_with_its_words_and_no_connection() {
        use sylvia_provider::error::{ErrorKind, ProviderError};
        use sylvia_provider::reply::provider_error_reply;
        let error = ProviderError::new(ErrorKind::Authentication, "no").refused_with(403, b"{}", None);
        let says = provider_error_reply(&error, None).message;
        let failed = SessionFailure::Turn(TurnFailure::Provider(error));
        assert_eq!(terminal_detail(&failed), Some(("request_refused", json!({"says": says}))));
        assert_eq!(failure_category(&failed, false), "invalid_request");
    }

    #[test]
    fn admitted_work_refuses_the_archive() {
        let mut state = LoopState::default();
        state.active.insert(
            "session-1".into(),
            Arc::new(ActiveRun {
                campaign_id: "campaign-1".into(),
                attempt_id: "attempt-1".into(),
                control: Arc::new(ProviderControl::new()),
                basis_message_id: None,
                provisional: Mutex::default(),
            }),
        );
        assert_refused(&refusal(&state));
    }

    #[test]
    fn queued_work_refuses_the_archive() {
        let mut state = LoopState::default();
        state.pending.insert("session-1".into());
        assert_refused(&refusal(&state));
    }

    #[test]
    fn an_idle_session_writes_and_preparing_work_does_not_refuse() {
        let mut state = LoopState::default();
        assert_eq!(excluding_admitted_work(&state, "session-1", || Ok(1)).unwrap(), 1);
        // Only active and pending work refuse.
        state.preparing.insert("session-1".into());
        assert_eq!(excluding_admitted_work(&state, "session-1", || Ok(2)).unwrap(), 2);
        // Another session's work does not matter, and the write's own refusal passes through.
        state.pending.insert("session-2".into());
        let written = excluding_admitted_work(&state, "session-1", || -> CodedResult<()> {
            Err(CodedError::rejected("own refusal"))
        });
        assert_eq!(written.unwrap_err().message, "own refusal");
    }
}
