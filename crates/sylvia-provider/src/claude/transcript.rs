//! What Claude Code is given for a step, and what it wrote back.
//!
//! A step resumes from a disposable transcript Sylvia writes: the canonical messages as Claude
//! Code's records ([`prepare_request`]), or, under the context ledger, the ledger's journal with
//! the context records Claude Code wrote in earlier steps ([`NativeRoute`]). Under the ledger each
//! step runs with session persistence on, so Sylvia can copy those records out of the CLI's
//! session file ([`collect`]). That file holds a full copy of the request, GM-private state
//! included: it is deleted after every step, and leftovers are swept before each step ([`sweep`]).

use crate::chat::ChatError;
use crate::error::{ErrorKind, ProviderError};
use crate::json_value::{text_of, Malformed};
use crate::provider::BoxFuture;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use sylvia_base::{Json, JsonMap};

/// How Claude Code names Sylvia's MCP tools.
pub const PREFIX: &str = "mcp__sylvia__";
/// Claude Code's own tool that loads a deferred tool's definition.
pub const TOOL_SEARCH: &str = "ToolSearch";
/// Claude Code's own web search, offered in Builder research steps. Claude Code's `WebFetch` is
/// never offered: it fetches from this machine without Sylvia's public-address check, so Builder
/// reads pages with its own `web_fetch`.
pub const WEB_SEARCH: &str = "WebSearch";
/// The MCP `_meta` key Sylvia puts on a step's tool when the request asked for Claude Code's own
/// web search. It travels with the step's tools and their kept-process key.
pub const SYLVIA_WEB_SEARCH: &str = "sylvia/webSearch";
/// The MCP `_meta` key that keeps a tool loaded under the tool search.
pub const ALWAYS_LOAD: &str = "anthropic/alwaysLoad";
/// The MCP metadata key that sets how long a tool's text result may be before Claude Code saves it
/// to a file and gives the model only a notice naming the file. Without it the limit is
/// 50,000 characters, and the GM cannot read the file.
pub const MAX_RESULT_SIZE: &str = "anthropic/maxResultSizeChars";
/// The largest [`MAX_RESULT_SIZE`] Claude Code accepts: every tool Sylvia serves declares it.
pub const MAX_RESULT_SIZE_CHARS: usize = 500_000;
/// The stdin prompt when the transcript ends in tool results.
pub const CONTINUE: &str = "SYLVIA_GM_RUNTIME_CONTINUE: Continue the response to the saved Sylvia conversation, using the committed tool results above. This is an application invocation, not player speech.";
/// What Claude Code inserts after a trailing user record; Sylvia writes it instead.
pub const FILLER_TEXT: &str = "No response requested.";
/// The model name of the assistant turn the CLI inserts on resume.
pub const CLI_INSERTED_MODEL: &str = "<synthetic>";
/// The audit's description of the session file under the ledger.
pub const TRANSIENT_SESSION: &str = "transient_deleted_after_step";
/// Another process's session file or step folder is swept only once unchanged this long.
pub const STALE_AFTER_SECONDS: f64 = 15.0 * 60.0;

// ── The ledger's route ────────────────────────────────────────────────────────────────────

/// What one step's session file said.
#[derive(Debug, Clone, PartialEq)]
pub struct NativeCollection {
    /// `collected` or `unknown`.
    pub status: &'static str,
    pub records: Vec<Json>,
    pub reason: Option<&'static str>,
    /// For a call a kept process answered in place: the CLI's own stored tool-result message.
    pub answer: Option<Json>,
}

impl NativeCollection {
    /// Nothing usable was found, for `reason`.
    pub fn unknown(reason: &'static str) -> Self {
        Self { status: "unknown", records: Vec::new(), reason: Some(reason), answer: None }
    }

    fn collected(records: Vec<Json>, answer: Option<Json>) -> Self {
        Self { status: "collected", records, reason: None, answer }
    }
}

/// Called once after a completed step with what collection found.
pub type OnCollected = Arc<dyn Fn(NativeCollection) -> BoxFuture<'static, ()> + Send + Sync>;

/// The ledger's per-request boundaries and saved native records for one `claude_code` wire:
/// `stable_count` leading system messages, then `entry_count` journal entries.
#[derive(Clone, Default)]
pub struct NativeRoute {
    pub stable_count: usize,
    pub entry_count: usize,
    /// Journal lengths at which earlier requests of this journal generation ended.
    pub boundaries: Vec<usize>,
    /// A boundary's context records, as the CLI wrote them after that request's prompt.
    pub native_records: BTreeMap<usize, Vec<Json>>,
    /// A boundary whose request a kept process served by answering its waiting call: the
    /// tool-result message that process stored.
    pub native_answers: BTreeMap<usize, Json>,
    pub on_collected: Option<OnCollected>,
}

impl NativeRoute {
    /// Whether this is the journal generation's first request.
    pub fn first_step(&self) -> bool {
        self.boundaries.is_empty()
    }
}

tokio::task_local! {
    static CURRENT_NATIVE_ROUTE: std::sync::Mutex<Option<NativeRoute>>;
}

/// Run `future` with room for the route of the request it sends.
pub async fn with_native_route<F: std::future::Future>(route: Option<NativeRoute>, future: F) -> F::Output {
    CURRENT_NATIVE_ROUTE.scope(std::sync::Mutex::new(route), future).await
}

/// The context ledger's route for the request it just planned. Outside a
/// [`with_native_route`] scope, nothing.
pub fn set_native_route(route: Option<NativeRoute>) {
    let _ = CURRENT_NATIVE_ROUTE.try_with(|current| *current.lock().expect("native route") = route);
}

