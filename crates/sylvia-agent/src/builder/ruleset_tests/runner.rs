//! Execute one saved scenario in a disposable worker: under the scenario's scripted dice
//! (`install_roll_source`), a fresh owner store in the worker's folder,
//! the exact archive installed, each scripted participant built against its primary Ruleset's
//! declarations, the campaign (`create_campaign`) and its DM session (`create_agent_session`),
//! then each step: a campaign turn (`gm_turn`, `player_action_response`) through the production
//! `CampaignSessionLoop` and `ProviderSessionAdapter` with the scripted provider, or a
//! `player_action` through the owner's command, and its observations against the step's
//! expectations. The owner is closed and its store
//! thread joined before the result is returned.

use super::coverage::{checked_outcomes, is_int};
use super::plain;
use super::provider::{DecisionOwner, RulesetTestProvider, StoryReader, WORDS_IN_CALL};
use crate::builder::is_authority_error;
use crate::campaign_memory::KnowledgeReference;
use crate::owner_port::{OpeningReads, TurnOwner};
use crate::provider_session::context::ProviderSessionAdapter;
use crate::provider_turn::TurnFailure;
use crate::session_loop::campaign::RetryRequest;
use crate::session_loop::campaign::{CampaignSessionLoop, LoopHooks};
use crate::session_loop::{
    ProviderControl, SessionFailure, SessionInputKind, SessionProvider, SessionProviderInput,
    SessionRunRequest,
};
use serde_json::json;
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_app::action_sequences::{
    action_sequence, compose_action_sequence, execute_action_sequence, ComposeRequest, ExecuteRequest,
    PlayerActionAnswer, PlayerActionRequest,
};
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, campaign_rules_update_options, preview_campaign_rules_update,
    RulesUpdateAdoption,
};
use sylvia_app::authority::owner_close::close_owner;
use sylvia_app::authority::player_projection::player_projection;
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::{
    content_reads, direct_actions, lifecycle, player_reads, snapshots, turn_reads, turns,
};
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_app::character_building::Stage;
use sylvia_app::knowledge_search;
use sylvia_app::package_mechanic::VALUE_NOT_WORKED_OUT;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    owned_payload, LifecycleState, Participant, ParticipantFields, PlayerProjectionKind, StateValue,
    WriterRole,
};
use sylvia_domain::session::{SessionMessage, SessionMessageKind, SessionStatus};
use sylvia_domain::DomainError;
use sylvia_engine::dice::{install_roll_source, RollSource};
use sylvia_engine::error::{EngineError, EngineResult};
use sylvia_provider::config::env::Environment;
use sylvia_provider::reply::provider_error_reply;
use sylvia_provider::Provider;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

/// What a scenario raised: `ScenarioScriptError(message)`, or any other exception by its
/// class, with the code of an `AuthorityError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScenarioError {
    /// `ScenarioScriptError`: the run differs from the saved script; its message is shown.
    Script(String),
    /// Another exception: `type(error).__name__` and, for an `AuthorityError`, its `code`.
    Raised { class: String, code: Option<String> },
}

impl ScenarioError {
    /// An exception of `class` without a code.
    pub fn raised(class: &str) -> Self {
        Self::Raised { class: class.to_owned(), code: None }
    }
}

impl From<CodedError> for ScenarioError {
    /// A coded refusal: its error class (`CommandRejected` when none is named).
    fn from(error: CodedError) -> Self {
        let class = error.error_type.unwrap_or("CommandRejected");
        let code = is_authority_error(class).then_some(error.code);
        Self::Raised { class: class.to_owned(), code }
    }
}

impl From<DomainError> for ScenarioError {
    fn from(error: DomainError) -> Self {
        let class = error.python_class();
        let code = is_authority_error(class).then(|| error.code().unwrap_or("command_rejected").to_owned());
        Self::Raised { class: class.to_owned(), code }
    }
}

impl From<StoreError> for ScenarioError {
    /// A store failure. A database error is named `sqlite3.Error` and any other uncoded failure
    /// `Exception`, the class names saved results carry.
    fn from(error: StoreError) -> Self {
        match error {
            StoreError::Coded(error) => error.into(),
            StoreError::Backup(failure) => failure.to_coded().into(),
            StoreError::Sqlite(_) => Self::raised("DatabaseError"),
            StoreError::Other(_) => Self::raised("Exception"),
        }
    }
}

/// A code a failure message may show: `[a-z][a-z0-9_]{0,79}`.
fn is_safe_code(code: &str) -> bool {
    let bytes = code.as_bytes();
    matches!(bytes.first(), Some(b'a'..=b'z'))
        && bytes.len() <= 80
        && bytes.iter().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'))
}

/// Expose the error's type and authority code, never raw runtime
/// messages. A `ScenarioScriptError` is the script's own message.
pub fn failure_message(error: &ScenarioError) -> String {
    match error {
        ScenarioError::Script(message) => message.clone(),
        ScenarioError::Raised { class, code } => match code.as_deref().filter(|code| is_safe_code(code)) {
            Some(code) => format!("{class} ({code})"),
            None => class.clone(),
        },
    }
}

/// One scripted die face.
#[derive(Debug, Clone)]
struct Roll {
    sides: Json,
    value: Json,
}

#[derive(Debug, Default)]
struct DiceState {
    rolls: Vec<Roll>,
    position: usize,
    failure: Option<String>,
}

/// `ScenarioDice(rolls)`: supply individual die faces to the normal dice helpers inside the
/// isolated worker only. Clones share one script, so the run can read it back after the dice
/// streams took it (`Dice::use_roll_source`).
#[derive(Debug, Clone, Default)]
pub struct ScenarioDice {
    state: Arc<Mutex<DiceState>>,
}

impl ScenarioDice {
    /// `ScenarioDice(scenario["rolls"])`: each `{"sides", "value"}` the suite admitted.
    pub fn new(rolls: &[Json]) -> Self {
        let field = |roll: &Json, key: &str| roll.get(key).cloned().unwrap_or(Json::Null);
        let rolls = rolls
            .iter()
            .map(|roll| Roll { sides: field(roll, "sides"), value: field(roll, "value") })
            .collect();
        Self { state: Arc::new(Mutex::new(DiceState { rolls, position: 0, failure: None })) }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, DiceState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `rolls.failure`: the first mismatch, kept even if the game caught the exception.
    pub fn failure(&self) -> Option<String> {
        self.state().failure.clone()
    }

    /// `assert_finished()`: every scripted face was used, and none mismatched.
    pub fn assert_finished(&self) -> Result<(), ScenarioError> {
        let state = self.state();
        if let Some(failure) = &state.failure {
            return Err(ScenarioError::Script(failure.clone()));
        }
        if state.position != state.rolls.len() {
            return Err(ScenarioError::Script("The scenario finished with unused scripted rolls.".into()));
        }
        Ok(())
    }
}

/// A JSON integer, wide enough for the arithmetic a scripted roll does on it.
fn integer(value: &Json) -> Option<i128> {
    is_int(value).then(|| value.as_i64().map(i128::from).or_else(|| value.as_u64().map(i128::from))).flatten()
}

impl RollSource for ScenarioDice {
    /// `randint(a, b)`: translate saved one-based faces for both ordinary dice and zero-based
    /// table draws.
    fn randint(&mut self, a: i128, b: i128) -> EngineResult<i128> {
        let mut state = self.state();
        let fail = |state: &mut DiceState, message: &str| {
            state.failure = Some(message.to_owned());
            Err(EngineError::value(message))
        };
        let Some(roll) = state.rolls.get(state.position).cloned() else {
            return fail(&mut state, "The game requested more rolls than the scenario supplies.");
        };
        state.position += 1;
        // `roll["sides"] != b - a + 1`: a JSON integer compares by value.
        if integer(&roll.sides) != Some(b - a + 1) {
            return fail(&mut state, "The requested die size differs from the scripted roll.");
        }
        let value = integer(&roll.value).expect("the suite admits integer roll values");
        Ok(a + value - 1)
    }
}

/// A JSON value's type, for the exact top-level comparison.
fn python_type(value: &Json) -> u8 {
    match value {
        Json::Null => 0,
        Json::Bool(_) => 1,
        Json::Number(_) if is_int(value) => 2,
        Json::Number(_) => 3,
        Json::String(_) => 4,
        Json::Array(_) => 5,
        Json::Object(_) => 6,
    }
}

/// The part an assertion's path follows: a key of an object, or an in-range
/// integer index of a list.
fn child<'a>(actual: &'a Json, part: &Json) -> Option<&'a Json> {
    match (actual, part) {
        (Json::Object(map), Json::String(key)) => map.get(key),
        (Json::Array(items), _) if is_int(part) => {
            part.as_i64().and_then(|index| usize::try_from(index).ok()).and_then(|index| items.get(index))
        }
        _ => None,
    }
}

