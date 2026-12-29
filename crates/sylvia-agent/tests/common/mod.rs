//! Shared test support for the vector tests that replay traced Python runs: domain values built
//! from Python's `plain()` dumps, and an owner that answers each read from the recording, in
//! order, checking the names and arguments.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

pub mod replay;
pub mod turn_state;

use serde_json::Value as J;
use std::sync::Mutex;
use sylvia_agent::owner_port::{
    HeldWork, NarrationAttemptStart, OpeningReads, SavedReplies, TurnOwner, YieldingHeldWork,
};
use sylvia_agent::stateless_mcp::listing::CatalogEntry;
use sylvia_agent::stateless_mcp::AuthorityFailure;
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_app::authority::actions::ActionExecution;
use sylvia_base::testing::json_difference;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_domain::authority::{
    ActionCommand, ActionReceipt, ActionStatus, AwaitingChoiceReceipt, MechanicsChoiceOption,
    MechanicsChoiceRequest,
};
use sylvia_domain::authority::{
    CampaignConstructionBasis, CampaignContinuityRecord, CampaignContinuityView, CampaignDisplaySnapshot,
    CampaignSnapshot, CampaignState, CanonicalEvent, CanonicalEventType, CanonicalReplay, EventVisibility,
    LifecycleState, ModelDecisionActor, ModelDecisionBoundary, ModelDecisionOwner, ModelToolBehavior,
    PackageDependency, PackageLock, PackageLockEntry, PackageRole, Participant, ParticipantFields,
    TurnStatus, WriterRole,
};
use sylvia_domain::authority::{NarrationInterruption, ProseChannel};
use sylvia_domain::error::{DomainError, MechanicsDetails, MechanicsValidationIssue};
use sylvia_domain::package_library::{PackageLockAvailability, PackageLockRecord};
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::SessionActivityBasis;
use sylvia_domain::session::{
    SessionContext, SessionMessage, SessionMessageKind, SessionRecord, SessionRecordFields, SessionStatus,
};
use sylvia_provider::types::ModelInfo;
use sylvia_provider::BoxFuture;

pub fn text(value: &J) -> String {
    serde_json::to_string(value).unwrap()
}

pub fn opt(value: &J) -> Option<String> {
    value.as_str().map(str::to_owned)
}

pub fn map(value: &J) -> JsonMap {
    value.as_object().cloned().unwrap_or_default()
}

pub fn maps(value: &J) -> Vec<JsonMap> {
    value.as_array().map(|items| items.iter().map(map).collect()).unwrap_or_default()
}

