//! The private stdio connection to Sylvia's isolated Codex App Server process.
//!
//! The child manages ChatGPT credentials. Sylvia never reads its credential files, inherits
//! another Codex profile, or forwards a server request to a host tool. Raw server errors and
//! standard error are never surfaced, because they may contain secrets. A JSON-RPC error's code
//! and its message, scrubbed by [`scrub_runtime_text`], are kept as the connection's
//! [`RuntimeFault`] for the provider's lifecycle audit; the player never reads them.

use crate::runtime_process::which;
use crate::runtime_process::{self, allowed_variables, set_variable, Spawn, TextLines};
use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use sylvia_base::{Json, JsonMap};

/// Privacy-safe failures for the settings surface: a connection failure, a cancelled call, or
/// an operating-system failure passed on as it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodexError {
    Connection(String),
    Cancelled(String),
    Io(String),
}

impl CodexError {
    /// The message shown for the failure.
    pub fn message(&self) -> &str {
        match self {
            Self::Connection(message) | Self::Cancelled(message) | Self::Io(message) => message,
        }
    }

    /// The class name audits record for the failure.
    pub fn class_name(&self) -> &'static str {
        match self {
            Self::Connection(_) => "CodexConnectionError",
            Self::Cancelled(_) => "CodexCancelledError",
            Self::Io(_) => "OSError",
        }
    }

    /// Whether this is a connection failure (a cancelled call is one too).
    pub fn is_connection_error(&self) -> bool {
        !matches!(self, Self::Io(_))
    }
}

impl std::fmt::Display for CodexError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for CodexError {}

fn connection_error(message: &str) -> CodexError {
    CodexError::Connection(message.to_owned())
}

/// Why a connection's last call or start failed, beyond the [`CodexError`] the caller saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeFault {
    /// No runtime was found, or it could not be started: waiting will not bring it.
    Local,
    /// The runtime answered `method` with a JSON-RPC error: its code, if it gave a number, and
    /// its message through [`scrub_runtime_text`].
    Rejected { method: String, code: Option<i64>, message: String },
}

impl RuntimeFault {
    /// A JSON-RPC protocol refusal (invalid request, unknown method, invalid parameters): this
    /// runtime cannot serve the call, however often it is asked.
    pub fn is_protocol_refusal(&self) -> bool {
        matches!(self, Self::Rejected { code: Some(-32602..=-32600), .. })
    }
}

/// The longest runtime error text kept, in characters.
pub const RUNTIME_TEXT_LIMIT: usize = 300;

/// Words that mark a token as a credential, or the next token as one's value.
const SECRET_WORDS: [&str; 11] = [
    "secret",
    "token",
    "password",
    "passwd",
    "bearer",
    "apikey",
    "api_key",
    "api-key",
    "cookie",
    "credential",
    "authorization",
];

