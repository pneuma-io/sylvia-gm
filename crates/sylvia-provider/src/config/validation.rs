//! [`validate_provider_model`]: one explicit, bounded agent-compatibility probe. It may make one
//! tiny inference request, and is never run during an ordinary save or startup.
//!
//! The probe reads `/models`, then streams one tool-calling request in the transport's own shape
//! and reads it line by line: text decoded incrementally, a bad byte read as U+FFFD, lines split
//! at every line break Unicode names ([`crate::httpx_text`]). Every reply field is a
//! safe status, never a provider's response or error text.
//!
//! An event of an unexpected shape (a string where a mapping is read, a number where a list is
//! iterated) is not a probe result: it reaches the owner as an internal error, as in 0.4.1.

use super::data::from_json;
use super::discovery::{existing_connection, fetch, json_document, ClientFor, Fetch};
use super::presets::Preset;
use super::provider_settings::{dict, text, ConfigSources};
use super::provider_writes::{base_url, known_preset, note_listed_models, private_headers};
use super::typed::given;
use super::{ConfigFailure, Data};
use crate::error::ErrorKind;
use crate::http::{HttpRequest, HttpTransport};
use crate::httpx_text::{quote, LineDecoder, TextDecoder};
use crate::model_facts::{claude_model_facts, claude_model_id};
use crate::request_metadata::opencode_request_headers;
use crate::request_url::normalise;
use crate::sign_in::{Refusal, RequestRefused, SignIn};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use sylvia_base::text;
use sylvia_base::Json;

const TOOL_NAME: &str = "sylvia_compatibility_probe";
const PROMPT: &str = "Call sylvia_compatibility_probe with an empty object.";
const DESCRIPTION: &str = "Confirm function-calling compatibility.";
const STREAM_LIMIT: usize = 1024 * 1024;

fn config(message: impl Into<String>) -> ConfigFailure {
    ConfigFailure::Config(message.into())
}

/// `value.get(...)` where `value` must be a mapping (`AttributeError` otherwise).
fn require_mapping(value: &Data) -> Result<&Data, ConfigFailure> {
    if value.as_dict().is_some() {
        Ok(value)
    } else {
        Err(ConfigFailure::NotAnObject(format!("a JSON {} is not an object", json_kind(value))))
    }
}

/// The JSON kind of a probe reply's value, for its faults.
fn json_kind(value: &Data) -> &'static str {
    match value {
        Data::None => "null",
        Data::Bool(_) => "boolean",
        Data::Int(_) | Data::Float(_) => "number",
        Data::Str(_) => "text",
        Data::List(_) | Data::Tuple(_) | Data::Set(_) => "list",
        Data::Dict(_) => "object",
        Data::Bytes(_) => "binary data",
        Data::Date(_) | Data::DateTime(_) => "date",
    }
}

/// The items of a list in a probe reply. A mapping, text or binary data holds none of the objects
/// the probe reads; anything else is refused.
fn iterate(value: &Data) -> Result<Vec<Data>, ConfigFailure> {
    match value {
        Data::List(items) | Data::Tuple(items) | Data::Set(items) => Ok(items.clone()),
        Data::Dict(_) | Data::Str(_) | Data::Bytes(_) => Ok(Vec::new()),
        other => Err(ConfigFailure::WrongType(format!("a JSON {} is not a list", json_kind(other)))),
    }
}

/// `mapping.get(key, default)` on a mapping.
fn get_or(mapping: &Data, key: &str, default: Data) -> Data {
    mapping.get_str(key).cloned().unwrap_or(default)
}

fn empty_dict() -> Data {
    Data::Dict(Vec::new())
}

