//! Replay 0.4.1's recorded action-sequence runs through `sylvia_app::action_sequences`.
//!
//! Each run is one top-level call of `read`, `compose`, `execute` or `last_attempt_commit`, with
//! the ordered trace of every owner operation the sequence made. A scripted [`SequenceOwner`]
//! answers each call from the trace in order, checking the call's name and exact arguments and
//! each guard's nesting (its enter and exit around the body); the run's result or error must be
//! the recorded one, and the whole trace must be consumed. The runs recorded reads of the whole
//! session and campaign; a read of one message, action or event is answered from the latest of them.

mod intended;

use serde_json::{json, Value as Json};
use std::collections::VecDeque;
use std::future::Future;
use std::sync::Mutex;
use sylvia_app::action_sequences::{
    action_sequence, compose_action_sequence, execute_action_sequence, last_attempt_commit, ComposeRequest,
    ExecuteRequest, PlayerActionAnswer, PlayerActionRequest, ResolvedControl, SequenceFuture, SequenceOwner,
    SequenceResult,
};
use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::content_reads::CatalogTool;
use sylvia_app::player_actions::{player_action_origins, Confirmation, PlayerControls, ResponsePolicy};
use sylvia_base::testing::json_difference;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{
    ActionReceipt, ActionRecord, ActionStatus, AwaitingChoiceReceipt, CampaignSnapshot, CampaignState,
    CanonicalEvent, CanonicalEventType, ConsequenceRecord, EventVisibility, LifecycleState,
    MechanicsChoiceOption, MechanicsChoiceRequest, ModelToolBehavior, PackageLock, WriterRole,
};
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_domain::session::{
    ContentKind, SessionContext, SessionMessage, SessionMessageKind, SessionRecord, SessionRecordFields,
    SessionStatus,
};
use sylvia_domain::DomainError;
use sylvia_store::actions::IdempotencyHit;
use sylvia_store::snapshots::CampaignNow;

const RUNS: &str = include_str!("vectors/action_sequence_runs.json");

/// The authority error classes, as their `DomainError::Rejected` form.
const AUTHORITY: [&str; 13] = [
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

/// A run with every `{"__shared__": key}` replaced by its shared value, at any depth.
fn expand(value: &Json, shared: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("__shared__") => {
            expand(&shared[map["__shared__"].as_str().unwrap()], shared)
        }
        Json::Object(map) => {
            Json::Object(map.iter().map(|(key, item)| (key.clone(), expand(item, shared))).collect())
        }
        Json::Array(items) => Json::Array(items.iter().map(|item| expand(item, shared)).collect()),
        other => other.clone(),
    }
}

fn leak(text: &str) -> &'static str {
    Box::leak(text.to_owned().into_boxed_str())
}

/// The exception a recorded owner call raised.
fn raised(record: &Json) -> ActionError {
    let class = record["class"].as_str().unwrap();
    let message = record["message"].as_str().unwrap_or_default().to_owned();
    let error = match class {
        "ValueError" => DomainError::value(message),
        "TypeError" => DomainError::type_error(message),
        _ if AUTHORITY.contains(&class) => DomainError::Rejected {
            error_type: leak(class),
            code: record["code"].as_str().unwrap_or("command_rejected").to_owned(),
            message,
            diagnostics: Vec::new(),
            mechanics: None,
        },
        _ => DomainError::uncaught(leak(class), message),
    };
    error.into()
}

fn text(value: &Json) -> String {
    value.as_str().unwrap().to_owned()
}

fn optional_text(value: &Json) -> Option<String> {
    value.as_str().map(str::to_owned)
}

fn object(value: &Json) -> JsonMap {
    value.as_object().cloned().unwrap_or_default()
}