/// A runtime's error text as the audit may keep it: on one line, at most
/// [`RUNTIME_TEXT_LIMIT`] characters, with anything that may be sign-in material or private
/// replaced. That is each email address; each URL's user, query and fragment; each token that
/// names a credential (`secret`, `token`, `bearer`, ...) and the value after such a name; each
/// JSON Web Token; and each long run of letters and digits (a key, an id).
pub fn scrub_runtime_text(text: &str) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let mut out = String::new();
    let mut redact_next = false;
    let mut token = String::new();
    // A trailing separator ends the last token.
    for c in flat.chars().chain([' ']) {
        if c.is_whitespace()
            || matches!(c, '"' | '\'' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | ',' | ';')
        {
            if !token.is_empty() {
                let (scrubbed, names_value) = scrub_token(&token, redact_next);
                redact_next = names_value;
                out.push_str(&scrubbed);
                token.clear();
            }
            out.push(c);
        } else {
            token.push(c);
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > RUNTIME_TEXT_LIMIT {
        let mut cut: String = collapsed.chars().take(RUNTIME_TEXT_LIMIT - 1).collect();
        cut.push('…');
        return cut;
    }
    collapsed
}

/// Whether `run` looks like a key or an id: 20 or more letters and digits, both present.
fn key_like(run: &str) -> bool {
    run.len() >= 20
        && run.chars().any(|c| c.is_ascii_digit())
        && run.chars().any(|c| c.is_ascii_alphabetic())
        && run.chars().all(|c| c.is_ascii_alphanumeric() || "-_.+/=~%".contains(c))
}

/// One token scrubbed, and whether the token after it is a credential's value.
fn scrub_token(token: &str, is_value: bool) -> (String, bool) {
    const REDACTED: &str = "<redacted>";
    if is_value {
        return (REDACTED.into(), false);
    }
    if let Some(scheme_end) = token.find("://") {
        // The scheme, host and path; a key-like path segment is replaced too.
        let rest = &token[scheme_end + 3..];
        let cut = rest.find(['?', '#']).unwrap_or(rest.len());
        let (address, extra) = rest.split_at(cut);
        let address = address.rsplit_once('@').map_or(address, |(_, host)| host);
        let path: Vec<&str> = address
            .split('/')
            .map(|segment| if segment.starts_with("eyJ") || key_like(segment) { REDACTED } else { segment })
            .collect();
        let mut url = format!("{}{}", &token[..scheme_end + 3], path.join("/"));
        if !extra.is_empty() {
            url.push('?');
            url.push_str(REDACTED);
        }
        return (url, false);
    }
    let lower = token.to_lowercase();
    if SECRET_WORDS.iter().any(|word| lower.contains(word)) {
        // `Bearer x`, `token: x`, `api_key= x`: the next token is the value.
        let names_value = matches!(lower.as_str(), "bearer" | "basic" | "token")
            || lower.ends_with(':')
            || lower.ends_with('=');
        return (REDACTED.into(), names_value);
    }
    if let Some((user, domain)) = token.split_once('@') {
        if !user.is_empty() && domain.contains('.') {
            return ("<email>".into(), false);
        }
    }
    if token.starts_with("eyJ") || key_like(token) {
        return (REDACTED.into(), false);
    }
    (token.to_owned(), false)
}

/// Requests that change which account a runtime home is signed in to.
pub const ACCOUNT_CHANGES: [&str; 2] = ["account/login/start", "account/logout"];

/// A listener told a runtime home's account is about to change.
pub type AccountListener = Arc<dyn Fn(&Path) + Send + Sync>;

fn listeners() -> &'static Mutex<Vec<AccountListener>> {
    static LISTENERS: OnceLock<Mutex<Vec<AccountListener>>> = OnceLock::new();
    LISTENERS.get_or_init(|| Mutex::new(Vec::new()))
}

/// Be told before a runtime home's account changes. The same listener is added once.
pub fn add_account_change_listener(listener: AccountListener) {
    let mut registered = listeners().lock().expect("listener lock");
    if !registered.iter().any(|existing| Arc::ptr_eq(existing, &listener)) {
        registered.push(listener);
    }
}

/// Tell listeners a runtime home's account has just changed.
pub fn account_changed(home: &Path) {
    announce_account_change(home);
}

/// A listener that fails is ignored.
fn announce_account_change(home: &Path) {
    let registered: Vec<AccountListener> = listeners().lock().expect("listener lock").clone();
    for listener in registered {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| listener(home)));
    }
}

const ISOLATED_ALLOWED: [&str; 16] = [
    "systemroot",
    "windir",
    "comspec",
    "path",
    "pathext",
    "temp",
    "tmp",
    "userprofile",
    "homedrive",
    "homepath",
    "localappdata",
    "appdata",
    "programfiles",
    "programfiles(x86)",
    "programdata",
    "systemdrive",
];

/// The drive or UNC share of a Windows path, else empty.
pub fn path_drive(home: &Path) -> OsString {
    match home.components().next() {
        Some(Component::Prefix(prefix)) => prefix.as_os_str().to_owned(),
        _ => OsString::new(),
    }
}

/// Operating-system essentials, without provider secrets or Codex overrides. `home` is
/// resolved.
pub fn isolated_environment(home: &Path) -> Vec<(OsString, OsString)> {
    isolated_environment_for(
        &runtime_process::process_environment(),
        home.as_os_str(),
        &path_drive(home),
        std::path::MAIN_SEPARATOR_STR,
    )
}

