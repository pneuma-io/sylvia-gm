//! Scripted model replies for saved scenarios, through the
//! ordinary campaign session adapter.
//!
//! [`RulesetTestProvider`] supplies the scenario's authored choices while discovery and turn
//! control stay with production code, and [`RulesetTestProvider::observe`] records what the
//! discovery and the tool evidence showed. [`super::run_scenario`] drives each campaign turn
//! through it.

use futures_util::stream;
use indexmap::IndexMap;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::json_read::python_text;
use sylvia_provider::sign_in::{SignIn, SignInNeeded};
use sylvia_provider::types::{ModelInfo, ProviderResponse, ProviderStreamChunk, PyValue};
use sylvia_provider::{
    BoxFuture, ChunkStream, ErrorKind, Provider, ProviderError, ProviderRequest, ProviderResult,
};

use super::runner::ScenarioError;
use crate::context_ledger::tools::{CALLABLE_ADDED, CALLABLE_CHANGE_NOTE, CALLABLE_REMOVED};
use crate::provider_session::tools::tool_alias;
use crate::refusals::missing_key;
use crate::session_loop::{
    CatalogSupplier, ProviderEvent, SessionEvents, SessionProvider, SessionProviderError,
    SessionProviderInput,
};
use crate::tool_loader::MECHANIC_TOOL_NAME;

/// The label of the context record saying which listed
/// tools can be called at this step.
pub const CALLABLE_LABEL: &str = "SYLVIA_GM_CALLABLE_TOOLS";

/// A tool reply's `words_in_call` (Sylvia's own scenarios): the call is made through Sylvia's loader,
/// with these words for the player inside it. A turn with such a reply is played on the loader.
pub const WORDS_IN_CALL: &str = "words_in_call";

/// `decision_owner()`: who holds the campaign's model decision now (`"none"`, `"gm"`, ...).
pub type DecisionOwner = Arc<dyn Fn() -> BoxFuture<'static, CodedResult<String>> + Send + Sync>;

/// What the player's story shows now, oldest first: its words, and each result card as
/// `card: <tool>` (Sylvia's own scenarios' `shown`), or why it could not be read.
pub type StoryReader = Arc<dyn Fn() -> BoxFuture<'static, Result<Vec<String>, String>> + Send + Sync>;

#[derive(Default)]
struct State {
    /// Provider name to Ruleset tool name, from the latest discovery.
    aliases: IndexMap<String, String>,
    requests: Vec<JsonMap>,
    tool_results: Vec<JsonMap>,
    position: usize,
    failure: Option<String>,
    /// What `decision_owner()` raised: the owner's refusal, which escapes the stream as itself.
    escaped: Option<CodedError>,
}

pub struct RulesetTestProvider {
    /// The step of the played scenario the replies belong to; `None` outside one.
    step: Option<usize>,
    /// The connection the replies come from, when a reply names one.
    model: Option<ModelInfo>,
    replies: Vec<JsonMap>,
    decision_owner: DecisionOwner,
    state: Mutex<State>,
    /// A `stopped` step's signal (Sylvia's own scenarios): where the script ends, the provider
    /// says so here and keeps the turn waiting, as a model still working when the player stops.
    stop_at_end: Option<Arc<tokio::sync::Notify>>,
    /// What a reply's `shown` expectation reads.
    story: Option<StoryReader>,
}

/// The names `record` lists after `opening`, up to the sentence's full stop; none without it.
fn named_after(record: &str, opening: &str) -> BTreeSet<String> {
    let Some(start) = record.find(opening).map(|start| start + opening.len()) else {
        return BTreeSet::new();
    };
    let list = &record[start..];
    list[..list.find('.').unwrap_or(list.len())].split(", ").map(str::to_owned).collect()
}

/// What the change records after the latest full callable-tools record say, by name (`true`:
/// callable, `false`: not), each on top of the one before. `newest_first` holds the records with
/// the label, newest first.
fn changes_said(newest_first: &[String]) -> BTreeMap<String, bool> {
    let changes: Vec<&String> =
        newest_first.iter().take_while(|record| record.contains(CALLABLE_CHANGE_NOTE)).collect();
    let mut said = BTreeMap::new();
    // Oldest change first, so a later one wins.
    for change in changes.into_iter().rev() {
        for name in named_after(change, CALLABLE_ADDED) {
            said.insert(name, true);
        }
        for name in named_after(change, CALLABLE_REMOVED) {
            said.insert(name, false);
        }
    }
    said
}

