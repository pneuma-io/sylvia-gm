//! Claude Code processes: Sylvia's own copy started over stdio, and the processes kept between
//! the requests of a GM session.
//!
//! Sylvia keeps a separate installation, profile and sign-in under its runtime home and never
//! uses the Claude Code a person may already have. Only the binary accesses native
//! authentication. The child is started, read and stopped by [`crate::runtime_process`].
//!
//! The process that served one ledger request is kept ([`KeptProcesses`]), and a later request
//! that extends exactly what it holds continues it through stdin: after a reply that ended in
//! text, a new prompt; after a reply that ended in a Sylvia tool call, the call's answer (its
//! result and the sealed host records after it), so the reply goes on in the same native turn
//! ([`continuation`]). Anything else starts a fresh process from the saved transcript.
//! `SYLVIA_CLAUDE_PROCESS=per-step` (or `step`) starts a new process for every step instead. The
//! owner closes every kept process at shutdown ([`close_all`]).

use crate::error::{ErrorKind, ProviderError};
use crate::runtime_process::{
    self, allowed_variables, set_variable, Captured, LineError, RunError, Spawn, TextLines,
};
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};
use sylvia_base::{Json, JsonMap};

/// The oldest Claude Code Sylvia runs.
pub const MINIMUM_VERSION: (u64, u64, u64) = (2, 1, 322);
pub const MINIMUM_VERSION_TEXT: &str = "2.1.322";
/// The longest frame the runtime may write.
pub const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;
/// When the documented context windows were read.
pub const DOCUMENTED_CONTEXT_WINDOW_AT: &str = "2026-11-17";
/// The events a [`ClaudeConnection`] keeps waiting for a reader.
const EVENT_LIMIT: usize = 1024;

/// The documented window for an exact Claude Code model name or alias (a trailing `[1m]`
/// ignored), else `None`.
pub fn documented_context_window(model_id: &Json) -> Option<i64> {
    let name = model_id.as_str()?;
    crate::model_facts::claude_code_context_window(name.strip_suffix("[1m]").unwrap_or(name))
}

/// What a Linux desktop session uses to reach the person's display and browser.
const DESKTOP_SESSION: [&str; 8] = [
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XAUTHORITY",
    "XDG_RUNTIME_DIR",
    "XDG_CURRENT_DESKTOP",
    "XDG_SESSION_TYPE",
    "DBUS_SESSION_BUS_ADDRESS",
    "BROWSER",
];

const NATIVE_ALLOWED: [&str; 22] = [
    "systemroot",
    "windir",
    "comspec",
    "path",
    "pathext",
    "temp",
    "tmp",
    "userprofile",
    "home",
    "homedrive",
    "homepath",
    "localappdata",
    "appdata",
    "programfiles",
    "programfiles(x86)",
    "programdata",
    "systemdrive",
    "lang",
    "lc_all",
    "lc_ctype",
    "xdg_config_home",
    "xdg_data_home",
];

/// The platform [`native_environment_for`] builds an environment for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Platform {
    pub linux: bool,
    pub windows: bool,
}

impl Platform {
    /// This build's platform.
    pub const CURRENT: Self = Self { linux: cfg!(target_os = "linux"), windows: cfg!(windows) };
}

/// `home` joined with `name`, with the path separator of the platform the home belongs to.
fn child_path(home: &OsStr, separator: &str, name: &str) -> OsString {
    let mut path = home.to_owned();
    path.push(separator);
    path.push(name);
    path
}

fn to_bytes(text: &OsStr) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        text.as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        text.to_string_lossy().into_owned().into_bytes()
    }
}

