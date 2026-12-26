//! Durable player intentions around declared controls, whose native transactions stay
//! authoritative: the readers a GM response's context needs ([`response_results`],
//! [`response_reservations`]), and reading, composing and executing a queue
//! ([`action_sequence`], [`compose_action_sequence`], [`execute_action_sequence`],
//! [`last_attempt_commit`]), generic over the owner operations [`SequenceOwner`].
//!
//! A saved queue is the content of an `action_sequence` evidence message. A missing field is an
//! internal failure. An unhashable value where an identity belongs (a list or object as a sequence
//! or basis identity) is compared by value, which only a hand-corrupted queue can reach.

use crate::player_actions::{player_action_origins, player_action_request_matches, validate_player_control};
use std::collections::BTreeSet;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::authority::{validate_authority_identity, validate_authority_identity_value};
use sylvia_domain::json_read::is_set;
use sylvia_domain::json_read::same_value;
use sylvia_domain::mechanics_choices::question_set_aside;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::player_actions::{control_kind, player_control_origin, ControlKind, PLAYER_ACTION_ORIGIN};
use sylvia_domain::session::ContentKind;
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind, SessionRecord};
use sylvia_domain::value_ops::py_type_name;
use sylvia_store::{AuthorityStore, StoreError, StoreResult};

const QUEUE_COMPLETED: &str = "completed";
const STEP_COMMITTED: &str = "committed";

fn key_error(key: &str) -> StoreError {
    StoreError::Other(format!("KeyError: '{key}'"))
}

fn item<'a>(map: &'a JsonMap, key: &str) -> StoreResult<&'a Json> {
    map.get(key).ok_or_else(|| key_error(key))
}

/// Whether a JSON value is truthy: not null, false, zero or empty.
fn truthy(value: Option<&Json>) -> bool {
    match value {
        None | Some(Json::Null) => false,
        Some(Json::Bool(flag)) => *flag,
        Some(Json::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Json::String(text)) => !text.is_empty(),
        Some(Json::Array(items)) => !items.is_empty(),
        Some(Json::Object(map)) => !map.is_empty(),
    }
}

/// The latest saved version of every queue bound to a narration basis, by `sequence_id`, in
/// first-saved order.
pub(crate) fn bound_queues(
    context: &SessionContext,
    basis_message_id: Option<&str>,
    attempt_id: Option<&str>,
) -> StoreResult<Vec<JsonMap>> {
    let mut latest: Vec<(Json, JsonMap)> = Vec::new();
    for message in &context.messages {
        let content = message.content();
        if message.kind() != SessionMessageKind::Evidence
            || message.content_kind() != Some(ContentKind::ActionSequence)
            || !truthy(content.get("narration_basis_message_id"))
        {
            continue;
        }
        if basis_message_id
            .is_some_and(|basis| content.get("narration_basis_message_id") != Some(&Json::from(basis)))
        {
            continue;
        }
        if attempt_id.is_some_and(|attempt| content.get("narration_attempt_id") != Some(&Json::from(attempt)))
        {
            continue;
        }
        let sequence_id = item(content, "sequence_id")?.clone();
        match latest.iter_mut().find(|(known, _)| same_value(known, &sequence_id)) {
            Some(entry) => entry.1 = content.clone(),
            None => latest.push((sequence_id, content.clone())),
        }
    }
    Ok(latest.into_iter().map(|(_, queue)| queue).collect())
}

/// The queue's steps whose saved player action committed with exactly the origin the step's
/// execution envelope asked for.
fn committed_ids(store: &AuthorityStore, queue: &JsonMap) -> StoreResult<Vec<String>> {
    let (campaign_id, operation_ids) = marker_request(queue)?;
    let ids: Vec<&str> = operation_ids.iter().map(String::as_str).collect();
    let markers = store.player_action_markers(&campaign_id, &ids, PLAYER_ACTION_ORIGIN)?;
    committed_from_markers(queue, &markers)
}

/// The campaign and operation identities to ask the store's markers for, in evaluation order.
fn marker_request(queue: &JsonMap) -> StoreResult<(String, Vec<String>)> {
    let steps = queue_steps(queue)?;
    let operation_ids: Vec<String> = steps
        .iter()
        .map(|step| Ok(sylvia_domain::json_read::python_text(item(step, "operation_id")?)))
        .collect::<StoreResult<_>>()?;
    let campaign_id = sylvia_domain::json_read::python_text(item(queue, "campaign_id")?);
    Ok((campaign_id, operation_ids))
}

fn queue_steps(queue: &JsonMap) -> StoreResult<Vec<&JsonMap>> {
    let Json::Array(steps) = item(queue, "steps")? else {
        return Err(StoreError::Other("TypeError: steps is not a list".into()));
    };
    steps
        .iter()
        .map(|step| {
            step.as_object().ok_or_else(|| StoreError::Other("TypeError: step is not an object".into()))
        })
        .collect()
}

/// The committed steps, from the markers the store answered for [`marker_request`].
fn committed_from_markers(queue: &JsonMap, markers: &[JsonMap]) -> StoreResult<Vec<String>> {
    let steps = queue_steps(queue)?;
    let (_, operation_ids) = marker_request(queue)?;
    let origins: Vec<(String, Json)> = markers
        .iter()
        .filter(|marker| marker.get("status") == Some(&Json::from(STEP_COMMITTED)))
        .map(|marker| (sylvia_domain::json_read::python_text(&marker["action_id"]), marker["origin"].clone()))
        .collect();
    let mut identities = Vec::new();
    for (step, operation_id) in steps.iter().zip(&operation_ids) {
        let Some(execution) = step.get("execution").filter(|value| truthy(Some(value))) else {
            continue;
        };
        // Of two committed markers for one action, the later one counts.
        let Some((_, stored)) = origins.iter().rev().find(|(action_id, _)| action_id == operation_id) else {
            continue;
        };
        // A truthy source that is not a mapping is a type error.
        let Json::Object(envelope) = execution else {
            return Err(StoreError::Other("TypeError: the step's execution is not a mapping".into()));
        };
        // The saved arguments, in order: the domain function validates the source and supplies the
        // control fields; the origin's first three items are then the raw saved values (their keys
        // already exist, so they keep their places).
        let source = item(envelope, "source")?;
        let expected_revision = item(envelope, "expected_revision")?.clone();
        let selection = envelope.get("selection").cloned().filter(|value| truthy(Some(value)));
        let session_id = item(queue, "session_id")?.clone();
        let mut request = player_control_origin(source, 0, &Json::Null, None).map_err(StoreError::from)?;
        request.insert("expected_revision".into(), expected_revision);
        request.insert("selection".into(), selection.unwrap_or_else(|| Json::Object(JsonMap::new())));
        request.insert("session_id".into(), session_id);
        if !player_action_request_matches(stored.as_object(), &request) {
            return Err(sylvia_domain::DomainError::command_rejected(
                "Saved sequence action identity is inconsistent",
            )
            .into());
        }
        identities.push(operation_id.clone());
    }
    Ok(identities)
}

/// Every queue bound to the basis that committed actions, with those identities and whether the
/// provider stopped. A session that does not exist (a Start preflight's unsaved one) has none.
pub fn response_results(
    store: &AuthorityStore,
    session_id: &str,
    basis_message_id: Option<&str>,
) -> StoreResult<Vec<JsonMap>> {
    let context = match store.session_context(session_id) {
        Ok(context) => context,
        Err(error) if error.rejection().is_some_and(|coded| coded.code == "session_unavailable") => {
            return Ok(Vec::new())
        }
        Err(error) => return Err(error),
    };
    if context.session.role() != WriterRole::Dm || context.session.campaign_id().is_none() {
        return Ok(Vec::new());
    }
    let mut results = Vec::new();
    for queue in bound_queues(&context, basis_message_id, None)? {
        let identities = committed_ids(store, &queue)?;
        if !identities.is_empty() {
            let stopped = item(&queue, "status")? != &Json::from(QUEUE_COMPLETED);
            let mut result = queue.clone();
            result.insert(
                "committed_action_ids".into(),
                Json::Array(identities.into_iter().map(Json::from).collect()),
            );
            result.insert("provider_execution_stopped".into(), stopped.into());
            results.push(result);
        }
    }
    Ok(results)
}

