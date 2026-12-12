//! WebDriver (the W3C protocol over HTTP on 127.0.0.1), only what the installed check needs.

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

/// The W3C element reference key.
pub(crate) const ELEMENT: &str = "element-6066-11e4-a52e-4f735466cecf";
/// WebDriver refusals that only mean "not yet": the page is still redrawing.
const RETRIED_REFUSALS: [&str; 4] =
    ["not interactable", "click intercepted", "stale element", "no such element"];

#[derive(Debug, Clone)]
pub(crate) enum Failure {
    /// The driver refused or could not be reached.
    Driver(String),
    /// What the step waited for is not there (yet).
    Step(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::Driver(text) | Failure::Step(text) => f.write_str(text),
        }
    }
}

pub(crate) type Outcome<T> = Result<T, Failure>;

/// How one HTTP exchange ended.
enum Exchange {
    Answer(u16, Vec<u8>),
    /// The connection closed without an answer (safe to send again: nothing was read).
    Dropped(String),
    Failed(String),
}

fn exchange(port: u16, method: &str, path: &str, body: Option<&[u8]>, timeout: Duration) -> Exchange {
    let mut stream = match TcpStream::connect(("127.0.0.1", port)) {
        Ok(stream) => stream,
        Err(e) => return Exchange::Failed(e.to_string()),
    };
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let body = body.unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    if let Err(e) = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(body)) {
        return Exchange::Dropped(e.to_string());
    }
    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    match reader.read_line(&mut status_line) {
        Ok(0) => return Exchange::Dropped("the connection closed without an answer".into()),
        Ok(_) => {}
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted
            ) =>
        {
            return Exchange::Dropped(e.to_string())
        }
        Err(e) => return Exchange::Failed(e.to_string()),
    }
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let (mut length, mut chunked) = (None, false);
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) => break,
            Ok(_) => {}
            Err(e) => return Exchange::Failed(e.to_string()),
        }
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse::<usize>().ok();
            } else if name.eq_ignore_ascii_case("transfer-encoding")
                && value.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }
    let mut payload = Vec::new();
    let read = if chunked {
        read_chunked(&mut reader, &mut payload)
    } else if let Some(length) = length {
        payload.resize(length, 0);
        reader.read_exact(&mut payload)
    } else {
        reader.read_to_end(&mut payload).map(|_| ())
    };
    match read {
        Ok(()) => Exchange::Answer(status, payload),
        Err(e) => Exchange::Failed(e.to_string()),
    }
}

fn read_chunked(reader: &mut impl BufRead, out: &mut Vec<u8>) -> std::io::Result<()> {
    loop {
        let mut size_line = String::new();
        reader.read_line(&mut size_line)?;
        let size = usize::from_str_radix(size_line.trim().split(';').next().unwrap_or("0"), 16)
            .map_err(|_| std::io::Error::other("bad chunk size"))?;
        if size == 0 {
            let mut trailer = String::new();
            reader.read_line(&mut trailer)?;
            return Ok(());
        }
        let start = out.len();
        out.resize(start + size, 0);
        reader.read_exact(&mut out[start..])?;
        let mut end = [0u8; 2];
        reader.read_exact(&mut end)?;
    }
}

pub(crate) struct WebDriver {
    port: u16,
    pub session: Option<String>,
}

impl WebDriver {
    pub(crate) fn new(port: u16) -> Self {
        Self { port, session: None }
    }

