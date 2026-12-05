//! The application owner as a GM turn sees it: the port `sylvia-owner` implements over the store.
//!
//! - [`OpeningReads`]: the reads the request assembly makes (`ProviderSessionAdapter._owner`).
//! - [`TurnOwner`]: the owner calls a GM turn makes beyond those reads, with the types its
//!   signatures carry ([`ManualRetryCall`], [`HeldWork`], [`NarrationAttemptStart`], the Retry's
//!   [`LoopRetryNarration`] and [`NarrationStream`], the listing's [`CatalogEntry`]).
//! - [`AuthorityFailure`]: an exception an owner operation raised, in its Python class, and the
//!   parts of it a rejected tool call reports ([`AuthorityRefusal`]).
//!
//! Python's adapter holds an `AuthorityOwner` and calls these methods on it, some directly and
//! some through `getattr`; every one exists on the real owner, so they are plain methods here.
//! Lane 3 implements this trait over the store in `sylvia-app`. The shapes are Python's: the
//! arguments it passes and the values it reads back.
//!
//! This module is a leaf of the crate's import graph (#635): the session loop, the stateless MCP
//! tools and the request assembly all depend on it, and it depends on none of them.

use crate::session_loop::SessionFailure;
use std::sync::Arc;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    ActionReceipt, CampaignConstructionBasis, CampaignDisplaySnapshot, CampaignSnapshot, CanonicalEvent,
    CanonicalReplay, ManualRetryResult, ModelDecisionBoundary, ModelToolBehavior, NarrationInterruption,
    ProseChannel,
};
use sylvia_domain::error::{DomainError, MechanicsDetails};
use sylvia_domain::package_library::PackageLockRecord;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind, SessionRecord};
use sylvia_provider::BoxFuture;

/// The reads the request assembly makes, in Python's shapes.
pub trait OpeningReads: Send + Sync {
    /// `session_context(session_id)`.
    fn session_context<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionContext>>;

    /// `model_context_owner(campaign_id)`: the GM context owner a package declares, if any.
    fn model_context_owner<'a>(&'a self, campaign_id: &'a str)
        -> BoxFuture<'a, CodedResult<Option<JsonMap>>>;

    /// `player_action_context(campaign_id)`.
    fn player_action_context<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    /// `player_action_response_context(campaign_id, response)`.
    fn player_action_response_context<'a>(
        &'a self,
        campaign_id: &'a str,
        response: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    /// `action_sequence_response_results(session_id=..., basis_message_id=...)`.
    fn action_sequence_response_results<'a>(
        &'a self,
        session_id: &'a str,
        basis_message_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    /// `canonical_replay(campaign_id, acknowledged_sequence=...)`.
    fn canonical_replay<'a>(
        &'a self,
        campaign_id: &'a str,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, CodedResult<CanonicalReplay>>;

    /// `ruleset_gm_operating_guide(campaign_id)`.
    fn ruleset_gm_operating_guide<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<String>>>;

    /// `model_context_snapshot(campaign_id)`.
    fn model_context_snapshot<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignDisplaySnapshot, Option<ModelDecisionBoundary>)>>;

    /// `campaign_knowledge_catalog(session_id)`: read when the adapter was given no knowledge.
    fn campaign_knowledge_catalog<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// `package_text_file(package_id, version, sha256, path, maximum_bytes=...)`.
    fn package_text_file<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
        path: &'a str,
        maximum_bytes: i64,
    ) -> BoxFuture<'a, CodedResult<String>>;

    /// `snapshot(campaign_id)`.
    fn snapshot<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignSnapshot>>;

    /// `campaign_construction_basis(campaign_id)`.
    fn campaign_construction_basis<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<CampaignConstructionBasis>>;
}

/// The owner calls a GM turn makes beyond the request assembly's reads (`TurnOwner`, agreed
/// with lane 3): each is the owner's whole operation, locks included. The turn-loop PRs add
/// their calls as they land; one not yet ported answers `rust_port_pending`.
pub trait TurnOwner: OpeningReads {
    /// An object alive exactly as long as the application owner, under which the state Python
    /// keys by the owner object itself is kept (the context ledgers, shared by every adapter
    /// the owner runs). `None`: each adapter keeps its own, as Python does for an owner that
    /// cannot be weakly referenced.
    fn owner_token(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        None
    }

