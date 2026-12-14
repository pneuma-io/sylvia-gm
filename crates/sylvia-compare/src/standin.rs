//! A stand-in model service that records every request the owner sends.
//!
//! It answers the OpenAI-compatible chat API the way `cargo xtask standin` (xtask/src/installed)
//! does, and the same script on OpenAI Responses, Anthropic Messages and Gemini
//! `generateContent` (`standin_wires.rs`), so a session can play any hosted transport: one
//! model, fixed narration, and a Campaign File tool call when that tool is offered
//! and the last message is not a tool result. Unlike that script it keeps the whole request,
//! headers and body, because what the model is sent is one of the things a recording pins. No real model, credential or network is involved.
//!
//! A session can script a reply by a marker in the latest player message, as
//! `tests/stop_resume/scripted-owner.cjs` does:
//!
//! - `[hold]` sends a partial chunk, then holds the connection until the owner closes it (Stop).
//! - `[fail]` sends a partial chunk and drops the connection mid-stream, the first time a given
//!   player message is seen; the owner sees a lost connection. Later requests are answered.
//! - `[late]` holds before answering until the session releases it, then answers.
//! - `[fail-hold]` fails the first request for the message, like `[fail]`, then holds every
//!   later one like `[hold]` (a manual Retry that blocks until Stop).
//! - `[fail-opening]` fails like `[fail]`, but is looked for in the whole request, once: put in
//!   a campaign's name, it reaches the opening (whose only user message is "Ready to Begin"), so
//!   a session can fail an opening and retry it. Every later request is answered.
//! - `[hold-opening]` holds like `[hold]`, looked for the same way, once: a campaign's opening
//!   stays in its model stream until Stop.
//! - `[call:<suffix> <json>]` makes the GM call a tool: on a request that offers a tool named
//!   `<suffix>` or ending `_<suffix>` (the first such tool, in request order), the stand-in
//!   answers with a call to it whose arguments are `<json>` byte for byte. A message may carry
//!   several; they are called in order, one a round. Once the last one's result is the last
//!   message (or a marker's tool is not offered), the stand-in answers as it would without
//!   them: the Campaign File update, then the narration. A marker call's id is
//!   `standin-mechanic-<n>`, `<n>` counting the request's assistant tool-call messages, so every
//!   platform's recording agrees. The marker is left out of the echoed narration.
//! - `[call-text:<suffix> <json string>]` is the same, but the arguments are the string's
//!   content, so they need not be JSON: `[call-text:roll "{\"dice\": tru"]` sends `{"dice": tru`.
//!   That is how a session gets the owner to refuse arguments that are not JSON.
//! - `[file-as-text]` makes the stand-in write its Campaign File update as JSON text,
//!   `{"name": <tool>, "arguments": {...}}`, instead of a tool call, as small local models
//!   often do. The marker is left out of the echoed narration.
//! - `[full-context:<n>]` makes the first request answering that player message report `n`
//!   prompt tokens, as a server that cut the prompt to fit an `n`-token window reports.
//!   The marker is left out of the echoed narration.
//! - `[prose-only]` makes every request answering that player message answer with the narration
//!   only, never a tool call, as qwen3:14b did on SRD Lite: Sylvia's corrections ask for
//!   the required Campaign File call until the turn stops and asks the player.
//! - `[call-anyway]` is looked for in the whole request, like `[fail-opening]`: where the latest
//!   callable-tools record says no tool can be called, the stand-in calls the Campaign File tool
//!   anyway, until a tool result answers it, as a model that ignores `tool_choice: none` does.
//! - `[call-always]` is the same, but a tool result never stops it: the model keeps calling where
//!   nothing can be called, until Sylvia stops the turn and asks the player.
//! - `[think-only]` makes the first request answering that player message spend its whole reply
//!   thinking: reasoning only, no text or call, cut off at its length limit, as a thinking model
//!   does when its allowance is too small. The marker is left out of the echoed narration.
//!
//! A session can make the stand-in report usage as a real server would (`standin_usage:
//! "measured"`, off by default): about one prompt token per four request bytes, so Sylvia's token
//! estimate learns a real ratio. Otherwise every answer reports 10 prompt tokens.
//!
//! A session can also delay every answer (`standin_delay_ms`, off by default): the stand-in waits
//! that long before the first byte of each completion it answers, after a `[late]` release too,
//! while `[hold]` and `[fail]` behave as without it. A Builder turn batches its events every
//! 50 ms (`BATCH_POLL` in sylvia-agent's `builder/turn.rs`), so a delay above that makes each model round exactly one
//! batch on every owner, and the batch counts a recording keeps the same on every run.
//!
//! The session drives the holds with two step kinds (see `session.rs`): `wait_held` blocks
//! until the stand-in holds one more request than it had been waited for, and `release`
//! lets every `[late]` request being held answer.
//!
//! The server is a small HTTP/1.1 implementation on `std::net`, because holding a stream open
//! and dropping one mid-body need control over the socket that an HTTP library hides.

#[path = "standin_wires.rs"]
mod wires;

use regex::Regex;
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};
use sylvia_compare::dbdump::encoding_of;

/// Model identifier the stand-in lists.
pub(crate) const MODEL: &str = "standin-narrator";
/// API key the owner must present.
pub(crate) const KEY: &str = "standin-key";
const CONTEXT_LENGTH: u64 = 4_000_000;
const NARRATION: &str = "The stand-in narrator answers. A lantern sways over the crossroads inn as you arrive, and the keeper waves you toward the fire. What do you do?";
const TURN_REPLY: &str = "The stand-in narrator resolves your action. The keeper nods, pours a cup of tea and slides it across the table. What do you do next?";
const CAMPAIGN_FILE_TOOL: &str = "update_campaign_file";
/// Fixed so that anything the owner stores from a reply is the same on every run.
const CREATED: u64 = 1_700_000_000;

/// Markers in the latest player message.
const HOLD: &str = "[hold]";
const FAIL: &str = "[fail]";
const FAIL_OPENING: &str = "[fail-opening]";
const HOLD_OPENING: &str = "[hold-opening]";
/// Fails the first request for the message, then holds every later one (a manual Retry that
/// blocks until Stop).
const FAIL_HOLD: &str = "[fail-hold]";
const LATE: &str = "[late]";
/// `PARTIAL` in the fixture: what a held or failed reply streams before stopping.
const PARTIAL: &str = "Partial narration that Stop must discard.";
/// How often a held connection checks whether the owner closed it.
const POLL: Duration = Duration::from_millis(25);
/// Largest request head or body the stand-in reads.
const MAX_REQUEST_BYTES: usize = 64 * 1024 * 1024;

/// What the stand-in narrates.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Narration {
    /// The fixed narration of `cargo xtask standin`.
    #[default]
    Fixed,
    /// "The Game Master answers: " and the
    /// player's message without its markers, so a recording shows which message was answered.
    Journey,
}

#[derive(Default)]
struct Holds {
    /// Requests that have started holding, ever.
    started: usize,
    /// How many of those a `wait_held` step has already waited for.
    awaited: usize,
    /// Incremented by every `release`; a `[late]` hold ends when it moves past its start.
    releases: u64,
}

struct State {
    narration: Narration,
    /// `standin_usage: "measured"`: report prompt tokens from the request's size.
    measured_usage: AtomicBool,
    /// `standin_delay_ms`: the wait before each answer.
    delay: Duration,
    requests: Mutex<Vec<Json>>,
    /// Player messages that already failed once.
    failed: Mutex<HashSet<String>>,
    holds: Mutex<Holds>,
    changed: Condvar,
    closing: AtomicBool,
    /// Every accepted connection, so `finish` can close the ones still held.
    connections: Mutex<Vec<TcpStream>>,
    /// The window the model was last loaded with on the native route (`num_ctx`), as `/api/ps`
    /// reports it.
    loaded_context: Mutex<Option<i64>>,
}

/// A running stand-in.
pub(crate) struct Standin {
    state: Arc<State>,
    address: SocketAddr,
    acceptor: Option<std::thread::JoinHandle<()>>,
    /// Base URL to give the owner, ending in `/v1`.
    pub url: String,
}

impl Standin {
    /// Listen on a free loopback port, answering each completion after `delay`.
    pub(crate) fn start(narration: Narration, delay: Duration) -> Result<Self, String> {
        let listener = TcpListener::bind("127.0.0.1:0")
            .map_err(|error| format!("stand-in could not listen: {error}"))?;
        let address = listener.local_addr().map_err(|error| format!("stand-in has no address: {error}"))?;
        let state = Arc::new(State {
            narration,
            measured_usage: AtomicBool::new(false),
            delay,
            requests: Mutex::new(Vec::new()),
            failed: Mutex::new(HashSet::new()),
            holds: Mutex::new(Holds::default()),
            changed: Condvar::new(),
            closing: AtomicBool::new(false),
            connections: Mutex::new(Vec::new()),
            loaded_context: Mutex::new(None),
        });
        let acceptor = {
            let state = Arc::clone(&state);
            std::thread::spawn(move || accept(&listener, &state))
        };
        Ok(Self {
            state,
            address,
            acceptor: Some(acceptor),
            url: format!("http://127.0.0.1:{}/v1", address.port()),
        })
    }

    /// `standin_usage: "measured"`: report about one prompt token per four request bytes.
    pub(crate) fn measure_usage(&self) {
        self.state.measured_usage.store(true, Ordering::SeqCst);
    }

