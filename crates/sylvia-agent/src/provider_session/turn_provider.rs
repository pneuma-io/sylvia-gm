//! The session provider a GM turn runs, and the narrator a manual Retry runs.
//!
//! - **A turn** runs [`crate::provider_turn::turn`] with the loop's events.
//! - **Retry** is narration only: a request from the GM's messages and the canonical Retry data
//!   that can call no tool, its player-visible prose emitted as TALK. A tool call is answered
//!   with a tool error and counted as a mistake (differences D44). Its controls are
//!   `retry_texts.json`.

use super::context::ProviderSessionAdapter;
use super::request::{contains_serialized_tool_call, release_provider_idle_soon};
use super::tagged::{Tagged, LEDGER_ENTRY_KEY};
use super::texts::player_turn_text;
use crate::native_continuation::attach_chat_metadata;
use crate::owner_port::{AuthorityFailure, NarrationStream};
use crate::provider_turn::mistakes::{ask_player, AfterMistake, Mistake, Mistakes};
use crate::provider_turn::turn::turn_events;
use crate::provider_turn::{TurnEvents, TurnFailure, TurnResult};
use crate::session_loop::campaign::resolve_retry_basis_message;
use crate::session_loop::campaign::RetryNarrator;
use crate::session_loop::{
    ProviderControl, ProviderEvent, SessionEvents, SessionFailure, SessionProvider, SessionProviderError,
    SessionProviderInput,
};
use serde_json::{json, Value as Json};
use std::sync::{Arc, OnceLock};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{ProseChannel, RetryNarrationInput};
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::SessionMessageKind;
use sylvia_provider::tool_delta::parse_tool_call_delta;
use sylvia_provider::BoxFuture;

/// The provider `for_turn` gives.
struct TurnProvider {
    adapter: Arc<ProviderSessionAdapter>,
    turn_id: String,
}

/// The loop's events, as the turn phases emit them. The phase stops at a failed emit, and the
/// loop is given back exactly the error its handler raised (an `AgentLoopError` and its reason
/// included).
struct LoopEvents<'a> {
    events: &'a mut dyn SessionEvents,
    raised: Option<SessionProviderError>,
}

impl TurnEvents for LoopEvents<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, TurnResult<()>> {
        Box::pin(async move {
            let Err(error) = self.events.emit(event).await else { return Ok(()) };
            let failure = match &error.error {
                SessionFailure::Turn(failure) => failure.clone(),
                SessionFailure::AgentLoop { reason, message } => {
                    TurnFailure::Coded(CodedError::new(reason.as_str(), message.as_str()))
                }
            };
            self.raised = Some(error);
            Err(failure)
        })
    }
}

impl SessionProvider for TurnProvider {
    fn run<'a>(
        &'a self,
        input: SessionProviderInput,
        events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        Box::pin(async move {
            // `for_turn` raises this when it is called; both callers run the provider at once.
            if self.turn_id.is_empty() {
                let error =
                    CodedError::new("internal_error", "Provider session TURN identity must be nonempty")
                        .with_error_type("ValueError");
                return Err(error.into());
            }
            let mut events = LoopEvents { events, raised: None };
            match turn_events(&self.adapter, &input, &self.turn_id, &mut events).await {
                Ok(()) => Ok(()),
                Err(failure) => Err(events.raised.take().unwrap_or_else(|| failure.into())),
            }
        })
    }
}

/// The narrator `for_retry` gives.
struct RetryProvider {
    adapter: Arc<ProviderSessionAdapter>,
    /// Checked nonempty, as `for_retry` refuses an empty one.
    model_id: String,
    provider_input: SessionProviderInput,
    control: Arc<ProviderControl>,
}

impl RetryNarrator for RetryProvider {
    fn narrate<'a>(
        &'a self,
        input: RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>> {
        Box::pin(async move {
            // `narrator`: any failure asks the provider to release what it keeps between requests.
            let outcome = self.narrate_retry(input, stream).await;
            if outcome.is_err() {
                release_provider_idle_soon(Arc::clone(&self.adapter.provider));
            }
            outcome
        })
    }
}