pub fn strings(value: &J) -> Vec<String> {
    value
        .as_array()
        .map(|items| items.iter().map(|item| item.as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

/// A text field a test's stand-in record may leave out (the Python test-suite audit replays
/// turns over the tests' own owners, whose records hold only what Python's code reads): its
/// placeholder then. Every real recording carries the field.
pub fn stand_in_text(value: &J, key: &str, placeholder: &str) -> String {
    match value.get(key) {
        Some(field) => field.as_str().unwrap().to_owned(),
        None => placeholder.to_owned(),
    }
}

pub fn session_record(value: &J) -> SessionRecord {
    // A test's stand-in session may hold only what Python reads (its campaign).
    SessionRecord::new(SessionRecordFields {
        session_id: stand_in_text(value, "session_id", "stand-in-session"),
        campaign_id: opt(&value["campaign_id"]),
        role: WriterRole::parse(&stand_in_text(value, "role", "dm")).unwrap(),
        provider_id: stand_in_text(value, "provider_id", "stand-in"),
        model_id: stand_in_text(value, "model_id", "stand-in"),
        status: SessionStatus::parse(&stand_in_text(value, "status", "active")).unwrap(),
        parent_session_id: opt(&value["parent_session_id"]),
        selected_skill: opt(&value["selected_skill"]),
        scope: strings(&value["scope"]),
        reasoning_effort: opt(&value["reasoning_effort"]),
        reasoning_effort_once: opt(&value["reasoning_effort_once"]),
    })
    .unwrap_or_else(|error| panic!("a valid recorded session: {error:?} in {value}"))
}

pub fn session_message(message: &J) -> SessionMessage {
    SessionMessage::new(
        message["session_id"].as_str().unwrap(),
        message["sequence"].as_i64().unwrap(),
        message["message_id"].as_str().unwrap(),
        SessionMessageKind::parse(message["kind"].as_str().unwrap()).unwrap(),
        &message["content"],
        message["canonical_sequence"].as_i64(),
    )
    .expect("a valid recorded message")
}

pub fn session_context(value: &J) -> SessionContext {
    SessionContext {
        session: session_record(&value["session"]),
        messages: value["messages"]
            .as_array()
            .map(|messages| messages.iter().map(session_message).collect())
            .unwrap_or_default(),
    }
}

pub fn participant(value: &J) -> Participant {
    // A test's stand-in participant may hold only its identity, kind and data.
    let stand_in = value.get("package_id").is_none();
    let identity = |key: &str, placeholder: &str| {
        if stand_in {
            opt(&value[key]).or_else(|| Some(placeholder.to_owned()))
        } else {
            opt(&value[key])
        }
    };
    Participant::new(ParticipantFields {
        participant_id: value["participant_id"].as_str().unwrap().into(),
        kind: value["kind"].as_str().unwrap().into(),
        package_id: stand_in_text(value, "package_id", "stand-in.package"),
        package_version: stand_in_text(value, "package_version", "1"),
        data: map(&value["data"]),
        package_sha256: identity("package_sha256", &"0".repeat(64)),
        schema_id: identity("schema_id", "stand-in.schema"),
        schema_sha256: identity("schema_sha256", &"0".repeat(64)),
        validation_status: stand_in_text(value, "validation_status", "validated"),
        adaptation_id: opt(&value["adaptation_id"]),
    })
    .expect("a valid recorded participant")
}

pub fn package_lock(value: &J) -> PackageLock {
    let entries = value["entries"]
        .as_array()
        .map(|entries| {
            entries
                .iter()
                .map(|entry| {
                    let dependencies = entry["dependencies"]
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .map(|dependency| {
                                    let text = |key: &str| dependency[key].as_str().unwrap();
                                    PackageDependency::new(
                                        text("package_id"),
                                        text("version"),
                                        text("sha256"),
                                        text("kind"),
                                        text("namespace"),
                                    )
                                    .expect("a valid recorded dependency")
                                })
                                .collect()
                        })
                        .unwrap_or_default();
                    PackageLockEntry::new(
                        entry["package_id"].as_str().unwrap(),
                        entry["version"].as_str().unwrap(),
                        entry["sha256"].as_str().unwrap(),
                        PackageRole::parse(entry["role"].as_str().unwrap()).unwrap(),
                        entry["load_order"].as_i64().unwrap(),
                        dependencies,
                        strings(&entry["capabilities"]),
                    )
                    .expect("a valid recorded lock entry")
                })
                .collect()
        })
        .unwrap_or_default();
    PackageLock::new(entries).expect("a valid recorded lock")
}

pub fn campaign_state(value: &J) -> CampaignState {
    CampaignState {
        campaign_id: value["campaign_id"].as_str().unwrap().into(),
        display_name: value["display_name"].as_str().unwrap().into(),
        lifecycle: LifecycleState::parse(&stand_in_text(value, "lifecycle", "active")).unwrap(),
        writer: WriterRole::parse(&stand_in_text(value, "writer", "dm")).unwrap(),
        revision: value["revision"].as_i64().unwrap(),
        package_lock: package_lock(&value["package_lock"]),
        state: map(&value["state"]),
        participants: value["participants"].as_array().unwrap().iter().map(participant).collect(),
    }
}

pub fn continuity(value: &J) -> CampaignContinuityView {
    CampaignContinuityView {
        current_scene: value["current_scene"].as_object().cloned(),
        facts: maps(&value["facts"]),
        reveals: map(&value["reveals"]),
        plan_progress: maps(&value["plan_progress"]),
        records: value["records"]
            .as_array()
            .map(|records| records.iter().map(continuity_record).collect())
            .unwrap_or_default(),
    }
}

pub fn continuity_record(value: &J) -> CampaignContinuityRecord {
    // A test's stand-in record may hold only what Python reads.
    CampaignContinuityRecord {
        entry_id: stand_in_text(value, "entry_id", "stand-in-entry"),
        record_id: stand_in_text(value, "record_id", "stand-in-record"),
        kind: stand_in_text(value, "kind", "fact"),
        status: stand_in_text(value, "status", "active"),
        payload: value["payload"].as_object().cloned().unwrap_or_default(),
        basis_message_ids: strings(&value["basis_message_ids"]),
        admitted_revision: value["admitted_revision"].as_i64().unwrap_or_default(),
        operation_id: opt(&value["operation_id"]),
    }
}

pub fn turns(value: &J) -> Vec<(String, TurnStatus)> {
    // A test's stand-in snapshot may have no turns.
    let Some(turns) = value.as_object() else { return Vec::new() };
    turns
        .iter()
        .filter(|(key, _)| *key != "__class__")
        .map(|(key, status)| (key.clone(), TurnStatus::parse(status.as_str().unwrap()).unwrap()))
        .collect()
}

/// A snapshot's action, mutation or consequence history: no ported phase reads them, so they are
/// built empty whatever was recorded (a phase that starts reading them must parse them first).
fn empty_history(_value: &J, _key: &str) {}

pub fn canonical_event(value: &J) -> CanonicalEvent {
    CanonicalEvent {
        sequence: value["sequence"].as_i64().unwrap(),
        event_type: CanonicalEventType::parse(value["event_type"].as_str().unwrap()).unwrap(),
        turn_id: value["turn_id"].as_str().unwrap().into(),
        action_id: opt(&value["action_id"]),
        safe_payload: map(&value["safe_payload"]),
        visibility: EventVisibility::parse(value["visibility"].as_str().unwrap()).unwrap(),
        attempt_id: opt(&value["attempt_id"]),
        attempt_ordinal: value["attempt_ordinal"].as_i64(),
    }
}

fn events(value: &J) -> Vec<CanonicalEvent> {
    value["events"].as_array().map(|events| events.iter().map(canonical_event).collect()).unwrap_or_default()
}

pub fn display_snapshot(value: &J) -> CampaignDisplaySnapshot {
    empty_history(value, "actions");
    CampaignDisplaySnapshot {
        state: campaign_state(value),
        actions: Vec::new(),
        events: events(value),
        turns: turns(&value["turns"]),
        continuity: continuity(&value["continuity"]),
    }
}

pub fn snapshot(value: &J) -> CampaignSnapshot {
    for key in ["actions", "mutations", "consequences"] {
        empty_history(value, key);
    }
    CampaignSnapshot {
        state: campaign_state(value),
        actions: Vec::new(),
        events: events(value),
        mutations: Vec::new(),
        consequences: Vec::new(),
        turns: turns(&value["turns"]),
        continuity: continuity(&value["continuity"]),
    }
}

pub fn construction_basis(value: &J) -> CampaignConstructionBasis {
    // A test's stand-in basis may hold only what Python reads (its input and plan).
    CampaignConstructionBasis {
        campaign_id: stand_in_text(value, "campaign_id", "stand-in-campaign"),
        display_name: stand_in_text(value, "display_name", "Stand-in campaign"),
        lane: stand_in_text(value, "lane", "guided"),
        canonical_input: value["canonical_input"].as_object().cloned().unwrap_or_default(),
        canonical_plan: value["canonical_plan"].as_object().cloned(),
        authority_turn_id: stand_in_text(value, "authority_turn_id", "stand-in-turn"),
        package_lock_id: stand_in_text(value, "package_lock_id", "stand-in-lock"),
        package_candidate_id: opt(&value["package_candidate_id"]),
        builder_session_id: stand_in_text(value, "builder_session_id", "stand-in-builder"),
        begin_revision: value["begin_revision"].as_i64().unwrap_or_default(),
        completion_revision: value["completion_revision"].as_i64(),
        canonical_representation_sha256: opt(&value["canonical_representation_sha256"]),
    }
}

pub fn boundary(value: &J) -> ModelDecisionBoundary {
    ModelDecisionBoundary {
        owner: ModelDecisionOwner::parse(value["owner"].as_str().unwrap()).unwrap(),
        actor_id: opt(&value["actor_id"]),
        actor_name: opt(&value["actor_name"]),
        actor_state: map(&value["actor_state"]),
        campaign_revision: value["campaign_revision"].as_i64().unwrap(),
        active_side_id: opt(&value["active_side_id"]),
        focused_actor_id: opt(&value["focused_actor_id"]),
        eligible_actors: value["eligible_actors"]
            .as_array()
            .unwrap()
            .iter()
            .map(|actor| ModelDecisionActor {
                actor_id: actor["actor_id"].as_str().unwrap().into(),
                actor_name: actor["actor_name"].as_str().unwrap().into(),
                actor_state: map(&actor["actor_state"]),
            })
            .collect(),
        preparation: value["preparation"].as_object().cloned(),
    }
}

pub fn tool(value: &J) -> ModelMechanicsTool {
    let text = |key: &str| value[key].as_str().unwrap().to_owned();
    let mut tool = ModelMechanicsTool::new(
        text("package_id"),
        text("package_version"),
        text("package_sha256"),
        text("name"),
        text("capability"),
        map(&value["input_schema"]),
    );
    tool.parameter_derivations = value["parameter_derivations"].as_object().cloned();
    tool.description = text("description");
    tool.category = text("category");
    tool.model_behavior = ModelToolBehavior::parse(&text("model_behavior")).unwrap();
    tool
}

pub fn lock_record(value: &J) -> PackageLockRecord {
    PackageLockRecord {
        lock_id: value["lock_id"].as_str().unwrap().into(),
        campaign_id: stand_in_text(value, "campaign_id", "stand-in.campaign"),
        closure_sha256: stand_in_text(value, "closure_sha256", &"0".repeat(64)),
        package_lock: package_lock(&value["package_lock"]),
        availability: PackageLockAvailability::parse(&stand_in_text(value, "availability", "available"))
            .unwrap(),
        predecessor_lock_id: opt(&value["predecessor_lock_id"]),
        created_revision: value["created_revision"].as_i64().unwrap_or_default(),
    }
}

/// Departure D43: what may differ when a trace ran an assembly 0.4.2 dropped, and nothing
/// else. The owner's allowances ([`Recorded::ledger_departure`],
/// [`Recorded::round_list_departure`]) are named as they are used, so a test can see which
/// applied; the others are applied where named: the request bodies ([`replay::Scripted::check`]
/// compares their number), the unavailable-tool refusal's wording ([`departed`]), the ledger's
/// own identities ([`departed_ledger_ids`], legacy traces only) and the ledger's tags
/// ([`turn_state::without_ledger_tags`], legacy lists only).
pub const D43_OWNER_ALLOWANCES: [&str; 6] = [
    "whole-catalog read",
    "ledger journal write",
    "ledger session read",
    "fixed-list audit",
    "repeated pure read",
    "round-list journal",
];

/// Departure D51: the GM runs on 0.4.1's fixed texts (`tests/frozen/gm_texts_0.4.1.json`), so
/// a replay of 0.4.1's recordings still compares its requests byte for byte. Call it before
/// anything reads a GM text; every test in the binary then runs on the frozen texts. It also
/// builds 0.4.1's request shape ([`use_041_request_shape`], D52).
pub fn use_041_gm_texts() {
    sylvia_agent::provider_session::texts::use_frozen_gm_texts(include_str!("../frozen/gm_texts_0.4.1.json"));
    use_041_request_shape();
}

/// Departure D52: the request keeps 0.4.1's shape (each part sent whole every time), for a
/// replay of a traced 0.4.1 vector that runs on the current GM texts.
pub fn use_041_request_shape() {
    sylvia_agent::context_ledger::use_041_request_shape();
}

thread_local! {
    /// Departure D43: the case being replayed ran an assembly 0.4.2 dropped, as its owner
    /// was told ([`Recorded::with_assembly`]); the state comparison's tag allowances read it.
    static DEPARTED_CASE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Whether the case being replayed on this thread takes departure D43.
pub fn departed_case() -> bool {
    DEPARTED_CASE.with(std::cell::Cell::get)
}

/// Departure D43: identities for the context ledger where the trace drew none (its tool listing
/// and journal), so Rust's other draws take 0.4.1's recorded values in 0.4.1's order.
pub fn departed_ledger_ids() -> std::sync::Arc<dyn Fn() -> String + Send + Sync> {
    let drawn = std::sync::atomic::AtomicU64::new(0);
    std::sync::Arc::new(move || {
        format!("d43{:029x}", drawn.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    })
}

/// Owner reads with no effect, which the context ledger repeats where the legacy assembly
/// read once (departure D43).
const PURE_READS: [&str; 8] = [
    "accepted_campaign_plan",
    "campaign_narrative_options",
    "model_context_owner",
    "model_context_snapshot",
    "snapshot",
    "campaign_construction_basis",
    "current_package_lock",
    "ruleset_gm_operating_guide",
];

/// The environment a traced 0.4.1 case ran with. 0.4.1 chose the
/// tool list by route when the environment named none: `deferred` on Claude Code, the ChatGPT
/// subscription and the Claude API, and the legacy assembly with the tool list of each round
/// elsewhere. 0.4.2 ships the ledger and `deferred` everywhere; a legacy-route case replays on
/// the ledger with the `stable` list, which builds its one list from the round's tools as the
/// legacy assembly did, so it needs the fewest reads 0.4.1 never made (departure D43). A list
/// the case named is kept; `rounds`, the tool list of each round, replays as `stable` too.
pub fn traced_environment(
    pairs: Vec<(String, Option<String>)>,
    model: Option<&ModelInfo>,
) -> sylvia_provider::config::env::Environment {
    let list = if shipped_ledger(model) { "deferred" } else { "stable" };
    let mut pairs = pairs;
    match pairs.iter_mut().find(|(key, _)| key == "SYLVIA_GM_TOOL_LIST") {
        Some((_, slot))
            if slot.as_deref().is_some_and(|value| value.trim().eq_ignore_ascii_case("rounds")) =>
        {
            *slot = Some("stable".to_owned());
        }
        Some((_, slot)) if !slot.as_deref().is_some_and(names_a_list) => *slot = Some(list.to_owned()),
        Some(_) => {}
        None => pairs.push(("SYLVIA_GM_TOOL_LIST".to_owned(), Some(list.to_owned()))),
    }
    sylvia_provider::config::env::Environment::from_vars(pairs, cfg!(windows))
}

/// Whether 0.4.1 shipped the ledger and the `deferred` list on the model's route.
fn shipped_ledger(model: Option<&ModelInfo>) -> bool {
    let (transport, provider_key) =
        (model.map(|model| model.transport.as_str()), model.map(|model| model.provider_key.as_str()));
    let route = sylvia_provider::context_mode::gm_route(transport, provider_key);
    ["claude_code", "codex_app_server", sylvia_provider::context_mode::ANTHROPIC_API_ROUTE]
        .contains(&route.as_str())
}

/// Whether `SYLVIA_GM_TOOL_LIST`'s value names one of the lists 0.4.2 keeps.
fn names_a_list(value: &str) -> bool {
    ["stable", "fixed", "deferred"].contains(&value.trim().to_lowercase().as_str())
}

/// Departure D43: whether a traced case ran 0.4.1's legacy assembly: named, or 0.4.1's default
/// off Claude Code, the ChatGPT subscription and the Claude API where the case named no mode.
pub fn legacy_mode(adapter: &J, model: Option<&ModelInfo>) -> bool {
    match adapter["__env__"]["SYLVIA_GM_CONTEXT_MODE"].as_str().map(|mode| mode.trim().to_lowercase()) {
        Some(mode) if mode == "legacy" => true,
        Some(mode) if mode == "ledger" => false,
        _ => !shipped_ledger(model),
    }
}

/// Departure D43: whether a traced case forced 0.4.1's legacy assembly onto a route that
/// shipped the ledger (Claude Code, the ChatGPT subscription, the Claude API), where no saved
/// session ran it.
pub fn forced_legacy(adapter: &J, model: &J) -> bool {
    let model = (!model.is_null()).then(|| self::model(model));
    adapter["__env__"]["SYLVIA_GM_CONTEXT_MODE"]
        .as_str()
        .is_some_and(|mode| mode.trim().eq_ignore_ascii_case("legacy"))
        && shipped_ledger(model.as_ref())
}

/// Departure D43: whether a traced case ran 0.4.1's tool list of each round (`rounds`): named,
/// or 0.4.1's default off Claude Code, the ChatGPT subscription and the Claude API where the
/// case named no list, in either context mode. 0.4.2 sends one list, so such a case replays on
/// its route's list and its requests and journals follow from Rust's.
pub fn round_lists(adapter: &J, model: Option<&ModelInfo>) -> bool {
    match adapter["__env__"]["SYLVIA_GM_TOOL_LIST"].as_str() {
        Some(value) if value.trim().eq_ignore_ascii_case("rounds") => true,
        Some(value) if names_a_list(value) => false,
        _ => !shipped_ledger(model),
    }
}

/// A recorded model, or none recorded.
pub fn model_of(value: &J) -> Option<ModelInfo> {
    (!value.is_null()).then(|| model(value))
}

pub fn model(value: &J) -> ModelInfo {
    let get = |key: &str| value[key].as_str().unwrap();
    let mut model = ModelInfo::new(
        get("id"),
        get("name"),
        get("provider_name"),
        get("provider_key"),
        get("provider_mode"),
    );
    model.transport = get("transport").into();
    model.provider_model_id = get("provider_model_id").into();
    model.context_window = value["context_window"].as_i64();
    model.max_output_tokens = value["max_output_tokens"].as_i64();
    model
}

/// The recorded owner calls, answered in order.
pub struct Recorded {
    pub reads: Mutex<Vec<J>>,
    pub failures: Mutex<Vec<String>>,
    /// The recording ran on a fixed activity clock: Rust's `activity_timing` durations are read
    /// as 0 ms before the arguments are compared.
    pub fixed_timing: bool,
    /// The `cancel` handles the loop gave this owner, in order: a recorded call that invoked one
    /// (`callbacks`, numbered from 1) invokes it again.
    pub cancels: Mutex<Vec<std::sync::Arc<dyn Fn() + Send + Sync>>>,
    /// The calls answered so far, by name, for a failure's context.
    pub trail: Mutex<Vec<String>>,
    /// The caller now running (a session loop's call: its run, or a Stop made inside it) when
    /// the recording names each call's caller (`actor`): each caller is answered from its own
    /// calls, in their order, as Python's ran on their own threads.
    pub actor: Mutex<Option<J>>,
    /// The sessions Rust has read whole (`session_context`): a pure read whose timing differs
    /// (see [`Recorded::next_read`]).
    pub sessions_read: Mutex<Vec<J>>,
    /// Each session's last recorded `session_context` read, for a Rust read Python did not make.
    pub session_answers: Mutex<Vec<(J, J)>>,
    /// The probed owner methods the test's stand-in owner lacked (`owner_lacks`): Python took
    /// its path without them, so Rust's call is answered that way and consumes no read.
    pub lacks: Vec<String>,
    /// Sessions whose Claude Code journal moved its thinking floor where Python's did not
    /// (differences row 72).
    pub claude_floors: Mutex<Vec<J>>,
    /// Departure D43: the recording traces 0.4.1's legacy assembly ([`legacy_mode`]), which
    /// 0.4.2 dropped; see [`Recorded::ledger_departure`]. Set by [`Recorded::with_assembly`].
    pub legacy_trace: bool,
    /// Departure D43: the recording ran 0.4.1's tool list of each round ([`round_lists`]).
    pub round_lists: bool,
    /// The D43 allowances used ([`D43_OWNER_ALLOWANCES`]).
    pub departures: Mutex<std::collections::BTreeSet<&'static str>>,
    /// Every call answered so far, for [`Recorded::ledger_departure`].
    pub answered: Mutex<Vec<J>>,
    /// Sessions whose wire journal holds a correction control whose count differs from
    /// Python's (differences row 85).
    pub count_journals: Mutex<Vec<J>>,
    /// Answers a request's saved replies in one read, as Sylvia's own owner does. The recordings
    /// hold them one at a time, so by default they are asked for that way.
    pub replies_at_once: bool,
    /// The campaign work that gives way: a test presses a button through it.
    pub work: sylvia_store::work::CampaignWork,
}

impl Recorded {
    /// The `call` events of a recording.
    pub fn new(events: &[J]) -> Self {
        let reads = events.iter().filter(|event| event["event"] == "call").cloned().collect();
        Self::from_reads(reads)
    }

    /// The given reads, already the `call` rows, answered in order.
    pub fn from_reads(reads: Vec<J>) -> Self {
        DEPARTED_CASE.with(|departed| departed.set(false));
        Self {
            legacy_trace: false,
            round_lists: false,
            departures: Mutex::default(),
            reads: Mutex::new(reads),
            failures: Mutex::default(),
            fixed_timing: false,
            cancels: Mutex::default(),
            trail: Mutex::default(),
            actor: Mutex::default(),
            sessions_read: Mutex::default(),
            session_answers: Mutex::default(),
            lacks: Vec::new(),
            claude_floors: Mutex::default(),
            answered: Mutex::default(),
            count_journals: Mutex::default(),
            replies_at_once: false,
            work: sylvia_store::work::CampaignWork::default(),
        }
    }

    /// The same owner, answering a request's saved replies in one read.
    pub fn with_replies_at_once(mut self) -> Self {
        self.replies_at_once = true;
        self
    }

    /// The same owner, told the assembly 0.4.1 ran from the adapter's recorded environment
    /// (`__env__`) and the model's route (departure D43). Without it a trace compares exactly.
    pub fn with_assembly(mut self, adapter: &J, model: Option<&ModelInfo>) -> Self {
        self.legacy_trace = legacy_mode(adapter, model);
        self.round_lists = round_lists(adapter, model);
        let departed = self.departed();
        DEPARTED_CASE.with(|case| case.set(departed));
        self
    }

    /// The D43 allowances this replay used.
    pub fn departures(&self) -> std::collections::BTreeSet<&'static str> {
        self.departures.lock().unwrap().clone()
    }

    fn depart(&self, allowance: &'static str) {
        debug_assert!(D43_OWNER_ALLOWANCES.contains(&allowance));
        self.departures.lock().unwrap().insert(allowance);
    }

    /// The same owner, lacking the methods a recorded `owner_lacks` names.
    pub fn lacking(mut self, lacks: &J) -> Self {
        self.lacks =
            lacks.as_array().into_iter().flatten().filter_map(J::as_str).map(str::to_owned).collect();
        self
    }

    /// The stand-in owner had no `name`.
    fn lacks(&self, name: &str) -> bool {
        self.lacks.iter().any(|lacked| lacked == name)
    }

    /// The `call` events of a recording made on a fixed activity clock.
    pub fn with_fixed_timing(events: &[J]) -> Self {
        Self { fixed_timing: true, ..Self::new(events) }
    }

    pub fn next(&self, name: &str, args: J) -> J {
        self.next_read(name, args)["result"].clone()
    }

    /// The next recorded call, whole (its result, what it raised, its inner steps), checked
    /// against `name` and `args`.
    pub fn next_read(&self, name: &str, mut args: J) -> J {
        if std::env::var_os("AUDIT_RUST_CALLS").is_some() {
            // Each owner call Rust makes, as it makes it (with an append's message id).
            let detail = if name == "append_agent_message" { args[1].to_string() } else { String::new() };
            eprintln!("RUST CALL {name} {detail}");
        }
        if self.fixed_timing {
            zero_activity_durations(&mut args);
        }
        let mut reads = self.reads.lock().unwrap();
        let actor = self.actor.lock().unwrap().clone();
        let mine = |read: &J| actor.as_ref().is_none_or(|actor| read.get("actor") == Some(actor));
        // Differences row 56: the context ledger reads the saved session (`session_context`)
        // once before it plans each request; Python reads it lazily inside a plan, only when a
        // journal starts. The read is pure, so it is matched by its session: Rust's read takes
        // Python's next read of that session; with none pending, the session's last recorded
        // read answers it (its records are then unused); Python's repeated reads of a session
        // Rust has read are passed over.
        // Differences row 72 (#220): on Claude Code a fresh start reads each tool-call
        // exchange's saved native content to replay its thinking; Python never read it there. A
        // read Python did not make is answered as nothing saved, which is Python's state, so the
        // rest of the turn replays unchanged.
        if name == "provider_continuation" && args[2] == "claude_runtime" {
            let traced = reads
                .iter()
                .position(&mine)
                .is_some_and(|at| reads[at]["name"] == name && reads[at]["args"] == args);
            if !traced {
                return serde_json::json!({"name": name, "args": args, "result": null});
            }
        }
        // docs/rust-port/differences/button-goes-on-after-stop.md: a pressed action's response asks
        // for an unfinished turn before it, as a typed message's does, and the recording doesn't
        // hold that question. Right after the action's basis it is answered as none, which is the
        // state the recording goes on from, so the rest of the turn replays unchanged. This stands
        // in only until the recordings are next made: they will hold the question, and this answer
        // goes then.
        if name == "unresolved_session_interruption" {
            let traced = reads.iter().position(&mine).is_some_and(|at| reads[at]["name"] == name);
            let after_basis =
                self.trail.lock().unwrap().last().is_some_and(|last| last == "player_action_response_basis");
            if !traced && after_basis {
                return serde_json::json!({"name": name, "args": args, "result": null});
            }
        }
        let session_read = |read: &J| read["name"] == "session_context";
        if name == "session_context" {
            let pending =
                reads.iter().position(|read| mine(read) && session_read(read) && read["args"] == args);
            let next = reads.iter().position(&mine);
            if let Some(at) = pending.filter(|_| pending != next) {
                let read = reads.remove(at);
                self.sessions_read.lock().unwrap().push(args.clone());
                self.session_answers.lock().unwrap().push((args.clone(), read.clone()));
                self.trail.lock().unwrap().push(name.to_owned());
                return read;
            }
            if pending.is_none() {
                let answers = self.session_answers.lock().unwrap();
                if let Some((_, read)) = answers.iter().rev().find(|(session, _)| *session == args) {
                    self.trail.lock().unwrap().push(name.to_owned());
                    return read.clone();
                }
            }
            self.sessions_read.lock().unwrap().push(args.clone());
        } else {
            let read_already = self.sessions_read.lock().unwrap().clone();
            while let Some(at) = reads.iter().position(&mine) {
                if session_read(&reads[at]) && read_already.contains(&reads[at]["args"]) {
                    reads.remove(at);
                } else {
                    break;
                }
            }
        }
        let python_next = reads.iter().find(|read| mine(read)).map(|read| read["name"].clone());
        if self.departed() && python_next.as_ref().and_then(J::as_str) != Some(name) {
            if let Some(read) = self.ledger_departure(name, &args, &reads) {
                return read;
            }
        }
        let position = match &actor {
            // The caller's own next call.
            Some(actor) => reads.iter().position(|read| read.get("actor") == Some(actor)),
            None => (!reads.is_empty()).then_some(0),
        };
        let Some(position) = position else {
            panic!("Rust made an extra call: {name} {args} (caller {actor:?})")
        };
        let mut read = reads.remove(position);
        // docs/rust-port/differences/replies-stay-quick.md: a chat recorded as read twice in a row is read
        // once now, and the later recorded answer is the one that counts.
        while name == "session_context" && read.get("callbacks").is_none() {
            let again = reads.iter().position(&mine);
            let Some(at) = again.filter(|at| session_read(&reads[*at]) && reads[*at]["args"] == args) else {
                break;
            };
            read = reads.remove(at);
        }
        self.answered.lock().unwrap().push(read.clone());
        if read["name"] == "session_context" {
            self.session_answers.lock().unwrap().push((read["args"].clone(), read.clone()));
        }
        // A different call would be answered with another call's result: stop here.
        let trail = self.trail.lock().unwrap().clone();
        assert_eq!(
            read["name"].as_str(),
            Some(name),
            "Rust's next call differs from Python's after {} calls (last: {:?}); Rust's arguments {args}",
            trail.len(),
            // `AUDIT_FULL_TRAIL=1` shows every call answered so far.
            &trail[if std::env::var_os("AUDIT_FULL_TRAIL").is_some() {
                0
            } else {
                trail.len().saturating_sub(4)
            }..]
        );
        self.trail.lock().unwrap().push(name.to_owned());
        let mut recorded = read["args"].as_array().cloned().unwrap_or_default();
        recorded.extend(read["kwargs"].as_object().into_iter().flat_map(|kwargs| kwargs.values().cloned()));
        if name == "append_agent_message" {
            self.round_list_departure(&args, &mut recorded);
            self.claude_floor_departure(&args, &mut recorded);
            self.mistake_count_departure(&args, &mut recorded);
            builder_pause_departure(&args, &mut recorded);
        }
        // The tracer's `__class__` markers are its own metadata; the values are compared.
        if read["name"].as_str() != Some(name)
            || json_difference(
                &without_mistake_counts(&unmarked(&args)),
                &without_mistake_counts(&unmarked(&J::Array(recorded.clone()))),
            )
            .is_some()
        {
            self.failures.lock().unwrap().push(format!(
                "call differs: Python {}({}), Rust {name}({args})",
                read["name"],
                J::Array(recorded)
            ));
        }
        drop(reads);
        // The `cancel` handles Python's owner invoked during this call.
        if let Some(callbacks) = read.get("callbacks").and_then(J::as_array) {
            let cancels = self.cancels.lock().unwrap().clone();
            for number in callbacks {
                let index = usize::try_from(number.as_u64().unwrap() - 1).unwrap();
                (cancels.get(index).expect("the owner invoked a handle Rust's loop never gave it"))();
            }
        }
        read
    }

    /// Departure D43: GM play always assembles its request through the context ledger, while a
    /// legacy trace records 0.4.1's legacy assembly, which made none of the ledger's own calls
    /// (such a trace replays on the `stable` list, which needs the fewest; see
    /// [`traced_environment`]).
    /// Where Rust makes one 0.4.1's next call is not, it is answered without taking 0.4.1's:
    /// a pure read gets 0.4.1's answer to the same read anywhere in the trace (an accepted
    /// Campaign Plan 0.4.1 never read is unavailable, as 0.4.1's owner refuses it, and the
    /// Campaign File's note options are none); the fixed
    /// list's whole catalog (`catalog(campaign, true)`) gets the catalog 0.4.1 read for that
    /// campaign (its round's tools), or none; the fixed list's audits (its catalog listing, and
    /// its refusal of a tool it cannot call) and the journal's record of each request are
    /// accepted. The requests themselves are not compared for such a trace.
    fn ledger_departure(&self, name: &str, args: &J, reads: &[J]) -> Option<J> {
        let (allowance, read) = self.ledger_answer(name, args, reads)?;
        self.depart(allowance);
        Some(read)
    }

    fn ledger_answer(&self, name: &str, args: &J, reads: &[J]) -> Option<(&'static str, J)> {
        let answered = self.answered.lock().unwrap();
        let reply = |result: J| Some(serde_json::json!({"name": name, "args": args, "result": result}));
        let read = match name {
            "catalog" if args[1] == true => {
                let campaign = &args[0];
                let python = answered.iter().rev().chain(reads.iter()).find(|read| {
                    read["name"] == "catalog" && read["args"][0] == *campaign && read.get("raised").is_none()
                });
                reply(python.map_or_else(|| serde_json::json!([]), |read| read["result"].clone()))
                    .map(|read| ("whole-catalog read", read))
            }
            "append_agent_message"
                if ["gm_wire_journal", "gm_native_records"]
                    .contains(&args[3]["kind"].as_str().unwrap_or("")) =>
            {
                reply(serde_json::json!({"session_id": args[0], "sequence": 1, "message_id": args[1],
                                         "kind": args[2], "content": args[3]}))
                .map(|read| ("ledger journal write", read))
            }
            // The ledger reads the request's history instead, as for an owner without the read.
            "session_context" if !reads.iter().any(|read| read["name"] == "session_context") => Some((
                "ledger session read",
                serde_json::json!({"name": name, "args": args, "result": null,
                    "raised": {"code": "internal_error", "message": "no session_context"}}),
            )),
            "record_admin_full_audit"
                if args[0]["kind"] == "gm_fixed_tool_refusal"
                    || args[0]["purpose"] == "fixed_session_catalog" =>
            {
                reply(J::Null).map(|read| ("fixed-list audit", read))
            }
            _ if PURE_READS.contains(&name) => {
                let python = answered
                    .iter()
                    .rev()
                    .chain(reads.iter())
                    .find(|read| read["name"] == name && read["args"] == *args)
                    .cloned();
                python
                    .or_else(|| match name {
                        "accepted_campaign_plan" => Some(serde_json::json!({"name": name, "args": args,
                        "result": null, "raised": {"code": "command_rejected",
                        "message": "Accepted Campaign Plan is unavailable"}})),
                        "campaign_narrative_options" => reply(serde_json::json!({})),
                        _ => None,
                    })
                    .map(|read| ("repeated pure read", read))
            }
            _ => None,
        };
        read
    }

    /// The next call's result, or the refusal Python's call raised.
    pub fn next_result(&self, name: &str, args: J) -> CodedResult<J> {
        let read = self.next_read(name, args);
        let (result, raised) = (read["result"].clone(), read.get("raised").cloned());
        match raised {
            Some(raised) => Err(sylvia_base::CodedError::new(
                raised["code"].as_str().unwrap_or("internal_error"),
                raised["message"].as_str().unwrap_or(""),
            )
            .with_error_type("CommandRejected")),
            None => Ok(result),
        }
    }

    /// Departure D43: the recording traces a request assembly 0.4.2 dropped (the legacy
    /// assembly, or the tool list of each round).
    pub fn departed(&self) -> bool {
        self.legacy_trace || self.round_lists
    }

    /// Departure D43: a journal of a request sent with the tool list of each round is not
    /// 0.4.2's, which sends one list (its tools, its callable-tools record and the chain of
    /// heads from them); Rust's journal is taken into 0.4.1's record.
    fn round_list_departure(&self, args: &J, recorded: &mut [J]) {
        let (ours, theirs) = (&args[3], recorded.get(3).cloned().unwrap_or(J::Null));
        if self.round_lists && ours["kind"] == "gm_wire_journal" && theirs["kind"] == "gm_wire_journal" {
            self.depart("round-list journal");
            recorded[1] = args[1].clone();
            recorded[3] = ours.clone();
        }
    }

    /// Differences row 72 (#220): Python's ledger never moved a Claude Code journal's thinking
    /// floor; Rust's does when a journal record holds a Claude Code exchange with saved native
    /// content (a new generation, a changed prefix or tool set), and that session's later
    /// records carry the moved floor. Only then is Rust's floor taken into Python's record.
    /// Rust's native records also carry `records_text` and `answer_text`.
    fn claude_floor_departure(&self, args: &J, recorded: &mut [J]) {
        let (ours, theirs) = (&args[3], recorded.get(3).cloned().unwrap_or(J::Null));
        if ours["kind"] == "gm_native_records" && theirs["kind"] == "gm_native_records" {
            // Rust also saves the records and answer in Claude Code's key order; Python's
            // record is taken to hold them when they are its own values.
            for (key, text) in [("records", "records_text"), ("answer", "answer_text")] {
                let ordered = ours[text].as_str().and_then(|text| serde_json::from_str::<J>(text).ok());
                if theirs.get(text).is_none() && ordered.is_some_and(|ordered| ordered == theirs[key]) {
                    recorded[3][text] = ours[text].clone();
                }
            }
            return;
        }
        if ours["kind"] != "gm_wire_journal" || theirs["kind"] != "gm_wire_journal" {
            return;
        }
        let python_floor_unmoved =
            theirs["thinking_floor"] == 0 && theirs.get("thinking_strip").is_none_or(J::is_null);
        if !python_floor_unmoved || ours["thinking_floor"] == theirs["thinking_floor"] {
            return;
        }
        let session = args[0].clone();
        let mut flagged = self.claude_floors.lock().unwrap();
        let claude_exchange =
            ours["entries"].as_array().into_iter().flatten().any(|entry| {
                entry["m"]["_native_reference"]["requirement"]["provider_id"] == "claude_runtime"
            });
        if !(claude_exchange && ours["thinking_strip"].is_string()) && !flagged.contains(&session) {
            return;
        }
        if !flagged.contains(&session) {
            flagged.push(session);
        }
        recorded[3]["thinking_floor"] = ours["thinking_floor"].clone();
        if let Some(strip) = ours.get("thinking_strip") {
            recorded[3]["thinking_strip"] = strip.clone();
        }
    }

    /// Differences row 85 (#789 G12): once a session's wire journal holds a correction control
    /// whose count differs from Python's, that entry's hash, the record's byte totals and the
    /// chain of heads from it on follow from Rust's text, so they are taken into Python's
    /// record; the text itself is compared without the count ([`without_mistake_counts`]).
    fn mistake_count_departure(&self, args: &J, recorded: &mut [J]) {
        let (ours, theirs) = (&args[3], recorded.get(3).cloned().unwrap_or(J::Null));
        if ours["kind"] != "gm_wire_journal" || theirs["kind"] != "gm_wire_journal" {
            return;
        }
        let session = args[0].clone();
        let mut flagged = self.count_journals.lock().unwrap();
        let (our_entries, their_entries) = (
            ours["entries"].as_array().cloned().unwrap_or_default(),
            theirs["entries"].as_array().cloned().unwrap_or_default(),
        );
        for (at, (our, their)) in our_entries.iter().zip(&their_entries).enumerate() {
            let correction = their["l"].as_str().is_some_and(|label| label.contains("CORRECTION"));
            if correction
                && our["m"] != their["m"]
                && without_mistake_counts(&our["m"]) == without_mistake_counts(&their["m"])
            {
                recorded[3]["entries"][at]["h"] = our["h"].clone();
                if !flagged.contains(&session) {
                    flagged.push(session.clone());
                }
            }
        }
        if flagged.contains(&session) {
            for key in ["head", "previous_head", "keyframe_bytes", "update_bytes"] {
                if let Some(value) = ours.get(key) {
                    recorded[3][key] = value.clone();
                }
            }
        }
    }

    /// The next call's answer, or the refusal Python's owner raised, rebuilt in its class.
    pub fn outcome(&self, name: &str, args: J) -> Result<J, AuthorityFailure> {
        let read = self.next_read(name, args);
        match read.get("raised") {
            Some(raised) => Err(recorded_failure(raised)),
            None => Ok(read["result"].clone()),
        }
    }

    /// Every recorded call was made, and each as Python made it.
    pub fn check(&self, name: &str) {
        let failures = self.failures.lock().unwrap().clone();
        assert!(failures.is_empty(), "{name}: {}", failures.join("\n"));
        // Differences row 56: Python's later reads of a session Rust has already read are passed
        // over, the last ones too.
        let read_already = self.sessions_read.lock().unwrap().clone();
        let left: Vec<J> = self
            .reads
            .lock()
            .unwrap()
            .iter()
            .filter(|read| !(read["name"] == "session_context" && read_already.contains(&read["args"])))
            .cloned()
            .collect();
        assert!(left.is_empty(), "{name}: Rust made fewer calls than Python; next {}", left[0]);
    }
}

/// `value` without the tracer's `__class__` markers.
pub fn unmarked(value: &J) -> J {
    match value {
        J::Object(map) => J::Object(
            map.iter()
                .filter(|(key, _)| *key != "__class__")
                .map(|(key, item)| (key.clone(), unmarked(item)))
                .collect(),
        ),
        J::Array(items) => J::Array(items.iter().map(unmarked).collect()),
        other => other.clone(),
    }
}

/// Departure D42: a Builder turn the provider's pause limit stopped records
/// `reason_code: "provider_paused"`, so the page can ask whether to keep going; the 0.4.1 record
/// had no reason. Only that missing reason is taken from Rust's record.
fn builder_pause_departure(args: &J, recorded: &mut [J]) {
    let (ours, theirs) = (&args[3], recorded.get(3).cloned().unwrap_or(J::Null));
    if ours["kind"] == "builder_attempt_terminal"
        && theirs["kind"] == "builder_attempt_terminal"
        && ours["reason_code"] == "provider_paused"
        && theirs.get("reason_code").is_none()
    {
        recorded[3]["reason_code"] = ours["reason_code"].clone();
    }
}

/// Differences row 85 (#789 G12): Python counted each kind of correction on its own, up to 3 or
/// 5 of each, where Rust counts one run of mistakes, corrects it twice and then asks the player,
/// and a refusal that only delivered a mechanic's definition is no mistake. So recordings are
/// compared without the count: a control's "This is correction N of M." sentence, an evidence
/// payload's `correction_attempt` and `max_corrections` (a wire journal's hashes and byte totals
/// are taken from Rust's record by `mistake_count_departure`). The counts Rust
/// gives are pinned by `narration_vectors`, `tool_batch_vectors` and `turn_mistakes`; a recorded
/// turn the one count ends sooner or lets run on is listed as superseded where it is replayed.
pub fn without_mistake_counts(value: &J) -> J {
    match value {
        J::String(text) => J::String(without_count_sentences(text)),
        J::Array(items) => J::Array(items.iter().map(without_mistake_counts).collect()),
        J::Object(map) => J::Object(
            map.iter()
                .filter(|(key, _)| !matches!(key.as_str(), "correction_attempt" | "max_corrections"))
                .map(|(key, item)| (key.clone(), without_mistake_counts(item)))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// A controls read, compared as the bounded read gives it: wherever a
/// `read_action_sequence_controls` result is recorded (an object, or the JSON text of a tool
/// result), it is parsed, so its text format doesn't matter, and on the recorded side (`reduce`)
/// each panel is reduced to its selectable items as Rust's read gives them.
pub fn controls_reads(value: &J, reduce: bool) -> J {
    // Keys sorted, as the tool result's text gives them, whichever side built the value.
    fn sorted(value: J) -> J {
        match value {
            J::Object(map) => {
                let mut pairs: Vec<(String, J)> =
                    map.into_iter().map(|(key, item)| (key, sorted(item))).collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                J::Object(pairs.into_iter().collect())
            }
            J::Array(items) => J::Array(items.into_iter().map(sorted).collect()),
            other => other,
        }
    }
    let reduced = |mut read: J| {
        if reduce {
            if let Some(surfaces) = read["surfaces"].as_array() {
                let surfaces = surfaces.iter().map(sylvia_agent::stateless_mcp::selectable_surface).collect();
                read["surfaces"] = J::Array(surfaces);
            }
        }
        sorted(read)
    };
    match value {
        J::String(text) if text.contains("\"action_sequence_controls\"") => {
            match serde_json::from_str::<J>(text) {
                Ok(read) if read["kind"] == "action_sequence_controls" => {
                    serde_json::json!({"$controls_read": reduced(read)})
                }
                _ => value.clone(),
            }
        }
        J::Array(items) => J::Array(items.iter().map(|item| controls_reads(item, reduce)).collect()),
        J::Object(map) if map.get("kind").and_then(J::as_str) == Some("action_sequence_controls") => {
            reduced(value.clone())
        }
        J::Object(map) => {
            J::Object(map.iter().map(|(key, item)| (key.clone(), controls_reads(item, reduce))).collect())
        }
        other => other.clone(),
    }
}

/// The held-prose control while the declared action is pending now tells the GM to update the
/// Campaign File when the Ruleset refused the action or its next step is the player's, where the
/// 0.4.1 recordings told it not to update the Campaign File first.
const PENDING_INTENT_NOW: &str = concat!(
    "If the Ruleset refused it, or its next step needs the player's decision or Reaction, update the ",
    "Campaign File instead to narrate that and stop for the player. Do not ask the player to declare ",
    "it again or choose a replacement action."
);
const PENDING_INTENT_BEFORE: &str = concat!(
    "Do not ask the player to declare it again, choose a replacement action, end the turn, or update ",
    "the Campaign File first."
);

/// Departure D43: GM play always sends one tool list, so a tool it cannot call is refused as
/// not callable at this step, where 0.4.1's legacy assembly said it was absent from the request.
const ONE_LIST_REFUSAL: &str = "This provider tool cannot be called at this step.";
const ABSENT_REFUSAL: &str = "This provider tool is absent from the current request and cannot be called.";

/// The two controls that continue after an action the player pressed say how to address the player,
/// as the GM's own instructions do; the 0.4.1 recordings have them without that sentence. Each is
/// named with the words around it, so the sentence missing or standing anywhere else still differs.
const ADDRESSED: [(&str, &str); 2] = [
    (
        "narrate only the admitted in-world outcome. Address the player as \"you.\" Do not mention",
        "narrate only the admitted in-world outcome. Do not mention",
    ),
    (
        "current Ruleset decision boundary. Address the player as \"you.\"\n",
        "current Ruleset decision boundary.\n",
    ),
];

/// `value` with those two controls in their 0.4.1 wording.
pub fn without_address(value: &J) -> J {
    match value {
        J::String(text) => {
            J::String(ADDRESSED.iter().fold(text.clone(), |text, (now, before)| text.replace(now, before)))
        }
        J::Array(items) => J::Array(items.iter().map(without_address).collect()),
        J::Object(map) => {
            J::Object(map.iter().map(|(key, item)| (key.clone(), without_address(item))).collect())
        }
        other => other.clone(),
    }
}

/// A recorded value as compared with the 0.4.1 recordings: without the mistake counts and with
/// the held-prose control's, the unavailable-tool refusal's and the continuing controls' 0.4.1
/// wording.
pub fn departed(value: &J) -> J {
    fn reworded(value: &J) -> J {
        match value {
            J::String(text) => J::String(
                text.replace(PENDING_INTENT_NOW, PENDING_INTENT_BEFORE)
                    .replace(ONE_LIST_REFUSAL, ABSENT_REFUSAL),
            ),
            J::Array(items) => J::Array(items.iter().map(reworded).collect()),
            J::Object(map) => {
                J::Object(map.iter().map(|(key, item)| (key.clone(), reworded(item))).collect())
            }
            other => other.clone(),
        }
    }
    reworded(&without_address(&without_mistake_counts(value)))
}

/// `text` without its "This is (empty-completion )correction N of M." sentences.
fn without_count_sentences(text: &str) -> String {
    let mut rest = text;
    let mut kept = String::with_capacity(text.len());
    while let Some(at) = rest.find("This is ") {
        let tail = &rest[at + "This is ".len()..];
        let tail = tail.strip_prefix("empty-completion ").unwrap_or(tail);
        let sentence = tail.strip_prefix("correction ").and_then(|tail| {
            let (_, tail) = digits(tail)?;
            let (_, tail) = digits(tail.strip_prefix(" of ")?)?;
            tail.strip_prefix('.')
        });
        match sentence {
            Some(after) => {
                kept.push_str(rest[..at].strip_suffix(' ').unwrap_or(&rest[..at]));
                rest = after;
            }
            None => {
                kept.push_str(&rest[..at + "This is ".len()]);
                rest = &rest[at + "This is ".len()..];
            }
        }
    }
    kept.push_str(rest);
    kept
}

/// The leading digits of `text`, and what follows them.
fn digits(text: &str) -> Option<(&str, &str)> {
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// `elapsed_ms` and `quiet_ms` set to 0 in every `activity_timing` inside `value`.
fn zero_activity_durations(value: &mut J) {
    match value {
        J::Object(object) => {
            for (key, item) in object.iter_mut() {
                if key == "activity_timing" {
                    if let J::Object(timing) = item {
                        for duration in ["elapsed_ms", "quiet_ms"] {
                            if let Some(slot) = timing.get_mut(duration) {
                                *slot = J::from(0);
                            }
                        }
                    }
                } else {
                    zero_activity_durations(item);
                }
            }
        }
        J::Array(items) => items.iter_mut().for_each(zero_activity_durations),
        _ => {}
    }
}

/// A session-loop owner call no recorded phase makes.
fn loop_call<'a, T: Send + 'a>(name: &'static str) -> BoxFuture<'a, Result<T, AuthorityFailure>> {
    Box::pin(async move { panic!("no recorded phase reaches the session loop's {name}") })
}

/// The owner's Retry stream, answering the narrator's emissions from the recorded ones.
struct RetryStreamReplay {
    emits: std::collections::VecDeque<J>,
}

impl sylvia_agent::session_loop::campaign::NarrationStream for RetryStreamReplay {
    fn emit<'a>(
        &'a mut self,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<Vec<JsonMap>>,
    ) -> BoxFuture<'a, CodedResult<()>> {
        let step = self.emits.pop_front().expect("Rust's narrator emitted more than Python's");
        assert_eq!(step["channel"], channel.as_str(), "the emitted channel");
        assert_eq!(step["token"], token, "the emitted token");
        let blocks = response_blocks.map(|blocks| J::Array(blocks.into_iter().map(J::Object).collect()));
        assert_eq!(step["response_blocks"], blocks.unwrap_or(J::Null), "the emitted response blocks");
        let outcome = match step.get("raised") {
            Some(raised) => Err(sylvia_base::CodedError::new(
                raised["code"].as_str().unwrap_or("internal_error"),
                raised["message"].as_str().unwrap_or(""),
            )
            .with_error_type("CommandRejected")),
            None => Ok(()),
        };
        Box::pin(async move { outcome })
    }
}

/// A session failure's Python class and message.
pub fn session_failure_fields(error: &sylvia_agent::session_loop::SessionFailure) -> J {
    use sylvia_agent::provider_turn::TurnFailure;
    use sylvia_agent::session_loop::SessionFailure;
    match error {
        SessionFailure::Turn(TurnFailure::Coded(error)) => serde_json::json!({
            "class": error.error_type.unwrap_or("CommandRejected"), "message": error.message,
        }),
        SessionFailure::Turn(TurnFailure::Provider(error)) => serde_json::json!({
            "class": error.kind.class_name(), "message": error.message,
        }),
        SessionFailure::AgentLoop { message, .. } => {
            serde_json::json!({"class": "AgentLoopError", "message": message})
        }
    }
}

/// A recorded `RetryNarrationInput`.
pub fn retry_input(value: &J) -> sylvia_domain::authority::RetryNarrationInput {
    sylvia_domain::authority::RetryNarrationInput {
        campaign_id: value["campaign_id"].as_str().unwrap().to_owned(),
        interruption_id: value["interruption_id"].as_str().unwrap().to_owned(),
        retry_id: value["retry_id"].as_str().unwrap().to_owned(),
        failed_attempt_id: value["failed_attempt_id"].as_str().unwrap().to_owned(),
        canonical_high_water: value["canonical_high_water"].as_i64().unwrap(),
        turn_id: value["turn_id"].as_str().unwrap().to_owned(),
        action_receipt: (!value["action_receipt"].is_null())
            .then(|| replay::action_receipt(&value["action_receipt"])),
    }
}

/// A recorded `ManualRetryResult`.
pub fn manual_retry_result(value: &J) -> sylvia_domain::authority::ManualRetryResult {
    sylvia_domain::authority::ManualRetryResult {
        input: retry_input(&value["input"]),
        canonical: value["canonical"].as_array().unwrap().iter().map(canonical_event).collect(),
        replayed: value["replayed"].as_bool().unwrap(),
    }
}

/// A recorded `PlayerProjection`.
pub fn player_projection(value: &J) -> sylvia_domain::authority::PlayerProjection {
    sylvia_domain::authority::PlayerProjection {
        kind: sylvia_domain::authority::PlayerProjectionKind::parse(value["kind"].as_str().unwrap()).unwrap(),
        sequence: value["sequence"].as_i64(),
        text: opt(&value["text"]),
        safe_payload: value["safe_payload"].as_object().cloned().unwrap_or_default(),
        collapsed_by_default: value["collapsed_by_default"].as_bool().unwrap_or(false),
        provisional: value["provisional"].as_bool().unwrap_or(false),
        action_id: opt(&value["action_id"]),
        attempt_id: opt(&value["attempt_id"]),
    }
}

/// A recorded `NarrationInterruption`.
pub fn interruption(value: &J) -> NarrationInterruption {
    NarrationInterruption {
        campaign_id: value["campaign_id"].as_str().unwrap().to_owned(),
        interruption_id: value["interruption_id"].as_str().unwrap().to_owned(),
        turn_id: value["turn_id"].as_str().unwrap().to_owned(),
        last_action_id: opt(&value["last_action_id"]),
        failed_attempt_id: value["failed_attempt_id"].as_str().unwrap().to_owned(),
        retryable: value["retryable"].as_bool().unwrap(),
        resolving_retry_id: opt(&value["resolving_retry_id"]),
        resolved_sequence: value["resolved_sequence"].as_i64(),
    }
}

/// Settled response blocks as the recordings hold them: saved NPC lines now also keep their
/// speaker's identity, so the player's story can relabel them when the speaker becomes known,
/// and the recordings have no `speaker_id` there.
pub fn without_speaker_ids(blocks: &J) -> J {
    match blocks {
        J::Array(items) => J::Array(
            items
                .iter()
                .map(|block| match block {
                    J::Object(fields) => J::Object(
                        fields
                            .iter()
                            .filter(|(key, _)| *key != "speaker_id")
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect(),
                    ),
                    other => other.clone(),
                })
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `plain(event)` for a `CanonicalEvent`.
pub fn canonical_event_json(event: &CanonicalEvent) -> J {
    serde_json::json!({
        "sequence": event.sequence,
        "event_type": event.event_type.as_str(),
        "turn_id": event.turn_id,
        "action_id": event.action_id,
        "safe_payload": event.safe_payload,
        "visibility": event.visibility.as_str(),
        "attempt_id": event.attempt_id,
        "attempt_ordinal": event.attempt_ordinal,
    })
}

/// A recorded `with owner.agent_session_work(...) as context` (or the Builder's): the context
/// it yielded, holding nothing.
fn held_work(value: &J) -> HeldWork {
    HeldWork { context: session_context(value), work: Box::new(()) }
}

pub fn ready<'a, T: Send + 'a>(value: T) -> BoxFuture<'a, CodedResult<T>> {
    Box::pin(async move { Ok(value) })
}

impl OpeningReads for Recorded {
    fn session_context<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionContext>> {
        if self.lacks("session_context") {
            // Python's ledger reads the request's history instead.
            return Box::pin(async {
                Err(sylvia_base::CodedError::new("internal_error", "no session_context"))
            });
        }
        let result = self.next_result("session_context", serde_json::json!([session_id]));
        // A test's stand-in owner may answer `None`: Python's caller then fails on `.messages`
        // (an `AttributeError` the ledger's read catches, falling back to the request's history).
        Box::pin(async move {
            result.and_then(|value| match value {
                J::Null => Err(sylvia_base::CodedError::new(
                    "internal_error",
                    "'NoneType' object has no attribute 'messages'",
                )),
                value => Ok(session_context(&value)),
            })
        })
    }
    /// The chat to its end, so a turn reads the ledger's saved records only when it uses them.
    fn last_message_sequence<'a>(&'a self, _session_id: &'a str) -> BoxFuture<'a, CodedResult<Option<i64>>> {
        ready(Some(i64::MAX))
    }
    fn model_context_owner<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>> {
        ready(self.next("model_context_owner", serde_json::json!([campaign_id])).as_object().cloned())
    }
    fn player_action_context<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        ready(maps(&self.next("player_action_context", serde_json::json!([campaign_id]))))
    }
    fn player_action_response_context<'a>(
        &'a self,
        campaign_id: &'a str,
        response: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        ready(maps(&self.next("player_action_response_context", serde_json::json!([campaign_id, response]))))
    }
    fn action_sequence_response_results<'a>(
        &'a self,
        session_id: &'a str,
        basis_message_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>> {
        ready(maps(
            &self.next("action_sequence_response_results", serde_json::json!([session_id, basis_message_id])),
        ))
    }
    fn canonical_replay<'a>(
        &'a self,
        campaign_id: &'a str,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, CodedResult<CanonicalReplay>> {
        let result = self.next("canonical_replay", serde_json::json!([campaign_id, acknowledged_sequence]));
        // The GM turn reads only the canonical events; a recording with provisional projections
        // would need them built too.
        assert!(
            result["provisional"].as_array().is_none_or(Vec::is_empty),
            "a recorded replay has provisional projections the test owner does not build"
        );
        ready(CanonicalReplay {
            canonical: result["canonical"]
                .as_array()
                .map(|events| events.iter().map(canonical_event).collect())
                .unwrap_or_default(),
            provisional: Vec::new(),
            // A test's stand-in owner may answer only `canonical`, the one field Python's turn
            // reads (a read of another would have raised in Python).
            high_water: result["high_water"].as_i64().unwrap_or_default(),
        })
    }
    fn ruleset_gm_operating_guide<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<String>>> {
        ready(opt(&self.next("ruleset_gm_operating_guide", serde_json::json!([campaign_id]))))
    }
    fn model_context_snapshot<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignDisplaySnapshot, Option<ModelDecisionBoundary>)>> {
        let result = self.next("model_context_snapshot", serde_json::json!([campaign_id]));
        let private = (!result[1].is_null()).then(|| boundary(&result[1]));
        ready((display_snapshot(&result[0]), private))
    }
    fn campaign_knowledge_catalog<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        ready(map(&self.next("campaign_knowledge_catalog", serde_json::json!([session_id]))))
    }
    fn package_text_file<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
        path: &'a str,
        _maximum_bytes: i64,
    ) -> BoxFuture<'a, CodedResult<String>> {
        // Python passes the default `maximum_bytes`, so it is not among the recorded arguments.
        let result = self.next("package_text_file", serde_json::json!([package_id, version, sha256, path]));
        ready(result.as_str().unwrap().to_owned())
    }
    fn snapshot<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignSnapshot>> {
        ready(snapshot(&self.next("snapshot", serde_json::json!([campaign_id]))))
    }
    fn campaign_construction_basis<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<CampaignConstructionBasis>> {
        // A campaign created directly (not through construction) has none: Python's refusal.
        let result = self.next_result("campaign_construction_basis", serde_json::json!([campaign_id]));
        Box::pin(async move { result.map(|value| construction_basis(&value)) })
    }
}