    /// Wait until one more request is being held than earlier calls waited for.
    pub(crate) fn wait_held(&self, timeout: Duration) -> Result<(), String> {
        let deadline = Instant::now() + timeout;
        let mut holds = self.state.holds.lock().expect("hold lock");
        while holds.started <= holds.awaited {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(format!("the stand-in held no new request within {} s", timeout.as_secs()));
            }
            holds = self.state.changed.wait_timeout(holds, remaining).expect("hold lock").0;
        }
        holds.awaited += 1;
        Ok(())
    }

    /// Let every `[late]` request being held answer.
    pub(crate) fn release(&self) {
        self.state.holds.lock().expect("hold lock").releases += 1;
        self.state.changed.notify_all();
    }

    /// Stop listening, close every connection and return every recorded request, in arrival
    /// order.
    pub(crate) fn finish(mut self) -> Vec<Json> {
        self.state.closing.store(true, Ordering::SeqCst);
        self.state.changed.notify_all();
        // Wake the acceptor, which is blocked in `accept`.
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(5));
        if let Some(acceptor) = self.acceptor.take() {
            let _ = acceptor.join();
        }
        for connection in self.state.connections.lock().expect("connection lock").drain(..) {
            let _ = connection.shutdown(Shutdown::Both);
        }
        std::mem::take(&mut *self.state.requests.lock().expect("request log lock"))
    }
}

fn accept(listener: &TcpListener, state: &Arc<State>) {
    for stream in listener.incoming() {
        if state.closing.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else { continue };
        if let Ok(copy) = stream.try_clone() {
            state.connections.lock().expect("connection lock").push(copy);
        }
        let state = Arc::clone(state);
        std::thread::spawn(move || serve_connection(stream, &state));
    }
}

/// One HTTP request as received.
struct Request {
    method: String,
    path: String,
    /// In the order and spelling received.
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.as_str())
    }
}

fn serve_connection(stream: TcpStream, state: &State) {
    let Ok(reading) = stream.try_clone() else { return };
    let mut reader = BufReader::new(reading);
    while let Some(request) = read_request(&mut reader) {
        let keep_open = respond(&stream, &request, state);
        if !keep_open || state.closing.load(Ordering::SeqCst) {
            break;
        }
    }
    let _ = stream.shutdown(Shutdown::Both);
}

fn read_line(reader: &mut impl BufRead) -> Option<String> {
    let mut line = Vec::new();
    match reader.take(MAX_REQUEST_BYTES as u64).read_until(b'\n', &mut line) {
        Ok(0) | Err(_) => None,
        Ok(_) => {
            let text = String::from_utf8(line).ok()?;
            Some(text.trim_end_matches(['\r', '\n']).to_owned())
        }
    }
}

fn read_request(reader: &mut impl BufRead) -> Option<Request> {
    let start = read_line(reader)?;
    let mut parts = start.split(' ');
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = Vec::new();
    loop {
        let line = read_line(reader)?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.push((name.to_owned(), value.trim().to_owned()));
    }
    let mut request = Request { method, path, headers, body: Vec::new() };
    if request.header("Transfer-Encoding").is_some_and(|value| value.eq_ignore_ascii_case("chunked")) {
        loop {
            let size = read_line(reader)?;
            let size = usize::from_str_radix(size.split(';').next()?.trim(), 16).ok()?;
            if size == 0 {
                // Trailers, then the blank line.
                while !read_line(reader)?.is_empty() {}
                break;
            }
            // The size comes from the request: an overflowing sum is refused, never wrapped.
            if request.body.len().checked_add(size).is_none_or(|total| total > MAX_REQUEST_BYTES) {
                return None;
            }
            let mut chunk = vec![0; size];
            reader.read_exact(&mut chunk).ok()?;
            request.body.extend_from_slice(&chunk);
            read_line(reader)?;
        }
    } else if let Some(length) = request.header("Content-Length") {
        let length: usize = length.parse().ok()?;
        if length > MAX_REQUEST_BYTES {
            return None;
        }
        request.body = vec![0; length];
        reader.read_exact(&mut request.body).ok()?;
    }
    Some(request)
}

/// The recorded form of a request: everything but the credential itself.
fn record(request: &Request, authorised: bool) -> Json {
    let headers = request
        .headers
        .iter()
        .map(|(name, value)| {
            let credential = ["Authorization", "x-api-key", "x-goog-api-key"]
                .iter()
                .any(|header| name.eq_ignore_ascii_case(header));
            let value = if credential { Json::Null } else { value.clone().into() };
            Json::Array(vec![name.clone().into(), value])
        })
        .collect();
    let (encoding, body) = if request.body.is_empty() {
        ("none", Json::Null)
    } else {
        match std::str::from_utf8(&request.body).ok().and_then(|text| {
            serde_json::from_str::<Json>(text).ok().map(|parsed| (encoding_of(text, &parsed), parsed))
        }) {
            Some((encoding, parsed)) => (encoding, parsed),
            None => ("other", Json::Null),
        }
    };
    let mut entry = JsonMap::new();
    entry.insert("method".into(), request.method.clone().into());
    entry.insert("path".into(), request.path.clone().into());
    entry.insert("authorised".into(), authorised.into());
    entry.insert("headers".into(), Json::Array(headers));
    entry.insert("body_encoding".into(), encoding.into());
    entry.insert("body".into(), body);
    Json::Object(entry)
}

/// Answer one request. Returns whether the connection may carry another.
fn respond(stream: &TcpStream, request: &Request, state: &State) -> bool {
    // Chat Completions and Responses send a bearer token, Messages `x-api-key`, Gemini
    // `x-goog-api-key`.
    let authorised = request.header("Authorization") == Some(format!("Bearer {KEY}").as_str())
        || request.header("x-api-key") == Some(KEY)
        || request.header("x-goog-api-key") == Some(KEY);
    state.requests.lock().expect("request log lock").push(record(request, authorised));
    let body: Json = std::str::from_utf8(&request.body)
        .ok()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or(Json::Null);

    let trimmed = request.path.trim_end_matches('/');
    // Ollama's own API, which has no keys: the Ollama preset's native route (D33).
    if trimmed.ends_with("/api/chat") || trimmed.ends_with("/api/ps") || trimmed.ends_with("/api/show") {
        return native::respond(stream, request, &body, state, trimmed);
    }
    if !authorised {
        return write_json(stream, 401, &json!({"error": {"message": "stand-in: wrong or missing API key"}}));
    }
    if request.method == "GET" && trimmed.ends_with("/models") {
        return write_json(
            stream,
            200,
            &json!({"object": "list", "data": [
                {"id": MODEL, "object": "model", "context_length": CONTEXT_LENGTH},
            ]}),
        );
    }
    let wire = match wires::wire_of(&request.path) {
        Some(wire) if request.method == "POST" => wire,
        _ => return write_json(stream, 404, &json!({"error": {"message": "stand-in: unknown path"}})),
    };
    if wire != wires::Wire::Chat {
        return respond_wire(stream, wire, &body, state);
    }

    let streaming = body.get("stream").and_then(Json::as_bool).unwrap_or(false);
    let player = latest_player_message(&body);
    match opening_script(&body, state).unwrap_or_else(|| script(&player, state)) {
        Script::Hold => {
            if streaming {
                start_chunked_stream(stream, &[role_chunk(), content_chunk(PARTIAL)]);
            }
            hold(stream, state, false);
            false
        }
        Script::Fail => {
            if streaming {
                start_chunked_stream(stream, &[role_chunk(), content_chunk(PARTIAL)]);
            }
            // Without the closing chunk: the owner sees the connection lost mid-body.
            let _ = stream.shutdown(Shutdown::Both);
            false
        }
        Script::Late => {
            if hold(stream, state, true) {
                answer(stream, &body, &player, state, streaming)
            } else {
                false
            }
        }
        Script::Answer => answer(stream, &body, &player, state, streaming),
    }
}

/// The same script on another wire: the request read as Chat Completions, the reply written in
/// the request's own format.
fn respond_wire(stream: &TcpStream, wire: wires::Wire, body: &Json, state: &State) -> bool {
    let view = wires::chat_view(wire, body);
    let streaming = view.get("stream").and_then(Json::as_bool).unwrap_or(false);
    let model = body.get("model").and_then(Json::as_str).unwrap_or(MODEL).to_owned();
    let player = latest_player_message(&view);
    let partial = |stream: &TcpStream| {
        if streaming {
            start_wire_stream(stream, &wires::partial_events(wire, PARTIAL, &model));
        }
    };
    let reply = |stream: &TcpStream| {
        if !state.delay.is_zero() {
            std::thread::sleep(state.delay);
        }
        let planned = plan_reply(&view, &player, state.narration);
        let out = match &planned {
            Reply::ToolCall { tool, arguments, id } => wires::Out::Call { tool, arguments, id },
            Reply::Text(text) => wires::Out::Text(text),
        };
        if streaming {
            write_event_body(stream, &wires::event_text(&wires::reply_events(wire, &out, &model)));
            false
        } else {
            write_json(stream, 200, &wires::reply_body(wire, &out, &model))
        }
    };
    match opening_script(&view, state).unwrap_or_else(|| script(&player, state)) {
        Script::Hold => {
            partial(stream);
            hold(stream, state, false);
            false
        }
        Script::Fail => {
            partial(stream);
            let _ = stream.shutdown(Shutdown::Both);
            false
        }
        Script::Late => hold(stream, state, true) && reply(stream),
        Script::Answer => reply(stream),
    }
}