/// The actions bound queues committed, and the narration attempts that answer them (their own, and
/// retries or turn activity naming a bound basis).
pub fn response_reservations(
    store: &AuthorityStore,
    contexts: &[SessionContext],
) -> StoreResult<(BTreeSet<String>, BTreeSet<String>)> {
    let (mut reserved, mut attempts) = (BTreeSet::new(), BTreeSet::new());
    for context in contexts {
        let queues = bound_queues(context, None, None)?;
        let bases: Vec<Json> = queues
            .iter()
            .map(|queue| item(queue, "narration_basis_message_id").cloned())
            .collect::<StoreResult<_>>()?;
        for queue in &queues {
            reserved.extend(committed_ids(store, queue)?);
            // Membership is only ever tested with attempt identities, which are strings.
            if let Json::String(attempt) = item(queue, "narration_attempt_id")? {
                attempts.insert(attempt.clone());
            }
        }
        for message in &context.messages {
            let content = message.content();
            let retry_or_activity = matches!(
                message.content_kind(),
                Some(ContentKind::GmTurnActivity | ContentKind::PlayerActionResponseRetry)
            );
            if message.kind() == SessionMessageKind::Evidence
                && retry_or_activity
                && content.get("basis_message_id").is_some_and(|basis| bases.contains(basis))
            {
                if let Some(Json::String(attempt)) = content.get("attempt_id") {
                    attempts.insert(attempt.clone());
                }
            }
        }
    }
    Ok((reserved, attempts))
}

// ── The owner a sequence works through ─────────────────────────────────────────────────────

use crate::authority::actions::ActionError;
use crate::authority::content_reads::CatalogTool;
use std::future::Future;
use std::pin::Pin;
use sylvia_domain::authority::{ActionReceipt, AwaitingChoiceReceipt, CampaignSnapshot, CanonicalEventType};
use sylvia_domain::session::SessionStatus;
use sylvia_domain::DomainError;
use sylvia_store::actions::IdempotencyHit;

/// A result whose error is the owner's own ([`ActionError`]).
pub type SequenceResult<T> = Result<T, ActionError>;

/// A resolved panel or card control: the bound tool, its parameters, its label and its declared
/// actor parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedControl {
    pub tool: CatalogTool,
    pub parameters: JsonMap,
    pub label: String,
    pub actor_parameter: Option<String>,
}

/// A player action's arguments. `selection` is the raw JSON a step saved (`Json::Null` for none).
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerActionRequest {
    pub campaign_id: String,
    pub source: Json,
    pub operation_id: String,
    pub expected_revision: i64,
    pub selection: Json,
    pub session_id: Option<String>,
    pub confirmation: Option<String>,
    pub preview_only: bool,
}

/// What a player action answers: a receipt, a saved choice, or (with `preview_only`) the preview.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerActionAnswer {
    Receipt(ActionReceipt),
    AwaitingChoice(AwaitingChoiceReceipt),
    Preview(JsonMap),
}

/// What every [`SequenceOwner`] operation answers: a boxed `Send` future.
pub type SequenceFuture<'a, T> = Pin<Box<dyn Future<Output = SequenceResult<T>> + Send + 'a>>;

/// The owner operations a sequence works through; the authority implements it.
///
/// Every operation answers a boxed `Send` future ([`SequenceFuture`]), so the sequence functions
/// can themselves be boxed as `Send` by any caller (a `TurnOwner` method, an owner command).
/// Returning `impl Future + Send` per method made a generic caller prove `Send` through
/// higher-ranked opaque types, which the compiler cannot do (rust-lang/rust#100013).
///
/// The four guards hold across `body`. `body` is the held region's future, made but not yet run:
/// creating it does nothing, so it starts only once the guard is held. `with_lane` and
/// `with_narration_lock` are reentrant on one task: a read runs inside an execution's held lane,
/// and `bind_narration_action` takes the narration lock the execution already holds.
pub trait SequenceOwner: Sync {
    fn with_operation<'a, R: Send + 'a>(&'a self, body: SequenceFuture<'a, R>) -> SequenceFuture<'a, R>;

    fn with_lane<'a, R: Send + 'a>(
        &'a self,
        campaign_id: &'a str,
        body: SequenceFuture<'a, R>,
    ) -> SequenceFuture<'a, R>;

    fn with_direct_action_work<'a, R: Send + 'a>(
        &'a self,
        campaign_id: &'a str,
        body: SequenceFuture<'a, R>,
    ) -> SequenceFuture<'a, R>;

    fn with_narration_lock<'a, R: Send + 'a>(&'a self, body: SequenceFuture<'a, R>) -> SequenceFuture<'a, R>;

    fn active_dm_context<'a>(&'a self, session_id: &'a str) -> SequenceFuture<'a, SessionContext>;

    fn session_context<'a>(&'a self, session_id: &'a str) -> SequenceFuture<'a, SessionContext>;

    /// The session and its latest saved queue (with this `sequence_id`, when one is given). By
    /// default a backwards scan of [`Self::session_context`]'s messages; an owner with a read of
    /// just that message overrides it.
    fn latest_action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a str>,
    ) -> SequenceFuture<'a, (SessionRecord, Option<SessionMessage>)> {
        Box::pin(async move {
            let context = self.session_context(session_id).await?;
            let queue =
                context.messages.iter().rev().find(|message| is_saved_queue(message, sequence_id)).cloned();
            Ok((context.session, queue))
        })
    }

    fn append_session_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> SequenceFuture<'a, ()>;

    fn snapshot<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, CampaignSnapshot>;

    fn action_hit<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, Option<IdempotencyHit>>;

    fn has_pending_mechanics_action<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, bool>;

    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, Option<String>>;

    /// The campaign's running work count, `0` for none.
    fn campaign_work_count<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, usize>;

    fn campaign_session_contexts<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> SequenceFuture<'a, Vec<SessionContext>>;

    fn player_action_markers<'a>(
        &'a self,
        campaign_id: &'a str,
        action_ids: &'a [&'a str],
        kind: &'a str,
    ) -> SequenceFuture<'a, Vec<JsonMap>>;

    fn player_control_scope<'a>(
        &'a self,
        snapshot: &'a CampaignSnapshot,
    ) -> SequenceFuture<'a, Option<JsonMap>>;

    /// A control whose rule the game can't use now is refused, unless it waits `behind` other steps:
    /// one of them may bring it.
    fn resolve_panel_control<'a>(
        &'a self,
        snapshot: &'a CampaignSnapshot,
        source: &'a Json,
        selection: &'a Json,
        behind: bool,
    ) -> SequenceFuture<'a, ResolvedControl>;

    fn resolve_card_control<'a>(
        &'a self,
        snapshot: &'a CampaignSnapshot,
        source: &'a Json,
        selection: &'a Json,
    ) -> SequenceFuture<'a, ResolvedControl>;

    fn check_player_action<'a>(
        &'a self,
        tool: &'a CatalogTool,
        parameters: &'a JsonMap,
        snapshot: &'a CampaignSnapshot,
    ) -> SequenceFuture<'a, ()>;

    /// Whether this action runs as it is pressed now, without waiting for the Game Master, or `None`
    /// when its Ruleset doesn't say (`runs_at_once`).
    fn runs_at_once<'a>(
        &'a self,
        _tool: &'a CatalogTool,
        _parameters: &'a JsonMap,
        _snapshot: &'a CampaignSnapshot,
    ) -> SequenceFuture<'a, Option<bool>> {
        Box::pin(async { Ok(None) })
    }

    fn player_action_preview<'a>(
        &'a self,
        tool: &'a CatalogTool,
        parameters: &'a JsonMap,
        snapshot: &'a CampaignSnapshot,
        source: &'a Json,
        selection: &'a Json,
    ) -> SequenceFuture<'a, Option<JsonMap>>;

    fn campaign_panels<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, JsonMap>;

    fn player_action_in_owned_work<'a>(
        &'a self,
        request: &'a PlayerActionRequest,
    ) -> SequenceFuture<'a, PlayerActionAnswer>;

    fn append_player_action_references<'a>(
        &'a self,
        session_id: &'a str,
        receipt: &'a ActionReceipt,
    ) -> SequenceFuture<'a, ()>;

    fn catalog<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, Vec<CatalogTool>>;

    /// The ids of this campaign's open narration attempts whose `turn_id` equals `turn_id` (`None`
    /// matches none), in creation order. Called only inside [`SequenceOwner::with_narration_lock`].
    fn open_narration_attempts<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: Option<&'a str>,
    ) -> SequenceFuture<'a, Vec<String>>;

    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, ()>;
}