/// Compare exact saved expectations; missing paths never compare equal to null. The top-level
/// type must match exactly; within it numbers compare by value (`1 == 1.0` and `true == 1`
/// inside a list or object), as saved Ruleset tests expect.
///
/// An assertion naming no observation fails as `KeyError`.
pub fn assertions(expected: &[Json], observations: &JsonMap) -> Result<Vec<Json>, ScenarioError> {
    let mut failures = Vec::new();
    for assertion in expected {
        let field = |key: &str| assertion.get(key).cloned().unwrap_or(Json::Null);
        let subject = field("subject");
        let Some(mut actual) = subject.as_str().and_then(|subject| observations.get(subject)) else {
            return Err(ScenarioError::raised("KeyError"));
        };
        let path = field("path");
        let mut missing = false;
        for part in path.as_array().into_iter().flatten() {
            match child(actual, part) {
                Some(next) => actual = next,
                None => {
                    missing = true;
                    break;
                }
            }
        }
        let equals = field("equals");
        // A Ruleset test compares the Ruleset's values as the Ruleset language does (`1 == 1.0`,
        // nested too), like the engine's expressions; this is the language, not value parsing.
        if missing
            || python_type(actual) != python_type(&equals)
            || !sylvia_domain::value_ops::py_eq(actual, &equals)
        {
            let mut failure = JsonMap::new();
            failure.insert("subject".into(), subject);
            failure.insert("path".into(), path);
            failure.insert("expected".into(), equals);
            failure.insert("actual".into(), if missing { Json::Null } else { actual.clone() });
            failure.insert("missing".into(), Json::Bool(missing));
            failures.push(Json::Object(failure));
        }
    }
    Ok(failures)
}

/// The owner a scenario's turns read and act through, over the scenario's own store and under
/// `owner_id`: the worker passes `OwnerReads::for_owner` (`sylvia-agent` cannot name
/// `sylvia-owner`).
pub type OwnerFactory = dyn Fn(StoreHandle, &str) -> Arc<dyn TurnOwner> + Sync;

const OWNER_ID: &str = "scenario-owner";
const CAMPAIGN_ID: &str = "scenario-campaign";
const SESSION_ID: &str = "scenario-session";

/// `scenario[key]` or `step[key]`: `KeyError` when it is missing.
fn required<'a>(record: &'a JsonMap, key: &str) -> Result<&'a Json, ScenarioError> {
    record.get(key).ok_or_else(|| ScenarioError::raised("KeyError"))
}

/// The items of a list the suite admitted; anything else fails as `TypeError`.
fn items(value: &Json) -> Result<&[Json], ScenarioError> {
    value.as_array().map(Vec::as_slice).ok_or_else(|| ScenarioError::raised("TypeError"))
}

/// `step.get(key, False)` for the flags the suite admits as booleans.
fn flag(step: &JsonMap, key: &str) -> bool {
    step.get(key).and_then(Json::as_bool).unwrap_or(false)
}

impl From<SessionFailure> for ScenarioError {
    /// What the campaign turn raised: a coded refusal in its class, a provider error by its
    /// class, or `AgentLoopError`.
    fn from(failure: SessionFailure) -> Self {
        match failure {
            SessionFailure::Turn(TurnFailure::Coded(error)) => error.into(),
            SessionFailure::Turn(TurnFailure::Provider(error)) => Self::raised(error.kind.class_name()),
            SessionFailure::AgentLoop { .. } => Self::raised("AgentLoopError"),
        }
    }
}

impl From<ActionError> for ScenarioError {
    fn from(error: ActionError) -> Self {
        match error {
            ActionError::Domain(error) => error.into(),
            ActionError::Store(error) => error.into(),
        }
    }
}

/// The ranker the adapter's opening preflight uses (as `sylvia-owner`'s
/// `preflight::rank_references` does). A reference missing a field is an internal fault.
fn rank_references(query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    let candidates: Vec<knowledge_search::KnowledgeReference> = references
        .iter()
        .map(|reference| knowledge_search::KnowledgeReference {
            result: reference.result.clone(),
            identity: reference.identity.clone(),
            body: reference.body.clone(),
        })
        .collect();
    knowledge_search::rank_references(query, &candidates).map_err(|error| {
        let class = error.python_class();
        let code = if class == "ValueError" { "command_rejected" } else { "internal_error" };
        CodedError::new(code, error.message()).with_error_type(class)
    })
}

/// A finished scenario: `{"id", "status", "steps"}`, with `"failures"` when the scenario itself
/// raised.
fn scenario_result(
    scenario: &JsonMap,
    steps: Vec<Json>,
    outcome: Result<Playthrough, ScenarioError>,
) -> JsonMap {
    let (status, failures) = match outcome {
        Ok(played) if played.to_the_end && played.not_worked_out.is_empty() => ("passed", Vec::new()),
        Ok(played) => ("failed", played.not_worked_out),
        Err(error) => ("failed", vec![json!({"message": failure_message(&error)})]),
    };
    let mut result = JsonMap::new();
    result.insert("id".into(), scenario.get("id").cloned().unwrap_or(Json::Null));
    result.insert("status".into(), status.into());
    result.insert("steps".into(), Json::Array(steps));
    if !failures.is_empty() {
        result.insert("failures".into(), Json::Array(failures));
    }
    result
}

/// How a scenario that raised nothing itself went.
struct Playthrough {
    /// Every step passed.
    to_the_end: bool,
    /// The values its actions couldn't work out, one failure each.
    not_worked_out: Vec<Json>,
}

/// The values the scenario's actions couldn't work out, each rule's value once, as failures the
/// ruleset's author can act on.
async fn values_not_worked_out(store: &StoreHandle) -> Result<Vec<Json>, ScenarioError> {
    let mut failures: Vec<Json> = Vec::new();
    let saved = snapshots::snapshot(store, CAMPAIGN_ID).await?.consequences;
    let refused = store.narration().mechanics_diagnostics();
    let records = saved.into_iter().map(|record| Json::from(record.payload)).chain(refused);
    for payload in records.filter(|payload| payload["kind"] == VALUE_NOT_WORKED_OUT) {
        let text = |key: &str| payload.get(key).and_then(Json::as_str).unwrap_or_default();
        let (rule, value, reason) = (text("rule"), text("value"), text("reason"));
        if failures.iter().any(|known| known["rule"] == rule && known["value"] == value) {
            continue;
        }
        let message = format!(
            "{rule}: the value {value:?} couldn't be worked out ({reason}). Correct it, or, if it may be empty \
             here, write value_or(..., null), or unset_names: empty on a set step that keeps many names."
        );
        let failure = json!({"code": VALUE_NOT_WORKED_OUT, "rule": rule, "value": value, "message": message});
        failures.push(failure);
    }
    Ok(failures)
}