/// [`isolated_environment`] from a given environment, home path, its drive and separator.
pub fn isolated_environment_for(
    environ: &[(OsString, OsString)],
    home: &OsStr,
    drive: &OsStr,
    separator: &str,
) -> Vec<(OsString, OsString)> {
    let mut environment = allowed_variables(environ, &ISOLATED_ALLOWED);
    let join = |parts: &[&str]| {
        let mut path = home.to_owned();
        for part in parts {
            path.push(separator);
            path.push(part);
        }
        path
    };
    set_variable(&mut environment, "CODEX_HOME", home);
    set_variable(&mut environment, "HOME", home);
    set_variable(&mut environment, "USERPROFILE", home);
    set_variable(&mut environment, "HOMEDRIVE", drive);
    let text = home.to_string_lossy();
    let rest: String = text.chars().skip(drive.to_string_lossy().chars().count()).collect();
    set_variable(&mut environment, "HOMEPATH", rest);
    set_variable(&mut environment, "APPDATA", join(&["AppData", "Roaming"]));
    set_variable(&mut environment, "LOCALAPPDATA", join(&["AppData", "Local"]));
    environment
}

/// What to tell a player who has no Codex runtime.
pub fn missing_runtime_message(windows: bool) -> String {
    let message = "Install the Codex runtime before connecting ChatGPT.";
    if windows {
        return message.into();
    }
    format!(
        "{message} Sylvia looks for the codex program in the folders on its PATH. If Codex is already installed, \
         start Sylvia from a terminal in which codex works, or link codex into a folder your desktop session has \
         on its PATH, such as ~/.local/bin."
    )
}

fn is_exe(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext.to_string_lossy().to_lowercase() == "exe")
}

/// A native runtime on `PATH`, or in the Windows Codex desktop installation.
pub fn find_codex_runtime() -> Option<PathBuf> {
    let path = std::env::var_os("PATH");
    let pathext = std::env::var("PATHEXT").ok();
    if let Some(found) = which("codex", path.as_deref(), pathext.as_deref()) {
        if !cfg!(windows) || is_exe(&found) {
            return Some(found);
        }
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").filter(|value| !value.is_empty())?;
        let directory = Path::new(&local).join("OpenAI").join("Codex").join("bin");
        let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
        for entry in std::fs::read_dir(&directory).ok()?.flatten() {
            // Hidden folders are skipped.
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let candidate = entry.path().join("codex.exe");
            let Ok(modified) = std::fs::metadata(&candidate).and_then(|metadata| metadata.modified()) else {
                continue;
            };
            if best.as_ref().is_none_or(|(newest, _)| modified > *newest) {
                best = Some((modified, candidate));
            }
        }
        return best.map(|(_, path)| path);
    }
    None
}

/// The budget Codex cuts each tool result to before the model reads it, in its tokens of four
/// bytes: about the 500,000 a Claude sign-in GM receives whole
/// ([`crate::claude::transcript::MAX_RESULT_SIZE_CHARS`]). Written into [`APP_SERVER_ARGUMENTS`]
/// as `tool_output_token_limit`; a Codex older than 0.59 ignores the setting.
pub const TOOL_OUTPUT_TOKEN_LIMIT: usize = 125_000;

/// Whether Codex would still cut a tool result of `bytes`: it keeps the budget and a fifth more
/// for serialization, counting a token for every four bytes or part of them.
pub fn codex_cuts(bytes: usize) -> bool {
    bytes.div_ceil(4) > TOOL_OUTPUT_TOKEN_LIMIT + TOOL_OUTPUT_TOKEN_LIMIT / 5
}