impl TurnOwner for Recorded {
    fn model_decision_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>> {
        let result = self.next("model_decision_boundary", serde_json::json!([campaign_id]));
        ready((!result.is_null()).then(|| boundary(&result)))
    }
    fn campaign_preparation_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>> {
        let result = self.next("campaign_preparation_boundary", serde_json::json!([campaign_id]));
        ready((!result.is_null()).then(|| boundary(&result)))
    }
    fn current_package_lock<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<PackageLockRecord>> {
        ready(lock_record(&self.next("current_package_lock", serde_json::json!([campaign_id]))))
    }
    fn record_admin_full_audit(&self, payload: JsonMap) -> CodedResult<()> {
        if self.lacks("record_admin_full_audit") {
            return Ok(()); // Python records nothing for an owner without the recorder.
        }
        let result = self.next("record_admin_full_audit", serde_json::json!([payload]));
        assert!(result.is_null(), "the recorder returns None");
        Ok(())
    }
    fn record_mechanics_diagnostic(&self, diagnostic: JsonMap) -> CodedResult<()> {
        if self.lacks("record_mechanics_diagnostic") {
            return Ok(()); // Python records nothing for an owner without the recorder.
        }
        // Python passes the fields as keywords; the payload adds its two constant keys.
        assert_eq!(diagnostic["kind"], "mechanics_rejection");
        assert_eq!(diagnostic["privacy"], "safe_metadata_only");
        let fields: Vec<J> = diagnostic
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "kind" | "privacy"))
            .map(|(_, v)| v.clone())
            .collect();
        let result = self.next("record_mechanics_diagnostic", J::Array(fields));
        assert!(result.is_null(), "the recorder returns None");
        Ok(())
    }
    fn campaign_panels<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        let result = self.next_result("campaign_panels", serde_json::json!([campaign_id]));
        Box::pin(async move { result.map(|value| map(&value)) })
    }
    fn action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a J>,
    ) -> BoxFuture<'a, Result<Option<JsonMap>, AuthorityFailure>> {
        let result = self.next_result("action_sequence", serde_json::json!([session_id, sequence_id]));
        Box::pin(async move {
            Ok(match result? {
                J::Null => None,
                value => Some(map(&value)),
            })
        })
    }
    fn compose_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ComposeRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        // Python passes every argument by keyword, in this order.
        let result = self.next_result(
            "_compose_action_sequence_from_agent",
            serde_json::json!([
                request.campaign_id,
                request.session_id,
                request.sequence_id,
                request.expected_revision,
                request.expected_version,
                request.steps
            ]),
        );
        Box::pin(async move { Ok(map(&result?)) })
    }
    fn execute_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ExecuteRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        // Python passes every argument by keyword, in this order.
        let result = self.next_result(
            "_execute_action_sequence_from_agent",
            serde_json::json!([
                request.campaign_id,
                request.session_id,
                request.sequence_id,
                request.expected_version,
                request.confirmation
            ]),
        );
        Box::pin(async move { Ok(map(&result?)) })
    }
    fn provider_continuation<'a>(
        &'a self,
        session_id: &'a str,
        response_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<J>>> {
        let result = self.next(
            "provider_continuation",
            serde_json::json!([session_id, response_id, provider_id, model_id]),
        );
        ready((!result.is_null()).then_some(result))
    }
    fn provider_continuations<'a>(
        &'a self,
        session_id: &'a str,
        response_ids: &'a [String],
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<SavedReplies>>> {
        if !self.replies_at_once {
            return ready(None);
        }
        let mut saved = SavedReplies::new();
        let kwargs = serde_json::json!({"provider_id": provider_id, "model_id": model_id});
        self.reads.lock().unwrap().retain(|read| {
            let asked = |id: &&String| {
                read["name"] == "provider_continuation"
                    && read["args"] == serde_json::json!([session_id, id])
                    && read["kwargs"] == kwargs
            };
            let Some(id) = response_ids.iter().find(asked) else { return true };
            if !read["result"].is_null() {
                saved.insert(id.clone(), Ok(std::sync::Arc::new(read["result"].clone())));
            }
            false
        });
        self.trail.lock().unwrap().push("provider_continuations".into());
        ready(Some(saved))
    }
    fn package_record<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
    ) -> BoxFuture<'a, CodedResult<JsonMap>> {
        let result = self.next_result("package_record", serde_json::json!([package_id, version, sha256]));
        Box::pin(async move { result.map(|value| map(&value)) })
    }
    fn package_lock_lineage<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<PackageLockRecord>>> {
        let result = self.next("package_lock_lineage", serde_json::json!([campaign_id]));
        ready(result.as_array().unwrap().iter().map(lock_record).collect())
    }
    fn append_yielding_message<'a>(
        &'a self,
        _leave: sylvia_store::work::SaveLeave,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>> {
        self.append_agent_message(session_id, message_id, SessionMessageKind::Evidence, content)
    }
    fn append_agent_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>> {
        if self.lacks("append_agent_message") {
            // Python journals nothing for an owner that cannot append (`persistent` is false).
            let message = serde_json::json!({"session_id": session_id, "sequence": 1, "message_id": message_id,
                                             "kind": kind.as_str(), "content": content});
            return ready(session_message(&message));
        }
        let result = self.next(
            "append_agent_message",
            serde_json::json!([session_id, message_id, kind.as_str(), content]),
        );
        ready(session_message(&result))
    }
    fn catalog<'a>(
        &'a self,
        campaign_id: &'a str,
        include_unexposed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<CatalogEntry>>> {
        // Python passes `include_unexposed` only for the fixed list.
        let args = if include_unexposed {
            serde_json::json!([campaign_id, true])
        } else {
            serde_json::json!([campaign_id])
        };
        let result = self.next_result("catalog", args);
        Box::pin(
            async move { result.map(|value| value.as_array().unwrap().iter().map(catalog_entry).collect()) },
        )
    }
    fn accepted_campaign_plan<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        if self.lacks("accepted_campaign_plan") {
            // Python reads no Plan (`None`); Rust's callers treat a refusal the same way.
            return Box::pin(async { Err(sylvia_base::CodedError::rejected("no accepted_campaign_plan")) });
        }
        let result = self.next_result("accepted_campaign_plan", serde_json::json!([campaign_id]));
        Box::pin(async move { result.map(|plan| map(&plan["content"])) })
    }
    fn campaign_narrative_options<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        let result = self.next_result("campaign_narrative_options", serde_json::json!([session_id]));
        Box::pin(async move { result.map(|value| map(&value)) })
    }
    fn execute_action<'a>(
        &'a self,
        command: &'a ActionCommand,
    ) -> BoxFuture<'a, Result<ActionExecution, AuthorityFailure>> {
        let raised = self.reads.lock().unwrap().first().and_then(|read| read.get("raised")).cloned();
        let result = self.next("execute_action", serde_json::json!([action_command_json(command)]));
        let outcome = match raised {
            Some(raised) => Err(recorded_failure(&raised)),
            None => Ok(recorded_execution(&result)),
        };
        Box::pin(async move { outcome })
    }
    fn session_activity_basis<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: Option<&'a str>,
    ) -> BoxFuture<'a, CodedResult<SessionActivityBasis>> {
        let result = self.next("session_activity_basis", serde_json::json!([session_id, attempt_id]));
        let message = |value: &J| (!value.is_null()).then(|| session_message(value));
        ready(SessionActivityBasis {
            session: session_record(&result["session"]),
            accepted: message(&result["accepted"]),
            terminal: message(&result["terminal"]),
            has_compaction: result["has_compaction"].as_bool().unwrap(),
        })
    }
    fn actor_decision_request<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::actor_decisions::ActorDecisionRequest>>> {
        let result = self.next_result("actor_decision_request", serde_json::json!([campaign_id, turn_id]));
        Box::pin(async move { result.map(|value| (!value.is_null()).then(|| actor_request(&value))) })
    }
    fn actor_context<'a>(
        &'a self,
        session_id: &'a str,
        context_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>> {
        let result = self
            .next_result("actor_context", serde_json::json!([session_id, context_id, provider_id, model_id]));
        Box::pin(async move { result.map(|value| value.as_object().cloned()) })
    }
    fn actor_decision_command<'a>(
        &'a self,
        request: &'a sylvia_app::actor_decisions::ActorDecisionRequest,
        choice_id: &'a str,
        session_id: &'a str,
        owner_id: &'a str,
        provider_id: Option<&'a str>,
        model_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ActionCommand, AuthorityFailure>> {
        let raised = self.reads.lock().unwrap().first().and_then(|read| read.get("raised")).cloned();
        let result = self.next(
            "actor_decision_command",
            serde_json::json!([
                actor_request_json(request),
                choice_id,
                session_id,
                owner_id,
                provider_id,
                model_id
            ]),
        );
        let outcome = match raised.filter(|raised| !raised.is_null()) {
            Some(raised) => Err(recorded_failure(&raised)),
            None => Ok(recorded_command(&result)),
        };
        Box::pin(async move { outcome })
    }
    // The session loop's runs are proven by the comparison tool's sessions. The loop refusal
    // vectors (#537) answer the calls a refused start reaches; the rest fail here.
    fn agent_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>> {
        // Python's owner may refuse the work (a session no longer active): its refusal, in class.
        let result = self.outcome("agent_session_work", serde_json::json!([session_id]));
        Box::pin(async move { result.map(|value| held_work(&value)) })
    }
    fn agent_session_yielding_work<'a>(
        &'a self,
        session_id: &'a str,
        _earlier: Option<SessionContext>,
        stop: std::sync::Arc<dyn Fn() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Option<YieldingHeldWork>, AuthorityFailure>> {
        let result = self.outcome("agent_session_yielding_work", serde_json::json!([session_id]));
        Box::pin(async move {
            let context = session_context(&result?);
            let campaign = context.session.campaign_id().unwrap().to_owned();
            let active = || async { Ok(LifecycleState::Active) };
            let work = self.work.begin_yielding(&campaign, active, stop).await.unwrap();
            Ok(work.map(|work| YieldingHeldWork { context, work, operation: Box::new(()) }))
        })
    }
    fn builder_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>> {
        // Python's owner may refuse the work (a session no longer active): its refusal, in class.
        let result = self.outcome("builder_session_work", serde_json::json!([session_id]));
        Box::pin(async move { result.map(|value| held_work(&value)) })
    }
    fn campaign_ending_choice_text<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        choice: &'a JsonMap,
    ) -> BoxFuture<'a, Result<String, AuthorityFailure>> {
        let outcome =
            self.outcome("campaign_ending_choice_text", serde_json::json!([session_id, message_id, choice]));
        Box::pin(async move { outcome.map(|value| value.as_str().unwrap().to_owned()) })
    }
    fn player_action_response_basis<'a>(
        &'a self,
        session_id: &'a str,
        action_id: &'a str,
        automatic: bool,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        let outcome = self
            .outcome("player_action_response_basis", serde_json::json!([session_id, action_id, automatic]));
        Box::pin(async move { outcome.map(|value| map(&value)) })
    }
    fn unresolved_session_interruption<'a>(
        &'a self,
        context: &'a SessionContext,
    ) -> BoxFuture<'a, Result<Option<(NarrationInterruption, bool)>, AuthorityFailure>> {
        // Recorded by the context's session and message count: the context was just answered.
        let result = self.next(
            "unresolved_session_interruption",
            serde_json::json!([context.session.session_id(), context.messages.len()]),
        );
        let found = (!result.is_null()).then(|| (interruption(&result[0]), result[1].as_bool().unwrap()));
        Box::pin(async move { Ok(found) })
    }
    fn narration_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        let result = self.next("narration_interruption", serde_json::json!([campaign_id, interruption_id]));
        Box::pin(async move { Ok(interruption(&result)) })
    }
    fn redirect_narration<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        // Python passes these by keyword, in this order.
        let outcome = self.outcome(
            "redirect_narration",
            serde_json::json!([session_id, message_id, interruption_id, content]),
        );
        Box::pin(async move { outcome.map(|value| interruption(&value)) })
    }
    fn saved_action_receipt<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<ActionReceipt, AuthorityFailure>> {
        let raised = self.reads.lock().unwrap().first().and_then(|read| read.get("raised")).cloned();
        let result = self.next("saved_action_receipt", serde_json::json!([campaign_id, action_id]));
        let outcome = match raised.filter(|raised| !raised.is_null()) {
            Some(raised) => Err(recorded_failure(&raised)),
            None => match recorded_execution(&result) {
                ActionExecution::Receipt(receipt) => Ok(receipt),
                other => panic!("a saved receipt, not {other:?}"),
            },
        };
        Box::pin(async move { outcome })
    }
    fn start_narration_attempt(
        &self,
        start: NarrationAttemptStart,
    ) -> BoxFuture<'_, Result<(), AuthorityFailure>> {
        self.cancels.lock().unwrap().push(start.cancel.clone());
        // `cancel` is a callable: Python records the other keywords.
        // A recorded refusal (an attempt that already has output) is raised as Python's owner
        // raised it.
        let outcome = self.outcome(
            "start_narration_attempt",
            serde_json::json!([
                start.campaign_id,
                start.attempt_id,
                start.turn_id,
                start.last_action_id,
                start.interruption_id
            ]),
        );
        if let Ok(result) = &outcome {
            assert!(result.is_null(), "start_narration_attempt returns None");
        }
        Box::pin(async move { outcome.map(|_| ()) })
    }
    fn emit_narration_token<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<&'a J>,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        // Python passes `response_blocks` only with a TALK token.
        let mut args = serde_json::json!([campaign_id, attempt_id, channel.as_str(), token]);
        if channel == ProseChannel::Talk {
            args.as_array_mut().unwrap().push(response_blocks.map_or(J::Null, without_speaker_ids));
        }
        let outcome = self.outcome("emit_narration_token", args);
        Box::pin(async move { outcome.map(|_| ()) })
    }
    fn flush_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        let outcome = self.outcome("flush_narration", serde_json::json!([campaign_id, attempt_id]));
        Box::pin(async move { outcome.map(|_| ()) })
    }
    fn present_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>> {
        let outcome =
            self.outcome("present_narration", serde_json::json!([campaign_id, attempt_id, session_id]));
        Box::pin(async move {
            outcome.map(|value| {
                value.as_array().map_or_else(Vec::new, |items| items.iter().map(canonical_event).collect())
            })
        })
    }
    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        let outcome =
            self.outcome("bind_narration_action", serde_json::json!([campaign_id, attempt_id, action_id]));
        Box::pin(async move { outcome.map(|_| ()) })
    }
    fn complete_narration_attempt<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>> {
        let outcome =
            self.outcome("complete_narration_attempt", serde_json::json!([campaign_id, attempt_id]));
        Box::pin(async move {
            outcome.map(|value| value.as_array().unwrap().iter().map(canonical_event).collect())
        })
    }
    fn interrupt_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        // A recorded refusal (the attempt already ended) is raised as Python's owner raised it.
        let result = self.outcome("interrupt_narration", serde_json::json!([campaign_id, attempt_id]));
        Box::pin(async move { result.map(|value| interruption(&value)) })
    }
    fn disconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<f64, AuthorityFailure>> {
        let outcome = self.outcome("disconnect_narration", serde_json::json!([campaign_id, attempt_id, now]));
        Box::pin(async move { outcome.map(|value| value.as_f64().unwrap()) })
    }
    fn reconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, Result<CanonicalReplay, AuthorityFailure>> {
        let outcome = self.outcome(
            "reconnect_narration",
            serde_json::json!([campaign_id, attempt_id, now, acknowledged_sequence]),
        );
        Box::pin(async move {
            outcome.map(|value| CanonicalReplay {
                canonical: value["canonical"].as_array().unwrap().iter().map(canonical_event).collect(),
                provisional: value["provisional"]
                    .as_array()
                    .map(|items| items.iter().map(player_projection).collect())
                    .unwrap_or_default(),
                high_water: value["high_water"].as_i64().unwrap_or_default(),
            })
        })
    }
    fn expire_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        let outcome = self.outcome("expire_narration", serde_json::json!([campaign_id, attempt_id, now]));
        Box::pin(async move { outcome.map(|value| interruption(&value)) })
    }
    // Written by the turn itself for an isolated participant's exchange (T6b); the session
    // loop's own private records are its events, which no phase vector answers here.
    fn append_private_provider_record<'a>(
        &'a self,
        record: &'a ProviderPrivateRecord,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        let result = self
            .next_result("append_private_provider_record", serde_json::json!([private_record_json(record)]));
        Box::pin(async move { result.map(|_| ()).map_err(AuthorityFailure::from) })
    }
    fn finish_private_provider_attempt<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: &'a str,
        completed: bool,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        let result = self.next_result(
            "finish_private_provider_attempt",
            serde_json::json!([session_id, attempt_id, completed]),
        );
        Box::pin(async move { result.map(|_| ()).map_err(AuthorityFailure::from) })
    }
    fn append_session_canonical_references<'a>(
        &'a self,
        session_id: &'a str,
        events: &'a [CanonicalEvent],
    ) -> BoxFuture<'a, Result<Vec<SessionMessage>, AuthorityFailure>> {
        let events: Vec<J> = events.iter().map(canonical_event_json).collect();
        let result =
            self.next("append_session_canonical_references", serde_json::json!([session_id, events]));
        let messages = result.as_array().unwrap().iter().map(session_message).collect();
        Box::pin(async move { Ok(messages) })
    }
    fn append_live_steering_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, Result<SessionMessage, AuthorityFailure>> {
        let outcome = self.outcome(
            "append_live_steering_message",
            serde_json::json!([session_id, message_id, kind.as_str(), content]),
        );
        Box::pin(async move { outcome.map(|value| session_message(&value)) })
    }
    fn manual_retry<'a>(
        &'a self,
        call: sylvia_agent::owner_port::ManualRetryCall,
        on_attempt_started: sylvia_agent::owner_port::AttemptStarted<'a>,
        narrator: Box<dyn sylvia_agent::owner_port::LoopRetryNarration + 'a>,
    ) -> BoxFuture<
        'a,
        Result<sylvia_domain::authority::ManualRetryResult, sylvia_agent::owner_port::RetryRefusal>,
    > {
        use sylvia_agent::owner_port::RetryRefusal;
        self.cancels.lock().unwrap().push(call.cancel.clone());
        let read = self.next_read(
            "manual_retry",
            serde_json::json!([call.campaign_id, call.interruption_id, call.retry_id]),
        );
        let Some(steps) = read.get("inner").and_then(J::as_array).cloned() else {
            // A recording without the owner's steps ends at the loop's admission (#537's): the
            // real owner starts the attempt, then calls `on_attempt_started`, and its refusal is
            // the narrator's failure.
            assert!(read["result"].is_null(), "a recorded Retry raises at its admission");
            return Box::pin(async move {
                match on_attempt_started().await {
                    Err(error) => Err(RetryRefusal::Narrator(error)),
                    Ok(()) => panic!("no recorded Retry is admitted past its started hook"),
                }
            });
        };
        // The owner's steps, as Python's owner took them: the admission, then the loop's narrator
        // over the owner's stream, each emission checked; then the owner's answer.
        let mut narrator = narrator;
        Box::pin(async move {
            let mut admit = Some(on_attempt_started);
            let mut narrator_error = None;
            let mut index = 0;
            while index < steps.len() {
                let step = &steps[index];
                index += 1;
                match step["step"].as_str().unwrap() {
                    "admit" => {
                        let admitted = (admit.take().expect("one admission"))().await;
                        match (admitted, step.get("raised")) {
                            (Ok(()), None) => {}
                            (Err(error), Some(_)) => return Err(RetryRefusal::Narrator(error)),
                            (found, raised) => {
                                panic!("the Retry's admission: Rust {found:?}, Python raised {raised:?}")
                            }
                        }
                    }
                    "narrate" => {
                        let emits: Vec<J> = steps[index..]
                            .iter()
                            .take_while(|step| step["step"] == "emit")
                            .cloned()
                            .collect();
                        index += emits.len();
                        let mut stream = RetryStreamReplay { emits: emits.into() };
                        let outcome = narrator.narrate(retry_input(&step["input"]), &mut stream).await;
                        assert!(stream.emits.is_empty(), "Rust's narrator emitted less than Python's");
                        let ended = &steps[index];
                        index += 1;
                        assert_eq!(ended["step"], "narrated", "the narrator's ending");
                        match (outcome, ended.get("raised")) {
                            (Ok(()), None) => {}
                            (Err(error), Some(raised)) => {
                                let found = session_failure_fields(&error);
                                assert_eq!(
                                    found["class"], raised["class"],
                                    "the narrator's failure class: {error:?}"
                                );
                                assert_eq!(
                                    found["message"], raised["message"],
                                    "the narrator's failure message"
                                );
                                narrator_error = Some(error);
                            }
                            (found, raised) => {
                                panic!("the Retry's narrator: Rust {found:?}, Python raised {raised:?}")
                            }
                        }
                    }
                    "callback" => {
                        // The owner invoked a `cancel` handle the loop gave it.
                        let index = usize::try_from(step["handle"].as_u64().unwrap() - 1).unwrap();
                        let cancel = self.cancels.lock().unwrap()[index].clone();
                        cancel();
                    }
                    other => panic!("an unexpected Retry step {other}"),
                }
            }
            match read.get("raised") {
                None => Ok(manual_retry_result(&read["result"])),
                Some(raised) => match narrator_error {
                    // The owner let the narrator's failure through.
                    Some(error) if session_failure_fields(&error)["message"] == raised["message"] => {
                        Err(RetryRefusal::Narrator(error))
                    }
                    _ => Err(RetryRefusal::Owner(recorded_failure(raised))),
                },
            }
        })
    }
    fn retryable_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        failed_attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<NarrationInterruption>, AuthorityFailure>> {
        let result = self.next("retryable_interruption", serde_json::json!([campaign_id, failed_attempt_id]));
        let found = (!result.is_null()).then(|| interruption(&result));
        Box::pin(async move { Ok(found) })
    }
    fn stop_agent_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<SessionRecord, AuthorityFailure>> {
        let outcome = self.outcome("stop_agent_session", serde_json::json!([session_id]));
        Box::pin(async move { outcome.map(|value| session_record(&value)) })
    }
    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>> {
        ready(opt(&self.next("current_open_turn", serde_json::json!([campaign_id]))))
    }
    fn update_campaign_file<'a>(
        &'a self,
        session_id: &'a str,
        update_id: &'a str,
        updates: Vec<JsonMap>,
        basis_message_ids: Vec<String>,
        turn_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        let args = serde_json::json!([session_id, update_id, updates, basis_message_ids, turn_id]);
        let outcome = self.answer("update_campaign_file", args);
        Box::pin(async move { outcome })
    }
    fn search_campaign_knowledge<'a>(
        &'a self,
        campaign_id: &'a str,
        query: &'a J,
        sources: Option<&'a J>,
        limit: &'a J,
        offset: &'a J,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        let args = serde_json::json!([campaign_id, query, sources, limit, offset]);
        let outcome = self.answer("search_campaign_knowledge", args);
        Box::pin(async move { outcome })
    }
    fn read_campaign_reference<'a>(
        &'a self,
        campaign_id: &'a str,
        source: &'a J,
        path: &'a J,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        let outcome = self.answer("read_campaign_reference", serde_json::json!([campaign_id, source, path]));
        Box::pin(async move { outcome })
    }
}

