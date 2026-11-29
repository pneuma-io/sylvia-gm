//! Compare the Builder's `web_search` (`sylvia_agent::builder::tools::web_search`) with the frozen
//! Python: `html.unescape`, `_SearchResultParser`, `_search_result_url`, and the tool end to end
//! against a local server that serves each case's recorded routes byte for byte.
//!
//! Regenerate with `tests/vectors/generate_web_search_vectors.py` (needs the snapshot's Python)
//! on each platform: `web_search_vectors.windows.json` records CPython 3.12.11's tokenizer (the
//! Windows owner's) and `web_search_vectors.linux.json` the HTML5 one (the Linux owner's). Both
//! are checked on every platform, each with its own [`Tokenizer`]. An exception is compared by
//! its text, which is what the tool reports (`Tool execution error: ...`).

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sylvia_agent::builder::tools::web_search::{
    search_result_url, search_results_with, tool_web_search_at, unescape, Tokenizer,
};
use sylvia_base::testing::json_difference;
use sylvia_base::{pyjson, Json, JsonMap};

/// Each platform's vectors, with the tokenizer its owner shipped.
fn platforms() -> [(&'static str, Json, Tokenizer); 2] {
    let read = |text: &str| pyjson::loads(text).expect("vector file is valid JSON");
    [
        ("windows", read(include_str!("vectors/web_search_vectors.windows.json")), Tokenizer::Cpython31211),
        ("linux", read(include_str!("vectors/web_search_vectors.linux.json")), Tokenizer::Html5),
    ]
}

fn outcome(result: Result<Json, String>, want: &Json) -> Json {
    match result {
        Ok(value) => serde_json::json!({ "ok": value }),
        // The exception's class is Python's; the tool reports its text.
        Err(message) => {
            serde_json::json!({ "raises": want.get("raises").cloned().unwrap_or(Json::Null), "message": message })
        }
    }
}

#[test]
fn unescape_matches_python() {
    let mut failures = Vec::new();
    for (platform, record, _) in platforms() {
        for case in record["unescape"].as_array().unwrap() {
            let (text, want) = (case[0].as_str().unwrap(), case[1].as_str().unwrap());
            let got = unescape(text);
            if got != want {
                failures.push(format!("{platform} {text:?}: Rust {got:?}, Python {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} unescape cases differ:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn result_pages_match_python() {
    let mut failures = Vec::new();
    for (platform, record, tokenizer) in platforms() {
        for case in record["pages"].as_array().unwrap() {
            let page = case["page"].as_str().unwrap();
            let results = search_results_with(page, tokenizer);
            let got = outcome(
                results.map(|results| Json::Array(results.into_iter().map(Json::Object).collect())),
                &case["outcome"],
            );
            if let Some(difference) = json_difference(&got, &case["outcome"]) {
                failures.push(format!("{platform} {page:?}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} pages differ:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn result_urls_match_python() {
    let mut failures = Vec::new();
    for (platform, record, _) in platforms() {
        for case in record["urls"].as_array().unwrap() {
            let raw = case["raw"].as_str().unwrap();
            let got = outcome(search_result_url(raw).map(Json::from), &case["outcome"]);
            if let Some(difference) = json_difference(&got, &case["outcome"]) {
                failures.push(format!("{platform} {raw:?}: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} links differ:\n{}", failures.len(), failures.join("\n"));
}

/// The generator's `RawServer`: one case's routes as raw HTTP/1.1 bytes, recording each request.
struct RawServer {
    port: u16,
    requests: Arc<Mutex<Vec<Json>>>,
    closing: Arc<AtomicBool>,
}

fn reason(status: u64) -> &'static str {
    match status {
        200 => "OK",
        302 => "Found",
        304 => "Not Modified",
        404 => "Not Found",
        503 => "Service Unavailable",
        _ => "Unknown",
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap()).collect()
}

fn answer(mut connection: TcpStream, routes: &JsonMap, requests: &Mutex<Vec<Json>>, closing: &AtomicBool) {
    let mut head = Vec::new();
    let mut buffer = [0u8; 65536];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match connection.read(&mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(read) => head.extend_from_slice(&buffer[..read]),
        }
    }
    let end = head.windows(4).position(|window| window == b"\r\n\r\n").unwrap();
    let text: String = head[..end].iter().map(|byte| char::from(*byte)).collect();
    let mut lines = text.split("\r\n");
    let first: Vec<&str> = lines.next().unwrap_or_default().splitn(3, ' ').collect();
    let (method, target) = (first[0].to_owned(), first.get(1).copied().unwrap_or_default().to_owned());
    let mut user_agent = Json::Null;
    let mut accept = Json::Null;
    for line in lines {
        let (name, value) = line.split_once(':').unwrap_or((line, ""));
        match name.trim().to_ascii_lowercase().as_str() {
            "user-agent" => user_agent = Json::from(value.trim()),
            "accept" => accept = Json::from(value.trim()),
            _ => {}
        }
    }
    requests.lock().unwrap().push(
        serde_json::json!({"method": method, "target": target, "user_agent": user_agent, "accept": accept}),
    );
    let path = target.split('?').next().unwrap_or_default();
    let Some(route) = routes.get(path) else { return };
    let kind = route["kind"].as_str().unwrap();
    let (status, body, extra, content_type, length) = match kind {
        "drop" => return,
        "stall" => {
            let deadline = Instant::now() + Duration::from_secs(30);
            connection.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
            while Instant::now() < deadline && !closing.load(Ordering::SeqCst) {
                match connection.read(&mut buffer) {
                    Ok(0) => return,
                    Ok(_) => {}
                    Err(error)
                        if matches!(
                            error.kind(),
                            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                        ) => {}
                    Err(_) => return,
                }
            }
            return;
        }
        "redirect" => (
            route["status"].as_u64().unwrap(),
            Vec::new(),
            format!("Location: {}\r\n", route["location"].as_str().unwrap()),
            "text/html".to_owned(),
            0,
        ),
        "truncate" => (
            200,
            hex(route["body_hex"].as_str().unwrap()),
            String::new(),
            "text/html".to_owned(),
            route["length"].as_u64().unwrap() as usize,
        ),
        _ => {
            let body = hex(route["body_hex"].as_str().unwrap());
            let length = body.len();
            (
                route["status"].as_u64().unwrap(),
                body,
                String::new(),
                route["content_type"].as_str().unwrap().to_owned(),
                length,
            )
        }
    };
    let head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: {content_type}\r\n{extra}Content-Length: {length}\r\nConnection: close\r\n\r\n",
        reason(status)
    );
    let mut response: Vec<u8> = head.chars().map(|c| c as u8).collect();
    response.extend_from_slice(&body);
    let _ = connection.write_all(&response);
}

impl RawServer {
    fn start(routes: JsonMap) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let closing = Arc::new(AtomicBool::new(false));
        let (served, stop) = (Arc::clone(&requests), Arc::clone(&closing));
        let routes = Arc::new(routes);
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(connection) = connection else { return };
                let (routes, served, stop) = (Arc::clone(&routes), Arc::clone(&served), Arc::clone(&stop));
                std::thread::spawn(move || answer(connection, &routes, &served, &stop));
            }
        });
        Self { port, requests, closing }
    }

    fn finish(self) -> Json {
        self.closing.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
        Json::Array(self.requests.lock().unwrap().clone())
    }
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn the_tool_matches_python_against_a_local_server() {
    let mut failures = Vec::new();
    for (platform, record, tokenizer) in platforms() {
        for case in record["tool"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let server = case["routes"].as_object().map(|routes| RawServer::start(routes.clone()));
            let port = server.as_ref().map_or_else(free_port, |server| server.port);
            let params = case["params"].as_object().unwrap().clone();
            let endpoint = format!("http://127.0.0.1:{port}/html/");
            let got = outcome(tool_web_search_at(&params, &endpoint, tokenizer), &case["outcome"]);
            if let Some(difference) = json_difference(&got, &case["outcome"]) {
                failures.push(format!("{platform} {name}: {difference}"));
            }
            let requests = server.map_or(Json::Array(Vec::new()), RawServer::finish);
            if let Some(difference) = json_difference(&requests, &case["requests"]) {
                failures.push(format!("{platform} {name} requests: {difference}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} tool cases differ:\n{}", failures.len(), failures.join("\n"));
}
