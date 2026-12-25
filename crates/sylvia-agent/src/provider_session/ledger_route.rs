//! The context ledger in a GM request: its owner, the fixed provider tools, its hooks, the Claude
//! Code native route and its store.
//!
//! The working context copies messages, so each hook finds a projected message's tags through
//! its origin ([`crate::working_context::WorkingContextProvider::projected_origins`]).

use super::context::{ProviderSessionAdapter, SessionProviderInput};
use super::tagged::Tagged;
use crate::context_ledger::journal::{native_answers, native_inputs, native_record};
use crate::context_ledger::ledger::{ContextLedger, WireFrame};
use crate::context_ledger::{Deferral, JOURNAL_KIND, NATIVE_KIND};
use crate::stateless_mcp::{action_sequence_model_tools, listing, ModelMechanicsTool};
use crate::working_context::{history_tool, CheckpointBridge, LedgerHooks, WorkingContextProvider};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::error::DomainError;
use sylvia_domain::session::{SessionMessage, SessionMessageKind};
use sylvia_provider::claude::transcript::{set_native_route, NativeCollection, NativeRoute};
use sylvia_provider::context_mode::set_ledger_request;
use sylvia_provider::error::{ErrorKind, ProviderError, ProviderResult};

/// Whether a session whose ledger would use Sylvia's loader by default needs it, by the room
/// rule (`loader_for_room`) over `window`. The offline estimate (three bytes a token), never one
/// learned from usage, so every process and every reopen of the session chooses alike.
pub fn room_needs_loader(
    fixed: &[JsonMap],
    core: &BTreeSet<String>,
    model: Option<&sylvia_provider::types::ModelInfo>,
    window: Option<i64>,
) -> bool {
    let offline = sylvia_provider::token_estimate::TokenEstimateHook::new();
    let estimate = |value: &Json| offline.estimate(value, model);
    crate::context_ledger::tools::loader_for_room(fixed, core, window, estimate)
}

/// The window the room rule weighs for `provider`'s session: on Ollama's native route the window
/// the session asks for (`local_window::room_window`), never the model's maximum, which a session
/// may be sized well below (D33); elsewhere the model's effective window.
pub fn room_window(
    provider: &dyn sylvia_provider::Provider,
    history: &[sylvia_domain::session::SessionMessage],
    messages: &[Json],
    fixed: &[JsonMap],
    core: &BTreeSet<String>,
) -> Option<i64> {
    if sylvia_provider::ollama_native::speaks_native_provider(provider) {
        return super::local_window::room_window(provider, history, messages, fixed, core);
    }
    provider.model_info().and_then(sylvia_provider::types::ModelInfo::context_window)
}

/// One session's ledger, and how many frames it has committed.
pub struct SharedLedger {
    pub ledger: ContextLedger,
    commits: u64,
}

/// One session's ledger, shared by every adapter of its owner.
pub type SessionLedger = Arc<Mutex<SharedLedger>>;

/// The ledgers by session (`dict[str, ContextLedger]`).
pub type Ledgers = Mutex<HashMap<String, SessionLedger>>;

/// The working context a request's hooks read origins from, set once it is built.
pub type WorkingHandle = Arc<OnceLock<Weak<WorkingContextProvider>>>;

/// Where a hook leaves a coded failure for the round stream, which reports it in its class.
pub type Rejection = Arc<Mutex<Option<CodedError>>>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Each owner's ledgers, the owner's token ([`crate::owner_port::TurnOwner::owner_token`]) held
/// weakly.
type OwnerLedgers = Mutex<Vec<(Weak<dyn std::any::Any + Send + Sync>, Arc<Ledgers>)>>;

/// Each owner's ledgers, for as long as the owner lives.
fn shared_ledgers() -> &'static OwnerLedgers {
    static STORES: OnceLock<OwnerLedgers> = OnceLock::new();
    STORES.get_or_init(Mutex::default)
}

/// A coded failure as the working context sees it, kept for the round stream.
fn failure(rejection: &Rejection, error: CodedError) -> ProviderError {
    let message = error.message.clone();
    *lock(rejection) = Some(error);
    ProviderError::new(ErrorKind::Internal, message)
}

/// A domain exception from the ledger as the coded error a caller sees: a refusal in its
/// class, anything else unexpected.
fn domain_failure(rejection: &Rejection, error: &DomainError) -> ProviderError {
    let coded = error.rejection().unwrap_or_else(|| {
        CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
    });
    failure(rejection, coded)
}

fn objects(tools: Option<&[Json]>) -> Option<Vec<JsonMap>> {
    tools.map(|tools| tools.iter().filter_map(Json::as_object).cloned().collect())
}