const READY: &str = "ready";
const RUNNING: &str = "running";
const PAUSED: &str = "paused";
const FAILED: &str = "failed";
const STALE: &str = "stale";
const PENDING: &str = "pending";
const EXECUTING: &str = "executing";
const AWAITING_CHOICE: &str = "awaiting_choice";
/// A queued step's mark, when its Ruleset gives one: whether it runs as it is pressed.
const RUNS_AT_ONCE: &str = "runs_at_once";

/// The error classes a sequence step treats as an authority refusal.
const AUTHORITY_CLASSES: [&str; 13] = [
    "AuthorityError",
    "CommandRejected",
    "IdempotencyConflict",
    "MechanicsRejected",
    "OwnerConflict",
    "PortableRecoveryFailure",
    "RulesetPreconditionRejected",
    "SchemaIdentityError",
    "StaleRevision",
    "WrongOwner",
    "WrongWriter",
    "_BackupFailure",
    "_ExportFailure",
];

/// Whether `error` is an authority refusal. A coded store refusal without a class is a
/// `CommandRejected` refusal.
fn is_authority_error(error: &ActionError) -> bool {
    match error {
        ActionError::Domain(error) => AUTHORITY_CLASSES.contains(&error.python_class()),
        ActionError::Store(error) => error
            .rejection()
            .is_some_and(|coded| AUTHORITY_CLASSES.contains(&coded.error_type.unwrap_or("CommandRejected"))),
    }
}

fn error_text(error: &ActionError) -> String {
    match error {
        ActionError::Domain(error) => error.message().to_owned(),
        ActionError::Store(error) => {
            error.rejection().map_or_else(|| error.to_string(), |coded| coded.message)
        }
    }
}

fn reject(message: &str) -> ActionError {
    DomainError::command_rejected(message).into()
}

fn stale(message: &str) -> ActionError {
    DomainError::Rejected {
        error_type: "StaleRevision",
        code: "stale_revision".into(),
        message: message.into(),
        diagnostics: Vec::new(),
        mechanics: None,
    }
    .into()
}

fn uncaught(class: &'static str, message: impl Into<String>) -> ActionError {
    DomainError::uncaught(class, message).into()
}

/// `map[key]`, an internal failure when it is missing.
fn field<'a>(map: &'a JsonMap, key: &str) -> SequenceResult<&'a Json> {
    map.get(key).ok_or_else(|| uncaught("KeyError", format!("'{key}'")))
}

/// A saved object field (another JSON type is possible only by editing the database, and fails).
fn object(value: &Json) -> SequenceResult<&JsonMap> {
    value.as_object().ok_or_else(|| {
        uncaught("TypeError", format!("'{}' object is not subscriptable", py_type_name(value)))
    })
}

fn text(value: &Json) -> SequenceResult<&str> {
    value.as_str().ok_or_else(|| uncaught("TypeError", format!("expected str, got {}", py_type_name(value))))
}

/// The saved steps of a queue.
fn steps_of(queue: &JsonMap) -> SequenceResult<&Vec<Json>> {
    match field(queue, "steps")? {
        Json::Array(steps) => Ok(steps),
        other => {
            Err(uncaught("TypeError", format!("'{}' object is not a list of steps", py_type_name(other))))
        }
    }
}

fn step_at(queue: &JsonMap, index: usize) -> SequenceResult<&JsonMap> {
    object(&steps_of(queue)?[index])
}

fn step_mut(queue: &mut JsonMap, index: usize) -> SequenceResult<&mut JsonMap> {
    match queue.get_mut("steps") {
        Some(Json::Array(steps)) => {
            steps[index].as_object_mut().ok_or_else(|| uncaught("TypeError", "a saved step is not an object"))
        }
        _ => Err(uncaught("KeyError", "'steps'")),
    }
}

fn is(value: &Json, status: &str) -> bool {
    value.as_str() == Some(status)
}

fn set(map: &mut JsonMap, key: &str, value: impl Into<Json>) {
    map.insert(key.into(), value.into());
}

/// `value + 1` for a saved version that is a `bool`, integer or float.
fn plus_one(value: &Json) -> SequenceResult<Json> {
    match value {
        Json::Bool(flag) => Ok(Json::from(i64::from(*flag) + 1)),
        Json::Number(number) => Ok(match number.as_i64() {
            Some(int) => Json::from(int + 1),
            None => Json::from(number.as_f64().expect("a JSON number") + 1.0),
        }),
        other => Err(uncaught(
            "TypeError",
            format!("unsupported operand type(s) for +: '{}' and 'int'", py_type_name(other)),
        )),
    }
}

// ── The queue's records ────────────────────────────────────────────────────────────────────

async fn context<O: SequenceOwner>(
    owner: &O,
    session_id: &str,
    campaign_id: Option<&Json>,
    require_active: bool,
) -> SequenceResult<SessionContext> {
    let context = if require_active {
        owner.active_dm_context(session_id).await?
    } else {
        owner.session_context(session_id).await?
    };
    check_session(&context.session, campaign_id)?;
    Ok(context)
}

/// Refused unless the session is a campaign GM session (of this campaign, when one is given).
fn check_session(session: &SessionRecord, campaign_id: Option<&Json>) -> SequenceResult<()> {
    if session.role() != WriterRole::Dm || session.campaign_id().is_none() {
        return Err(reject("Action sequence requires a campaign GM session"));
    }
    if let Some(campaign_id) = campaign_id {
        if Some(campaign_id) != session.campaign_id().map(Json::from).as_ref() {
            return Err(reject("Action sequence belongs to another campaign"));
        }
    }
    Ok(())
}

/// Whether the message saves a version of a queue (of this `sequence_id`, when one is given).
fn is_saved_queue(message: &SessionMessage, sequence_id: Option<&str>) -> bool {
    message.kind() == SessionMessageKind::Evidence
        && message.content_kind() == Some(ContentKind::ActionSequence)
        && sequence_id.is_none_or(|id| message.content().get("sequence_id") == Some(&Json::from(id)))
}

/// The latest saved version of the queue.
async fn load<O: SequenceOwner>(
    owner: &O,
    session_id: &str,
    sequence_id: Option<&str>,
) -> SequenceResult<Option<JsonMap>> {
    let (session, queue) = owner.latest_action_sequence(session_id, sequence_id).await?;
    check_session(&session, None)?;
    Ok(queue.map(|message| message.content().clone()))
}

/// The SHA-256 of the ordered intentions the player confirms.
fn consent(queue: &JsonMap) -> SequenceResult<String> {
    let mut steps = Vec::new();
    for step in steps_of(queue)? {
        let step = object(step)?;
        let mut kept = JsonMap::new();
        for key in ["step_id", "source", "selection", "operation_id"] {
            kept.insert(key.into(), step.get(key).cloned().unwrap_or(Json::Null));
        }
        steps.push(Json::Object(kept));
    }
    let mut payload = JsonMap::new();
    payload.insert("sequence_id".into(), field(queue, "sequence_id")?.clone());
    payload.insert("version".into(), field(queue, "version")?.clone());
    payload.insert("steps".into(), Json::Array(steps));
    Ok(sylvia_base::hash::sha256_hex(canonical_json_bytes(&Json::Object(payload))))
}

/// The saved queue with its confirmation and committed actions.
fn project(queue: &JsonMap) -> SequenceResult<JsonMap> {
    let confirmation = if is(field(queue, "status")?, RUNNING) {
        queue.get("submission_confirmation").cloned().unwrap_or(Json::Null)
    } else {
        Json::from(consent(queue)?)
    };
    let mut committed = Vec::new();
    for step in steps_of(queue)? {
        let step = object(step)?;
        if is(field(step, "status")?, STEP_COMMITTED) {
            committed.push(field(step, "operation_id")?.clone());
        }
    }
    let mut projected = queue.clone();
    projected.insert("confirmation".into(), confirmation);
    projected.insert("committed_action_ids".into(), Json::Array(committed));
    Ok(projected)
}