fn session(record: &Json) -> SessionContext {
    let session = &record["session"];
    let fields = SessionRecordFields {
        session_id: text(&session["session_id"]),
        campaign_id: optional_text(&session["campaign_id"]),
        role: WriterRole::parse(session["role"].as_str().unwrap()).unwrap(),
        provider_id: text(&session["provider_id"]),
        model_id: text(&session["model_id"]),
        status: SessionStatus::parse(session["status"].as_str().unwrap()).unwrap(),
        ..Default::default()
    };
    let messages = record["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|message| {
            SessionMessage::new(
                text(&message["session_id"]),
                message["sequence"].as_i64().unwrap(),
                text(&message["message_id"]),
                SessionMessageKind::parse(message["kind"].as_str().unwrap()).unwrap(),
                &message["content"],
                message["canonical_sequence"].as_i64(),
            )
            .unwrap()
        })
        .collect();
    SessionContext { session: SessionRecord::new(fields).unwrap(), messages }
}

fn snapshot(record: &Json) -> CampaignSnapshot {
    let events = record["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| CanonicalEvent {
            sequence: event["sequence"].as_i64().unwrap(),
            event_type: CanonicalEventType::parse(event["event_type"].as_str().unwrap()).unwrap(),
            turn_id: text(&event["turn_id"]),
            action_id: optional_text(&event["action_id"]),
            safe_payload: JsonMap::new(),
            visibility: EventVisibility::InternalSafe,
            attempt_id: None,
            attempt_ordinal: None,
        })
        .collect();
    let actions = record["actions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|action| ActionRecord {
            action_id: text(&action["action_id"]),
            turn_id: "turn".into(),
            status: ActionStatus::Committed,
            expected_revision: 0,
            resulting_revision: 0,
            writer: WriterRole::Dm,
            package_id: "replay.package".into(),
            package_version: "1.0.0".into(),
            package_sha256: "0".repeat(64),
            tool_name: "replay".into(),
            parameters: JsonMap::new(),
            result: JsonMap::new(),
        })
        .collect();
    let consequences = record["consequences"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| ConsequenceRecord {
            action_id: text(&item["action_id"]),
            ordinal: item["ordinal"].as_i64().unwrap(),
            payload: object(&item["payload"]),
        })
        .collect();
    CampaignSnapshot {
        state: CampaignState {
            campaign_id: text(&record["campaign_id"]),
            display_name: "Campaign".into(),
            lifecycle: LifecycleState::Active,
            writer: WriterRole::Dm,
            revision: record["revision"].as_i64().unwrap(),
            package_lock: PackageLock::new(Vec::new()).unwrap(),
            state: JsonMap::new(),
            participants: Vec::new(),
        },
        actions,
        events,
        mutations: Vec::new(),
        consequences,
        turns: Vec::new(),
        continuity: Default::default(),
    }
}

fn receipt(record: &Json) -> PlayerActionAnswer {
    match record["kind"].as_str().unwrap() {
        "receipt" => PlayerActionAnswer::Receipt(action_receipt(record)),
        "awaiting_choice" => PlayerActionAnswer::AwaitingChoice(AwaitingChoiceReceipt {
            campaign_id: text(&record["campaign_id"]),
            action_id: text(&record["action_id"]),
            basis_revision: record["basis_revision"].as_i64().unwrap(),
            turn_id: text(&record["turn_id"]),
            choice: MechanicsChoiceRequest {
                choice_id: text(&record["choice"]["choice_id"]),
                prompt: text(&record["choice"]["prompt"]),
                options: record["choice"]["options"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|option| MechanicsChoiceOption {
                        option_id: text(&option["option_id"]),
                        label: text(&option["label"]),
                    })
                    .collect(),
                decline: None,
            },
            choice_sequence: record["choice_sequence"].as_i64().unwrap(),
        }),
        _ => PlayerActionAnswer::Preview(object(&record["value"])),
    }
}

fn action_receipt(record: &Json) -> ActionReceipt {
    ActionReceipt {
        campaign_id: text(&record["campaign_id"]),
        action_id: text(&record["action_id"]),
        status: ActionStatus::parse(record["status"].as_str().unwrap()).unwrap(),
        result: object(&record["result"]),
        resulting_revision: record["resulting_revision"].as_i64().unwrap(),
    }
}