    /// `model_decision_boundary(campaign_id)`: the current actor or side decision scope.
    fn model_decision_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>>;

    /// `campaign_preparation_boundary(campaign_id)`: the required starting choices, if any.
    fn campaign_preparation_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>>;

    /// `current_package_lock(campaign_id)`.
    fn current_package_lock<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<PackageLockRecord>>;

    /// `record_admin_full_audit(payload)`: kept only while Admin Full Audit is on.
    fn record_admin_full_audit(&self, payload: JsonMap) -> CodedResult<()>;

    /// `record_mechanics_diagnostic(session_id=..., turn_id=..., action_id=..., tool_name=...,
    /// rejection_code=..., validation_field_paths=..., state_changed=...)`: bounded
    /// metadata-only mechanics evidence. `diagnostic` is the payload Python builds from those
    /// arguments, in its key order (`kind`, `privacy`, then the arguments).
    fn record_mechanics_diagnostic(&self, diagnostic: JsonMap) -> CodedResult<()>;

    /// `campaign_panels(campaign_id)`: the campaign's current panels and player controls.
    fn campaign_panels<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// `action_sequence(session_id=..., sequence_id=...)`: the latest saved action sequence (of
    /// that identity, when one is given), as read; `None` when there is none. `sequence_id` is the
    /// value Python passes, compared with Python's `==`.
    fn action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<Option<JsonMap>, AuthorityFailure>>;

    /// `_compose_action_sequence_from_agent(campaign_id=..., session_id=..., sequence_id=...,
    /// expected_revision=..., expected_version=..., steps=...)`.
    fn compose_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ComposeRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// `_execute_action_sequence_from_agent(campaign_id=..., session_id=..., sequence_id=...,
    /// expected_version=..., confirmation=...)`.
    fn execute_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ExecuteRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// `provider_continuation(session_id, response_id, provider_id=..., model_id=...)`: one
    /// selected provider exchange's private continuation, as stored.
    fn provider_continuation<'a>(
        &'a self,
        session_id: &'a str,
        response_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<Json>>>;

