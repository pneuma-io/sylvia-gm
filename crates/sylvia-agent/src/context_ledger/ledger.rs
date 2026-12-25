//! Canonical GM requests reconciled into an append-only wire journal for one session, so each
//! provider request extends the previous one byte for byte.
//!
//! [`ContextLedger::plan`] computes the next request without changing the ledger (it is also used
//! for size planning); [`ContextLedger::commit`] adopts a planned frame once its journal record
//! is saved. The tool list read from saved records is cached on the ledger the first time a
//! request needs it.

use super::journal::{chain, journal_int, load_journal, native_gap, saved_tip, JournalState};
use super::state::{
    apply_state_update, comparable_facts, narration_facts_given, parse_state, request_values,
    slim_decision_record, slim_narration_facts, slim_repeated_copies, slim_result_content,
    slim_transition_result, split_narration_facts, state_update, update_record_content,
};
use super::tools::{
    addition_block, callable_change_record, callable_names, callable_record, canonical_tool,
    deferred_definitions, merged_tool_list, names_only_the_callable, prefix_fingerprint,
    surfaced as surfaced_names, tools_fingerprint, toolset_fingerprint, CallableView, MergedTools,
};
use super::wire::{
    canonical_json, conversation_keys, is_data_record, is_host_record, label, sha, wire_message,
};
use super::{
    check_fixed_blocks_tagged, facts_added_header, facts_header, host_seal, ledger_contract, seal_prefix,
    withdrawn, Deferral, Tagged, ACTIVE_RECORDS_KEY, CALLABLE_LABEL, CONTINUE_LABEL, CONTINUE_RECORD_TEXT,
    DECISION_LABEL, DROPPED_CONTROL_PREFIXES, IDENTITY_PREFIXES, JOURNAL_KIND, JOURNAL_VERSION,
    LATEST_WINS_LABELS, LIFTING_TRANSPORTS, MARKER_KEYS, NARRATION_FACTS_LABEL, NOTE_LABEL,
    PREPARATION_LABEL, STABLE_KEY, STATE_LABEL, TOOL_CHANGE_CLASS, TOOL_CHANGE_LABEL, TRANSITION_LABEL,
    UPDATE_LABEL, WITHDRAWN_LABELS,
};
use crate::fixed_tool_projection::{argument_choices, argument_choices_record};
use crate::json_map::object;
use crate::tool_loader::{
    callable_names as loader_callable_names, callable_record as loader_callable_record,
    choices_record as loader_choices_record, compact_definition, defined_in_result, definition_in_result,
    definitions_record as loader_definitions_record, project_conversation, tool_name, MechanicNames,
    CHOICES_LABEL, DEFINITIONS_LABEL,
};
use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use sylvia_base::{json, JsonMap};
use sylvia_domain::error::{DomainError, DomainResult};
use sylvia_domain::json_read::same_value;
use sylvia_domain::json_read::{is_true, python_text};

/// The source of journal record ids.
pub type Ids = Arc<dyn Fn() -> String + Send + Sync>;

/// One reconciled request: the wire list and the journal record to persist.
#[derive(Debug, Clone, PartialEq)]
pub struct WireFrame {
    pub wire: Vec<JsonMap>,
    pub state: JournalState,
    pub record: Option<JsonMap>,
    pub prefix_sha256: String,
    /// Every tool sent up to and including this request.
    pub tool_list: Vec<JsonMap>,
}

impl WireFrame {
    /// How many wire messages come before the journal's entries: the system prefix and the
    /// host records sent ahead of the conversation.
    pub fn prefix_len(&self) -> usize {
        self.wire.len() - self.state.entries.len()
    }
}

/// The wire journal of one session.
#[derive(Clone)]
pub struct ContextLedger {
    pub session_id: String,
    pub context_owner: Option<JsonMap>,
    pub transport: Option<String>,
    /// The server moves system messages out of conversation order whatever the transport, as
    /// a local server's chat template can (Ollama joins them into the opening system block), so
    /// host records go as sealed user records.
    pub lifts_system: bool,
    pub seal: String,
    /// The full, state-independent definitions (fixed and deferred lists).
    pub fixed_tools: Option<Vec<JsonMap>>,
    /// Deferred list: the names always loaded.
    pub core_tools: Option<BTreeSet<String>>,
    pub deferral: Option<Deferral>,
    /// What the provider is declared: the fixed tools, or the deferred catalog.
    pub declared_tools: Option<Vec<JsonMap>>,
    declared_names: HashSet<String>,
    /// Loader: the short names the model sees for the catalog's mechanics.
    pub mechanic_names: Option<MechanicNames>,
    /// The tools sent so far in first-sent order; `None` until read from saved records.
    pub tool_list: Option<Vec<JsonMap>>,
    pub state: Option<JournalState>,
    pub prefix_sha256: Option<String>,
    /// A declared reset requested for the next frame of this epoch: `(reason, epoch)`.
    pub pending_reset: Option<(String, String)>,
    /// The epoch whose next request strips every replayed thinking block.
    pub pending_strip: Option<String>,
    /// The model's context window in tokens, if known: what a loader request may carry of the
    /// definitions a compaction took out ([`CARRY_EACH_PART`], [`CARRY_ALL_PART`]).
    pub window: Option<i64>,
    ids: Ids,
}

/// Loader: after a request lost reads (a compaction summarized them), the newest still offered
/// come back in full, each at most this part of the window, together at most [`CARRY_ALL_PART`].
/// Claude Code puts back invoked skills after its compaction the same way, newest first: up to
/// 5,000 tokens each and 25,000 in all, on a 200,000-token window.
pub const CARRY_EACH_PART: i64 = 40;
/// See [`CARRY_EACH_PART`].
pub const CARRY_ALL_PART: i64 = 8;

/// A text's tokens by the offline estimate the room rule uses (three bytes a token), so every
/// process and reopen carries alike.
fn offline_tokens(text: &str) -> i64 {
    i64::try_from(text.len().div_ceil(3)).unwrap_or(i64::MAX)
}

impl std::fmt::Debug for ContextLedger {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ContextLedger")
            .field("session_id", &self.session_id)
            .field("state", &self.state)
            .finish()
    }
}

/// The saved records a request reads.
pub type HistoryRecords<'a> = &'a dyn Fn() -> Vec<Json>;

fn ledger_tag_error(error: sylvia_base::CodedError) -> DomainError {
    DomainError::Diagnosed { error_type: "LedgerTagError", message: error.message, diagnostics: Vec::new() }
}

fn content_of(message: &JsonMap) -> String {
    message.get("content").map_or_else(String::new, python_text)
}

fn is_stable(message: &Tagged) -> bool {
    message.message.get("role").and_then(Json::as_str) == Some("system")
        && is_true(message.tag_of(STABLE_KEY))
}

fn entry_text<'a>(entry: &'a JsonMap, key: &str) -> Option<&'a str> {
    entry.get(key).and_then(Json::as_str)
}