/// What `measure` planned, for `finalize` to reuse when nothing changed in between.
struct Measured {
    projected: Vec<JsonMap>,
    commits: u64,
    tools: Option<Vec<Json>>,
    frame: WireFrame,
}

impl Measured {
    /// The frame for `projected` with `tools` after `commits` commits: the held plan's own when it
    /// was made for that same request, otherwise a fresh one from `replan`.
    fn frame_for<E>(
        held: Option<Self>,
        projected: &[JsonMap],
        commits: u64,
        tools: Option<&[Json]>,
        replan: impl FnOnce() -> Result<WireFrame, E>,
    ) -> Result<WireFrame, E> {
        match held {
            Some(held)
                if held.projected == projected
                    && held.commits == commits
                    && held.tools.as_deref() == tools =>
            {
                Ok(held.frame)
            }
            _ => replan(),
        }
    }
}

impl SharedLedger {
    /// Commits `frame` to the journal; how many frames are committed now.
    fn commit(&mut self, frame: &WireFrame) -> u64 {
        self.ledger.commit(frame);
        self.commits += 1;
        self.commits
    }
}

/// What a session's shared ledger must match to serve this request.
struct LedgerFit<'a> {
    owner: &'a JsonMap,
    transport: Option<&'a str>,
    lifts_system: bool,
    fixed_tool_list: bool,
    deferral: Option<Deferral>,
    loader_by_room: bool,
}

impl LedgerFit<'_> {
    /// The same context owner, transport, system lift and tool lists; under the loader-by-room
    /// rule, a ledger that started undeferred also fits.
    fn fits(&self, ledger: &ContextLedger) -> bool {
        ledger.context_owner.as_ref() == Some(self.owner)
            && ledger.transport.as_deref() == self.transport
            && ledger.lifts_system == self.lifts_system
            && ledger.fixed_tools.is_some() == self.fixed_tool_list
            && (ledger.deferral == self.deferral || self.loader_by_room && ledger.deferral.is_none())
    }
}

/// A new ledger's deferral and always-loaded names under the loader-by-room rule: kept where the
/// catalog needs the loader, dropped where it fits the window whole.
fn by_room(
    needs_loader: bool,
    deferral: Option<Deferral>,
    core: Option<BTreeSet<String>>,
) -> (Option<Deferral>, Option<BTreeSet<String>>) {
    if needs_loader {
        (deferral, core)
    } else {
        (None, None)
    }
}

/// Whether replayed thinking is held to the journal's thinking floor. Claude Messages on a model
/// that binds thinking to the system prompt and tool set for every account moves the floor when
/// either changes; Claude Code names its model by an alias, so it is always held.
fn enforces_thinking(transport: Option<&str>, model_id: &str) -> bool {
    transport == Some("claude_code")
        || (transport == Some("anthropic_messages")
            && sylvia_provider::anthropic::binds_thinking_for_every_account(model_id))
}

/// The journal and native records among a session's saved messages: evidence only.
fn journal_records(messages: &[SessionMessage]) -> Vec<Json> {
    messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .filter(|message| {
            matches!(message.content().get("kind").and_then(Json::as_str), Some(JOURNAL_KIND | NATIVE_KIND))
        })
        .map(|message| Json::Object(message.content().clone()))
        .collect()
}

/// What a committed request sets up for its transport before it leaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TransportHook {
    /// ChatGPT: an audit request id, so the runtime thread can be cleared.
    AuditRequest,
    /// Claude Code: the transcript route for its native records.
    NativeRoute,
    None,
}

impl TransportHook {
    fn of(transport: Option<&str>) -> Self {
        match transport {
            Some("codex_app_server") => Self::AuditRequest,
            Some("claude_code") => Self::NativeRoute,
            _ => Self::None,
        }
    }
}

impl ProviderSessionAdapter {
    /// One ledger per session for each owner, shared by every adapter that owner runs, so one
    /// writer keeps the journal and saved evidence is read only when a journal starts. An adapter
    /// without a turn owner keeps its own.
    pub(crate) fn ledger_store(&self) -> Arc<Ledgers> {
        let Some(token) = self.turn.as_ref().and_then(|owner| owner.owner_token()) else {
            return Arc::clone(&self.context_ledgers);
        };
        let mut stores = lock(shared_ledgers());
        stores.retain(|(weak, _)| weak.strong_count() > 0);
        let address = Arc::as_ptr(&token).cast::<()>();
        if let Some((_, ledgers)) = stores.iter().find(|(weak, _)| weak.as_ptr().cast::<()>() == address) {
            return Arc::clone(ledgers);
        }
        let ledgers = Arc::<Ledgers>::default();
        stores.push((Arc::downgrade(&token), Arc::clone(&ledgers)));
        ledgers
    }