enum Script {
    Answer,
    Hold,
    Fail,
    Late,
}

/// JourneyGM's order: hold first, then fail once per message.
fn script(player: &str, state: &State) -> Script {
    if player.contains(FAIL_HOLD) {
        return if state.failed.lock().expect("failed lock").insert(player.to_owned()) {
            Script::Fail
        } else {
            Script::Hold
        };
    }
    if player.contains(HOLD) {
        Script::Hold
    } else if player.contains(FAIL) && state.failed.lock().expect("failed lock").insert(player.to_owned()) {
        Script::Fail
    } else if player.contains(LATE) {
        Script::Late
    } else {
        Script::Answer
    }
}

/// `[fail-opening]` and `[hold-opening]`: the first request carrying the marker anywhere in its
/// messages fails, or holds.
fn opening_script(request: &Json, state: &State) -> Option<Script> {
    let messages = request.get("messages").map(Json::to_string).unwrap_or_default();
    let first = |marker: &str| {
        messages.contains(marker) && state.failed.lock().expect("failed lock").insert(marker.to_owned())
    };
    if first(FAIL_OPENING) {
        Some(Script::Fail)
    } else if first(HOLD_OPENING) {
        Some(Script::Hold)
    } else {
        None
    }
}

/// Hold the connection until the owner closes it, the stand-in finishes, or (`late`) the
/// session releases it. Returns true only when released.
fn hold(stream: &TcpStream, state: &State, late: bool) -> bool {
    let start = {
        let mut holds = state.holds.lock().expect("hold lock");
        holds.started += 1;
        holds.releases
    };
    state.changed.notify_all();
    let _ = stream.set_read_timeout(Some(POLL));
    let mut probe = [0u8; 256];
    let mut reading = stream;
    loop {
        if state.closing.load(Ordering::SeqCst) {
            return false;
        }
        if late && state.holds.lock().expect("hold lock").releases > start {
            let _ = stream.set_read_timeout(None);
            return true;
        }
        match reading.read(&mut probe) {
            Ok(0) => return false,
            Ok(_) => {}
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return false,
        }
    }
}

fn answer(stream: &TcpStream, body: &Json, player: &str, state: &State, streaming: bool) -> bool {
    if !state.delay.is_zero() {
        std::thread::sleep(state.delay);
    }
    if think_only(player, state) {
        let usage = usage(PROMPT_TOKENS);
        if streaming {
            let mut events = vec![role_chunk()];
            for piece in ["The player wants ", "the gate. I should ", "consider every rule first..."] {
                events.push(chunk(json!({"reasoning_content": piece}), None));
            }
            events.push(chunk(json!({}), Some("length")));
            events.push(json!({
                "id": "standin-1", "object": "chat.completion.chunk", "created": CREATED, "model": MODEL,
                "choices": [], "usage": usage,
            }));
            write_events(stream, &events);
            return false;
        }
        return write_json(
            stream,
            200,
            &json!({
                "id": "standin-1", "object": "chat.completion", "created": CREATED, "model": MODEL,
                "choices": [{"index": 0, "finish_reason": "length", "message": {
                    "role": "assistant", "content": null,
                    "reasoning_content": "The player wants the gate. I should consider every rule first...",
                }}],
                "usage": usage,
            }),
        );
    }
    let reply = plan_reply(body, player, state.narration);
    let measured =
        state.measured_usage.load(Ordering::SeqCst).then(|| (body.to_string().len() as i64 + 3) / 4);
    let prompt_tokens = full_context(player, state).or(measured).unwrap_or(PROMPT_TOKENS);
    if streaming {
        write_stream(stream, &reply, prompt_tokens);
        false
    } else {
        write_json(stream, 200, &completion_body(&reply, prompt_tokens))
    }
}

/// The prompt tokens every answer reports, unless the session measures usage or a player
/// message says `[full-context:<n>]`.
const PROMPT_TOKENS: i64 = 10;

/// `[full-context:<n>]` in the player's message: `n`, for the first request answering it.
fn full_context(player: &str, state: &State) -> Option<i64> {
    static MARKER: OnceLock<Regex> = OnceLock::new();
    let marker = MARKER.get_or_init(|| Regex::new(r"\[full-context:([0-9]+)\]").expect("static pattern"));
    let captures = marker.captures(player)?;
    let first = state.failed.lock().expect("failed lock").insert(captures[0].to_owned());
    first.then(|| captures[1].parse().ok()).flatten()
}

/// `[think-only]` in the player's message, for the first request answering it.
fn think_only(player: &str, state: &State) -> bool {
    player.contains("[think-only]")
        && state.failed.lock().expect("failed lock").insert("[think-only]".to_owned())
}

/// The player's text: the newest user message the application did not seal as its own record.
fn latest_player_message(request: &Json) -> String {
    static SEAL: OnceLock<Regex> = OnceLock::new();
    let seal = SEAL.get_or_init(|| Regex::new(r"^\[host-seal [0-9a-f]{12}\] ").expect("static pattern"));
    let Some(messages) = request.get("messages").and_then(Json::as_array) else {
        return String::new();
    };
    messages
        .iter()
        .rev()
        .filter(|message| message.get("role").and_then(Json::as_str) == Some("user"))
        .map(|message| content_text(message.get("content")))
        .find(|content| !seal.is_match(content))
        .unwrap_or_default()
}

fn content_text(content: Option<&Json>) -> String {
    match content {
        Some(Json::String(text)) => text.clone(),
        Some(Json::Array(parts)) => {
            parts.iter().filter_map(|part| part.get("text").and_then(Json::as_str)).collect()
        }
        _ => String::new(),
    }
}

/// One `[call:<suffix> <json>]` marker: the tool suffix, the arguments as written, and where
/// the marker is in the message (byte offsets).
#[derive(Debug, Clone, PartialEq, Eq)]
struct CallMarker {
    suffix: String,
    arguments: String,
    span: (usize, usize),
}

/// The `[call:...]` and `[call-text:...]` markers of a player message, in order. A marker is
/// `[call:` (or `[call-text:`), a suffix of ASCII letters, digits and underscores, one space, one
/// JSON value (a JSON string for `call-text`) and `]`; anything else is plain text.
fn call_markers(text: &str) -> Vec<CallMarker> {
    const OPEN: &str = "[call";
    let mut markers = Vec::new();
    let mut from = 0;
    while let Some(found) = text[from..].find(OPEN) {
        let start = from + found;
        from = start + OPEN.len();
        let raw = if text[from..].starts_with(':') {
            false
        } else if text[from..].starts_with("-text:") {
            true
        } else {
            continue;
        };
        from += if raw { "-text:".len() } else { 1 };
        let rest = &text[from..];
        let suffix_len = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        if suffix_len == 0 || !rest[suffix_len..].starts_with(' ') {
            continue;
        }
        let json_start = from + suffix_len + 1;
        let mut values = serde_json::Deserializer::from_str(&text[json_start..]).into_iter::<Json>();
        let Some(Ok(value)) = values.next() else { continue };
        let json_end = json_start + values.byte_offset();
        if !text[json_end..].starts_with(']') {
            continue;
        }
        let arguments = match (raw, value) {
            (false, _) => text[json_start..json_end].to_owned(),
            (true, Json::String(content)) => content,
            (true, _) => continue,
        };
        markers.push(CallMarker {
            suffix: rest[..suffix_len].to_owned(),
            arguments,
            span: (start, json_end + 1),
        });
        from = json_end + 1;
    }
    markers
}

/// `text` without its `[call:...]` markers.
fn without_call_markers(text: &str) -> String {
    let mut kept = String::new();
    let mut from = 0;
    for marker in call_markers(text) {
        kept.push_str(&text[from..marker.span.0]);
        from = marker.span.1;
    }
    kept.push_str(&text[from..]);
    kept
}

/// The first offered tool whose name is `suffix` or ends `_<suffix>`.
fn offered_tool(request: &Json, suffix: &str) -> Option<String> {
    request.get("tools")?.as_array()?.iter().find_map(|tool| {
        let name = tool.get("function")?.get("name")?.as_str()?;
        (name == suffix || name.ends_with(&format!("_{suffix}"))).then(|| name.to_owned())
    })
}

/// A marker call's id prefix.
const MECHANIC_CALL: &str = "standin-mechanic-";

/// The id prefix of a marker call made through Sylvia's tool loader (`call_mechanic`), because
/// the request did not list the marker's tool itself: a Ruleset mechanic on the production list.
const LOADED_CALL: &str = "standin-mechanic-loaded-";

/// The id prefix of a loader read (`read_tool_arguments`) made before a loaded call. A read
/// does not use up its marker.
const READ_CALL: &str = "standin-mechanic-read-";

/// The loader's tool for calling a mechanic it has not listed, its reader, the note on a
/// mechanic whose arguments must be read first, the field a result that gave a definition
/// carries, and the refusal that hands back a definition so the call can be made again.
const LOADER_TOOL: &str = "call_mechanic";
const READER_TOOL: &str = "read_tool_arguments";
const LISTED_NOTE: &str = "(read its arguments first)";
const DEFINED_KEY: &str = "mechanic_definition";
const UNREAD_CODE: &str = "mechanic_arguments_unread";