    /// `package_record(package_id, version, sha256)`.
    fn package_record<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
    ) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// `package_lock_lineage(campaign_id)`: every lock the campaign has had, oldest first.
    fn package_lock_lineage<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<PackageLockRecord>>>;

    /// `append_agent_message(session_id=..., message_id=..., kind=..., content=...)`.
    fn append_agent_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>>;

    /// `catalog(campaign_id)`, or `catalog(campaign_id, include_unexposed=True)`: the
    /// campaign's admitted tools, as the MCP listing reads them.
    fn catalog<'a>(
        &'a self,
        campaign_id: &'a str,
        include_unexposed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<CatalogEntry>>>;

    /// `accepted_campaign_plan(campaign_id).content`: refused with `CommandRejected("Accepted
    /// Campaign Plan is unavailable")` when there is none.
    fn accepted_campaign_plan<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// `campaign_narrative_options(session_id)`: the Campaign File note types one DM session
    /// may write, and their choices.
    fn campaign_narrative_options<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// `execute_action(command)`: one mechanic executed by the owner, refused in Python's class.
    fn execute_action<'a>(
        &'a self,
        command: &'a sylvia_domain::authority::ActionCommand,
    ) -> BoxFuture<'a, Result<sylvia_app::authority::actions::ActionExecution, AuthorityFailure>>;

    /// `session_activity_basis(session_id, attempt_id=None)`: the saved attempt facts the
    /// activity indicator reads, without the conversation.
    fn session_activity_basis<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: Option<&'a str>,
    ) -> BoxFuture<'a, CodedResult<sylvia_domain::session::SessionActivityBasis>>;

    /// `current_open_turn(campaign_id)`: the campaign's open TURN, if any.
    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>>;

    /// `update_campaign_file(session_id=..., update_id=..., updates=..., basis_message_ids=...,
    /// turn_id=...)`: one validated Campaign File batch committed, refused in Python's class.
    fn update_campaign_file<'a>(
        &'a self,
        session_id: &'a str,
        update_id: &'a str,
        updates: Vec<JsonMap>,
        basis_message_ids: Vec<String>,
        turn_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// `search_campaign_knowledge(campaign_id, query=..., sources=..., limit=..., offset=...)`:
    /// the arguments as the MCP request gave them (the owner checks their types itself).
    fn search_campaign_knowledge<'a>(
        &'a self,
        campaign_id: &'a str,
        query: &'a Json,
        sources: Option<&'a Json>,
        limit: &'a Json,
        offset: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// `actor_decision_request(campaign_id, turn_id=...)`: one opted-in actor's observation and
    /// offered operations, or `None` when the campaign's package does not isolate participants.
    fn actor_decision_request<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::actor_decisions::ActorDecisionRequest>>>;

    /// `actor_context(session_id, context_id, provider_id=..., model_id=...)`: only the selected
    /// participant's private provider-compatible history, `None` when it has none.
    fn actor_context<'a>(
        &'a self,
        session_id: &'a str,
        context_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>>;

    /// `actor_decision_command(request, choice_id=..., session_id=..., owner_id=...,
    /// provider_id=..., model_id=...)`: the engine command for one offered choice, bound to the
    /// request's authoritative actor and revision.
    #[allow(clippy::too_many_arguments)]
    fn actor_decision_command<'a>(
        &'a self,
        request: &'a sylvia_app::actor_decisions::ActorDecisionRequest,
        choice_id: &'a str,
        session_id: &'a str,
        owner_id: &'a str,
        provider_id: Option<&'a str>,
        model_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<sylvia_domain::authority::ActionCommand, AuthorityFailure>>;

    /// `read_campaign_reference(campaign_id, source=..., path=...)`.
    fn read_campaign_reference<'a>(
        &'a self,
        campaign_id: &'a str,
        source: &'a Json,
        path: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    // The session loop's DM run (T5a-2). Each answer keeps its Python class
    // (`AuthorityFailure`), since the loop catches `CommandRejected` and reports its code.

    /// `agent_session_work(session_id)`: the session's context, read once its campaign's work is
    /// held; the work is released when the returned guard drops.
    fn agent_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>>;

    /// `builder_session_work(session_id)`: a Builder session's context under its held work.
    fn builder_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>>;

    /// `campaign_ending_choice_text(session_id, message_id, choice)`.
    fn campaign_ending_choice_text<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        choice: &'a JsonMap,
    ) -> BoxFuture<'a, Result<String, AuthorityFailure>>;

    /// `player_action_response_basis(session_id, action_id, automatic=...)`.
    fn player_action_response_basis<'a>(
        &'a self,
        session_id: &'a str,
        action_id: &'a str,
        automatic: bool,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// `unresolved_session_interruption(context)`: the interruption plain input would leave
    /// behind, and whether it can be redirected.
    fn unresolved_session_interruption<'a>(
        &'a self,
        context: &'a SessionContext,
    ) -> BoxFuture<'a, Result<Option<(NarrationInterruption, bool)>, AuthorityFailure>>;

    /// `narration_interruption(campaign_id, interruption_id)`.
    fn narration_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    /// `redirect_narration(session_id=..., message_id=..., interruption_id=..., content=...)`.
    fn redirect_narration<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    /// `saved_action_receipt(campaign_id, action_id)`.
    fn saved_action_receipt<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<ActionReceipt, AuthorityFailure>>;

    /// `start_narration_attempt(campaign_id=..., attempt_id=..., turn_id=..., cancel=...,
    /// last_action_id=..., interruption_id=...)`.
    fn start_narration_attempt(
        &self,
        start: NarrationAttemptStart,
    ) -> BoxFuture<'_, Result<(), AuthorityFailure>>;

    /// `emit_narration_token(campaign_id, attempt_id, channel, token, response_blocks=...)`.
    fn emit_narration_token<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// `flush_narration(campaign_id, attempt_id)`.
    fn flush_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// `bind_narration_action(campaign_id, attempt_id, action_id)`.
    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// `complete_narration_attempt(campaign_id, attempt_id)`.
    fn complete_narration_attempt<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>>;

    /// `interrupt_narration(campaign_id, attempt_id)`.
    fn interrupt_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    /// `disconnect_narration(campaign_id, attempt_id, now=...)`.
    fn disconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<f64, AuthorityFailure>>;

    /// `reconnect_narration(campaign_id, attempt_id, now=..., acknowledged_sequence=...)`.
    fn reconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, Result<CanonicalReplay, AuthorityFailure>>;

    /// `expire_narration(campaign_id, attempt_id, now=...)`.
    fn expire_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    /// `append_private_provider_record(record)`.
    fn append_private_provider_record<'a>(
        &'a self,
        record: &'a ProviderPrivateRecord,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// `finish_private_provider_attempt(session_id, attempt_id, completed=...)`.
    fn finish_private_provider_attempt<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: &'a str,
        completed: bool,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// `append_session_canonical_references(session_id, events)`.
    fn append_session_canonical_references<'a>(
        &'a self,
        session_id: &'a str,
        events: &'a [CanonicalEvent],
    ) -> BoxFuture<'a, Result<Vec<SessionMessage>, AuthorityFailure>>;

    /// `append_live_steering_message(session_id=..., message_id=..., kind=..., content=...)`.
    fn append_live_steering_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, Result<SessionMessage, AuthorityFailure>>;

    /// `manual_retry(campaign_id=..., interruption_id=..., retry_id=..., narrator=..., cancel=...,
    /// on_attempt_started=...)`: one manual Retry under the campaign's work. A failure after the
    /// Retry's attempt started interrupts the still-live attempt before it is returned.
    fn manual_retry<'a>(
        &'a self,
        call: ManualRetryCall,
        on_attempt_started: AttemptStarted<'a>,
        narrator: Box<dyn LoopRetryNarration + 'a>,
    ) -> BoxFuture<'a, Result<ManualRetryResult, RetryRefusal>>;

    /// `retryable_interruption(campaign_id, failed_attempt_id=...)`.
    fn retryable_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        failed_attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<NarrationInterruption>, AuthorityFailure>>;

    /// `stop_agent_session(session_id)`: the owner's Stop Session.
    fn stop_agent_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<SessionRecord, AuthorityFailure>>;
}