/// The next version, saved as the session's evidence.
async fn save<O: SequenceOwner>(owner: &O, queue: &mut JsonMap) -> SequenceResult<JsonMap> {
    let version = plus_one(field(queue, "version")?)?;
    queue.insert("version".into(), version.clone());
    let session_id = text(field(queue, "session_id")?)?.to_owned();
    let message_id = format!(
        "sequence-{}-{}",
        sylvia_domain::json_read::python_text(field(queue, "sequence_id")?),
        sylvia_domain::json_read::python_text(&version)
    );
    owner.append_session_message(&session_id, &message_id, SessionMessageKind::Evidence, queue).await?;
    project(queue)
}

fn receipt_record(answer: &PlayerActionAnswer) -> SequenceResult<Json> {
    match answer {
        PlayerActionAnswer::Receipt(receipt) => Ok(action_receipt_record(receipt)),
        PlayerActionAnswer::AwaitingChoice(receipt) => Ok(serde_json::json!({
            "action_id": receipt.action_id, "status": AWAITING_CHOICE,
            "basis_revision": receipt.basis_revision, "choice_id": receipt.choice.choice_id,
        })),
        PlayerActionAnswer::Preview(_) => {
            Err(uncaught("AttributeError", "'FrozenJsonDict' object has no attribute 'action_id'"))
        }
    }
}

/// Why a queued action that ran is not committed, as its step says it.
fn not_committed(receipt: &ActionReceipt) -> &'static str {
    if question_set_aside(receipt) {
        "You set its question aside, so this action did not happen"
    } else {
        "Native action did not commit"
    }
}

fn action_receipt_record(receipt: &ActionReceipt) -> Json {
    serde_json::json!({
        "action_id": receipt.action_id, "status": receipt.status.as_str(),
        "result": Json::Object(receipt.result.clone()), "resulting_revision": receipt.resulting_revision,
    })
}

fn watermark(snapshot: &CampaignSnapshot) -> i64 {
    snapshot.events.iter().map(|event| event.sequence).max().unwrap_or(0)
}

fn commit_watermark(snapshot: &CampaignSnapshot, action_id: &str) -> i64 {
    snapshot
        .events
        .iter()
        .filter(|event| {
            event.action_id.as_deref() == Some(action_id)
                && event.event_type == CanonicalEventType::ActionCommitted
        })
        .map(|event| event.sequence)
        .max()
        .unwrap_or(0)
}

/// The control scope's availability and sorted actors.
async fn scope<O: SequenceOwner>(owner: &O, snapshot: &CampaignSnapshot) -> SequenceResult<Json> {
    let Some(value) = owner.player_control_scope(snapshot).await? else { return Ok(Json::Null) };
    let mut actors = Vec::new();
    for actor in value.get("actors").and_then(Json::as_array).into_iter().flatten() {
        actors.push(text(field(object(actor)?, "id")?)?.to_owned());
    }
    actors.sort();
    Ok(
        serde_json::json!({"available": value.get("available").cloned().unwrap_or(Json::Null), "actors": actors}),
    )
}

/// `player_control_origin(envelope["source"], expected_revision=envelope["expected_revision"],
/// selection=envelope.get("selection"), session_id=...)`, with the saved values as they are.
fn envelope_origin(envelope: &JsonMap, session_id: &Json) -> SequenceResult<JsonMap> {
    let source = field(envelope, "source")?;
    let expected_revision = field(envelope, "expected_revision")?.clone();
    let selection = envelope.get("selection").unwrap_or(&Json::Null);
    let mut origin = player_control_origin(source, 0, selection, None)?;
    origin.insert("expected_revision".into(), expected_revision);
    origin.insert("session_id".into(), session_id.clone());
    Ok(origin)
}