/// The latest callable-tools record's opening, and its list of mechanics usable now.
const CALLABLE_LABEL: &str = "SYLVIA_GM_CALLABLE_TOOLS";
const MECHANICS_NOW: &str = "mechanics you can use now with call_mechanic: ";
/// A callable-tools record that changes the record before it (#968), and its lists.
const CALLABLE_CHANGE: &str = "a change to the previous record with this label";
const CALLABLE_ADDED: &str = "now also callable: ";
const CALLABLE_REMOVED: &str = "No longer callable: ";

fn calls_of(message: &Json) -> impl Iterator<Item = &str> {
    message
        .get("tool_calls")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .filter_map(|call| call.get("id").and_then(Json::as_str))
}

/// The marker call this request should get, if any: the next marker after those already
/// called since the latest player message, unless the last message is another tool's result.
fn marker_call(request: &Json, player: &str) -> Option<Reply> {
    let markers = call_markers(player);
    if markers.is_empty() {
        return None;
    }
    let messages = request.get("messages").and_then(Json::as_array)?;
    let last = messages.last()?;
    let last_is_tool_result = last.get("role").and_then(Json::as_str) == Some("tool");
    let last_is_marker_result = last_is_tool_result
        && last.get("tool_call_id").and_then(Json::as_str).is_some_and(|id| id.starts_with(MECHANIC_CALL));
    if last_is_tool_result && !last_is_marker_result {
        return None;
    }
    let player_index = messages.iter().rposition(|message| {
        message.get("role").and_then(Json::as_str) == Some("user")
            && content_text(message.get("content")) == player
    })?;
    let since = &messages[player_index + 1..];
    // A loaded call refused only to hand back the mechanic's definition is made again, as the
    // refusal asks; it does not use up its marker.
    let called = since
        .iter()
        .flat_map(calls_of)
        .filter(|id| {
            id.starts_with(MECHANIC_CALL)
                && !id.starts_with(READ_CALL)
                && !(id.starts_with(LOADED_CALL) && unread(since, id))
        })
        .count();
    let marker = markers.get(called)?;
    let round = messages.iter().filter(|message| calls_of(message).next().is_some()).count() + 1;
    if let Some(tool) = offered_tool(request, &marker.suffix) {
        if !callable_now(messages, &tool) {
            return None;
        }
        return Some(Reply::ToolCall {
            tool,
            arguments: marker.arguments.clone(),
            id: format!("{MECHANIC_CALL}{round}"),
        });
    }
    // Not listed: a Ruleset mechanic behind Sylvia's tool loader, called the way a model on the
    // production tool list calls it: only when the latest callable-tools record names it, after
    // reading its arguments when the definitions say to.
    let tool = offered_tool(request, LOADER_TOOL)?;
    if !usable_now(messages, &marker.suffix) {
        return None;
    }
    if must_read(messages, &marker.suffix) {
        return Some(Reply::ToolCall {
            tool: offered_tool(request, READER_TOOL)?,
            arguments: json!({"tool": marker.suffix}).to_string(),
            id: format!("{READ_CALL}{round}"),
        });
    }
    let arguments: Json = serde_json::from_str(&marker.arguments).ok()?;
    Some(Reply::ToolCall {
        tool,
        arguments: json!({"name": marker.suffix, "arguments": arguments}).to_string(),
        id: format!("{LOADED_CALL}{round}"),
    })
}

/// The latest full callable-tools record among `messages`, the one that applies, unless a later
/// change record says otherwise for a name (see [`changed_now`]).
fn callable_record(messages: &[Json]) -> Option<String> {
    messages
        .iter()
        .rev()
        .map(|message| content_text(message.get("content")))
        .filter(|content| content.contains(CALLABLE_LABEL))
        .find(|content| !content.contains(CALLABLE_CHANGE))
}

/// What the change records after the latest full callable-tools record say of `name`, each on
/// top of the one before: `Some(true)` callable, `Some(false)` not, `None` none names it.
fn changed_now(messages: &[Json], name: &str) -> Option<bool> {
    let records: Vec<String> = messages
        .iter()
        .map(|message| content_text(message.get("content")))
        .filter(|content| content.contains(CALLABLE_LABEL))
        .collect();
    let changes = records.iter().rev().take_while(|record| record.contains(CALLABLE_CHANGE));
    let mut now = None;
    for change in changes.collect::<Vec<_>>().into_iter().rev() {
        if named_after(change, CALLABLE_ADDED).is_some_and(|added| added.contains(&name)) {
            now = Some(true);
        } else if named_after(change, CALLABLE_REMOVED).is_some_and(|removed| removed.contains(&name)) {
            now = Some(false);
        }
    }
    now
}

/// The names `record` lists after `opening`, up to the sentence's full stop.
fn named_after<'a>(record: &'a str, opening: &str) -> Option<Vec<&'a str>> {
    let start = record.find(opening)? + opening.len();
    let list = &record[start..];
    Some(list[..list.find('.').unwrap_or(list.len())].split(", ").collect())
}

/// Whether the latest callable-tools record lets the listed tool `name` be called, as a model
/// following it would read it. With no record nothing says otherwise.
fn callable_now(messages: &[Json], name: &str) -> bool {
    if let Some(now) = changed_now(messages, name) {
        return now;
    }
    let Some(record) = callable_record(messages) else { return true };
    if record.contains("no tool can be called") {
        return false;
    }
    if let Some(only) = named_after(&record, "only these listed tools can be called: ") {
        return only.contains(&name);
    }
    for refused in ["every listed tool can be called except: ", "These listed tools cannot be called now: "] {
        if let Some(refused) = named_after(&record, refused) {
            return !refused.contains(&name);
        }
    }
    true
}

/// Whether the latest callable-tools record lets `mechanic` be called through the loader. With
/// no record, or one that lists no mechanics, nothing says otherwise.
fn usable_now(messages: &[Json], mechanic: &str) -> bool {
    if let Some(now) = changed_now(messages, mechanic) {
        return now;
    }
    let Some(record) = callable_record(messages) else { return true };
    match named_after(&record, MECHANICS_NOW) {
        Some(usable) => usable.contains(&mechanic),
        None => !record.contains("no mechanic can be used now") && !record.contains("no tool can be called"),
    }
}

/// Whether the definitions say to read `mechanic`'s arguments first and no tool result has given
/// its definition yet.
fn must_read(messages: &[Json], mechanic: &str) -> bool {
    let listed = format!("## {mechanic} {LISTED_NOTE}");
    let defined = messages.iter().any(|message| {
        message.get("role").and_then(Json::as_str) == Some("tool")
            && serde_json::from_str::<Json>(&content_text(message.get("content")))
                .is_ok_and(|result| result.get(DEFINED_KEY).and_then(Json::as_str) == Some(mechanic))
    });
    !defined && messages.iter().any(|message| content_text(message.get("content")).contains(&listed))
}

/// Whether the tool result for call `id` among `messages` is the loader's unread refusal.
fn unread(messages: &[Json], id: &str) -> bool {
    messages.iter().any(|message| {
        message.get("role").and_then(Json::as_str) == Some("tool")
            && message.get("tool_call_id").and_then(Json::as_str) == Some(id)
            && content_text(message.get("content")).contains(UNREAD_CODE)
    })
}

fn journey_reply(player: &str) -> String {
    static MARKERS: OnceLock<Regex> = OnceLock::new();
    let markers = MARKERS.get_or_init(|| {
        Regex::new(r"\[(hold|fail|late|file-as-text|think-only|full-context:[0-9]+)\]")
            .expect("static pattern")
    });
    let player = without_call_markers(player);
    let without = markers.replace_all(&player, "");
    let stripped = sylvia_base::text::strip(&without);
    format!("The Game Master answers: {stripped}")
}

enum Reply {
    ToolCall { tool: String, arguments: String, id: String },
    Text(String),
}

/// The id of the stand-in's Campaign File call.
const CAMPAIGN_FILE_CALL: &str = "standin-call-1";

fn campaign_file_tool_name(request: &Json) -> Option<String> {
    request.get("tools")?.as_array()?.iter().find_map(|tool| {
        let name = tool.get("function")?.get("name")?.as_str()?;
        (name == CAMPAIGN_FILE_TOOL || name.ends_with(&format!("_{CAMPAIGN_FILE_TOOL}")))
            .then(|| name.to_owned())
    })
}

fn plan_reply(request: &Json, player: &str, narration: Narration) -> Reply {
    if let Some(reply) = marker_call(request, player) {
        return reply;
    }
    if player.contains(PROSE_ONLY) {
        return Reply::Text(TURN_REPLY.into());
    }
    let reply = file_reply(request, player, narration);
    match reply {
        Reply::ToolCall { tool, arguments, .. } if player.contains(FILE_AS_TEXT) => {
            Reply::Text(format!("{{\"name\": {}, \"arguments\": {arguments}}}", Json::String(tool)))
        }
        reply => reply,
    }
}

/// `[prose-only]`: narration only, never a tool call.
const PROSE_ONLY: &str = "[prose-only]";

/// `[file-as-text]`: the Campaign File update written as JSON text.
const FILE_AS_TEXT: &str = "[file-as-text]";