/// The probe request for a transport: the route and the JSON payload, keys in the recorded order.
fn probe_request(transport: &str, model_id: &str) -> (String, Json) {
    let schema = json!({"type": "object", "properties": {}, "additionalProperties": false});
    match transport {
        "responses" => (
            "/responses".into(),
            json!({
                "model": model_id,
                "input": PROMPT,
                "stream": true,
                "max_output_tokens": 128,
                "tools": [{"type": "function", "name": TOOL_NAME, "description": DESCRIPTION, "parameters": schema}],
                "tool_choice": "required",
            }),
        ),
        "gemini_generate_content" => {
            let model = model_id.strip_prefix("models/").unwrap_or(model_id);
            (
                format!("/models/{}:streamGenerateContent?alt=sse", quote(model)),
                json!({
                    "contents": [{"role": "user", "parts": [{"text": PROMPT}]}],
                    "generationConfig": {"maxOutputTokens": 128},
                    "tools": [{"functionDeclarations": [{"name": TOOL_NAME, "parametersJsonSchema": schema}]}],
                    "toolConfig": {"functionCallingConfig": {"mode": "ANY", "allowedFunctionNames": [TOOL_NAME]}},
                }),
            )
        }
        "anthropic_messages" => {
            let mut payload = json!({
                "model": model_id,
                "messages": [{"role": "user", "content": PROMPT}],
                "stream": true,
                "max_tokens": 1024,
                "tools": [{"name": TOOL_NAME, "description": DESCRIPTION, "input_schema": schema}],
            });
            // `accepts_forced_tool_choice`: any model but a Claude one that refuses it.
            let forced =
                claude_model_id(model_id).is_none_or(|claude| claude_model_facts(&claude).forced_tool_choice);
            if forced {
                payload["tool_choice"] = json!({"type": "tool", "name": TOOL_NAME});
            }
            ("/messages".into(), payload)
        }
        _ => (
            "/chat/completions".into(),
            json!({
                "model": model_id,
                "messages": [{"role": "user", "content": PROMPT}],
                "stream": true,
                "max_tokens": 128,
                "tools": [{"type": "function", "function": {"name": TOOL_NAME, "description": DESCRIPTION, "parameters": schema}}],
                "tool_choice": "auto",
            }),
        ),
    }
}

/// Whether one stream event shows the probe tool being called.
fn saw_tool_call(transport: &str, event: &Data) -> Result<bool, ConfigFailure> {
    let named = |value: Option<&Data>| value.and_then(Data::as_str) == Some(TOOL_NAME);
    match transport {
        "gemini_generate_content" => {
            let mut seen = false;
            let candidates = get_or(event, "candidates", Data::List(Vec::new()));
            let candidates = match candidates {
                Data::List(items) => items,
                _ => Vec::new(),
            };
            for candidate in &candidates {
                let content = get_or(require_mapping(candidate)?, "content", empty_dict());
                let parts = get_or(require_mapping(&content)?, "parts", Data::List(Vec::new()));
                for part in iterate(&parts)? {
                    let call = get_or(require_mapping(&part)?, "functionCall", empty_dict());
                    seen |= named(require_mapping(&call)?.get_str("name"));
                }
            }
            Ok(seen)
        }
        "anthropic_messages" => {
            let block = event.get_str("content_block");
            Ok(event.get_str("type").and_then(Data::as_str) == Some("content_block_start")
                && block.is_some_and(|block| {
                    block.as_dict().is_some()
                        && block.get_str("type").and_then(Data::as_str) == Some("tool_use")
                        && named(block.get_str("name"))
                }))
        }
        "responses" => {
            let item = event.get_str("item");
            Ok(item.is_some_and(|item| {
                item.as_dict().is_some()
                    && item.get_str("type").and_then(Data::as_str) == Some("function_call")
                    && named(item.get_str("name"))
            }))
        }
        _ => {
            let mut seen = false;
            for choice in iterate(&get_or(event, "choices", Data::List(Vec::new())))? {
                let delta = if choice.as_dict().is_some() {
                    get_or(&choice, "delta", empty_dict())
                } else {
                    empty_dict()
                };
                if delta.as_dict().is_none() {
                    continue;
                }
                let calls = get_or(&delta, "tool_calls", Data::List(Vec::new()));
                // Only a list holds calls; anything else is none.
                let calls = match calls {
                    Data::List(items) => items,
                    _ => Vec::new(),
                };
                for call in calls {
                    let function =
                        if call.as_dict().is_some() { call.get_str("function").cloned() } else { None };
                    seen |= function.is_some_and(|function| {
                        function.as_dict().is_some() && named(function.get_str("name"))
                    });
                }
            }
            Ok(seen)
        }
    }
}

