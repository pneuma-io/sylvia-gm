//! A stand-in model service for installed-application checks: no real model and no cost.
//!
//!     cargo xtask standin --key KEY [--port 8790] [--log requests.jsonl]
//!
//! It speaks enough of the OpenAI-compatible chat API for Sylvia to connect, list one model and
//! complete Game Master turns, character chat replies and other requests, all with fixed text:
//!
//! - `GET /v1/models` lists one model with a context size. Without a context size Sylvia
//!   assumes a small model and stops a full turn before sending it.
//! - `POST /v1/chat/completions` answers streaming or not. When the request offers Sylvia's
//!   Campaign File tool (named `update_campaign_file` or ending in `_update_campaign_file`) and
//!   the last message is not a tool result, the reply calls that tool with an "unchanged"
//!   assessment and the player-facing narration, which is how a Game Master player turn ends.
//!   Otherwise the reply is plain narration: the opening request and character chat carry no
//!   tools, and a request that follows a tool result only needs prose.
//!
//! Every request must carry the expected API key, so a passing turn also shows the saved key
//! reached the service. Each request is logged as one JSON line (method, path, whether the key
//! matched, how many tools were offered, which reply was sent) without any message content.
//! `sylvia-compare`'s stand-in answers the same way and also records whole requests.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use sylvia_base::json::{self, Dump};

pub(crate) const MODEL: &str = "standin-narrator";
/// Sylvia sends a request only if its estimated size, plus the reply reserve, fits the context.
/// A player turn offers about a hundred tools (about 300 KB of request), so the stand-in reports
/// a context far larger than any real request.
const CONTEXT_LENGTH: u64 = 4_000_000;
/// Fixed texts. The installed check looks for these on the page, so each kind of reply is
/// recognisable: the opening and character chat use NARRATION, a player turn uses TURN_REPLY.
pub(crate) const NARRATION: &str = "The stand-in narrator answers. A lantern sways over the crossroads inn as you arrive, and the keeper waves you toward the fire. What do you do?";
pub(crate) const TURN_REPLY: &str = "The stand-in narrator resolves your action. The keeper nods, pours a cup of tea and slides it across the table. What do you do next?";
const CAMPAIGN_FILE_TOOL: &str = "update_campaign_file";
const MAX_BODY: usize = 64 * 1024 * 1024;

/// The planned answer to one chat request.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Reply {
    ToolCall { tool: String, arguments: String },
    Text(String),
}

impl Reply {
    fn kind(&self) -> &'static str {
        match self {
            Reply::ToolCall { .. } => "tool_call",
            Reply::Text(_) => "text",
        }
    }
}

/// The offered Campaign File tool's wire name, or None when it is not offered.
pub(crate) fn campaign_file_tool_name(request: &Value) -> Option<String> {
    request["tools"].as_array()?.iter().find_map(|tool| {
        let name = tool["function"]["name"].as_str()?;
        (name == CAMPAIGN_FILE_TOOL || name.ends_with(&format!("_{CAMPAIGN_FILE_TOOL}")))
            .then(|| name.to_owned())
    })
}

fn last_message_is_tool_result(request: &Value) -> bool {
    request["messages"]
        .as_array()
        .and_then(|messages| messages.last())
        .is_some_and(|last| last["role"] == "tool")
}

/// Decide the reply for one chat request: a Campaign File tool call or plain narration.
pub(crate) fn plan_reply(request: &Value) -> Reply {
    let tool = campaign_file_tool_name(request);
    if let Some(tool) = &tool {
        if !last_message_is_tool_result(request) {
            let arguments = json!({
                "state_change": "unchanged",
                "state_change_summary": "The stand-in reply changes no durable campaign truth.",
                "revised_player_facing_response": [{"kind": "narration", "text": TURN_REPLY}],
            });
            return Reply::ToolCall { tool: tool.clone(), arguments: json::dumps(&arguments, Dump::DEFAULT) };
        }
    }
    Reply::Text(if tool.is_some() { TURN_REPLY } else { NARRATION }.to_owned())
}

fn usage() -> Value {
    json!({"prompt_tokens": 10, "completion_tokens": 30, "total_tokens": 40})
}

/// A non-streaming chat completion for a planned reply.
pub(crate) fn completion_body(reply: &Reply, created: u64) -> Value {
    let (message, finish) = match reply {
        Reply::ToolCall { tool, arguments } => (
            json!({
                "role": "assistant",
                "content": null,
                "tool_calls": [{
                    "id": "standin-call-1",
                    "type": "function",
                    "function": {"name": tool, "arguments": arguments},
                }],
            }),
            "tool_calls",
        ),
        Reply::Text(text) => (json!({"role": "assistant", "content": text}), "stop"),
    };
    json!({
        "id": "standin-1", "object": "chat.completion", "created": created, "model": MODEL,
        "choices": [{"index": 0, "finish_reason": finish, "message": message}],
        "usage": usage(),
    })
}