    /// The session's ledger, if a ledger-mode request made one.
    pub(crate) fn session_ledger(&self, session_id: &str) -> Option<SessionLedger> {
        lock(&self.ledger_store()).get(session_id).cloned()
    }

    /// The journal's owner, the declared GM context owner or else this campaign session.
    pub(crate) async fn ledger_owner(&self, input: &SessionProviderInput) -> CodedResult<JsonMap> {
        let session = &input.session;
        let mut owner = match self.gm_context_owner(input).await? {
            Some(owner) => owner,
            None => {
                let mut owner = JsonMap::new();
                owner.insert("kind".into(), "gm".into());
                owner.insert("campaign_id".into(), session.campaign_id().map_or(Json::Null, Json::from));
                owner.insert("session_id".into(), session.session_id().into());
                owner
            }
        };
        // A fixed list is declared once for each ledger, and an open question changes which
        // operations there are: it gets a ledger of its own until it is settled.
        if let Some(campaign_id) = session.campaign_id() {
            if let Some(question) = self.turn_owner()?.open_question(campaign_id).await? {
                owner.insert("open_question".into(), question.action_id.into());
                owner.insert("open_question_sequence".into(), (question.prior_answers.len() as i64).into());
            }
        }
        Ok(owner)
    }

    /// A reproducible complete catalog, read without the round's exposure. With `core`, also the
    /// names a deferred list always loads: the application's own tools and every host-local tool,
    /// never a Ruleset mechanic.
    pub(crate) async fn fixed_provider_tools(
        &self,
        input: &SessionProviderInput,
        core: Option<&mut BTreeSet<String>>,
    ) -> CodedResult<Vec<JsonMap>> {
        let owner = self.turn_owner()?;
        let campaign_id = input
            .session
            .campaign_id()
            .ok_or_else(|| CodedError::new("internal_error", "").with_error_type("AssertionError"))?;
        let mut catalog = listing::list_tools(
            owner,
            campaign_id,
            "fixed_session_catalog",
            None,
            Some(input.session.session_id()),
            true,
            &*self.ledger_id_source(),
        )
        .await?;
        if !owner.campaign_head(campaign_id).await?.state.package_lock.entries().is_empty() {
            catalog.extend(action_sequence_model_tools());
        }
        let (tools, names) = session_catalog(&catalog)?;
        if let Some(core) = core {
            core.extend(names);
        }
        Ok(tools)
    }