/// What [`validate_provider_model`] is asked, each field as the owner request gave it.
#[derive(Debug, Clone)]
pub struct Validate {
    pub provider_id: Data,
    pub base_url: Data,
    pub credential: Data,
    pub model_id: Data,
    pub transport: Data,
    pub preset_id: Data,
    pub headers: Data,
}

impl Default for Validate {
    fn default() -> Self {
        let none = || Data::None;
        Self {
            provider_id: none(),
            base_url: none(),
            credential: none(),
            model_id: none(),
            transport: none(),
            preset_id: none(),
            headers: none(),
        }
    }
}

/// Why the probe learned nothing about the model: the service never let it answer. The page shows
/// these words in place of a verdict on the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Untested {
    KeyRefused,
    KeyNeeded,
    /// The service refused this request, whatever the key.
    Request(RequestRefused),
    AtLimit,
    ServiceError,
    NotFound,
    Refused,
    /// The answer to the test never came, or ended before the model had finished.
    Unfinished,
}

impl Untested {
    /// What an answer with this status and body, no success, says of the test. A refusal and the other
    /// kinds are sorted as a failed reply's are ([`Refusal::of`], [`crate::chat::status_error`]).
    fn answered_with(status: u16, body: &[u8], key_given: bool) -> Self {
        match Refusal::of(status, body) {
            Some(Refusal::Key) if key_given => return Self::KeyRefused,
            Some(Refusal::Key) => return Self::KeyNeeded,
            Some(Refusal::Request(why)) => return Self::Request(why),
            Some(Refusal::Wait) => return Self::AtLimit,
            None => {}
        }
        match crate::chat::status_error(status, "", None, Some(&[429].into())).kind {
            ErrorKind::RateLimit => Self::AtLimit,
            ErrorKind::ModelNotFound => Self::NotFound,
            _ if status >= 500 => Self::ServiceError,
            _ => Self::Refused,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::KeyRefused => "Key refused",
            Self::KeyNeeded => "Key needed",
            Self::AtLimit => "Usage limit reached",
            Self::ServiceError => "The service had an error",
            Self::NotFound => "Model not found",
            Self::Request(_) | Self::Refused => "Test refused",
            Self::Unfinished => "Test not finished",
        }
    }

    fn says(self) -> String {
        let (happened, next) = match self {
            Self::KeyRefused => (SignIn::KeyRefused.says(), "Enter a new key, then test again."),
            Self::KeyNeeded => ("The service asks for a key.".into(), "Enter one, then test again."),
            Self::AtLimit => (
                "The service says its usage limit is reached.".into(),
                "Try again later, or check your allowance with the service.",
            ),
            Self::ServiceError => (
                "The service answered with an error of its own.".into(),
                "Try again later. If you run the server yourself, check it.",
            ),
            Self::NotFound => (
                "The service doesn’t know this model, or this address.".into(),
                "Check both, then test again.",
            ),
            Self::Request(why) => (
                format!("The service refused the test request: {}.", why.because()),
                match why {
                    RequestRefused::Content => "Test again, or choose another model.",
                    RequestRefused::NotAllowed => {
                        "Allow it on your account page with the service, or choose another model."
                    }
                    RequestRefused::Spending => {
                        "Add credits or raise the limit on your account page with the service, then test again."
                    }
                    RequestRefused::Region => "Choose another model or service.",
                    RequestRefused::Unsaid => {
                        "Test again. If it keeps happening, check the model and this connection’s settings."
                    }
                },
            ),
            Self::Refused => (
                "The service refused the test request.".into(),
                "Check the model and the connection’s settings, then test again.",
            ),
            Self::Unfinished => (
                "The service didn’t finish its answer.".into(),
                "Test again. If it keeps happening, check the service.",
            ),
        };
        format!("{happened} This model wasn’t tested. {next}")
    }
}

/// The probe's report, keys in the recorded order.
struct Report {
    reachability: &'static str,
    authentication: &'static str,
    model_discovery: &'static str,
    transport: &'static str,
    streaming: &'static str,
    tool_calling: &'static str,
    agent_ready: bool,
    message: &'static str,
    /// Set when the service never let the model answer; the report then says nothing of the model.
    untested: Option<Untested>,
    /// Whether the request carried a key, which a refusal may then be of. Not reported.
    key_given: bool,
}