/// `run_scenario(archive, scenario, directory)`: the worker-only entry. Its fresh database in
/// `directory` and the process-local dice cannot touch live campaigns. Never fails: what the
/// scenario raised is its failed result, with `"failures": [{"message"}]`. A scenario whose steps all
/// pass still fails when an action had a value its rule couldn't work out, one failure for each.
///
/// Every store handle is dropped and the store thread joined before it returns, so the caller
/// can remove `directory`.
pub async fn run_scenario(
    archive: &[u8],
    scenario: &JsonMap,
    directory: &Path,
    owner: &OwnerFactory,
) -> JsonMap {
    run_scenario_with(archive, scenario, directory, owner, None).await
}

/// [`run_scenario`] with the bundled packages a `rules_update` step updates the campaign to
/// (Sylvia's own scenarios: a saved campaign taking a new Ruleset version mid-play).
pub async fn run_scenario_with(
    archive: &[u8],
    scenario: &JsonMap,
    directory: &Path,
    owner: &OwnerFactory,
    update: Option<&Arc<BundledPackages>>,
) -> JsonMap {
    let updates = update.map_or(&[][..], std::slice::from_ref);
    run_scenario_through_updates(archive, scenario, directory, owner, updates).await
}

/// [`run_scenario_with`] with one update for each `rules_update` step, in order.
pub async fn run_scenario_through_updates(
    archive: &[u8],
    scenario: &JsonMap,
    directory: &Path,
    owner: &OwnerFactory,
    updates: &[Arc<BundledPackages>],
) -> JsonMap {
    let rolls = ScenarioDice::new(scenario.get("rolls").and_then(Json::as_array).map_or(&[], Vec::as_slice));
    let mut steps = Vec::new();
    // `with dice.use_roll_source(rolls), AuthorityOwner.open(...)`: every roll in the worker,
    // the owner's mechanics on any thread included, reads the script until the owner is closed.
    // The worker runs one scenario at a time, so a source already held is the port's own fault.
    let Ok(dice) = install_roll_source(Box::new(rolls.clone())) else {
        return scenario_result(scenario, steps, Err(ScenarioError::raised("RollSourceAlreadyInstalled")));
    };
    let context = ScenarioContext { archive, scenario, owner, updates, rolls: &rolls };
    let mut played = Played { receipt: None, tool_results: Vec::new(), updates: 0, last_action: None };
    // `played` (Sylvia's own scenarios): how many of the steps an earlier build played. It saved the
    // campaign that is already in `directory`, and the scenario goes on from there.
    let earlier = scenario.get("played").and_then(Json::as_u64).and_then(|count| usize::try_from(count).ok());
    let mut from = earlier.unwrap_or(0);
    // A refused value's record is gone once its owner closes, so each span's are kept here.
    let mut not_worked_out: Vec<Json> = Vec::new();
    let outcome = loop {
        let until = reopening(scenario, from);
        let path = directory.join("campaign.sqlite3");
        let opened = tokio::task::spawn_blocking(move || {
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
        })
        .await;
        let outcome = match opened {
            Ok(Ok((store, thread))) => {
                let ended = play(&context, &store, (from, until), &mut played, &mut steps).await;
                // `with AuthorityOwner.open(...)`: the owner closes before the result is returned.
                // Its `close()` interrupts every live narration attempt, releasing what the turn's
                // work still holds; an exception from it replaces the scenario's own result.
                let closed = close_owner(&store).await;
                let outcome = ended.and_then(|status| closed.map(|()| status).map_err(ScenarioError::from));
                drop(store);
                let _ = tokio::task::spawn_blocking(move || thread.join()).await;
                outcome
            }
            Ok(Err(error)) => Err(error.into()),
            // The store panicked: the scenario fails.
            Err(_) => Err(ScenarioError::raised("Exception")),
        };
        let outcome = outcome.map(|ended| {
            for failure in ended.not_worked_out {
                if !not_worked_out.contains(&failure) {
                    not_worked_out.push(failure);
                }
            }
            ended.to_the_end
        });
        match (until, &outcome) {
            (Some(until), Ok(true)) => {
                steps.push(Json::Object(step_entry(until, Vec::new(), JsonMap::new())));
                from = until + 1;
            }
            _ => break outcome.map(|to_the_end| Playthrough { to_the_end, not_worked_out }),
        }
    };
    drop(dice);
    scenario_result(scenario, steps, outcome)
}

/// The next `reopen` step at or after `from` (Sylvia's own scenarios): the player closes Sylvia
/// there and opens the saved campaign again.
fn reopening(scenario: &JsonMap, from: usize) -> Option<usize> {
    let steps = scenario.get("steps")?.as_array()?;
    let kind = |step: &Json| step.get("kind").is_some_and(|kind| kind == "reopen");
    steps.iter().enumerate().skip(from).find_map(|(index, step)| kind(step).then_some(index))
}

/// What a scenario is played with, however often it closes and opens its campaign.
struct ScenarioContext<'a> {
    archive: &'a [u8],
    scenario: &'a JsonMap,
    owner: &'a OwnerFactory,
    updates: &'a [Arc<BundledPackages>],
    rolls: &'a ScenarioDice,
}

/// The scenario inside its owner: the campaign and its session, then each step from the first of
/// `span` up to its second, where the campaign is closed. A later span goes on from what is saved.
/// `Ok` is how the span went (a failed step ends it); `Err` is what the scenario itself raised.
async fn play(
    context: &ScenarioContext<'_>,
    store: &StoreHandle,
    (from, until): (usize, Option<usize>),
    played: &mut Played,
    steps: &mut Vec<Json>,
) -> Result<Playthrough, ScenarioError> {
    let ScenarioContext { archive, scenario, owner, updates, rolls } = *context;
    store.narration().set_disconnect_grace(1.0)?;
    if from == 0 {
        let mut create = prepare_campaign(store, archive, scenario).await?;
        create.campaign_id = Some(CAMPAIGN_ID.into());
        create_campaign(store, &create).await?;
        turns::create_agent_session(
            store,
            CAMPAIGN_ID,
            WriterRole::Dm,
            "ruleset-test",
            "ruleset-test/scripted",
            Some(SESSION_ID),
            None,
            None,
        )
        .await?;
    }
    let turn_owner = owner(store.clone(), OWNER_ID);
    let session_loop = CampaignSessionLoop::new(Arc::clone(&turn_owner), LoopHooks::default());
    let context = StepContext { store, turn_owner: &turn_owner, session_loop: &session_loop, updates };
    let all = items(required(scenario, "steps")?)?;
    for (index, step) in all.iter().enumerate().take(until.unwrap_or(all.len())).skip(from) {
        let mut provider: Option<Arc<RulesetTestProvider>> = None;
        let entry = match play_step(&context, index, step, &mut provider, played).await {
            Ok(entry) => entry,
            Err(error) => {
                // The exception that escaped the step: an owner refusal the scripted provider's
                // `decision_owner()` raised mid-stream is itself, not the stream's error.
                let error = provider
                    .as_ref()
                    .and_then(|provider| provider.escaped())
                    .map_or(error, ScenarioError::from);
                // `provider.failure if provider and provider.failure else rolls.failure`.
                let message = provider
                    .as_ref()
                    .and_then(|provider| provider.failure())
                    .or_else(|| rolls.failure())
                    .unwrap_or_else(|| failure_message(&error));
                let mut failure = JsonMap::new();
                failure.insert("message".into(), Json::String(message));
                let mut entry = JsonMap::new();
                entry.insert("step".into(), index.into());
                entry.insert("status".into(), "failed".into());
                entry.insert("failures".into(), Json::Array(vec![Json::Object(failure)]));
                entry
            }
        };
        let failed = entry.get("status").is_some_and(|status| status == "failed");
        steps.push(Json::Object(entry));
        if failed {
            return Ok(Playthrough {
                to_the_end: false,
                not_worked_out: values_not_worked_out(store).await?,
            });
        }
    }
    if until.is_none() {
        rolls.assert_finished()?;
    }
    Ok(Playthrough { to_the_end: true, not_worked_out: values_not_worked_out(store).await? })
}