/// A step whose saved envelope's native action committed.
async fn needs_recovery<O: SequenceOwner>(owner: &O, queue: &JsonMap) -> SequenceResult<bool> {
    for index in 0..steps_of(queue)?.len() {
        let step = step_at(queue, index)?;
        if is(field(step, "status")?, STEP_COMMITTED) || !is_set(step.get("execution").unwrap_or(&Json::Null))
        {
            continue;
        }
        let campaign_id = text(field(queue, "campaign_id")?)?;
        let operation_id = text(field(step, "operation_id")?)?;
        let hit = owner.action_hit(campaign_id, operation_id).await?;
        if hit.is_some_and(|hit| hit.receipt.status.as_str() == STEP_COMMITTED) {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The control, after the source is checked.
async fn resolve<O: SequenceOwner>(
    owner: &O,
    snapshot: &CampaignSnapshot,
    source: &Json,
    selection: &Json,
    behind: bool,
) -> SequenceResult<ResolvedControl> {
    player_control_origin(source, snapshot.state.revision, selection, None)?;
    if control_kind(source) == Some(ControlKind::Panel) {
        owner.resolve_panel_control(snapshot, source, selection, behind).await
    } else {
        owner.resolve_card_control(snapshot, source, selection).await
    }
}

/// The latest saved queue, after recovering native commitments its saved envelopes made.
pub async fn action_sequence<O: SequenceOwner>(
    owner: &O,
    session_id: &str,
    sequence_id: Option<&str>,
) -> SequenceResult<Option<JsonMap>> {
    owner.with_operation(Box::pin(read_held(owner, session_id, sequence_id))).await
}

async fn read_held<O: SequenceOwner>(
    owner: &O,
    session_id: &str,
    sequence_id: Option<&str>,
) -> SequenceResult<Option<JsonMap>> {
    let Some(mut queue) = load(owner, session_id, sequence_id).await? else { return Ok(None) };
    let active = !queue.is_empty() && {
        let status = field(&queue, "status")?;
        [RUNNING, PAUSED, FAILED, STALE].iter().any(|known| is(status, known))
    };
    if active {
        let campaign_id = text(field(&queue, "campaign_id")?)?.to_owned();
        let queue_ref = &mut queue;
        let recovered =
            owner.with_lane(&campaign_id, Box::pin(recover(owner, session_id, queue_ref))).await?;
        if let Some(projected) = recovered {
            return Ok(Some(projected));
        }
    }
    project(&queue).map(Some)
}

/// The recovery inside the campaign lane; `Some` when it changed the queue.
async fn recover<O: SequenceOwner>(
    owner: &O,
    session_id: &str,
    queue: &mut JsonMap,
) -> SequenceResult<Option<JsonMap>> {
    let campaign_id = text(field(queue, "campaign_id")?)?.to_owned();
    let mut changed = false;
    let snapshot = owner.snapshot(&campaign_id).await?;
    let session_active =
        owner.session_context(session_id).await?.session.fields().status == SessionStatus::Active;
    for index in 0..steps_of(queue)?.len() {
        let step = step_at(queue, index)?;
        if is(field(step, "status")?, STEP_COMMITTED) || !is_set(step.get("execution").unwrap_or(&Json::Null))
        {
            continue;
        }
        let operation_id = text(field(step, "operation_id")?)?.to_owned();
        let Some(hit) = owner.action_hit(&campaign_id, &operation_id).await? else { continue };
        let step = step_at(queue, index)?;
        // An action whose question was set aside is over, so its receipt is recorded once.
        if question_set_aside(&hit.receipt)
            && step
                .get("receipt")
                .is_some_and(|saved| same_value(saved, &action_receipt_record(&hit.receipt)))
        {
            continue;
        }
        let origin = envelope_origin(object(field(step, "execution")?)?, field(queue, "session_id")?)?;
        let origins = player_action_origins(&snapshot);
        let saved =
            origins.iter().find(|(action_id, _)| *action_id == operation_id).map(|(_, origin)| origin);
        if !player_action_request_matches(saved, &origin) {
            return Err(reject("Saved sequence action identity is inconsistent"));
        }
        let receipt = hit.receipt;
        if session_active {
            let queue_session = text(field(queue, "session_id")?)?.to_owned();
            owner.append_player_action_references(&queue_session, &receipt).await?;
        }
        let step = step_mut(queue, index)?;
        set(step, "receipt", action_receipt_record(&receipt));
        if receipt.status.as_str() == STEP_COMMITTED {
            set(step, "status", STEP_COMMITTED);
            set(step, "error", Json::Null);
            set(queue, "error", Json::Null);
            set(queue, "expected_revision", receipt.resulting_revision);
            set(queue, "event_watermark", watermark(&snapshot));
            set(queue, "status", PAUSED);
            set(queue, "pause_reason", "Saved commitment recovered; inspect the remaining intentions");
            if snapshot.state.revision != receipt.resulting_revision
                || watermark(&snapshot) != commit_watermark(&snapshot, &receipt.action_id)
            {
                set(queue, "status", STALE);
                set(queue, "error", "Campaign changed after the saved commitment");
            }
        } else {
            let reason = not_committed(&receipt);
            set(step, "status", PENDING);
            set(step, "error", reason);
            set(queue, "status", FAILED);
            set(queue, "error", reason);
        }
        changed = true;
    }
    if !changed {
        return Ok(None);
    }
    if !session_active {
        // Stopped history stays immutable: project the real receipt without resuming the session.
        return project(queue).map(Some);
    }
    save(owner, queue).await.map(Some)
}

/// What to compose. `expected_revision`, `steps` and `expected_version` are compared and stored as
/// given.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposeRequest {
    pub campaign_id: String,
    pub session_id: String,
    pub sequence_id: String,
    pub expected_revision: Json,
    pub steps: Json,
    pub expected_version: Json,
}

/// A new ready version of the queue (from the player, or with `from_agent` from the GM), binding
/// each intention to its declared control without simulating resources, rolls or future legality.
pub async fn compose_action_sequence<O: SequenceOwner>(
    owner: &O,
    request: &ComposeRequest,
    from_agent: bool,
) -> SequenceResult<JsonMap> {
    validate_authority_identity(&request.sequence_id, "Action sequence identity", false)?;
    let campaign = Json::from(request.campaign_id.as_str());
    context(owner, &request.session_id, Some(&campaign), true).await?;
    let steps = match &request.steps {
        Json::Array(steps) if steps.len() <= 32 => steps,
        _ => return Err(reject("An action sequence supports at most 32 declared steps")),
    };
    owner
        .with_operation(
            owner.with_lane(&request.campaign_id, Box::pin(compose_held(owner, request, steps, from_agent))),
        )
        .await
}

async fn compose_held<O: SequenceOwner>(
    owner: &O,
    request: &ComposeRequest,
    steps: &[Json],
    from_agent: bool,
) -> SequenceResult<JsonMap> {
    let campaign_id = request.campaign_id.as_str();
    if !from_agent && owner.campaign_work_count(campaign_id).await? != 0 {
        return Err(DomainError::command_rejected_with(
            "Finish the active campaign operation first",
            "campaign_busy",
            Vec::new(),
        )
        .into());
    }
    let snapshot = owner.snapshot(campaign_id).await?;
    // A revision is an integer: `true` or `1.0` is not revision 1.
    if request.expected_revision.as_i64() != Some(snapshot.state.revision) {
        return Err(stale("Action sequence expected an obsolete campaign revision"));
    }
    let old = load(owner, &request.session_id, Some(&request.sequence_id)).await?;
    let old = old.filter(|old| !old.is_empty());
    if let Some(old) = &old {
        if needs_recovery(owner, old).await? {
            action_sequence(owner, &request.session_id, Some(&request.sequence_id)).await?;
            return Err(stale(
                "Saved commitments were recovered; inspect the current sequence before editing",
            ));
        }
    }
    let old_version = match &old {
        Some(old) => field(old, "version")?.clone(),
        None => Json::from(0),
    };
    // A version is an integer too.
    if old_version.as_i64().is_none() || request.expected_version.as_i64() != old_version.as_i64() {
        return Err(stale("Action sequence version changed"));
    }
    let pending_action = owner.has_pending_mechanics_action(campaign_id).await?;
    let mut old_steps: Vec<(Json, JsonMap)> = Vec::new();
    if let Some(old) = &old {
        let mut busy = false;
        for step in steps_of(old)? {
            let status = field(object(step)?, "status")?;
            if is(status, EXECUTING) || is(status, AWAITING_CHOICE) {
                busy = true;
                break;
            }
        }
        if busy {
            return Err(reject("Recover the saved sequence execution or resolve its choice before editing"));
        }
    }
    if pending_action {
        return Err(reject("Resolve the pending mechanics choice before composing"));
    }
    if let Some(old) = &old {
        for step in steps_of(old)? {
            let step = object(step)?;
            let step_id = field(step, "step_id")?.clone();
            match old_steps.iter_mut().find(|(known, _)| same_value(known, &step_id)) {
                Some(entry) => entry.1 = step.clone(),
                None => old_steps.push((step_id, step.clone())),
            }
        }
    }
    let mut committed: Vec<Json> = Vec::new();
    for (step_id, step) in &old_steps {
        if is(field(step, "status")?, STEP_COMMITTED) {
            committed.push(step_id.clone());
        }
    }
    let mut prefix = Vec::new();
    for raw in steps.iter().take(committed.len()) {
        match raw {
            Json::Object(raw) => prefix.push(raw.get("step_id").cloned().unwrap_or(Json::Null)),
            other => {
                return Err(uncaught(
                    "AttributeError",
                    format!("'{}' object has no attribute 'get'", py_type_name(other)),
                ))
            }
        }
    }
    let already_run = committed.len();
    if !same_value(&Json::Array(prefix), &Json::Array(committed)) {
        return Err(reject("Committed steps cannot be removed or reordered"));
    }
    let control_scope = owner.player_control_scope(&snapshot).await?;
    let mut actor_names: Vec<(Json, Json)> = Vec::new();
    if let Some(scope) = &control_scope {
        for actor in scope.get("actors").and_then(Json::as_array).into_iter().flatten() {
            let actor = object(actor)?;
            let id = field(actor, "id")?.clone();
            let name = actor.get("name").cloned().unwrap_or_else(|| id.clone());
            match actor_names.iter_mut().find(|(known, _)| same_value(known, &id)) {
                Some(entry) => entry.1 = name,
                None => actor_names.push((id, name)),
            }
        }
    }
    let mut result: Vec<Json> = Vec::new();
    let mut ids: Vec<Json> = Vec::new();
    for raw in steps {
        let allowed = ["step_id", "source", "selection"];
        let Json::Object(raw) = raw else { return Err(reject("Action sequence step is invalid")) };
        if raw.keys().any(|key| !allowed.contains(&key.as_str())) {
            return Err(reject("Action sequence step is invalid"));
        }
        let step_id = raw.get("step_id").cloned().unwrap_or(Json::Null);
        let source = raw.get("source").cloned().unwrap_or(Json::Null);
        let selection = raw.get("selection").cloned().unwrap_or(Json::Null);
        validate_authority_identity_value(&step_id, "Action sequence step identity", false)?;
        if ids.iter().any(|known| same_value(known, &step_id)) {
            return Err(reject("Action sequence step identities must be unique"));
        }
        ids.push(step_id.clone());
        let previous = old_steps.iter().find(|(known, _)| same_value(known, &step_id)).map(|(_, step)| step);
        let previous = match previous {
            Some(previous) if is(field(previous, "status")?, STEP_COMMITTED) => Some(previous),
            _ => None,
        };
        if let Some(previous) = previous {
            if !same_value(field(previous, "source")?, &source)
                || !same_value(field(previous, "selection")?, &selection)
            {
                return Err(reject("Committed steps cannot be edited"));
            }
            result.push(Json::Object(previous.clone()));
            continue;
        }
        let behind = result.len() > already_run;
        let control = resolve(owner, &snapshot, &source, &selection, behind).await?;
        if !control.tool.player_controls.available {
            return Err(reject("This declared player control is unavailable"));
        }
        let scope_now = owner.player_control_scope(&snapshot).await?;
        validate_player_control(scope_now.as_ref(), &control.parameters, control.actor_parameter.as_deref())?;
        // Composition binds identities without simulating resources, rolls or future legality.
        let warning = match owner.check_player_action(&control.tool, &control.parameters, &snapshot).await {
            Ok(()) => Json::Null,
            Err(error) if is_authority_error(&error) => Json::from(error_text(&error)),
            Err(error) => return Err(error),
        };
        let at_once = owner.runs_at_once(&control.tool, &control.parameters, &snapshot).await?;
        // A later intention can become legal after an earlier native commit.
        let presentation = match owner
            .player_action_preview(&control.tool, &control.parameters, &snapshot, &source, &selection)
            .await
        {
            Ok(presentation) => presentation,
            Err(error) if is_authority_error(&error) => None,
            Err(error) => return Err(error),
        };
        let actor_id = match control.actor_parameter.as_deref().filter(|parameter| !parameter.is_empty()) {
            Some(parameter) => control.parameters.get(parameter).cloned().unwrap_or(Json::Null),
            None => Json::Null,
        };
        let edit = plus_one(&request.expected_version)?;
        let operation = format!(
            "sequence-{}",
            sylvia_base::hash::sha256_hex(canonical_json_bytes(&serde_json::json!({
                "sequence": request.sequence_id, "step": step_id, "edit": edit, "session": request.session_id,
                "source": source, "selection": selection,
            })))
        );
        let actor_name = actor_names
            .iter()
            .find(|(known, _)| same_value(known, &actor_id))
            .map_or_else(|| actor_id.clone(), |(_, name)| name.clone());
        let preview =
            presentation.and_then(|presentation| presentation.get("preview").cloned()).unwrap_or(Json::Null);
        let mut queued = JsonMap::new();
        set(&mut queued, "step_id", step_id);
        set(&mut queued, "source", source);
        set(&mut queued, "selection", selection);
        set(&mut queued, "label", control.label.as_str());
        set(&mut queued, "status", PENDING);
        set(&mut queued, "operation_id", operation);
        set(&mut queued, "receipt", Json::Null);
        set(&mut queued, "error", Json::Null);
        set(&mut queued, "warning", warning);
        set(&mut queued, "package_sha256", control.tool.package_sha256.as_str());
        set(&mut queued, "tool", control.tool.name.as_str());
        set(&mut queued, "response_policy", control.tool.player_controls.response.as_str());
        set(&mut queued, "actor", actor_id);
        set(&mut queued, "actor_name", actor_name);
        set(&mut queued, "preview", preview);
        if let Some(at_once) = at_once {
            set(&mut queued, RUNS_AT_ONCE, at_once);
        }
        result.push(Json::Object(queued));
    }
    let mut queue = JsonMap::new();
    set(&mut queue, "kind", ContentKind::ActionSequence.as_str());
    set(&mut queue, "campaign_id", campaign_id);
    set(&mut queue, "session_id", request.session_id.as_str());
    set(&mut queue, "sequence_id", request.sequence_id.as_str());
    set(&mut queue, "version", request.expected_version.clone());
    set(&mut queue, "status", READY);
    set(&mut queue, "expected_revision", snapshot.state.revision);
    set(&mut queue, "event_watermark", watermark(&snapshot));
    set(&mut queue, "scope", scope(owner, &snapshot).await?);
    set(&mut queue, "turn_id", owner.current_open_turn(campaign_id).await?);
    set(&mut queue, "steps", Json::Array(result));
    set(&mut queue, "error", Json::Null);
    set(&mut queue, "pause_reason", Json::Null);
    save(owner, &mut queue).await
}

/// What to execute. `expected_version` is as given.
#[derive(Debug, Clone, PartialEq)]
pub struct ExecuteRequest {
    pub campaign_id: String,
    pub session_id: String,
    pub sequence_id: String,
    pub expected_version: Json,
    pub confirmation: Option<String>,
}

/// Run the confirmed intentions in order through the native player-action transaction, stopping
/// at the first refusal, saved choice, staleness or control, turn or Ruleset-decision boundary.
/// With `from_agent` the caller already owns the GM campaign-work lease.
pub async fn execute_action_sequence<O: SequenceOwner>(
    owner: &O,
    request: &ExecuteRequest,
    from_agent: bool,
) -> SequenceResult<JsonMap> {
    let campaign = Json::from(request.campaign_id.as_str());
    context(owner, &request.session_id, Some(&campaign), true).await?;
    if from_agent {
        if owner.campaign_work_count(&request.campaign_id).await? == 0 {
            return Err(reject("Agent sequence execution requires active campaign work"));
        }
        return execute_held(owner, request).await;
    }
    owner
        .with_operation(
            owner.with_direct_action_work(&request.campaign_id, Box::pin(execute_held(owner, request))),
        )
        .await
}

/// Run a queue's only step as it is pressed, without a Game Master's reply. The page names the step
/// and nothing more: whether it runs at once is worked out again here, and when it doesn't, or the
/// queue holds anything else, nothing runs and the queue is returned as it is saved.
pub async fn execute_step_at_once<O: SequenceOwner>(
    owner: &O,
    request: &ExecuteRequest,
    step_id: &str,
) -> SequenceResult<JsonMap> {
    let campaign = Json::from(request.campaign_id.as_str());
    context(owner, &request.session_id, Some(&campaign), true).await?;
    let held = Box::pin(async move {
        let queue = load(owner, &request.session_id, Some(&request.sequence_id)).await?;
        let Some(queue) = queue.filter(|queue| !queue.is_empty()) else {
            return Err(reject("Action sequence does not exist"));
        };
        if only_step_runs_at_once(owner, request, &queue, step_id).await? {
            return execute_in_lane(owner, request).await;
        }
        project(&queue)
    });
    owner
        .with_operation(owner.with_direct_action_work(
            &request.campaign_id,
            Box::pin(owner.with_lane(&request.campaign_id, held)),
        ))
        .await
}

/// Whether `step_id` is all the queue holds, still waiting, and its action runs at once as the
/// campaign is now.
async fn only_step_runs_at_once<O: SequenceOwner>(
    owner: &O,
    request: &ExecuteRequest,
    queue: &JsonMap,
    step_id: &str,
) -> SequenceResult<bool> {
    let [step] = steps_of(queue)?.as_slice() else { return Ok(false) };
    let step = object(step)?;
    let waiting = is(field(queue, "status")?, READY)
        && same_value(field(queue, "campaign_id")?, &Json::from(request.campaign_id.as_str()))
        && same_value(field(step, "step_id")?, &Json::from(step_id))
        && is(field(step, "status")?, PENDING)
        && step.get(RUNS_AT_ONCE) == Some(&Json::Bool(true));
    if !waiting {
        return Ok(false);
    }
    let snapshot = owner.snapshot(&request.campaign_id).await?;
    let (source, selection) = (field(step, "source")?, field(step, "selection")?);
    let control = match resolve(owner, &snapshot, source, selection, false).await {
        Ok(control) => control,
        Err(error) if is_authority_error(&error) => return Ok(false),
        Err(error) => return Err(error),
    };
    Ok(same_value(&Json::from(control.tool.name.as_str()), field(step, "tool")?)
        && same_value(&Json::from(control.tool.package_sha256.as_str()), field(step, "package_sha256")?)
        && owner.runs_at_once(&control.tool, &control.parameters, &snapshot).await? == Some(true))
}

async fn execute_held<O: SequenceOwner>(owner: &O, request: &ExecuteRequest) -> SequenceResult<JsonMap> {
    owner.with_lane(&request.campaign_id, Box::pin(execute_in_lane(owner, request))).await
}

/// The envelope a step saved, as a player action request.
fn envelope_request(envelope: &JsonMap, preview_only: bool) -> SequenceResult<PlayerActionRequest> {
    let optional_text = |key: &str| -> SequenceResult<Option<String>> {
        match envelope.get(key) {
            None | Some(Json::Null) => Ok(None),
            Some(value) => Ok(Some(text(value)?.to_owned())),
        }
    };
    let revision = field(envelope, "expected_revision")?;
    Ok(PlayerActionRequest {
        campaign_id: text(field(envelope, "campaign_id")?)?.to_owned(),
        source: field(envelope, "source")?.clone(),
        operation_id: text(field(envelope, "operation_id")?)?.to_owned(),
        expected_revision: revision
            .as_i64()
            .ok_or_else(|| uncaught("TypeError", format!("expected int, got {}", py_type_name(revision))))?,
        selection: envelope.get("selection").cloned().unwrap_or(Json::Null),
        session_id: optional_text("session_id")?,
        confirmation: optional_text("confirmation")?,
        preview_only,
    })
}

fn answer_action_id(answer: &PlayerActionAnswer) -> SequenceResult<&str> {
    match answer {
        PlayerActionAnswer::Receipt(receipt) => Ok(&receipt.action_id),
        PlayerActionAnswer::AwaitingChoice(receipt) => Ok(&receipt.action_id),
        PlayerActionAnswer::Preview(_) => {
            Err(uncaught("AttributeError", "'FrozenJsonDict' object has no attribute 'action_id'"))
        }
    }
}

/// A queued map selection moved to the current revision.
async fn rebind_map<O: SequenceOwner>(
    owner: &O,
    snapshot: &CampaignSnapshot,
    step: &JsonMap,
) -> SequenceResult<Json> {
    let mut selection = field(step, "selection")?.clone();
    if let Json::Object(map) = &mut selection {
        if map.contains_key("map_revision") && is(field(object(field(step, "source")?)?, "kind")?, "panel") {
            let panels = owner.campaign_panels(&snapshot.state.campaign_id).await?;
            let surface_id = field(object(field(step, "source")?)?, "surface_id")?;
            let mut surface = None;
            for item in field(&panels, "surfaces")?.as_array().into_iter().flatten() {
                if same_value(field(object(item)?, "id")?, surface_id) {
                    surface = Some(object(item)?);
                    break;
                }
            }
            let Some(surface) = surface else {
                return Err(reject("The queued map control is no longer available"));
            };
            let revision = field(object(field(surface, "data")?)?, "map_revision")?.clone();
            map.insert("map_revision".into(), revision);
        }
    }
    Ok(selection)
}

/// The one live narration attempt for this turn, and the input it narrates.
async fn bind_execution_basis<O: SequenceOwner>(owner: &O, queue: &mut JsonMap) -> SequenceResult<()> {
    owner.with_narration_lock(Box::pin(bind_execution_basis_held(owner, queue))).await
}

async fn bind_execution_basis_held<O: SequenceOwner>(owner: &O, queue: &mut JsonMap) -> SequenceResult<()> {
    let campaign_id = text(field(queue, "campaign_id")?)?.to_owned();
    let turn_id = field(queue, "turn_id")?.as_str().map(str::to_owned);
    let attempts = owner.open_narration_attempts(&campaign_id, turn_id.as_deref()).await?;
    if attempts.is_empty() {
        return Ok(());
    }
    if attempts.len() != 1 {
        return Err(reject("Action sequence has ambiguous narration ownership"));
    }
    let attempt = &attempts[0];
    let session_id = text(field(queue, "session_id")?)?.to_owned();
    let context = context(owner, &session_id, Some(field(queue, "campaign_id")?), true).await?;
    let basis = context.messages.iter().rev().find(|message| {
        let content = message.content();
        content.get("attempt_id") == Some(&Json::from(attempt.as_str()))
            && (message.kind() == SessionMessageKind::User
                || (message.kind() == SessionMessageKind::Evidence
                    && matches!(
                        message.content_kind(),
                        Some(ContentKind::CampaignStart | ContentKind::PlayerActionResponse)
                    )))
    });
    let Some(basis) = basis else { return Err(reject("Action sequence narration input is unavailable")) };
    match queue.get("narration_basis_message_id") {
        None | Some(Json::Null) => {}
        Some(known) if known == &Json::from(basis.message_id()) => {}
        Some(_) => return Err(reject("The sequence belongs to an earlier narration input")),
    }
    set(queue, "narration_basis_message_id", basis.message_id());
    set(queue, "narration_attempt_id", attempt.as_str());
    Ok(())
}

/// The model behaviors that stop a queue for a required Ruleset decision.
const REQUIRED_BEHAVIORS: [&str; 2] = ["required_engine_transition", "required_ruleset_decision"];

async fn execute_in_lane<O: SequenceOwner>(owner: &O, request: &ExecuteRequest) -> SequenceResult<JsonMap> {
    let campaign_id = request.campaign_id.as_str();
    let mut queue = load(owner, &request.session_id, Some(&request.sequence_id)).await?;
    if let Some(saved) = queue.as_ref().filter(|saved| !saved.is_empty()) {
        if needs_recovery(owner, saved).await? {
            action_sequence(owner, &request.session_id, Some(&request.sequence_id)).await?;
            queue = load(owner, &request.session_id, Some(&request.sequence_id)).await?;
        }
    }
    let Some(mut queue) = queue else { return Err(reject("Action sequence does not exist")) };
    if !same_value(field(&queue, "campaign_id")?, &Json::from(campaign_id)) {
        return Err(reject("Action sequence belongs to another campaign"));
    }
    let status = field(&queue, "status")?.clone();
    // Duplicate or uncertain submissions return the durable settled result, never re-execute it.
    if [QUEUE_COMPLETED, FAILED, STALE, PAUSED].iter().any(|settled| is(&status, settled)) {
        return project(&queue);
    }
    let running = is(&status, RUNNING);
    let resubmission = running
        && same_value(queue.get("submission_version").unwrap_or(&Json::Null), &request.expected_version);
    if !same_value(field(&queue, "version")?, &request.expected_version) && !resubmission {
        return Err(stale("Action sequence version changed"));
    }
    let expected = if running {
        queue.get("submission_confirmation").cloned().unwrap_or(Json::Null)
    } else {
        Json::from(consent(&queue)?)
    };
    let confirmation = request.confirmation.as_deref().map_or(Json::Null, Json::from);
    if confirmation != expected {
        return Err(DomainError::command_rejected_with(
            "Inspect and confirm the ordered actions first",
            "action_confirmation_required",
            Vec::new(),
        )
        .into());
    }
    if !running {
        set(&mut queue, "submission_version", request.expected_version.clone());
        set(&mut queue, "submission_confirmation", confirmation);
    }
    bind_execution_basis(owner, &mut queue).await?;
    set(&mut queue, "status", RUNNING);
    for index in 0..steps_of(&queue)?.len() {
        if is(field(step_at(&queue, index)?, "status")?, STEP_COMMITTED) {
            continue;
        }
        let snapshot = owner.snapshot(campaign_id).await?;
        let envelope = step_at(&queue, index)?.get("execution").filter(|value| !value.is_null()).cloned();
        let operation_id = text(field(step_at(&queue, index)?, "operation_id")?)?.to_owned();
        let hit = owner.action_hit(campaign_id, &operation_id).await?;
        let receipt = match (&hit, &envelope) {
            // Recover an uncertain native commit before comparing its advanced revision.
            (Some(_), Some(envelope)) => {
                let receipt =
                    owner.player_action_in_owned_work(&envelope_request(object(envelope)?, false)?).await?;
                let resulting = match &receipt {
                    PlayerActionAnswer::Receipt(receipt) => receipt.resulting_revision,
                    PlayerActionAnswer::AwaitingChoice(_) => {
                        return Err(uncaught(
                            "AttributeError",
                            "'AwaitingChoiceReceipt' object has no attribute 'resulting_revision'",
                        ))
                    }
                    PlayerActionAnswer::Preview(_) => {
                        return Err(uncaught(
                            "AttributeError",
                            "'FrozenJsonDict' object has no attribute 'resulting_revision'",
                        ))
                    }
                };
                if snapshot.state.revision != resulting
                    || watermark(&snapshot) != commit_watermark(&snapshot, answer_action_id(&receipt)?)
                {
                    let record = receipt_record(&receipt)?;
                    let step = step_mut(&mut queue, index)?;
                    set(step, "receipt", record);
                    set(step, "status", STEP_COMMITTED);
                    set(&mut queue, "status", STALE);
                    set(&mut queue, "error", "Campaign changed after the saved commitment");
                    return save(owner, &mut queue).await;
                }
                receipt
            }
            _ => {
                if !same_value(&Json::from(snapshot.state.revision), field(&queue, "expected_revision")?)
                    || !same_value(&Json::from(watermark(&snapshot)), field(&queue, "event_watermark")?)
                {
                    set(&mut queue, "status", STALE);
                    set(&mut queue, "error", "Campaign changed outside this sequence");
                    return save(owner, &mut queue).await;
                }
                let changed = !same_value(&scope(owner, &snapshot).await?, field(&queue, "scope")?)
                    || !same_value(
                        &owner.current_open_turn(campaign_id).await?.map_or(Json::Null, Json::from),
                        field(&queue, "turn_id")?,
                    );
                if changed {
                    set(&mut queue, "status", PAUSED);
                    set(&mut queue, "pause_reason", "Control or turn changed");
                    return save(owner, &mut queue).await;
                }
                match run_step(owner, request, &snapshot, &mut queue, index, envelope).await {
                    Ok(receipt) => receipt,
                    Err(error) if is_authority_error(&error) => {
                        let message = error_text(&error);
                        let step = step_mut(&mut queue, index)?;
                        set(step, "status", PENDING);
                        set(step, "error", message.as_str());
                        set(&mut queue, "status", FAILED);
                        set(&mut queue, "error", message);
                        return save(owner, &mut queue).await;
                    }
                    Err(error) => return Err(error),
                }
            }
        };
        let record = receipt_record(&receipt)?;
        set(step_mut(&mut queue, index)?, "receipt", record);
        if let PlayerActionAnswer::AwaitingChoice(_) = receipt {
            set(step_mut(&mut queue, index)?, "status", AWAITING_CHOICE);
            set(&mut queue, "status", PAUSED);
            set(&mut queue, "pause_reason", "Resolve the saved mechanics choice");
            return save(owner, &mut queue).await;
        }
        let PlayerActionAnswer::Receipt(receipt) = receipt else {
            return Err(uncaught("AttributeError", "'FrozenJsonDict' object has no attribute 'status'"));
        };
        if receipt.status.as_str() != STEP_COMMITTED {
            let reason = not_committed(&receipt);
            let step = step_mut(&mut queue, index)?;
            set(step, "status", PENDING);
            set(step, "error", reason);
            set(&mut queue, "status", FAILED);
            set(&mut queue, "error", reason);
            return save(owner, &mut queue).await;
        }
        set(step_mut(&mut queue, index)?, "status", STEP_COMMITTED);
        let turn_id = field(&queue, "turn_id")?.as_str().map(str::to_owned);
        let action_id = receipt.action_id.clone();
        owner
            .with_narration_lock(Box::pin(async {
                let attempts = owner.open_narration_attempts(campaign_id, turn_id.as_deref()).await?;
                if attempts.len() == 1 {
                    owner.bind_narration_action(campaign_id, &attempts[0], &action_id).await?;
                }
                Ok(())
            }))
            .await?;
        let after = owner.snapshot(campaign_id).await?;
        set(&mut queue, "expected_revision", after.state.revision);
        set(&mut queue, "event_watermark", watermark(&after));
        let boundary = !same_value(&scope(owner, &after).await?, field(&queue, "scope")?)
            || !same_value(
                &owner.current_open_turn(campaign_id).await?.map_or(Json::Null, Json::from),
                field(&queue, "turn_id")?,
            );
        if boundary {
            set(&mut queue, "status", PAUSED);
            set(&mut queue, "pause_reason", "Native action reached a control or turn boundary");
            return save(owner, &mut queue).await;
        }
        // The package's authoritative fresh catalog declares required engine transitions; required
        // reactions and lifecycle stop the queue through the native catalog.
        let required: Vec<CatalogTool> = owner
            .catalog(campaign_id)
            .await?
            .into_iter()
            .filter(|tool| REQUIRED_BEHAVIORS.contains(&tool.model_behavior.as_str()))
            .collect();
        if !required.is_empty() {
            set(&mut queue, "status", PAUSED);
            let names: Vec<&str> = required.iter().map(|tool| tool.name.as_str()).collect();
            set(&mut queue, "pause_reason", format!("Required Ruleset decision: {}", names.join(", ")));
            let mut titles: Vec<&str> = Vec::new();
            for tool in &required {
                if !tool.decision_title.is_empty() && !titles.contains(&tool.decision_title.as_str()) {
                    titles.push(&tool.decision_title);
                }
            }
            let summary = if titles.is_empty() {
                Json::Null
            } else {
                Json::from(format!("Resolve {} before continuing queued actions.", titles.join("; ")))
            };
            set(&mut queue, "pause_summary", summary);
            return save(owner, &mut queue).await;
        }
        save(owner, &mut queue).await?;
    }
    set(&mut queue, "status", QUEUE_COMPLETED);
    save(owner, &mut queue).await
}

/// The `try` of one step without a saved native commit: bind and persist its envelope, then run
/// it.
async fn run_step<O: SequenceOwner>(
    owner: &O,
    request: &ExecuteRequest,
    snapshot: &CampaignSnapshot,
    queue: &mut JsonMap,
    index: usize,
    envelope: Option<Json>,
) -> SequenceResult<PlayerActionAnswer> {
    let envelope = match envelope {
        Some(envelope) => envelope,
        None => {
            let step = step_at(queue, index)?.clone();
            let selection = rebind_map(owner, snapshot, &step).await?;
            let control = resolve(owner, snapshot, field(&step, "source")?, &selection, false).await?;
            if !same_value(&Json::from(control.tool.package_sha256.as_str()), field(&step, "package_sha256")?)
                || !same_value(&Json::from(control.tool.name.as_str()), field(&step, "tool")?)
            {
                return Err(reject("Queued package or declared mechanic changed"));
            }
            let mut envelope = JsonMap::new();
            set(&mut envelope, "campaign_id", request.campaign_id.as_str());
            set(&mut envelope, "source", field(&step, "source")?.clone());
            set(&mut envelope, "operation_id", field(&step, "operation_id")?.clone());
            set(&mut envelope, "expected_revision", snapshot.state.revision);
            set(&mut envelope, "selection", selection);
            set(&mut envelope, "session_id", request.session_id.as_str());
            let preview = owner.player_action_in_owned_work(&envelope_request(&envelope, true)?).await?;
            let confirmation = match &preview {
                PlayerActionAnswer::Preview(preview) => field(preview, "confirmation")?.clone(),
                _ => return Err(uncaught("TypeError", "the receipt is not subscriptable")),
            };
            set(&mut envelope, "confirmation", confirmation);
            let step = step_mut(queue, index)?;
            set(step, "execution", Json::Object(envelope.clone()));
            set(step, "status", EXECUTING);
            // Persist the exact envelope before any native transaction.
            save(owner, queue).await?;
            Json::Object(envelope)
        }
    };
    owner.player_action_in_owned_work(&envelope_request(object(&envelope)?, false)?).await
}

/// The latest action a queue bound to this narration attempt committed.
pub async fn last_attempt_commit<O: SequenceOwner>(
    owner: &O,
    campaign_id: &str,
    attempt_id: &str,
) -> SequenceResult<Option<String>> {
    let snapshot = owner.snapshot(campaign_id).await?;
    let mut identities: Vec<String> = Vec::new();
    for context in owner.campaign_session_contexts(campaign_id).await? {
        for queue in bound_queues(&context, None, Some(attempt_id)).map_err(ActionError::Store)? {
            let (queue_campaign, operation_ids) = marker_request(&queue).map_err(ActionError::Store)?;
            let ids: Vec<&str> = operation_ids.iter().map(String::as_str).collect();
            let markers = owner.player_action_markers(&queue_campaign, &ids, PLAYER_ACTION_ORIGIN).await?;
            identities.extend(committed_from_markers(&queue, &markers).map_err(ActionError::Store)?);
        }
    }
    Ok(latest_committed(&snapshot, &identities))
}

/// [`last_attempt_commit`] on the store itself, which is all it reads, for the owner's narration
/// lifecycle.
pub fn last_attempt_commit_in_store(
    store: &AuthorityStore,
    campaign_id: &str,
    attempt_id: &str,
) -> StoreResult<Option<String>> {
    let snapshot = store.snapshot(campaign_id)?;
    let mut identities: Vec<String> = Vec::new();
    for context in store.campaign_session_contexts(campaign_id, &[])? {
        for queue in bound_queues(&context, None, Some(attempt_id))? {
            identities.extend(committed_ids(store, &queue)?);
        }
    }
    Ok(latest_committed(&snapshot, &identities))
}

fn latest_committed(snapshot: &CampaignSnapshot, identities: &[String]) -> Option<String> {
    let found = snapshot.actions.iter().rev().find(|action| identities.contains(&action.action_id));
    found.map(|action| action.action_id.clone())
}