impl Recorded {
    /// The next call's object result, or the refusal Python's call raised, rebuilt in its class.
    pub fn answer(&self, name: &str, args: J) -> Result<JsonMap, AuthorityFailure> {
        let raised = self.reads.lock().unwrap().first().and_then(|read| read.get("raised")).cloned();
        let result = self.next(name, args);
        match raised {
            Some(raised) => Err(recorded_failure(&raised)),
            None => Ok(map(&result)),
        }
    }
}

/// `plain(command)` for an `ActionCommand`.
pub fn action_command_json(command: &ActionCommand) -> J {
    serde_json::json!({
        "__class__": "ActionCommand", "campaign_id": command.campaign_id, "action_id": command.action_id,
        "idempotency_key": command.idempotency_key, "owner_id": command.owner_id,
        "writer": command.writer.as_str(), "expected_revision": command.expected_revision,
        "turn_id": command.turn_id, "package_id": command.package_id, "tool_name": command.tool_name,
        "parameters": command.parameters, "initiating_session_id": command.initiating_session_id,
    })
}

/// `plain(request)` for an `ActorDecisionRequest`.
pub fn actor_request_json(request: &sylvia_app::actor_decisions::ActorDecisionRequest) -> J {
    serde_json::json!({
        "__class__": "ActorDecisionRequest", "campaign_id": request.campaign_id, "turn_id": request.turn_id,
        "package_id": request.package_id, "package_version": request.package_version,
        "package_sha256": request.package_sha256, "actor_id": request.actor_id, "actor_name": request.actor_name,
        "revision": request.revision, "decision_id": request.decision_id, "instructions": request.instructions,
        "persona": request.persona, "observation": request.observation,
        "actions": request.actions.iter().map(|action| serde_json::json!({
            "__class__": "ActorDecisionAction", "identity": action.identity, "label": action.label,
            "operation": action.operation, "arguments": action.arguments,
        })).collect::<Vec<_>>(),
    })
}