/// The chunks of a streaming chat completion for a planned reply.
pub(crate) fn stream_events(reply: &Reply, created: u64) -> Vec<Value> {
    let chunk = |delta: Value, finish: Option<&str>| {
        json!({
            "id": "standin-1", "object": "chat.completion.chunk", "created": created, "model": MODEL,
            "choices": [{"index": 0, "delta": delta, "finish_reason": finish}],
        })
    };
    let mut events = vec![chunk(json!({"role": "assistant", "content": ""}), None)];
    match reply {
        Reply::ToolCall { tool, arguments } => {
            events.push(chunk(
                json!({"tool_calls": [{
                    "index": 0, "id": "standin-call-1", "type": "function",
                    "function": {"name": tool, "arguments": ""},
                }]}),
                None,
            ));
            let characters: Vec<char> = arguments.chars().collect();
            for piece in characters.chunks(64) {
                let text: String = piece.iter().collect();
                events.push(chunk(
                    json!({"tool_calls": [{"index": 0, "function": {"arguments": text}}]}),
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
                events.push(chunk(json!({"content": content}), None));
            }
            events.push(chunk(json!({}), Some("stop")));
        }
    }
    events.push(json!({
        "id": "standin-1", "object": "chat.completion.chunk", "created": created, "model": MODEL,
        "choices": [], "usage": usage(),
    }));
    events
}

struct Service {
    key: String,
    log: Option<Mutex<std::fs::File>>,
}

impl Service {
    fn record(&self, method: &str, path: &str, facts: Value) {
        let Some(log) = &self.log else { return };
        let seconds = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let mut entry = json!({
            "time": format!("{:02}:{:02}:{:02}", seconds / 3600 % 24, seconds / 60 % 60, seconds % 60),
            "method": method,
            "path": path,
        });
        for (name, value) in facts.as_object().into_iter().flatten() {
            entry[name] = value.clone();
        }
        if let Ok(mut file) = log.lock() {
            let _ = writeln!(file, "{}", json::dumps(&entry, Dump::DEFAULT));
        }
    }
}

struct Request {
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Request {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }
}

fn read_request(reader: &mut BufReader<TcpStream>) -> Option<Request> {
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let path = parts.next()?.to_owned();
    let mut headers = Vec::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).ok()? == 0 {
            return None;
        }
        let header = header.trim_end();
        if header.is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    let mut request = Request { method, path, headers, body: Vec::new() };
    let length: usize = request.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    if length > MAX_BODY {
        return None;
    }
    request.body = vec![0; length];
    reader.read_exact(&mut request.body).ok()?;
    Some(request)
}

fn send_json(stream: &mut TcpStream, status: u16, payload: &Value) -> std::io::Result<()> {
    let body = json::dumps(payload, Dump::DEFAULT).into_bytes();
    let reason = match status {
        200 => "OK",
        401 => "Unauthorized",
        _ => "Not Found",
    };
    write!(
        stream,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    )?;
    stream.write_all(&body)?;
    stream.flush()
}

/// Answers one connection's requests until it closes or a stream ends it.
fn serve(service: &Service, stream: TcpStream) -> std::io::Result<()> {
    let mut writer = stream.try_clone()?;
    let mut reader = BufReader::new(stream);
    while let Some(request) = read_request(&mut reader) {
        let ok = request.header("Authorization") == Some(&format!("Bearer {}", service.key));
        let denied = json!({"error": {"message": "stand-in: wrong or missing API key"}});
        let unknown = json!({"error": {"message": "stand-in: unknown path"}});
        if request.method == "GET" {
            service.record("GET", &request.path, json!({"key_matched": ok}));
            if !ok {
                send_json(&mut writer, 401, &denied)?;
            } else if request.path.trim_end_matches('/').ends_with("/models") {
                let models = json!({"object": "list", "data": [
                    {"id": MODEL, "object": "model", "context_length": CONTEXT_LENGTH},
                ]});
                send_json(&mut writer, 200, &models)?;
            } else {
                send_json(&mut writer, 404, &unknown)?;
            }
            continue;
        }
        let parsed: Value =
            serde_json::from_slice(if request.body.is_empty() { b"{}" } else { &request.body })
                .ok()
                .filter(Value::is_object)
                .unwrap_or_else(|| json!({}));
        let known = request.path.trim_end_matches('/').ends_with("/chat/completions");
        let reply = (ok && known).then(|| plan_reply(&parsed));
        service.record(
            &request.method,
            &request.path,
            json!({
                "key_matched": ok,
                "stream": parsed["stream"].as_bool().unwrap_or(false),
                "tools": parsed["tools"].as_array().map_or(0, Vec::len),
                "messages": parsed["messages"].as_array().map_or(0, Vec::len),
                "bytes": request.body.len(),
                "reply": reply.as_ref().map(Reply::kind),
            }),
        );
        let Some(reply) = reply else {
            send_json(&mut writer, if ok { 404 } else { 401 }, if ok { &unknown } else { &denied })?;
            continue;
        };
        let created = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        if parsed["stream"].as_bool() != Some(true) {
            send_json(&mut writer, 200, &completion_body(&reply, created))?;
            continue;
        }
        writer.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n",
        )?;
        for event in stream_events(&reply, created) {
            writer.write_all(format!("data: {}\n\n", json::dumps(&event, Dump::DEFAULT)).as_bytes())?;
            writer.flush()?;
        }
        writer.write_all(b"data: [DONE]\n\n")?;
        writer.flush()?;
        return Ok(());
    }
    Ok(())
}