/// A message's `tool_calls`, compared by what they ask for rather than how it is written.
fn calls_of(calls: Option<&Json>) -> Vec<(Option<&str>, Option<&str>, Option<Json>)> {
    let Some(Json::Array(calls)) = calls else { return Vec::new() };
    let one = |call: &'_ Json| {
        let arguments = call["function"]["arguments"].as_str();
        arguments.map(|text| serde_json::from_str(text).unwrap_or_else(|_| text.into()))
    };
    calls.iter().map(|call| (call["id"].as_str(), call["function"]["name"].as_str(), one(call))).collect()
}

/// Whether the journal holds one of this request's tool exchanges twice: the same calls under a key
/// of the conversation, and under a key that isn't one of the conversation's and follows another
/// message. A model that uses a call id again makes another call, or makes it again after the same
/// message; neither is a repeat.
fn repeats_an_exchange(entries: &[JsonMap], keys: &HashSet<&String>) -> bool {
    let follows = |key: &str| {
        let after = key.rsplit_once('@').map_or("", |(_, anchor)| anchor);
        after.split('#').next().unwrap_or_default().to_owned()
    };
    let (current, others): (Vec<_>, Vec<_>) = entries
        .iter()
        .filter_map(|entry| entry_text(entry, "k").map(|key| (key, entry_message(entry).get("tool_calls"))))
        .filter(|(key, _)| key.starts_with("calls:"))
        .partition(|(key, _)| keys.contains(&(*key).to_owned()));
    others.iter().any(|(key, calls)| {
        current
            .iter()
            .any(|(kept, asked)| follows(kept) != follows(key) && calls_of(*asked) == calls_of(*calls))
    })
}

fn entry_message(entry: &JsonMap) -> &JsonMap {
    entry.get("m").and_then(Json::as_object).expect("a journal entry's message")
}

impl ContextLedger {
    /// A ledger with no journal yet. `core_tools` defer the rest of `fixed_tools` by `deferral`
    /// (the provider's own when unset); `ids` draws each journal record's id.
    pub fn new(
        session_id: &str,
        context_owner: Option<JsonMap>,
        transport: Option<String>,
        fixed_tools: Option<Vec<JsonMap>>,
        core_tools: Option<BTreeSet<String>>,
        deferral: Option<Deferral>,
        ids: Ids,
    ) -> Self {
        let core_tools = core_tools.filter(|_| fixed_tools.is_some());
        let deferral = core_tools.as_ref().map(|_| deferral.unwrap_or(Deferral::Native));
        let declared_tools = match (&fixed_tools, &core_tools, deferral) {
            (None, _, _) => None,
            (Some(fixed), Some(core), Some(deferral)) => Some(deferred_definitions(fixed, core, deferral)),
            (Some(fixed), _, _) => Some(fixed.clone()),
        };
        let declared_names: HashSet<String> = declared_tools.iter().flatten().map(tool_name).collect();
        let mechanic_names = (deferral == Some(Deferral::Loader)).then(|| {
            let catalog: Vec<String> = fixed_tools
                .iter()
                .flatten()
                .map(tool_name)
                .filter(|name| !declared_names.contains(name))
                .collect();
            MechanicNames::new(catalog.iter().map(String::as_str), declared_names.iter().map(String::as_str))
        });
        Self {
            seal: host_seal(session_id),
            session_id: session_id.to_owned(),
            context_owner,
            transport,
            lifts_system: false,
            fixed_tools,
            core_tools,
            deferral,
            declared_tools,
            declared_names,
            mechanic_names,
            tool_list: None,
            state: None,
            prefix_sha256: None,
            pending_reset: None,
            pending_strip: None,
            window: None,
            ids,
        }
    }

    /// Loader: the definitions to carry into a new journal, newest read first, as `(name,
    /// definition)`. A mechanic counts when this session's saved journal shows it read, it is
    /// `offered` (name, short name, today's definition) and `unread` says the request lacks
    /// holds a read of it. Each takes the definition its read gave, or today's if the mechanic
    /// changed since; one over its part of the window stays listed, and carrying stops at the
    /// whole part.
    fn carried_reads(
        &self,
        records: &[Json],
        offered: &[(String, String, String)],
        unread: impl Fn(&str) -> DomainResult<bool>,
    ) -> DomainResult<Vec<(String, String)>> {
        let window =
            self.window.unwrap_or_else(|| crate::working_context::unknown_window(self.transport.as_deref()));
        let (each, all) = (window / CARRY_EACH_PART, window / CARRY_ALL_PART);
        let mut reads: Vec<(String, String)> = Vec::new();
        for record in records.iter().filter(|record| super::tools::saved(record, JOURNAL_KIND)) {
            let entries = record.get("entries").and_then(Json::as_array).into_iter().flatten();
            for entry in entries.filter(|entry| entry.get("c").and_then(Json::as_str) == Some("conversation"))
            {
                let Some(message) = entry.get("m") else { continue };
                let read = definition_in_result(message)
                    .map_err(|error| DomainError::uncaught("ValueError", error.message))?;
                if let Some(read) = read {
                    reads.retain(|(short, _)| *short != read.0);
                    reads.push(read);
                }
            }
        }
        let mut carried = Vec::new();
        let mut used = 0_i64;
        for (short, text) in reads.into_iter().rev() {
            let Some((name, _, current)) = offered.iter().find(|(_, offered, _)| *offered == short) else {
                continue;
            };
            if self.declared_names.contains(name) || !unread(name)? {
                continue;
            }
            let text = if text.starts_with(current.as_str()) { text } else { current.clone() };
            let cost = offline_tokens(&text);
            if cost > each {
                continue;
            }
            if used + cost > all {
                break;
            }
            used += cost;
            carried.push((name.clone(), text));
        }
        Ok(carried)
    }

    fn sent_so_far(&mut self, history_records: HistoryRecords<'_>) -> Vec<JsonMap> {
        if self.tool_list.is_none() {
            // Read once per ledger (an owner restart, a new owner or route starts a new one).
            let owner = self.context_owner.clone().map(Json::Object);
            self.tool_list = Some(super::tools::saved_tool_list(&history_records(), owner.as_ref()));
        }
        self.tool_list.clone().unwrap_or_default()
    }

    /// The tool list a request offering `offered` sends: the declared list, or every tool sent so
    /// far followed by any offered tool not yet sent.
    pub fn sent_tools(
        &mut self,
        offered: Option<&[JsonMap]>,
        history_records: HistoryRecords<'_>,
    ) -> Option<Vec<JsonMap>> {
        if let Some(declared) = &self.declared_tools {
            return Some(declared.clone());
        }
        let sent = self.sent_so_far(history_records);
        let merged = stable_list(&sent, offered).merged;
        if merged.is_empty() {
            offered.map(<[JsonMap]>::to_vec)
        } else {
            Some(merged)
        }
    }

    fn unread(&self, name: &str, entries: &[JsonMap]) -> DomainResult<bool> {
        let names = self.mechanic_names.as_ref().expect("a loader route's names");
        let short = names.short(name);
        for entry in entries {
            if entry_text(entry, "c") == Some(TOOL_CHANGE_CLASS) {
                let defined = match entry.get("f") {
                    Some(Json::Array(items)) => items.clone(),
                    _ => Vec::new(),
                };
                if defined.iter().any(|item| item.as_str() == Some(name)) {
                    return Ok(false);
                }
            }
            if entry_text(entry, "c") == Some("conversation") {
                let given = defined_in_result(entry_message(entry))
                    .map_err(|error| DomainError::uncaught("ValueError", error.message))?;
                if given.as_deref() == Some(short.as_str()) {
                    return Ok(false);
                }
            }
        }
        Ok(true)
    }