/// What one step leaves for the next: the latest receipt and the turn's tool results.
struct Played {
    receipt: Option<JsonMap>,
    tool_results: Vec<JsonMap>,
    /// How many `rules_update` steps have been played.
    updates: usize,
    /// The saved action of the last receipt a turn followed.
    last_action: Option<String>,
}

/// What every step plays through: the scenario's owner, its turn owner and its one loop.
struct StepContext<'a> {
    store: &'a StoreHandle,
    turn_owner: &'a Arc<dyn TurnOwner>,
    session_loop: &'a CampaignSessionLoop,
    /// What each `rules_update` step updates the campaign to, in order.
    updates: &'a [Arc<BundledPackages>],
}

/// The step's entry: its index, status, assertion failures and coverage.
fn step_entry(index: usize, failures: Vec<Json>, coverage: JsonMap) -> JsonMap {
    let failed = !failures.is_empty();
    let mut entry = JsonMap::new();
    entry.insert("step".into(), index.into());
    entry.insert("status".into(), if failed { "failed" } else { "passed" }.into());
    entry.insert("failures".into(), Json::Array(failures));
    let coverage = if failed {
        let mut empty = JsonMap::new();
        empty.insert("actions".into(), Json::Array(Vec::new()));
        empty.insert("rejections".into(), Json::Array(Vec::new()));
        empty
    } else {
        coverage
    };
    entry.insert("coverage".into(), Json::Object(coverage));
    entry
}

/// The handoff phases a step's scripted requests expect: `held` where the GM decides without
/// the campaign file, `released` where the player decides with it.
fn handoff_phases(replies: &[Json]) -> Vec<Json> {
    let listed = |request: Option<&JsonMap>, key: &str| {
        request
            .and_then(|request| request.get(key))
            .and_then(Json::as_array)
            .is_some_and(|names| names.iter().any(|name| name == "update_campaign_file"))
    };
    let mut phases = Vec::new();
    for reply in replies {
        let request = reply.get("expect_request").and_then(Json::as_object);
        let owner = request.and_then(|request| request.get("decision_owner"));
        if owner.is_some_and(|owner| owner == "gm") && listed(request, "unavailable_tools") {
            phases.push(Json::from("held"));
        }
        if owner.is_some_and(|owner| owner == "player") && listed(request, "available_tools") {
            phases.push(Json::from("released"));
        }
    }
    phases
}