/// Serves on 127.0.0.1:`port` until the process ends.
pub(crate) fn run(port: u16, key: &str, log: Option<PathBuf>) -> std::io::Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    let log = match log {
        Some(path) => Some(Mutex::new(std::fs::OpenOptions::new().create(true).append(true).open(path)?)),
        None => None,
    };
    let service = Arc::new(Service { key: key.to_owned(), log });
    println!(
        "stand-in model endpoint on http://127.0.0.1:{}/v1 (model {MODEL})",
        listener.local_addr()?.port()
    );
    for stream in listener.incoming().flatten() {
        let service = Arc::clone(&service);
        std::thread::spawn(move || {
            let _ = serve(&service, stream);
        });
    }
    Ok(())
}

pub(crate) fn main(arguments: &[String]) -> i32 {
    let (mut port, mut key, mut log) = (8790u16, None, None);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--port" => port = iter.next().and_then(|v| v.parse().ok()).unwrap_or(0),
            "--key" => key = iter.next().cloned(),
            "--log" => log = iter.next().filter(|v| !v.is_empty()).map(PathBuf::from),
            _ => key = None,
        }
    }
    let Some(key) = key else {
        eprintln!("usage: cargo xtask standin --key KEY [--port N] [--log FILE]");
        return 2;
    };
    match run(port, &key, log) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("stand-in: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(port: u16, method: &str, path: &str, key: &str, body: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {key}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut text = String::new();
        let mut reader = BufReader::new(stream);
        let mut head = String::new();
        loop {
            head.clear();
            if reader.read_line(&mut head).unwrap() == 0 || head == "\r\n" {
                break;
            }
            text.push_str(&head);
        }
        let mut rest = String::new();
        if text.contains("text/event-stream") {
            reader.read_to_string(&mut rest).unwrap();
        } else {
            let length: usize = text
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|v| v.trim().parse().ok())
                .unwrap_or(0);
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            rest = String::from_utf8(body).unwrap();
        }
        text + "\n" + &rest
    }

    #[test]
    fn replies_follow_the_offered_tools() {
        let tools = json!({"tools": [{"function": {"name": "sylvia_update_campaign_file"}}], "messages": [{"role": "user"}]});
        let Reply::ToolCall { tool, arguments } = plan_reply(&tools) else { panic!("expected a tool call") };
        assert_eq!(tool, "sylvia_update_campaign_file");
        assert!(arguments.starts_with("{\"state_change\": \"unchanged\", "));
        let after = json!({"tools": tools["tools"], "messages": [{"role": "tool"}]});
        assert_eq!(plan_reply(&after), Reply::Text(TURN_REPLY.into()));
        assert_eq!(plan_reply(&json!({})), Reply::Text(NARRATION.into()));
    }

    #[test]
    fn the_service_lists_its_model_streams_and_logs_without_content() {
        let work = crate::util::TempDir::new("xtask-standin-").unwrap();
        let log = work.path().join("requests.jsonl");
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        let log_path = log.clone();
        std::thread::spawn(move || run(port, "k", Some(log_path)));
        let started = std::time::Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_err() && started.elapsed().as_secs() < 10 {
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(request(port, "GET", "/v1/models", "k", "").contains("\"context_length\": 4000000"));
        assert!(request(port, "GET", "/v1/models", "wrong", "").contains("401"));
        let streamed = request(
            port,
            "POST",
            "/v1/chat/completions",
            "k",
            r#"{"stream": true, "messages": [{"role": "user", "content": "secret words"}]}"#,
        );
        assert!(streamed.contains("data: [DONE]") && streamed.contains("\"content\": \"stand-in \""));
        let plain = request(port, "POST", "/v1/chat/completions", "k", "{}");
        assert!(plain.contains("\"finish_reason\": \"stop\""));
        let rows: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[1]["key_matched"], false);
        assert_eq!(rows[2]["reply"], "text");
        assert_eq!(rows[2]["messages"], 1);
        assert!(!std::fs::read_to_string(&log).unwrap().contains("secret"));
    }
}