    /// Loader: whether mechanic `name` is listed without arguments and not yet read.
    pub fn needs_definition(&self, name: &str) -> DomainResult<bool> {
        match (&self.mechanic_names, &self.state) {
            (Some(_), Some(state)) if !self.declared_names.contains(name) => {
                self.unread(name, &state.entries)
            }
            _ => Ok(false),
        }
    }

    /// Loader: mechanic `name`'s state-independent definition (as offered when outside the
    /// catalog).
    pub fn mechanic_tool(&self, name: &str, offered: Option<&[JsonMap]>) -> JsonMap {
        self.fixed_tools
            .iter()
            .flatten()
            .find(|tool| tool_name(tool) == name)
            .or_else(|| offered.unwrap_or_default().iter().find(|tool| tool_name(tool) == name))
            .cloned()
            .unwrap_or_else(|| object(vec![("name", json!(name))]))
    }

    /// The service rejected a replayed thinking block.
    pub fn request_thinking_strip(&mut self) {
        if let Some(state) = &self.state {
            self.pending_strip = Some(state.epoch.clone());
        }
    }

    /// Restarts the journal from canonical history on the next request of this epoch.
    pub fn request_rebase(&mut self) {
        if let Some(state) = self.state.as_ref().filter(|state| !state.entries.is_empty()) {
            self.pending_reset = Some(("journal_rebased".into(), state.epoch.clone()));
        }
    }

    /// The context epoch, covering every declared reset (context owner, transport and the active
    /// working-context checkpoint).
    pub fn epoch_for(&self, request_context_id: &str, canonical: &[Tagged]) -> String {
        let note = canonical
            .iter()
            .find(|message| {
                is_host_record(message) && content_of(&message.message).starts_with(&format!("{NOTE_LABEL} "))
            })
            .map(|message| content_of(&message.message));
        let identity = object(vec![
            ("owner", self.context_owner.clone().map_or(Json::Null, Json::Object)),
            ("context", json!(request_context_id)),
            ("transport", self.transport.clone().map_or(Json::Null, Json::String)),
            ("checkpoint", note.map_or(Json::Null, |note| json!(sha(&note)))),
        ]);
        sha(&canonical_json(&Json::Object(identity)))[..24].to_owned()
    }

    /// A host record, system-role where that keeps the prefix, else a sealed user record.
    fn host_message(&self, message: &JsonMap, content: &str) -> JsonMap {
        let system_role = message.get("role").and_then(Json::as_str) == Some("system")
            && !is_data_record(message)
            && !self.transport.as_deref().is_some_and(|transport| LIFTING_TRANSPORTS.contains(&transport))
            && !self.lifts_system
            && self.deferral != Some(Deferral::Loader);
        if system_role {
            object(vec![("role", json!("system")), ("content", json!(content))])
        } else {
            object(vec![
                ("role", json!("user")),
                ("content", json!(format!("{}{content}", seal_prefix(&self.seal)))),
            ])
        }
    }