fn receipt_args(receipt: &ActionReceipt) -> Json {
    json!({"kind": "receipt", "campaign_id": receipt.campaign_id, "action_id": receipt.action_id,
           "status": receipt.status.as_str(), "result": receipt.result,
           "resulting_revision": receipt.resulting_revision})
}

/// One tool, materialized once from a tiny runtime, then relabelled for each recorded tool.
fn base_tool() -> CatalogTool {
    let package = "replay.sequence";
    let runtime = format!(
        "sylvia_gm_runtime:\n  format: 1\n  state_namespace: {package}\ntools:\n  act:\n    description: Act.\n    parameters: []\n    effects: []\n"
    );
    let declaration = ToolDeclaration {
        name: "act".into(),
        capability: "replay.act".into(),
        input_schema:
            json!({"type": "object", "properties": {}, "required": [], "additionalProperties": false})
                .as_object()
                .unwrap()
                .clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    let sha = "a".repeat(64);
    let mechanic = sylvia_app::package_mechanic::materialize_package_mechanic(
        package,
        "1.0.0",
        &sha,
        &declaration,
        runtime.as_bytes(),
        &[],
    )
    .unwrap_or_else(|error| panic!("the replay runtime materializes: {error:?}"));
    CatalogTool {
        package_id: package.into(),
        package_version: "1.0.0".into(),
        package_sha256: sha,
        name: "act".into(),
        capability: "replay.act".into(),
        input_schema: JsonMap::new(),
        execute: mechanic,
        description: String::new(),
        model_behavior: ModelToolBehavior::Optional,
        model_behavior_state_predicates: Vec::new(),
        player_controls: PlayerControls::default(),
        check_player_action: None,
        preview_player_action: None,
        decision_title: String::new(),
        permanently_refused: false,
    }
}

fn tool(base: &CatalogTool, record: &Json) -> CatalogTool {
    let mut tool = base.clone();
    tool.package_id = text(&record["package_id"]);
    tool.package_version = text(&record["package_version"]);
    tool.package_sha256 = text(&record["package_sha256"]);
    tool.name = text(&record["name"]);
    tool.capability = text(&record["capability"]);
    tool.model_behavior = ModelToolBehavior::parse(record["model_behavior"].as_str().unwrap()).unwrap();
    tool.decision_title = text(&record["decision_title"]);
    tool.player_controls.available = record["player_controls"]["available"].as_bool().unwrap();
    tool.player_controls.response =
        ResponsePolicy::parse(&text(&record["player_controls"]["response"])).expect("a response policy");
    tool.player_controls.confirmation =
        Confirmation::parse(&text(&record["player_controls"]["confirmation"]))
            .expect("a confirmation policy");
    tool
}

fn now_args(now: &CampaignNow) -> Json {
    json!({"campaign_id": now.state.campaign_id, "revision": now.state.revision})
}

fn tool_args(tool: &CatalogTool) -> Json {
    json!({"name": tool.name, "package_sha256": tool.package_sha256})
}

/// The latest whole reads of the trace, which the owner's reads of one action, event or message are
/// answered from: the recorded runs read everything.
#[derive(Default)]
struct WholeReads {
    session: Option<SessionContext>,
    campaign: Option<CampaignSnapshot>,
}

/// The owner that answers from one run's trace.
struct Scripted {
    read: Mutex<WholeReads>,
    events: Mutex<VecDeque<Json>>,
    failure: Mutex<Option<String>>,
    base: CatalogTool,
}

impl Scripted {
    fn mismatch(&self, message: String) -> ActionError {
        let mut failure = self.failure.lock().unwrap();
        failure.get_or_insert(message.clone());
        DomainError::uncaught("ReplayMismatch", message).into()
    }

    /// The next recorded call, which must be `name` with `args`; its answer, or what it raised.
    fn call(&self, name: &str, args: Json) -> SequenceResult<Json> {
        let event = self.events.lock().unwrap().pop_front();
        let Some(event) = event else {
            return Err(self.mismatch(format!("Rust called {name} after the trace ended")));
        };
        if event.get("call").and_then(Json::as_str) != Some(name) {
            return Err(self.mismatch(format!("Rust called {name} {args}; Python's next was {event}")));
        }
        let recorded = match (name, event.get("args")) {
            // The recorded envelope has no `confirmation` key before its preview, and the request always
            // carries one.
            ("player_action_in_owned_work", Some(Json::Object(recorded))) => {
                let mut normalized = JsonMap::new();
                for key in [
                    "campaign_id",
                    "source",
                    "operation_id",
                    "expected_revision",
                    "selection",
                    "session_id",
                    "confirmation",
                    "preview_only",
                ] {
                    normalized.insert(key.into(), recorded.get(key).cloned().unwrap_or(Json::Null));
                }
                Json::Object(normalized)
            }
            (_, Some(recorded)) => recorded.clone(),
            (_, None) => Json::Null,
        };
        if name != "attempts" {
            if let Some(difference) = json_difference(&args, &recorded) {
                return Err(self.mismatch(format!("{name}: {difference}; Rust passed {args}")));
            }
        }
        if let Some(error) = event.get("raise") {
            return Err(raised(error));
        }
        Ok(event.get("return").cloned().unwrap_or(Json::Null))
    }

    /// The recorded read of a whole session, kept for the smaller reads that follow it.
    fn whole_session(&self, name: &str, session_id: &str) -> SequenceResult<SessionContext> {
        let context = session(&self.call(name, json!([session_id]))?);
        self.read.lock().unwrap().session = Some(context.clone());
        Ok(context)
    }

    /// The recorded read of the whole campaign, kept for the smaller reads that follow it.
    fn whole_campaign(&self, campaign_id: &str) -> SequenceResult<CampaignSnapshot> {
        let whole = snapshot(&self.call("snapshot", json!([campaign_id]))?);
        self.read.lock().unwrap().campaign = Some(whole.clone());
        Ok(whole)
    }

    fn enter(&self, guard: &str, args: Json) -> SequenceResult<()> {
        let event = self.events.lock().unwrap().pop_front();
        match event {
            Some(event)
                if event.get("guard").and_then(Json::as_str) == Some(guard)
                    && event.get("enter") == Some(&args) =>
            {
                match event.get("raise") {
                    Some(error) => Err(raised(error)),
                    None => Ok(()),
                }
            }
            other => Err(self.mismatch(format!("Rust entered {guard} {args}; Python's next was {other:?}"))),
        }
    }

    fn exit(&self, guard: &str, args: Json) {
        let event = self.events.lock().unwrap().pop_front();
        match event {
            Some(event)
                if event.get("guard").and_then(Json::as_str) == Some(guard)
                    && event.get("exit") == Some(&args) => {}
            other => {
                self.mismatch(format!("Rust left {guard} {args}; Python's next was {other:?}"));
            }
        }
    }

    /// The held region: `body` was made before the guard and starts here, after the enter.
    async fn guarded<R>(
        &self,
        guard: &str,
        args: Json,
        body: impl Future<Output = SequenceResult<R>>,
    ) -> SequenceResult<R> {
        self.enter(guard, args.clone())?;
        let result = body.await;
        self.exit(guard, args);
        result
    }
}

impl SequenceOwner for Scripted {
    fn with_operation<'a, R: Send + 'a>(&'a self, body: SequenceFuture<'a, R>) -> SequenceFuture<'a, R> {
        Box::pin(async move { self.guarded("operation", json!([]), body).await })
    }

    fn with_lane<'a, R: Send + 'a>(
        &'a self,
        campaign_id: &'a str,
        body: SequenceFuture<'a, R>,
    ) -> SequenceFuture<'a, R> {
        Box::pin(async move { self.guarded("lane", json!([campaign_id]), body).await })
    }

    fn with_direct_action_work<'a, R: Send + 'a>(
        &'a self,
        campaign_id: &'a str,
        body: SequenceFuture<'a, R>,
    ) -> SequenceFuture<'a, R> {
        Box::pin(async move { self.guarded("direct_action_work", json!([campaign_id]), body).await })
    }

    fn with_narration_lock<'a, R: Send + 'a>(&'a self, body: SequenceFuture<'a, R>) -> SequenceFuture<'a, R> {
        Box::pin(async move { self.guarded("narration", json!([]), body).await })
    }

    fn active_dm_session<'a>(&'a self, session_id: &'a str) -> SequenceFuture<'a, SessionRecord> {
        Box::pin(async move { Ok(self.whole_session("active_dm_context", session_id)?.session) })
    }

    fn session_record<'a>(&'a self, session_id: &'a str) -> SequenceFuture<'a, SessionRecord> {
        Box::pin(async move { Ok(self.whole_session("session_context", session_id)?.session) })
    }

    fn latest_action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a str>,
    ) -> SequenceFuture<'a, (SessionRecord, Option<SessionMessage>)> {
        Box::pin(async move {
            let context = self.whole_session("session_context", session_id)?;
            let saved = |message: &&SessionMessage| {
                message.kind() == SessionMessageKind::Evidence
                    && message.content_kind() == Some(ContentKind::ActionSequence)
                    && sequence_id
                        .is_none_or(|id| message.content().get("sequence_id") == Some(&Json::from(id)))
            };
            let queue = context.messages.iter().rev().find(saved).cloned();
            Ok((context.session, queue))
        })
    }

    fn narration_basis<'a>(
        &'a self,
        _session_id: &'a str,
        attempt_id: &'a str,
    ) -> SequenceFuture<'a, Option<String>> {
        Box::pin(async move {
            let read = self.read.lock().unwrap();
            let messages = &read.session.as_ref().expect("a session was read").messages;
            let input = |message: &&SessionMessage| {
                message.content().get("attempt_id") == Some(&Json::from(attempt_id))
                    && (message.kind() == SessionMessageKind::User
                        || (message.kind() == SessionMessageKind::Evidence
                            && matches!(
                                message.content_kind(),
                                Some(ContentKind::CampaignStart | ContentKind::PlayerActionResponse)
                            )))
            };
            Ok(messages.iter().rev().find(input).map(|message| message.message_id().to_owned()))
        })
    }

    fn append_session_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> SequenceFuture<'a, ()> {
        Box::pin(async move {
            let args = json!({"session_id": session_id, "message_id": message_id, "kind": kind.as_str(), "content": content});
            self.call("append_session_message", args).map(|_| ())
        })
    }

    fn campaign_now<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, CampaignNow> {
        Box::pin(async move {
            let whole = self.whole_campaign(campaign_id)?;
            let last_event_sequence = whole.events.iter().map(|event| event.sequence).max().unwrap_or(0);
            Ok(CampaignNow { state: whole.state, last_event_sequence })
        })
    }

    fn player_action_origin<'a>(
        &'a self,
        _campaign_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, Option<JsonMap>> {
        Box::pin(async move {
            let read = self.read.lock().unwrap();
            let origins = player_action_origins(read.campaign.as_ref().expect("the campaign was read"));
            Ok(origins.into_iter().find(|(id, _)| id == action_id).map(|(_, origin)| origin))
        })
    }

    fn action_commit_sequence<'a>(
        &'a self,
        _campaign_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, i64> {
        Box::pin(async move {
            let read = self.read.lock().unwrap();
            let events = &read.campaign.as_ref().expect("the campaign was read").events;
            let commits = events.iter().filter(|event| {
                event.action_id.as_deref() == Some(action_id)
                    && event.event_type == CanonicalEventType::ActionCommitted
            });
            Ok(commits.map(|event| event.sequence).max().unwrap_or(0))
        })
    }

    fn latest_action<'a>(
        &'a self,
        _campaign_id: &'a str,
        action_ids: &'a [String],
    ) -> SequenceFuture<'a, Option<String>> {
        Box::pin(async move {
            let read = self.read.lock().unwrap();
            let actions = &read.campaign.as_ref().expect("the campaign was read").actions;
            let found = actions.iter().rev().find(|action| action_ids.contains(&action.action_id));
            Ok(found.map(|action| action.action_id.clone()))
        })
    }

    fn action_hit<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, Option<IdempotencyHit>> {
        Box::pin(async move {
            let hit = self.call("action_hit", json!([campaign_id, action_id]))?;
            Ok((!hit.is_null()).then(|| IdempotencyHit {
                payload_hash: text(&hit["payload_hash"]),
                receipt: action_receipt(&hit["receipt"]),
                asked_first: false,
            }))
        })
    }

    fn has_pending_mechanics_action<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, bool> {
        Box::pin(async move {
            Ok(self.call("has_pending_mechanics_action", json!([campaign_id]))?.as_bool().unwrap())
        })
    }

    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, Option<String>> {
        Box::pin(async move { Ok(optional_text(&self.call("current_open_turn", json!([campaign_id]))?)) })
    }

    fn campaign_work_count<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, usize> {
        Box::pin(async move {
            Ok(self.call("campaign_work_count", json!([campaign_id]))?.as_u64().unwrap() as usize)
        })
    }

    fn campaign_session_contexts<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> SequenceFuture<'a, Vec<SessionContext>> {
        Box::pin(async move {
            // The recorded runs read the whole campaign before its sessions.
            self.whole_campaign(campaign_id)?;
            let contexts = self.call("campaign_session_contexts", json!([campaign_id]))?;
            Ok(contexts.as_array().unwrap().iter().map(session).collect())
        })
    }

    fn player_action_markers<'a>(
        &'a self,
        campaign_id: &'a str,
        action_ids: &'a [&'a str],
        kind: &'a str,
    ) -> SequenceFuture<'a, Vec<JsonMap>> {
        Box::pin(async move {
            let markers = self.call("player_action_markers", json!([campaign_id, action_ids, kind]))?;
            Ok(markers.as_array().unwrap().iter().map(object).collect())
        })
    }

    fn player_control_scope<'a>(&'a self, now: &'a CampaignNow) -> SequenceFuture<'a, Option<JsonMap>> {
        Box::pin(async move {
            Ok(self.call("player_control_scope", json!([now_args(now)]))?.as_object().cloned())
        })
    }

    fn resolve_panel_control<'a>(
        &'a self,
        now: &'a CampaignNow,
        source: &'a Json,
        selection: &'a Json,
        _behind: bool,
    ) -> SequenceFuture<'a, ResolvedControl> {
        Box::pin(async move { self.control("resolve_panel_control", now, source, selection) })
    }

    fn resolve_card_control<'a>(
        &'a self,
        now: &'a CampaignNow,
        source: &'a Json,
        selection: &'a Json,
    ) -> SequenceFuture<'a, ResolvedControl> {
        Box::pin(async move { self.control("resolve_card_control", now, source, selection) })
    }

    fn check_player_action<'a>(
        &'a self,
        control: &'a ResolvedControl,
        now: &'a CampaignNow,
        _before: &'a [Json],
    ) -> SequenceFuture<'a, ()> {
        Box::pin(async move {
            let args = json!([tool_args(&control.tool), control.parameters, now_args(now)]);
            self.call("check_player_action", args).map(|_| ())
        })
    }

    fn player_action_preview<'a>(
        &'a self,
        tool: &'a CatalogTool,
        parameters: &'a JsonMap,
        now: &'a CampaignNow,
        source: &'a Json,
        selection: &'a Json,
    ) -> SequenceFuture<'a, Option<JsonMap>> {
        Box::pin(async move {
            let args = json!([tool_args(tool), parameters, now_args(now), source, selection]);
            Ok(self.call("player_action_preview", args)?.as_object().cloned())
        })
    }

    fn declared_panel<'a>(
        &'a self,
        campaign_id: &'a str,
        panel: &'a Json,
    ) -> SequenceFuture<'a, Option<JsonMap>> {
        Box::pin(async move {
            let panels = self.call("campaign_panels", json!([campaign_id]))?;
            let surfaces = panels["surfaces"].as_array().unwrap();
            Ok(surfaces.iter().find(|surface| surface["id"] == *panel).map(object))
        })
    }

    fn player_action_in_owned_work<'a>(
        &'a self,
        request: &'a PlayerActionRequest,
    ) -> SequenceFuture<'a, PlayerActionAnswer> {
        Box::pin(async move {
            let args = json!({
                "campaign_id": request.campaign_id, "source": request.source, "operation_id": request.operation_id,
                "expected_revision": request.expected_revision, "selection": request.selection,
                "session_id": request.session_id, "confirmation": request.confirmation,
                "preview_only": request.preview_only,
            });
            Ok(receipt(&self.call("player_action_in_owned_work", args)?))
        })
    }

    fn append_player_action_references<'a>(
        &'a self,
        session_id: &'a str,
        receipt: &'a ActionReceipt,
    ) -> SequenceFuture<'a, ()> {
        Box::pin(async move {
            self.call("append_player_action_references", json!([session_id, receipt_args(receipt)]))
                .map(|_| ())
        })
    }

    fn catalog<'a>(&'a self, campaign_id: &'a str) -> SequenceFuture<'a, Vec<CatalogTool>> {
        Box::pin(async move {
            let tools = self.call("catalog", json!([campaign_id]))?;
            Ok(tools.as_array().unwrap().iter().map(|record| tool(&self.base, record)).collect())
        })
    }

    fn open_narration_attempts<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: Option<&'a str>,
    ) -> SequenceFuture<'a, Vec<String>> {
        Box::pin(async move {
            let attempts = self.call("attempts", Json::Null)?;
            Ok(attempts
                .as_array()
                .unwrap()
                .iter()
                .filter(|attempt| {
                    attempt["campaign_id"] == campaign_id
                        && attempt["terminal"] == false
                        && turn_id.is_some_and(|turn| attempt["turn_id"] == turn)
                })
                .map(|attempt| text(&attempt["attempt_id"]))
                .collect())
        })
    }

    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> SequenceFuture<'a, ()> {
        Box::pin(async move {
            self.call("bind_narration_action", json!([campaign_id, attempt_id, action_id])).map(|_| ())
        })
    }
}