/// One recorded `ActorDecisionRequest` (`plain(request)`).
pub fn actor_request(value: &J) -> sylvia_app::actor_decisions::ActorDecisionRequest {
    let text = |value: &J, key: &str| value[key].as_str().unwrap().to_owned();
    sylvia_app::actor_decisions::ActorDecisionRequest {
        campaign_id: text(value, "campaign_id"),
        turn_id: text(value, "turn_id"),
        package_id: text(value, "package_id"),
        package_version: text(value, "package_version"),
        package_sha256: text(value, "package_sha256"),
        actor_id: text(value, "actor_id"),
        actor_name: text(value, "actor_name"),
        revision: value["revision"].as_i64().unwrap(),
        decision_id: text(value, "decision_id"),
        instructions: text(value, "instructions"),
        persona: text(value, "persona"),
        observation: map(&value["observation"]),
        actions: value["actions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|action| sylvia_app::actor_decisions::ActorDecisionAction {
                identity: text(action, "identity"),
                label: text(action, "label"),
                operation: text(action, "operation"),
                arguments: map(&action["arguments"]),
            })
            .collect(),
    }
}

/// One recorded `ActionCommand` (`plain(command)`).
pub fn recorded_command(value: &J) -> ActionCommand {
    let text = |key: &str| value[key].as_str().unwrap().to_owned();
    ActionCommand {
        campaign_id: text("campaign_id"),
        action_id: text("action_id"),
        idempotency_key: text("idempotency_key"),
        owner_id: text("owner_id"),
        writer: WriterRole::parse(value["writer"].as_str().unwrap()).unwrap(),
        expected_revision: value["expected_revision"].as_i64().unwrap(),
        turn_id: text("turn_id"),
        package_id: text("package_id"),
        tool_name: text("tool_name"),
        parameters: map(&value["parameters"]),
        initiating_session_id: value["initiating_session_id"].as_str().map(str::to_owned),
    }
}