/// One campaign turn (`gm_turn`, or `player_action_response` to the saved player action)
/// through the production loop with the step's scripted replies.
async fn play_turn(
    context: &StepContext<'_>,
    index: usize,
    step: &JsonMap,
    responding: bool,
    provider: &mut Option<Arc<RulesetTestProvider>>,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    let store = context.store;
    // `receipt.get("action_id") if responding and receipt else None`, then `not player_action_id`.
    // `again` (Sylvia's own scenarios): the same saved action as a turn before this one, asked for late.
    // A queue's receipt names the actions it saved; the last of them is answered, for all of them.
    let receipt = played.receipt.as_ref();
    let last_of_queue = |receipt: &JsonMap| receipt.get("committed_action_ids")?.as_array()?.last().cloned();
    let saved = receipt
        .and_then(|receipt| receipt.get("action_id").cloned().or_else(|| last_of_queue(receipt)))
        .as_ref()
        .and_then(Json::as_str)
        .filter(|id| !id.is_empty())
        .map(str::to_owned);
    if saved.is_some() {
        played.last_action.clone_from(&saved);
    }
    let player_action_id = match (responding, flag(step, "again")) {
        (false, _) => None,
        (true, false) => saved,
        (true, true) => played.last_action.clone(),
    };
    if responding && player_action_id.is_none() {
        return Err(ScenarioError::Script("A response requires a saved player action.".into()));
    }
    played.receipt = None;
    played.tool_results = Vec::new();
    let automatic = flag(step, "automatic");
    let mut turn_id = turns::current_open_turn(store, CAMPAIGN_ID).await?;
    if let Some(action_id) = &player_action_id {
        let basis =
            player_reads::player_action_response_basis(store, SESSION_ID, action_id, automatic).await?;
        turn_id = required(&basis, "turn_id")?.as_str().map(str::to_owned);
    }
    let turn_id = match turn_id {
        Some(turn_id) => turn_id,
        None => {
            let turn_id = format!("scenario-turn-{index}");
            turns::open_turn(store, CAMPAIGN_ID, &turn_id).await?;
            turn_id
        }
    };
    let reads = Arc::clone(context.turn_owner);
    let decision_owner: DecisionOwner = Arc::new(move || {
        let reads = Arc::clone(&reads);
        Box::pin(async move {
            let boundary = reads.model_decision_boundary(CAMPAIGN_ID).await?;
            Ok(boundary.map_or_else(|| "none".to_owned(), |boundary| boundary.owner.as_str().to_owned()))
        })
    });
    let replies: Vec<JsonMap> = items(required(step, "replies")?)?
        .iter()
        .map(|reply| reply.as_object().cloned().ok_or_else(|| ScenarioError::raised("AttributeError")))
        .collect::<Result<_, _>>()?;
    // `stopped` (Sylvia's own scenarios, not the Ruleset test format): where the script ends, the
    // model is still working and the player presses Stop Session. What the turn committed stays;
    // nothing else happens in it. `"stopped": "0.4.1"` stops as 0.4.1 owners did, leaving the
    // DM's turn open.
    let stopped = step.get("stopped").filter(|value| value.as_bool() != Some(false)).cloned();
    let stop = stopped.is_some().then(|| Arc::new(tokio::sync::Notify::new()));
    let story_store = store.clone();
    let story: StoryReader = Arc::new(move || {
        let store = story_store.clone();
        Box::pin(async move {
            // The story as the page lays it out: the session's references, in the session's order
            // (a beat's words before the result cards they explain). Words as they read; a result
            // card as `card: <tool>`.
            let context = store.session_context(SESSION_ID).await.map_err(|error| format!("{error:?}"))?;
            let mut story: Vec<String> = context
                .messages
                .iter()
                .filter(|message| message.kind() == SessionMessageKind::CanonicalReference)
                .map(SessionMessage::content)
                .filter_map(|content| {
                    let payload = content.get("safe_payload")?;
                    match content.get("event_type").and_then(Json::as_str)? {
                        "talk" => payload.get("text").and_then(Json::as_str).map(str::to_owned),
                        "tool_result" => Some(format!(
                            "card: {}",
                            payload
                                .get("result")
                                .and_then(|result| result.get("tool"))
                                .and_then(Json::as_str)
                                .unwrap_or_default()
                        )),
                        _ => None,
                    }
                })
                .collect();
            // Then, as `note: <words>`, what the page says a finished reply left unsaved.
            let projected =
                player_projection(&store, CAMPAIGN_ID).await.map_err(|error| format!("{error:?}"))?;
            story.extend(
                projected
                    .into_iter()
                    .filter(|item| item.kind == PlayerProjectionKind::UnsavedRecords)
                    .map(|item| format!("note: {}", item.text.unwrap_or_default())),
            );
            Ok(story)
        })
    });
    let scripted =
        RulesetTestProvider::stopping(&replies, Some(index), decision_owner, stop.clone(), Some(story));
    *provider = Some(Arc::clone(&scripted));
    let environment = if replies.iter().any(|reply| reply.contains_key(WORDS_IN_CALL)) {
        crate::context_ledger::with_loader_calls(Environment::current())
    } else {
        crate::context_ledger::with_direct_calls(Environment::current())
    };
    let adapter = Arc::new(
        ProviderSessionAdapter::new(
            Arc::clone(context.turn_owner) as Arc<dyn OpeningReads>,
            Arc::clone(&scripted) as Arc<dyn Provider>,
            OWNER_ID,
            None,
            120.0,
            None,
            None,
            None,
            &environment,
        )?
        .with_turn_owner(Arc::clone(context.turn_owner), Arc::new(rank_references)),
    );
    if flag(step, "retry") {
        return play_retry(context, index, &scripted, &adapter, step, played).await;
    }
    // `opening` (Sylvia's own scenarios): the campaign's opening, which the player wrote nothing of.
    let opening = flag(step, "opening");
    let user_text = if responding || opening {
        String::new()
    } else {
        required(step, "message")?.as_str().unwrap_or_default().to_owned()
    };
    let mut request = SessionRunRequest::new(
        SESSION_ID,
        turn_id.as_str(),
        format!("scenario-attempt-{index}"),
        format!("scenario-message-{index}"),
        user_text,
    );
    request.input_kind = match (responding, opening) {
        (true, _) => SessionInputKind::PlayerActionResponse,
        (_, true) => SessionInputKind::CampaignStart,
        _ => SessionInputKind::User,
    };
    request.player_action_id = player_action_id;
    request.automatic_response = automatic;
    // `ooc` (Sylvia's own scenarios): what the player writes out of character beside the message.
    request.ooc_text = step.get("ooc").and_then(Json::as_str).map(str::to_owned);
    // `redirect` (Sylvia's own scenarios): the player's message continues the game from the latest
    // interrupted turn instead of retrying it; with `discard`, as "Discard and send" leaves a failed
    // turn (what it saved stays saved).
    if flag(step, "redirect") {
        let interruption = context.store.call(|store| store.interruptions(CAMPAIGN_ID)).await?.pop();
        let interruption = interruption
            .ok_or_else(|| ScenarioError::Script("There is no interruption to redirect.".into()))?;
        request.redirect_interruption_id = Some(interruption.interruption_id);
        request.discard_interruption = flag(step, "discard");
    }
    let observed = Arc::new(scripted.observe(adapter.for_turn(&turn_id))) as Arc<dyn SessionProvider>;
    if let Some(stop) = stop {
        let as_041 = stopped.as_ref().and_then(Json::as_str) == Some("0.4.1");
        let finished = tokio::sync::Notify::new();
        let run = async {
            let result = context.session_loop.run(request, observed).await;
            finished.notify_one();
            result
        };
        let stopper = async {
            tokio::select! {
                () = stop.notified() => stop_session(context, as_041).await.map(|()| true),
                () = finished.notified() => Ok(false),
            }
        };
        let (result, stopped) = tokio::join!(run, stopper);
        if !stopped? {
            result?;
            return Err(ScenarioError::Script("The turn ended before the saved script did.".into()));
        }
        played.tool_results = plain::with_engine_results(scripted.tool_results(), &[]);
        played.receipt = Some(retry_offer(context.store, None).await?);
        return Ok(());
    }
    let outcome = context.session_loop.run(request, observed).await;
    // `fails` (Sylvia's own scenarios): the script's `fail` or `refuse` reply ends the turn
    // interrupted. The receipt is `{retry_offered}`, with what the window says (`said`) when the model
    // service ended it.
    if flag(step, "fails") {
        let Err(failed) = outcome else {
            return Err(ScenarioError::Script("The turn finished; the script expected it to fail.".into()));
        };
        scripted.assert_finished()?;
        played.tool_results = plain::with_engine_results(scripted.tool_results(), &[]);
        played.receipt = Some(retry_offer(context.store, Some(&failed)).await?);
        return Ok(());
    }
    let result = outcome?;
    scripted.assert_finished()?;
    played.tool_results = plain::with_engine_results(scripted.tool_results(), &result.receipts);
    if result.interruption.is_some() {
        return Err(ScenarioError::Script("The campaign turn did not finish.".into()));
    }
    if let Some(last) = result.receipts.last() {
        played.receipt = Some(plain::receipt(last));
    }
    Ok(())
}

/// The owner's Stop Session (`handle_stop_agent_session`): the loop stops the session's provider
/// work, then the DM's open TURN ends through `turns::stop_turn` (or, `as_041`, is only
/// completed, as 0.4.1 owners did).
async fn stop_session(context: &StepContext<'_>, as_041: bool) -> Result<(), ScenarioError> {
    context.session_loop.stop_agent_session(SESSION_ID).await?;
    if let Some(open_turn) = turns::current_open_turn(context.store, CAMPAIGN_ID).await? {
        if as_041 {
            turns::complete_turn(context.store, CAMPAIGN_ID, &open_turn).await?;
        } else {
            turns::stop_turn(context.store, CAMPAIGN_ID, &open_turn).await?;
        }
    }
    Ok(())
}

/// `{retry_offered}`: whether the player's view offers "Narration interrupted—Retry".
async fn retry_offer(store: &StoreHandle, failed: Option<&SessionFailure>) -> Result<JsonMap, ScenarioError> {
    let projected = player_projection(store, CAMPAIGN_ID).await?;
    let offered = projected.iter().any(|item| item.kind == PlayerProjectionKind::Retry);
    let mut receipt = JsonMap::new();
    receipt.insert("retry_offered".into(), offered.into());
    if let Some(SessionFailure::Turn(TurnFailure::Provider(error))) = failed {
        receipt.insert("said".into(), provider_error_reply(error, None).message.into());
    }
    Ok(receipt)
}

/// A `stop_session` step (Sylvia's own scenarios): the player presses Stop Session between replies,
/// which a turn's `stopped` does while the model is working. The receipt is `{retry_offered}`.
async fn play_stop_session(context: &StepContext<'_>, played: &mut Played) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    stop_session(context, false).await?;
    played.receipt = Some(retry_offer(context.store, None).await?);
    Ok(())
}

/// A `campaign` step (Sylvia's own scenarios): what the player does to the whole campaign, named by
/// `do`: `rename`, `archive`, `trash`, or `restore` from either. The receipt is `{lifecycle}`.
async fn play_campaign(
    store: &StoreHandle,
    index: usize,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let state = snapshots::snapshot(store, CAMPAIGN_ID).await?.state;
    let (id, revision) = (format!("scenario-campaign-{index}"), state.revision);
    let done = match (required(step, "do")?.as_str(), state.lifecycle) {
        (Some("rename"), _) => {
            lifecycle::rename_campaign(store, &id, CAMPAIGN_ID, "Renamed", revision).await?
        }
        (Some("archive"), _) => {
            lifecycle::archive_campaign(store, &id, CAMPAIGN_ID, revision, Some(SESSION_ID)).await?
        }
        (Some("trash"), _) => {
            lifecycle::trash_campaign(store, &id, CAMPAIGN_ID, revision, Some(SESSION_ID)).await?
        }
        (Some("restore"), LifecycleState::Tombstoned) => {
            lifecycle::restore_trashed_campaign(store, &id, CAMPAIGN_ID, revision).await?
        }
        (Some("restore"), _) => {
            lifecycle::restore_archived_campaign(store, &id, CAMPAIGN_ID, revision, Some(SESSION_ID)).await?
        }
        _ => return Err(ScenarioError::raised("ValueError")),
    };
    let mut receipt = JsonMap::new();
    receipt.insert("lifecycle".into(), done.lifecycle.as_str().into());
    played.receipt = Some(receipt);
    Ok(())
}