/// The route set for this request; `None` outside a scope.
pub fn current_native_route() -> Option<NativeRoute> {
    CURRENT_NATIVE_ROUTE.try_with(|route| route.lock().expect("native route").clone()).ok().flatten()
}

/// Take the route: it belongs to exactly the request it was planned for.
pub fn take_native_route() -> Option<NativeRoute> {
    CURRENT_NATIVE_ROUTE.try_with(|route| route.lock().expect("native route").take()).ok().flatten()
}

// ── The transcript ────────────────────────────────────────────────────────────────────────

/// The record names and the clock [`prepare_request`] uses: random version 4 UUIDs (as 16
/// bytes) and the current UTC time in ISO form. Tests supply fixed ones.
pub struct RecordIds<'a> {
    pub uuid4: &'a mut dyn FnMut() -> [u8; 16],
    pub now: &'a dyn Fn() -> String,
}

impl RecordIds<'_> {
    /// A UUID in its hyphenated form.
    pub(crate) fn text(&mut self) -> String {
        let hex = self.hex();
        format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
    }

    /// A UUID as 32 hex digits.
    fn hex(&mut self) -> String {
        (self.uuid4)().iter().map(|byte| format!("{byte:02x}")).collect()
    }
}

/// A random version 4 UUID's bytes.
pub fn random_uuid4() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).expect("the system random source");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    bytes
}

fn invalid(message: &str) -> ChatError {
    ChatError::Provider(ProviderError::new(ErrorKind::InvalidResponse, message))
}

/// A field of an object; any other value is malformed.
fn get<'a>(value: &'a Json, key: &str) -> Result<Option<&'a Json>, ChatError> {
    match value {
        Json::Object(map) => Ok(map.get(key)),
        other => Err(Malformed::no_field(other, "get").into()),
    }
}

/// A field that must be there.
fn index<'a>(value: &'a Json, key: &str) -> Result<&'a Json, ChatError> {
    match value {
        Json::Object(map) => map.get(key).ok_or_else(|| Malformed(format!("no field {key:?}")).into()),
        other => {
            Err(Malformed(format!("a JSON {} cannot be indexed", crate::json_value::json_type(other))).into())
        }
    }
}

fn is_type(block: &Json, kind: &str) -> Result<bool, ChatError> {
    Ok(get(block, "type")?.and_then(Json::as_str) == Some(kind))
}