/// The plain exception a scripted reply raises out of the stream (`ScenarioScriptError`, or
/// what the record parsing raises).
fn raised(message: &str) -> ProviderError {
    ProviderError::new(ErrorKind::Internal, message)
}

/// Whether a request's messages hold a tool call that none of them gives the result of.
fn holds_an_unanswered_call(messages: &[Json]) -> bool {
    let answered: BTreeSet<String> =
        messages.iter().filter_map(|message| message.get("tool_call_id").map(python_text)).collect();
    messages
        .iter()
        .flat_map(|message| listed(message.get("tool_calls")))
        .filter_map(|call| call.get("id").map(python_text))
        .any(|id| !answered.contains(&id))
}

/// The model of a reply's `connection` (Sylvia's own scenarios): a transport's name, or `ollama`
/// for a local model server.
fn connection_model(connection: &str) -> ModelInfo {
    let (transport, mode) = match connection {
        "ollama" => (sylvia_provider::types::transport::CHAT_COMPLETIONS, "ollama"),
        transport => (transport, "hosted"),
    };
    let mut model = ModelInfo::new("scripted/model", "Scripted", "Scripted", connection, mode);
    model.transport = transport.to_owned();
    model.post_init()
}

/// The items of `expected.get(key, ())`; only text can name an available tool.
fn listed(value: Option<&Json>) -> &[Json] {
    value.and_then(Json::as_array).map_or(&[], Vec::as_slice)
}

/// Whether `item`, an expected tool name, is one of `names`.
fn named(names: &BTreeSet<String>, item: &Json) -> bool {
    item.as_str().is_some_and(|name| names.contains(name))
}

impl RulesetTestProvider {
    /// `RulesetTestProvider(replies, decision_owner=decision_owner)`: the step's saved replies,
    /// copied.
    pub fn new(replies: &[JsonMap], decision_owner: DecisionOwner) -> Arc<Self> {
        Self::stopping(replies, None, decision_owner, None, None)
    }