    /// The next request, without changing the ledger's journal (only its cached tool list, read
    /// once).
    pub fn plan(
        &mut self,
        canonical: &[Tagged],
        request_context_id: &str,
        history_records: HistoryRecords<'_>,
        tools: Option<&[JsonMap]>,
        check_saved_tip: bool,
        thinking_enforced: bool,
    ) -> DomainResult<WireFrame> {
        self.plan_with(
            canonical,
            request_context_id,
            history_records,
            tools,
            check_saved_tip,
            thinking_enforced,
            false,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "takes each input separately and runs one long sequence; not yet split"
    )]
    fn plan_with(
        &mut self,
        canonical: &[Tagged],
        request_context_id: &str,
        history_records: HistoryRecords<'_>,
        tools: Option<&[JsonMap]>,
        check_saved_tip: bool,
        thinking_enforced: bool,
        native_reset: bool,
    ) -> DomainResult<WireFrame> {
        let epoch = self.epoch_for(request_context_id, canonical);
        let owner_json = self.context_owner.clone().map(Json::Object);
        let mut reset: Option<String> = None;
        let mut current = self.state.clone().filter(|state| state.epoch == epoch);
        let mut reloaded: Option<JournalState> = None;
        if let (Some(held), true) = (&current, check_saved_tip) {
            // Another adapter for this session may have journaled since: continue in memory
            // only while the newest saved record is on this chain.
            let records = history_records();
            if let Some(tip) = saved_tip(&records, &epoch)? {
                let on_chain = tip.generation == held.generation
                    && usize::try_from(tip.count)
                        .ok()
                        .and_then(|count| held.heads.get(&count))
                        .map(String::as_str)
                        == Some(tip.head.as_str());
                if !on_chain {
                    current = None;
                    let (state, why) = load_journal(&records, &epoch, owner_json.as_ref(), &self.seal)?;
                    reloaded = Some(state);
                    reset = why.map(str::to_owned);
                }
            }
        }
        let mut state = if let Some(held) = current {
            held
        } else if let Some(state) = reloaded {
            state
        } else {
            let (state, why) = load_journal(&history_records(), &epoch, owner_json.as_ref(), &self.seal)?;
            reset = why.map(str::to_owned);
            if self.state.is_some() && reset.is_none() {
                reset = Some("epoch_changed".into());
            } else if reset.is_none() && state.entries.is_empty() {
                // No saved journal for this epoch: a full send, recorded, never an error.
                reset = Some("journal_started".into());
            }
            state
        };
        check_fixed_blocks_tagged(canonical).map_err(ledger_tag_error)?;
        let mut stable: Vec<JsonMap> = canonical
            .iter()
            .filter(|message| is_stable(message))
            .map(|message| message.message.clone())
            .collect();
        // The ledger contract follows the leading fixed blocks and precedes the Ruleset guide
        // and response format.
        let lead = canonical.iter().take_while(|message| is_stable(message)).count();
        let contract =
            object(vec![("role", json!("system")), ("content", json!(ledger_contract(&self.seal)))]);
        if !stable
            .iter()
            .any(|message| message.get("content").is_some_and(|content| content == &contract["content"]))
        {
            stable.insert(lead, contract);
        }
        let rest: Vec<&Tagged> = canonical
            .iter()
            .filter(|message| !is_stable(message))
            .filter(|message| {
                !(message.message.get("role").and_then(Json::as_str) == Some("system")
                    && DROPPED_CONTROL_PREFIXES
                        .iter()
                        .any(|prefix| content_of(&message.message).starts_with(prefix)))
            })
            .collect();
        let conversation: Vec<Tagged> =
            rest.iter().filter(|message| !is_host_record(message)).map(|m| (*m).clone()).collect();
        let hosts: Vec<&Tagged> = rest.iter().filter(|message| is_host_record(message)).copied().collect();
        let keys = conversation_keys(&conversation);
        let key_set: HashSet<&String> = keys.iter().collect();
        let mut journaled: Vec<Json> = state
            .entries
            .iter()
            .filter(|entry| entry_text(entry, "c") == Some("conversation"))
            .map(|entry| entry.get("k").cloned().unwrap_or(Json::Null))
            .collect();
        let missing = journaled.iter().any(|key| {
            key.as_str().is_some_and(|key| {
                IDENTITY_PREFIXES.iter().any(|prefix| key.starts_with(prefix))
                    && !key_set.contains(&key.to_owned())
            })
        });
        if missing {
            state = JournalState::fresh(&epoch, Json::from(journal_int(&state.generation)? + 1));
            journaled.clear();
            reset = Some("identity_missing".into());
        }
        if repeats_an_exchange(&state.entries, &key_set) {
            // A journal saved when a response's calls were journaled again after it ended.
            state = JournalState::fresh(&epoch, Json::from(journal_int(&state.generation)? + 1));
            journaled.clear();
            reset = Some("exchange_repeated".into());
            sylvia_provider::log::warning_code(sylvia_provider::log::HISTORY_REPAIRED);
        }
        if native_reset {
            // Claude Code's own context records for an earlier request are unknown.
            state = JournalState::fresh(&epoch, Json::from(journal_int(&state.generation)? + 1));
            journaled.clear();
            reset = Some("native_records_unknown".into());
        } else if let Some((reason, _)) =
            self.pending_reset.as_ref().filter(|(_, pending)| *pending == epoch && !state.entries.is_empty())
        {
            let reason = reason.clone();
            state = JournalState::fresh(&epoch, Json::from(journal_int(&state.generation)? + 1));
            journaled.clear();
            reset = Some(reason);
        }
        let base_count = state.entries.len();
        let fresh_layout = base_count == 0;
        let mut appended: Vec<JsonMap> = Vec::new();
        let journaled_hosts: Vec<Json> = state
            .entries
            .iter()
            .filter(|entry| entry_text(entry, "c") != Some("conversation"))
            .map(|entry| entry.get("h").cloned().unwrap_or(Json::Null))
            .collect();
        let mut present: BTreeSet<(String, String)> = BTreeSet::new();

        // What is sent is every tool sent so far; `tools` stays what can be called. The
        // fingerprints below describe what is sent.
        let offered_tools: Option<Vec<JsonMap>> = tools.map(<[JsonMap]>::to_vec);
        let sent = self.sent_so_far(history_records);
        let MergedTools { merged, added: tools_added, replaced: tools_replaced } = match &self.declared_tools
        {
            Some(declared) => merged_tool_list(&sent, Some(declared)),
            None => stable_list(&sent, offered_tools.as_deref()),
        };
        let tool_list = self.declared_tools.clone().unwrap_or(merged);
        let sent_tools = if tool_list.is_empty() { offered_tools.clone() } else { Some(tool_list.clone()) };
        let state_messages: Vec<&Tagged> = hosts
            .iter()
            .filter(|message| content_of(&message.message).starts_with(&format!("{STATE_LABEL} ")))
            .copied()
            .collect();
        // What this request's campaign state carries, so journaled host records can leave out
        // copies of it.
        let parsed_state =
            state_messages.last().and_then(|message| parse_state(&content_of(&message.message)));
        let (entities, namespaces) = request_values(parsed_state.as_ref())?;
        let mut other_hosts: Vec<&Tagged> = hosts
            .iter()
            .filter(|message| {
                !state_messages.iter().any(|state| {
                    same_value(&Json::Object(state.message.clone()), &Json::Object(message.message.clone()))
                })
            })
            .copied()
            .collect();

        let mut planner = Planner {
            ledger: self,
            state: &state,
            appended: &mut appended,
            present: &mut present,
            journaled_hosts: &journaled_hosts,
            entities: &entities,
            namespaces: &namespaces,
        };
        if fresh_layout {
            let head_labels = [PREPARATION_LABEL, NOTE_LABEL];
            for message in &other_hosts {
                if head_labels.contains(&label(&content_of(&message.message)).as_str()) {
                    planner.add_host(message)?;
                }
            }
            other_hosts
                .retain(|message| !head_labels.contains(&label(&content_of(&message.message)).as_str()));
        }
        for (message, key) in conversation.iter().zip(&keys) {
            let key_json = Json::String(key.clone());
            if journaled.iter().any(|seen| seen == &key_json) {
                continue;
            }
            journaled.push(key_json.clone());
            let mut wire = wire_message(message);
            if super::sends_once()
                && !planner.entities.is_empty()
                && wire.get("role").and_then(Json::as_str) == Some("tool")
            {
                // A mechanic result's copies of creatures this request's campaign state holds
                // exactly as they are.
                let content = wire.get("content").and_then(Json::as_str);
                if let Some(slimmed) =
                    content.and_then(|content| slim_result_content(content, planner.entities))
                {
                    wire.insert("content".into(), Json::String(slimmed));
                }
            }
            if let Some(names) = &planner.ledger.mechanic_names {
                // Loader: a mechanic call goes to the model as the call_mechanic call it made.
                wire = project_conversation(&wire, &planner.ledger.declared_names, names)
                    .map_err(|error| DomainError::uncaught("ValueError", error.message))?;
            }
            planner.appended.push(object(vec![
                ("m", Json::Object(wire)),
                ("c", json!("conversation")),
                ("k", key_json),
            ]));
        }
        for message in &other_hosts {
            planner.add_host(message)?;
        }
        // A latest-wins record that left canonical assembly: say once that none is selected.
        let current_labels: BTreeSet<&String> = planner.present.iter().map(|(label, _)| label).collect();
        for withdrawn_label in WITHDRAWN_LABELS {
            let content = withdrawn(withdrawn_label);
            let was_present = state.present.iter().any(|(seen, _)| seen == withdrawn_label);
            let last_hash = planner.last_of_label(withdrawn_label).and_then(|entry| entry.get("h").cloned());
            if was_present
                && !current_labels.contains(&withdrawn_label.to_owned())
                && last_hash.as_ref().and_then(Json::as_str) != Some(sha(&content).as_str())
            {
                let message = planner.ledger.host_message(&object(vec![("role", json!("system"))]), &content);
                planner.appended.push(object(vec![
                    ("m", Json::Object(message)),
                    ("c", json!("latest")),
                    ("l", json!(withdrawn_label)),
                    ("h", json!(sha(&content))),
                ]));
            }
        }
        // Deferred list: a tool the turn loop offers for the first time is surfaced once.
        let mut surfaced: Vec<JsonMap> = Vec::new();
        let mut additions: Vec<JsonMap> = Vec::new();
        let mut visible: Vec<JsonMap> = tool_list.clone();
        let deferral = planner.ledger.deferral;
        let deferring = matches!(deferral, Some(Deferral::Native | Deferral::Loader));
        if let (true, false) = (deferring, tool_list.is_empty()) {
            let list = &tool_list;
            let mut shown: BTreeSet<String> = planner.ledger.core_tools.clone().unwrap_or_default();
            shown.extend(surfaced_names(&state.entries));
            let mut offered_sorted: Vec<JsonMap> = offered_tools.clone().unwrap_or_default();
            offered_sorted.sort_by_key(tool_name);
            for tool in offered_sorted {
                let name = tool_name(&tool);
                if !name.is_empty() && shown.insert(name) {
                    surfaced.push(tool);
                }
            }
            if deferral == Some(Deferral::Native) {
                additions = surfaced
                    .iter()
                    .map(|tool| {
                        addition_block(tool, planner.ledger.declared_names.contains(&tool_name(tool)))
                    })
                    .collect();
                let mut shown_list: Vec<JsonMap> =
                    list.iter().filter(|tool| shown.contains(&tool_name(tool))).cloned().collect();
                shown_list.extend(
                    offered_tools
                        .iter()
                        .flatten()
                        .filter(|tool| !planner.ledger.declared_names.contains(&tool_name(tool)))
                        .cloned(),
                );
                visible = shown_list;
            } else if let (false, Some(names)) = (surfaced.is_empty(), &planner.ledger.mechanic_names) {
                // Loader: each mechanic is defined once, compactly, from its catalog definition.
                let defined: Vec<JsonMap> = surfaced
                    .iter()
                    .map(|tool| {
                        planner
                            .ledger
                            .fixed_tools
                            .iter()
                            .flatten()
                            .rev()
                            .find(|full| tool_name(full) == tool_name(tool))
                            .cloned()
                            .unwrap_or_else(|| tool.clone())
                    })
                    .collect();
                // A new journal whose request lacks earlier reads (a compaction) carries the
                // newest of them back in full.
                let carried = if fresh_layout {
                    let mut entries = state.entries.clone();
                    entries.extend(planner.appended.iter().cloned());
                    let offered = defined
                        .iter()
                        .map(|tool| {
                            let short = names.short(&tool_name(tool));
                            let current = compact_definition(tool, Some(&short))?;
                            Ok((tool_name(tool), short, current))
                        })
                        .collect::<DomainResult<Vec<_>>>()?;
                    let unread = |name: &str| planner.ledger.unread(name, &entries);
                    planner.ledger.carried_reads(&history_records(), &offered, unread)?
                } else {
                    Vec::new()
                };
                let (content, in_full) = loader_definitions_record(&defined, names, &carried)?;
                let message = planner.ledger.host_message(&object(vec![("role", json!("user"))]), &content);
                planner.appended.push(object(vec![
                    ("m", Json::Object(message)),
                    ("c", json!(TOOL_CHANGE_CLASS)),
                    ("l", json!(DEFINITIONS_LABEL)),
                    ("h", json!(sha(&content))),
                    ("n", json!(surfaced.iter().map(tool_name).collect::<Vec<_>>())),
                    ("f", json!(in_full)),
                ]));
            }
        }
        let visible_nonempty = !visible.is_empty();
        // The names sent and offered, for the callable-tools record's view.
        let sent_names: Vec<String> = visible.iter().map(tool_name).collect();
        let offered_names: Option<Vec<String>> =
            offered_tools.as_ref().map(|tools| tools.iter().map(tool_name).collect());
        if let (Some(names), true) = (planner.ledger.mechanic_names.clone(), visible_nonempty) {
            // Loader: what the engine accepts now, and the current argument choices, each in
            // its own latest-wins record appended only when it changed.
            let mut entries: Vec<JsonMap> = state.entries.clone();
            entries.extend(planner.appended.iter().cloned());
            let mut reading = false;
            for tool in offered_tools.iter().flatten() {
                let name = tool_name(tool);
                if !planner.ledger.declared_names.contains(&name) && planner.ledger.unread(&name, &entries)? {
                    reading = true;
                    break;
                }
            }
            let content = loader_callable_record(&visible, offered_tools.as_deref(), &names, reading);
            let (listed, callable) =
                loader_callable_names(&sent_names, offered_names.as_deref(), &names, reading);
            planner.push_callable("user", &content, CallableView::new(&listed, &callable, None, false));
            let fixed = planner.ledger.fixed_tools.clone().unwrap_or_default();
            let content = loader_choices_record(&fixed, offered_tools.as_deref(), &names)?;
            let previous = planner.last_hash(CHOICES_LABEL);
            let had_previous = planner.last_of_label(CHOICES_LABEL).is_some();
            if previous.as_deref() != Some(sha(&content).as_str())
                && (had_previous || !content.ends_with(":\n{}"))
            {
                let message = planner.ledger.host_message(&object(vec![("role", json!("user"))]), &content);
                planner.push_latest(message, CHOICES_LABEL, &content);
            }
        } else if visible_nonempty {
            // Tell the model which listed tools can be called now, only when that changed.
            let mut content = callable_record(&visible, offered_tools.as_deref());
            let mut choices = None;
            if let Some(fixed) = &planner.ledger.fixed_tools {
                let fixed: Vec<Json> = fixed.iter().cloned().map(Json::Object).collect();
                let offered: Option<Vec<Json>> =
                    offered_tools.as_ref().map(|tools| tools.iter().cloned().map(Json::Object).collect());
                content.push_str(&argument_choices_record(&fixed, offered.as_deref())?);
                choices = Some(argument_choices(&fixed, offered.as_deref())?);
            }
            let role = if planner.ledger.fixed_tools.is_some() { "user" } else { "system" };
            let (listed, callable) = callable_names(&sent_names, offered_names.as_deref());
            let only = names_only_the_callable(&listed, &callable);
            planner.push_callable(role, &content, CallableView::new(&listed, &callable, choices, only));
        }
        if let Some(message) = state_messages.last() {
            let active = message.tag_of(ACTIVE_RECORDS_KEY).and_then(Json::as_object).cloned();
            // Inside one GM response (the newest conversational entry is not the player's) the
            // state goes as updates only; whether to send it whole again is decided at the next
            // player message, a new epoch or compaction.
            let newest_turn = appended
                .iter()
                .rev()
                .chain(state.entries.iter().rev())
                .find(|entry| entry_text(entry, "c") == Some("conversation"))
                .map(|entry| entry_message(entry).get("role").and_then(Json::as_str) == Some("user"));
            let keyframe_allowed = !super::sends_once() || newest_turn.unwrap_or(true);
            self.append_state(
                &mut state,
                &mut appended,
                &content_of(&message.message),
                active.as_ref(),
                keyframe_allowed,
            )?;
        }
        // Never end a Messages request on an assistant turn, and give claude_code a user turn
        // after a tool result: a sealed continue record closes the tail.
        let last_role = appended
            .last()
            .or_else(|| state.entries.last())
            .map(|entry| entry_message(entry).get("role").and_then(Json::as_str).map(str::to_owned));
        let has_tail = !appended.is_empty() || !state.entries.is_empty();
        let last_role = last_role.flatten();
        let transport = self.transport.as_deref();
        if (transport == Some("claude_code") && has_tail && last_role.as_deref() != Some("user"))
            || (transport == Some("anthropic_messages") && last_role.as_deref() == Some("assistant"))
        {
            appended.push(object(vec![
                (
                    "m",
                    json!({"role": "user", "content": format!("{}{CONTINUE_RECORD_TEXT}", seal_prefix(&self.seal))}),
                ),
                ("c", json!("event")),
                ("l", json!(CONTINUE_LABEL)),
                ("h", json!(sha(CONTINUE_RECORD_TEXT))),
            ]));
        }
        if !additions.is_empty() {
            // Last, after a user message: a Claude system message that carries a tool change.
            let blocks = Json::Array(additions.into_iter().map(Json::Object).collect());
            appended.push(object(vec![
                ("m", json!({"role": "system", "content": blocks.clone()})),
                ("c", json!(TOOL_CHANGE_CLASS)),
                ("l", json!(TOOL_CHANGE_LABEL)),
                ("h", json!(sha(&canonical_json(&blocks)))),
                ("n", json!(surfaced.iter().map(tool_name).collect::<Vec<_>>())),
            ]));
        }
        if transport == Some("claude_code")
            && !native_reset
            && native_gap(&state, base_count + appended.len())
        {
            // Claude Code's own context records for an earlier request are lost: start a new
            // generation offering this request's tools, as any other reset does.
            return self.plan_with(
                canonical,
                request_context_id,
                history_records,
                tools,
                check_saved_tip,
                thinking_enforced,
                true,
            );
        }
        let prefix = prefix_fingerprint(&stable);
        let previous_head = state.head.clone();
        let appended_json: Vec<Json> = appended.iter().cloned().map(Json::Object).collect();
        state.entries.extend(appended.iter().cloned());
        state.head = chain(&previous_head, &appended_json);
        state.heads.insert(state.entries.len(), state.head.clone());
        state.present = present;
        let sent = sent_tools.as_deref();
        let toolset = toolset_fingerprint(sent);
        let toolset_before = state.last_toolset.clone();
        let floor_before = state.thinking_floor;
        let mut thinking_strip: Option<&str> = None;
        // Claude binds each thinking block to the system prompt, the tool set and every earlier
        // message. Claude Code replays it too when its route enforces the floor.
        let floors = transport == Some("anthropic_messages")
            || (transport == Some("claude_code") && thinking_enforced);
        if floors {
            let journal_length = state.entries.len() as i64;
            if self.pending_strip.as_deref() == Some(epoch.as_str()) {
                state.thinking_floor = journal_length;
                thinking_strip = Some("thinking_rejected");
            } else if thinking_enforced && base_count == 0 && !state.entries.is_empty() {
                state.thinking_floor = journal_length;
                thinking_strip = Some("new_generation");
            } else if let (true, Some(last_prefix)) = (thinking_enforced, state.last_prefix.clone()) {
                let prefix_changed = last_prefix != json!(prefix);
                let toolset_changed =
                    !state.last_toolset.as_ref().is_some_and(|last| last == &json!(toolset));
                if prefix_changed || toolset_changed {
                    state.thinking_floor = journal_length;
                    thinking_strip = Some(if prefix_changed { "prefix_changed" } else { "tools_changed" });
                }
            }
            state.last_prefix = Some(json!(prefix));
            state.last_toolset = Some(json!(toolset));
        }
        if transport == Some("claude_code") && state.thinking_floor != floor_before {
            // Claude Code: a floor below which no exchange holds saved native content strips
            // nothing, so it stays where it was (a journal's first request, for one).
            let from = usize::try_from(floor_before).unwrap_or(0);
            let to = usize::try_from(state.thinking_floor).unwrap_or(0).min(state.entries.len());
            let holds = state.entries.get(from..to).into_iter().flatten().any(|entry| {
                entry.get("m").and_then(Json::as_object).is_some_and(|m| m.contains_key("_native_reference"))
            });
            if !holds {
                state.thinking_floor = floor_before;
                thinking_strip = None;
            }
        }
        let floor_moved = state.thinking_floor != floor_before;
        // A changed tool set is saved even when nothing is appended.
        let toolset_changed =
            floors && toolset_before.as_ref().is_some_and(|before| before != &json!(toolset));
        let prefix_changed = self.prefix_sha256.as_ref().is_some_and(|known| *known != prefix);
        let record = (!appended.is_empty()
            || reset.is_some()
            || floor_moved
            || toolset_changed
            || !tools_added.is_empty()
            || !tools_replaced.is_empty())
        .then(|| {
            let mut record = object(vec![
                ("kind", json!(JOURNAL_KIND)),
                ("version", json!(JOURNAL_VERSION)),
                ("journal_record_id", json!((self.ids)())),
            ]);
            if let Some(owner) = &self.context_owner {
                record.insert("context_owner".into(), Json::Object(owner.clone()));
            }
            for (key, value) in [
                ("epoch", json!(epoch)),
                ("generation", state.generation.clone()),
                ("base_count", json!(base_count)),
                ("previous_head", json!(previous_head)),
                ("head", json!(state.head)),
                ("entries", Json::Array(appended_json.clone())),
                ("prefix_sha256", json!(prefix)),
                ("tools_sha256", json!(tools_fingerprint(sent))),
                ("tool_count", json!(sent.map_or(0, <[JsonMap]>::len))),
                ("keyframe_bytes", json!(state.keyframe_bytes)),
                ("update_bytes", json!(state.update_bytes)),
                ("reset", reset.clone().map_or(Json::Null, Json::String)),
                ("prefix_changed", json!(prefix_changed)),
                ("toolset_sha256", json!(toolset)),
                ("thinking_floor", json!(state.thinking_floor)),
            ] {
                record.insert(key.into(), value);
            }
            if floor_moved {
                record.insert("thinking_strip".into(), thinking_strip.map_or(Json::Null, Json::from));
            }
            if !tools_added.is_empty() {
                record.insert("tools_added".into(), json!(tools_added));
            }
            if !tools_replaced.is_empty() {
                record.insert("tools_replaced".into(), json!(tools_replaced));
            }
            record
        });
        let mut wire: Vec<JsonMap> = stable
            .iter()
            .map(|message| {
                message
                    .iter()
                    .filter(|(key, _)| {
                        !MARKER_KEYS.contains(&key.as_str())
                            && !["_application_data", "_fresh_application_data"].contains(&key.as_str())
                    })
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .collect();
        wire.extend(state.entries.iter().map(|entry| entry_message(entry).clone()));
        Ok(WireFrame { wire, state, record, prefix_sha256: prefix, tool_list })
    }

    /// The campaign state as a keyframe, or as an update while updates stay smaller than the
    /// keyframe. Without `keyframe_allowed` (inside one GM response) an update is sent even past
    /// that size; the next request that allows one sends the keyframe.
    fn append_state(
        &self,
        state: &mut JournalState,
        appended: &mut Vec<JsonMap>,
        content: &str,
        active: Option<&JsonMap>,
        keyframe_allowed: bool,
    ) -> DomainResult<()> {
        let canonical = parse_state(content);
        let size = content.len() as i64;
        let keyframe = |state: &mut JournalState, appended: &mut Vec<JsonMap>| {
            appended.push(object(vec![
                ("m", json!({"role": "user", "content": format!("{}{content}", seal_prefix(&self.seal))})),
                ("c", json!("state")),
                ("l", json!(STATE_LABEL)),
                ("h", json!(sha(content))),
            ]));
            state.view = canonical.clone();
            state.keyframe_bytes = size;
            state.update_bytes = 0;
        };
        let Some(parsed) = canonical.clone() else {
            // Unparseable state cannot be diffed; send it whole whenever it changes.
            let previous = appended
                .iter()
                .rev()
                .chain(state.entries.iter().rev())
                .find(|entry| entry_text(entry, "l") == Some(STATE_LABEL))
                .and_then(|entry| entry.get("h").cloned());
            if previous.as_ref().and_then(Json::as_str) != Some(sha(content).as_str()) {
                keyframe(state, appended);
            }
            return Ok(());
        };
        let Some(view) = state.view.clone() else {
            keyframe(state, appended);
            return Ok(());
        };
        let Some(update) = state_update(&view, &parsed, active) else {
            return Ok(());
        };
        let update_content = update_record_content(&update);
        let update_size = update_content.len() as i64;
        if state.update_bytes + update_size > state.keyframe_bytes && keyframe_allowed {
            keyframe(state, appended);
            return Ok(());
        }
        appended.push(object(vec![
            ("m", json!({"role": "user", "content": format!("{}{update_content}", seal_prefix(&self.seal))})),
            ("c", json!("state")),
            ("l", json!(UPDATE_LABEL)),
            ("h", json!(sha(&update_content))),
        ]));
        state.view = Some(apply_state_update(&view, &update)?);
        state.update_bytes += update_size;
        Ok(())
    }

    /// Adopts a planned frame after its journal record was acknowledged.
    pub fn commit(&mut self, frame: &WireFrame) {
        self.state = Some(frame.state.clone());
        self.prefix_sha256 = Some(frame.prefix_sha256.clone());
        self.tool_list = Some(frame.tool_list.clone());
        // A requested reset applies once: to this frame, or never once the epoch moved on.
        self.pending_reset = None;
        self.pending_strip = None;
    }
}

/// The stable list, every definition's keys sorted at every level (the form a restart rebuilds
/// from saved records).
fn stable_list(sent: &[JsonMap], offered: Option<&[JsonMap]>) -> MergedTools {
    let sent: Vec<JsonMap> = sent.iter().map(canonical_tool).collect();
    let offered: Vec<JsonMap> = offered.unwrap_or_default().iter().map(canonical_tool).collect();
    merged_tool_list(&sent, Some(&offered))
}

/// The host-record half of a plan: what is journaled and what this request appends.
struct Planner<'p> {
    ledger: &'p ContextLedger,
    state: &'p JournalState,
    appended: &'p mut Vec<JsonMap>,
    present: &'p mut BTreeSet<(String, String)>,
    journaled_hosts: &'p [Json],
    entities: &'p JsonMap,
    namespaces: &'p JsonMap,
}

impl Planner<'_> {
    /// This request's appended entries, then the journal's, newest first.
    fn newest_first(&self) -> impl Iterator<Item = &JsonMap> {
        self.appended.iter().rev().chain(self.state.entries.iter().rev())
    }