/// Whether a message's content blocks hold a `tool_use` block. Only a list holds blocks; text
/// content holds none.
fn has_tool_use(content: &Json) -> Result<bool, ChatError> {
    for block in content.as_array().into_iter().flatten() {
        if is_type(block, "tool_use")? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn object(pairs: Vec<(&str, Json)>) -> JsonMap {
    pairs.into_iter().map(|(key, value)| (key.to_owned(), value)).collect()
}

/// What [`prepare_request`] returns: the system text, the transcript records, the stdin prompt
/// and the tools Sylvia's MCP server advertises.
#[derive(Debug, Clone, PartialEq)]
pub struct PreparedRequest {
    pub system: String,
    pub records: Vec<Json>,
    pub prompt: JsonMap,
    pub native_tools: Vec<Json>,
}

/// 1 to 64 ASCII letters, digits, `_` or `-`.
fn tool_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

/// Canonical roles and correlated tools projected into a disposable native transcript. With
/// `native` (the context ledger's route) the transcript is the ledger's native projection.
pub fn prepare_request(
    messages: &[Json],
    tools: Option<&[Json]>,
    model_id: &str,
    workspace: &Path,
    native: Option<&NativeRoute>,
    ids: &mut RecordIds<'_>,
) -> Result<PreparedRequest, ChatError> {
    let request = crate::anthropic::format_request(model_id, messages, tools, true, &JsonMap::new())?;
    let system = match request.get("system") {
        None => String::new(),
        Some(Json::Array(blocks)) => {
            for block in blocks {
                if !is_type(block, "text")? {
                    return Err(invalid("Claude cannot represent this system input."));
                }
            }
            let mut texts = Vec::new();
            for (position, block) in blocks.iter().enumerate() {
                match index(block, "text")? {
                    Json::String(text) => texts.push(text.clone()),
                    other => {
                        return Err(Malformed(format!(
                            "item {position} is a JSON {}, not text",
                            crate::json_value::json_type(other)
                        ))
                        .into())
                    }
                }
            }
            texts.join("\n\n")
        }
        Some(other) => text_of(other),
    };
    let empty = Vec::new();
    let request_tools = match request.get("tools") {
        Some(Json::Array(tools)) => tools,
        _ => &empty,
    };
    // A deferred tool stays behind Claude Code's tool search.
    let deferring = request_tools.iter().any(|tool| tool.get("defer_loading") == Some(&Json::Bool(true)));
    let mut native_tools = Vec::new();
    for tool in request_tools {
        let name = index(tool, "name")?;
        if !name.as_str().is_some_and(tool_name) {
            return Err(invalid("Claude cannot represent this Sylvia tool name."));
        }
        let mut entry = object(vec![
            ("name", name.clone()),
            ("description", index(tool, "description")?.clone()),
            ("inputSchema", index(tool, "input_schema")?.clone()),
        ]);
        let mut meta = JsonMap::new();
        if deferring {
            let load = tool.get("defer_loading") != Some(&Json::Bool(true));
            meta.insert(ALWAYS_LOAD.into(), Json::Bool(load));
        }
        if tool.get(crate::provider::NATIVE_WEB_SEARCH) == Some(&Json::Bool(true)) {
            meta.insert(SYLVIA_WEB_SEARCH.into(), Json::Bool(true));
        }
        if !meta.is_empty() {
            entry.insert("_meta".into(), Json::Object(meta));
        }
        native_tools.push(Json::Object(entry));
    }
    let names: BTreeSet<&str> = native_tools.iter().filter_map(|tool| tool["name"].as_str()).collect();
    if names.len() != native_tools.len() {
        return Err(invalid("Claude received duplicate Sylvia tool names."));
    }
    let mut history = match request.get("messages") {
        Some(Json::Array(messages)) => messages.clone(),
        _ => Vec::new(),
    };
    for message in &mut history {
        let content = get(message, "content")?.cloned();
        if let Some(Json::Array(blocks)) = content {
            let mut renamed = Vec::with_capacity(blocks.len());
            for mut block in blocks {
                if is_type(&block, "tool_use")? {
                    let original = text_of(index(&block, "name")?);
                    block["name"] = Json::String(format!("{PREFIX}{original}"));
                }
                renamed.push(block);
            }
            message["content"] = Json::Array(renamed);
        }
    }
    if let Some(route) = native {
        let (records, prompt) = native_projection(messages, &history, route, model_id, workspace, ids)?;
        return Ok(PreparedRequest { system, records, prompt, native_tools });
    }
    // A genuine final player input goes directly to stdin; a tool-result tail stays in the
    // transcript, since Claude's stdin prompt normalizer drops tool_result blocks.
    let is_player = match messages.last() {
        Some(last) => get(last, "role")?.and_then(Json::as_str) == Some("user"),
        None => false,
    };
    let prompt = if !history.is_empty() && is_player {
        let mut prompt = object(vec![
            ("type", Json::String("user".into())),
            ("message", history.pop().expect("non-empty")),
        ]);
        if crate::json_value::flag(get(messages.last().expect("non-empty"), "_application_data")?) {
            prompt.insert("isSynthetic".into(), Json::Bool(true));
        }
        prompt
    } else {
        object(vec![
            ("type", Json::String("user".into())),
            ("isSynthetic", Json::Bool(true)),
            (
                "message",
                Json::Object(object(vec![
                    ("role", Json::String("user".into())),
                    ("content", Json::String(CONTINUE.into())),
                ])),
            ),
        ])
    };
    let session = ids.text();
    let mut parent = Json::Null;
    let mut records = Vec::new();
    for message in history {
        let identity = ids.text();
        let mut entry = message.as_object().cloned().unwrap_or_default();
        if entry.get("role").and_then(Json::as_str) == Some("assistant") {
            let tool_use = has_tool_use(&entry["content"])?;
            entry.insert("id".into(), Json::String(format!("msg_{}", ids.hex())));
            entry.insert("type".into(), Json::String("message".into()));
            entry.insert("model".into(), Json::String(model_id.into()));
            entry.insert(
                "stop_reason".into(),
                Json::String(if tool_use { "tool_use" } else { "end_turn" }.into()),
            );
            entry.insert("stop_sequence".into(), Json::Null);
        }
        let mut record = object(vec![
            ("type", entry.get("role").cloned().unwrap_or(Json::Null)),
            ("uuid", Json::String(identity.clone())),
            ("parentUuid", parent),
            ("sessionId", Json::String(session.clone())),
            ("isSidechain", Json::Bool(false)),
            ("cwd", Json::String(workspace.to_string_lossy().into_owned())),
            ("timestamp", Json::String((ids.now)())),
        ]);
        record.insert("message".into(), Json::Object(entry));
        records.push(Json::Object(record));
        parent = Json::String(identity);
    }
    Ok(PreparedRequest { system, records, prompt, native_tools })
}

/// The step's tools as Sylvia's MCP server lists them (`tools/list`): each declares
/// [`MAX_RESULT_SIZE`] at [`MAX_RESULT_SIZE_CHARS`], so its results reach the GM as text.
/// The step's own tools, and their kept-process key, stay as prepared.
pub fn listed_tools(tools: &[Json]) -> Vec<Json> {
    tools
        .iter()
        .map(|tool| {
            let mut tool = tool.clone();
            if let Some(entry) = tool.as_object_mut() {
                let meta = entry.entry("_meta").or_insert_with(|| serde_json::json!({}));
                if let Some(meta) = meta.as_object_mut() {
                    meta.insert(MAX_RESULT_SIZE.into(), Json::from(MAX_RESULT_SIZE_CHARS));
                }
            }
            tool
        })
        .collect()
}

/// How Claude Code measures an MCP tool result against [`MAX_RESULT_SIZE`], from the result's
/// `content` and `isError`: the characters (UTF-16 code units, as JavaScript counts them) of its
/// text content. `None` for a result the limit does not apply to: an error result or one with
/// image content.
pub fn result_characters(content: Option<&Json>, is_error: Option<&Json>) -> Option<usize> {
    if is_error == Some(&Json::Bool(true)) {
        return None;
    }
    let mut characters = 0;
    for block in content.and_then(Json::as_array).into_iter().flatten() {
        match block.get("type").and_then(Json::as_str) {
            Some("text") => {
                characters +=
                    block.get("text").and_then(Json::as_str).map_or(0, |text| text.encode_utf16().count());
            }
            Some("image") => return None,
            _ => {}
        }
    }
    Some(characters)
}

/// Does this step offer Claude Code's own web search?
pub fn web_search(native_tools: &[Json]) -> bool {
    native_tools
        .iter()
        .any(|tool| tool.get("_meta").and_then(|meta| meta.get(SYLVIA_WEB_SEARCH)) == Some(&Json::Bool(true)))
}

/// The step's Claude Code tools: ToolSearch when it defers tools, WebSearch in research.
pub fn builtin_tools(native_tools: &[Json]) -> Vec<&'static str> {
    let mut builtins = Vec::new();
    if tool_search(native_tools) {
        builtins.push(TOOL_SEARCH);
    }
    if web_search(native_tools) {
        builtins.push(WEB_SEARCH);
    }
    builtins
}

/// Does this step defer tools behind Claude Code's tool search?
pub fn tool_search(native_tools: &[Json]) -> bool {
    native_tools
        .iter()
        .any(|tool| tool.get("_meta").and_then(|meta| meta.get(ALWAYS_LOAD)) == Some(&Json::Bool(false)))
}

/// Every user record and prompt uses list content.
fn text_blocks(content: Option<&Json>) -> Result<Vec<Json>, ChatError> {
    match content {
        Some(Json::String(text)) => Ok(vec![Json::Object(object(vec![
            ("type", Json::String("text".into())),
            ("text", Json::String(text.clone())),
        ]))]),
        Some(Json::Array(blocks)) if blocks.iter().all(Json::is_object) => Ok(blocks.clone()),
        _ => Err(invalid("Claude cannot represent this Sylvia input.")),
    }
}

/// Is `answer` (a kept process's stored tool-result message) the answer to `message`?
fn answers(message: Option<&Json>, answer: &Json) -> Result<bool, ChatError> {
    let Some(message) = message else { return Ok(false) };
    if get(message, "role")?.and_then(Json::as_str) != Some("user") {
        return Ok(false);
    }
    let first_result = |content: Option<&Json>| -> Option<Json> {
        let Some(Json::Array(blocks)) = content else { return None };
        let first = blocks.first().filter(|first| first.is_object())?;
        (first.get("type").and_then(Json::as_str) == Some("tool_result")).then(|| first.clone())
    };
    let (Some(ours), Some(stored)) =
        (first_result(get(message, "content")?), first_result(get(answer, "content")?))
    else {
        return Ok(false);
    };
    Ok(stored.get("tool_use_id").unwrap_or(&Json::Null) == ours.get("tool_use_id").unwrap_or(&Json::Null))
}

/// A user message that is not a tool result.
fn is_prompt_entry(message: &Json) -> Result<bool, ChatError> {
    if get(message, "role")?.and_then(Json::as_str) != Some("user") {
        return Ok(false);
    }
    let result = match get(message, "content")? {
        Some(Json::Array(blocks)) => blocks.iter().any(|block| {
            block.is_object() && block.get("type").and_then(Json::as_str) == Some("tool_result")
        }),
        _ => false,
    };
    Ok(!result)
}

struct Transcript<'a, 'b> {
    records: Vec<Json>,
    parent: Json,
    session: String,
    timestamp: String,
    workspace: String,
    model_id: &'a str,
    ids: &'a mut RecordIds<'b>,
}

impl Transcript<'_, '_> {
    fn add(&mut self, kind: &str, body: JsonMap) {
        let identity = self.ids.text();
        let mut record = object(vec![
            ("type", Json::String(kind.into())),
            ("uuid", Json::String(identity.clone())),
            ("parentUuid", self.parent.clone()),
            ("sessionId", Json::String(self.session.clone())),
            ("isSidechain", Json::Bool(false)),
            ("cwd", Json::String(self.workspace.clone())),
            ("timestamp", Json::String(self.timestamp.clone())),
        ]);
        record.extend(body);
        self.records.push(Json::Object(record));
        self.parent = Json::String(identity);
    }

    fn add_message(&mut self, message: &Json) -> Result<(), ChatError> {
        let mut native = message.as_object().cloned().unwrap_or_default();
        let role = text_of(native.get("role").ok_or_else(|| Malformed("'role'".into()))?);
        if role == "assistant" {
            let tool_use = has_tool_use(native.get("content").unwrap_or(&Json::Null))?;
            native.insert("id".into(), Json::String(format!("msg_{}", self.ids.hex())));
            native.insert("type".into(), Json::String("message".into()));
            native.insert("model".into(), Json::String(self.model_id.into()));
            native.insert(
                "stop_reason".into(),
                Json::String(if tool_use { "tool_use" } else { "end_turn" }.into()),
            );
            native.insert("stop_sequence".into(), Json::Null);
        } else {
            let content = text_blocks(native.get("content"))?;
            native.insert("content".into(), Json::Array(content));
        }
        self.add(&role, object(vec![("message", Json::Object(native))]));
        Ok(())
    }

    /// Claude Code inserts its own unrecorded filler after a trailing user record.
    fn needs_filler(&self) -> bool {
        self.records
            .iter()
            .rev()
            .map(|record| record["type"].as_str().unwrap_or(""))
            .find(|kind| *kind != "attachment")
            == Some("user")
    }

    /// A rendered context record, or a tool-search round message.
    fn replay(&mut self, saved: &Json) {
        let kind = saved.get("type").and_then(Json::as_str);
        if matches!(kind, Some("assistant" | "user")) && saved.get("message").is_some_and(Json::is_object) {
            self.add(kind.expect("a kind"), object(vec![("message", saved["message"].clone())]));
            return;
        }
        let mut body = JsonMap::new();
        for key in ["attachment", "rendered", "renderedRole"] {
            if let Some(value) = saved.get(key) {
                body.insert(key.into(), value.clone());
            }
        }
        self.add("attachment", body);
    }
}

/// The ledger journal as Claude Code's transcript, plus this step's stdin prompt.
fn native_projection(
    messages: &[Json],
    history: &[Json],
    route: &NativeRoute,
    model_id: &str,
    workspace: &Path,
    ids: &mut RecordIds<'_>,
) -> Result<(Vec<Json>, JsonMap), ChatError> {
    let mut leading = 0;
    while leading < messages.len()
        && get(&messages[leading], "role")?.and_then(Json::as_str) == Some("system")
    {
        leading += 1;
    }
    let mut later_system = false;
    for message in &messages[leading..] {
        later_system |= get(message, "role")?.and_then(Json::as_str) == Some("system");
    }
    let increasing = route.boundaries.windows(2).all(|pair| pair[0] < pair[1]);
    if leading != route.stable_count
        || history.len() != route.entry_count
        || messages.len() - leading != route.entry_count
        || later_system
        || route.boundaries.iter().any(|boundary| !(0 < *boundary && *boundary < route.entry_count))
        || !increasing
    {
        return Err(invalid("Claude's native transcript does not match this request."));
    }
    let session = ids.text();
    let timestamp = (ids.now)();
    let mut transcript = Transcript {
        records: Vec::new(),
        parent: Json::Null,
        session,
        timestamp,
        workspace: workspace.to_string_lossy().into_owned(),
        model_id,
        ids,
    };
    let mut prompt = None;
    let ends: Vec<usize> = route.boundaries.iter().copied().chain([history.len()]).collect();
    let mut start = 0;
    for end in ends {
        let mut group = end;
        while group > start && is_prompt_entry(&history[group - 1])? {
            group -= 1;
        }
        let answer = if end != history.len() { route.native_answers.get(&end) } else { None };
        if let Some(answer) = answer {
            if answers(if group > start { Some(&history[group - 1]) } else { None }, answer)? {
                // A kept process answered this request's call in place: replay its stored message.
                for message in &history[start..group - 1] {
                    transcript.add_message(message)?;
                }
                transcript.add("user", object(vec![("message", answer.clone())]));
                for saved in route.native_records.get(&end).into_iter().flatten() {
                    transcript.replay(saved);
                }
                start = end;
                continue;
            }
        }
        for message in &history[start..group] {
            transcript.add_message(message)?;
        }
        let mut content = Vec::new();
        for message in &history[group..end] {
            content.extend(text_blocks(Some(index(message, "content")?))?);
        }
        start = end;
        if content.is_empty() {
            if end == history.len() {
                return Err(invalid("Claude has no prompt for this request."));
            }
            continue;
        }
        if transcript.needs_filler() {
            let message = object(vec![
                ("role", Json::String("assistant".into())),
                ("content", serde_json::json!([{"type": "text", "text": FILLER_TEXT}])),
                ("id", Json::String(format!("msg_{}", transcript.ids.hex()))),
                ("type", Json::String("message".into())),
                ("model", Json::String(model_id.into())),
                ("stop_reason", Json::String("end_turn".into())),
                ("stop_sequence", Json::Null),
            ]);
            transcript.add("assistant", object(vec![("message", Json::Object(message))]));
        }
        let message = Json::Object(object(vec![
            ("role", Json::String("user".into())),
            ("content", Json::Array(content)),
        ]));
        if end == history.len() {
            prompt = Some(object(vec![("type", Json::String("user".into())), ("message", message)]));
        } else {
            transcript.add("user", object(vec![("message", message)]));
            for saved in route.native_records.get(&end).into_iter().flatten() {
                transcript.replay(saved);
            }
        }
    }
    let prompt = prompt.expect("the last group is the prompt");
    Ok((transcript.records, prompt))
}

// ── The session file ──────────────────────────────────────────────────────────────────────

/// Every entry named `name` in the subfolders of `folder`.
fn in_subfolders(folder: &Path, name: &str) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .map(|entry| entry.path().join(name))
        .filter(|path| std::fs::symlink_metadata(path).is_ok())
        .collect()
}