    /// [`Self::new`], for `step` of a played scenario, with a `stopped` step's signal (a request past the script's end notifies
    /// `stop_at_end` and then waits for the turn to be stopped) and the story a `shown`
    /// expectation reads.
    pub fn stopping(
        replies: &[JsonMap],
        step: Option<usize>,
        decision_owner: DecisionOwner,
        stop_at_end: Option<Arc<tokio::sync::Notify>>,
        story: Option<StoryReader>,
    ) -> Arc<Self> {
        Arc::new(Self {
            step,
            model: replies.iter().find_map(|reply| reply.get("connection")?.as_str()).map(connection_model),
            replies: replies.to_vec(),
            decision_owner,
            state: Mutex::new(State::default()),
            stop_at_end,
            story,
        })
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `requests`: what each request showed, `{"decision_owner", "available_tools"}`.
    pub fn requests(&self) -> Vec<JsonMap> {
        self.state().requests.clone()
    }

    /// `tool_results`: each tool result the turn's evidence held, by Ruleset tool name.
    pub fn tool_results(&self) -> Vec<JsonMap> {
        self.state().tool_results.clone()
    }

    /// `position`: how many replies were used.
    pub fn position(&self) -> usize {
        self.state().position
    }

    /// `failure`: the first script mismatch, kept even if the adapter turned it into a stop.
    pub fn failure(&self) -> Option<String> {
        self.state().failure.clone()
    }

    /// The owner refusal `decision_owner()` raised mid-stream, if any: it is the step's
    /// exception, though the stream carries only its message.
    pub fn escaped(&self) -> Option<CodedError> {
        self.state().escaped.clone()
    }

    /// `assert_finished()`: a turn ending before every saved reply was used is not a pass.
    pub fn assert_finished(&self) -> Result<(), ScenarioError> {
        let mut state = self.state();
        if let Some(failure) = &state.failure {
            return Err(ScenarioError::Script(failure.clone()));
        }
        if state.position != self.replies.len() {
            let message = "The game loop finished with unused scripted replies.";
            state.failure = Some(message.into());
            return Err(ScenarioError::Script(message.into()));
        }
        Ok(())
    }

    /// `observe(driver)`: the driver, run with a catalog supplier that records the discovered
    /// tools' aliases and events whose tool results are recorded, without changing its tools
    /// or admission policy.
    pub fn observe(self: &Arc<Self>, driver: Arc<dyn SessionProvider>) -> ObservedProvider {
        ObservedProvider { provider: Arc::clone(self), driver }
    }

    /// Keep a concise failure, then fail as `ScenarioScriptError`.
    fn fail(&self, message: &str) -> ProviderError {
        self.state().failure = Some(message.to_owned());
        raised(message)
    }

    /// The body of `generate_stream`, which runs before its chunks: one per call.
    async fn reply(&self, request: ProviderRequest) -> ProviderResult<Vec<ProviderStreamChunk>> {
        let aliases = self.state().aliases.clone();
        let mut exposed: IndexMap<String, Option<String>> = IndexMap::new();
        for tool in request.tools.iter().flatten() {
            let name = python_text(
                tool.get("function").and_then(|function| function.get("name")).unwrap_or(&Json::Null),
            );
            let alias = aliases.get(&name).cloned();
            exposed.insert(name, alias);
        }
        // With one tool list the latest callable-tools record says which listed tools can be
        // called at this step; read it as a model would. Each change record applies on top of
        // the record before it, back to the latest full record.
        let records: Vec<String> = request
            .messages
            .iter()
            .rev()
            .map(|message| message.get("content").map(python_text).unwrap_or_default())
            .filter(|content| content.contains(CALLABLE_LABEL))
            .collect();
        let said = changes_said(&records);
        let record =
            records.iter().find(|record| !record.contains(CALLABLE_CHANGE_NOTE)).cloned().unwrap_or_default();
        let changed = |alias: &str, otherwise: bool| said.get(alias).copied().unwrap_or(otherwise);
        if record.contains("no tool can be called") {
            exposed.retain(|alias, _| changed(alias, false));
        } else if record.contains(". A call to") {
            // `record.rsplit(": ", 1)[1]`: an `IndexError` without one.
            let Some((_, tail)) = record.rsplit_once(": ") else {
                return Err(raised("list index out of range"));
            };
            let listed = tail.split_once(". A call to").map_or(tail, |(listed, _)| listed);
            let named: BTreeSet<&str> = listed.split(", ").collect();
            let keep = record.contains("only these listed tools");
            exposed.retain(|alias, _| changed(alias, named.contains(alias.as_str()) == keep));
        } else {
            exposed.retain(|alias, _| changed(alias, true));
        }
        // Every call goes to the model once: a history that repeats one is changed on its way there
        // by some connections (Claude Code puts words of its own in its place).
        let mut calls = BTreeSet::new();
        for call in request.messages.iter().filter_map(|message| message.get("tool_calls")) {
            for id in call.as_array().into_iter().flatten().filter_map(|call| call.get("id")) {
                if !calls.insert(python_text(id)) {
                    return Err(self.fail("The request carries one tool call twice."));
                }
            }
        }
        let names: BTreeSet<String> = exposed.values().flatten().cloned().collect();
        let owner = (self.decision_owner)().await.map_err(|error| {
            let message = error.message.clone();
            self.state().escaped = Some(error);
            raised(&message)
        })?;
        let mut record_request = JsonMap::new();
        record_request.insert("decision_owner".into(), Json::String(owner.clone()));
        record_request.insert("available_tools".into(), names.iter().cloned().map(Json::String).collect());
        let position = {
            let mut state = self.state();
            state.requests.push(record_request);
            if state.position < self.replies.len() {
                state.position += 1;
                Some(state.position)
            } else {
                None
            }
        };
        let Some(position) = position else {
            if let Some(stop) = &self.stop_at_end {
                stop.notify_one();
                return std::future::pending().await;
            }
            return Err(self.fail("The game loop requested a reply after the saved script ended."));
        };
        let reply = &self.replies[position - 1];
        let empty = JsonMap::new();
        let expected = reply.get("expect_request").and_then(Json::as_object).unwrap_or(&empty);
        if expected.get("decision_owner").is_some_and(|value| value.as_str() != Some(owner.as_str())) {
            return Err(self.fail("Decision owner differs from the saved expectation."));
        }
        if !listed(expected.get("available_tools")).iter().all(|item| named(&names, item)) {
            return Err(self.fail("An expected operation is unavailable at this request."));
        }
        if listed(expected.get("unavailable_tools")).iter().any(|item| named(&names, item)) {
            return Err(self.fail("An operation expected to be withheld is available at this request."));
        }
        // `contains` and `omits` (Sylvia's own scenarios): text the GM's request must or must not
        // carry, in any of its messages; `new_contains` and `new_omits` look only at what follows
        // the player's latest message, so text the append-only history already carries is left out.
        let latest_player = request
            .messages
            .iter()
            .rposition(|message| message.get("role").and_then(Json::as_str) == Some("user"));
        let messages = request.messages.as_slice();
        let carried_from = |start: usize| {
            move |item: &Json| {
                item.as_str().is_some_and(|wanted| {
                    messages[start..].iter().any(|message| {
                        message
                            .get("content")
                            .map(python_text)
                            .is_some_and(|content| content.contains(wanted))
                    })
                })
            }
        };
        let (carried, carried_new) = (carried_from(0), carried_from(latest_player.unwrap_or(0)));
        if !listed(expected.get("contains")).iter().all(&carried)
            || !listed(expected.get("new_contains")).iter().all(&carried_new)
        {
            return Err(self.fail("The request lacks text the saved expectation names."));
        }
        if listed(expected.get("omits")).iter().any(&carried)
            || listed(expected.get("new_omits")).iter().any(&carried_new)
        {
            return Err(self.fail("The request carries text the saved expectation omits."));
        }
        // A model service refuses a request that holds a call and no result for it.
        if holds_an_unanswered_call(messages) {
            return Err(self.fail("The request carries a tool call without its result."));
        }
        // `shown` (Sylvia's own scenarios): the words the player's story shows when the model is
        // asked for this reply, exactly.
        if let Some(wanted) = expected.get("shown") {
            let Some(story) = &self.story else {
                return Err(self.fail("This scenario cannot read the player's story."));
            };
            let shown = story().await.map_err(|message| self.fail(&message))?;
            let shown = Json::from(shown);
            if shown != *wanted {
                return Err(
                    self.fail(&format!("The player's story shows {shown}, not the saved expectation."))
                );
            }
        }
        // `fail` (Sylvia's own scenarios): the model service fails here, ending the turn with an
        // interruption the player can Retry.
        if reply.get("kind").and_then(Json::as_str) == Some("fail") {
            return Err(ProviderError::new(ErrorKind::Unavailable, "The model service is unavailable."));
        }
        // `refuse` (Sylvia's own scenarios): the model service refuses this request, with this `body` at 403.
        if reply.get("kind").and_then(Json::as_str) == Some("refuse") {
            let body = reply.get("body").map(ToString::to_string).unwrap_or_default();
            let refused = ProviderError::new(ErrorKind::Authentication, "The model service refused.")
                .refused_with(403, body.as_bytes(), None);
            // A refused key names its connection, as the owner's watch of a connection's sign-in does.
            let key = refused.request_refused.is_none().then(|| {
                Box::new(SignInNeeded { provider_id: "ruleset-test".into(), sign_in: SignIn::KeyRefused })
            });
            return Err(ProviderError { sign_in: key, ..refused });
        }
        let aliases_of = |tool: &str| -> Vec<String> {
            exposed
                .iter()
                .filter(|(_, name)| name.as_deref() == Some(tool))
                .map(|(alias, _)| alias.clone())
                .collect()
        };
        let text = |key: &str| reply.get(key).map(python_text).unwrap_or_default();
        let (name, arguments) = if let Some(words) = reply.get(WORDS_IN_CALL) {
            // The call as every game action is made through Sylvia's loader.
            let offered = request.tools.iter().flatten().any(|tool| {
                tool.get("function").and_then(|function| function.get("name")).and_then(Json::as_str)
                    == Some(MECHANIC_TOOL_NAME)
            });
            if !offered {
                return Err(self.fail("This request offers no loader to make the scripted call through."));
            }
            let arguments = serde_json::json!({
                "name": text("tool"),
                "arguments": reply.get("arguments").cloned().unwrap_or(Json::Null),
                "narrate": words,
            });
            (MECHANIC_TOOL_NAME.to_owned(), arguments)
        } else if reply.get("kind").and_then(Json::as_str) == Some("tool") {
            let tool = reply.get("tool").and_then(Json::as_str).unwrap_or_default();
            let arguments = reply.get("arguments").cloned().unwrap_or(Json::Null);
            // In Sylvia's own scenarios the model may call a tool this request doesn't offer: with
            // `not_offered` the request mustn't offer it, with `from_memory` it may.
            let said = |key: &str| reply.get(key) == Some(&Json::Bool(true));
            let matches = match aliases_of(tool) {
                offered if offered.is_empty() && (said("not_offered") || said("from_memory")) => {
                    vec![tool.to_owned()]
                }
                _ if said("not_offered") => {
                    return Err(self.fail("The scripted operation is available here."))
                }
                offered => offered,
            };
            if matches.len() != 1 {
                return Err(self.fail("The scripted operation is not uniquely available at this request."));
            }
            (matches[0].clone(), arguments)
        } else {
            // Complete narration through the exposed disposition tool when the normal loop
            // uses it.
            let disposition = aliases_of("update_campaign_file");
            if disposition.is_empty() {
                return Ok(vec![ProviderStreamChunk {
                    content: text("text"),
                    finish_reason: Some(PyValue::Text("stop".into())),
                    ..ProviderStreamChunk::default()
                }]);
            }
            if disposition.len() != 1 {
                return Err(self.fail("The narration disposition operation is ambiguous."));
            }
            let arguments = serde_json::json!({
                "state_change": "unchanged",
                "state_change_summary": "The scenario adds no durable narrative facts.",
                "revised_player_facing_response": [{"kind": "narration", "text": text("text")}],
            });
            (disposition[0].clone(), arguments)
        };
        // A played scenario has a provider for each turn, and a model's call ids are its own across
        // turns.
        let turn = self.step.map_or_else(String::new, |step| format!("{step}-"));
        let call = |index: usize, name: &str, arguments: &Json| {
            let id = match index {
                0 => format!("scenario-call-{turn}{position}"),
                _ => format!("scenario-call-{turn}{position}-{index}"),
            };
            serde_json::json!({
                "index": index,
                "id": id,
                "type": "function",
                "function": {"name": name, "arguments": json::dumps(arguments, Dump::DEFAULT)},
            })
        };
        let mut chunks = vec![ProviderStreamChunk {
            // A tool reply's `text` (Sylvia's own scenarios): the words the model writes beside
            // the call.
            content: if reply.get("kind").and_then(Json::as_str) == Some("tool") {
                text("text")
            } else {
                String::new()
            },
            tool_call_delta: Some(call(0, &name, &arguments)),
            ..ProviderStreamChunk::default()
        }];
        // A tool reply's `narrate` (Sylvia's own scenarios): a `narrate` call with these blocks,
        // beside the reply's call.
        if let Some(blocks) =
            reply.get("narrate").filter(|_| reply.get("kind").and_then(Json::as_str) == Some("tool"))
        {
            let narrate = aliases_of("narrate");
            if narrate.len() != 1 {
                return Err(self.fail("The scripted narrate call is not uniquely available at this request."));
            }
            let arguments = serde_json::json!({"blocks": blocks});
            chunks.push(ProviderStreamChunk {
                tool_call_delta: Some(call(1, &narrate[0], &arguments)),
                ..ProviderStreamChunk::default()
            });
        }
        if let Some(last) = chunks.last_mut() {
            last.finish_reason = Some(PyValue::Text("tool_calls".into()));
        }
        Ok(chunks)
    }
}

impl Provider for RulesetTestProvider {
    fn model_info(&self) -> Option<&ModelInfo> {
        self.model.as_ref()
    }