    fn last_of_label(&self, wanted: &str) -> Option<&JsonMap> {
        self.newest_first().find(|entry| entry_text(entry, "l") == Some(wanted))
    }

    fn last_hash(&self, wanted: &str) -> Option<String> {
        self.last_of_label(wanted).and_then(|entry| entry.get("h")).and_then(Json::as_str).map(str::to_owned)
    }

    fn push_latest(&mut self, message: JsonMap, record_label: &str, content: &str) {
        self.appended.push(object(vec![
            ("m", Json::Object(message)),
            ("c", json!("latest")),
            ("l", json!(record_label)),
            ("h", json!(sha(content))),
        ]));
    }

    /// The callable-tools record, appended only when what it says changed. After the first full
    /// record of this journal generation it is sent as a change to the previous record (what became
    /// callable or stopped being callable, and changed argument choices), unless the full record
    /// is not longer than the change. Every entry keeps the full record's hash, so "unchanged" is
    /// judged as before, and the view the next change is measured against. A new epoch or
    /// generation (compaction, a rebase, a lost native context) starts with no entries, and a
    /// journal saved before this has no view: both send the full record.
    fn push_callable(&mut self, role: &str, full: &str, mut view: CallableView) {
        if self.last_hash(CALLABLE_LABEL).as_deref() == Some(sha(full).as_str()) {
            return;
        }
        let sends_once = super::sends_once();
        let base = CallableView::of_entry(
            self.newest_first()
                .find(|entry| entry_text(entry, "l") == Some(CALLABLE_LABEL))
                .and_then(|entry| entry.get("v")),
        )
        .filter(|_| sends_once);
        let change = callable_change_record(base.as_ref(), &view, full);
        if let (true, Some(base)) = (change.is_some(), &base) {
            // A change keeps the form of the full record it builds on: whether a longer list
            // still reads the same is that record's question.
            view.only = base.only;
        }
        let sent = change.as_deref().unwrap_or(full);
        let message = self.ledger.host_message(&object(vec![("role", json!(role))]), sent);
        self.push_latest(message, CALLABLE_LABEL, full);
        if let (true, Some(entry)) = (sends_once, self.appended.last_mut()) {
            entry.insert("v".into(), view.to_json());
            entry.insert("d".into(), json!(change.is_some()));
        }
    }