/// A `resume` step (Sylvia's own scenarios): the owner's Resume Session
/// (`handle_resume_agent_session`). The receipt is `{retry_offered}`.
async fn play_resume(context: &StepContext<'_>, played: &mut Played) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    // A step that didn't stop the session leaves it to be closed here, then opened again.
    if context.store.session_context(SESSION_ID).await?.session.fields().status == SessionStatus::Active {
        stop_session(context, false).await?;
    }
    context.store.call(|store| store.resume_agent_session(SESSION_ID)).await?;
    played.receipt = Some(retry_offer(context.store, None).await?);
    Ok(())
}

/// A `retry` turn (Sylvia's own scenarios): the player's Retry of the session's latest
/// interruption, as the owner's `manual_retry_session` runs it, with the step's replies as the
/// provider. A refused Retry is the receipt `{refused}`, not a failed step; one the step `fails` has a
/// failed turn's. With `model` (`<provider>/<model>`) the player first gives the chat that model, with the
/// button beside Send.
async fn play_retry(
    context: &StepContext<'_>,
    index: usize,
    scripted: &Arc<RulesetTestProvider>,
    adapter: &Arc<ProviderSessionAdapter>,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    let interruption = context
        .store
        .call(|store| store.interruptions(CAMPAIGN_ID))
        .await?
        .pop()
        .ok_or_else(|| ScenarioError::Script("There is no interruption to Retry.".into()))?;
    if let Some(model) = step.get("model").and_then(Json::as_str) {
        let provider = model.split_once('/').map_or(model, |(provider, _)| provider);
        let (provider, model) = (provider.to_owned(), model.to_owned());
        context
            .store
            .call(move |store| store.update_agent_session_model(SESSION_ID, &provider, &model))
            .await?;
    }
    let history = context.store.session_context(SESSION_ID).await?;
    let session = history.session.clone();
    let model_id = session.fields().model_id.clone();
    let control = Arc::new(ProviderControl::new());
    let input = SessionProviderInput::new(session, history, Vec::new(), Arc::clone(&control));
    let (factory_adapter, observer) = (Arc::clone(adapter), Arc::clone(scripted));
    let cancel_control = Arc::clone(&control);
    let request = RetryRequest {
        retry_id: format!("scenario-retry-{index}"),
        interruption_id: Some(interruption.interruption_id),
        narrator: adapter.for_retry(&model_id, input, Arc::clone(&control)),
        provider_factory: Some(Arc::new(move |turn_id: &str| {
            Arc::new(observer.observe(factory_adapter.for_turn(turn_id))) as Arc<dyn SessionProvider>
        })),
        cancel: Arc::new(move || {
            let _ = cancel_control.cancel();
        }),
        control: Some(control),
    };
    let mut receipt = JsonMap::new();
    match context.session_loop.retry(SESSION_ID, request).await {
        Ok(_) => {
            scripted.assert_finished()?;
            receipt.insert("retried".into(), true.into());
        }
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => {
            receipt.insert("refused".into(), error.message.into());
        }
        Err(failed) if flag(step, "fails") => {
            scripted.assert_finished()?;
            receipt = retry_offer(context.store, Some(&failed)).await?;
        }
        Err(failure) => return Err(failure.into()),
    }
    played.tool_results = plain::with_engine_results(scripted.tool_results(), &[]);
    played.receipt = Some(receipt);
    Ok(())
}

/// One `player_action` step through the owner command, at the campaign's current revision.
async fn play_action(
    store: &StoreHandle,
    index: usize,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let source = Json::Object(owned_payload(required(step, "source")?)?);
    let expected_revision = snapshots::campaign_head(store, CAMPAIGN_ID).await?.state.revision;
    let selection = match step.get("selection") {
        Some(selection) => Json::Object(owned_payload(selection)?),
        None => Json::Null,
    };
    let mut request = PlayerActionRequest {
        campaign_id: CAMPAIGN_ID.into(),
        source,
        operation_id: format!("scenario-action-{index}"),
        expected_revision,
        selection,
        session_id: Some(SESSION_ID.into()),
        confirmation: step.get("confirmation").and_then(Json::as_str).map(str::to_owned),
        preview_only: flag(step, "preview_only"),
    };
    // `confirm` (Sylvia's own scenarios only, not the Ruleset test format): preview the action,
    // then confirm it with the preview's confirmation, as the player does.
    if flag(step, "confirm") {
        let preview = PlayerActionRequest { preview_only: true, confirmation: None, ..request.clone() };
        if let PlayerActionAnswer::Preview(answer) =
            direct_actions::player_action(store, OWNER_ID, &preview).await?
        {
            request.confirmation = answer.get("confirmation").and_then(Json::as_str).map(str::to_owned);
        }
    }
    let answer = direct_actions::player_action(store, OWNER_ID, &request).await;
    // `refused` (Sylvia's own scenarios): the action is refused, and the receipt says why.
    if flag(step, "refused") {
        let Err(error) = answer else {
            return Err(ScenarioError::Script("The action ran; the script expected a refusal.".into()));
        };
        played.receipt = Some(JsonMap::from_iter([("refused".into(), error.into_coded().message.into())]));
        return Ok(());
    }
    let answer = answer?;
    played.receipt = Some(plain::player_action(&answer));
    Ok(())
}

/// One `level_up_card` step (Sylvia's own scenarios): the player opens the level-up card of
/// `character` and answers it with `picks`; with `between_levels: true`, the card of the choices open to
/// them outside a level. The receipt is the card as the page then shows it.
async fn read_level_up_card(
    store: &StoreHandle,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let character = required(step, "character")?.as_str().unwrap_or_default();
    let picks = step.get("picks").cloned().unwrap_or_else(|| Json::Object(JsonMap::new()));
    let stage = match step.get("between_levels") {
        Some(Json::Bool(true)) => Stage::BetweenLevels,
        _ => Stage::Advancement,
    };
    let card =
        sylvia_app::authority::advancement::character_offer(store, CAMPAIGN_ID, character, stage, picks)
            .await?;
    played.receipt = Some(card);
    Ok(())
}

/// One `resolve_choice` step (Sylvia's own scenarios): the player answers the campaign's pending
/// mechanics choice with its `option`, at the revision the question was asked at, as the story's
/// choice card does. The receipt is the action's, or `{refused: <message>}` on a step marked
/// `refused`: the answer the owner turns down, with the reason the card shows.
async fn play_choice(
    store: &StoreHandle,
    index: usize,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let pending = store
        .call(|store| store.pending_mechanics_action(CAMPAIGN_ID))
        .await?
        .ok_or_else(|| ScenarioError::Script("There is no pending mechanics choice.".into()))?;
    let command = sylvia_domain::authority::ResolveMechanicsChoiceCommand {
        campaign_id: CAMPAIGN_ID.into(),
        action_id: pending.action_id.clone(),
        resolution_id: format!("scenario-choice-{index}"),
        owner_id: OWNER_ID.into(),
        expected_revision: pending.basis_revision,
        choice_id: pending.choice.choice_id.clone(),
        option_id: required(step, "option")?.as_str().unwrap_or_default().to_owned(),
        session_id: Some(SESSION_ID.into()),
        choice_sequence: i64::try_from(pending.prior_answers.len()).unwrap_or(i64::MAX),
    };
    let answered = sylvia_app::authority::actions::resolve_mechanics_choice(store, OWNER_ID, &command).await;
    let execution = match answered {
        Err(error) if flag(step, "refused") => {
            let mut receipt = JsonMap::new();
            receipt.insert("refused".into(), error.into_coded().message.into());
            played.receipt = Some(receipt);
            return Ok(());
        }
        Ok(_) if flag(step, "refused") => {
            return Err(ScenarioError::Script("The answer was taken; the script expected a refusal.".into()))
        }
        answered => answered?,
    };
    played.receipt = Some(plain::execution(&execution));
    Ok(())
}