    /// `generate`: scenarios only stream.
    fn generate(&self, _request: ProviderRequest) -> BoxFuture<'_, ProviderResult<ProviderResponse>> {
        Box::pin(async { Err(raised("Scenario execution requires the ordinary streaming adapter.")) })
    }

    /// `generate_stream`: the next saved reply, a chunk per call, after checking the request
    /// against its expectations.
    fn generate_stream(&self, request: ProviderRequest) -> ChunkStream<'_> {
        use futures_util::StreamExt;
        Box::pin(stream::once(self.reply(request)).flat_map(|reply| {
            let chunks: Vec<ProviderResult<ProviderStreamChunk>> = match reply {
                Ok(chunks) => chunks.into_iter().map(Ok).collect(),
                Err(error) => vec![Err(error)],
            };
            stream::iter(chunks)
        }))
    }

    /// `close()`: no network connection or credential is used.
    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async {})
    }
}

/// `observe(driver)`'s session provider.
pub struct ObservedProvider {
    provider: Arc<RulesetTestProvider>,
    driver: Arc<dyn SessionProvider>,
}

impl SessionProvider for ObservedProvider {
    fn run<'a>(
        &'a self,
        input: SessionProviderInput,
        events: &'a mut dyn SessionEvents,
    ) -> BoxFuture<'a, Result<(), SessionProviderError>> {
        let original = input.clone();
        let provider = Arc::clone(&self.provider);
        // `discover(discovery_id)`: the actual discovery result, its aliases recorded.
        let discover: CatalogSupplier = Arc::new(move |discovery_id: String| {
            let (original, provider) = (original.clone(), Arc::clone(&provider));
            Box::pin(async move {
                let catalog = original.current_catalog(&discovery_id).await?;
                provider.state().aliases =
                    catalog.iter().map(|tool| (tool_alias(tool), tool.name.clone())).collect();
                Ok(catalog)
            })
        });
        let mut replaced = input;
        replaced.catalog_supplier = Some(discover);
        Box::pin(async move {
            let mut observing = Observing { provider: &self.provider, events };
            self.driver.run(replaced, &mut observing).await
        })
    }
}