fn from_bytes(bytes: Vec<u8>) -> OsString {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        OsString::from_vec(bytes)
    }
    #[cfg(not(unix))]
    {
        OsString::from(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Sylvia's copy against Sylvia's profile, without inherited inference overrides.
pub fn native_environment(home: &Path) -> Vec<(OsString, OsString)> {
    native_environment_for(
        &runtime_process::process_environment(),
        home.as_os_str(),
        std::path::MAIN_SEPARATOR_STR,
        Platform::CURRENT,
    )
}

/// [`native_environment`] from a given environment, home path and platform.
pub fn native_environment_for(
    environ: &[(OsString, OsString)],
    home: &OsStr,
    separator: &str,
    platform: Platform,
) -> Vec<(OsString, OsString)> {
    let source: Vec<(OsString, OsString)> = if platform.linux {
        // A packed Linux app puts its own folders on PATH; Claude Code and the programs it starts
        // must find the system's own.
        let bytes: Vec<(Vec<u8>, Vec<u8>)> =
            environ.iter().map(|(name, value)| (to_bytes(name), to_bytes(value))).collect();
        crate::config::host_browser::host_environment(&bytes)
            .into_iter()
            .map(|(name, value)| (from_bytes(name), from_bytes(value)))
            .collect()
    } else {
        environ.to_vec()
    };
    let mut environment = allowed_variables(&source, &NATIVE_ALLOWED);
    for (name, folder) in [
        ("CLAUDE_CONFIG_DIR", "profile"),
        ("ANTHROPIC_CONFIG_DIR", "anthropic"),
        ("CLAUDE_CODE_TMPDIR", "temp"),
    ] {
        set_variable(&mut environment, name, child_path(home, separator, folder));
    }
    for (name, value) in [
        ("DISABLE_AUTOUPDATER", "1"),
        ("DISABLE_UPDATES", "1"),
        ("DISABLE_INSTALLATION_CHECKS", "1"),
        ("DISABLE_TELEMETRY", "1"),
        ("DISABLE_ERROR_REPORTING", "1"),
        ("ENABLE_CLAUDEAI_MCP_SERVERS", "false"),
        ("ENABLE_TOOL_SEARCH", "false"),
        ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
    ] {
        set_variable(&mut environment, name, value);
    }
    if !platform.windows {
        set_variable(&mut environment, "XDG_CACHE_HOME", child_path(home, separator, "cache"));
        set_variable(&mut environment, "XDG_STATE_HOME", child_path(home, separator, "state"));
        for name in DESKTOP_SESSION {
            if let Some((_, value)) = source.iter().find(|(existing, _)| existing == name) {
                set_variable(&mut environment, name, value.clone());
            }
        }
    }
    environment
}

/// Native authentication without the person's settings and customizations.
pub fn native_auth_command(executable: &Path, action: &str) -> Vec<OsString> {
    vec![
        executable.as_os_str().to_owned(),
        "--safe-mode".into(),
        "--restricted".into(),
        "--setting-sources".into(),
        "".into(),
        "--settings".into(),
        "{\"disableAllHooks\":true}".into(),
        "auth".into(),
        action.into(),
    ]
}

/// The binary's file name.
pub fn executable_name() -> &'static str {
    if cfg!(windows) {
        "claude.exe"
    } else {
        "claude"
    }
}

/// The value of one run of Unicode decimal digits, as ASCII digits without leading zeros, so
/// two values compare by length, then digits.
pub(super) fn digits(text: &str) -> Option<String> {
    if text.is_empty() {
        return None;
    }
    let mut value = String::new();
    for c in text.chars() {
        value.push(char::from(b'0' + sylvia_base::text::decimal(c)? as u8));
    }
    let trimmed = value.trim_start_matches('0');
    Some(if trimmed.is_empty() { "0".into() } else { trimmed.into() })
}

/// A folder name of three dot-separated numbers, as a comparable version.
fn version_key(name: &str) -> Option<Vec<(usize, String)>> {
    let parts: Vec<&str> = name.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    parts.iter().map(|part| digits(part).map(|value| (value.len(), value))).collect()
}

/// The newest copy Sylvia installed under `home`; never another Claude Code.
pub fn find_runtime(home: &Path) -> Option<PathBuf> {
    let directory = home.join("install");
    let entries = std::fs::read_dir(&directory).ok()?;
    let mut installed: Vec<(Vec<(usize, String)>, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(key) = name.to_str().and_then(version_key) else { continue };
        let candidate = entry.path().join(executable_name());
        if candidate.is_file() {
            installed.push((key, candidate));
        }
    }
    let compare_paths = |a: &PathBuf, b: &PathBuf| {
        if cfg!(windows) {
            a.to_string_lossy().to_lowercase().cmp(&b.to_string_lossy().to_lowercase())
        } else {
            a.cmp(b)
        }
    };
    let best = installed
        .into_iter()
        .max_by(|(a, path_a), (b, path_b)| a.cmp(b).then_with(|| compare_paths(path_a, path_b)))?;
    std::path::absolute(&best.1).ok()
}

/// The version in `claude --version`'s output: `N.N.N (Claude Code)` and trailing space.
fn parse_version_line(stdout: &str) -> Option<(String, String, String)> {
    let (version, rest) = stdout.split_once(" (Claude Code)")?;
    if !rest.chars().all(sylvia_base::text::is_space) {
        return None;
    }
    let parts: Vec<&str> = version.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    Some((digits(parts[0])?, digits(parts[1])?, digits(parts[2])?))
}

pub(super) fn connection(message: &str) -> ProviderError {
    ProviderError::connection(message, None)
}

/// The version `claude --version` reported, or why it cannot be used.
pub fn parse_runtime_version(run: Result<Captured, RunError>) -> Result<String, ProviderError> {
    let run = run.map_err(|_| connection("The Claude executable could not report its version."))?;
    let damaged =
        || connection("Sylvia's copy of Claude Code is damaged. Install it again in Settings > Accounts.");
    if run.code != Some(0) {
        return Err(damaged());
    }
    let (major, minor, patch) = parse_version_line(&run.stdout).ok_or_else(damaged)?;
    let number = |text: &str| text.parse::<u64>().unwrap_or(u64::MAX);
    if (number(&major), number(&minor), number(&patch)) < MINIMUM_VERSION {
        return Err(connection(&format!(
            "Claude Code {MINIMUM_VERSION_TEXT} or later is required. Update Sylvia's copy in Settings > Accounts."
        )));
    }
    Ok(format!("{major}.{minor}.{patch}"))
}

/// How long one `claude --version` may run before Sylvia stops waiting for its answer.
pub const VERSION_CHECK_LIMIT: Duration = Duration::from_secs(10);

/// What the version check before a step found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepVersion {
    /// The executable reports a supported version: now, or earlier for the same unchanged file.
    Supported(String),
    /// `claude --version` gave no answer within its limit. On a busy machine starting a process
    /// can take that long; it says nothing about the provider, so the step goes ahead and Claude
    /// Code's own start decides.
    Unanswered,
}

/// The file an answer belongs to. A replaced or updated executable has a new size or
/// modification time (an update installs a new version folder, so a new path), and is checked
/// again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CheckedFile {
    path: PathBuf,
    len: u64,
    modified: Option<SystemTime>,
}

impl CheckedFile {
    fn of(executable: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(executable).ok()?;
        Some(Self { path: executable.to_owned(), len: metadata.len(), modified: metadata.modified().ok() })
    }
}

/// The supported versions checked so far in this owner, one per executable path.
static CHECKED_VERSIONS: Mutex<Vec<(CheckedFile, String)>> = Mutex::new(Vec::new());

