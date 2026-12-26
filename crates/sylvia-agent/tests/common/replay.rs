//! Replaying a traced Python phase or turn: its events checked as the session loop takes them,
//! its callbacks and provider streams answered from the recording, and interned values expanded.

use super::{
    action_command_json, controls_reads, model, opt, session_context, session_record, tool,
    without_mistake_counts,
};
use serde_json::{json, Value as J};
use std::sync::{Arc, Mutex};
use sylvia_agent::campaign_memory::KnowledgeReference;
use sylvia_agent::provider_turn::{TurnEvents, TurnResult};
use sylvia_agent::session_loop::{ProviderControl, ProviderEvent, SessionProviderInput};
use sylvia_agent::stateless_mcp::AuthorityFailure;
use sylvia_base::testing::assert_same_json;
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{ActionReceipt, ActionStatus};
use sylvia_domain::error::{DomainError, MechanicsDetails, MechanicsValidationIssue};
use sylvia_provider::types::{ModelInfo, ProviderResponse, ProviderStreamChunk, PyValue};
use sylvia_provider::{BoxFuture, ChunkStream, Provider, ProviderRequest, ProviderResult};

/// `{"__shared__": key}` written back as the shared value, recursively.
pub fn expand(value: &J, shared: &J) -> J {
    match value {
        J::Object(map) => match map.get("__shared__") {
            Some(J::String(key)) if map.len() == 1 => expand(&shared[key.as_str()], shared),
            _ => J::Object(map.iter().map(|(key, item)| (key.clone(), expand(item, shared))).collect()),
        },
        J::Array(items) => J::Array(items.iter().map(|item| expand(item, shared)).collect()),
        other => other.clone(),
    }
}

/// A vector file's cases, their interned values expanded.
pub fn cases(text: &str) -> Vec<J> {
    let vectors: J = serde_json::from_str(text).expect("vector file is valid JSON");
    let cases = expand(&vectors["cases"], &vectors["shared"]);
    let cases = cases.as_array().expect("cases").clone();
    assert!(!cases.is_empty());
    cases
}

/// `plain(event)` for a `ProviderEvent`.
pub fn event_json(event: &ProviderEvent) -> J {
    let mut value = json!({
        "__class__": "ProviderEvent", "kind": event.kind().as_str(), "text": event.text(),
        "action_command": null, "evidence": null, "message_id": null, "action_feedback": null,
        "response_blocks": null, "response_id": event.response_id(),
    });
    match event {
        ProviderEvent::Evidence { message_id, payload } => {
            value["evidence"] = J::Object(payload.clone());
            value["message_id"] = J::from(message_id.as_str());
        }
        ProviderEvent::Action { command, feedback } => {
            value["action_command"] = action_command_json(command);
            if let Some(feedback) = feedback {
                value["action_feedback"] =
                    json!({"__class__": "ProviderActionFeedback", "rejection": feedback.rejection()});
            }
        }
        ProviderEvent::Talk { response_blocks: Some(blocks), .. } => {
            value["response_blocks"] =
                super::without_speaker_ids(&J::Array(blocks.iter().cloned().map(J::Object).collect()));
        }
        _ => {}
    }
    value
}

/// The session loop's side: each event checked against Python's, and an action answered with
/// the rejection Python's loop wrote back.
pub struct Loop {
    pub expected: Vec<J>,
    pub answers: Vec<J>,
    /// Python's consumer stopped iterating after the last recorded event (the turn ended with
    /// `GeneratorExit`): the sink then refuses that event, as a Rust consumer stops a turn.
    pub closes_after_last: bool,
    /// The events came from a request assembly 0.4.2 dropped (D43): compared with its
    /// refusal wording.
    pub departed: bool,
}

/// The code of the refusal [`Loop`] stops a turn with, where Python's consumer closed it.
pub const CONSUMER_CLOSED: &str = "replay_consumer_closed";

impl Loop {
    /// The recorded events (`phase_event`) and the loop's answers to actions (`action_handled`).
    pub fn new(events: &[J]) -> Self {
        let rows = |name: &str, key: &str| -> Vec<J> {
            events.iter().filter(|event| event["event"] == name).map(|event| event[key].clone()).collect()
        };
        Self {
            expected: rows("phase_event", "value"),
            answers: rows("action_handled", "rejection"),
            closes_after_last: false,
            departed: false,
        }
    }
}