    /// The session's ledger bound to one provider round (plan, journal, then send). `originals` are
    /// the canonical messages the working context is given, with their tags.
    pub(crate) async fn ledger_hooks(
        self: &Arc<Self>,
        input: &SessionProviderInput,
        bridge: Arc<CheckpointBridge>,
        mut originals: Vec<Tagged>,
        working: WorkingHandle,
        rejection: Rejection,
    ) -> CodedResult<LedgerHooks> {
        let session_id = input.session.session_id().to_owned();
        let owner = self.ledger_owner(input).await?;
        if let Some(campaign_id) = input.session.campaign_id() {
            self.read_open_questions_again(campaign_id, &mut originals).await?;
        }
        let model = self.provider.model_info();
        let transport = model.map(|model| model.transport.clone());
        let lifts_system = model.is_some_and(|model| model.local_server());
        // Every turn owner saves session messages, so the journal is durable.
        let persistent = true;
        let ledgers = self.ledger_store();
        let previous = lock(&ledgers).get(&session_id).cloned();
        let wanted = LedgerFit {
            owner: &owner,
            transport: transport.as_deref(),
            lifts_system,
            fixed_tool_list: self.fixed_tool_list,
            deferral: self.deferred_tool_list,
            loader_by_room: self.loader_by_room,
        };
        let current = previous.clone().filter(|shared| wanted.fits(&lock(shared).ledger));
        let ledger = match current {
            Some(ledger) => ledger,
            None => {
                let mut core = self.deferred_tool_list.map(|_| BTreeSet::new());
                let fixed_tools = if self.fixed_tool_list {
                    Some(self.fixed_provider_tools(input, core.as_mut()).await?)
                } else {
                    None
                };
                let mut deferral = self.deferred_tool_list;
                let mut window = model.and_then(sylvia_provider::types::ModelInfo::context_window);
                if let (true, Some(fixed), Some(names)) = (self.loader_by_room, &fixed_tools, &core) {
                    // The owner's saved session holds the window it recorded (D33).
                    let saved = match self.turn_owner()?.session_context(&session_id).await {
                        Ok(context) => context.messages,
                        Err(_) => input.history.messages.clone(),
                    };
                    let messages: Vec<Json> =
                        originals.iter().map(|tagged| Json::Object(tagged.message.clone())).collect();
                    window = room_window(self.provider.as_ref(), &saved, &messages, fixed, names);
                    let needs_loader = room_needs_loader(fixed, names, model, window);
                    (deferral, core) = by_room(needs_loader, deferral, core);
                }
                let mut ledger = ContextLedger::new(
                    &session_id,
                    Some(owner.clone()),
                    transport.clone(),
                    fixed_tools,
                    core,
                    deferral,
                    self.ledger_id_source(),
                );
                ledger.lifts_system = lifts_system;
                ledger.window = window;
                if let Some(previous) = &previous {
                    // A different owner or transport is a new epoch; keep the reset visible.
                    ledger.state = lock(previous).ledger.state.clone();
                }
                let shared = Arc::new(Mutex::new(SharedLedger { ledger, commits: 0 }));
                lock(&ledgers).insert(session_id.clone(), Arc::clone(&shared));
                shared
            }
        };
        let context_id = self.gm_request_context_id(input).await?;
        let thinking_enforced =
            enforces_thinking(transport.as_deref(), model.map_or("", |model| model.wire_model_id()));
        // The owner's saved session, not this request's history view: a Retry's view leaves out
        // the failed attempt's evidence, its journal records among them.
        let saved_messages =
            match self.turn_owner()?.session_evidence(&session_id, &[JOURNAL_KIND, NATIVE_KIND]).await {
                Ok(messages) => messages,
                Err(_) => input.history.messages.clone(),
            };
        let saved: Arc<Vec<Json>> = Arc::new(journal_records(&saved_messages));
        let originals = Arc::new(originals);
        let measured: Arc<Mutex<Option<Measured>>> = Arc::default();

        // The canonical messages behind a projection, each with its tags.
        let canonical = {
            let (working, originals, rejection) =
                (Arc::clone(&working), Arc::clone(&originals), Arc::clone(&rejection));
            Arc::new(move |projected: &[JsonMap]| -> ProviderResult<Vec<Tagged>> {
                let context = working.get().and_then(Weak::upgrade).ok_or_else(|| {
                    failure(
                        &rejection,
                        CodedError::new("internal_error", "The ledger request has no working context"),
                    )
                })?;
                let origins = context.projected_origins(projected)?;
                Ok(origins
                    .iter()
                    .zip(projected)
                    .map(|(origin, message)| match origin.and_then(|index| originals.get(index)) {
                        Some(original) => original.clone(),
                        None => Tagged::plain(message.clone()),
                    })
                    .collect())
            })
        };
        let plan = {
            let (ledger, saved, rejection, context_id) =
                (Arc::clone(&ledger), Arc::clone(&saved), Arc::clone(&rejection), context_id.clone());
            Arc::new(
                move |canonical: &[Tagged], tools: Option<&[Json]>| -> ProviderResult<(WireFrame, u64)> {
                    let read = || saved.as_ref().clone();
                    let offered = objects(tools);
                    let mut shared = lock(&ledger);
                    let frame = shared
                        .ledger
                        .plan(canonical, &context_id, &read, offered.as_deref(), false, thinking_enforced)
                        .map_err(|error| domain_failure(&rejection, &error))?;
                    Ok((frame, shared.commits))
                },
            )
        };

        // Size planning and the send plan the same request; the measured frame is kept so the
        // send reuses it when nothing changed in between (same list, journal and tools).
        let measure = {
            let (canonical, plan, measured) =
                (Arc::clone(&canonical), Arc::clone(&plan), Arc::clone(&measured));
            Arc::new(move |projected: &[JsonMap], tools: Option<&[Json]>| -> ProviderResult<Vec<JsonMap>> {
                let (frame, commits) = plan(&canonical(projected)?, tools)?;
                let wire = frame.wire.clone();
                *lock(&measured) = Some(Measured {
                    projected: projected.to_vec(),
                    commits,
                    tools: tools.map(<[Json]>::to_vec),
                    frame,
                });
                Ok(wire)
            })
        };

        // The hooks live in the working context the adapter keeps, so they hold the adapter
        // weakly: a strong reference would keep the adapter, and with it the owner's store, alive
        // forever. A round's stream holds the adapter while the request runs.
        let finalize = {
            let (adapter, input, ledger) = (Arc::downgrade(self), input.clone(), Arc::clone(&ledger));
            let (canonical, plan, measured, rejection) =
                (Arc::clone(&canonical), Arc::clone(&plan), Arc::clone(&measured), Arc::clone(&rejection));
            let (bridge, owner, transport) = (Arc::clone(&bridge), owner.clone(), transport.clone());
            Arc::new(move |projected: Vec<JsonMap>, tools: Option<Vec<Json>>| {
                let (adapter, input, ledger) = (Weak::clone(&adapter), input.clone(), Arc::clone(&ledger));
                let (canonical, plan, measured, rejection) = (
                    Arc::clone(&canonical),
                    Arc::clone(&plan),
                    Arc::clone(&measured),
                    Arc::clone(&rejection),
                );
                let (bridge, owner, transport) = (Arc::clone(&bridge), owner.clone(), transport.clone());
                Box::pin(async move {
                    let adapter = adapter.upgrade().ok_or_else(|| {
                        ProviderError::new(ErrorKind::Internal, "provider session adapter closed")
                    })?;
                    let held = lock(&measured).take();
                    let commits = lock(&ledger).commits;
                    let frame = Measured::frame_for(held, &projected, commits, tools.as_deref(), || {
                        Ok(plan(&canonical(&projected)?, tools.as_deref())?.0)
                    })?;
                    if let (Some(record), true) = (&frame.record, persistent) {
                        // Durable before the request leaves: replay after a restart rehydrates
                        // the same journal, with native continuation still attached by reference.
                        bridge.save(record.clone()).await?;
                    }
                    let committed = lock(&ledger).commit(&frame);
                    match TransportHook::of(transport.as_deref()) {
                        // This request may keep a ChatGPT runtime thread; the provider clears it.
                        TransportHook::AuditRequest => {
                            set_ledger_request(Some(format!("audit-{}", adapter.uuid_hex())))
                        }
                        TransportHook::NativeRoute => {
                            let route = claude_native_route(
                                &ledger,
                                &frame,
                                &bridge,
                                committed,
                                &owner,
                                &adapter.ids,
                            )
                            .map_err(|error| domain_failure(&rejection, &error))?;
                            set_native_route(Some(route));
                        }
                        TransportHook::None => {}
                    }
                    let thinking_before = frame
                        .prefix_len()
                        .saturating_add(usize::try_from(frame.state.thinking_floor).unwrap_or(0));
                    let has_tools = offers_tools(tools.as_deref());
                    adapter
                        .attach_native_continuation_before(frame.wire, &input, has_tools, thinking_before)
                        .await
                        .map_err(|error| failure(&rejection, error))
                }) as sylvia_provider::BoxFuture<'static, ProviderResult<Vec<JsonMap>>>
            })
        };

        // Compaction planning found only superseded journal records over budget.
        let rebase = {
            let (ledger, measured) = (Arc::clone(&ledger), Arc::clone(&measured));
            Arc::new(move || {
                lock(&ledger).ledger.request_rebase();
                *lock(&measured) = None;
            })
        };
        // The service rejected a replayed thinking block: strip all of them, once.
        let strip = {
            let (ledger, measured) = (Arc::clone(&ledger), Arc::clone(&measured));
            Arc::new(move || {
                lock(&ledger).ledger.request_thinking_strip();
                *lock(&measured) = None;
            })
        };
        // One tool list: what the provider is sent for a request offering these tools.
        let wire_tools = {
            let (ledger, saved) = (Arc::clone(&ledger), Arc::clone(&saved));
            Arc::new(move |tools: Option<Vec<Json>>| -> Option<Vec<Json>> {
                let read = || saved.as_ref().clone();
                let offered = objects(tools.as_deref());
                lock(&ledger)
                    .ledger
                    .sent_tools(offered.as_deref(), &read)
                    .map(|tools| tools.into_iter().map(Json::Object).collect())
            })
        };
        Ok(LedgerHooks {
            finalize_request: Some(finalize),
            measure_wire: Some(measure),
            rebase_wire: Some(rebase),
            strip_thinking: Some(strip),
            wire_tools: Some(wire_tools),
        })
    }
}