/// `[call-anyway]`, anywhere in the request's messages: where no tool can be called, the
/// Campaign File tool is called anyway until a tool result answers it, as a model that ignores
/// `tool_choice: none` and the callable-tools record does (differences D44).
const CALL_ANYWAY: &str = "[call-anyway]";

/// `[call-always]`, anywhere in the request's messages: as `[call-anyway]`, but a tool result
/// does not stop it.
const CALL_ALWAYS: &str = "[call-always]";

/// The reply without a marker call: the Campaign File update, then the narration.
fn file_reply(request: &Json, player: &str, narration: Narration) -> Reply {
    let messages = request.get("messages").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
    let marked =
        |marker: &str| request.get("messages").is_some_and(|messages| messages.to_string().contains(marker));
    let forbidden = callable_record(messages).is_some_and(|record| record.contains("no tool can be called"));
    let always = marked(CALL_ALWAYS) && forbidden;
    let anyway = always || (marked(CALL_ANYWAY) && forbidden);
    // A Campaign File tool the latest callable-tools record forbids is as good as not offered.
    let tool = campaign_file_tool_name(request).filter(|tool| anyway || callable_now(messages, tool));
    let last = messages.last();
    // A marker call's result is not the Campaign File's: the update still follows it.
    let last_is_tool_result = !always
        && last.and_then(|last| last.get("role")).and_then(Json::as_str) == Some("tool")
        && !last
            .and_then(|last| last.get("tool_call_id"))
            .and_then(Json::as_str)
            .is_some_and(|id| id.starts_with(MECHANIC_CALL));
    match narration {
        Narration::Fixed => match tool {
            Some(tool) if !last_is_tool_result => {
                let arguments = json!({
                    "state_change": "unchanged",
                    "state_change_summary": "The stand-in reply changes no durable campaign truth.",
                    "revised_player_facing_response": [{"kind": "narration", "text": TURN_REPLY}],
                });
                Reply::ToolCall { tool, arguments: arguments.to_string(), id: CAMPAIGN_FILE_CALL.into() }
            }
            Some(_) => Reply::Text(TURN_REPLY.into()),
            None => Reply::Text(NARRATION.into()),
        },
        Narration::Journey => {
            let reply = journey_reply(player);
            match tool {
                Some(tool) if !last_is_tool_result => {
                    // The fixture's own `json.dumps` of the same arguments.
                    let arguments = json!({
                        "state_change": "unchanged",
                        "state_change_summary": "No durable state changes.",
                        "revised_player_facing_response": [{"kind": "narration", "text": reply}],
                    });
                    Reply::ToolCall {
                        tool,
                        arguments: json::dumps(&arguments, Dump::DEFAULT),
                        id: CAMPAIGN_FILE_CALL.into(),
                    }
                }
                _ => Reply::Text(reply),
            }
        }
    }
}

fn usage(prompt_tokens: i64) -> Json {
    json!({"prompt_tokens": prompt_tokens, "completion_tokens": 30, "total_tokens": prompt_tokens + 30})
}

fn completion_body(reply: &Reply, prompt_tokens: i64) -> Json {
    let (message, finish) = match reply {
        Reply::ToolCall { tool, arguments, id } => (
            json!({"role": "assistant", "content": null, "tool_calls": [{
                "id": id, "type": "function",
                "function": {"name": tool, "arguments": arguments},
            }]}),
            "tool_calls",
        ),
        Reply::Text(text) => (json!({"role": "assistant", "content": text}), "stop"),
    };
    json!({
        "id": "standin-1", "object": "chat.completion", "created": CREATED, "model": MODEL,
        "choices": [{"index": 0, "finish_reason": finish, "message": message}],
        "usage": usage(prompt_tokens),
    })
}

fn chunk(delta: Json, finish: Option<&str>) -> Json {
    json!({
        "id": "standin-1", "object": "chat.completion.chunk", "created": CREATED, "model": MODEL,
        "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
    })
}

fn role_chunk() -> Json {
    chunk(json!({"role": "assistant", "content": ""}), None)
}

fn content_chunk(text: &str) -> Json {
    chunk(json!({"content": text}), None)
}

fn stream_events(reply: &Reply, prompt_tokens: i64) -> Vec<Json> {
    let mut events = vec![role_chunk()];
    match reply {
        Reply::ToolCall { tool, arguments, id } => {
            events.push(chunk(
                json!({"tool_calls": [{
                    "index": 0, "id": id, "type": "function",
                    "function": {"name": tool, "arguments": ""},
                }]}),
                None,
            ));
            let characters: Vec<char> = arguments.chars().collect();
            for piece in characters.chunks(64) {
                let piece: String = piece.iter().collect();
                events.push(chunk(
                    json!({"tool_calls": [{"index": 0, "function": {"arguments": piece}}]}),
                    None,
                ));
            }
            events.push(chunk(json!({}), Some("tool_calls")));
        }
        Reply::Text(text) => {
            let words: Vec<&str> = text.split(' ').collect();
            for (position, word) in words.iter().enumerate() {
                let content =
                    if position == words.len() - 1 { (*word).to_owned() } else { format!("{word} ") };
                events.push(content_chunk(&content));
            }
            events.push(chunk(json!({}), Some("stop")));
        }
    }
    events.push(json!({
        "id": "standin-1", "object": "chat.completion.chunk", "created": CREATED, "model": MODEL,
        "choices": [], "usage": usage(prompt_tokens),
    }));
    events
}

fn event_text(events: &[Json]) -> String {
    let mut body = String::new();
    for event in events {
        body.push_str("data: ");
        body.push_str(&event.to_string());
        body.push_str("\n\n");
    }
    body
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        500 => "Internal Server Error",
        _ => "Not Found",
    }
}

fn write_all(mut stream: &TcpStream, bytes: &[u8]) -> bool {
    stream.write_all(bytes).and_then(|()| stream.flush()).is_ok()
}

/// A JSON reply with a length; the connection stays open for the next request.
fn write_json(stream: &TcpStream, status: u16, payload: &Json) -> bool {
    let body = payload.to_string();
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        reason(status),
        body.len()
    );
    write_all(stream, head.as_bytes()) && write_all(stream, body.as_bytes())
}

/// A whole event stream with a length, then the connection closes.
fn write_stream(stream: &TcpStream, reply: &Reply, prompt_tokens: i64) {
    write_events(stream, &stream_events(reply, prompt_tokens));
}

/// [`write_stream`] of the given events.
fn write_events(stream: &TcpStream, events: &[Json]) {
    let mut body = event_text(events);
    body.push_str("data: [DONE]\n\n");
    write_event_body(stream, &body);
}

/// A whole event stream's text with a length, then the connection closes.
fn write_event_body(stream: &TcpStream, body: &str) {
    let head = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\
         Connection: close\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let _ = write_all(stream, head.as_bytes()) && write_all(stream, body.as_bytes());
}

/// The head of an event stream of unknown length and its first events, as one chunk.
fn start_chunked_stream(stream: &TcpStream, events: &[Json]) {
    start_chunked_text(stream, &event_text(events));
}

/// [`start_chunked_stream`] for another wire's events.
fn start_wire_stream(stream: &TcpStream, events: &[wires::Event]) {
    start_chunked_text(stream, &wires::event_text(events));
}

/// The head of an event stream of unknown length and `text`, its first chunk.
fn start_chunked_text(stream: &TcpStream, text: &str) {
    let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\n\
                Connection: close\r\nTransfer-Encoding: chunked\r\n\r\n";
    let framed = format!("{:x}\r\n{text}\r\n", text.len());
    let _ = write_all(stream, head.as_bytes()) && write_all(stream, framed.as_bytes());
}

/// Ollama's native API, as the Ollama preset speaks it (D33): `/api/chat` answers as the
/// Chat Completions route does, in NDJSON lines, and takes `num_ctx`; `/api/ps` and `/api/show`
/// answer discovery.
///
/// - `[load-limit:<n>]` anywhere in a request's messages (put it in a campaign's name): every
///   request asking for a window above `n` fails as a model that does not fit in memory.
/// - A request whose measured prompt (`standin_usage: "measured"`) exceeds its `num_ctx` is
///   refused as Ollama refuses it with `truncate: false`.
mod native {
    use super::*;