impl Scripted {
    fn control(
        &self,
        name: &str,
        now: &CampaignNow,
        source: &Json,
        selection: &Json,
    ) -> SequenceResult<ResolvedControl> {
        let record = self.call(name, json!([now_args(now), source, selection]))?;
        Ok(ResolvedControl {
            tool: tool(&self.base, &record["tool"]),
            parameters: object(&record["parameters"]),
            label: text(&record["label"]),
            actor_parameter: optional_text(&record["actor_parameter"]),
        })
    }
}

fn error_record(error: &ActionError) -> Json {
    match error {
        ActionError::Domain(error) => {
            json!({"class": error.python_class(), "message": error.message(), "code": error.code()})
        }
        ActionError::Store(error) => match error.rejection() {
            Some(coded) => {
                json!({"class": coded.error_type.unwrap_or("CommandRejected"), "message": coded.message, "code": coded.code})
            }
            None => json!({"class": "StoreError", "message": error.to_string(), "code": null}),
        },
    }
}

async fn replay(run: &Json, owner: &Scripted) -> Json {
    let keywords = &run["arguments"]["keywords"];
    let positional = &run["arguments"]["positional"];
    let keyword = |key: &str| keywords.get(key).cloned().unwrap_or(Json::Null);
    let from_agent = keywords.get("from_agent").and_then(Json::as_bool).unwrap_or(false);
    let outcome = match run["entry"].as_str().unwrap() {
        "read" => action_sequence(
            owner,
            keywords["session_id"].as_str().unwrap(),
            keywords.get("sequence_id").and_then(Json::as_str),
        )
        .await
        .map(|value| value.map_or(Json::Null, Json::Object)),
        "compose" => {
            let request = ComposeRequest {
                campaign_id: text(&keywords["campaign_id"]),
                session_id: text(&keywords["session_id"]),
                sequence_id: text(&keywords["sequence_id"]),
                expected_revision: keyword("expected_revision"),
                steps: keyword("steps"),
                expected_version: keywords.get("expected_version").cloned().unwrap_or(json!(0)),
            };
            compose_action_sequence(owner, &request, from_agent).await.map(Json::Object)
        }
        "execute" => {
            let request = ExecuteRequest {
                campaign_id: text(&keywords["campaign_id"]),
                session_id: text(&keywords["session_id"]),
                sequence_id: text(&keywords["sequence_id"]),
                expected_version: keyword("expected_version"),
                confirmation: optional_text(&keyword("confirmation")),
            };
            execute_action_sequence(owner, &request, from_agent).await.map(Json::Object)
        }
        "last_attempt_commit" => {
            last_attempt_commit(owner, positional[0].as_str().unwrap(), positional[1].as_str().unwrap())
                .await
                .map(|value| value.map_or(Json::Null, Json::from))
        }
        other => panic!("unknown entry {other}"),
    };
    match outcome {
        Ok(value) => json!({"ok": value}),
        Err(error) => json!({"error": error_record(&error)}),
    }
}