/// The version check before a step: `claude --version` once per unchanged executable file, not
/// before every step. A check that gives no answer within `limit` is
/// [`StepVersion::Unanswered`], not a failure; an executable that cannot be started, is damaged
/// or is too old fails as a local runtime problem, in words that say so.
pub fn step_version(executable: &Path, home: &Path, limit: Duration) -> Result<StepVersion, ProviderError> {
    let file = CheckedFile::of(executable);
    if let Some(file) = &file {
        let checked = CHECKED_VERSIONS.lock().expect("version check lock");
        if let Some((_, version)) = checked.iter().find(|(known, _)| known == file) {
            return Ok(StepVersion::Supported(version.clone()));
        }
    }
    let run = match runtime_process::run_captured(
        &executable.as_os_str().to_owned(),
        &["--version".into()],
        &native_environment(home),
        limit,
    ) {
        Err(RunError::Timeout) => return Ok(StepVersion::Unanswered),
        Err(RunError::Start(_)) => return Err(cannot_start()),
        Ok(run) => run,
    };
    let version = parse_runtime_version(Ok(run)).map_err(ProviderError::at_local_runtime)?;
    if let Some(file) = file {
        let mut checked = CHECKED_VERSIONS.lock().expect("version check lock");
        checked.retain(|(known, _)| known.path != file.path);
        checked.push((file, version.clone()));
    }
    Ok(StepVersion::Supported(version))
}

/// Claude Code could not be started on this machine: a local runtime failure.
pub(super) fn cannot_start() -> ProviderError {
    connection("The Claude runtime could not start.").at_local_runtime()
}

/// The native protocol prerequisite, without sign-in or a model request.
pub fn runtime_version(executable: &Path, home: &Path) -> Result<String, ProviderError> {
    parse_runtime_version(runtime_process::run_captured(
        &executable.as_os_str().to_owned(),
        &["--version".into()],
        &native_environment(home),
        VERSION_CHECK_LIMIT,
    ))
}

const AUTH_METHODS: [&str; 6] =
    ["none", "claude.ai", "oauth_token", "api_key", "api_key_helper", "third_party"];

/// `claude auth status`'s report, allowlisted fields only: `signed_in`, `auth_method` and
/// `billing`.
pub fn parse_authentication_status(run: Result<Captured, RunError>) -> Result<JsonMap, ProviderError> {
    let failed = || connection("Claude could not report its sign-in status.");
    let run = run.map_err(|_| failed())?;
    let raw = sylvia_base::json::loads(&run.stdout).map_err(|_| failed())?;
    let Json::Object(raw) = raw else { return Err(failed()) };
    if !matches!(run.code, Some(0 | 1)) {
        return Err(failed());
    }
    if let Some(value @ (Json::Array(_) | Json::Object(_))) = raw.get("authMethod") {
        return Err(ProviderError::new(
            ErrorKind::Internal,
            format!("a JSON {} cannot be a key", crate::json_value::json_type(value)),
        ));
    }
    let method = raw.get("authMethod").and_then(Json::as_str).filter(|method| AUTH_METHODS.contains(method));
    let signed_in = raw.get("loggedIn") == Some(&Json::Bool(true)) && run.code == Some(0);
    let billing = match method {
        Some("claude.ai") => "subscription",
        Some("api_key" | "api_key_helper") => "api",
        _ => "unknown",
    };
    let mut status = JsonMap::new();
    status.insert("signed_in".into(), Json::Bool(signed_in));
    status.insert("auth_method".into(), method.map_or(Json::Null, |method| Json::String(method.into())));
    status.insert("billing".into(), Json::String(billing.into()));
    Ok(status)
}

/// Whether Sylvia's copy is signed in, and how.
pub fn authentication_status(executable: &Path, home: &Path) -> Result<JsonMap, ProviderError> {
    let command = native_auth_command(executable, "status");
    parse_authentication_status(runtime_process::run_captured(
        &command[0],
        &command[1..],
        &native_environment(home),
        Duration::from_secs(10),
    ))
}

// ── One process ───────────────────────────────────────────────────────────────────────────

/// One item [`ClaudeConnection`] hands its reader.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEvent {
    /// A protocol event (a JSON object).
    Event(JsonMap),
    /// The stream failed.
    Failed(ProviderError),
    /// The process's output ended.
    Exited,
}

/// Exactly one native process, with every stdio frame and pending reader bounded. A clone is a
/// handle to the same process.
#[derive(Clone)]
pub struct ClaudeConnection {
    inner: Arc<Inner>,
}

struct Inner {
    executable: PathBuf,
    workspace: PathBuf,
    arguments: Vec<OsString>,
    environment: Vec<(OsString, OsString)>,
    child: Mutex<Option<Child>>,
    stdin: Mutex<Option<ChildStdin>>,
    sender: SyncSender<RuntimeEvent>,
    events: Mutex<Receiver<RuntimeEvent>>,
    stopped: AtomicBool,
    reader: Mutex<Option<JoinHandle<()>>>,
}