    pub(super) fn respond(
        stream: &TcpStream,
        request: &Request,
        body: &Json,
        state: &State,
        path: &str,
    ) -> bool {
        if path.ends_with("/api/ps") {
            let loaded = *state.loaded_context.lock().expect("loaded lock");
            let models = loaded.map_or_else(Vec::new, |window| {
                vec![json!({"name": MODEL, "model": MODEL, "context_length": window, "size_vram": 1})]
            });
            return write_json(stream, 200, &json!({"models": models}));
        }
        if path.ends_with("/api/show") {
            return write_json(
                stream,
                200,
                &json!({"capabilities": ["completion", "tools"],
                        "model_info": {"standin.context_length": CONTEXT_LENGTH}}),
            );
        }
        if request.method != "POST" {
            return write_json(stream, 404, &json!({"error": "stand-in: unknown path"}));
        }
        let window = body.get("options").and_then(|options| options.get("num_ctx")).and_then(Json::as_i64);
        let messages = body.get("messages").map(Json::to_string).unwrap_or_default();
        if let (Some(limit), Some(window)) = (load_limit(&messages), window) {
            if window > limit {
                return write_json(
                    stream,
                    500,
                    &json!({"error": format!(
                        "model requires more system memory for a {window}-token context than is available (stand-in limit {limit})"
                    )}),
                );
            }
        }
        *state.loaded_context.lock().expect("loaded lock") = Some(window.unwrap_or(4096));
        let chat = chat_shaped(body);
        let streaming = body.get("stream").and_then(Json::as_bool).unwrap_or(true);
        let player = latest_player_message(&chat);
        match opening_script(&chat, state).unwrap_or_else(|| script(&player, state)) {
            Script::Hold => {
                hold(stream, state, false);
                false
            }
            Script::Fail => {
                // A partial line, then the connection lost mid-body, as on the other wires: the
                // stream fails after its first chunk, so it ends the turn rather than being
                // opened again.
                if streaming {
                    let partial = line(json!({"role": "assistant", "content": PARTIAL}), None);
                    let head =
                        "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\n\r\n";
                    let _ = write_all(stream, head.as_bytes())
                        && write_all(stream, format!("{partial}\n").as_bytes());
                }
                let _ = stream.shutdown(Shutdown::Both);
                false
            }
            Script::Late => {
                hold(stream, state, true) && answer(stream, &chat, &player, state, streaming, window)
            }
            Script::Answer => answer(stream, &chat, &player, state, streaming, window),
        }
    }

    fn load_limit(messages: &str) -> Option<i64> {
        static MARKER: OnceLock<Regex> = OnceLock::new();
        let marker = MARKER.get_or_init(|| Regex::new(r"\[load-limit:([0-9]+)\]").expect("static pattern"));
        marker.captures(messages).and_then(|captures| captures[1].parse().ok())
    }

    /// The request as Chat Completions writes it, so the stand-in plans the same reply: a call's
    /// arguments as text.
    fn chat_shaped(body: &Json) -> Json {
        let mut chat = body.clone();
        if let Some(messages) = chat.get_mut("messages").and_then(Json::as_array_mut) {
            for message in messages {
                for call in message.get_mut("tool_calls").and_then(Json::as_array_mut).into_iter().flatten() {
                    if let Some(function) = call.get_mut("function").and_then(Json::as_object_mut) {
                        if let Some(arguments) = function.get("arguments").filter(|value| !value.is_string())
                        {
                            let text = arguments.to_string();
                            function.insert("arguments".into(), Json::String(text));
                        }
                    }
                }
            }
        }
        chat
    }

    fn line(message: Json, done: Option<(&str, i64)>) -> Json {
        let mut line = json!({"model": MODEL, "created_at": "2023-11-14T22:13:20Z", "message": message,
                              "done": done.is_some()});
        if let Some((reason, prompt_tokens)) = done {
            line["done_reason"] = json!(reason);
            line["prompt_eval_count"] = json!(prompt_tokens);
            line["eval_count"] = json!(30);
        }
        line
    }