impl TurnEvents for Loop {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, TurnResult<()>> {
        assert!(!self.expected.is_empty(), "Rust emitted an extra event: {}", event_json(&event));
        let expected = self.expected.remove(0);
        let compared =
            |value: &J| if self.departed { super::departed(value) } else { without_mistake_counts(value) };
        assert_eq!(
            serde_json::to_string(&controls_reads(&compared(&event_json(&event)), false)).unwrap(),
            serde_json::to_string(&controls_reads(&compared(&expected), true)).unwrap(),
            "the event differs"
        );
        if let ProviderEvent::Action { feedback: Some(feedback), .. } = &event {
            // A variant's events never reach Python's loop, so nothing answers its actions.
            if !self.answers.is_empty() {
                let answer = self.answers.remove(0);
                feedback.set_rejection(answer.as_object().cloned());
            }
        }
        if self.closes_after_last && self.expected.is_empty() {
            let closed = CodedError::new(CONSUMER_CLOSED, "the consumer stopped the turn");
            return Box::pin(async move { Err(sylvia_agent::provider_turn::TurnFailure::Coded(closed)) });
        }
        Box::pin(async { Ok(()) })
    }
}

/// The recorded callback rows of one name, answered in order.
pub fn callback_rows(events: &[J], name: &str) -> Arc<Mutex<Vec<J>>> {
    Arc::new(Mutex::new(
        events
            .iter()
            .filter(|event| event["event"] == "callback" && event["name"] == name)
            .cloned()
            .collect(),
    ))
}

pub fn next_row(rows: &Mutex<Vec<J>>, name: &str, arguments: J) -> J {
    let mut rows = rows.lock().unwrap();
    assert!(!rows.is_empty(), "Rust called {name} more often than Python");
    let row = rows.remove(0);
    assert_same_json(&arguments, &row["arguments"], format!("{name}'s arguments"));
    row
}