impl Inner {
    /// Wait for room while the connection is open.
    fn enqueue(&self, mut event: RuntimeEvent) {
        while !self.stopped.load(Ordering::SeqCst) {
            match self.sender.try_send(event) {
                Ok(()) | Err(TrySendError::Disconnected(_)) => return,
                Err(TrySendError::Full(back)) => {
                    event = back;
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
    }

    fn read(&self, stdout: std::process::ChildStdout) {
        let mut lines = TextLines::new(stdout);
        let invalid = || {
            RuntimeEvent::Failed(ProviderError::new(
                ErrorKind::InvalidResponse,
                "Claude returned an invalid runtime stream.",
            ))
        };
        while !self.stopped.load(Ordering::SeqCst) {
            let line = match lines.read_line(Some(MAX_FRAME_BYTES + 1)) {
                Ok(Some(line)) => line,
                Ok(None) => break,
                Err(LineError::Io(_) | LineError::Decode) => {
                    self.enqueue(invalid());
                    break;
                }
            };
            if line.len() > MAX_FRAME_BYTES || !line.ends_with('\n') {
                self.enqueue(invalid());
                break;
            }
            let Ok(Json::Object(event)) = sylvia_base::json::loads(&line) else {
                self.enqueue(invalid());
                break;
            };
            if event.get("type").and_then(Json::as_str) == Some("tool_progress") {
                // Heartbeats while a Sylvia call waits; Sylvia never reads them.
                continue;
            }
            self.enqueue(RuntimeEvent::Event(event));
        }
        self.enqueue(RuntimeEvent::Exited);
    }
}

impl ClaudeConnection {
    pub fn new(
        executable: &Path,
        workspace: &Path,
        arguments: Vec<OsString>,
        environment: Vec<(OsString, OsString)>,
    ) -> Self {
        let (sender, events) = mpsc::sync_channel(EVENT_LIMIT);
        Self {
            inner: Arc::new(Inner {
                executable: executable.to_owned(),
                workspace: workspace.to_owned(),
                arguments,
                environment,
                child: Mutex::new(None),
                stdin: Mutex::new(None),
                sender,
                events: Mutex::new(events),
                stopped: AtomicBool::new(false),
                reader: Mutex::new(None),
            }),
        }
    }

    /// Start the official binary, with native auth and no inherited API-key override.
    pub fn start(&self) -> Result<(), ProviderError> {
        let inner = &self.inner;
        if inner.stopped.load(Ordering::SeqCst) {
            return Ok(());
        }
        let program = inner.executable.as_os_str().to_owned();
        let mut child = runtime_process::spawn(&Spawn {
            program: &program,
            arguments: &inner.arguments,
            workspace: &inner.workspace,
            environment: &inner.environment,
            dies_with_owner: true,
        })
        .map_err(|_| cannot_start())?;
        let stdout = child.stdout.take().expect("a piped stdout");
        *inner.stdin.lock().expect("stdin lock") = child.stdin.take();
        *inner.child.lock().expect("child lock") = Some(child);
        let reader = Arc::clone(inner);
        *inner.reader.lock().expect("reader lock") = Some(
            std::thread::Builder::new()
                .name("sylvia-claude-reader".into())
                .spawn(move || reader.read(stdout))
                .expect("the reader thread starts"),
        );
        if inner.stopped.load(Ordering::SeqCst) {
            self.close();
        }
        Ok(())
    }

    /// One protocol frame, without its private payload in any failure.
    pub fn write(&self, message: &Json) -> Result<(), ProviderError> {
        let mut stdin = self.inner.stdin.lock().expect("stdin lock");
        let running = self.inner.child.lock().expect("child lock").is_some();
        let Some(pipe) = stdin.as_mut().filter(|_| running && !self.inner.stopped.load(Ordering::SeqCst))
        else {
            return Err(connection("The Claude runtime has stopped."));
        };
        pipe.write_all(&runtime_process::frame(message))
            .and_then(|()| pipe.flush())
            .map_err(|_| connection("The Claude runtime connection closed."))
    }

    /// The next event; fails closed on the end of output, a malformed frame or inactivity.
    pub fn next_event(&self, timeout: Duration) -> Result<JsonMap, ProviderError> {
        let events = self.inner.events.lock().expect("events lock");
        match events.recv_timeout(timeout) {
            Ok(RuntimeEvent::Event(event)) => Ok(event),
            Ok(RuntimeEvent::Failed(error)) => Err(error),
            Ok(RuntimeEvent::Exited) | Err(RecvTimeoutError::Disconnected) => {
                Err(connection("Claude exited before completing its response. Saved work is kept."))
            }
            Err(RecvTimeoutError::Timeout) => {
                Err(ProviderError::new(ErrorKind::Timeout, "Claude stopped responding. Saved work is kept."))
            }
        }
    }

    /// What the process wrote that has not been read, without waiting ([`RuntimeEvent::Exited`]
    /// once it has exited).
    pub fn drain(&self) -> Vec<RuntimeEvent> {
        let events = self.inner.events.lock().expect("events lock");
        let mut drained = Vec::new();
        while let Ok(event) = events.try_recv() {
            let exited = event == RuntimeEvent::Exited;
            drained.push(event);
            if exited {
                break;
            }
        }
        if drained.is_empty() {
            if let Some(child) = self.inner.child.lock().expect("child lock").as_mut() {
                if runtime_process::exited(child) {
                    drained.push(RuntimeEvent::Exited);
                }
            }
        }
        drained
    }

    /// Collect this process only; never stop, sign out or look for other Claude sessions.
    pub fn close(&self) {
        let inner = &self.inner;
        inner.stopped.store(true, Ordering::SeqCst);
        if let Some(child) = inner.child.lock().expect("child lock").as_mut() {
            runtime_process::stop(child);
        }
        inner.stdin.lock().expect("stdin lock").take();
        let reader = inner.reader.lock().expect("reader lock").take();
        if let Some(reader) = reader {
            if reader.thread().id() != std::thread::current().id() {
                let started = Instant::now();
                while !reader.is_finished() && started.elapsed() < Duration::from_secs(1) {
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        }
        let _ = inner.sender.try_send(RuntimeEvent::Exited);
    }

    /// The process id, while it runs.
    pub fn process_id(&self) -> Option<u32> {
        self.inner.child.lock().expect("child lock").as_ref().map(Child::id)
    }
}

// ── Kept processes ────────────────────────────────────────────────────────────────────────

/// Read for every request.
pub const PROCESS_SWITCH: &str = "SYLVIA_CLAUDE_PROCESS";
pub const PERSISTENT: &str = "persistent";
pub const PER_STEP: &str = "per-step";
const PER_STEP_VALUES: [&str; 3] = [PER_STEP, "per_step", "step"];
/// The audit's `persist_session` value for a kept process's session file.
pub const KEPT_SESSION: &str = "kept_until_process_closes";
/// Idle processes kept at once; the least recently used closes first.
pub const KEPT_PROCESS_LIMIT: usize = 4;
/// How long an idle process is kept.
pub const KEPT_PROCESS_IDLE_SECONDS: f64 = 1800.0;
/// How every sealed host record starts.
const SEAL_START: &str = "[host-seal ";
/// Kept files are touched this often, so another owner's sweep (of files unchanged for 15
/// minutes) leaves them.
const KEEPALIVE_SECONDS: f64 = 600.0;

/// [`PERSISTENT`] unless `SYLVIA_CLAUDE_PROCESS` asks for per-step.
pub fn process_setting(value: Option<&str>) -> &'static str {
    let value = sylvia_base::text::casefold(sylvia_base::text::strip(value.unwrap_or("")));
    if PER_STEP_VALUES.contains(&value.as_str()) {
        PER_STEP
    } else {
        PERSISTENT
    }
}

/// A kept process cannot serve this request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContinuationMismatch {
    /// A code for the audit.
    pub reason: &'static str,
}

fn mismatch(reason: &'static str) -> ContinuationMismatch {
    ContinuationMismatch { reason }
}

/// Runs once after `seconds` unless cancelled first.
pub(crate) struct Timer {
    cancelled: Arc<(Mutex<bool>, Condvar)>,
}

impl Timer {
    pub(crate) fn start(seconds: f64, action: impl FnOnce() + Send + 'static) -> Self {
        let cancelled = Arc::new((Mutex::new(false), Condvar::new()));
        let flag = Arc::clone(&cancelled);
        std::thread::Builder::new()
            .name("sylvia-claude-kept-timer".into())
            .spawn(move || {
                let (lock, wake) = &*flag;
                let deadline = Instant::now() + Duration::from_secs_f64(seconds.max(0.0));
                let mut stopped = lock.lock().expect("timer lock");
                while !*stopped {
                    let now = Instant::now();
                    if now >= deadline {
                        break;
                    }
                    stopped = wake.wait_timeout(stopped, deadline - now).expect("timer lock").0;
                }
                if !*stopped {
                    drop(stopped);
                    action();
                }
            })
            .expect("the timer thread starts");
        Self { cancelled }
    }

    pub(crate) fn cancel(&self) {
        let (lock, wake) = &*self.cancelled;
        *lock.lock().expect("timer lock") = true;
        wake.notify_all();
    }
}

/// What a kept process holds and is waiting on, which the provider updates as it serves.
#[derive(Debug, Default, Clone)]
pub struct KeptState {
    /// The Anthropic-form messages of the last request it served, as Sylvia sent them.
    pub held: Vec<Json>,
    /// The text the model streamed in its last reply (before its call, if it made one).
    pub spoken: String,
    /// The `tools/call` control request the process is waiting on, if any.
    pub pending: Option<JsonMap>,
    pub call_id: String,
    pub call_arguments: Json,
    /// The per-model usage the process has reported over its life.
    pub model_usage: JsonMap,
}

/// A callback run when a kept process closes.
pub type OnClose = Box<dyn Fn(&KeptProcess) + Send + Sync>;

/// One idle Claude Code process and what it holds.
pub struct KeptProcess {
    pub connection: ClaudeConnection,
    pub home: PathBuf,
    pub model: String,
    pub system: String,
    pub tools_key: String,
    pub session_id: String,
    pub step: PathBuf,
    pub config: PathBuf,
    pub cache: Option<PathBuf>,
    pub state: Mutex<KeptState>,
    idle_since: Mutex<Instant>,
    timer: Mutex<Option<Timer>>,
    keepalive: Mutex<Option<Timer>>,
    closed: AtomicBool,
    on_close: Mutex<Vec<OnClose>>,
}

impl KeptProcess {
    #[expect(
        clippy::too_many_arguments,
        reason = "takes each input separately; not yet grouped into a parameter struct"
    )]
    pub fn new(
        connection: ClaudeConnection,
        home: &Path,
        model: &str,
        system: &str,
        tools_key: &str,
        session_id: &str,
        step: &Path,
        config: &Path,
        cache: Option<&Path>,
        state: KeptState,
    ) -> Arc<Self> {
        Arc::new(Self {
            connection,
            home: home.to_owned(),
            model: model.to_owned(),
            system: system.to_owned(),
            tools_key: tools_key.to_owned(),
            session_id: session_id.to_owned(),
            step: step.to_owned(),
            config: config.to_owned(),
            cache: cache.map(Path::to_owned),
            state: Mutex::new(state),
            idle_since: Mutex::new(Instant::now()),
            timer: Mutex::new(None),
            keepalive: Mutex::new(None),
            closed: AtomicBool::new(false),
            on_close: Mutex::new(Vec::new()),
        })
    }

    pub fn on_close(&self, callback: OnClose) {
        self.on_close.lock().expect("callback lock").push(callback);
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// Close once: the connection, then every callback (a failing one is ignored).
    pub fn close(&self) {
        if self.closed.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_timers();
        self.connection.close();
        for callback in self.on_close.lock().expect("callback lock").iter() {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| callback(self)));
        }
    }