/// Whether a request offers the model any tool.
fn offers_tools(tools: Option<&[Json]>) -> bool {
    tools.is_some_and(|tools| !tools.is_empty())
}

/// Claude Code's transcript inputs, earlier request boundaries and the CLI's records. The callback
/// keeps what this step's session file contained, in memory for the next request and as session
/// evidence.
fn claude_native_route(
    ledger: &SessionLedger,
    frame: &WireFrame,
    bridge: &Arc<CheckpointBridge>,
    committed: u64,
    owner: &JsonMap,
    ids: &Arc<dyn Fn() -> String + Send + Sync>,
) -> Result<NativeRoute, DomainError> {
    let state = frame.state.clone();
    let inputs = native_inputs(&state);
    let boundary = state.entries.len();
    let native_records: BTreeMap<usize, Vec<Json>> = inputs
        .records
        .into_iter()
        .filter_map(|(key, records)| usize::try_from(key).ok().map(|key| (key, records)))
        .collect();
    let answers: BTreeMap<usize, Json> = native_answers(&state)
        .into_iter()
        .filter_map(|(key, answer)| usize::try_from(key).ok().map(|key| (key, Json::Object(answer))))
        .collect();
    let (ledger, bridge, owner, ids) =
        (Arc::clone(ledger), Arc::clone(bridge), owner.clone(), Arc::clone(ids));
    let state = Arc::new(state);
    let on_collected = Arc::new(move |result: NativeCollection| {
        let (ledger, bridge, owner, ids, state) =
            (Arc::clone(&ledger), Arc::clone(&bridge), owner.clone(), Arc::clone(&ids), Arc::clone(&state));
        Box::pin(async move {
            let owner = Json::Object(owner);
            let payload = native_record(
                &state,
                &ids(),
                Some(&owner),
                boundary,
                result.status,
                result.reason,
                &result.records,
                result.answer.as_ref().and_then(Json::as_object),
            );
            {
                let mut shared = lock(&ledger);
                if shared.commits == committed {
                    if let Some(current) = shared.ledger.state.as_mut() {
                        let mut native = JsonMap::new();
                        native.insert("status".into(), result.status.into());
                        native.insert("records".into(), payload["records"].clone());
                        if let Some(answer) = payload.get("answer") {
                            native.insert("answer".into(), answer.clone());
                        }
                        current.native.insert(boundary as i64, native);
                    }
                }
            }
            let _ = bridge.save(payload).await;
        }) as sylvia_provider::BoxFuture<'static, ()>
    });
    Ok(NativeRoute {
        stable_count: frame.prefix_len(),
        entry_count: boundary,
        boundaries: inputs.boundaries,
        native_records,
        native_answers: answers,
        on_collected: Some(on_collected),
    })
}

