//! Ollama's native chat API (`/api/chat`), spoken by the Ollama preset so Sylvia can set the
//! model's context window itself.
//!
//! Ollama's OpenAI-compatible `/v1` ignores `num_ctx`: a `/v1` request reloads the model at the
//! server's default window, and an oversized prompt is cut silently. The native API takes
//! `options.num_ctx` and, with `truncate: false`, refuses an oversized prompt with its true size.
//!
//! The provider keeps building Chat Completions requests, so hooks, the token estimate and the
//! fit check see the same request as on every other route. This module translates at the wire:
//! [`native_body`] turns the Chat Completions body into an `/api/chat` body, and
//! [`NativeStream`] turns each NDJSON line of the reply into the Chat Completions chunk the
//! existing stream state reads, as server-sent-event bytes.

use crate::json_value::Malformed;
use crate::types::{transport, ModelInfo};
use serde::Serialize;
use std::collections::HashMap;
use sylvia_base::json::{self, Dump};
use sylvia_base::Json;

/// Whether a model's requests go to Ollama's native API: a Chat Completions model of the Ollama
/// preset (provider `ollama`). Its transport stays `chat_completions` everywhere else, so
/// reasoning, continuation and the context ledger treat it as before; only the wire changes.
pub fn speaks_native(model: &ModelInfo) -> bool {
    model.transport == transport::CHAT_COMPLETIONS
        && model.provider_key == "ollama"
        && matches!(model.provider_mode.as_str(), "local" | "ollama")
}

/// Whether `provider`'s model speaks the native API ([`speaks_native`]).
pub fn speaks_native_provider(provider: &dyn crate::provider::Provider) -> bool {
    provider.model_info().is_some_and(speaks_native)
}

/// `/api/chat` at the server's root, from the preset's OpenAI-compatible base URL
/// (`http://127.0.0.1:11434/v1` → `http://127.0.0.1:11434/api/chat`).
pub fn native_endpoint(base_url: &str) -> String {
    let trimmed = base_url.trim_end_matches('/');
    let root = trimmed.strip_suffix("/v1").unwrap_or(trimmed);
    format!("{root}/api/chat")
}

/// The text of a Chat Completions `content` (a string, or the text parts of an array, joined),
/// and its images as Ollama takes them: bare base64.
fn content_text(content: Option<&Json>) -> (String, Vec<String>) {
    match content {
        Some(Json::String(text)) => (text.clone(), Vec::new()),
        Some(Json::Array(parts)) => {
            let mut text = String::new();
            let mut images = Vec::new();
            for part in parts {
                match part.get("type").and_then(Json::as_str) {
                    Some("text") => text.push_str(part.get("text").and_then(Json::as_str).unwrap_or("")),
                    Some("image_url") => {
                        let url = part
                            .get("image_url")
                            .and_then(|image| image.get("url").or(Some(image)))
                            .and_then(Json::as_str)
                            .unwrap_or("");
                        if let Some((_, data)) = url.split_once(";base64,") {
                            images.push(data.to_owned());
                        }
                    }
                    _ => {}
                }
            }
            (text, images)
        }
        _ => (String::new(), Vec::new()),
    }
}

/// A call's arguments as the object Ollama requires. Arguments that are not a JSON object (a
/// malformed call the round already refused) become an empty object.
fn arguments_object(arguments: Option<&Json>) -> Json {
    let parsed = match arguments {
        Some(Json::String(text)) => json::loads(text).ok(),
        other => other.cloned(),
    };
    parsed.filter(Json::is_object).unwrap_or_else(|| serde_json::json!({}))
}

/// One `/api/chat` message.
#[derive(Serialize)]
struct NativeMessage {
    role: String,
    content: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    images: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thinking: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<NativeCall>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_call_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_name: Option<String>,
}

/// A tool call in an `/api/chat` assistant message.
#[derive(Serialize)]
struct NativeCall {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    function: NativeFunction,
}

#[derive(Serialize)]
struct NativeFunction {
    index: usize,
    name: Json,
    arguments: Json,
}

/// `options` of an `/api/chat` body: the window, the reply limit and the sampling settings.
#[derive(Serialize, Default)]
struct NativeOptions {
    #[serde(skip_serializing_if = "Option::is_none")]
    num_ctx: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    num_predict: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    top_p: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    seed: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    presence_penalty: Option<Json>,
    #[serde(skip_serializing_if = "Option::is_none")]
    frequency_penalty: Option<Json>,
}