fn text_list(value: &J) -> Vec<String> {
    value
        .as_array()
        .map(|items| items.iter().filter_map(J::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The narrative writer's recorded refusal, a `MechanicsRejected` kept with its fields.
pub fn writer_failure(row: &J) -> AuthorityFailure {
    let raised = &row["raised"];
    let Some(issues) = raised.get("validation_issues").and_then(J::as_array) else {
        return AuthorityFailure::Coded(self::raised(row));
    };
    let issue = |payload: &J| MechanicsValidationIssue {
        path: payload["path"].as_str().unwrap().to_owned(),
        kind: payload["kind"].as_str().unwrap().to_owned(),
        expected_type: payload["expected_type"].as_str().map(str::to_owned),
        actual_type: payload["actual_type"].as_str().map(str::to_owned),
        parent_path: payload["parent_path"].as_str().map(str::to_owned),
        allowed_values: text_list(&payload["allowed_values"]),
        minimum: payload["minimum"].as_number().cloned(),
        maximum: payload["maximum"].as_number().cloned(),
        actual_length: payload["actual_length"].as_i64(),
    };
    let details = MechanicsDetails {
        field_paths: text_list(&raised["field_paths"]),
        validation_issues: issues.iter().map(issue).collect(),
        state_changed: raised["state_changed"].as_bool().unwrap_or(false),
        refusal_reasons: text_list(&raised["refusal_reasons"]),
        derived_facts: Vec::new(),
        missing_subject: false,
    };
    assert_eq!(raised["class"], "MechanicsRejected", "the writer's refusal class");
    AuthorityFailure::Domain(
        DomainError::mechanics_rejected(
            raised["message"].as_str().unwrap(),
            raised["code"].as_str().unwrap(),
            details,
        )
        .expect("a valid recorded refusal"),
    )
}

pub fn raised(row: &J) -> CodedError {
    let raised = &row["raised"];
    CodedError::new(
        raised["code"].as_str().unwrap_or("internal_error"),
        raised["message"].as_str().unwrap_or(""),
    )
    .with_error_type("CommandRejected")
}

/// The provider input's callbacks, each answered from its recorded rows.
pub struct Callbacks {
    rows: [(Arc<Mutex<Vec<J>>>, &'static str); 3],
}

impl Callbacks {
    /// Give `input` the narrative writer, knowledge searcher and reference reader Python's had.
    pub fn install(events: &[J], input: &mut SessionProviderInput) -> Self {
        let control = Arc::clone(&input.control);
        // The test cancelled the turn's control while this callback ran (`cancelled`).
        let cancel_if = move |row: &J| {
            if row["cancelled"] == true {
                let _ = control.cancel();
            }
        };
        let cancel_writer = cancel_if.clone();
        let cancel_search = cancel_if.clone();
        let cancel_read = cancel_if;
        let writer = callback_rows(events, "narrative_writer");
        let rows = Arc::clone(&writer);
        input.narrative_writer = Some(Arc::new(move |parameters: JsonMap| {
            let row = next_row(&rows, "narrative_writer", json!([parameters]));
            cancel_writer(&row);
            Box::pin(async move {
                if row.get("raised").is_some() {
                    return Err(writer_failure(&row));
                }
                Ok(row["result"].as_object().cloned().unwrap())
            })
        }));
        let search = callback_rows(events, "knowledge_searcher");
        let rows = Arc::clone(&search);
        input.knowledge_searcher = Some(Arc::new(move |query, sources, limit, offset| {
            let row = next_row(&rows, "knowledge_searcher", json!([query, sources, limit, offset]));
            cancel_search(&row);
            Box::pin(async move {
                if row.get("raised").is_some() {
                    return Err(raised(&row));
                }
                Ok(row["result"].as_object().cloned().unwrap())
            })
        }));
        let read = callback_rows(events, "reference_reader");
        let rows = Arc::clone(&read);
        input.reference_reader = Some(Arc::new(move |source, path| {
            let row = next_row(&rows, "reference_reader", json!([source, path]));
            cancel_read(&row);
            Box::pin(async move {
                if row.get("raised").is_some() {
                    return Err(raised(&row));
                }
                Ok(row["result"].as_object().cloned().unwrap())
            })
        }));
        Self {
            rows: [(writer, "narrative_writer"), (search, "knowledge_searcher"), (read, "reference_reader")],
        }
    }

    /// Every recorded callback was made.
    pub fn check(&self, name: &str) {
        for (rows, callback) in &self.rows {
            assert!(rows.lock().unwrap().is_empty(), "{name}: Rust called {callback} less often than Python");
        }
    }
}

/// Give `input` a catalog supplier answering each request with Python's recorded catalog.
pub fn install_catalogs(events: &[J], input: &mut SessionProviderInput) {
    let catalogs: Arc<Mutex<Vec<J>>> =
        Arc::new(Mutex::new(events.iter().filter(|event| event["event"] == "catalog").cloned().collect()));
    let control = Arc::clone(&input.control);
    input.catalog_supplier = Some(Arc::new(move |request_id: String| {
        let next = {
            let mut catalogs = catalogs.lock().unwrap();
            assert!(!catalogs.is_empty(), "Rust asked for more catalogs than Python");
            catalogs.remove(0)
        };
        assert_eq!(next["request_id"].as_str(), Some(request_id.as_str()), "the catalog request id");
        if next["cancelled"] == true {
            // The test cancelled the turn's control while its catalog was read.
            let _ = control.cancel();
        }
        let tools = next["result"].as_array().unwrap().iter().map(tool).collect();
        Box::pin(async move { Ok(tools) })
    }));
}

/// `plain(ActionReceipt)` read back.
pub fn action_receipt(value: &J) -> ActionReceipt {
    ActionReceipt {
        campaign_id: value["campaign_id"].as_str().unwrap().to_owned(),
        action_id: value["action_id"].as_str().unwrap().to_owned(),
        status: ActionStatus::parse(value["status"].as_str().unwrap()).unwrap(),
        result: super::map(&value["result"]),
        resulting_revision: value["resulting_revision"].as_i64().unwrap(),
    }
}

/// The provider input a trace's `dump_input` gives, without its callbacks.
pub fn provider_input(input: &J) -> SessionProviderInput {
    let control = Arc::new(ProviderControl::new());
    if input["cancelled"].as_bool() == Some(true) {
        control.cancel().unwrap();
    }
    let catalog =
        input["catalog"].as_array().map(|tools| tools.iter().map(tool).collect()).unwrap_or_default();
    let mut provider_input = SessionProviderInput::new(
        session_record(&input["session"]),
        session_context(&input["history"]),
        catalog,
        control,
    );
    provider_input.basis_message_id = opt(&input["basis_message_id"]);
    provider_input.recovery_kind = opt(&input["recovery_kind"]);
    provider_input.retry_action_receipt =
        (!input["retry_action_receipt"].is_null()).then(|| action_receipt(&input["retry_action_receipt"]));
    provider_input
}

fn chunk(value: &J) -> ProviderStreamChunk {
    let text = |key: &str| value[key].as_str().unwrap_or("").to_owned();
    let opt = |key: &str| value[key].as_str().map(str::to_owned);
    ProviderStreamChunk {
        content: text("content"),
        reasoning_content: text("reasoning_content"),
        tool_call_delta: (!value["tool_call_delta"].is_null()).then(|| value["tool_call_delta"].clone()),
        finish_reason: (!value["finish_reason"].is_null())
            .then(|| PyValue::from_json(value["finish_reason"].clone())),
        anthropic_content: value["anthropic_content"].as_array().cloned(),
        chat_completion_metadata: value["chat_completion_metadata"].as_object().cloned(),
        provider_reported_reasoning_effort: opt("provider_reported_reasoning_effort"),
        provider_reported_service_tier: opt("provider_reported_service_tier"),
    }
}

/// The recorded streams: each request's chunks, in order, then the error a failed one ended with
/// (`provider_chunk_error`, its class, message and fields).
fn streams(events: &[J]) -> Vec<Vec<J>> {
    let mut streams: Vec<Vec<J>> = Vec::new();
    for event in events {
        match event["event"].as_str() {
            Some("provider_stream") => streams.push(Vec::new()),
            Some("provider_chunk") | Some("provider_chunk_error") | Some("native_collected") => {
                streams.last_mut().unwrap().push(event.clone());
            }
            // A stream the turn left open (a Stop on another thread cancelled its control and the
            // turn returned): marked last in it, `after` streams from the end.
            Some("provider_stream_abandoned") => {
                let at = streams.len() - 1 - event["after"].as_u64().unwrap() as usize;
                streams[at].push(event.clone());
            }
            _ => {}
        }
    }
    streams
}

/// A recorded `NativeCollection`.
fn native_collection(value: &J) -> sylvia_provider::claude::transcript::NativeCollection {
    let leak = |text: &str| -> &'static str { Box::leak(text.to_owned().into_boxed_str()) };
    sylvia_provider::claude::transcript::NativeCollection {
        status: leak(value["status"].as_str().unwrap()),
        records: value["records"].as_array().cloned().unwrap_or_default(),
        reason: value["reason"].as_str().map(leak),
        answer: (!value["answer"].is_null()).then(|| value["answer"].clone()),
    }
}

/// A recorded provider stream's failure, rebuilt in its class.
fn stream_failure(row: &J) -> sylvia_provider::error::ProviderError {
    use sylvia_provider::error::{ErrorKind, ProviderError};
    let class = row["class"].as_str().unwrap();
    let kind = ErrorKind::ALL
        .into_iter()
        .find(|kind| kind.class_name() == class)
        .unwrap_or_else(|| panic!("a recorded stream failed with {class}, not a provider error"));
    let fields = &row["fields"];
    assert!(
        fields.get("continuation").is_none_or(J::is_null),
        "a recorded continuation-required failure would need its continuation rebuilt"
    );
    let mut error = ProviderError::new(kind, row["message"].as_str().unwrap());
    error.retry_after = fields["retry_after"].as_f64();
    error.accepted_message_id = opt(&fields["accepted_message_id"]);
    error
}

/// The GM provider: answers each stream with the next recorded one and records the request.
pub struct Scripted {
    /// `None` for a test provider without `model_info`, as Python's `Provider` default is.
    model: Option<ModelInfo>,
    streams: Mutex<Vec<Vec<J>>>,
    requests: Mutex<Vec<J>>,
    /// The `set_audit_context` payloads Rust gave, in order.
    audits: Mutex<Vec<J>>,
    /// Signalled when Rust sends the request whose recorded stream the test ended with its own
    /// exception (a scripted provider run out of rounds): the turn stops there, as Python's did.
    pub stopped: Arc<tokio::sync::Notify>,
    /// `release_idle` calls Rust's turn made (a turn that ends unnarrated releases the provider).
    pub releases: Mutex<usize>,
    /// Departure D43: 0.4.1's requests came from an assembly 0.4.2 dropped
    /// ([`super::Recorded::departed`]), so only their number is compared.
    pub departed: std::sync::atomic::AtomicBool,
    /// The running turn's control, cancelled where Python's was cancelled while a stream it left
    /// open was running.
    control: Mutex<Option<Arc<ProviderControl>>>,
}

/// Whether a recorded stream failure is one of the provider's own errors (a test's scripted
/// provider may end a turn with another exception, such as its `AssertionError`).
fn provider_class(class: &str) -> bool {
    sylvia_provider::error::ErrorKind::ALL.into_iter().any(|kind| kind.class_name() == class)
}

impl Scripted {
    pub fn new(model_info: &J, events: &[J]) -> Self {
        Self {
            model: (!model_info.is_null()).then(|| model(model_info)),
            streams: Mutex::new(streams(events)),
            requests: Mutex::default(),
            audits: Mutex::default(),
            stopped: Arc::new(tokio::sync::Notify::new()),
            releases: Mutex::new(0),
            departed: std::sync::atomic::AtomicBool::new(false),
            control: Mutex::default(),
        }
    }

    /// The control of the turn about to run.
    pub fn bind_control(&self, control: &Arc<ProviderControl>) {
        *self.control.lock().unwrap() = Some(Arc::clone(control));
    }

    /// The requests sent so far (messages, tools, timeout, options).
    pub fn sent(&self) -> Vec<J> {
        self.requests.lock().unwrap().clone()
    }

    /// Rust sent Python's requests (messages, tools, timeout, options), all of them.
    pub fn check(&self, name: &str, events: &[J]) {
        if self.departed.load(std::sync::atomic::Ordering::Relaxed) {
            // Departure D43: Rust's requests send one tool list on the ledger, where 0.4.1's
            // legacy assembly or tool list of each round sent others; only their number is
            // compared.
            let python = events.iter().filter(|event| event["event"] == "provider_stream").count();
            assert_eq!(self.requests.lock().unwrap().len(), python, "{name}: the number of requests");
            return;
        }
        let sent: Vec<J> = events
            .iter()
            .filter(|event| event["event"] == "provider_stream")
            .map(|event| {
                json!({"messages": event["messages"], "tools": event["tools"], "timeout": event["timeout"], "options": event["options"]})
            })
            .collect();
        assert_eq!(
            super::text(&controls_reads(
                &super::without_address(&without_mistake_counts(&without_pending_intent_campaign_file(
                    self.requests.lock().unwrap().clone()
                ))),
                false
            )),
            super::text(&controls_reads(
                &without_mistake_counts(&without_pending_intent_campaign_file(sent)),
                true
            )),
            "{name}: the requests"
        );
        // Each request's Full Audit context, as Python's provider was given it.
        let audited: Vec<J> = events
            .iter()
            .filter(|event| event["event"] == "audit_context")
            .map(|event| event["context"].clone())
            .collect();
        sylvia_base::testing::assert_same_json(
            &controls_reads(&without_mistake_counts(&J::Array(self.audits.lock().unwrap().clone())), false),
            &controls_reads(&without_mistake_counts(&J::Array(audited)), true),
            format!("{name}: the audit contexts"),
        );
    }
}

/// Differences row 70 (#822): a request whose latest player-boundary control says the declared
/// action is still pending also offers Rust's Campaign File update, which Python withheld until
/// the action resolved; such requests are compared without it.
fn without_pending_intent_campaign_file(requests: Vec<J>) -> J {
    J::Array(
        requests
            .into_iter()
            .map(|mut request| {
                let pending = request["messages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|message| message["content"].as_str())
                    .rfind(|content| content.starts_with("SYLVIA_GM_PLAYER_BOUNDARY_NARRATION"))
                    .is_some_and(|content| content.contains("\"declared_player_intent_pending\":true"));
                if let (true, Some(tools)) = (pending, request["tools"].as_array_mut()) {
                    tools.retain(|tool| {
                        !tool["function"]["name"]
                            .as_str()
                            .is_some_and(|name| name.ends_with("update_campaign_file"))
                    });
                }
                request
            })
            .collect(),
    )
}

impl Provider for Scripted {
    fn model_info(&self) -> Option<&ModelInfo> {
        self.model.as_ref()
    }
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        unreachable!("no recorded round compacts")
    }
    fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
        self.requests.lock().unwrap().push(json!({
            "messages": request.messages, "tools": request.tools, "timeout": request.timeout, "options": request.options,
        }));
        let chunks = {
            let mut streams = self.streams.lock().unwrap();
            assert!(!streams.is_empty(), "Rust sent more requests than Python");
            streams.remove(0)
        };
        let stops = chunks.last().is_some_and(|row| {
            row["event"] == "provider_chunk_error" && !provider_class(row["class"].as_str().unwrap())
        });
        if let Some(abandoned) =
            chunks.last().filter(|row| row["event"] == "provider_stream_abandoned").cloned()
        {
            // Python's turn left this stream open: its control was cancelled from another thread
            // while the stream ran, and the turn returned. Rust's gets the chunks, the same
            // cancellation, then a stream that never ends.
            use futures_util::StreamExt as _;
            let before: Vec<ProviderResult<ProviderStreamChunk>> =
                chunks[..chunks.len() - 1].iter().map(|row| Ok(chunk(&row["chunk"]))).collect();
            let control = self.control.lock().unwrap().clone();
            return Box::pin(futures_util::stream::iter(before).chain(futures_util::stream::once(
                async move {
                    if abandoned["cancelled"] == true {
                        let _ = control.expect("a bound control").cancel();
                    }
                    std::future::pending::<()>().await;
                    unreachable!("the abandoned stream is dropped")
                },
            )));
        }
        if stops {
            // The test's own exception ended Python's turn while this stream ran: Rust's turn
            // stops at the same request (its chunks before the exception are given first).
            use futures_util::StreamExt as _;
            let before: Vec<ProviderResult<ProviderStreamChunk>> =
                chunks[..chunks.len() - 1].iter().map(|row| Ok(chunk(&row["chunk"]))).collect();
            let stopped = Arc::clone(&self.stopped);
            return Box::pin(futures_util::stream::iter(before).chain(futures_util::stream::once(
                async move {
                    stopped.notify_one();
                    std::future::pending::<()>().await;
                    unreachable!("the stopped turn is dropped")
                },
            )));
        }
        // Claude Code's provider takes the context ledger's native route for its request and
        // hands it what the CLI's session file held (`native_collected`), in the stream's order.
        let route = chunks
            .iter()
            .any(|row| row["event"] == "native_collected")
            .then(sylvia_provider::claude::transcript::take_native_route)
            .flatten();
        use futures_util::StreamExt as _;
        let control = self.control.lock().unwrap().clone();
        // `cancelled` on a chunk: Python's control was cancelled by the time that chunk arrived,
        // and Python's consumer took the chunk before it next checked the control. So the
        // replay cancels after giving that chunk: before the next one, or at the stream's end.
        let mut chunks = chunks;
        if chunks.last().is_some_and(|row| row["cancelled"] == true) {
            chunks.push(json!({"event": "cancel_at_end"}));
        }
        let mut cancel_next = false;
        let flags: Vec<bool> = chunks
            .iter()
            .map(|row| {
                let cancel = cancel_next;
                cancel_next = row["cancelled"] == true;
                cancel
            })
            .collect();
        Box::pin(
            futures_util::stream::iter(chunks.into_iter().zip(flags))
                .then(move |(row, cancel)| {
                    let route = route.clone();
                    let control = control.clone();
                    async move {
                        if cancel {
                            // Let the consumer take the chunk already sent first, as Python's
                            // did: its loop checks the control only before each wait.
                            for _ in 0..16 {
                                tokio::task::yield_now().await;
                            }
                            if let Some(control) = &control {
                                let _ = control.cancel();
                            }
                        }
                        if row["event"] == "cancel_at_end" {
                            return None;
                        }
                        if row["event"] == "native_collected" {
                            if let Some(on_collected) = route.and_then(|route| route.on_collected) {
                                on_collected(native_collection(&row["result"])).await;
                            }
                            return None;
                        }
                        Some(if row["event"] == "provider_chunk_error" {
                            Err(stream_failure(&row))
                        } else {
                            Ok(chunk(&row["chunk"]))
                        })
                    }
                })
                .filter_map(std::future::ready),
        )
    }
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
    fn release_idle(&self) -> BoxFuture<'_, ()> {
        *self.releases.lock().unwrap() += 1;
        Box::pin(async {})
    }
    fn set_audit_context(&self, context: &JsonMap) -> bool {
        self.audits.lock().unwrap().push(J::Object(context.clone()));
        true
    }
}

/// Lane 3's `rank_references`, as the owner gives the request assembly (`sylvia-owner`'s
/// preflight), for a recording whose campaign has knowledge facts.
pub fn rank(query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    let candidates: Vec<sylvia_app::knowledge_search::KnowledgeReference> = references
        .iter()
        .map(|reference| sylvia_app::knowledge_search::KnowledgeReference {
            result: reference.result.clone(),
            identity: reference.identity.clone(),
            body: reference.body.clone(),
        })
        .collect();
    sylvia_app::knowledge_search::rank_references(query, &candidates)
        .map_err(|error| CodedError::new("internal_error", error.to_string()))
}

/// A rank function for a campaign without knowledge facts.
pub fn no_facts(_query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    assert!(references.is_empty(), "the recorded campaign has no facts");
    Ok(Vec::new())
}

/// The recorded `uuid4` values, drawn in order.
pub fn uuids(events: &[J]) -> Arc<Mutex<Vec<String>>> {
    Arc::new(Mutex::new(
        events
            .iter()
            .filter(|event| event["event"] == "uuid")
            .map(|event| event["hex"].as_str().unwrap().to_owned())
            .collect(),
    ))
}

/// The environment the adapter was built in (`__env__`: the context mode and tool list a test
/// set), or none recorded.
pub fn environment(adapter: &J, model: Option<&ModelInfo>) -> sylvia_provider::config::env::Environment {
    let pairs: Vec<(String, Option<String>)> = adapter["__env__"]
        .as_object()
        .map(|env| env.iter().map(|(key, value)| (key.clone(), value.as_str().map(str::to_owned))).collect())
        .unwrap_or_default();
    super::traced_environment(pairs, model)
}

/// The adapter Python's turn ran with: its recorded arguments, owner, provider and identities.
pub fn adapter(
    case: &J,
    owner: &Arc<super::Recorded>,
    provider: &Arc<Scripted>,
    ids: &Arc<Mutex<Vec<String>>>,
) -> Arc<sylvia_agent::provider_session::context::ProviderSessionAdapter> {
    use sylvia_agent::owner_port::{OpeningReads, TurnOwner};
    let args = &case["adapter"];
    let draw = Arc::clone(ids);
    let adapter = sylvia_agent::provider_session::context::ProviderSessionAdapter::new(
        Arc::clone(owner) as Arc<dyn OpeningReads>,
        Arc::clone(provider) as Arc<dyn Provider>,
        args["owner_id"].as_str().unwrap(),
        opt(&args["gm_system_prompt"]),
        120.0,
        opt(&args["campaign_plan_text"]),
        args["campaign_plan"].as_object().cloned(),
        args["campaign_knowledge"].as_object().cloned(),
        &environment(args, provider.model_info()),
    )
    .expect("the recorded adapter inputs are valid")
    .with_turn_owner(Arc::clone(owner) as Arc<dyn TurnOwner>, Arc::new(rank))
    .with_record_warning(Arc::new(|_: &str| {}))
    .with_ids(Arc::new(move || {
        let mut ids = draw.lock().unwrap();
        assert!(!ids.is_empty(), "Rust drew more uuid4 values than Python");
        let drawn = ids.remove(0);
        // `AUDIT_UUID_TRACE=1`: where Rust drew each identity, to place a different order.
        if std::env::var_os("AUDIT_UUID_TRACE").is_some() {
            let trace = std::backtrace::Backtrace::force_capture().to_string();
            let frames: Vec<&str> = trace
                .lines()
                .filter(|line| line.contains("sylvia_agent::") && !line.contains("replay::"))
                .take(3)
                .collect();
            eprintln!("uuid {drawn} drawn at {frames:?}");
        }
        drawn
    }));
    // D43: 0.4.1's legacy assembly drew no ledger identities, so the ledger draws its own here.
    Arc::new(if owner.legacy_trace { adapter.with_ledger_ids(super::departed_ledger_ids()) } else { adapter })
}

/// A phase's or turn's ending against Python's: done, or its refusal's class, code and message.
pub fn check_ending(
    name: &str,
    outcome: Result<(), sylvia_agent::provider_turn::TurnFailure>,
    raised: Option<&J>,
) {
    use sylvia_agent::provider_turn::TurnFailure;
    match (outcome, raised) {
        (Ok(()), None) => {}
        (Err(TurnFailure::Coded(error)), Some(raised)) if raised["class"] != "GeneratorExit" => {
            assert_eq!(
                J::from(error.error_type.unwrap_or("CommandRejected")),
                raised["class"],
                "{name}: the class"
            );
            // An uncaught exception has no `code`; the owner reports it as `internal_error`, with its
            // fixed reply text. Its own text is Sylvia's since values are read by type (#628, VA1),
            // so only a refusal's message is compared.
            let code = raised["code"].as_str().unwrap_or("internal_error");
            assert_eq!(error.code.as_str(), code, "{name}: the code");
            if code != "internal_error" {
                assert_eq!(J::from(error.message.as_str()), raised["message"], "{name}: the message");
            }
        }
        // Python's consumer closed the generator after its last event; Rust's stopped it there.
        (Err(TurnFailure::Coded(error)), Some(raised)) if raised["class"] == "GeneratorExit" => {
            assert_eq!(
                error.code.as_str(),
                CONSUMER_CLOSED,
                "{name}: the turn ends where its consumer stopped"
            );
        }
        (Err(TurnFailure::Provider(error)), Some(raised)) => {
            assert_eq!(J::from(error.kind.class_name()), raised["class"], "{name}: the class");
            assert_eq!(J::from(error.message.as_str()), raised["message"], "{name}: the message");
        }
        (outcome, raised) => panic!("{name}: got {outcome:?}, Python raised {raised:?}"),
    }
}

/// A recorded setup variant that is not replayed since values are read by type (#628): its entry
/// in `vectors/intended_628.json` under the test `turn_setup`, keyed by the variant and saying
/// why. Such a variant's saved values are damaged on purpose, so Rust's owner calls or ending
/// diverge from Python's at once.
pub fn not_replayed(name: &str) -> bool {
    let entries: J = serde_json::from_str(include_str!("../vectors/intended_628.json")).expect("a JSON list");
    entries.as_array().into_iter().flatten().any(|entry| {
        entry["test"] == "turn_setup"
            && entry["case"].as_str().is_some_and(|variant| name.ends_with(&format!("({variant})")))
            && entry["row"].as_str().is_some_and(|row| row.starts_with("VA"))
            && entry["now"].get("not_replayed").is_some()
    })
}

/// One recorded turn (`_turn_events` whole) replayed through `turn_events`, answered as Python's
/// was: every owner call, `uuid4` value, catalog, callback and provider stream in order. Rust
/// must send Python's provider requests, emit Python's events and end as Python's turn ended.
pub async fn replay_turn(name: &str, case: &J) {
    replay_turn_group(&[(name.to_owned(), case.clone())]).await;
}

/// The owner methods a turn's stand-in owner lacked that the tracer did not answer itself.
/// During a traced turn, the generator answers each read Python makes only `if callable(...)`
/// with Python's fallback value and logs it as a call (`STAND_IN_ANSWERS`), so Rust's read is
/// answered from the recording; only the others count as lacking.
fn turn_lacks(first: &J) -> J {
    const STAND_IN_ANSWERS: [&str; 15] = [
        "model_context_owner",
        "player_action_context",
        "ruleset_gm_operating_guide",
        "action_sequence_response_results",
        "actor_decision_request",
        "campaign_preparation_boundary",
        "model_decision_boundary",
        "record_admin_full_audit",
        "record_mechanics_diagnostic",
        "provider_continuation",
        "accepted_campaign_plan",
        "session_context",
        "campaign_knowledge_catalog",
        "player_action_response_context",
        "canonical_replay",
    ];
    J::Array(
        first["owner_lacks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|name| !STAND_IN_ANSWERS.contains(&name.as_str().unwrap_or("")))
            .cloned()
            .collect(),
    )
}

/// The turns one Python adapter ran, in order, on one Rust adapter: its caches (legacy alias
/// changes, context ledgers, working contexts) carry from turn to turn as Python's did. The
/// owner, identities and provider streams of all of them are answered in order. Returns the D43
/// allowances the owner used.
pub async fn replay_turn_group(cases: &[(String, J)]) -> std::collections::BTreeSet<&'static str> {
    let all: Vec<J> = cases.iter().flat_map(|(_, case)| case["events"].as_array().unwrap().clone()).collect();
    let (first_name, first) = &cases[0];
    let provider = Arc::new(Scripted::new(&first["model"], &all));
    let owner = super::Recorded::new(&all)
        .lacking(&turn_lacks(first))
        .with_assembly(&first["adapter"], provider.model_info());
    let departed = owner.departed();
    provider.departed.store(departed, std::sync::atomic::Ordering::Relaxed);
    let owner = Arc::new(owner);
    let ids = uuids(&all);
    let adapter = adapter(first, &owner, &provider, &ids);
    for (name, case) in cases {
        let events = case["events"].as_array().unwrap();
        let recorded = &case["input"];
        let mut input = provider_input(recorded);
        let callbacks = Callbacks::install(events, &mut input);
        if !recorded["has_reference_reader"].as_bool().unwrap() {
            input.reference_reader = None;
        }
        if recorded["has_catalog_supplier"].as_bool().unwrap() {
            install_catalogs(events, &mut input);
        }
        provider.bind_control(&input.control);
        let mut sink = Loop::new(events);
        sink.closes_after_last = case["raised"]["class"] == "GeneratorExit";
        sink.departed = departed;
        let stopped = Arc::clone(&provider.stopped);
        let turn = sylvia_agent::provider_turn::turn::turn_events(
            &adapter,
            &input,
            case["turn_id"].as_str().unwrap(),
            &mut sink,
        );
        let outcome = tokio::select! {
            outcome = turn => Some(outcome),
            () = stopped.notified() => None,
        };
        match outcome {
            Some(outcome) => check_ending(name, outcome, case.get("raised")),
            // The test's exception ended Python's turn at this request; Rust's stopped there.
            None => assert!(
                case["raised"]["class"].as_str().is_some_and(|class| !provider_class(class)),
                "{name}: Rust's turn stopped where Python's did not"
            ),
        }
        assert!(sink.expected.is_empty(), "{name}: Rust emitted fewer events than Python");
        callbacks.check(name);
    }
    owner.check(first_name);
    assert!(ids.lock().unwrap().is_empty(), "{first_name}: Rust drew fewer uuid4 values than Python");
    provider.check(first_name, &all);
    // The release is asked for without waiting (a spawned task); let it run, then count. Traces
    // made before releases were recorded carry none, and are not counted.
    let expected = all.iter().filter(|row| row["event"] == "provider_release").count();
    if cases.iter().any(|(_, case)| case["releases_recorded"] == true) {
        for _ in 0..8 {
            tokio::task::yield_now().await;
        }
        assert_eq!(*provider.releases.lock().unwrap(), expected, "{first_name}: the provider releases");
    }
    owner.departures()
}

/// A test, its adapter instance, and the named cases that ran on it.
type AdapterGroup = (String, J, Vec<(String, J)>);

/// Each test's cases grouped by the adapter they ran on (`adapter_instance`), in recorded order.
pub fn adapter_groups(cases: Vec<J>) -> Vec<Vec<(String, J)>> {
    let mut groups: Vec<AdapterGroup> = Vec::new();
    for case in cases {
        let name = case["scenario"].as_str().unwrap().to_owned();
        let test = case["test"].to_string();
        let instance = case["adapter_instance"].clone();
        match groups.iter_mut().find(|(t, i, _)| *t == test && *i == instance && !instance.is_null()) {
            Some((_, _, group)) => group.push((name, case)),
            None => groups.push((test, instance, vec![(name, case)])),
        }
    }
    groups.into_iter().map(|(_, _, group)| group).collect()
}

/// One audit case run to its end on its own runtime. With `AUDIT_KEEP_GOING` set, a failing case
/// is recorded in `failures` (its panic message) and the next one runs; otherwise it fails the
/// test at once.
pub fn guarded(name: &str, failures: &mut Vec<String>, case: impl FnOnce()) {
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(case));
    if let Err(panic) = outcome {
        if std::env::var_os("AUDIT_KEEP_GOING").is_none() {
            std::panic::resume_unwind(panic);
        }
        let message = panic
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| panic.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap_or_default();
        let first = message.lines().next().unwrap_or_default().chars().take(400).collect::<String>();
        failures.push(format!("{name}\n    {first}"));
    }
}

/// `future` run to its end on a fresh current-thread runtime.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread().enable_all().build().expect("a runtime").block_on(future)
}

/// The cases that failed under `AUDIT_KEEP_GOING`, listed; none passes.
pub fn report(failures: &[String]) {
    assert!(failures.is_empty(), "{} cases failed:\n{}", failures.len(), failures.join("\n"));
}