    /// Keep this process's files recent for other owners' sweeps.
    pub fn touch(&self) {
        let now = SystemTime::now();
        let mut paths = vec![self.step.clone()];
        let projects = self.config.join("projects");
        if let Ok(entries) = std::fs::read_dir(&projects) {
            for entry in entries.flatten() {
                let candidate = entry.path().join(format!("{}.jsonl", self.session_id));
                if candidate.exists() {
                    paths.push(candidate);
                }
            }
        }
        for path in paths {
            let _ = set_times(&path, now);
        }
    }

    fn stop_timers(&self) {
        for slot in [&self.timer, &self.keepalive] {
            if let Some(timer) = slot.lock().expect("timer lock").take() {
                timer.cancel();
            }
        }
    }

    fn held_first(&self) -> Option<Json> {
        self.state.lock().expect("state lock").held.first().cloned()
    }
}

/// Set a file's or a folder's access and modification times.
pub fn set_times(path: &Path, now: SystemTime) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_BACKUP_SEMANTICS`: needed to open a folder.
        const BACKUP_SEMANTICS: u32 = 0x0200_0000;
        options.write(true).custom_flags(BACKUP_SEMANTICS);
    }
    #[cfg(not(windows))]
    options.read(true);
    options.open(path)?.set_times(std::fs::FileTimes::new().set_accessed(now).set_modified(now))
}

struct Pool {
    /// Least recently used first.
    idle: Vec<Arc<KeptProcess>>,
    generations: Vec<(PathBuf, u64)>,
}

impl Pool {
    fn generation(&self, home: &Path) -> u64 {
        self.generations.iter().find(|(existing, _)| existing == home).map_or(0, |(_, value)| *value)
    }
}

/// The process-wide idle Claude Code processes, matched by home, model, system and tools.
pub struct KeptProcesses {
    limit: usize,
    idle_seconds: f64,
    pool: Mutex<Pool>,
}

fn stop_timers(kept: &[Arc<KeptProcess>]) {
    for each in kept {
        each.stop_timers();
    }
}

impl KeptProcesses {
    pub fn new(limit: usize, idle_seconds: f64) -> Arc<Self> {
        Arc::new(Self {
            limit,
            idle_seconds,
            pool: Mutex::new(Pool { idle: Vec::new(), generations: Vec::new() }),
        })
    }

    /// How many processes are kept.
    pub fn len(&self) -> usize {
        self.pool.lock().expect("pool lock").idle.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// How many times `home` has been released; a process planned before a release is not kept.
    pub fn generation(&self, home: &Path) -> u64 {
        self.pool.lock().expect("pool lock").generation(home)
    }

    /// Remove the process this request extends, and the processes now to close (another home,
    /// idle too long, or this model and system starting like this request without being
    /// extended by it).
    pub fn take(
        &self,
        home: &Path,
        model: &str,
        system: &str,
        tools_key: &str,
        history: &[Json],
    ) -> (Option<Arc<KeptProcess>>, Vec<Arc<KeptProcess>>) {
        let now = Instant::now();
        let mut pool = self.pool.lock().expect("pool lock");
        let mut close: Vec<Arc<KeptProcess>> = pool
            .idle
            .iter()
            .filter(|kept| {
                kept.home != home
                    || now.duration_since(*kept.idle_since.lock().expect("idle lock")).as_secs_f64()
                        >= self.idle_seconds
            })
            .cloned()
            .collect();
        let candidates: Vec<Arc<KeptProcess>> = pool
            .idle
            .iter()
            .filter(|kept| !close.iter().any(|closing| Arc::ptr_eq(closing, kept)))
            .cloned()
            .collect();
        let chosen = candidates
            .iter()
            .rev()
            .find(|kept| {
                kept.model == model
                    && kept.system == system
                    && kept.tools_key == tools_key
                    && extends(history, &kept.state.lock().expect("state lock").held)
            })
            .cloned();
        if chosen.is_none() {
            close.extend(
                candidates
                    .iter()
                    .filter(|kept| {
                        kept.model == model
                            && kept.system == system
                            && kept.held_first().as_ref() == history.first()
                    })
                    .cloned(),
            );
        }
        pool.idle = candidates
            .into_iter()
            .filter(|kept| {
                !chosen.as_ref().is_some_and(|chosen| Arc::ptr_eq(chosen, kept))
                    && !close.iter().any(|closing| Arc::ptr_eq(closing, kept))
            })
            .collect();
        stop_timers(&close);
        if let Some(chosen) = &chosen {
            chosen.stop_timers();
        }
        (chosen, close)
    }

    /// Why a request that [`Self::take`] found no process for starts a fresh one, given the
    /// processes `take` closed: `kept_not_extended` when one of them was this home's (idle too
    /// long, or not extended by the request), `none_kept` when there was none to continue (the
    /// conversation's first step, or the reply before was not kept, and its own record says why).
    pub fn fresh_reason(home: &Path, closed: &[Arc<KeptProcess>]) -> &'static str {
        if closed.iter().any(|kept| kept.home == home) {
            "kept_not_extended"
        } else {
            "none_kept"
        }
    }

    /// Hold an idle process; returns the processes to close, including it when refused (its
    /// home was released since `generation`).
    pub fn keep(self: &Arc<Self>, kept: Arc<KeptProcess>, generation: u64) -> Vec<Arc<KeptProcess>> {
        let mut pool = self.pool.lock().expect("pool lock");
        if generation != pool.generation(&kept.home) {
            return vec![kept];
        }
        *kept.idle_since.lock().expect("idle lock") = Instant::now();
        pool.idle.push(Arc::clone(&kept));
        let excess = pool.idle.len().saturating_sub(self.limit);
        let evicted: Vec<Arc<KeptProcess>> =
            if self.limit > 0 { pool.idle[..excess].to_vec() } else { pool.idle.clone() };
        pool.idle.drain(..evicted.len());
        stop_timers(&evicted);
        if !evicted.iter().any(|each| Arc::ptr_eq(each, &kept)) {
            let pool_handle = Arc::clone(self);
            let expiring = Arc::clone(&kept);
            *kept.timer.lock().expect("timer lock") =
                Some(Timer::start(self.idle_seconds, move || pool_handle.expire(&expiring)));
            self.schedule_keepalive(&kept);
        }
        evicted
    }

    fn schedule_keepalive(self: &Arc<Self>, kept: &Arc<KeptProcess>) {
        let pool_handle = Arc::clone(self);
        let ticking = Arc::clone(kept);
        let timer = Timer::start(KEEPALIVE_SECONDS, move || {
            {
                let pool = pool_handle.pool.lock().expect("pool lock");
                if !pool.idle.iter().any(|each| Arc::ptr_eq(each, &ticking)) {
                    return;
                }
                pool_handle.schedule_keepalive(&ticking);
            }
            ticking.touch();
        });
        *kept.keepalive.lock().expect("keepalive lock") = Some(timer);
    }

    fn expire(&self, kept: &Arc<KeptProcess>) {
        {
            let mut pool = self.pool.lock().expect("pool lock");
            let Some(position) = pool.idle.iter().position(|each| Arc::ptr_eq(each, kept)) else { return };
            pool.idle.remove(position);
        }
        kept.close();
    }

    /// Remove idle processes of a home (and model); a busy one there is not kept afterwards
    /// (its home's generation moves on). With no home, every home.
    pub fn release(&self, home: Option<&Path>, model: Option<&str>) -> Vec<Arc<KeptProcess>> {
        let mut pool = self.pool.lock().expect("pool lock");
        let homes: Vec<PathBuf> = match home {
            Some(home) => vec![home.to_owned()],
            None => {
                let mut homes: Vec<PathBuf> = pool.idle.iter().map(|kept| kept.home.clone()).collect();
                homes.extend(pool.generations.iter().map(|(home, _)| home.clone()));
                homes.sort();
                homes.dedup();
                homes
            }
        };
        for each in homes {
            match pool.generations.iter_mut().find(|(existing, _)| *existing == each) {
                Some(slot) => slot.1 += 1,
                None => pool.generations.push((each, 1)),
            }
        }
        let released: Vec<Arc<KeptProcess>> = pool
            .idle
            .iter()
            .filter(|kept| {
                home.is_none_or(|home| kept.home == home) && model.is_none_or(|model| kept.model == model)
            })
            .cloned()
            .collect();
        pool.idle.retain(|kept| !released.iter().any(|each| Arc::ptr_eq(each, kept)));
        stop_timers(&released);
        released
    }

    /// The models of the kept processes.
    pub fn models(&self) -> std::collections::BTreeSet<String> {
        self.pool.lock().expect("pool lock").idle.iter().map(|kept| kept.model.clone()).collect()
    }

    pub fn close_all(&self) {
        for kept in self.release(None, None) {
            kept.close();
        }
    }
}

/// The owner's one pool.
pub fn kept_processes() -> &'static Arc<KeptProcesses> {
    static POOL: OnceLock<Arc<KeptProcesses>> = OnceLock::new();
    POOL.get_or_init(|| KeptProcesses::new(KEPT_PROCESS_LIMIT, KEPT_PROCESS_IDLE_SECONDS))
}

/// Close kept processes of a home, or of these models; how many closed.
pub fn release_kept_processes(home: Option<&Path>, models: Option<&[String]>) -> usize {
    let pool = kept_processes();
    let released: Vec<Arc<KeptProcess>> = match models {
        None => pool.release(home, None),
        Some(models) => {
            let unique: std::collections::BTreeSet<&String> = models.iter().collect();
            unique.into_iter().flat_map(|model| pool.release(home, Some(model))).collect()
        }
    };
    for kept in &released {
        kept.close();
    }
    released.len()
}

/// Close every kept process. The owner calls it at shutdown.
pub fn close_all() {
    kept_processes().close_all();
}

// ── Continuation ──────────────────────────────────────────────────────────────────────────

/// Why [`continuation`] gave no delivery: the request does not continue what the process holds,
/// or a message was malformed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContinuationError {
    Mismatch(ContinuationMismatch),
    Raw(String),
}

impl From<ContinuationMismatch> for ContinuationError {
    fn from(mismatch: ContinuationMismatch) -> Self {
        Self::Mismatch(mismatch)
    }
}

impl From<crate::json_value::Malformed> for ContinuationError {
    fn from(error: crate::json_value::Malformed) -> Self {
        Self::Raw(error.0)
    }
}

type Continued<T> = Result<T, ContinuationError>;

/// Without cache markers, which move between requests and are not content.
fn plain(value: &Json) -> Json {
    match value {
        Json::Object(map) => Json::Object(
            map.iter()
                .filter(|(key, _)| *key != "cache_control")
                .map(|(key, value)| (key.clone(), plain(value)))
                .collect(),
        ),
        Json::Array(items) => Json::Array(items.iter().map(plain).collect()),
        other => other.clone(),
    }
}

/// Equal once cache markers are dropped, compared as sorted JSON text.
fn same(a: &Json, b: &Json) -> bool {
    let dump = |value: &Json| {
        sylvia_base::json::dumps(&plain(value), sylvia_base::json::Dump::DEFAULT.sorted(true).ascii(false))
    };
    dump(a) == dump(b)
}

/// Longer, and starting with exactly what is held.
pub fn extends(history: &[Json], held: &[Json]) -> bool {
    history.len() > held.len() && history.iter().zip(held).all(|(a, b)| same(a, b))
}

/// A field of an object; any other value is malformed.
fn get<'a>(value: &'a Json, key: &str) -> Continued<Option<&'a Json>> {
    match value {
        Json::Object(map) => Ok(map.get(key)),
        other => Err(crate::json_value::Malformed::no_field(other, "get").into()),
    }
}

/// Text as one text block, a list of objects as it is.
fn blocks(content: Option<&Json>) -> Continued<Vec<Json>> {
    match content {
        Some(Json::String(text)) => Ok(vec![text_block(Json::String(text.clone()))]),
        Some(Json::Array(items)) if items.iter().all(Json::is_object) => Ok(items.clone()),
        _ => Err(mismatch("content_not_deliverable").into()),
    }
}

fn is_type(block: &Json, kind: &str) -> bool {
    block.get("type").and_then(Json::as_str) == Some(kind)
}

/// The text of the text blocks, joined.
fn text_of(blocks: &[Json]) -> Continued<String> {
    let mut out = String::new();
    for (index, block) in blocks.iter().filter(|block| is_type(block, "text")).enumerate() {
        match block.get("text") {
            None => {}
            Some(Json::String(text)) => out.push_str(text),
            Some(other) => {
                return Err(ContinuationError::Raw(format!(
                    "item {index} is a JSON {}, not text",
                    crate::json_value::json_type(other)
                )))
            }
        }
    }
    Ok(out)
}

/// Every string inside a value.
fn strings(value: &Json) -> Vec<String> {
    match value {
        Json::String(text) => vec![text.clone()],
        Json::Object(map) => map.values().flat_map(strings).collect(),
        Json::Array(items) => items.iter().flat_map(strings).collect(),
        _ => Vec::new(),
    }
}

fn text_block(text: Json) -> Json {
    let mut block = JsonMap::new();
    block.insert("type".into(), Json::String("text".into()));
    block.insert("text".into(), text);
    Json::Object(block)
}

/// Whether a text value starts with `prefix`; any other value is malformed.
fn starts_with(text: &Json, prefix: &str) -> Continued<bool> {
    match text {
        Json::String(text) => Ok(text.starts_with(prefix)),
        other => Err(crate::json_value::Malformed::no_field(other, "startswith").into()),
    }
}

/// A user message's text blocks, without the ledger's sealed continue record.
fn text_blocks_after(content: Option<&Json>, skip: &str) -> Continued<Vec<Json>> {
    let mut out = Vec::new();
    for block in blocks(content)? {
        if !is_type(&block, "text") {
            return Err(mismatch("content_not_deliverable").into());
        }
        let text = block.get("text").cloned().unwrap_or_else(|| Json::String(String::new()));
        if !skip.is_empty() && starts_with(&text, SEAL_START)? {
            if let Json::String(value) = &text {
                if value.ends_with(skip) {
                    continue;
                }
            }
        }
        out.push(text_block(text));
    }
    Ok(out)
}

/// What to write to a kept process for a request.
#[derive(Debug, Clone, PartialEq)]
pub enum Delivery {
    /// After a reply that ended in text: the stdin prompt's content blocks.
    Prompt(Vec<Json>),
    /// For a waiting call: the MCP tool result.
    Answer(JsonMap),
}

/// A prompt, or the waiting call's answer, or why the request does not continue exactly what
/// the process holds.
pub fn continuation(state: &KeptState, history: &[Json], continue_text: &str) -> Continued<Delivery> {
    let tail = history.get(state.held.len()..).unwrap_or_default();
    let role = |message: &Json| -> Continued<Option<String>> {
        Ok(get(message, "role")?.and_then(Json::as_str).map(str::to_owned))
    };
    let Some(first) = tail.first() else { return Err(mismatch("no_reply_copy").into()) };
    if role(first)?.as_deref() != Some("assistant") {
        return Err(mismatch("no_reply_copy").into());
    }
    let reply = blocks(get(first, "content")?)?;
    if text_of(&reply)? != state.spoken {
        return Err(mismatch("model_text_differs").into());
    }
    let calls: Vec<&Json> = reply.iter().filter(|block| is_type(block, "tool_use")).collect();
    if state.pending.is_none() {
        // The user messages after the reply are this request's prompt, together.
        let mut users = true;
        for message in tail.iter().skip(1) {
            users &= role(message)?.as_deref() == Some("user");
        }
        if !calls.is_empty() || tail.len() < 2 || !users {
            return Err(mismatch("tail_not_deliverable").into());
        }
        let mut content = Vec::new();
        for message in &tail[1..] {
            content.extend(text_blocks_after(get(message, "content")?, continue_text)?);
        }
        if content.is_empty() {
            return Err(mismatch("no_prompt").into());
        }
        return Ok(Delivery::Prompt(content));
    }
    let call_id = Json::String(state.call_id.clone());
    if calls.len() != 1 || !calls[0].get("id").is_some_and(|id| id == &call_id) {
        return Err(mismatch("no_call_result").into());
    }
    if tail.len() < 2 || role(&tail[1])?.as_deref() != Some("user") {
        return Err(mismatch("no_call_result").into());
    }
    let answer_blocks = blocks(get(&tail[1], "content")?)?;
    let Some((first_block, rest)) = answer_blocks.split_first() else {
        return Err(ContinuationError::Raw(
            "not enough values to unpack (expected at least 1, got 0)".into(),
        ));
    };
    if !is_type(first_block, "tool_result")
        || !first_block.get("tool_use_id").is_some_and(|id| id == &call_id)
    {
        return Err(mismatch("no_call_result").into());
    }
    let empty = Json::String(String::new());
    let result = blocks(Some(first_block.get("content").unwrap_or(&empty)))?;
    if result.iter().any(|block| !is_type(block, "text")) {
        return Err(mismatch("content_not_deliverable").into());
    }
    let mut known = vec![text_of(&result)?];
    known.extend(strings(&state.call_arguments));
    let mut extras = if rest.is_empty() {
        Vec::new()
    } else {
        text_blocks_after(Some(&Json::Array(rest.to_vec())), continue_text)?
    };
    for message in &tail[2..] {
        if role(message)?.as_deref() == Some("assistant") {
            // Sylvia's copy of narration the model wrote into the call is not sent again.
            let content = get(message, "content")?;
            let text = text_of(&blocks(content)?)?;
            if !text.is_empty()
                && known.contains(&text)
                && blocks(content)?.iter().all(|block| is_type(block, "text"))
            {
                continue;
            }
            return Err(mismatch("tail_not_deliverable").into());
        }
        extras.extend(text_blocks_after(get(message, "content")?, continue_text)?);
    }
    for block in &extras {
        let text = block.get("text").cloned().unwrap_or_else(|| empty.clone());
        if !starts_with(&text, SEAL_START)? {
            // The player's words after the call: they stay a real user message, so a fresh
            // process serves this request.
            return Err(mismatch("player_speech_after_call").into());
        }
    }
    let mut content: Vec<Json> = result
        .iter()
        .map(|block| text_block(block.get("text").cloned().unwrap_or_else(|| empty.clone())))
        .collect();
    content.extend(extras);
    let mut answer = JsonMap::new();
    answer.insert("content".into(), Json::Array(content));
    if crate::json_value::flag(first_block.get("is_error")) {
        answer.insert("isError".into(), Json::Bool(true));
    }
    Ok(Delivery::Answer(answer))
}