/// An `/api/chat` request body.
#[derive(Serialize)]
struct NativeBody {
    model: Json,
    messages: Vec<NativeMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tools: Option<Vec<Json>>,
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    think: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    format: Option<Json>,
    options: NativeOptions,
    truncate: bool,
    shift: bool,
}

fn text_of(value: Option<&Json>) -> Option<String> {
    value.and_then(Json::as_str).filter(|text| !text.is_empty()).map(str::to_owned)
}

fn native_message(message: &Json, names: &HashMap<String, String>) -> NativeMessage {
    let role = message.get("role").and_then(Json::as_str).unwrap_or("user").to_owned();
    let (content, images) = content_text(message.get("content"));
    let mut native = NativeMessage {
        role,
        content,
        images,
        thinking: None,
        tool_calls: None,
        tool_call_id: None,
        tool_name: None,
    };
    if native.role == "assistant" {
        native.thinking =
            text_of(message.get("reasoning_content")).or_else(|| text_of(message.get("reasoning")));
        let calls = message.get("tool_calls").and_then(Json::as_array).filter(|calls| !calls.is_empty());
        native.tool_calls = calls.map(|calls| {
            calls
                .iter()
                .enumerate()
                .map(|(index, call)| {
                    let function = call.get("function");
                    NativeCall {
                        id: call.get("id").and_then(Json::as_str).map(str::to_owned),
                        function: NativeFunction {
                            index,
                            name: function
                                .and_then(|function| function.get("name"))
                                .cloned()
                                .unwrap_or(Json::from("")),
                            arguments: arguments_object(
                                function.and_then(|function| function.get("arguments")),
                            ),
                        },
                    }
                })
                .collect()
        });
    }
    if native.role == "tool" {
        if let Some(id) = message.get("tool_call_id").and_then(Json::as_str) {
            native.tool_call_id = Some(id.to_owned());
            native.tool_name = names.get(id).cloned();
        }
    }
    native
}

/// The `/api/chat` body for a Chat Completions body. `num_ctx` is the window Sylvia chose for
/// the model; without one, Ollama keeps the window it would load anyway.
pub fn native_body(request: &Json, num_ctx: Option<i64>) -> Json {
    let messages = request.get("messages").and_then(Json::as_array).cloned().unwrap_or_default();
    // Each result is named by the call before it: a server that sends no ids has the calls of every
    // reply numbered from the start again.
    let mut names = HashMap::new();
    let mut native = Vec::with_capacity(messages.len());
    for message in &messages {
        for call in message.get("tool_calls").and_then(Json::as_array).into_iter().flatten() {
            let id = call.get("id").and_then(Json::as_str);
            let name = call.get("function").and_then(|function| function.get("name")).and_then(Json::as_str);
            if let (Some(id), Some(name)) = (id, name) {
                names.insert(id.to_owned(), name.to_owned());
            }
        }
        native.push(native_message(message, &names));
    }
    let present = |key: &str| request.get(key).filter(|value| !value.is_null()).cloned();
    let format =
        request.get("response_format").and_then(|format| match format.get("type").and_then(Json::as_str) {
            Some("json_schema") => format.get("json_schema").and_then(|schema| schema.get("schema")).cloned(),
            Some("json_object") => Some(Json::from("json")),
            _ => None,
        });
    let body = NativeBody {
        model: request.get("model").cloned().unwrap_or(Json::from("")),
        messages: native,
        tools: request.get("tools").and_then(Json::as_array).filter(|tools| !tools.is_empty()).cloned(),
        stream: request.get("stream").and_then(Json::as_bool).unwrap_or(false),
        // Ollama's `think`: a reasoning effort of "none" turns thinking off; any other turns it on.
        think: request.get("reasoning_effort").and_then(Json::as_str).map(|effort| effort != "none"),
        format,
        options: NativeOptions {
            num_ctx,
            num_predict: present("max_tokens").or_else(|| present("max_completion_tokens")),
            temperature: present("temperature"),
            top_p: present("top_p"),
            seed: present("seed"),
            stop: present("stop"),
            presence_penalty: present("presence_penalty"),
            frequency_penalty: present("frequency_penalty"),
        },
        // An oversized prompt is refused with its size, not cut; a reply stops at the window
        // rather than shifting the prompt out from under it.
        truncate: false,
        shift: false,
    };
    to_json(&body)
}

