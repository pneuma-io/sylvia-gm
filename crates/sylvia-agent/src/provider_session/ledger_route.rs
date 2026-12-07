//! The context ledger in a GM request: `agent/_provider_session.py`'s `_ledger_owner`,
//! `_fixed_provider_tools`, `_ledger_hooks`, `_claude_native_route` and `_ledger_store`.
//!
//! Python's ledger reads each canonical message's tags off the very objects the working
//! context projects. Rust's working context copies messages, so each hook finds a projected
//! message's tags through its origin
//! ([`crate::working_context::WorkingContextProvider::projected_origins`]).
//!
//! `CURRENT_WIRE_FRAME` (the latest frame's observation, for benchmark provenance) is not
//! kept: nothing in the application reads it.

use super::context::{ProviderSessionAdapter, SessionProviderInput};
use super::tagged::Tagged;
use crate::context_ledger::journal::{native_answers, native_inputs, native_record};
use crate::context_ledger::ledger::{ContextLedger, WireFrame};
use crate::context_ledger::{JOURNAL_KIND, NATIVE_KIND};
use crate::stateless_mcp::{action_sequence_model_tools, listing, ModelMechanicsTool};
use crate::working_context::{history_tool, CheckpointBridge, LedgerHooks, WorkingContextProvider};
use serde_json::Value as Json;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::error::DomainError;
use sylvia_domain::session::SessionMessageKind;
use sylvia_provider::claude_native::{set_native_route, NativeCollection, NativeRoute};
use sylvia_provider::context_mode::set_ledger_request;
use sylvia_provider::error::{ErrorKind, ProviderError, ProviderResult};

/// The opening request a ledger route sends before its session has a journal: the wire messages
/// and tool list the ledger plans for `canonical` (the tagged opening messages) when the round
/// offers `offered` and the session's fixed catalog is `fixed_catalog`. The guided-start
/// preflight measures it, so it measures what the opening sends (#382).
pub fn opening_ledger_request(
    adapter: &ProviderSessionAdapter,
    session_id: &str,
    canonical: &[Tagged],
    fixed_catalog: &[crate::stateless_mcp::ModelMechanicsTool],
    offered: &[Json],
) -> CodedResult<(Vec<Json>, Option<Vec<Json>>)> {
    let (fixed, mut core) = if adapter.fixed_tool_list() {
        let (tools, names) = session_catalog(fixed_catalog)?;
        (Some(tools), adapter.deferred_tool_list().map(|_| names))
    } else {
        (None, adapter.deferred_tool_list().map(|_| BTreeSet::new()))
    };
    let model = adapter.provider.model_info();
    // The tool surface the session's ledger will choose (`room_deferral`), so the preflight
    // measures what the opening sends.
    let mut deferral = adapter.deferred_tool_list();
    if let (true, Some(tools), Some(names)) = (adapter.loader_by_room(), &fixed, &core) {
        if !room_needs_loader(tools, names, model) {
            (deferral, core) = (None, None);
        }
    }
    let transport = model.map(|model| model.transport.clone());
    let mut ledger = ContextLedger::new(
        session_id,
        None,
        transport,
        adapter.one_tool_list(),
        fixed,
        core,
        deferral,
        Arc::clone(&adapter.ids),
    );
    let offered: Vec<JsonMap> = offered.iter().filter_map(|tool| tool.as_object().cloned()).collect();
    let none = Vec::new;
    let frame =
        ledger.plan(canonical, "start_preflight", &none, Some(&offered), false, false).map_err(|error| {
            error.rejection().unwrap_or_else(|| CodedError::new("internal_error", error.message()))
        })?;
    let tools =
        ledger.sent_tools(Some(&offered), &none).map(|tools| tools.into_iter().map(Json::Object).collect());
    Ok((frame.wire.into_iter().map(Json::Object).collect(), tools))
}

/// Whether a session whose ledger would use Sylvia's loader by default needs it, by the room
/// rule (`loader_for_room`): the session's ledger and Start's preflight decide alike. The offline
/// estimate (three bytes a token), never one learned from usage, so every process and every
/// reopen of the session chooses alike.
pub fn room_needs_loader(
    fixed: &[JsonMap],
    core: &BTreeSet<String>,
    model: Option<&sylvia_provider::types::ModelInfo>,
) -> bool {
    let offline = sylvia_provider::token_estimate::TokenEstimateHook::new();
    let window = model.and_then(sylvia_provider::types::ModelInfo::context_window);
    let estimate = |value: &Json| offline.estimate(value, model);
    crate::context_ledger::tools::loader_for_room(fixed, core, window, estimate)
}

/// One session's ledger, and how many frames it has committed (Python compares the state
/// object itself: `ledger.state is state`).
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

/// `_SHARED_LEDGERS`: each owner's ledgers, for as long as the owner lives.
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
/// class, anything else unexpected (Python raises it out of the request as it is).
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

impl ProviderSessionAdapter {
    /// `_ledger_store()`: one ledger per session for each owner, shared by every adapter that
    /// owner runs, so one writer keeps the journal and saved evidence is read only when a
    /// journal starts. An adapter without a turn owner keeps its own.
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

    /// `_ledger_owner(provider_input)`: the journal's owner, the declared GM context owner or
    /// else this campaign session.
    pub(crate) async fn ledger_owner(&self, input: &SessionProviderInput) -> CodedResult<JsonMap> {
        if let Some(owner) = self.gm_context_owner(input).await? {
            return Ok(owner);
        }
        let session = &input.session;
        let mut owner = JsonMap::new();
        owner.insert("kind".into(), "gm".into());
        owner.insert("campaign_id".into(), session.campaign_id().map_or(Json::Null, Json::from));
        owner.insert("session_id".into(), session.session_id().into());
        Ok(owner)
    }