/// The session file (and any per-session folder) the CLI wrote.
pub fn session_files(config: &Path, session_id: &str) -> Vec<PathBuf> {
    let projects = config.join("projects");
    if !projects.is_dir() {
        return Vec::new();
    }
    let mut files = in_subfolders(&projects, &format!("{session_id}.jsonl"));
    files.extend(in_subfolders(&projects, session_id));
    files
}

/// Windows can hold a file briefly after the child exits, so retry.
fn remove(path: &Path) -> bool {
    for attempt in 0..5u32 {
        let metadata = std::fs::symlink_metadata(path);
        let outcome = match &metadata {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Ok(metadata) if metadata.is_dir() => std::fs::remove_dir_all(path),
            _ => std::fs::remove_file(path),
        };
        match outcome {
            Ok(()) => return true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            Err(_) if attempt == 4 => return false,
            Err(_) => std::thread::sleep(Duration::from_secs_f64(0.05 * f64::from(attempt + 1))),
        }
    }
    false
}

/// Is `path` (resolved) inside `home` (resolved)? Case-insensitive on Windows.
pub fn inside(path: &Path, home: &Path) -> bool {
    let (path, home) =
        (crate::runtime_process::resolve_path(path), crate::runtime_process::resolve_path(home));
    if cfg!(windows) {
        let lower = |path: &Path| PathBuf::from(path.to_string_lossy().to_lowercase());
        return lower(&path).starts_with(lower(&home));
    }
    path.starts_with(home)
}