impl Report {
    fn data(&self) -> Data {
        let mut fields = vec![
            ("reachability", text(self.reachability)),
            ("authentication", text(self.authentication)),
            ("model_discovery", text(self.model_discovery)),
            ("transport", text(self.transport)),
            ("streaming", text(self.streaming)),
            ("tool_calling", text(self.tool_calling)),
            ("agent_ready", Data::Bool(self.agent_ready)),
            ("message", text(self.message)),
        ];
        if let Some(untested) = self.untested {
            let words = vec![("title", text(untested.title())), ("says", text(&untested.says()))];
            fields.push(("untested", dict(words)));
        }
        dict(fields)
    }

    /// The service answered `status`, no success, before the model could answer.
    fn refused(&mut self, status: u16, body: &[u8]) -> Probe {
        let untested = Untested::answered_with(status, body, self.key_given);
        match untested {
            Untested::KeyRefused => self.authentication = "failed",
            Untested::KeyNeeded => self.authentication = "needed",
            // Not the reply format's doing: it wasn't looked at.
            Untested::Request(_) | Untested::AtLimit | Untested::ServiceError => {}
            _ => self.transport = "failed",
        }
        self.message = match untested {
            Untested::KeyRefused | Untested::KeyNeeded => "The provider rejected the API credential.",
            _ => "The endpoint is reachable, but it refused the test request.",
        };
        self.untested = Some(untested);
        Probe::Early
    }

    /// The answer to the test never came whole.
    fn unfinished(&mut self) -> Probe {
        self.message = "The provider could not complete the test response.";
        self.untested = Some(Untested::Unfinished);
        Probe::Early
    }
}