    /// `_fixed_provider_tools(provider_input, core)`: a reproducible complete catalog, read
    /// without the round's exposure. With `core`, also the names a deferred list always loads:
    /// the application's own tools and every host-local tool, never a Ruleset mechanic.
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
            &*self.ids,
        )
        .await?;
        if !owner.snapshot(campaign_id).await?.state.package_lock.entries().is_empty() {
            catalog.extend(action_sequence_model_tools());
        }
        let (tools, names) = session_catalog(&catalog)?;
        if let Some(core) = core {
            core.extend(names);
        }
        Ok(tools)
    }

    /// `_ledger_hooks(provider_input, provider, bridge)`: the session's ledger bound to one
    /// provider round (plan, journal, then send). `originals` are the canonical messages the
    /// working context is given, with their tags.
    pub(crate) async fn ledger_hooks(
        self: &Arc<Self>,
        input: &SessionProviderInput,
        bridge: Arc<CheckpointBridge>,
        originals: Vec<Tagged>,
        working: WorkingHandle,
        rejection: Rejection,
    ) -> CodedResult<LedgerHooks> {
        let session_id = input.session.session_id().to_owned();
        let owner = self.ledger_owner(input).await?;
        let model = self.provider.model_info();
        let transport = model.map(|model| model.transport.clone());
        let lifts_system = model.is_some_and(|model| model.local_server());
        // Every turn owner saves session messages, so the journal is durable.
        let persistent = true;
        let ledgers = self.ledger_store();
        let previous = lock(&ledgers).get(&session_id).cloned();
        let current = previous.clone().filter(|shared| {
            let shared = lock(shared);
            shared.ledger.context_owner.as_ref() == Some(&owner)
                && shared.ledger.transport == transport
                && shared.ledger.lifts_system == lifts_system
                && shared.ledger.fixed_tools.is_some() == self.fixed_tool_list
                && (shared.ledger.deferral.as_deref() == self.deferred_tool_list
                    || self.loader_by_room && shared.ledger.deferral.is_none())
        });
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
                if let (true, Some(fixed), Some(names)) = (self.loader_by_room, &fixed_tools, &core) {
                    if !room_needs_loader(fixed, names, model) {
                        (deferral, core) = (None, None);
                    }
                }
                let mut ledger = ContextLedger::new(
                    &session_id,
                    Some(owner.clone()),
                    transport.clone(),
                    self.one_tool_list,
                    fixed_tools,
                    core,
                    deferral,
                    Arc::clone(&self.ids),
                );
                ledger.lifts_system = lifts_system;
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
        // Claude Messages: on models where every account binds thinking to the system prompt
        // and tool set, a change moves the journal's thinking floor before it is replayed.
        // Claude Code names its model by an alias, so its replayed thinking (#220) is always
        // held to the floor.
        let thinking_enforced = transport.as_deref() == Some("claude_code")
            || (transport.as_deref() == Some("anthropic_messages")
                && sylvia_provider::anthropic::binds_thinking_for_every_account(
                    model.map_or("", |model| model.wire_model_id()),
                ));
        // The owner's saved session, not this request's history view: a Retry's view leaves out
        // the failed attempt's evidence, its journal records among them.
        let saved_messages = match self.turn_owner()?.session_context(&session_id).await {
            Ok(context) => context.messages,
            Err(_) => input.history.messages.clone(),
        };
        let saved: Arc<Vec<Json>> = Arc::new(
            saved_messages
                .iter()
                .filter(|message| message.kind() == SessionMessageKind::Evidence)
                .filter(|message| {
                    matches!(
                        message.content().get("kind").and_then(Json::as_str),
                        Some(JOURNAL_KIND | NATIVE_KIND)
                    )
                })
                .map(|message| Json::Object(message.content().clone()))
                .collect(),
        );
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
                    let frame = match held {
                        Some(held)
                            if held.projected == projected
                                && held.commits == commits
                                && held.tools == tools =>
                        {
                            held.frame
                        }
                        _ => plan(&canonical(&projected)?, tools.as_deref())?.0,
                    };
                    if let (Some(record), true) = (&frame.record, persistent) {
                        // Durable before the request leaves: replay after a restart rehydrates
                        // the same journal, with native continuation still attached by reference.
                        bridge.save(record.clone()).await?;
                    }
                    let committed = {
                        let mut shared = lock(&ledger);
                        shared.ledger.commit(&frame);
                        shared.commits += 1;
                        shared.commits
                    };
                    match transport.as_deref() {
                        // This request may keep a ChatGPT runtime thread; the provider clears it.
                        Some("codex_app_server") => {
                            set_ledger_request(Some(format!("audit-{}", adapter.uuid_hex())))
                        }
                        Some("claude_code") => {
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
                        _ => {}
                    }
                    let thinking_before = (frame.wire.len() - frame.state.entries.len())
                        .saturating_add(usize::try_from(frame.state.thinking_floor).unwrap_or(0));
                    let has_tools = tools.as_ref().is_some_and(|tools| !tools.is_empty());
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

/// `_claude_native_route(ledger, frame, bridge, persistent)`: Claude Code's transcript inputs,
/// earlier request boundaries and the CLI's records. The callback keeps what this step's
/// session file contained, in memory for the next request and as session evidence.
fn claude_native_route(
    ledger: &SessionLedger,
    frame: &WireFrame,
    bridge: &Arc<CheckpointBridge>,
    committed: u64,
    owner: &JsonMap,
    ids: &Arc<dyn Fn() -> String + Send + Sync>,
) -> Result<NativeRoute, DomainError> {
    let state = frame.state.clone();
    let inputs = native_inputs(&state)?;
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
        stable_count: frame.wire.len() - boundary,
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