/// `plain(record)` for a `ProviderPrivateRecord`.
pub fn private_record_json(record: &ProviderPrivateRecord) -> J {
    serde_json::json!({
        "__class__": "ProviderPrivateRecord", "session_id": record.session_id, "attempt_id": record.attempt_id,
        "response_id": record.response_id, "turn_id": record.turn_id, "basis_message_id": record.basis_message_id,
        "source_order": record.source_order, "provider_id": record.provider_id, "model_id": record.model_id,
        "kind": record.kind, "payload": record.payload,
    })
}

/// A recorded exception's class, as the port names it.
fn class_name(name: &str) -> &'static str {
    const KNOWN: [&str; 12] = [
        "CommandRejected",
        "MechanicsRejected",
        "RulesetPreconditionRejected",
        "StaleRevision",
        "WrongOwner",
        "WrongWriter",
        "IdempotencyConflict",
        "OwnerConflict",
        "ValueError",
        "TypeError",
        "KeyError",
        "RuntimeError",
    ];
    KNOWN.into_iter().find(|known| *known == name).unwrap_or_else(|| panic!("unknown class {name}"))
}

/// A recorded owner refusal (`refusal_fields`), rebuilt in its class.
pub fn recorded_failure(raised: &J) -> AuthorityFailure {
    let class = class_name(raised["class"].as_str().unwrap());
    let message = raised["message"].as_str().unwrap().to_owned();
    let texts = |value: &J| -> Vec<String> {
        value
            .as_array()
            .map(|items| items.iter().map(|item| item.as_str().unwrap().to_owned()).collect())
            .unwrap_or_default()
    };
    // The turn tracer logs a `MechanicsRejected`'s fields beside its class; the loop tracer
    // keeps the exception's attributes under `fields`.
    let details = if raised.get("validation_issues").is_some() { raised } else { &raised["fields"] };
    let mechanics = details.get("validation_issues").and_then(J::as_array).map(|issues| {
        let raised = details;
        Box::new(MechanicsDetails {
            field_paths: texts(&raised["field_paths"]),
            validation_issues: issues
                .iter()
                .map(|payload| MechanicsValidationIssue {
                    path: payload["path"].as_str().unwrap().to_owned(),
                    kind: payload["kind"].as_str().unwrap().to_owned(),
                    expected_type: payload["expected_type"].as_str().map(str::to_owned),
                    actual_type: payload["actual_type"].as_str().map(str::to_owned),
                    parent_path: payload["parent_path"].as_str().map(str::to_owned),
                    allowed_values: texts(&payload["allowed_values"]),
                    minimum: payload["minimum"].as_number().cloned(),
                    maximum: payload["maximum"].as_number().cloned(),
                    actual_length: payload["actual_length"].as_i64(),
                })
                .collect(),
            state_changed: raised["state_changed"].as_bool().unwrap_or(false),
            refusal_reasons: texts(&raised["refusal_reasons"]),
            derived_facts: Vec::new(),
        })
    });
    AuthorityFailure::Domain(match class {
        "ValueError" => DomainError::Value(message),
        "TypeError" => DomainError::Type(message),
        "KeyError" | "RuntimeError" => DomainError::uncaught(class, message),
        _ => DomainError::Rejected {
            error_type: class,
            code: raised["code"].as_str().unwrap().to_owned(),
            message,
            diagnostics: Vec::new(),
            mechanics,
        },
    })
}