/// `validate_provider_model(config_path, ...)`: one bounded agent-compatibility probe.
pub async fn validate_provider_model(
    sources: ConfigSources<'_>,
    config_path: &Path,
    request: &Validate,
    client_for: &ClientFor,
) -> Result<Data, ConfigFailure> {
    let requested_id = request.provider_id.as_str().unwrap_or("").to_owned();
    let replacing = request.credential.as_str().is_some_and(|value| !text::strip(value).is_empty())
        || given(&request.headers);
    let existing = if requested_id.is_empty() {
        None
    } else {
        existing_connection(sources, config_path, &requested_id, replacing)?
    };
    let selected = match &request.preset_id {
        Data::Str(preset_id) if !preset_id.is_empty() => Data::Str(preset_id.clone()),
        _ => text(existing.as_ref().map_or(requested_id.as_str(), |found| found.preset_id)),
    };
    let preset: &Preset = known_preset(&selected)?;
    if preset.id == "claude_runtime" {
        return Err(config("Use the Claude runtime connection; an HTTP probe cannot verify this model"));
    }
    if preset.id == "chatgpt_subscription" {
        return Err(config("Use the ChatGPT subscription connection for model verification"));
    }
    let base = if given(&request.base_url) {
        request.base_url.clone()
    } else {
        existing.as_ref().map_or(Data::None, |found| text(&found.base_url))
    };
    let endpoint = base_url(preset, &base)?;
    let upstream_model_id = match &request.model_id {
        Data::Str(value) if !text::strip(value).is_empty() => text::strip(value).to_owned(),
        _ => return Err(config("Provider model ID is required")),
    };
    if text::len(&upstream_model_id) > 256 || upstream_model_id.chars().any(|c| (c as u32) < 32) {
        return Err(config("Provider model ID is invalid"));
    }
    let selected_transport = match &request.transport {
        Data::Str(value) if !value.is_empty() => value.clone(),
        _ => preset.default_transport.to_owned(),
    };
    if ![
        "chat_completions",
        "responses",
        "anthropic_messages",
        "codex_app_server",
        "gemini_generate_content",
        "claude_code",
    ]
    .contains(&selected_transport.as_str())
    {
        return Err(config("Provider model transport is unsupported"));
    }
    let mut supplied =
        request.credential.as_str().map(|value| text::strip(value).to_owned()).unwrap_or_default();
    if supplied.is_empty() {
        if let Some(found) = &existing {
            supplied = found.credential.clone();
        }
    }
    let mut headers = private_headers(&request.headers)?;
    if headers.is_empty() {
        if let Some(found) = &existing {
            headers = found.headers.clone();
        }
    }
    // A connection may carry its key in a header of its own.
    let key_in_headers = !headers.is_empty();
    let setdefault = |headers: &mut Vec<(String, String)>, name: &str, value: String| {
        if !headers.iter().any(|(existing, _)| existing == name) {
            headers.push((name.to_owned(), value));
        }
    };
    let transport = selected_transport.as_str();
    if !supplied.is_empty() && !matches!(transport, "anthropic_messages" | "gemini_generate_content") {
        setdefault(&mut headers, "Authorization", format!("Bearer {supplied}"));
    }
    if transport == "gemini_generate_content" && !supplied.is_empty() {
        setdefault(&mut headers, "x-goog-api-key", supplied.clone());
    }
    if transport == "anthropic_messages" {
        if !supplied.is_empty() {
            setdefault(&mut headers, "x-api-key", supplied.clone());
        }
        setdefault(&mut headers, "anthropic-version", "2023-06-01".into());
    }
    if matches!(preset.id, "opencode_go" | "opencode_zen") {
        // `dict.update`: the protocol values replace configured ones of the same spelling.
        for (name, value) in opencode_request_headers("provider-compatibility-probe") {
            match headers.iter_mut().find(|(existing, _)| *existing == name) {
                Some(slot) => slot.1 = value,
                None => headers.push((name, value)),
            }
        }
    }

    let mut report = Report {
        reachability: "failed",
        authentication: if supplied.is_empty() { "not_required" } else { "unverified" },
        model_discovery: "unverified",
        transport: "unverified",
        streaming: "unverified",
        tool_calling: "unverified",
        agent_ready: false,
        message: "The provider is unreachable. Start it or check the endpoint.",
        untested: None,
        key_given: !supplied.is_empty() || key_in_headers,
    };
    let probed = probe(
        client_for,
        &endpoint,
        &headers,
        transport,
        &upstream_model_id,
        !supplied.is_empty(),
        &mut report,
    )
    .await;
    if existing.is_some() && report.model_discovery == "passed" {
        let listed = std::slice::from_ref(&upstream_model_id);
        note_listed_models(sources, config_path, &requested_id, preset.id, listed);
    }
    match probed {
        Probe::Done => {}
        Probe::Early => return Ok(report.data()),
        Probe::Raised(error) => return Err(error),
    }
    report.agent_ready = report.reachability == "passed"
        && report.authentication != "failed"
        && report.transport == "passed"
        && report.streaming == "passed"
        && report.tool_calling == "passed";
    report.message = if report.agent_ready {
        "Provider and model passed the agent compatibility probe."
    } else {
        "The provider connected, but this model did not pass every agent capability check."
    };
    Ok(report.data())
}

/// How the probe's `try` block ended.
enum Probe {
    /// It ran to the end.
    Done,
    /// It returned the report early, or a transport failure or refused value was caught.
    Early,
    /// An exception the probe does not catch.
    Raised(ConfigFailure),
}