/// `manual_retry`'s keyword arguments, beside its callbacks.
pub struct ManualRetryCall {
    pub campaign_id: String,
    pub interruption_id: String,
    pub retry_id: String,
    /// `cancel`: the Retry's cancel callback.
    pub cancel: Arc<dyn Fn() + Send + Sync>,
}

/// `on_attempt_started()`: run once the Retry's attempt started, before its narrator. A failure
/// is the narrator's failure (Python raises it inside the same `try`).
pub type AttemptStarted<'a> = Box<dyn FnOnce() -> BoxFuture<'a, Result<(), SessionFailure>> + Send + 'a>;

/// `narrator(retry_input, stream)`: the loop's Retry, emitting into the Retry's attempt.
pub trait LoopRetryNarration: Send {
    fn narrate<'a>(
        &'a mut self,
        input: sylvia_domain::authority::RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>>;
}

/// How `manual_retry` fails: the owner's own refusal (one a token's emit raised included), or
/// the narrator's error.
#[derive(Debug)]
pub enum RetryRefusal {
    Owner(AuthorityFailure),
    Narrator(SessionFailure),
}

/// `agent_session_work`'s answer: the session's context, with the held work. The work is
/// released when this drops.
pub struct HeldWork {
    pub context: SessionContext,
    pub work: Box<dyn Send>,
}

/// `start_narration_attempt`'s keyword arguments.
pub struct NarrationAttemptStart {
    pub campaign_id: String,
    pub attempt_id: String,
    pub turn_id: String,
    /// `cancel`: the run's `control.cancel`.
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    pub last_action_id: Option<String>,
    pub interruption_id: Option<String>,
}

/// `NarrationStream`: where a retry's narrator emits its tokens.
pub trait NarrationStream: Send {
    /// `emit(channel, token, response_blocks=...)`.
    fn emit<'a>(
        &'a mut self,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<Vec<JsonMap>>,
    ) -> BoxFuture<'a, CodedResult<()>>;
}

