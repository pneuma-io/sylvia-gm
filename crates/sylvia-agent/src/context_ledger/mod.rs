//! Append-only GM request assembly: a frozen system prefix plus a wire journal.
//!
//! Canonical assembly (`ProviderSessionAdapter::messages`, the turn phases and recovery) decides
//! what the GM should know; the ledger reconciles that list against what the model has already
//! been sent in the current context epoch, so each provider request extends the previous one byte
//! for byte, which keeps the provider's prompt cache. The long model-read texts are data in
//! `ledger_texts.json`.

pub mod journal;
pub mod ledger;
pub mod state;
pub mod tools;
pub mod wire;

use serde_json::Value as Json;
use std::sync::OnceLock;
use sylvia_base::json;
use sylvia_base::{text, CodedError, CodedResult, JsonMap};
use sylvia_domain::json_read::is_true;
use sylvia_provider::config::env::Environment;
use sylvia_provider::model_facts::claude_model_facts;

use crate::tool_loader::CALLABLE_LABEL;

#[cfg(feature = "replay-041")]
static SHAPE_041: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Comparison tests only (`docs/rust-port/differences.md` D52): build 0.4.1's request shape,
/// which gave the GM each mechanic result with its `spatial_evidence`, the acting creature's
/// state twice in a decision request and the callable-tools record whole each time it changed,
/// and dropped the words a reply wrote beside mechanics calls from its copy (D53), so a replay of
/// 0.4.1's recordings still compares its requests byte for byte. Every test of a
/// binary that calls it gets that shape.
#[cfg(feature = "replay-041")]
pub fn use_041_request_shape() {
    SHAPE_041.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Whether Sylvia's copy of a reply keeps the words beside its mechanics calls (D53): always,
/// outside the comparison tests that ask for 0.4.1's shape.
pub(crate) fn keeps_words_beside_calls() -> bool {
    sends_once()
}

/// Whether a DM listing offers `narrate`, speech in a beat (D53): always, outside the
/// comparison tests that ask for 0.4.1's shape, whose listings had no such tool.
pub(crate) fn offers_narrate() -> bool {
    sends_once()
}

/// Whether the request sends each part once: always, outside the comparison tests that
/// ask for 0.4.1's shape.
pub(crate) fn sends_once() -> bool {
    #[cfg(feature = "replay-041")]
    {
        !SHAPE_041.load(std::sync::atomic::Ordering::Relaxed)
    }
    #[cfg(not(feature = "replay-041"))]
    {
        true
    }
}

pub use crate::provider_session::tagged::{
    Tagged, ACTIVE_RECORDS_KEY, HOST_RECORD_KEY, LEDGER_ENTRY_KEY, LEDGER_KEY, STABLE_KEY,
};
pub use sylvia_provider::context_mode::{
    gm_route, ANTHROPIC_API_ROUTE, CONTINUE_LABEL, CONTINUE_RECORD_TEXT, LEDGER_MODE,
};

/// The session evidence the journal is saved as.
pub const JOURNAL_KIND: &str = "gm_wire_journal";
pub const JOURNAL_VERSION: i64 = 1;
/// Claude Code's own context records, saved per request.
pub const NATIVE_KIND: &str = "gm_native_records";
const NATIVE_VERSION: i64 = 1;
const NATIVE_STATUSES: [&str; 2] = ["collected", "unknown"];
/// The canonical-message tags, which never reach a provider.
const MARKER_KEYS: [&str; 5] =
    [STABLE_KEY, LEDGER_KEY, HOST_RECORD_KEY, LEDGER_ENTRY_KEY, ACTIVE_RECORDS_KEY];

/// Labels of fixed instruction blocks; such a block is never an in-stream host record.
pub const FIXED_BLOCK_PREFIXES: [&str; 4] = [
    "SYLVIA_GM_CONTEXT_CONTRACT ",
    "SYLVIA_GM_CONTEXT_LEDGER_CONTRACT ",
    "SYLVIA_GM_RULESET_OPERATING_GUIDE ",
    "SYLVIA_GM_RESPONSE_FORMAT",
];

/// Private per-exchange provider fields, reattached from `_native_reference` and never persisted
/// in the journal.
const NATIVE_FIELDS: [&str; 5] =
    ["anthropic_content", "reasoning_content", "reasoning", "responses_output", "_context_owner"];
/// Transports that lift system messages out of conversation order into one top-level value, so
/// host records go to them as sealed user records.
const LIFTING_TRANSPORTS: [&str; 4] =
    ["anthropic_messages", "claude_code", "codex_app_server", "gemini_generate_content"];

const STATE_LABEL: &str = "SYLVIA_GM_FRESH_CAMPAIGN_STATE";
const UPDATE_LABEL: &str = "SYLVIA_GM_CAMPAIGN_STATE_UPDATE";
const NOTE_LABEL: &str = "SYLVIA_CONTINUATION_NOTE";
const PREPARATION_LABEL: &str = "SYLVIA_GM_CAMPAIGN_PREPARATION";
const PREPARATION_CONTROL_PREFIX: &str = "SYLVIA_GM_CAMPAIGN_PREPARATION (application-owned control,";
/// Labels where only the latest record counts, so one is journaled again only when it changed.
const LATEST_WINS_LABELS: [&str; 3] =
    ["SYLVIA_GM_CAMPAIGN_PREPARATION", "SYLVIA_GM_RELEVANT_CHARACTER_FILES", "SYLVIA_PLAYER_CONTROL_RESULTS"];
/// Positional controls that only make sense when nothing follows the player message.
const DROPPED_CONTROL_PREFIXES: [&str; 1] = ["SYLVIA_GM_CURRENT_PLAYER_MESSAGE "];
/// Latest-wins labels that can leave canonical assembly.
const WITHDRAWN_LABELS: [&str; 2] = ["SYLVIA_PLAYER_CONTROL_RESULTS", "SYLVIA_GM_RELEVANT_CHARACTER_FILES"];
/// Journaled conversation identities whose absence from canonical history means a rewind.
const IDENTITY_PREFIXES: [&str; 4] = ["user:", "talk:", "narration:", "steering:"];
const NARRATION_FACTS_LABEL: &str = "SYLVIA_GM_EXACT_NARRATION_FACTS";
const TRANSITION_LABEL: &str = "SYLVIA_GM_AUTOMATIC_ENGINE_TRANSITION_RESULT";
const DECISION_LABEL: &str = "SYLVIA_GM_DECISION_REQUEST";
/// Put in front of player text that itself begins like a host seal.
const PLAYER_TEXT_MARKER: &str = "(player text) ";

/// A changed campaign-state subtree is replaced whole once its path reaches this depth, unless a
/// longer prefix in [`SUBTREE_REPLACE_DEPTH`] says otherwise.
const DEFAULT_REPLACE_DEPTH: usize = 2;
const SUBTREE_REPLACE_DEPTH: [(&[&str], usize); 2] =
    [(&["campaign_state", "ruleset_owned_values"], 5), (&["campaign_state", "current_scene"], 3)];
/// Relevance-ranked fact lists, upserted by record id.
const FACT_LIST_PATHS: [&[&str]; 2] =
    [&["PLAYER_KNOWN", "current_facts"], &["GM_PRIVATE_CURRENT", "current_facts"]];
/// Selection-derived maps of lists, merged additively per key.
const ADDITIVE_MAP_PATHS: [&[&str]; 1] = [&["GM_PRIVATE_CURRENT", "character_knowledge"]];

// ── tool lists ─────────────────────────────────────────────────────────────────────────────

const TOOL_LIST_ENV: &str = "SYLVIA_GM_TOOL_LIST";
/// The journal class of an appended record that makes tools usable.
const TOOL_CHANGE_CLASS: &str = "tools";
const TOOL_CHANGE_LABEL: &str = "SYLVIA_GM_TOOL_ADDITION";
const TOOL_CHANGE_BLOCKS: [&str; 2] = ["tool_addition", "tool_removal"];

/// The tool list a session sends, which `SYLVIA_GM_TOOL_LIST` may name. Every list is one list
/// for the whole session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolList {
    /// Every tool offered so far, brought up to date by name.
    Stable,
    /// The full, state-independent catalog.
    Fixed,
    /// The fixed catalog declared once, Ruleset mechanics deferred. The shipped default; where
    /// Sylvia's loader would serve it, [`tools::loader_for_room`] may send the whole catalog
    /// instead.
    Deferred,
}