async fn probe(
    client_for: &ClientFor,
    endpoint: &str,
    headers: &[(String, String)],
    transport: &str,
    model_id: &str,
    supplied: bool,
    report: &mut Report,
) -> Probe {
    let client: Arc<dyn HttpTransport> = match client_for(20.0) {
        Ok(client) => client,
        Err(ConfigFailure::Invalid(_)) => return Probe::Early,
        Err(error) => return Probe::Raised(error),
    };
    let Ok(catalog) = fetch(&client, "GET", format!("{endpoint}/models"), headers, None).await else {
        return Probe::Early;
    };
    report.reachability = "passed";
    // A key that may not list the models may still use one.
    let key_refused = Refusal::of(catalog.status, &catalog.content) == Some(Refusal::Key);
    if key_refused || catalog.status >= 500 {
        return report.refused(catalog.status, &catalog.content);
    }
    if supplied && catalog.status == 200 {
        report.authentication = "passed";
    }
    if catalog.status == 200 {
        match json_document(&catalog.content) {
            Ok(document) => {
                if let Some(Data::List(rows)) = document.as_dict().and_then(|_| document.get_str("data")) {
                    let listed = rows.iter().any(|row| {
                        row.as_dict().is_some() && row.get_str("id").and_then(Data::as_str) == Some(model_id)
                    });
                    report.model_discovery = if listed { "passed" } else { "model_not_listed" };
                }
            }
            Err(Fetch::Value | Fetch::Http) => report.model_discovery = "invalid_response",
        }
    }

    let (route, payload) = probe_request(transport, model_id);
    let body = sylvia_base::json::dump_bytes(&payload, sylvia_base::json::Dump::WIRE.ascii(false));
    let url = format!("{endpoint}{route}");
    let url = normalise(&url).unwrap_or(url);
    let mut request_headers: Vec<(String, String)> =
        if headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("user-agent")) {
            Vec::new()
        } else {
            vec![("User-Agent".into(), crate::openai_compat::sylvia_user_agent())]
        };
    request_headers.extend_from_slice(headers);
    crate::net::json_content_headers(&mut request_headers, body.len());
    let request = HttpRequest { method: "POST".into(), url, headers: request_headers, body };
    let Ok(mut response) = client.send(request).await else { return report.unfinished() };
    if response.status != 200 {
        let body = response.read_all().await.unwrap_or_default();
        return report.refused(response.status, &body);
    }
    report.transport = "passed";
    if supplied {
        report.authentication = "passed";
    }
    let mut decoder = TextDecoder::for_content_type(response.header("content-type"));
    let mut lines = LineDecoder::default();
    let mut saw_event = false;
    let mut saw_call = false;
    let mut byte_count = 0usize;
    let mut finished = false;
    'reading: while !finished {
        let batch = match response.body.next_piece().await {
            Some(Ok(piece)) => lines.decode(&decoder.decode(&piece, false)),
            Some(Err(_)) => return report.unfinished(),
            None => {
                finished = true;
                let mut rest = lines.decode(&decoder.decode(&[], true));
                rest.extend(lines.flush());
                rest
            }
        };
        for line in batch {
            byte_count += line.len();
            if byte_count > STREAM_LIMIT {
                break 'reading;
            }
            if line.is_empty() || line.starts_with(':') {
                continue;
            }
            let data = match line.strip_prefix("data:") {
                Some(rest) => text::strip(rest),
                None => text::strip(&line),
            };
            if data.is_empty() || data == "[DONE]" {
                continue;
            }
            let Ok(value) = sylvia_base::json::loads(data) else { continue };
            let Ok(event) = from_json(&value) else { continue };
            if event.as_dict().is_none() {
                continue;
            }
            // An answer already begun with 200 may still turn into an error, with the status it would
            // have had (OpenRouter's `error.code`).
            if let Some(error) = event.get_str("error").filter(|error| error.as_dict().is_some()) {
                return match error.get_str("code") {
                    Some(Data::Int(code)) => match u16::try_from(*code) {
                        Ok(status) if status >= 400 => report.refused(status, data.as_bytes()),
                        _ => report.unfinished(),
                    },
                    _ => report.unfinished(),
                };
            }
            saw_event = true;
            match event.get_str("type") {
                Some(kind @ (Data::List(_) | Data::Dict(_) | Data::Set(_))) => {
                    return Probe::Raised(ConfigFailure::WrongType(format!(
                        "a JSON {} cannot be an event type",
                        json_kind(kind)
                    )));
                }
                Some(Data::Str(kind))
                    if matches!(kind.as_str(), "error" | "response.failed" | "response.incomplete") =>
                {
                    return report.unfinished();
                }
                _ => {}
            }
            match saw_tool_call(transport, &event) {
                Ok(seen) => saw_call |= seen,
                Err(error) => return Probe::Raised(error),
            }
        }
    }
    report.streaming = if saw_event { "passed" } else { "failed" };
    report.tool_calling = if saw_call { "passed" } else { "failed" };
    Probe::Done
}