fn retry_texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("retry_texts.json")).expect("exported texts are JSON")
    })
}

fn retry_text(key: &str) -> &'static str {
    retry_texts()[key].as_str().expect("an exported Retry control")
}

fn rejected(message: &str, code: &str) -> CodedError {
    CodedError::new(code, message).with_error_type("CommandRejected")
}

fn system(content: String) -> Tagged {
    let mut message = JsonMap::new();
    message.insert("role".into(), "system".into());
    message.insert("content".into(), content.into());
    Tagged::plain(message)
}

impl RetryProvider {
    async fn narrate_retry(
        &self,
        input: RetryNarrationInput,
        stream: &mut dyn NarrationStream,
    ) -> Result<(), SessionFailure> {
        let failure = |error: CodedError| SessionFailure::Turn(TurnFailure::Coded(error));
        // `for_retry` raises this when it is called; its callers run the narrator at once.
        if self.model_id.is_empty() {
            return Err(failure(
                CodedError::new("internal_error", "Provider retry model identity must be nonempty")
                    .with_error_type("ValueError"),
            ));
        }
        let history = &self.provider_input.history;
        let receipt = input.action_receipt.as_ref();
        let basis = resolve_retry_basis_message(history, &input.failed_attempt_id).map_err(failure)?;
        let opening = basis.kind() == SessionMessageKind::Evidence
            && basis.content().get("kind").and_then(Json::as_str) == Some("campaign_start");
        if basis.kind() == SessionMessageKind::User && receipt.is_none() {
            return Err(failure(rejected(
                "Uncommitted player action requires a full mechanics-capable retry",
                "command_rejected",
            )));
        }
        let terminal = history.messages.iter().find(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content().get("kind").and_then(Json::as_str) == Some("session_attempt_terminal")
                && message.content().get("attempt_id").and_then(Json::as_str)
                    == Some(input.failed_attempt_id.as_str())
        });
        let exact_player_action = if basis.kind() == SessionMessageKind::User {
            player_turn_text(basis.content())
        } else {
            String::new()
        };
        let recovery_kind = if receipt.is_some() {
            "post_mechanics_narration"
        } else if opening {
            "opening"
        } else {
            "uncommitted_player_action"
        };
        let action_receipt = receipt.map_or(Json::Null, |receipt| {
            json!({
                "campaign_id": receipt.campaign_id,
                "action_id": receipt.action_id,
                "status": receipt.status.as_str(),
                "result": receipt.result,
                "resulting_revision": receipt.resulting_revision,
            })
        });
        let safe_basis = json!({
            "campaign_id": input.campaign_id,
            "interruption_id": input.interruption_id,
            "retry_id": input.retry_id,
            "failed_attempt_id": input.failed_attempt_id,
            "canonical_high_water": input.canonical_high_water,
            "turn_id": input.turn_id,
            "input_id": basis.content().get("input_id").cloned().unwrap_or(Json::Null),
            "input_kind": basis.content().get("input_kind").cloned().unwrap_or(Json::Null),
            "original_player_action": exact_player_action,
            "recovery_kind": recovery_kind,
            "failure_category": terminal
                .and_then(|terminal| terminal.content().get("failure_category").cloned())
                .unwrap_or(Json::Null),
            "action_receipt": action_receipt,
        });
        let adapter = &self.adapter;
        let mut messages = adapter
            .messages_with(&self.provider_input, adapter.ranker().map_err(failure)?, None)
            .await
            .map_err(failure)?;
        let sentence = retry_text(if opening { "retry_control_opening" } else { "retry_control_mechanic" });
        messages.push(system(format!(
            "{}{sentence}{}",
            retry_text("retry_control_prefix"),
            retry_text("retry_control_suffix")
        )));
        messages.push(system(format!(
            "{}{}",
            retry_text("retry_data_prefix"),
            json::dumps(&safe_basis, Dump::CANONICAL)
        )));
        let mut round_input = self.provider_input.clone();
        round_input.control = Arc::clone(&self.control);
        // No tool can be called here. A model that calls one anyway (a route that cannot be sent
        // `tool_choice: none`, or one that ignores it) gets a tool error and another round,
        // counted as one of the turn's mistakes in a row; the limit asks the player (D44).
        let mut mistakes = Mistakes::default();
        let ids = RetryIds { input: &input, basis: basis.message_id() };
        let narration = loop {
            let reply = self.retry_round(messages.clone(), &round_input).await?;
            if reply.calls.is_empty() {
                break reply.text;
            }
            if mistakes.record() == AfterMistake::AskPlayer {
                return Err(failure(ask_player(Mistake::UncallableTool)));
            }
            let order = mistakes.in_a_row();
            messages.extend(self.refused_exchange(reply, &ids, order).await.map_err(failure)?);
        };
        if contains_serialized_tool_call(&narration) {
            return Err(failure(rejected(
                "Provider returned serialized tool syntax as narration",
                "provider_serialized_tool_call",
            )));
        }
        let narration = adapter.filter_private_deliberation(&narration);
        if narration.is_empty() {
            return Err(failure(rejected(
                "Provider completed Retry without player-visible narration",
                "provider_empty_completion",
            )));
        }
        stream.emit(ProseChannel::Talk, &narration, None).await.map_err(failure)
    }

    /// One round of the Retry, read to its end.
    async fn retry_round(
        &self,
        messages: Vec<Tagged>,
        round_input: &SessionProviderInput,
    ) -> Result<RetryReply, SessionFailure> {
        let mut round = self
            .adapter
            .stream_round(messages, Vec::new(), round_input, None, false, false)
            .await
            .map_err(SessionFailure::Turn)?;
        let mut reply = RetryReply::default();
        while let Some(chunk) = round.next().await.map_err(SessionFailure::Turn)? {
            reply.text.push_str(&chunk.content);
            reply.reasoning.push_str(&chunk.reasoning_content);
            if let Some(content) = chunk.anthropic_content {
                reply.anthropic_content = Some(content);
            }
            if let Some(metadata) = chunk.chat_completion_metadata {
                reply.chat_metadata = Some(metadata);
            }
            if let Some(delta) = &chunk.tool_call_delta {
                let fragment = parse_tool_call_delta(delta);
                let call = reply.calls.entry(fragment.index).or_default();
                call.0.push_str(&fragment.call_id);
                call.1.push_str(&fragment.name);
                call.2.push_str(&fragment.arguments);
            }
        }
        Ok(reply)
    }

    /// A reply's tool calls answered with a tool error: the assistant exchange as the turn's
    /// rounds keep it (its native blocks saved privately and joined by reference), then one
    /// refusal per call.
    async fn refused_exchange(
        &self,
        reply: RetryReply,
        ids: &RetryIds<'_>,
        order: i64,
    ) -> CodedResult<Vec<Tagged>> {
        let adapter = &self.adapter;
        let session = self.provider_input.session.fields();
        let response_id = format!("inference-{}", adapter.uuid_hex());
        let calls: Vec<Json> = reply
            .calls
            .values()
            .map(|(id, name, arguments)| {
                // A route that streams no call id gets one, as a turn's calls do.
                let id = if id.is_empty() { format!("call-{}", adapter.uuid_hex()) } else { id.clone() };
                json!({"id": id, "type": "function", "function": {
                    "name": if name.is_empty() { "unavailable_tool" } else { name.as_str() },
                    "arguments": if arguments.is_empty() { "{}" } else { arguments.as_str() },
                }})
            })
            .collect();
        let content = if reply.text.is_empty() { Json::Null } else { Json::String(reply.text) };
        let mut assistant = JsonMap::new();
        assistant.insert("role".into(), "assistant".into());
        assistant.insert("content".into(), content);
        assistant.insert("tool_calls".into(), Json::Array(calls));
        let requirement = json!({
            "provider_id": session.provider_id,
            "model_id": session.model_id,
            "anthropic_required": reply.anthropic_content.is_some(),
            "chat_completion_required": reply.chat_metadata.is_some(),
            "reasoning_required": !reply.reasoning.is_empty(),
        });
        let mut native = JsonMap::new();
        if let Some(metadata) = &reply.chat_metadata {
            native.insert("chat_completion_metadata".into(), Json::Object(metadata.clone()));
        }
        if let Some(blocks) = &reply.anthropic_content {
            native.insert("anthropic_content".into(), Json::Array(blocks.clone()));
        }
        if !reply.reasoning.is_empty() {
            native.insert("reasoning_content".into(), reply.reasoning.as_str().into());
        }
        if !native.is_empty() {
            if let Some(owner) = adapter.gm_context_owner(&self.provider_input).await? {
                native.insert("context_owner".into(), Json::Object(owner));
            }
            let record = ProviderPrivateRecord {
                session_id: self.provider_input.session.session_id().to_owned(),
                attempt_id: ids.input.retry_id.clone(),
                response_id: response_id.clone(),
                turn_id: ids.input.turn_id.clone(),
                basis_message_id: ids.basis.to_owned(),
                source_order: order,
                provider_id: session.provider_id.clone(),
                model_id: session.model_id.clone(),
                kind: "continuation".into(),
                payload: json::dumps(&Json::Object(native), Dump::DEFAULT.ascii(false)),
            };
            adapter
                .turn_owner()?
                .append_private_provider_record(&record)
                .await
                .map_err(AuthorityFailure::into_coded)?;
        }
        let mut in_turn = assistant.clone();
        if let Some(blocks) = reply.anthropic_content {
            in_turn.insert("anthropic_content".into(), Json::Array(blocks));
        }
        if !reply.reasoning.is_empty() {
            in_turn.insert("reasoning_content".into(), reply.reasoning.into());
        }
        let metadata = reply.chat_metadata.map(Json::Object);
        let in_turn = attach_chat_metadata(&in_turn, metadata.as_ref(), false)?;
        let tool_calls = assistant["tool_calls"].clone();
        let mut entry = assistant;
        entry.insert(
            "_native_reference".into(),
            json!({"response_id": response_id, "requirement": requirement}),
        );
        let mut exchange = vec![Tagged::with(in_turn, LEDGER_ENTRY_KEY, Json::Object(entry))];
        let refusal = json!({
            "status": "rejected",
            "code": "no_tool_callable",
            "state_changed": false,
            "instruction": retry_text("retry_tool_refused"),
        });
        for call in tool_calls.as_array().into_iter().flatten() {
            let mut result = JsonMap::new();
            result.insert("role".into(), "tool".into());
            result.insert("tool_call_id".into(), call["id"].clone());
            result.insert("name".into(), call["function"]["name"].clone());
            result.insert("content".into(), json::dumps(&refusal, Dump::CANONICAL).into());
            exchange.push(Tagged::plain(result));
        }
        Ok(exchange)
    }
}

/// The identities a Retry's private records carry.
struct RetryIds<'a> {
    input: &'a RetryNarrationInput,
    basis: &'a str,
}

/// One Retry round's reply.
#[derive(Default)]
struct RetryReply {
    text: String,
    reasoning: String,
    anthropic_content: Option<Vec<Json>>,
    chat_metadata: Option<JsonMap>,
    /// The tool calls by stream index: id, name, arguments.
    calls: indexmap::IndexMap<usize, (String, String, String)>,
}

impl ProviderSessionAdapter {
    /// The session provider for one DM turn.
    pub fn for_turn(self: &Arc<Self>, turn_id: &str) -> Arc<dyn SessionProvider> {
        Arc::new(TurnProvider { adapter: Arc::clone(self), turn_id: turn_id.to_owned() })
    }

    /// The narrator for one manual retry.
    pub fn for_retry(
        self: &Arc<Self>,
        model_id: &str,
        provider_input: SessionProviderInput,
        control: Arc<ProviderControl>,
    ) -> Arc<dyn RetryNarrator> {
        Arc::new(RetryProvider {
            adapter: Arc::clone(self),
            model_id: model_id.to_owned(),
            provider_input,
            control,
        })
    }
}