    /// The host records since the last conversational entry.
    fn trailing_hosts(&self) -> Vec<&JsonMap> {
        self.newest_first().take_while(|entry| entry_text(entry, "c") != Some("conversation")).collect()
    }

    /// The journaled messages back to the last player turn.
    fn messages_since_last_player(&self) -> Vec<JsonMap> {
        let mut recent = Vec::new();
        for entry in self.newest_first() {
            let message = entry_message(entry);
            recent.push(message.clone());
            if entry_text(entry, "c") == Some("conversation")
                && message.get("role").and_then(Json::as_str) == Some("user")
            {
                break;
            }
        }
        recent.reverse();
        recent
    }

    /// A host record appended by its class (latest-wins only when changed, an event unless an
    /// identical one is still in the journal's tail).
    fn add_host(&mut self, message: &Tagged) -> DomainResult<()> {
        let content = content_of(&message.message);
        let record_label = label(&content);
        let digest = sha(&content);
        self.present.insert((record_label.clone(), digest.clone()));
        let mut wire_content = content.clone();
        if record_label == NARRATION_FACTS_LABEL {
            // The turn's facts list grows each round: journal only the added facts when it
            // extends what the model was given since the last player message.
            let parsed = split_narration_facts(&content)?;
            let given = narration_facts_given(&self.messages_since_last_player(), &self.ledger.seal)?;
            if let Some(record) = parsed.filter(|record| !record.added) {
                let prefix_len = given.len().min(record.facts.len());
                let extends = !given.is_empty()
                    && same_value(
                        &Json::Array(comparable_facts(&record.facts[..prefix_len])),
                        &Json::Array(comparable_facts(&given)),
                    );
                if extends {
                    let added = slim_narration_facts(
                        &record.facts[given.len().min(record.facts.len())..],
                        self.entities,
                    );
                    wire_content = format!(
                        "{}{}{}",
                        facts_added_header(),
                        canonical_json(&Json::Array(added)),
                        record.rest
                    );
                } else if !self.entities.is_empty() {
                    let all = slim_narration_facts(&record.facts, self.entities);
                    wire_content =
                        format!("{}{}{}", facts_header(), canonical_json(&Json::Array(all)), record.rest);
                }
            }
        } else if record_label == DECISION_LABEL && super::sends_once() && !self.entities.is_empty() {
            // The actors' states this request's campaign state holds exactly as they are.
            if let Some(slimmed) = slim_decision_record(&content, self.entities) {
                wire_content = slimmed;
            }
        } else if record_label == TRANSITION_LABEL && !self.entities.is_empty() {
            if let Some((head, data)) = content.split_once('\n') {
                let payload = match json::loads(data) {
                    Ok(Json::Object(payload)) => Some(payload),
                    Ok(_) => None,
                    Err(error) if error.error_type == Some("JSONDecodeError") => None,
                    Err(error) => return Err(DomainError::uncaught("ValueError", error.message)),
                };
                if let Some(payload) = payload {
                    let mut slimmed = slim_transition_result(&payload, self.entities, self.namespaces);
                    // Two references to one entity carry its copy once (D52).
                    if super::sends_once() {
                        if let Some(context) =
                            slimmed.get_mut("result").and_then(|result| result.get_mut("context"))
                        {
                            slim_repeated_copies(context);
                        }
                    }
                    wire_content = format!("{head}\n{}", canonical_json(&Json::Object(slimmed)));
                }
            }
        }
        let class = if LATEST_WINS_LABELS.contains(&record_label.as_str()) {
            if self.last_hash(&record_label).as_deref() == Some(digest.as_str()) {
                return Ok(());
            }
            "latest"
        } else {
            let repeated = self.trailing_hosts().iter().any(|entry| {
                entry_text(entry, "l") == Some(record_label.as_str())
                    && entry_text(entry, "h") == Some(digest.as_str())
            });
            if repeated {
                return Ok(());
            }
            // A record that stayed in canonical assembly unchanged since it was journaled is
            // the same record, not a new event.
            let ends_with_assistant = self.newest_first().next().is_some_and(|entry| {
                entry_message(entry).get("role").and_then(Json::as_str) == Some("assistant")
            });
            let journaled = self.journaled_hosts.iter().any(|hash| hash.as_str() == Some(digest.as_str()));
            if self.state.present.contains(&(record_label.clone(), digest.clone()))
                && journaled
                && !ends_with_assistant
            {
                return Ok(());
            }
            "event"
        };
        let host = self.ledger.host_message(&message.message, &wire_content);
        self.appended.push(object(vec![
            ("m", Json::Object(host)),
            ("c", json!(class)),
            ("l", json!(record_label)),
            ("h", json!(digest)),
        ]));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::context_ledger::LEDGER_KEY;

    fn ledger(transport: &str) -> ContextLedger {
        ContextLedger::new(
            "session-1",
            None,
            Some(transport.to_owned()),
            None,
            None,
            None,
            Arc::new(String::new),
        )
    }

    fn role(message: &JsonMap) -> &str {
        message["role"].as_str().unwrap()
    }

    #[test]
    fn a_frames_prefix_is_the_wire_before_its_entries() {
        let message = |text: &str| object(vec![("role", json!("user")), ("content", json!(text))]);
        let mut state = JournalState::fresh("epoch-1", json!(1));
        state.entries = vec![message("a"), message("b")];
        let frame = WireFrame {
            wire: ["system", "host", "notes", "a", "b"].map(message).to_vec(),
            state,
            record: None,
            prefix_sha256: String::new(),
            tool_list: Vec::new(),
        };
        assert_eq!(frame.prefix_len(), 3);
    }

    /// A campaign's earlier replies, read back with other spacing than the ledger first sent them
    /// in: each request keeps every byte of the one before it, in the same session and in one
    /// reopened from its saved records, and no reply is sent a second time.
    #[test]
    fn a_reply_read_back_in_other_words_is_not_sent_again() {
        let said = |role: &str, text: &str, identity: String| {
            let message = object(vec![("role", json!(role)), ("content", json!(text))]);
            Tagged::with(message, LEDGER_KEY, json!(identity))
        };
        // Everything said before turn `turn`, each reply's two passages joined by `between`.
        let before = |turn: usize, between: &str| {
            let mut canonical = Vec::new();
            for earlier in 1..turn {
                canonical.push(said("user", &format!("I wait {earlier}."), format!("user:{earlier}")));
                let reply = format!("The wolf lunges {earlier}.{between}It misses {earlier}.");
                canonical.push(said("assistant", &reply, format!("narration:{earlier}")));
            }
            canonical.push(said("user", &format!("I wait {turn}."), format!("user:{turn}")));
            canonical
        };
        let bytes = |wire: &[JsonMap]| -> Vec<String> {
            wire.iter().map(|message| serde_json::to_string(message).unwrap()).collect()
        };
        let mut saved: Vec<Json> = Vec::new();
        let mut sent: Vec<Vec<String>> = Vec::new();
        let mut send = |ledger: &mut ContextLedger, turn: usize, between: &str| {
            let records = saved.clone();
            let history = || records.clone();
            let frame = ledger.plan(&before(turn, between), "context", &history, None, false, false).unwrap();
            ledger.commit(&frame);
            // As the store gives a record back: its canonical text, read again.
            let record = Json::Object(frame.record.clone().expect("each turn adds to the journal"));
            saved.push(serde_json::from_str(&canonical_json(&record)).unwrap());
            sent.push(bytes(&frame.wire));
        };
        let mut first = ledger("chat_completions");
        for turn in 1..=4 {
            send(&mut first, turn, "");
        }
        let mut reopened = ledger("chat_completions");
        send(&mut reopened, 5, "\n\n");
        send(&mut reopened, 6, "\n\n");
        for (turn, pair) in (2..).zip(sent.windows(2)) {
            let (earlier, later) = (&pair[0], &pair[1]);
            assert_eq!(later[..earlier.len()], earlier[..], "turn {turn} keeps what was sent");
        }
        let last = sent.last().unwrap();
        let times = |text: &str| last.iter().filter(|message| message.contains(text)).count();
        for turn in 1..=5 {
            assert_eq!(times(&format!("The wolf lunges {turn}.")), 1, "reply {turn} is sent once");
        }
        assert_eq!(times("The wolf lunges 3.It misses 3."), 1, "sent before: as it was sent");
        assert_eq!(times("The wolf lunges 5.\\n\\nIt misses 5."), 1, "first sent now: two passages");
    }

    #[test]
    fn a_local_server_gets_host_records_as_sealed_user_records() {
        let record =
            object(vec![("role", json!("system")), ("content", json!("SYLVIA_GM_TOOL_CORRECTION x"))]);
        let hosted = ledger("chat_completions");
        assert_eq!(role(&hosted.host_message(&record, "SYLVIA_GM_TOOL_CORRECTION x")), "system");
        let mut local = ledger("chat_completions");
        local.lifts_system = true;
        let message = local.host_message(&record, "SYLVIA_GM_TOOL_CORRECTION x");
        assert_eq!(role(&message), "user");
        assert_eq!(
            message["content"],
            json!(format!("{}SYLVIA_GM_TOOL_CORRECTION x", seal_prefix(&local.seal)))
        );
    }
}