fn seconds(time: SystemTime) -> f64 {
    time.duration_since(UNIX_EPOCH).map_or(0.0, |duration| duration.as_secs_f64())
}

/// The latest modification time of `path` and anything inside it; infinite when it cannot be
/// read.
fn newest_change(path: &Path) -> f64 {
    let Ok(metadata) = std::fs::metadata(path) else { return f64::INFINITY };
    let Ok(modified) = metadata.modified() else { return f64::INFINITY };
    let mut newest = seconds(modified);
    let is_link = std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink());
    if metadata.is_dir() && !is_link {
        let mut pending = vec![path.to_owned()];
        while let Some(folder) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else { continue };
            for entry in entries.flatten() {
                let child = entry.path();
                if let Ok(child_metadata) = std::fs::metadata(&child) {
                    if let Ok(modified) = child_metadata.modified() {
                        newest = newest.max(seconds(modified));
                    }
                    if child_metadata.is_dir() {
                        pending.push(child);
                    }
                }
            }
        }
    }
    newest
}

/// Per runtime home, what this process failed to delete.
fn failed() -> &'static Mutex<BTreeMap<PathBuf, BTreeSet<PathBuf>>> {
    static FAILED: OnceLock<Mutex<BTreeMap<PathBuf, BTreeSet<PathBuf>>>> = OnceLock::new();
    FAILED.get_or_init(|| Mutex::new(BTreeMap::new()))
}