/// The arguments the App Server starts with.
pub const APP_SERVER_ARGUMENTS: [&str; 48] = [
    "app-server",
    "--stdio",
    "-c",
    "cli_auth_credentials_store=\"file\"",
    "-c",
    "forced_login_method=\"chatgpt\"",
    "-c",
    "analytics.enabled=false",
    "-c",
    "history.persistence=\"none\"",
    "-c",
    "features.shell_tool=false",
    "-c",
    "features.code_mode_host=true",
    "-c",
    "features.code_mode.direct_only_tool_namespaces=[\"sylvia\"]",
    "-c",
    "features.multi_agent=false",
    "-c",
    "features.multi_agent_v2=false",
    "-c",
    "agents.enabled=false",
    "-c",
    "tools.experimental_request_user_input.enabled=false",
    "-c",
    "tools.update_plan.enabled=false",
    "-c",
    "skills.include_instructions=false",
    "-c",
    "features.apps=false",
    "-c",
    "features.goals=false",
    "-c",
    "features.hooks=false",
    "-c",
    "features.memories=false",
    "-c",
    "features.skip_host_skill_discovery=true",
    "-c",
    "features.skill_search=false",
    "-c",
    "features.tool_suggest=false",
    "-c",
    "features.sleep_tool=false",
    "-c",
    "web_search=\"disabled\"",
    "-c",
    "tool_output_token_limit=125000",
];

/// The notifications a connection keeps for its reader.
const NOTIFICATION_LIMIT: usize = 8192;

/// Told each boundary's name, start and end (nanoseconds) and status: local timings only.
pub type LifecycleObserver = Arc<dyn Fn(&str, u128, u128, &str) + Send + Sync>;

/// A connection's queues, replaced each time its process starts. The sending ends sit apart
/// from the receiving ones, so `request_stop` can wake a call that is waiting.
struct Queues {
    responses: Mutex<Receiver<Option<JsonMap>>>,
    responder: Mutex<Sender<Option<JsonMap>>>,
    notifications: Mutex<Receiver<JsonMap>>,
}

impl Queues {
    fn new() -> (Self, Sender<Option<JsonMap>>, SyncSender<JsonMap>) {
        let (responder, responses) = mpsc::channel();
        let (notifier, notifications) = mpsc::sync_channel(NOTIFICATION_LIMIT);
        let queues = Self {
            responses: Mutex::new(responses),
            responder: Mutex::new(responder.clone()),
            notifications: Mutex::new(notifications),
        };
        (queues, responder, notifier)
    }
}

struct Inner {
    home: PathBuf,
    workspace: PathBuf,
    executable: Option<PathBuf>,
    dynamic_tools: BTreeSet<String>,
    overflow: AtomicBool,
    child: Mutex<Option<Child>>,
    /// The pipe, locked for each write.
    stdin: Mutex<Option<ChildStdin>>,
    /// Held for each call, so calls run one at a time.
    calls: Mutex<()>,
    queues: Mutex<Arc<Queues>>,
    next_id: AtomicU64,
    stop_requested: AtomicBool,
    observer: Mutex<Option<LifecycleObserver>>,
    /// Which process the reader belongs to.
    generation: AtomicU64,
    /// Why the last start or call failed, until taken.
    fault: Mutex<Option<RuntimeFault>>,
}

/// RPC calls one at a time, with notifications and failures drained independently. Unexpected server requests are denied; only the Sylvia tools named in
/// `dynamic_tools` are forwarded to the provider, which keeps their execution. A clone is a
/// handle to the same child.
#[derive(Clone)]
pub struct CodexConnection {
    inner: Arc<Inner>,
}

impl Inner {
    fn queues(&self) -> Arc<Queues> {
        Arc::clone(&self.queues.lock().expect("queue lock"))
    }

    fn check_stopped(&self) -> Result<(), CodexError> {
        if self.stop_requested.load(Ordering::SeqCst) {
            return Err(CodexError::Cancelled("The ChatGPT response was cancelled.".into()));
        }
        Ok(())
    }

    fn note_fault(&self, fault: RuntimeFault) {
        *self.fault.lock().expect("fault lock") = Some(fault);
    }

    fn running(&self) -> bool {
        self.child.lock().expect("child lock").as_mut().is_some_and(|child| !runtime_process::exited(child))
    }