/// One recorded receipt (`plain(receipt)`).
pub fn recorded_execution(value: &J) -> ActionExecution {
    let text = |value: &J, key: &str| value[key].as_str().unwrap().to_owned();
    match value["__class__"].as_str().unwrap() {
        "AwaitingChoiceReceipt" => ActionExecution::AwaitingChoice(AwaitingChoiceReceipt {
            campaign_id: text(value, "campaign_id"),
            action_id: text(value, "action_id"),
            basis_revision: value["basis_revision"].as_i64().unwrap(),
            turn_id: text(value, "turn_id"),
            choice: MechanicsChoiceRequest {
                choice_id: text(&value["choice"], "choice_id"),
                prompt: text(&value["choice"], "prompt"),
                options: value["choice"]["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|option| MechanicsChoiceOption {
                        option_id: text(option, "option_id"),
                        label: text(option, "label"),
                    })
                    .collect(),
                decline: None,
            },
            choice_sequence: value["choice_sequence"].as_i64().unwrap(),
        }),
        "ActionReceipt" => ActionExecution::Receipt(ActionReceipt {
            campaign_id: text(value, "campaign_id"),
            action_id: text(value, "action_id"),
            status: ActionStatus::parse(value["status"].as_str().unwrap()).unwrap(),
            result: map(&value["result"]),
            resulting_revision: value["resulting_revision"].as_i64().unwrap(),
        }),
        other => panic!("unknown receipt {other}"),
    }
}

/// One recorded `CatalogTool`: the fields the listing reads.
pub fn catalog_entry(value: &J) -> CatalogEntry {
    let text = |key: &str| value[key].as_str().unwrap().to_owned();
    CatalogEntry {
        package_id: text("package_id"),
        package_version: text("package_version"),
        package_sha256: text("package_sha256"),
        name: text("name"),
        capability: text("capability"),
        input_schema: map(&value["input_schema"]),
        description: text("description"),
        model_behavior: ModelToolBehavior::parse(value["model_behavior"].as_str().unwrap()).unwrap(),
    }
}