/// A typed wire shape as a JSON value, keys in field order.
fn to_json(value: &impl Serialize) -> Json {
    serde_json::to_value(value).expect("wire shapes serialize")
}

/// The tokens an Ollama context refusal reports the prompt needs, when the body is one:
/// `exceed_context_size_error`, "request (27986 tokens) exceeds the available context size
/// (8192 tokens)", with `n_prompt_tokens` (Ollama 0.31). `Some(None)` is a refusal without a
/// count.
pub fn context_overflow(body: &[u8]) -> Option<Option<i64>> {
    let text = String::from_utf8_lossy(body);
    let folded = text.to_lowercase();
    let refused = folded.contains("exceed_context_size_error")
        || folded.contains("exceeds the available context size")
        || folded.contains("input length exceeds the context length")
        || folded.contains("prompt is longer than the context length");
    if !refused {
        return None;
    }
    let number_after = |marker: &str| {
        let start = folded.find(marker)? + marker.len();
        let digits: String = folded[start..]
            .chars()
            .skip_while(|c| !c.is_ascii_digit())
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse::<i64>().ok()
    };
    Some(number_after("n_prompt_tokens").or_else(|| number_after("request (")))
}

/// The start of the refusal when even the least window a campaign needs would not load.
pub const LOAD_REFUSAL: &str = "Ollama could not load '";

/// The start of the error for a model that could not be loaded at the window asked for.
pub const LOAD_FAILURE: &str = "The model could not be loaded with the context window Sylvia asked for.";

/// Whether a failed request's body says the model could not be loaded at the window asked for
/// (not enough memory for its weights and context).
pub fn load_failure(status: u16, body: &[u8]) -> bool {
    if status < 500 {
        return false;
    }
    let folded = String::from_utf8_lossy(body).to_lowercase();
    [
        "requires more system memory",
        "out of memory",
        "failed to load model",
        "unable to allocate",
        "model runner has unexpectedly stopped",
    ]
    .iter()
    .any(|phrase| folded.contains(phrase))
}

/// Chat Completions chunks, as server-sent events, from Ollama's NDJSON reply lines.
#[derive(Debug, Default)]
pub struct NativeStream {
    pending: Vec<u8>,
    calls: usize,
    started: bool,
    done: bool,
}

const CHUNK_ID: &str = "chatcmpl-ollama";

fn event(value: &impl Serialize) -> Vec<u8> {
    let mut bytes = b"data: ".to_vec();
    bytes.extend(json::dump_bytes(&to_json(value), Dump::DEFAULT));
    bytes.extend(b"\n\n");
    bytes
}

/// A Chat Completions stream chunk.
#[derive(Serialize)]
struct ChatChunk<'a> {
    id: &'static str,
    object: &'static str,
    created: i64,
    model: &'a Json,
    choices: Vec<ChunkChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    usage: Option<Usage>,
}

#[derive(Serialize)]
struct ChunkChoice {
    index: u32,
    delta: Delta,
    finish_reason: Option<&'static str>,
}

/// What one chunk adds to the reply.
#[derive(Serialize, Default)]
struct Delta {
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ChatCall>>,
}

impl Delta {
    fn is_empty(&self) -> bool {
        self.role.is_none()
            && self.content.is_none()
            && self.reasoning_content.is_none()
            && self.tool_calls.is_none()
    }
}

#[derive(Serialize)]
struct Usage {
    prompt_tokens: i64,
    completion_tokens: i64,
    total_tokens: i64,
}

/// A Chat Completions `tool_calls` entry.
#[derive(Serialize)]
struct ChatCall {
    index: usize,
    id: String,
    #[serde(rename = "type")]
    kind: &'static str,
    function: ChatFunction,
}

#[derive(Serialize)]
struct ChatFunction {
    name: Json,
    arguments: String,
}

/// A Chat Completions completion body.
#[derive(Serialize)]
struct ChatCompletion {
    id: &'static str,
    object: &'static str,
    created: i64,
    model: Json,
    choices: Vec<CompletionChoice>,
    usage: Usage,
}

#[derive(Serialize)]
struct CompletionChoice {
    index: u32,
    finish_reason: &'static str,
    message: CompletionMessage,
}

#[derive(Serialize)]
struct CompletionMessage {
    role: &'static str,
    content: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    reasoning_content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tool_calls: Option<Vec<ChatCall>>,
}