    fn answer(
        stream: &TcpStream,
        chat: &Json,
        player: &str,
        state: &State,
        streaming: bool,
        window: Option<i64>,
    ) -> bool {
        if !state.delay.is_zero() {
            std::thread::sleep(state.delay);
        }
        let measured =
            state.measured_usage.load(Ordering::SeqCst).then(|| (chat.to_string().len() as i64 + 3) / 4);
        let prompt_tokens = full_context(player, state).or(measured).unwrap_or(PROMPT_TOKENS);
        if let (Some(window), Some(tokens)) = (window, measured) {
            if tokens > window {
                let inner = json!({"error": {"code": 400, "type": "exceed_context_size_error",
                    "message": format!("request ({tokens} tokens) exceeds the available context size ({window} tokens), try increasing it"),
                    "n_prompt_tokens": tokens, "n_ctx": window}});
                return write_json(stream, 400, &json!({"error": inner.to_string()}));
            }
        }
        let lines: Vec<Json> = if think_only(player, state) {
            vec![
                line(
                    json!({"role": "assistant", "content": "", "thinking": "The player wants the gate."}),
                    None,
                ),
                line(json!({"role": "assistant", "content": ""}), Some(("length", prompt_tokens))),
            ]
        } else {
            match plan_reply(chat, player, state.narration) {
                Reply::ToolCall { tool, arguments, id } => {
                    let arguments: Json = serde_json::from_str(&arguments).unwrap_or_else(|_| json!({}));
                    vec![
                        line(
                            json!({"role": "assistant", "content": "", "tool_calls": [
                                {"id": id, "function": {"index": 0, "name": tool, "arguments": arguments}}]}),
                            None,
                        ),
                        line(json!({"role": "assistant", "content": ""}), Some(("stop", prompt_tokens))),
                    ]
                }
                Reply::Text(text) => {
                    let words: Vec<&str> = text.split(' ').collect();
                    let mut lines: Vec<Json> = words
                        .iter()
                        .enumerate()
                        .map(|(position, word)| {
                            let piece = if position == words.len() - 1 {
                                (*word).to_owned()
                            } else {
                                format!("{word} ")
                            };
                            line(json!({"role": "assistant", "content": piece}), None)
                        })
                        .collect();
                    lines.push(line(
                        json!({"role": "assistant", "content": ""}),
                        Some(("stop", prompt_tokens)),
                    ));
                    lines
                }
            }
        };
        if !streaming {
            // One object: the whole reply in the final line's place.
            let mut whole = lines.last().cloned().unwrap_or(Json::Null);
            let content: String =
                lines.iter().filter_map(|line| line["message"]["content"].as_str()).collect();
            whole["message"]["content"] = json!(content);
            if let Some(calls) = lines.iter().find_map(|line| line["message"].get("tool_calls").cloned()) {
                whole["message"]["tool_calls"] = calls;
            }
            return write_json(stream, 200, &whole);
        }
        let mut body = String::new();
        for line in &lines {
            body.push_str(&line.to_string());
            body.push('\n');
        }
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson\r\nConnection: close\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let _ = write_all(stream, head.as_bytes()) && write_all(stream, body.as_bytes());
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One non-streaming completion request, answered: how long its first byte took.
    fn completion_time(standin: &Standin) -> Duration {
        let address = standin.url.trim_start_matches("http://").trim_end_matches("/v1").to_owned();
        let crlf: String = [char::from(13), char::from(10)].iter().collect();
        let body = r#"{"model":"standin-narrator","messages":[{"role":"user","content":"Hello"}]}"#;
        let lines = [
            "POST /v1/chat/completions HTTP/1.1".to_owned(),
            format!("Host: {address}"),
            format!("Authorization: Bearer {KEY}"),
            "Content-Type: application/json".to_owned(),
            format!("Content-Length: {}", body.len()),
            "Connection: close".to_owned(),
            String::new(),
            body.to_owned(),
        ];
        let started = Instant::now();
        let mut stream = TcpStream::connect(&address).unwrap();
        stream.write_all(lines.join(&crlf).as_bytes()).unwrap();
        // No further request: the stand-in reads the end and closes the connection after answering.
        stream.shutdown(Shutdown::Write).unwrap();
        let mut first = [0u8; 1];
        stream.read_exact(&mut first).unwrap();
        let elapsed = started.elapsed();
        let mut rest = Vec::new();
        let _ = stream.read_to_end(&mut rest);
        assert!(String::from_utf8_lossy(&rest).contains("200 OK"), "the completion was answered");
        elapsed
    }

    #[test]
    fn a_delay_holds_each_answer_before_its_first_byte() {
        let delayed = Standin::start(Narration::Fixed, Duration::from_millis(300)).unwrap();
        assert!(completion_time(&delayed) >= Duration::from_millis(300));
        assert!(completion_time(&delayed) >= Duration::from_millis(300));
        delayed.finish();
        let immediate = Standin::start(Narration::Fixed, Duration::ZERO).unwrap();
        completion_time(&immediate);
        immediate.finish();
    }

    fn state(narration: Narration) -> State {
        State {
            narration,
            measured_usage: AtomicBool::new(false),
            delay: Duration::ZERO,
            requests: Mutex::new(Vec::new()),
            failed: Mutex::new(HashSet::new()),
            holds: Mutex::new(Holds::default()),
            changed: Condvar::new(),
            closing: AtomicBool::new(false),
            connections: Mutex::new(Vec::new()),
            loaded_context: Mutex::new(None),
        }
    }

    #[test]
    fn offers_a_campaign_file_call_only_before_the_tool_result() {
        let offered = json!({"tools": [{"function": {"name": "sylvia_update_campaign_file"}}],
                             "messages": [{"role": "user"}]});
        assert!(
            matches!(plan_reply(&offered, "", Narration::Fixed), Reply::ToolCall { tool, .. } if tool == "sylvia_update_campaign_file")
        );
        let after = json!({"tools": [{"function": {"name": "update_campaign_file"}}],
                           "messages": [{"role": "tool"}]});
        assert!(matches!(plan_reply(&after, "", Narration::Fixed), Reply::Text(text) if text == TURN_REPLY));
        assert!(
            matches!(plan_reply(&json!({"messages": []}), "", Narration::Fixed), Reply::Text(text) if text == NARRATION)
        );
    }

    fn call_reply(request: &Json, player: &str) -> Option<(String, String, String)> {
        match plan_reply(request, player, Narration::Journey) {
            Reply::ToolCall { tool, arguments, id } => Some((tool, arguments, id)),
            Reply::Text(_) => None,
        }
    }

    #[test]
    fn call_markers_match_exact_and_suffix_names_in_request_order() {
        let tools = json!([
            {"function": {"name": "tool_aaa_skill_check"}},
            {"function": {"name": "skill_check"}},
            {"function": {"name": "tool_bbb_update_campaign_file"}},
        ]);
        let player = "I search [call:skill_check {\"skill\": \"perception\",  \"dc\":12}] the room.";
        let request = json!({"tools": tools, "messages": [{"role": "user", "content": player}]});
        // The first offered match, with the arguments exactly as written.
        assert_eq!(
            call_reply(&request, player),
            Some((
                "tool_aaa_skill_check".into(),
                "{\"skill\": \"perception\",  \"dc\":12}".into(),
                "standin-mechanic-1".into()
            ))
        );
        let exact = json!({"tools": [{"function": {"name": "skill_check"}}], "messages": [{"role": "user", "content": player}]});
        assert_eq!(call_reply(&exact, player).map(|reply| reply.0), Some("skill_check".into()));
        // No offered match: today's reply (here the Campaign File update).
        let other = "[call:attack {}] go";
        let unmatched = json!({"tools": tools, "messages": [{"role": "user", "content": other}]});
        assert_eq!(call_reply(&unmatched, other).map(|reply| reply.2), Some("standin-call-1".into()));
    }

    #[test]
    fn file_as_text_writes_the_campaign_file_call_as_json_text() {
        let player = "I wait. [file-as-text]";
        let tools = json!([{"function": {"name": "tool_x_update_campaign_file"}}]);
        let request = json!({"tools": tools, "messages": [{"role": "user", "content": player}]});
        let Reply::Text(text) = plan_reply(&request, player, Narration::Journey) else {
            panic!("the update is written as text")
        };
        let written: Json = serde_json::from_str(&text).unwrap();
        assert_eq!(written["name"], json!("tool_x_update_campaign_file"));
        assert_eq!(
            written["arguments"]["revised_player_facing_response"][0]["text"],
            json!("The Game Master answers: I wait.")
        );
    }

    #[test]
    fn call_markers_run_in_order_then_fall_back() {
        let player = "[call:first {\"a\":1}] then [call:second [1, 2]] done";
        let tools = json!([
            {"function": {"name": "tool_x_first"}}, {"function": {"name": "tool_x_second"}},
            {"function": {"name": "tool_x_update_campaign_file"}},
        ]);
        let mut messages = vec![json!({"role": "user", "content": player})];
        let request = |messages: &Vec<Json>| json!({"tools": tools, "messages": messages});
        let first = call_reply(&request(&messages), player).unwrap();
        assert_eq!(
            (first.0.as_str(), first.1.as_str(), first.2.as_str()),
            ("tool_x_first", "{\"a\":1}", "standin-mechanic-1")
        );
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": first.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": first.2, "content": "{}"}));
        let second = call_reply(&request(&messages), player).unwrap();
        assert_eq!(
            (second.0.as_str(), second.1.as_str(), second.2.as_str()),
            ("tool_x_second", "[1, 2]", "standin-mechanic-2")
        );
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": second.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": second.2, "content": "{}"}));
        // After the last marker's result: the Campaign File update, then the narration.
        let update = call_reply(&request(&messages), player).unwrap();
        assert_eq!((update.0.as_str(), update.2.as_str()), ("tool_x_update_campaign_file", "standin-call-1"));
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": update.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": update.2, "content": "{}"}));
        assert_eq!(call_reply(&request(&messages), player), None);
    }

    #[test]
    fn an_unlisted_mechanic_is_called_through_the_loader() {
        let player = "[call:attack {\"target\": \"wolf-1\"}] then [call:dodge {}] done";
        let tools = json!([
            {"function": {"name": "read_tool_arguments"}}, {"function": {"name": "call_mechanic"}},
            {"function": {"name": "tool_x_dodge"}},
            {"function": {"name": "tool_x_update_campaign_file"}},
        ]);
        let mut messages = vec![json!({"role": "user", "content": player})];
        let request = |messages: &Vec<Json>| json!({"tools": tools, "messages": messages});
        let loaded = call_reply(&request(&messages), player).unwrap();
        assert_eq!(loaded.0, "call_mechanic");
        assert_eq!(
            serde_json::from_str::<Json>(&loaded.1).unwrap(),
            json!({"name": "attack", "arguments": {"target": "wolf-1"}})
        );
        assert_eq!(loaded.2, "standin-mechanic-loaded-1");
        // Refused only to hand back the definition: the same call again, as the refusal asks.
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": loaded.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": loaded.2,
                             "content": "{\"code\":\"mechanic_arguments_unread\",\"mechanic_definition\":\"attack\"}"}));
        let again = call_reply(&request(&messages), player).unwrap();
        assert_eq!(
            (again.0.as_str(), again.1.as_str(), again.2.as_str()),
            ("call_mechanic", loaded.1.as_str(), "standin-mechanic-loaded-2")
        );
        // Run: the next marker, whose tool is listed, is called directly.
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": again.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": again.2, "content": "{\"status\":\"ok\"}"}));
        let direct = call_reply(&request(&messages), player).unwrap();
        assert_eq!((direct.0.as_str(), direct.2.as_str()), ("tool_x_dodge", "standin-mechanic-3"));
        // A mechanic the definitions list to be read first is read, then called; the read does
        // not use up the marker.
        let listed = "[call:grapple {\"target\": \"wolf-1\"}] done";
        let mut messages = vec![
            json!({"role": "user", "content": "SYLVIA_GM_LOADED_DEFINITIONS\n## grapple (read its arguments first)\nGrab."}),
            json!({"role": "user", "content": listed}),
        ];
        let read = call_reply(&request(&messages), listed).unwrap();
        assert_eq!((read.0.as_str(), read.2.as_str()), ("read_tool_arguments", "standin-mechanic-read-1"));
        assert_eq!(serde_json::from_str::<Json>(&read.1).unwrap(), json!({"tool": "grapple"}));
        messages.push(json!({"role": "assistant", "tool_calls": [{"id": read.2}]}));
        messages.push(json!({"role": "tool", "tool_call_id": read.2,
                             "content": "{\"status\":\"ok\",\"mechanic_definition\":\"grapple\"}"}));
        let call = call_reply(&request(&messages), listed).unwrap();
        assert_eq!((call.0.as_str(), call.2.as_str()), ("call_mechanic", "standin-mechanic-loaded-2"));
        // Not usable now by the latest callable-tools record: no loaded call (the Campaign File
        // update instead).
        let record = "SYLVIA_GM_CALLABLE_TOOLS (application control): mechanics you can use now with call_mechanic: dodge, grapple. Any other call is refused.";
        let blocked = json!({"tools": tools, "messages": [{"role": "user", "content": record}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&blocked, player).map(|reply| reply.2), Some("standin-call-1".into()));
        let open = json!({"tools": tools, "messages": [{"role": "user", "content": record.replace("dodge", "attack")}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&open, player).map(|reply| reply.0), Some("call_mechanic".into()));
        // A change record (#968) applies on top of the record before it.
        let added = "SYLVIA_GM_CALLABLE_TOOLS (application control, not player speech; a change to the previous record with this label, which otherwise still applies): now also callable: attack.";
        let changed = json!({"tools": tools, "messages": [{"role": "user", "content": record}, {"role": "user", "content": added}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&changed, player).map(|reply| reply.0), Some("call_mechanic".into()));
        let open_record = record.replace("dodge", "attack");
        let removed = added.replace("now also callable: attack.", "No longer callable: attack.");
        let withdrawn = json!({"tools": tools, "messages": [{"role": "user", "content": open_record}, {"role": "user", "content": removed}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&withdrawn, player).map(|reply| reply.2), Some("standin-call-1".into()));
        // Added by one change and withdrawn by the next: not callable.
        let both = json!({"tools": tools, "messages": [{"role": "user", "content": record}, {"role": "user", "content": added}, {"role": "user", "content": removed}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&both, player).map(|reply| reply.2), Some("standin-call-1".into()));
        // A later change that names other tools leaves an earlier change's name as it was.
        let other = added.replace("now also callable: attack.", "No longer callable: hide.");
        let kept = json!({"tools": tools, "messages": [{"role": "user", "content": record}, {"role": "user", "content": added}, {"role": "user", "content": other}, {"role": "user", "content": player}]});
        assert_eq!(call_reply(&kept, player).map(|reply| reply.0), Some("call_mechanic".into()));
        // A listed tool the record forbids is not called: here no tool at all, so the narration.
        let none = "SYLVIA_GM_CALLABLE_TOOLS (application control): no tool can be called at this step. Reply without a tool call; a tool call now is refused.";
        let quiet = json!({"tools": tools, "messages": [{"role": "user", "content": none}, {"role": "user", "content": "[call:dodge {}] wait"}]});
        assert_eq!(call_reply(&quiet, "[call:dodge {}] wait"), None);
        let except = "SYLVIA_GM_CALLABLE_TOOLS (application control): at this step every listed tool can be called except: tool_x_dodge. A call to one of those is refused.";
        let held = json!({"tools": tools, "messages": [{"role": "user", "content": except}, {"role": "user", "content": "[call:dodge {}] wait"}]});
        assert_eq!(
            call_reply(&held, "[call:dodge {}] wait").map(|reply| reply.0),
            Some("tool_x_update_campaign_file".into())
        );
        // Without the loader an unlisted marker falls back as before.
        let bare = json!({"tools": [{"function": {"name": "tool_x_update_campaign_file"}}],
                          "messages": [{"role": "user", "content": player}]});
        assert_eq!(call_reply(&bare, player).map(|reply| reply.2), Some("standin-call-1".into()));
    }

    #[test]
    fn call_anyway_calls_where_no_tool_can_be_called_until_refused() {
        let none = "SYLVIA_GM_CALLABLE_TOOLS (application control): no tool can be called at this step. Reply without a tool call; a tool call now is refused.";
        let tools = json!([{"function": {"name": "update_campaign_file"}}]);
        let named = |marker: &str| json!({"role": "system", "content": format!("# Storm Courier {marker}")});
        let ask = |marker: &str, tail: Vec<Json>| {
            let mut messages = vec![named(marker), json!({"role": "user", "content": none})];
            messages.extend(tail);
            json!({"tools": tools, "messages": messages})
        };
        let called =
            |request: &Json| matches!(file_reply(request, "", Narration::Fixed), Reply::ToolCall { .. });
        // Without the marker the record is obeyed; with it the tool is called anyway, once.
        assert!(!called(&ask("", vec![])));
        assert!(called(&ask(CALL_ANYWAY, vec![])));
        let refused = vec![
            json!({"role": "assistant", "content": null, "tool_calls": [{"id": CAMPAIGN_FILE_CALL, "type": "function", "function": {"name": "update_campaign_file", "arguments": "{}"}}]}),
            json!({"role": "tool", "tool_call_id": CAMPAIGN_FILE_CALL, "content": "{\"code\":\"no_tool_callable\"}"}),
        ];
        assert!(!called(&ask(CALL_ANYWAY, refused.clone())));
        // `[call-always]` calls again after the refusal.
        assert!(called(&ask(CALL_ALWAYS, refused)));
        // Where a tool can be called the marker changes nothing.
        let open = json!({"tools": tools, "messages": [named(CALL_ANYWAY), {"role": "user", "content": "SYLVIA_GM_CALLABLE_TOOLS (application control): every tool listed in this request can be called at this step."}]});
        assert!(called(&open));
    }

    #[test]
    fn call_markers_leave_the_echoed_narration() {
        assert_eq!(
            journey_reply("I swing [call:attack {\"target\": \"wolf-1\"}] at the wolf."),
            "The Game Master answers: I swing  at the wolf."
        );
        assert_eq!(
            without_call_markers("[call:bad no json] and [call: {}] stay"),
            "[call:bad no json] and [call: {}] stay"
        );
        assert!(call_markers("[call:x {\"a\": \"]\"}]")
            .first()
            .is_some_and(|marker| marker.arguments == "{\"a\": \"]\"}"));
    }

    #[test]
    fn call_text_markers_send_their_string_as_the_arguments() {
        let markers = call_markers(r#"Roll [call-text:roll "{\"dice\": tru"] then [call:roll {"dice": 1}]."#);
        let found: Vec<(&str, &str)> =
            markers.iter().map(|marker| (marker.suffix.as_str(), marker.arguments.as_str())).collect();
        assert_eq!(found, [("roll", "{\"dice\": tru"), ("roll", "{\"dice\": 1}")]);
        assert_eq!(
            journey_reply(r#"Roll [call-text:roll "{\"dice\": tru"]."#),
            "The Game Master answers: Roll ."
        );
        // Only a JSON string is a call-text marker's arguments; other prefixes are plain text.
        assert_eq!(
            without_call_markers("[call-text:roll {}] [calls:x {}] stay"),
            "[call-text:roll {}] [calls:x {}] stay"
        );
    }

    #[test]
    fn stream_ends_with_usage() {
        let events = stream_events(&Reply::Text(NARRATION.into()), PROMPT_TOKENS);
        assert_eq!(events.last().unwrap()["usage"]["total_tokens"], 40);
        let text: String =
            events.iter().filter_map(|event| event["choices"][0]["delta"]["content"].as_str()).collect();
        assert_eq!(text, NARRATION);
    }

    #[test]
    fn the_player_message_skips_sealed_host_records() {
        let request = json!({"messages": [
            {"role": "user", "content": "[fail] I open the door."},
            {"role": "assistant", "content": "..."},
            {"role": "user", "content": "[host-seal 0123456789ab] Campaign state"},
        ]});
        assert_eq!(latest_player_message(&request), "[fail] I open the door.");
        assert_eq!(latest_player_message(&json!({})), "");
    }

    #[test]
    fn journey_replies_echo_the_message_without_markers() {
        assert_eq!(
            journey_reply(" [hold] I listen at the door.\x1c"),
            "The Game Master answers: I listen at the door."
        );
        let offered = json!({"tools": [{"function": {"name": "update_campaign_file"}}], "messages": []});
        let Reply::ToolCall { arguments, .. } = plan_reply(&offered, "[late] I wait.", Narration::Journey)
        else {
            panic!("a tool call is offered");
        };
        assert_eq!(
            arguments,
            "{\"state_change\": \"unchanged\", \"state_change_summary\": \"No durable state changes.\", \
             \"revised_player_facing_response\": [{\"kind\": \"narration\", \"text\": \"The Game Master answers: I wait.\"}]}"
        );
    }

    #[test]
    fn markers_pick_the_script_and_fail_only_once() {
        let state = state(Narration::Journey);
        assert!(matches!(script("[hold] wait", &state), Script::Hold));
        assert!(matches!(script("[fail] go", &state), Script::Fail));
        assert!(matches!(script("[fail] go", &state), Script::Answer));
        assert!(matches!(script("[late] go", &state), Script::Late));
        // `[fail-opening]` anywhere in the messages fails the first such request only.
        let opening = json!({"messages": [
            {"role": "system", "content": "# Storm Courier [fail-opening]"},
            {"role": "user", "content": "Ready to Begin"},
        ]});
        assert!(matches!(opening_script(&opening, &state), Some(Script::Fail)));
        assert!(opening_script(&opening, &state).is_none());
        assert!(opening_script(&json!({"messages": [{"role": "user", "content": "go"}]}), &state).is_none());
        assert!(matches!(script("go", &state), Script::Answer));
    }

    #[test]
    fn records_headers_without_the_credential_and_names_the_body_encoding() {
        let request = Request {
            method: "POST".into(),
            path: "/v1/chat/completions".into(),
            headers: vec![
                ("Host".into(), "127.0.0.1:1".into()),
                ("Authorization".into(), "Bearer standin-key".into()),
            ],
            body: b"{\"stream\":true,\"model\":\"m\"}".to_vec(),
        };
        let recorded = record(&request, true);
        assert_eq!(recorded["headers"], json!([["Host", "127.0.0.1:1"], ["Authorization", null]]));
        assert_eq!(recorded["body_encoding"], "wire");
        assert!(!recorded.to_string().contains("standin-key"));
    }

    fn send(url: &str, path: &str, body: &str) -> TcpStream {
        let address = url.trim_start_matches("http://").trim_end_matches("/v1");
        let mut stream = TcpStream::connect(address).unwrap();
        write!(
            stream,
            "POST /v1{path} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {KEY}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        stream
    }

    fn chat(text: &str) -> String {
        json!({"stream": true, "messages": [{"role": "user", "content": text}]}).to_string()
    }

    #[test]
    fn hold_streams_a_partial_chunk_until_the_owner_closes() {
        let standin = Standin::start(Narration::Journey, Duration::ZERO).unwrap();
        let mut held = send(&standin.url, "/chat/completions", &chat("[hold] I listen."));
        standin.wait_held(Duration::from_secs(10)).unwrap();
        let mut head = vec![0u8; 512];
        let read = held.read(&mut head).unwrap();
        let text = String::from_utf8_lossy(&head[..read]).into_owned();
        assert!(text.contains("Transfer-Encoding: chunked"), "{text}");
        drop(held);
        let mut answered = send(&standin.url, "/chat/completions", &chat("[late] I wait."));
        standin.wait_held(Duration::from_secs(10)).unwrap();
        standin.release();
        let mut reply = String::new();
        answered.read_to_string(&mut reply).unwrap();
        assert!(reply.contains("data: [DONE]"));
        assert!(reply.contains("wait.") && !reply.contains("[late]"), "{reply}");
        let requests = standin.finish();
        assert_eq!(requests.len(), 2);
    }

    #[test]
    fn fail_drops_the_connection_once_then_answers() {
        let standin = Standin::start(Narration::Journey, Duration::ZERO).unwrap();
        let mut failed = send(&standin.url, "/chat/completions", &chat("[fail] I open the door."));
        let mut reply = Vec::new();
        let _ = failed.read_to_end(&mut reply);
        let reply = String::from_utf8_lossy(&reply).into_owned();
        assert!(reply.contains(PARTIAL) && !reply.contains("0\r\n\r\n"), "{reply}");
        let mut retried = send(&standin.url, "/chat/completions", &chat("[fail] I open the door."));
        let mut reply = String::new();
        retried.read_to_string(&mut reply).unwrap();
        assert!(reply.contains("door.") && reply.contains("data: [DONE]"), "{reply}");
        standin.finish();
    }
}