    fn call(&self, method: &str, path: &str, body: Option<Value>, timeout: f64) -> Outcome<Value> {
        let data = body.map(|b| serde_json::to_vec(&b).expect("JSON serialises"));
        for attempt in 0..3 {
            match exchange(self.port, method, path, data.as_deref(), Duration::from_secs_f64(timeout)) {
                Exchange::Answer(status, payload) if (200..300).contains(&status) => {
                    let value: Value =
                        serde_json::from_slice(if payload.is_empty() { b"{}" } else { &payload })
                            .map_err(|e| Failure::Driver(format!("{method} {path}: {e}")))?;
                    return Ok(value.get("value").cloned().unwrap_or(Value::Null));
                }
                Exchange::Answer(status, payload) => {
                    let detail: String = String::from_utf8_lossy(&payload).chars().take(500).collect();
                    return Err(Failure::Driver(format!("{method} {path}: HTTP {status} {detail}")));
                }
                // tauri-driver sometimes forwards a request over a connection to WebKitWebDriver
                // that has just closed; it then drops ours without an answer. The request never
                // reached the web view, so sending it again is safe.
                Exchange::Dropped(error) => {
                    if attempt == 2 {
                        return Err(Failure::Driver(format!("{method} {path}: {error}")));
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Exchange::Failed(error) => return Err(Failure::Driver(format!("{method} {path}: {error}"))),
            }
        }
        unreachable!("the loop returns")
    }

    pub(crate) fn ready(&self) -> bool {
        self.call("GET", "/status", None, 3.0).is_ok()
    }

    pub(crate) fn start(&mut self, application: &str, timeout: f64) -> Outcome<()> {
        let capabilities =
            json!({"capabilities": {"alwaysMatch": {"tauri:options": {"application": application}}}});
        let value = self.call("POST", "/session", Some(capabilities), timeout)?;
        let Some(session) = value["sessionId"].as_str() else {
            let shown: String = format!("no session in the answer: {value}").chars().take(300).collect();
            return Err(Failure::Driver(shown));
        };
        self.session = Some(session.to_owned());
        Ok(())
    }

    pub(crate) fn end(&mut self) -> Outcome<()> {
        let Some(session) = self.session.take() else { return Ok(()) };
        self.call("DELETE", &format!("/session/{session}"), None, 120.0).map(|_| ())
    }

    fn session_path(&self, path: &str) -> Outcome<String> {
        match &self.session {
            Some(session) => Ok(format!("/session/{session}{path}")),
            None => Err(Failure::Driver("no WebDriver session".into())),
        }
    }

    pub(crate) fn js(&self, script: &str, arguments: Vec<Value>) -> Outcome<Value> {
        self.call(
            "POST",
            &self.session_path("/execute/sync")?,
            Some(json!({"script": script, "args": arguments})),
            60.0,
        )
    }

    pub(crate) fn find(&self, css: &str) -> Outcome<Option<String>> {
        let found = self.call(
            "POST",
            &self.session_path("/elements")?,
            Some(json!({"using": "css selector", "value": css})),
            60.0,
        )?;
        Ok(found
            .as_array()
            .and_then(|items| items.first())
            .and_then(|item| item[ELEMENT].as_str())
            .map(str::to_owned))
    }

    /// Act on an element once it exists and can take input. The page redraws after each answer
    /// from the app, so an element can be missing, hidden or covered for a moment; WebDriver then
    /// refuses the action, and this tries again until `wait` seconds have passed.
    fn when_ready(&self, css: &str, wait: f64, action: &dyn Fn(&str) -> Outcome<()>) -> Outcome<()> {
        let deadline = Instant::now() + Duration::from_secs_f64(wait);
        loop {
            let attempt = (|| {
                let Some(element) = self.find(css)? else {
                    return Err(Failure::Step(format!("no element matches {css}")));
                };
                // WebKitWebDriver does not scroll inside a scrolling panel (Settings is one), and
                // refuses an element outside the visible part, so scroll it into view first.
                self.js(
                    "arguments[0].scrollIntoView({block: 'center', inline: 'nearest'}); return true",
                    vec![json!({ELEMENT: element})],
                )?;
                action(&element)
            })();
            match attempt {
                Ok(()) => return Ok(()),
                Err(error) => {
                    let retry = match &error {
                        Failure::Step(_) => true,
                        Failure::Driver(text) => RETRIED_REFUSALS.iter().any(|r| text.contains(r)),
                    };
                    if !retry || Instant::now() >= deadline {
                        return Err(error);
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(500));
        }
    }

    pub(crate) fn click(&self, css: &str) -> Outcome<()> {
        self.click_within(css, 60.0)
    }

    pub(crate) fn click_within(&self, css: &str, wait: f64) -> Outcome<()> {
        self.when_ready(css, wait, &|element| {
            self.call(
                "POST",
                &self.session_path(&format!("/element/{element}/click"))?,
                Some(json!({})),
                60.0,
            )
            .map(|_| ())
        })
    }

    pub(crate) fn type_text(&self, css: &str, text: &str) -> Outcome<()> {
        self.when_ready(css, 60.0, &|element| {
            let current = self.js("return arguments[0].value", vec![json!({ELEMENT: element})])?;
            if current.as_str().is_some_and(|v| !v.is_empty()) {
                self.call(
                    "POST",
                    &self.session_path(&format!("/element/{element}/clear"))?,
                    Some(json!({})),
                    60.0,
                )?;
            }
            self.call(
                "POST",
                &self.session_path(&format!("/element/{element}/value"))?,
                Some(json!({"text": text})),
                60.0,
            )
            .map(|_| ())
        })
    }
}