fn remember_failed(home: &Path, path: &Path) {
    failed()
        .lock()
        .expect("failed lock")
        .entry(crate::runtime_process::resolve_path(home))
        .or_default()
        .insert(path.to_owned());
}

/// Delete again what this process could not delete before.
pub fn retry_failed_deletions(home: &Path) -> usize {
    let key = crate::runtime_process::resolve_path(home);
    let pending: Vec<PathBuf> = failed()
        .lock()
        .expect("failed lock")
        .get(&key)
        .map(|paths| paths.iter().cloned().collect())
        .unwrap_or_default();
    let mut removed = 0;
    for path in pending {
        if remove(&path) {
            removed += 1;
            if let Some(paths) = failed().lock().expect("failed lock").get_mut(&key) {
                paths.remove(&path);
            }
        }
    }
    removed
}

/// Remove a step's folder; a failure is remembered and retried next step.
pub fn remove_step_folder(step: &Path, home: &Path) -> bool {
    if remove(step) {
        return true;
    }
    remember_failed(home, step);
    crate::log::warning(
        "A Claude runtime step folder could not be deleted yet; this process retries it at the start of its next step.",
    );
    false
}

/// Everything the CLI persisted for one step; never a config folder outside Sylvia's runtime
/// home.
pub fn delete_session(config: &Path, session_id: &str, home: &Path) -> bool {
    if !inside(config, home) {
        crate::log::warning("A Claude config directory outside Sylvia's runtime home was not touched.");
        return false;
    }
    let mut removed = true;
    for path in session_files(config, session_id) {
        if !remove(&path) {
            removed = false;
            remember_failed(home, &path);
        }
    }
    if !removed {
        crate::log::warning(
            "A Claude runtime session file could not be deleted yet; this process retries it at the start of its next step.",
        );
    }
    removed
}

/// Claude Code's MCP debug logs under Sylvia's runtime home
/// (`<cache>/claude-cli-nodejs/*/mcp-logs-*/`).
pub fn remove_debug_logs(cache: Option<&Path>, home: &Path) -> usize {
    let Some(cache) = cache.filter(|cache| inside(cache, home)) else { return 0 };
    let root = cache.join("claude-cli-nodejs");
    let mut count = 0;
    let Ok(folders) = std::fs::read_dir(&root) else { return 0 };
    for folder in folders.flatten().filter(|entry| entry.path().is_dir()) {
        let Ok(entries) = std::fs::read_dir(folder.path()) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let is_link =
                std::fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink());
            if name.starts_with("mcp-logs-") && path.is_dir() && !is_link && inside(&path, home) {
                count += usize::from(remove(&path));
            }
        }
    }
    count
}