    /// One indivisible protocol record, never part of an error.
    fn write(&self, message: &Json) -> Result<(), CodexError> {
        let mut stdin = self.stdin.lock().expect("stdin lock");
        let closed = || connection_error("The ChatGPT connection has closed. Reconnect to continue.");
        if stdin.is_none() || !self.running() {
            return Err(closed());
        }
        let pipe = stdin.as_mut().expect("a pipe");
        pipe.write_all(&runtime_process::frame(message))
            .and_then(|()| pipe.flush())
            .map_err(|_| connection_error("The ChatGPT connection could not send a request."))
    }

    /// Drain only this child's protocol and deny any unsolicited action request.
    fn read(
        &self,
        generation: u64,
        stdout: std::process::ChildStdout,
        responses: Sender<Option<JsonMap>>,
        notifications: SyncSender<JsonMap>,
    ) {
        let mut lines = TextLines::new(stdout);
        // The end of the output, a read failure or text that is not UTF-8 ends the reading.
        while let Ok(Some(line)) = lines.read_line(None) {
            if self.generation.load(Ordering::SeqCst) != generation {
                break;
            }
            let Ok(Json::Object(message)) = sylvia_base::json::loads(&line) else { break };
            let method = message.get("method");
            let overflowed = if message.contains_key("id") && method.is_some() {
                let params = message.get("params");
                let forwarded = method.and_then(Json::as_str) == Some("item/tool/call")
                    && params.and_then(|params| params.get("namespace")).and_then(Json::as_str)
                        == Some("sylvia")
                    && params
                        .filter(|params| params.is_object())
                        .and_then(|params| params.get("tool"))
                        .and_then(Json::as_str)
                        .is_some_and(|tool| self.dynamic_tools.contains(tool));
                if forwarded {
                    matches!(notifications.try_send(message), Err(TrySendError::Full(_)))
                } else {
                    let denial = serde_json::json!({
                        "id": message["id"].clone(),
                        "error": {"code": -32601, "message": "This capability is not available in Sylvia."},
                    });
                    if self.write(&denial).is_err() {
                        break;
                    }
                    false
                }
            } else if message.contains_key("id") {
                let _ = responses.send(Some(message));
                false
            } else if method.is_some_and(Json::is_string) {
                matches!(notifications.try_send(message), Err(TrySendError::Full(_)))
            } else {
                false
            };
            if overflowed {
                self.overflow.store(true, Ordering::SeqCst);
                if let Some(child) = self.child.lock().expect("child lock").as_mut() {
                    runtime_process::terminate(child);
                }
                break;
            }
        }
        let _ = responses.send(None);
    }