/// One `set_choice_aside` step (Sylvia's own scenarios): the player sets the campaign's pending
/// mechanics choice aside, as the story's choice card does. The receipt is the action's.
async fn play_set_aside(store: &StoreHandle, index: usize, played: &mut Played) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let pending = store
        .call(|store| store.pending_mechanics_action(CAMPAIGN_ID))
        .await?
        .ok_or_else(|| ScenarioError::Script("There is no pending mechanics choice.".into()))?;
    let command = sylvia_domain::authority::SetMechanicsChoiceAsideCommand {
        campaign_id: CAMPAIGN_ID.into(),
        action_id: pending.action_id.clone(),
        request_id: format!("scenario-aside-{index}"),
        owner_id: OWNER_ID.into(),
        choice_id: pending.choice.choice_id.clone(),
        choice_sequence: i64::try_from(pending.prior_answers.len()).unwrap_or(i64::MAX),
        session_id: Some(SESSION_ID.into()),
    };
    let execution =
        sylvia_app::authority::actions::set_aside::set_mechanics_choice_aside(store, OWNER_ID, &command)
            .await?;
    // The same request again is the same answer, and changes nothing more.
    let again =
        sylvia_app::authority::actions::set_aside::set_mechanics_choice_aside(store, OWNER_ID, &command)
            .await?;
    if again != execution {
        return Err(ScenarioError::Script("Setting aside twice did not return the first result.".into()));
    }
    played.receipt = Some(plain::execution(&execution));
    Ok(())
}

/// One `saved_queue` step (Sylvia's own scenarios): the player's queue of actions read again, as the
/// page reads it after a question is settled. The receipt is the queue.
async fn read_saved_queue(store: &StoreHandle, played: &mut Played) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    played.receipt = action_sequence(&AuthoritySequences::new(store, OWNER_ID), SESSION_ID, None).await?;
    Ok(())
}

/// One `action_sequence` step: the player's queue of panel or card actions, composed and then run
/// through the owner's sequence commands at the campaign's current revision, as the player
/// confirms it. The receipt is the queue as the run leaves it. Sylvia's own scenarios use it
/// (`crates/sylvia-owner/tests`); it isn't in the Ruleset test format, so a package's tests,
/// which are checked against that format when admitted, can't.
async fn play_sequence(
    store: &StoreHandle,
    index: usize,
    step: &JsonMap,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let owner = AuthoritySequences::new(store, OWNER_ID);
    let sequence_id = format!("scenario-sequence-{index}");
    let expected_revision = snapshots::campaign_head(store, CAMPAIGN_ID).await?.state.revision;
    let composed = compose_action_sequence(
        &owner,
        &ComposeRequest {
            campaign_id: CAMPAIGN_ID.into(),
            session_id: SESSION_ID.into(),
            sequence_id: sequence_id.clone(),
            expected_revision: Json::from(expected_revision),
            steps: Json::Array(required(step, "steps")?.as_array().cloned().unwrap_or_default()),
            expected_version: Json::from(0),
        },
        false,
    )
    .await?;
    let ran = execute_action_sequence(
        &owner,
        &ExecuteRequest {
            campaign_id: CAMPAIGN_ID.into(),
            session_id: SESSION_ID.into(),
            sequence_id,
            expected_version: composed.get("version").cloned().unwrap_or(Json::Null),
            confirmation: composed.get("confirmation").and_then(Json::as_str).map(str::to_owned),
        },
        false,
    )
    .await?;
    played.receipt = Some(ran);
    Ok(())
}

/// One `rules_update` step (Sylvia's own scenarios, not the Ruleset test format): the campaign
/// takes the bundled Ruleset given to [`run_scenario_with`] through the owner's own commands, as
/// the player does: Stop Session unless a `stopped` turn already pressed it (an update needs a
/// completed turn), the offered candidate, its preview, then the adoption the preview confirms.
/// A `resume` step then resumes the session. The receipt is `{preview, adoption, state_kept}`: whether
/// the campaign's state and participants came through as they were, and the adoption as
/// `{status, resolution}` or `{refused}`.
async fn play_rules_update(
    context: &StepContext<'_>,
    index: usize,
    played: &mut Played,
) -> Result<(), ScenarioError> {
    played.tool_results = Vec::new();
    let store = context.store;
    let Some(bundled) = context.updates.get(played.updates) else {
        return Err(ScenarioError::raised("RulesUpdateUnavailable"));
    };
    played.updates += 1;
    // While a choice waits for its answer the app won't stop the session, so the update is read beside it.
    let waiting = store.call(|store| store.mechanics_choice_is_pending(CAMPAIGN_ID)).await?;
    if !waiting && store.session_context(SESSION_ID).await?.session.fields().status == SessionStatus::Active {
        stop_session(context, false).await?;
    }
    let options = campaign_rules_update_options(store, bundled, CAMPAIGN_ID).await?;
    let candidate = options
        .get("candidates")
        .and_then(Json::as_array)
        .and_then(|candidates| candidates.first())
        .and_then(|candidate| candidate.get("candidate_id"))
        .and_then(Json::as_str)
        .ok_or_else(|| ScenarioError::raised("RulesUpdateUnavailable"))?
        .to_owned();
    let preview = preview_campaign_rules_update(store, CAMPAIGN_ID, &candidate).await?;
    let text = |key: &str| preview.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
    let (lock, confirmation) = (text("expected_lock_id"), text("confirmation"));
    let activation = format!("scenario-update-{index}");
    let before = snapshots::campaign_head(store, CAMPAIGN_ID).await?.state;
    let adopted = adopt_campaign_rules_update(
        store,
        &RulesUpdateAdoption {
            campaign_id: CAMPAIGN_ID,
            candidate_id: &candidate,
            activation_id: &activation,
            expected_revision: preview.get("expected_revision").and_then(Json::as_i64).unwrap_or_default(),
            expected_lock_id: &lock,
            confirmation: &confirmation,
        },
    )
    .await;
    let mut adoption = JsonMap::new();
    match adopted {
        Ok(result) => {
            adoption.insert("status".into(), format!("{:?}", result.status).to_lowercase().into());
            adoption.insert("resolution".into(), result.resolution.into());
        }
        Err(error) => {
            adoption.insert("refused".into(), format!("{error:?}").into());
        }
    }
    let mut receipt = JsonMap::new();
    receipt.insert("preview".into(), Json::Object(preview));
    receipt.insert("adoption".into(), Json::Object(adoption));
    let after = snapshots::campaign_head(store, CAMPAIGN_ID).await?.state;
    receipt.insert(
        "state_kept".into(),
        (before.state == after.state && before.participants == after.participants).into(),
    );
    played.receipt = Some(receipt);
    Ok(())
}