fn chunk<'a>(model: &'a Json, delta: Delta, finish: Option<&'static str>) -> ChatChunk<'a> {
    ChatChunk {
        id: CHUNK_ID,
        object: "chat.completion.chunk",
        created: 0,
        model,
        choices: vec![ChunkChoice { index: 0, delta, finish_reason: finish }],
        usage: None,
    }
}

fn usage(line: &Json) -> Usage {
    let count = |key: &str| line.get(key).and_then(Json::as_i64).unwrap_or(0);
    let (prompt, completion) = (count("prompt_eval_count"), count("eval_count"));
    Usage { prompt_tokens: prompt, completion_tokens: completion, total_tokens: prompt + completion }
}

/// A call as the Chat Completions `tool_calls` entry, numbered from `index`.
fn chat_call(call: &Json, index: usize) -> ChatCall {
    let function = call.get("function");
    let arguments = match function.and_then(|function| function.get("arguments")) {
        Some(Json::String(text)) => text.clone(),
        // Compact, as Ollama's own OpenAI-compatible route wrote them.
        Some(other) => json::dumps(other, Dump::WIRE.ascii(false)),
        None => "{}".to_owned(),
    };
    let id = call
        .get("id")
        .and_then(Json::as_str)
        .filter(|id| !id.is_empty())
        .map_or_else(|| format!("call_{index}"), str::to_owned);
    ChatCall {
        index,
        id,
        kind: "function",
        function: ChatFunction {
            name: function.and_then(|function| function.get("name")).cloned().unwrap_or(Json::from("")),
            arguments,
        },
    }
}

/// The text of a reply line's message field, when it has any.
fn message_text(line: &Json, field: &str) -> Option<String> {
    text_of(line.get("message").and_then(|message| message.get(field)))
}

impl NativeStream {
    /// A converter that has seen nothing.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the final (`done`) line has been seen.
    pub fn done(&self) -> bool {
        self.done
    }

    /// The events for the complete lines in `piece` (a partial line waits for the next piece).
    pub fn feed(&mut self, piece: &[u8]) -> Result<Vec<u8>, Malformed> {
        self.pending.extend_from_slice(piece);
        let mut out = Vec::new();
        while let Some(end) = self.pending.iter().position(|&byte| byte == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=end).collect();
            out.extend(self.line(&line)?);
        }
        Ok(out)
    }

    /// The events for what is left at the end of the body, and `[DONE]` once the final line was
    /// seen (without it, the stream state reports an incomplete stream).
    pub fn finish(&mut self) -> Result<Vec<u8>, Malformed> {
        let rest = std::mem::take(&mut self.pending);
        let mut out = self.line(&rest)?;
        if self.done {
            out.extend(b"data: [DONE]\n\n");
        }
        Ok(out)
    }

    fn line(&mut self, line: &[u8]) -> Result<Vec<u8>, Malformed> {
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        if text.is_empty() || self.done {
            return Ok(Vec::new());
        }
        let line = json::loads(text).map_err(|error| Malformed(error.message))?;
        if let Some(error) = line.get("error").filter(|error| !error.is_null()) {
            let message = error.as_str().map_or_else(|| json::dumps(error, Dump::DEFAULT), str::to_owned);
            return Ok(event(&serde_json::json!({"error": {"message": message}})));
        }
        let model = line.get("model").cloned().unwrap_or(Json::from(""));
        let mut delta = Delta::default();
        if !self.started {
            delta.role = Some("assistant");
            self.started = true;
        }
        delta.content = message_text(&line, "content");
        delta.reasoning_content = message_text(&line, "thinking");
        if let Some(calls) =
            line.get("message").and_then(|message| message.get("tool_calls")).and_then(Json::as_array)
        {
            let converted: Vec<ChatCall> = calls
                .iter()
                .map(|call| {
                    let index = self.calls;
                    self.calls += 1;
                    chat_call(call, index)
                })
                .collect();
            if !converted.is_empty() {
                delta.tool_calls = Some(converted);
            }
        }
        let mut out = Vec::new();
        if !delta.is_empty() {
            out.extend(event(&chunk(&model, delta, None)));
        }
        if line.get("done").and_then(Json::as_bool) == Some(true) {
            let finish = match line.get("done_reason").and_then(Json::as_str) {
                Some("length") => "length",
                _ if self.calls > 0 => "tool_calls",
                _ => "stop",
            };
            out.extend(event(&chunk(&model, Delta::default(), Some(finish))));
            let usage_chunk = ChatChunk {
                id: CHUNK_ID,
                object: "chat.completion.chunk",
                created: 0,
                model: &model,
                choices: Vec::new(),
                usage: Some(usage(&line)),
            };
            out.extend(event(&usage_chunk));
            self.done = true;
        }
        Ok(out)
    }
}