    fn measure<T>(&self, name: &str, work: impl FnOnce() -> Result<T, CodexError>) -> Result<T, CodexError> {
        let start = crate::lifecycle::monotonic_ns();
        let outcome = work();
        let status = match &outcome {
            Ok(_) => "completed",
            Err(CodexError::Cancelled(_)) => "cancelled",
            Err(_) => "error",
        };
        if let Some(observer) = self.observer.lock().expect("observer lock").clone() {
            let end = crate::lifecycle::monotonic_ns();
            let _ =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| observer(name, start, end, status)));
        }
        outcome
    }

    /// Starts the child and its reader.
    fn start_process(self: &Arc<Self>) -> Result<(), CodexError> {
        let resolved = self.executable.clone().or_else(find_codex_runtime);
        let resolved = match resolved {
            Some(path) if !cfg!(windows) || is_exe(&path) => path,
            _ => {
                self.note_fault(RuntimeFault::Local);
                return Err(CodexError::Connection(missing_runtime_message(cfg!(windows))));
            }
        };
        std::fs::create_dir_all(&self.workspace).map_err(|error| CodexError::Io(error.to_string()))?;
        let (queues, responses, notifications) = Queues::new();
        *self.queues.lock().expect("queue lock") = Arc::new(queues);
        self.overflow.store(false, Ordering::SeqCst);
        let arguments: Vec<OsString> = APP_SERVER_ARGUMENTS.iter().map(OsString::from).collect();
        let program = resolved.into_os_string();
        let mut child = runtime_process::spawn(&Spawn {
            program: &program,
            arguments: &arguments,
            workspace: &self.workspace,
            environment: &isolated_environment(&self.home),
            dies_with_owner: false,
        })
        .map_err(|_| {
            self.note_fault(RuntimeFault::Local);
            connection_error("The Codex runtime could not be started.")
        })?;
        let generation = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let stdout = child.stdout.take().expect("a piped stdout");
        *self.stdin.lock().expect("stdin lock") = child.stdin.take();
        *self.child.lock().expect("child lock") = Some(child);
        let reader = Arc::clone(self);
        std::thread::Builder::new()
            .name("sylvia-chatgpt-rpc".into())
            .spawn(move || reader.read(generation, stdout, responses, notifications))
            .expect("the reader thread starts");
        Ok(())
    }

    /// [`Self::call`] with the call lock held.
    fn call_locked(&self, method: &str, params: Json, timeout: Duration) -> Result<JsonMap, CodexError> {
        self.check_stopped()?;
        let request_id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        self.write(&serde_json::json!({"id": request_id, "method": method, "params": params}))?;
        let queues = self.queues();
        let received = queues.responses.lock().expect("response lock").recv_timeout(timeout);
        let response = match received {
            Ok(response) => response,
            Err(RecvTimeoutError::Timeout) => {
                self.close_locked();
                return Err(connection_error("The ChatGPT connection timed out. Reconnect to retry."));
            }
            Err(RecvTimeoutError::Disconnected) => None,
        };
        self.check_stopped()?;
        let response = match response {
            Some(response) if response.get("id").is_some_and(|id| id == &Json::from(request_id)) => response,
            _ => {
                self.close_locked();
                return Err(connection_error("The ChatGPT connection ended before replying."));
            }
        };
        if let Some(error) = response.get("error") {
            let field = |key: &str| error.as_object().and_then(|error| error.get(key));
            self.note_fault(RuntimeFault::Rejected {
                method: method.to_owned(),
                code: field("code").and_then(Json::as_i64),
                message: scrub_runtime_text(field("message").and_then(Json::as_str).unwrap_or_default()),
            });
            return Err(connection_error(
                "The Codex runtime rejected this operation. Check sign-in and runtime compatibility.",
            ));
        }
        match response.get("result") {
            Some(Json::Object(result)) => Ok(result.clone()),
            _ => Err(connection_error("The Codex runtime returned an unsupported reply.")),
        }
    }

    /// [`Self::close`] with the call lock held.
    fn close_locked(&self) {
        let mut child = self.child.lock().expect("child lock");
        let Some(mut process) = child.take() else { return };
        runtime_process::stop(&mut process);
        self.generation.fetch_add(1, Ordering::SeqCst);
        drop(child);
        self.stdin.lock().expect("stdin lock").take();
    }
}

impl CodexConnection {
    /// A connection for the runtime home `home`; nothing starts until [`Self::start`].
    pub fn new(home: &Path, executable: Option<&Path>, dynamic_tools: BTreeSet<String>) -> Self {
        let home = crate::runtime_process::resolve_path(home);
        Self {
            inner: Arc::new(Inner {
                workspace: home.join("workspace"),
                home,
                executable: executable.map(Path::to_owned),
                dynamic_tools,
                overflow: AtomicBool::new(false),
                child: Mutex::new(None),
                stdin: Mutex::new(None),
                calls: Mutex::new(()),
                queues: Mutex::new(Arc::new(Queues::new().0)),
                next_id: AtomicU64::new(0),
                stop_requested: AtomicBool::new(false),
                observer: Mutex::new(None),
                generation: AtomicU64::new(0),
                fault: Mutex::new(None),
            }),
        }
    }

    /// The runtime home, resolved.
    pub fn home(&self) -> &Path {
        &self.inner.home
    }

    /// Report boundary timings to `observer`.
    pub fn set_lifecycle_observer(&self, observer: LifecycleObserver) {
        *self.inner.observer.lock().expect("observer lock") = Some(observer);
    }