/// One tool of `AuthorityOwner.catalog(campaign_id)`: the `CatalogTool` fields the listing reads.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub package_id: String,
    pub package_version: String,
    pub package_sha256: String,
    pub name: String,
    pub capability: String,
    pub input_schema: JsonMap,
    pub description: String,
    pub model_behavior: ModelToolBehavior,
}

/// The parts of an `AuthorityError` that [`safe_error`] reads.
#[derive(Debug, Clone, Copy)]
pub struct AuthorityRefusal<'a> {
    /// `type(error).__name__`.
    pub error_type: &'a str,
    /// `error.code`.
    pub code: &'a str,
    /// `str(error)`: for a `RulesetPreconditionRejected`, its `safe_reason`.
    pub message: &'a str,
    /// The fields of a `MechanicsRejected` (or `RulesetPreconditionRejected`).
    pub mechanics: Option<&'a MechanicsDetails>,
}

impl<'a> AuthorityRefusal<'a> {
    /// An `AuthorityError` the domain raised; `None` for any other exception.
    pub fn of_domain(error: &'a DomainError) -> Option<Self> {
        match error {
            DomainError::Rejected { error_type, code, message, mechanics, .. } => {
                Some(Self { error_type, code, message, mechanics: mechanics.as_deref() })
            }
            _ => None,
        }
    }

    /// An `AuthorityError` reported as a coded error (its class kept in `error_type`).
    pub fn of_coded(error: &'a CodedError) -> Self {
        Self {
            error_type: error.error_type.unwrap_or("CommandRejected"),
            code: &error.code,
            message: &error.message,
            mechanics: None,
        }
    }

    /// `isinstance(error, MechanicsRejected)`.
    pub(crate) fn is_mechanics(&self) -> bool {
        matches!(self.error_type, "MechanicsRejected" | "RulesetPreconditionRejected")
    }
}

/// An exception an owner operation raised, in its Python class. A domain error keeps a
/// `MechanicsRejected`'s fields, which a coded error cannot carry.
#[derive(Debug, Clone)]
pub enum AuthorityFailure {
    Domain(DomainError),
    Coded(CodedError),
}

impl AuthorityFailure {
    /// The parts `_safe_error` reads, when the exception is an `AuthorityError`.
    pub fn refusal(&self) -> Option<AuthorityRefusal<'_>> {
        match self {
            Self::Domain(error) => AuthorityRefusal::of_domain(error),
            Self::Coded(error) => is_authority_error(error).then(|| AuthorityRefusal::of_coded(error)),
        }
    }

    /// Whether Python's `except CommandRejected` catches it (a subclass included).
    pub fn is_command_rejected(&self) -> bool {
        self.refusal().is_some_and(|refusal| {
            matches!(
                refusal.error_type,
                "CommandRejected" | "MechanicsRejected" | "RulesetPreconditionRejected"
            )
        })
    }

    /// The error as a caller that does not catch it sees it.
    pub fn into_coded(self) -> CodedError {
        match self {
            Self::Domain(error) => domain_error(error),
            Self::Coded(error) => error,
        }
    }
}

impl From<CodedError> for AuthorityFailure {
    fn from(error: CodedError) -> Self {
        Self::Coded(error)
    }
}

impl From<DomainError> for AuthorityFailure {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

/// Whether a coded error is a Python `AuthorityError` (a `RuntimeError` the turn catches).
pub fn is_authority_error(error: &CodedError) -> bool {
    matches!(
        error.error_type,
        None | Some(
            "AuthorityError"
                | "CommandRejected"
                | "MechanicsRejected"
                | "RulesetPreconditionRejected"
                | "StaleRevision"
                | "WrongOwner"
                | "WrongWriter"
                | "IdempotencyConflict"
                | "OwnerConflict"
                | "SchemaIdentityError"
                | "PortableRecoveryFailure"
        )
    )
}

/// A domain exception as the caller sees it: a refusal in its class, anything else unexpected.
fn domain_error(error: DomainError) -> CodedError {
    error.rejection().unwrap_or_else(|| {
        CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
    })
}