/// A session's whole tool catalog from its listing (`catalog`, the action-sequence tools
/// included where the campaign has packages): the provider definitions with the history tool,
/// sorted by name, and the names that are not Ruleset mechanics, which a deferred list declares
/// in full.
pub fn session_catalog(catalog: &[ModelMechanicsTool]) -> CodedResult<(Vec<JsonMap>, BTreeSet<String>)> {
    let (tools, aliases) = super::tools::provider_tools(catalog)?;
    let mut tools: Vec<JsonMap> = tools.into_iter().filter_map(|tool| tool.as_object().cloned()).collect();
    tools.push(history_tool().as_object().cloned().unwrap_or_default());
    let name = |tool: &JsonMap| -> String {
        tool.get("function")
            .and_then(|function| function.get("name"))
            .map_or_else(String::new, sylvia_domain::json_read::python_text)
    };
    let mechanics: BTreeSet<&String> =
        aliases.iter().filter(|(_, tool)| tool.category == "mechanic").map(|(alias, _)| alias).collect();
    let core = tools.iter().map(name).filter(|tool| !mechanics.contains(tool)).collect();
    tools.sort_by_key(name);
    Ok((tools, core))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    use crate::context_ledger::journal::JournalState;

    fn object(pairs: &[(&str, Json)]) -> JsonMap {
        pairs.iter().map(|(key, value)| ((*key).to_owned(), value.clone())).collect()
    }

    fn owner(name: &str) -> JsonMap {
        object(&[("owner", json!(name))])
    }

    fn ledger(transport: &str, fixed: bool, deferral: Option<Deferral>) -> ContextLedger {
        let fixed_tools = fixed.then(Vec::new);
        let core = deferral.map(|_| BTreeSet::new());
        let mut ledger = ContextLedger::new(
            "session-1",
            Some(owner("gm")),
            Some(transport.to_owned()),
            fixed_tools,
            core,
            deferral,
            Arc::new(|| "id".to_owned()),
        );
        ledger.lifts_system = false;
        ledger
    }

    fn message(text: &str) -> JsonMap {
        object(&[("role", json!("user")), ("content", json!(text))])
    }

    /// Five wire messages: three before the journal's two entries.
    fn frame() -> WireFrame {
        let mut state = JournalState::fresh("epoch-1", json!(1));
        state.entries = vec![message("a"), message("b")];
        WireFrame {
            wire: ["system", "host", "notes", "a", "b"].map(message).to_vec(),
            state,
            record: None,
            prefix_sha256: String::new(),
            tool_list: Vec::new(),
        }
    }

    #[test]
    fn a_shared_ledger_serves_only_a_request_it_was_built_for() {
        let gm = owner("gm");
        let wanted = LedgerFit {
            owner: &gm,
            transport: Some("anthropic_messages"),
            lifts_system: false,
            fixed_tool_list: true,
            deferral: Some(Deferral::Loader),
            loader_by_room: false,
        };
        let built = ledger("anthropic_messages", true, Some(Deferral::Loader));
        assert!(wanted.fits(&built));
        let other = owner("builder");
        assert!(!LedgerFit { owner: &other, ..wanted }.fits(&built));
        assert!(!LedgerFit { transport: Some("chat_completions"), ..wanted }.fits(&built));
        assert!(!LedgerFit { lifts_system: true, ..wanted }.fits(&built));
        assert!(!LedgerFit { fixed_tool_list: false, ..wanted }.fits(&built));
        assert!(!LedgerFit { deferral: Some(Deferral::Native), ..wanted }.fits(&built));
        // The loader-by-room rule starts a ledger undeferred where the catalog fits whole.
        let undeferred = ledger("anthropic_messages", true, None);
        assert!(!wanted.fits(&undeferred));
        assert!(LedgerFit { loader_by_room: true, ..wanted }.fits(&undeferred));
        assert!(!LedgerFit { loader_by_room: true, ..wanted }.fits(&ledger(
            "anthropic_messages",
            true,
            Some(Deferral::Native)
        )));
    }

    /// `narrate` is the application's own tool, not a Ruleset mechanic: a deferred list (Claude
    /// Code, Sylvia's loader) declares it in full from the first request, so it is never loaded on
    /// demand or reached through `call_mechanic`.
    #[test]
    fn narrate_is_declared_in_full_on_a_deferred_list() {
        let schema = object(&[("type", json!("object")), ("properties", json!({}))]);
        let mut mechanic = crate::stateless_mcp::ModelMechanicsTool::new(
            "sylvia.srd-lite",
            "1",
            "0".repeat(64),
            "roll_attack",
            "combat.attack",
            schema,
        );
        mechanic.parameter_derivations = Some(JsonMap::new());
        mechanic.category = "mechanic".to_owned();
        let narrate = crate::stateless_mcp::listing::narrate_tool();
        let (tools, core) = session_catalog(&[mechanic, narrate]).expect("a catalog");
        // Provider names carry the tool's alias prefix (`tool_<hash>_narrate`).
        let names: Vec<&str> = tools.iter().filter_map(|tool| tool["function"]["name"].as_str()).collect();
        let narrate = names.iter().find(|name| name.ends_with("_narrate")).expect("narrate is listed");
        assert!(core.contains(*narrate), "{core:?}");
        assert!(!core.iter().any(|name| name.contains("roll_attack")), "a mechanic stays deferred: {core:?}");
    }

    #[test]
    fn the_room_rule_keeps_the_deferral_only_where_the_loader_is_needed() {
        let core = Some(BTreeSet::from(["roll".to_owned()]));
        assert_eq!(
            by_room(true, Some(Deferral::Loader), core.clone()),
            (Some(Deferral::Loader), core.clone())
        );
        assert_eq!(by_room(false, Some(Deferral::Loader), core), (None, None));
    }

    #[test]
    fn replayed_thinking_is_held_for_claude_code_and_binding_claude_models() {
        assert!(enforces_thinking(Some("claude_code"), "opus"));
        assert!(enforces_thinking(Some("anthropic_messages"), "claude-opus-5-5"));
        assert!(!enforces_thinking(Some("anthropic_messages"), "claude-haiku-4-5"));
        assert!(!enforces_thinking(Some("chat_completions"), "claude-opus-5-5"));
        assert!(!enforces_thinking(None, "claude-opus-5-5"));
    }

    #[test]
    fn only_saved_evidence_of_the_journal_kinds_is_read() {
        let saved = |sequence: i64, kind: SessionMessageKind, record_kind: &str| {
            sylvia_domain::session::SessionMessage::new(
                "session-1",
                sequence,
                format!("message-{sequence}"),
                kind,
                &json!({"kind": record_kind}),
                None,
            )
            .unwrap()
        };
        let messages = [
            saved(1, SessionMessageKind::Evidence, JOURNAL_KIND),
            saved(2, SessionMessageKind::Evidence, NATIVE_KIND),
            saved(3, SessionMessageKind::Evidence, "working_context_checkpoint"),
            saved(4, SessionMessageKind::Talk, JOURNAL_KIND),
        ];
        let read: Vec<Json> = journal_records(&messages);
        assert_eq!(read, vec![json!({"kind": JOURNAL_KIND}), json!({"kind": NATIVE_KIND})]);
    }

    #[test]
    fn a_measured_plan_is_reused_only_for_the_same_request() {
        let projected = vec![message("a")];
        let tools = vec![json!({"name": "roll"})];
        let held = || {
            let mut frame = frame();
            frame.prefix_sha256 = "measured".to_owned();
            Some(Measured { projected: projected.clone(), commits: 2, tools: Some(tools.clone()), frame })
        };
        let replan = || -> Result<WireFrame, ()> {
            let mut frame = frame();
            frame.prefix_sha256 = "replanned".to_owned();
            Ok(frame)
        };
        let chosen = |held, projected: &[JsonMap], commits, tools| {
            Measured::frame_for(held, projected, commits, tools, replan).unwrap().prefix_sha256
        };
        assert_eq!(chosen(held(), &projected, 2, Some(&tools)), "measured");
        assert_eq!(chosen(held(), &[message("b")], 2, Some(&tools)), "replanned");
        assert_eq!(chosen(held(), &projected, 3, Some(&tools)), "replanned");
        assert_eq!(chosen(held(), &projected, 2, None), "replanned");
        assert_eq!(chosen(None, &projected, 2, Some(&tools)), "replanned");
    }

    #[test]
    fn each_commit_counts_once() {
        let mut shared = SharedLedger { ledger: ledger("claude_code", false, None), commits: 0 };
        assert_eq!(shared.commit(&frame()), 1);
        assert_eq!(shared.commit(&frame()), 2);
        assert_eq!(shared.ledger.state, Some(frame().state));
    }

    #[test]
    fn chatgpt_and_claude_code_requests_get_their_own_hooks() {
        assert_eq!(TransportHook::of(Some("codex_app_server")), TransportHook::AuditRequest);
        assert_eq!(TransportHook::of(Some("claude_code")), TransportHook::NativeRoute);
        assert_eq!(TransportHook::of(Some("anthropic_messages")), TransportHook::None);
        assert_eq!(TransportHook::of(None), TransportHook::None);
    }

    /// Claude Code's route for a frame, and what its collection callback leaves in the journal
    /// when the ledger has made `commits` commits by the time the CLI's records arrive.
    async fn collected(commits: u64) -> (NativeRoute, Option<JsonMap>) {
        let mut built = ledger("claude_code", false, None);
        built.state = Some(frame().state);
        let shared: SessionLedger = Arc::new(Mutex::new(SharedLedger { ledger: built, commits }));
        let bridge = Arc::new(CheckpointBridge::new());
        let ids: Arc<dyn Fn() -> String + Send + Sync> = Arc::new(|| "native-1".to_owned());
        let route = claude_native_route(&shared, &frame(), &bridge, 1, &owner("gm"), &ids).unwrap();
        let collect = route.on_collected.clone().unwrap();
        let run = tokio::spawn(collect(NativeCollection {
            status: "collected",
            records: vec![json!({"type": "assistant"})],
            reason: None,
            answer: None,
        }));
        // The owner never accepts the save, so the callback ends once the write is dropped.
        let write = loop {
            if let Some(write) = bridge.take() {
                break write;
            }
            tokio::task::yield_now().await;
        };
        assert_eq!(write.payload["kind"], json!(NATIVE_KIND));
        drop(write);
        run.await.unwrap();
        let native = lock(&shared).ledger.state.as_ref().unwrap().native.get(&2).cloned();
        (route, native)
    }

    #[tokio::test]
    async fn claude_codes_route_starts_after_the_prefix_and_keeps_only_current_records() {
        let (route, native) = collected(1).await;
        assert_eq!((route.stable_count, route.entry_count), (3, 2));
        assert_eq!(native.as_ref().map(|native| native["status"].clone()), Some(json!("collected")));
        // A later commit made the collection stale: the journal keeps what it has.
        let (_, stale) = collected(2).await;
        assert_eq!(stale, None);
    }

    #[test]
    fn only_a_non_empty_tool_list_offers_tools() {
        assert!(offers_tools(Some(&[json!({"name": "roll"})])));
        assert!(!offers_tools(Some(&[])));
        assert!(!offers_tools(None));
    }
}