    /// A cancelled failure once a stop was requested.
    pub fn check_stopped(&self) -> Result<(), CodexError> {
        self.inner.check_stopped()
    }

    /// Fence this connection and wake its pending call.
    pub fn request_stop(&self) {
        if !self.inner.stop_requested.swap(true, Ordering::SeqCst) {
            let _ = self.inner.queues().responder.lock().expect("responder lock").send(None);
        }
    }

    /// A dedicated stdio child with its own profile and no environment access, then the
    /// `initialize` handshake.
    pub fn start(&self) -> Result<(), CodexError> {
        let inner = &self.inner;
        let _calls = inner.calls.lock().expect("call lock");
        inner.check_stopped()?;
        if inner.running() {
            return Ok(());
        }
        inner.measure("process_boot", || inner.start_process())?;
        let handshake = inner.measure("initialize", || {
            inner.call_locked(
                "initialize",
                serde_json::json!({
                    "clientInfo": {"name": "sylvia_gm", "title": "Sylvia GM", "version": "0.3.0"},
                    "capabilities": {"experimentalApi": true},
                }),
                Duration::from_secs(30),
            )?;
            inner.write(&serde_json::json!({"method": "initialized"}))
        });
        if let Err(error) = handshake {
            inner.close_locked();
            return Err(error);
        }
        Ok(())
    }

    /// The process alone, without the `initialize` handshake.
    #[doc(hidden)]
    pub fn start_process(&self) -> Result<(), CodexError> {
        let _calls = self.inner.calls.lock().expect("call lock");
        self.inner.start_process()
    }

    /// Wait for the correlated reply; a timeout closes the connection so stale work is never
    /// reused.
    pub fn call(&self, method: &str, params: Json, timeout: Duration) -> Result<JsonMap, CodexError> {
        if ACCOUNT_CHANGES.contains(&method) {
            announce_account_change(&self.inner.home);
        }
        let _calls = self.inner.calls.lock().expect("call lock");
        self.inner.call_locked(method, params, timeout)
    }

    /// Answer a server request this connection forwarded.
    pub fn respond(&self, request_id: &Json, result: JsonMap) -> Result<(), CodexError> {
        self.inner.check_stopped()?;
        self.inner.write(&serde_json::json!({"id": request_id, "result": result}))
    }

    /// Every pending notification, without waiting.
    pub fn notifications(&self) -> Result<Vec<JsonMap>, CodexError> {
        if self.inner.overflow.load(Ordering::SeqCst) {
            return Err(connection_error("The ChatGPT event stream exceeded its safe buffer."));
        }
        let queues = self.inner.queues();
        let notifications = queues.notifications.lock().expect("notification lock");
        Ok(std::iter::from_fn(|| notifications.try_recv().ok()).collect())
    }

    /// One event, with a short wait so cancellation stays responsive.
    pub fn next_event(&self, timeout: Duration) -> Result<Option<JsonMap>, CodexError> {
        self.inner.check_stopped()?;
        if self.inner.overflow.load(Ordering::SeqCst) {
            return Err(connection_error("The ChatGPT event stream exceeded its safe buffer."));
        }
        let queues = self.inner.queues();
        let received = queues.notifications.lock().expect("notification lock").recv_timeout(timeout);
        match received {
            Ok(event) => {
                self.inner.check_stopped()?;
                Ok(Some(event))
            }
            Err(_) if !self.inner.running() => {
                Err(connection_error("The ChatGPT runtime stopped before completing its response."))
            }
            Err(_) => Ok(None),
        }
    }

    /// Stop only the child this connection created; its sign-in stays saved.
    pub fn close(&self) {
        let _calls = self.inner.calls.lock().expect("call lock");
        self.inner.close_locked();
    }

    /// Why the last start or call failed, if the runtime said or it could not start; taking it
    /// clears it.
    pub fn take_fault(&self) -> Option<RuntimeFault> {
        self.inner.fault.lock().expect("fault lock").take()
    }

    /// The process id, while it runs.
    pub fn process_id(&self) -> Option<u32> {
        self.inner.child.lock().expect("child lock").as_ref().map(Child::id)
    }
}