/// The events of an observed turn: each `provider_tool_results` evidence is recorded, then
/// passed on.
struct Observing<'a> {
    provider: &'a RulesetTestProvider,
    events: &'a mut dyn SessionEvents,
}

impl Observing<'_> {
    fn record(&self, payload: &JsonMap) -> CodedResult<()> {
        if payload.get("kind").and_then(Json::as_str) != Some("provider_tool_results") {
            return Ok(());
        }
        let results = payload.get("results").ok_or_else(|| missing_key("results"))?;
        for result in results.as_array().into_iter().flatten() {
            let name = result.get("name").ok_or_else(|| missing_key("name"))?;
            let content = result.get("content").ok_or_else(|| missing_key("content"))?;
            // `json.loads(content)`: anything but text is a `TypeError`.
            let content = content.as_str().ok_or_else(|| {
                CodedError::new("internal_error", "the JSON object must be str, bytes or bytearray")
                    .with_error_type("TypeError")
            })?;
            let parsed = json::loads(content)?;
            let mut state = self.provider.state();
            let tool = name
                .as_str()
                .and_then(|name| state.aliases.get(name))
                .map_or_else(|| name.clone(), |tool| Json::String(tool.clone()));
            let mut item = JsonMap::new();
            item.insert("tool".into(), tool);
            item.insert("result".into(), parsed);
            state.tool_results.push(item);
        }
        Ok(())
    }
}