/// A Chat Completions completion body from Ollama's non-streaming reply.
pub fn completion_from_native(body: &[u8]) -> Result<Vec<u8>, Malformed> {
    let text = String::from_utf8_lossy(body);
    let line = json::loads(text.trim()).map_err(|error| Malformed(error.message))?;
    let calls: Vec<ChatCall> = line
        .get("message")
        .and_then(|message| message.get("tool_calls"))
        .and_then(Json::as_array)
        .map(|calls| calls.iter().enumerate().map(|(index, call)| chat_call(call, index)).collect())
        .unwrap_or_default();
    let finish = match line.get("done_reason").and_then(Json::as_str) {
        Some("length") => "length",
        _ if !calls.is_empty() => "tool_calls",
        _ => "stop",
    };
    let message = CompletionMessage {
        role: "assistant",
        content: line
            .get("message")
            .and_then(|message| message.get("content"))
            .and_then(Json::as_str)
            .unwrap_or("")
            .to_owned(),
        reasoning_content: message_text(&line, "thinking"),
        tool_calls: (!calls.is_empty()).then_some(calls),
    };
    let completion = ChatCompletion {
        id: CHUNK_ID,
        object: "chat.completion",
        created: 0,
        model: line.get("model").cloned().unwrap_or(Json::from("")),
        choices: vec![CompletionChoice { index: 0, finish_reason: finish, message }],
        usage: usage(&line),
    };
    Ok(json::dump_bytes(&to_json(&completion), Dump::DEFAULT))
}

/// The least window Sylvia sizes a model's window to.
pub const WINDOW_FLOOR: i64 = 32_768;
/// Windows are whole multiples of this.
pub const WINDOW_STEP: i64 = 8_192;

/// `value` rounded up to a whole [`WINDOW_STEP`].
fn stepped(value: i64) -> i64 {
    (value.max(0) + WINDOW_STEP - 1) / WINDOW_STEP * WINDOW_STEP
}

/// A window doubled after a hard compaction: in whole [`WINDOW_STEP`]s, at most the model's
/// maximum, and below the smallest window the model failed to load with. `None` when that
/// leaves no room to grow: compaction then keeps working within the window it has.
pub fn grown_window(window: i64, max: Option<i64>, failed_at: Option<i64>) -> Option<i64> {
    let mut grown = stepped(window.saturating_mul(2));
    if let Some(max) = max.filter(|&max| max > 0) {
        grown = grown.min(max);
    }
    if let Some(failed) = failed_at {
        // The largest step below the failed size.
        grown = grown.min((failed - 1).max(0) / WINDOW_STEP * WINDOW_STEP);
    }
    (grown > window).then_some(grown)
}

/// The window a request needs: its tokens and the reply allowance, with a tenth spare (the
/// headroom the working context keeps), rounded up.
pub fn window_need(request_tokens: i64, reply_allowance: i64) -> i64 {
    let total = request_tokens.max(0) + reply_allowance.max(0);
    (total * 10 + 8) / 9
}

/// The window Sylvia sizes for a session whose first request needs `need`: half as much again,
/// for the play that follows, and at least [`WINDOW_FLOOR`], in whole [`WINDOW_STEP`]s, never
/// above the model's maximum.
///
/// Harnesses that set Ollama's window take the same shape: Aider asks for the request's tokens
/// with a quarter and 8,192 to spare, per request; Cline sends a fixed `num_ctx` (32,768 unless
/// the user sets one); Continue uses the configured context length, else the Modelfile's. Sylvia
/// sizes once per session from its opening, so the server never reloads the model mid-campaign.
pub fn size_window(need: i64, max: Option<i64>) -> i64 {
    let wanted = need.max(need + need / 2).max(WINDOW_FLOOR);
    let stepped = stepped(wanted);
    match max {
        Some(max) if max > 0 => stepped.min(max),
        _ => stepped,
    }
}

/// A window halved after it failed to load: never below `floor` (what the session needs).
/// `None` when it is already at the floor, so nothing smaller can help.
pub fn halved_window(window: i64, floor: i64) -> Option<i64> {
    if window <= floor {
        return None;
    }
    let half = stepped(window / 2);
    Some(half.max(floor).min(window - 1).max(floor))
}