impl ToolList {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Fixed => "fixed",
            Self::Deferred => "deferred",
        }
    }

    fn parse(name: &str) -> Option<Self> {
        [Self::Stable, Self::Fixed, Self::Deferred].into_iter().find(|list| list.as_str() == name)
    }
}

/// How a deferred catalog reaches the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Deferral {
    /// The provider's own deferred tools and appended tool changes.
    Native,
    /// The provider searches for and loads deferred tools itself.
    Provider,
    /// Sylvia's loader ([`crate::tool_loader`]).
    Loader,
}

impl Deferral {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Native => "native",
            Self::Provider => "provider",
            Self::Loader => "loader",
        }
    }

    /// Whether the provider is declared deferred tools, rather than the loader's surface.
    const fn by_provider(self) -> bool {
        matches!(self, Self::Native | Self::Provider)
    }
}

/// The deferral the route's provider does itself, if the wire model supports it there. The Claude
/// API defers on models with `tool_changes`; Claude Code's tool search on every model.
fn route_deferral(route: &str, model_id: &str) -> Option<Deferral> {
    match route {
        "claude_code" => Some(Deferral::Provider),
        ANTHROPIC_API_ROUTE if claude_model_facts(model_id).tool_changes => Some(Deferral::Native),
        _ => None,
    }
}