impl SessionEvents for Observing<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>> {
        Box::pin(async move {
            if let ProviderEvent::Evidence { payload, .. } = &event {
                self.record(payload)?;
            }
            self.events.emit(event).await
        })
    }

    /// An observed turn is shown as the loop it runs in shows it.
    fn shows_beats(&self) -> bool {
        self.events.shows_beats()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(body: &str) -> String {
        format!("{CALLABLE_LABEL} (application control, not player speech; {CALLABLE_CHANGE_NOTE}): {body}")
    }

    #[test]
    fn each_change_builds_on_the_record_before_it() {
        let full = format!("{CALLABLE_LABEL} (application control): at this step only these listed tools can be called: hide. A call to any other tool is refused.");
        let add = change(&format!("{CALLABLE_ADDED}attack."));
        let withdraw = change(&format!("{CALLABLE_REMOVED}attack."));
        let other = change(&format!("{CALLABLE_REMOVED}hide."));
        // Newest first, as the provider reads them.
        let said = |records: &[&String]| {
            changes_said(&records.iter().map(|record| (*record).clone()).collect::<Vec<_>>())
        };
        assert_eq!(said(&[&add, &full]).get("attack"), Some(&true));
        assert_eq!(said(&[&withdraw, &add, &full]).get("attack"), Some(&false), "added, then withdrawn");
        let kept = said(&[&other, &add, &full]);
        assert_eq!((kept.get("attack"), kept.get("hide")), (Some(&true), Some(&false)));
        // A full record ends the chain: changes before it stop applying.
        assert!(said(&[&full, &add]).is_empty());
    }

    #[test]
    fn a_call_without_its_result_is_seen() {
        let calls = serde_json::json!({"role": "assistant", "tool_calls": [{"id": "a"}, {"id": "b"}]});
        let result = |id: &str| serde_json::json!({"role": "tool", "tool_call_id": id, "content": "{}"});
        assert!(holds_an_unanswered_call(&[calls.clone(), result("a")]));
        assert!(!holds_an_unanswered_call(&[calls, result("a"), result("b")]));
        assert!(!holds_an_unanswered_call(&[]));
    }
}