/// A UUID in hyphenated form, any letter case.
fn is_uuid(name: &str) -> bool {
    let groups: Vec<&str> = name.split('-').collect();
    groups.len() == 5
        && groups.iter().zip([8, 4, 4, 4, 12]).all(|(group, length)| {
            group.len() == length && group.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Leftover session files and step folders: only inside the runtime home, only ones this
/// process is not running, and only those unchanged for [`STALE_AFTER_SECONDS`]. `now` is
/// seconds since the epoch.
pub fn sweep(config: &Path, steps: &Path, active: &BTreeSet<String>, home: &Path, now: Option<f64>) -> usize {
    if !(inside(config, home) && inside(steps, home)) {
        crate::log::warning("A Claude config or step directory outside Sylvia's runtime home was not swept.");
        return 0;
    }
    let mut count = retry_failed_deletions(home);
    let cutoff = now.unwrap_or_else(|| seconds(SystemTime::now())) - STALE_AFTER_SECONDS;
    let projects = config.join("projects");
    if projects.is_dir() {
        for folder in
            std::fs::read_dir(&projects).into_iter().flatten().flatten().filter(|entry| entry.path().is_dir())
        {
            for entry in std::fs::read_dir(folder.path()).into_iter().flatten().flatten() {
                let file = entry.file_name().to_string_lossy().into_owned();
                let name = file.strip_suffix(".jsonl").unwrap_or(&file);
                let path = entry.path();
                if is_uuid(name) && !active.contains(name) && newest_change(&path) < cutoff && remove(&path) {
                    count += 1;
                }
            }
        }
    }
    if steps.is_dir() {
        for entry in std::fs::read_dir(steps).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if !active.contains(&name) && newest_change(&path) < cutoff && remove(&path) {
                count += 1;
            }
        }
    }
    count
}

fn field<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    value.as_object().and_then(|map| map.get(key))
}

fn is_row(row: &Json, kind: &str) -> bool {
    field(row, "type").and_then(Json::as_str) == Some(kind)
}

/// The file's JSON objects, line by line; a line still being written is skipped.
fn rows(path: &Path) -> Vec<Json> {
    let Ok(bytes) = std::fs::read(path) else { return Vec::new() };
    let Ok(text) = String::from_utf8(bytes) else { return Vec::new() };
    sylvia_base::text::splitlines(&text)
        .into_iter()
        .filter_map(|line| sylvia_base::json::loads(line).ok())
        .filter(Json::is_object)
        .collect()
}

/// Model requests the CLI recorded after row `start`.
fn requests_after(rows: &[Json], start: usize) -> usize {
    rows.iter().skip(start + 1).filter(|row| is_row(row, "api-request")).count()
}

/// The fields of a ToolSearch round's assistant message kept for replay.
const ROUND_MESSAGE_KEYS: [&str; 7] =
    ["id", "type", "role", "model", "content", "stop_reason", "stop_sequence"];

/// A ToolSearch round's block kept for replay (differences row 72): everything Claude Code sent,
/// so a fresh process sends the round as a kept one did, except reasoning that can be read,
/// which never goes into the journal. Claude Code's thinking arrives as a signature with empty
/// text, so that is kept, as is redacted thinking (opaque); thinking with text, or without a
/// signature, is not.
fn replayed_block(block: &Json) -> bool {
    match field(block, "type").and_then(Json::as_str) {
        Some("thinking") => {
            field(block, "thinking").and_then(Json::as_str).is_none_or(str::is_empty)
                && field(block, "signature")
                    .and_then(Json::as_str)
                    .is_some_and(|signature| !signature.is_empty())
        }
        _ => true,
    }
}

/// A ToolSearch round message, for replay; `None` when nothing is kept.
fn round_row(row: &Json) -> Option<Json> {
    let message = field(row, "message").filter(|message| message.is_object())?;
    let kind = field(row, "type").and_then(Json::as_str)?;
    let mut out = JsonMap::new();
    if kind == "assistant" {
        let Some(Json::Array(content)) = field(message, "content") else { return None };
        let kept: Vec<Json> = content.iter().filter(|block| replayed_block(block)).cloned().collect();
        if kept.is_empty() {
            return None;
        }
        let mut kept_message = JsonMap::new();
        for key in ROUND_MESSAGE_KEYS {
            if let Some(value) = field(message, key) {
                kept_message.insert(key.into(), value.clone());
            }
        }
        kept_message.insert("content".into(), Json::Array(kept));
        out.insert("type".into(), Json::String("assistant".into()));
        out.insert("message".into(), Json::Object(kept_message));
        return Some(Json::Object(out));
    }
    if kind != "user" {
        return None;
    }
    let mut kept_message = JsonMap::new();
    for key in ["role", "content"] {
        if let Some(value) = field(message, key) {
            kept_message.insert(key.into(), value.clone());
        }
    }
    out.insert("type".into(), Json::String("user".into()));
    out.insert("message".into(), Json::Object(kept_message));
    Some(Json::Object(out))
}

/// The step's final assistant message.
fn is_final(row: &Json, final_message_id: Option<&str>) -> bool {
    is_row(row, "assistant")
        && final_message_id.is_some_and(|id| {
            field(row, "message").and_then(|message| field(message, "id")).and_then(Json::as_str) == Some(id)
        })
}

/// A user row whose message content is `prompt_content`.
fn is_prompt(row: &Json, prompt_content: &Json) -> bool {
    is_row(row, "user")
        && field(row, "message")
            .filter(|message| message.is_object())
            .is_some_and(|message| field(message, "content").is_some_and(|content| content == prompt_content))
}

fn jsonl_file(config: &Path, session_id: &str) -> Option<PathBuf> {
    session_files(config, session_id)
        .into_iter()
        .find(|path| path.extension().is_some_and(|ext| ext == "jsonl"))
}

/// Before the step's process closes, let the CLI finish writing this step's records. `true`
/// when they are complete.
pub fn wait_for_flush(
    config: &Path,
    session_id: &str,
    prompt_content: &Json,
    limit: f64,
    requests: Option<usize>,
) -> bool {
    let deadline = Instant::now() + Duration::from_secs_f64(limit.max(0.0));
    let (mut last_size, mut quiet_since) = (-1i64, Instant::now());
    loop {
        if let Some(file) = jsonl_file(config, session_id) {
            let rows = rows(&file);
            if let Some(prompt) = rows.iter().rposition(|row| is_prompt(row, prompt_content)) {
                match requests {
                    Some(requests) => {
                        if requests_after(&rows, prompt) >= requests {
                            return true;
                        }
                    }
                    None => {
                        let bookkeeping = rows[prompt + 1..].iter().any(|row| {
                            field(row, "type")
                                .map_or(String::new(), crate::json_value::text_of)
                                .starts_with("api-request")
                        });
                        if bookkeeping {
                            return true;
                        }
                    }
                }
                let size = std::fs::metadata(&file).map_or(-1, |metadata| metadata.len() as i64);
                if size != last_size {
                    (last_size, quiet_since) = (size, Instant::now());
                } else if quiet_since.elapsed() >= Duration::from_millis(250) {
                    return true;
                }
            }
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// An attachment row's copy: `attachment`, `rendered` and, if present, `renderedRole`.
fn attachment_copy(row: &Json) -> Json {
    let mut copied = JsonMap::new();
    copied.insert("attachment".into(), field(row, "attachment").cloned().unwrap_or(Json::Null));
    copied.insert("rendered".into(), field(row, "rendered").cloned().unwrap_or(Json::Null));
    if let Some(role) = field(row, "renderedRole") {
        copied.insert("renderedRole".into(), role.clone());
    }
    Json::Object(copied)
}

/// The CLI's rendered context records after this step's prompt record (and, with
/// `final_message_id`, the ToolSearch rounds' messages up to the final one). Never fails:
/// `unknown` with a reason instead.
pub fn collect(
    session_file: Option<&Path>,
    prompt_content: &Json,
    final_message_id: Option<&str>,
) -> NativeCollection {
    let Some(file) = session_file.filter(|file| file.is_file()) else {
        return NativeCollection::unknown("session_file_missing");
    };
    let Some(text) = std::fs::read(file).ok().and_then(|bytes| String::from_utf8(bytes).ok()) else {
        return NativeCollection::unknown("session_file_unreadable");
    };
    let mut rows = Vec::new();
    for line in sylvia_base::text::splitlines(&text) {
        if sylvia_base::text::strip(line).is_empty() {
            continue;
        }
        match sylvia_base::json::loads(line) {
            Ok(row) => rows.push(row),
            Err(_) => return NativeCollection::unknown("session_file_unreadable"),
        }
    }
    if !rows.iter().all(Json::is_object) {
        return NativeCollection::unknown("session_file_unreadable");
    }
    let Some(prompt_index) = rows.iter().rposition(|row| is_prompt(row, prompt_content)) else {
        return NativeCollection::unknown("prompt_record_missing");
    };
    let inserted = rows[..prompt_index].iter().any(|row| {
        is_row(row, "assistant")
            && field(row, "message")
                .filter(|message| message.is_object())
                .and_then(|message| field(message, "model"))
                .is_some_and(|model| model.as_str() == Some(CLI_INSERTED_MODEL))
    });
    if inserted {
        return NativeCollection::unknown("cli_inserted_turn");
    }
    let mut records = Vec::new();
    for row in &rows[prompt_index + 1..] {
        if final_message_id.is_some() && (is_row(row, "assistant") || is_row(row, "user")) {
            if is_final(row, final_message_id) {
                break;
            }
            records.extend(round_row(row));
            continue;
        }
        if !is_row(row, "attachment") || !crate::json_value::is_set(field(row, "rendered")) {
            continue;
        }
        if !field(row, "attachment").is_some_and(Json::is_object) {
            return NativeCollection::unknown("session_file_unreadable");
        }
        records.push(attachment_copy(row));
    }
    NativeCollection::collected(records, None)
}

/// The last user row answering `call_id`.
fn answer_row(rows: &[Json], call_id: &str) -> Option<usize> {
    rows.iter().rposition(|row| {
        let content = field(row, "message").and_then(|message| field(message, "content"));
        let Some(Json::Array(content)) = content else { return false };
        is_row(row, "user")
            && content.first().is_some_and(|first| {
                first.is_object()
                    && field(first, "type").and_then(Json::as_str) == Some("tool_result")
                    && field(first, "tool_use_id").and_then(Json::as_str) == Some(call_id)
            })
    })
}

/// How many model requests the CLI records after an answered call before the step's records
/// are complete, given the ToolSearch rounds the step made. A search written beside the step's
/// call is in the same message as the call, so it adds no request of its own; counting it would
/// wait for a request the CLI never makes, and the answer would be lost to the next fresh start.
pub fn answer_requests(searches: usize, search_beside_call: bool) -> Option<usize> {
    (searches > 0).then(|| searches - usize::from(search_beside_call) + 1)
}

/// The tool-result message a kept process stored when its waiting call was answered, and the
/// records the CLI wrote after it. Never fails: `unknown` when it is missing.
pub fn collect_answer(
    config: &Path,
    session_id: &str,
    call_id: &str,
    limit: f64,
    final_message_id: Option<&str>,
    requests: Option<usize>,
) -> NativeCollection {
    let deadline = Instant::now() + Duration::from_secs_f64(limit.max(0.0));
    loop {
        let rows = jsonl_file(config, session_id).map(|file| rows(&file)).unwrap_or_default();
        let index = answer_row(&rows, call_id);
        if let (Some(index), Some(requests)) = (index, requests) {
            if requests_after(&rows, index) < requests {
                if Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                    continue;
                }
                return NativeCollection::unknown("answer_record_missing");
            }
        }
        if let Some(index) = index {
            let mut records = Vec::new();
            for row in &rows[index + 1..] {
                let message_row = is_row(row, "assistant") || is_row(row, "user");
                if final_message_id.is_some() && message_row {
                    if is_final(row, final_message_id) {
                        break;
                    }
                    records.extend(round_row(row));
                    continue;
                }
                if message_row {
                    break;
                }
                if is_row(row, "attachment") && crate::json_value::is_set(field(row, "rendered")) {
                    records.push(attachment_copy(row));
                }
            }
            let answer = field(&rows[index], "message").cloned();
            return NativeCollection::collected(records, answer);
        }
        if Instant::now() >= deadline {
            return NativeCollection::unknown("answer_record_missing");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