#[test]
fn action_sequence_runs_replay_as_python() {
    let vectors: Json = serde_json::from_str(RUNS).unwrap();
    let runs = vectors["runs"].as_array().unwrap();
    assert!(runs.len() >= 40, "the recording is complete");
    let base = base_tool();
    let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
    let mut failures = Vec::new();
    for run in runs {
        let run = &expand(run, &vectors["shared"]);
        let events: VecDeque<Json> = run["trace"].as_array().unwrap().iter().cloned().collect();
        let owner = Scripted {
            events: Mutex::new(events),
            failure: Mutex::new(None),
            read: Mutex::default(),
            base: base.clone(),
        };
        let actual = runtime.block_on(replay(run, &owner));
        let label = run["label"].as_str().unwrap();
        // A run whose outcome changed on purpose leaves the recorded trace where Rust's behaviour starts
        // to differ, so only its outcome is compared, with the listed one.
        if intended::listed("action_sequence_runs", label).is_some() {
            let expected = intended::expected("action_sequence_runs", label, &actual, &run["outcome"]);
            if let Some(difference) = json_difference(&actual, &expected) {
                failures.push(format!("{label}: {difference}"));
            }
            continue;
        }
        if let Some(failure) = owner.failure.lock().unwrap().take() {
            failures.push(format!("{label}: {failure}"));
            continue;
        }
        let left = owner.events.lock().unwrap().len();
        if left != 0 {
            failures.push(format!(
                "{label}: {left} recorded events left unused; next {:?}",
                owner.events.lock().unwrap().front()
            ));
            continue;
        }
        let expected = intended::expected("action_sequence_runs", label, &actual, &run["outcome"]);
        if let Some(difference) = json_difference(&actual, &expected) {
            failures.push(format!("{label}: {}", difference.chars().take(1500).collect::<String>()));
        }
    }
    let shown: Vec<String> =
        failures.iter().take(15).map(|failure| failure.chars().take(1500).collect()).collect();
    assert!(failures.is_empty(), "{} of {} runs differ:\n{}", failures.len(), runs.len(), shown.join("\n"));
    intended::assert_all_met("action_sequence_runs", 0);
}