/// `SYLVIA_GM_TOOL_LIST`, stripped and casefolded; a value that is not text reads as unset.
fn tool_list_value(environment: &Environment) -> String {
    let value = environment.get(TOOL_LIST_ENV).and_then(Result::ok).unwrap_or("");
    text::casefold(text::strip(value))
}

/// The list `SYLVIA_GM_TOOL_LIST` names, else [`ToolList::Deferred`].
pub fn tool_list_setting(environment: &Environment) -> ToolList {
    ToolList::parse(&tool_list_value(environment)).unwrap_or(ToolList::Deferred)
}

/// Whether `SYLVIA_GM_TOOL_LIST` names a tool list, which then applies whatever the route says.
pub fn tool_list_named(environment: &Environment) -> bool {
    ToolList::parse(&tool_list_value(environment)).is_some()
}

/// `environment` with the stable list unless it names one: scripted Game Master replies call
/// tools directly, never through the loader, and each request says which listed tools can be
/// called.
pub fn with_direct_calls(environment: Environment) -> Environment {
    if tool_list_named(&environment) {
        return environment;
    }
    environment.with(&[(TOOL_LIST_ENV, ToolList::Stable.as_str())])
}

/// Whether the full catalog is opted in.
pub fn fixed_tool_list(environment: &Environment) -> bool {
    tool_list_setting(environment) == ToolList::Fixed
}

/// How this route defers tools, or `None` without the deferred list. A route whose provider can't
/// defer for this model uses the loader.
pub fn deferred_tool_list(
    environment: &Environment,
    transport: Option<&str>,
    provider_key: Option<&str>,
    model_id: Option<&str>,
) -> Option<Deferral> {
    (tool_list_setting(environment) == ToolList::Deferred).then(|| {
        route_deferral(&gm_route(transport, provider_key), model_id.unwrap_or("")).unwrap_or(Deferral::Loader)
    })
}

// ── seal and contract ──────────────────────────────────────────────────────────────────────

fn texts() -> &'static JsonMap {
    static TEXTS: OnceLock<JsonMap> = OnceLock::new();
    TEXTS.get_or_init(|| match json::loads(include_str!("ledger_texts.json")) {
        Ok(Json::Object(map)) => map,
        _ => panic!("ledger_texts.json is an exported JSON object"),
    })
}

fn text(key: &str) -> &'static str {
    texts()[key].as_str().expect("an exported text")
}

/// A short deterministic token that marks genuine host records for this session.
pub fn host_seal(session_id: &str) -> String {
    let mut bytes = b"sylvia-gm-host-record-seal/v1\x00".to_vec();
    bytes.extend_from_slice(session_id.as_bytes());
    sylvia_base::hash::sha256_hex(&bytes)[..12].to_owned()
}

pub fn seal_prefix(seal: &str) -> String {
    format!("[host-seal {seal}] ")
}