/// A step's own outcome, or with `refused` (Sylvia's own scenarios) the refusal it names by code:
/// the step must be refused that way, and the scenario goes on from what is saved. The replies
/// scripted for a refused turn are the GM's that was never asked.
fn refused_as_expected(
    step: &JsonMap,
    outcome: Result<(), ScenarioError>,
    provider: &mut Option<Arc<RulesetTestProvider>>,
) -> Result<(), ScenarioError> {
    let Some(refused) = step.get("refused").and_then(Json::as_str) else { return outcome };
    match outcome {
        Err(ScenarioError::Raised { code: Some(code), .. }) if code == refused => {
            *provider = None;
            Ok(())
        }
        Err(error) => Err(error),
        Ok(()) => Err(ScenarioError::Script(format!("The step was expected to be refused with {refused}."))),
    }
}

/// One saved step, then its observations against the step's expectations. `provider` keeps a
/// turn's scripted provider for the failure message.
async fn play_step(
    context: &StepContext<'_>,
    index: usize,
    step: &Json,
    provider: &mut Option<Arc<RulesetTestProvider>>,
    played: &mut Played,
) -> Result<JsonMap, ScenarioError> {
    let store = context.store;
    let step = step.as_object().ok_or_else(|| ScenarioError::raised("TypeError"))?;
    let outcome = match required(step, "kind")?.as_str() {
        Some("gm_turn") => play_turn(context, index, step, false, provider, played).await,
        Some("player_action_response") => play_turn(context, index, step, true, provider, played).await,
        Some("player_action") => play_action(store, index, step, played).await,
        Some("level_up_card") => read_level_up_card(store, step, played).await,
        Some("action_sequence") => play_sequence(store, index, step, played).await,
        Some("saved_queue") => read_saved_queue(store, played).await,
        Some("rules_update") => play_rules_update(context, index, played).await,
        Some("stop_session") => play_stop_session(context, played).await,
        Some("resume") => play_resume(context, played).await,
        Some("campaign") => play_campaign(store, index, step, played).await,
        Some("resolve_choice") => play_choice(store, index, step, played).await,
        Some("set_choice_aside") => play_set_aside(store, index, played).await,
        _ => Ok(()),
    };
    refused_as_expected(step, outcome, provider)?;
    let boundary = turn_reads::model_decision_boundary(store, CAMPAIGN_ID).await?;
    let state = snapshots::campaign_head(store, CAMPAIGN_ID).await?.state;
    let mut available_tools: Vec<String> =
        content_reads::catalog(store, CAMPAIGN_ID, false).await?.into_iter().map(|tool| tool.name).collect();
    available_tools.sort();
    let mut observations = JsonMap::new();
    // The observed `state` is the campaign's state mapping.
    observations.insert("state".into(), Json::Object(state.state));
    observations.insert("receipt".into(), played.receipt.clone().map_or(Json::Null, Json::Object));
    let tool_results = played.tool_results.iter().cloned().map(Json::Object).collect();
    observations.insert("tool_results".into(), Json::Array(tool_results));
    observations.insert("control".into(), plain::decision_boundary(boundary.as_ref()));
    observations
        .insert("available_tools".into(), Json::Array(available_tools.into_iter().map(Json::from).collect()));
    let expect = items(required(step, "expect")?)?;
    // `level_up_offers` (Sylvia's own scenarios): the story's level-up cards, read only when a
    // step expects them.
    let expected =
        |subject| expect.iter().any(|item| item.get("subject").and_then(Json::as_str) == Some(subject));
    if expected("level_up_offers") {
        let offers = sylvia_app::authority::advancement::level_up_offers(store, CAMPAIGN_ID).await?;
        observations
            .insert("level_up_offers".into(), Json::Array(offers.into_iter().map(Json::Object).collect()));
    }
    // `response_action` (Sylvia's own scenarios): the player's action Execute would have answered.
    if expected("response_action") {
        let panels =
            sylvia_app::authority::campaign_panels::campaign_panels(store, CAMPAIGN_ID, None).await?;
        let action = panels.get("response_action").cloned().unwrap_or(Json::Null);
        observations.insert("response_action".into(), action);
    }
    // `whats_next` (Sylvia's own scenarios): what the page tells the player they can do now.
    if expected("whats_next") {
        let next = sylvia_app::authority::whats_next::whats_next(store, SESSION_ID, CAMPAIGN_ID).await?;
        observations.insert("whats_next".into(), next.map_or(Json::Null, Json::Object));
    }
    let failures = assertions(expect, &observations)?;
    let mut coverage = checked_outcomes(expect, played.receipt.as_ref(), &played.tool_results);
    let phases = match provider {
        Some(_) => handoff_phases(items(required(step, "replies")?)?),
        None => Vec::new(),
    };
    coverage.insert("handoff_phases".into(), Json::Array(phases));
    Ok(step_entry(index, failures, coverage))
}

/// The part of `run_scenario` before `create_campaign`: install the exact archive, build each
/// scripted participant against its primary Ruleset's declarations, and the campaign's command
/// with them and the scenario's initial state.
pub async fn prepare_campaign(
    store: &StoreHandle,
    archive: &[u8],
    scenario: &JsonMap,
) -> Result<CampaignCreate, ScenarioError> {
    let archive = archive.to_vec();
    let candidate = {
        let _operation = store.operation()?;
        store
            .call(move |store| {
                sylvia_app::package_library::install_package_archive(&*store, &archive, "scenario")
            })
            .await?
    };
    // `next(entry for entry in ... if entry.role.value == "primary")`.
    let primary = candidate.package_lock().primary().ok_or_else(|| ScenarioError::raised("StopIteration"))?;
    let (package_id, version, sha256) = primary.identity();
    let (package_id, version, sha256) = (package_id.to_owned(), version.to_owned(), sha256.to_owned());
    let declarations = {
        let _operation = store.operation()?;
        let (id, ver, sha) = (package_id.clone(), version.clone(), sha256.clone());
        store.call(move |store| store.exact_participant_declarations(&id, &ver, &sha)).await?
    };
    let text =
        |record: &Json, key: &str| record.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
    let mut participants = Vec::new();
    for record in items(required(scenario, "participants")?)? {
        let schema_id = text(record, "schema_id");
        let matches: Vec<_> = declarations.iter().filter(|item| item.schema_id == schema_id).collect();
        if matches.len() != 1 {
            return Err(ScenarioError::Script(
                "Participant schema is not declared by the tested Ruleset.".into(),
            ));
        }
        let data = owned_payload(record.get("data").unwrap_or(&Json::Null))?;
        participants.push(Participant::new(ParticipantFields {
            participant_id: text(record, "id"),
            kind: text(record, "kind"),
            package_id: package_id.clone(),
            package_version: version.clone(),
            data,
            package_sha256: Some(sha256.clone()),
            schema_id: Some(schema_id),
            schema_sha256: Some(matches[0].schema_sha256.clone()),
            validation_status: "validated".into(),
            adaptation_id: None,
        })?);
    }
    // `StateValue(item.get("namespace", primary.package_id), item["key"], item["value"])`.
    let mut initial_state = Vec::new();
    for item in items(required(scenario, "initial_state")?)? {
        let item = item.as_object().ok_or_else(|| ScenarioError::raised("AttributeError"))?;
        let namespace = match item.get("namespace") {
            None => package_id.clone(),
            // A namespace that is not text fails the identity check.
            Some(namespace) => namespace.as_str().unwrap_or_default().to_owned(),
        };
        let key = required(item, "key")?.as_str().unwrap_or_default().to_owned();
        initial_state.push(StateValue::new(namespace, key, required(item, "value")?.clone())?);
    }
    let lock = candidate.package_lock().clone();
    let mut create = CampaignCreate::new("Ruleset test", WriterRole::Dm, lock, "scenario-turn-0");
    create.participants = participants;
    create.initial_state = initial_state;
    Ok(create)
}