/// The fixed instruction block that replaces the data and player-message guidance.
pub fn ledger_contract(seal: &str) -> String {
    let token = text::strip(&seal_prefix(seal)).to_owned();
    format!("{}{token}{}", text("ledger_contract_prefix"), text("ledger_contract_suffix"))
}

/// The record that replaces a latest-wins label canonical assembly no longer sends; the earlier
/// records stay true history.
fn withdrawn(label: &str) -> String {
    format!("{label}{}", text("withdrawn_suffix"))
}

fn facts_header() -> &'static str {
    text("facts_header")
}

fn facts_added_header() -> &'static str {
    text("facts_added_header")
}

fn update_header() -> &'static str {
    text("update_header")
}

// ── the tag check ──────────────────────────────────────────────────────────────────────────

/// Canonical assembly's ledger tags were lost: the owner rejects the request under this name.
fn ledger_tag_error(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("LedgerTagError")
}

fn tagged_stable(message: &Tagged) -> bool {
    is_true(message.tag_of(STABLE_KEY))
}

fn is_system(message: &Tagged) -> bool {
    message.message.get("role").and_then(Json::as_str) == Some("system")
}

/// Fails instead of sending the GM contract or a fixed block as a host record.
pub fn check_fixed_blocks_tagged(canonical: &[Tagged]) -> CodedResult<()> {
    if let Some(first) = canonical.first() {
        if is_system(first) && !tagged_stable(first) {
            return Err(ledger_tag_error("The GM contract reached the context ledger without its tags."));
        }
    }
    for message in canonical {
        let content = message.message.get("content").and_then(Json::as_str).unwrap_or("");
        if is_system(message)
            && !tagged_stable(message)
            && FIXED_BLOCK_PREFIXES.iter().any(|prefix| content.starts_with(prefix))
        {
            return Err(ledger_tag_error("A fixed instruction block reached the context ledger untagged."));
        }
    }
    Ok(())
}

// ── export markers ─────────────────────────────────────────────────────────────────────────

fn get(value: &JsonMap, key: &str) -> Json {
    value.get(key).cloned().unwrap_or(Json::Null)
}

/// The count of a list or mapping; absent (`null`) counts nothing. Any other value is a damaged
/// record, the owner's internal fault.
fn length_or_empty(value: &Json) -> CodedResult<usize> {
    match value {
        Json::Null => Ok(0),
        Json::Array(items) => Ok(items.len()),
        Json::Object(map) => Ok(map.len()),
        other => Err(CodedError::new(
            "internal_error",
            format!("JSON {} has no length", sylvia_domain::json_read::json_type(other)),
        )
        .with_error_type("TypeError")),
    }
}

/// A record left out of an export keeps only its kind.
fn stub_marker(value: &JsonMap) -> Option<JsonMap> {
    if value.get("omitted_from_export") != Some(&Json::Bool(true)) {
        return None;
    }
    let mut stub = JsonMap::new();
    stub.insert("kind".into(), get(value, "kind"));
    stub.insert("omitted_from_export".into(), Json::Bool(true));
    Some(stub)
}

/// The only part of a native-records record that may leave the owner.
pub fn native_marker(value: &JsonMap) -> CodedResult<JsonMap> {
    if let Some(stub) = stub_marker(value) {
        return Ok(stub);
    }
    let mut marker = JsonMap::new();
    marker.insert("kind".into(), NATIVE_KIND.into());
    for key in ["native_record_id", "epoch", "generation", "boundary", "status"] {
        marker.insert(key.into(), get(value, key));
    }
    marker.insert("record_count".into(), length_or_empty(&get(value, "records"))?.into());
    Ok(marker)
}

/// The only part of a journal record that may leave the owner (it holds GM-private data).
pub fn journal_marker(value: &JsonMap) -> CodedResult<JsonMap> {
    if let Some(stub) = stub_marker(value) {
        return Ok(stub);
    }
    let mut marker = JsonMap::new();
    marker.insert("kind".into(), JOURNAL_KIND.into());
    for key in ["journal_record_id", "epoch", "generation", "base_count"] {
        marker.insert(key.into(), get(value, key));
    }
    marker.insert("entry_count".into(), length_or_empty(&get(value, "entries"))?.into());
    Ok(marker)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_continue_text_is_the_exported_one() {
        assert_eq!(text("continue_text"), CONTINUE_RECORD_TEXT);
    }
}
