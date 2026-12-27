//! Bounded, content-free owner diagnostics and deliberate local report snapshots.
//!
//! Only the constants below and the text of Sylvia's own source ([`crate::sentences`]) admit text
//! into automatic records. An error's message is looked up there, never kept: request ids,
//! arguments, names, paths and model or tool payloads never cross this boundary. The writer
//! owns two files: a 512 KiB snapshot (`diagnostics/runtime.jsonl`) and its 512 KiB atomic
//! replacement (`runtime.pending.jsonl`).
//!
//! The `runtime` field is `packaged` for a release build and `source` for a debug build.

use crate::sentences;
use crate::util::{python_round1, uuid4_hex};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};

pub const MAX_SNAPSHOT_BYTES: usize = 512 * 1024;
pub const MAX_STORAGE_BYTES: usize = 2 * MAX_SNAPSHOT_BYTES;
pub const MAX_RECORDS: usize = 512;
pub const MAX_AGE_SECONDS: f64 = 7.0 * 24.0 * 60.0 * 60.0;
const WRITE_INTERVAL: Duration = Duration::from_secs(1);
const RETRY_INTERVAL: Duration = Duration::from_secs(30);
/// The longest a closing owner waits for its last write. A busy disk can take seconds to confirm
/// one; a stuck disk must not keep Sylvia open.
const CLOSE_WAIT: Duration = Duration::from_secs(10);
/// `MAX_REPORT_TEXT`, in characters.
pub const MAX_REPORT_TEXT: usize = 4000;
pub const MAX_REPORT_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_CLIENT_FAULT_DELTA: i64 = 65535;
/// `2**31 - 1`, the largest count a record keeps.
const MAX_COUNT: i64 = 2_147_483_647;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

const EVENTS: &[&str] = &[
    "owner_started",
    "owner_stopped",
    "owner_interrupted",
    "owner_failed",
    "command_completed",
    "request_rejected",
    "provider_warning",
    "renderer_error",
    "renderer_rejection",
    // The page couldn't read the owner's answers for its controls, and drew them by their hints.
    "panel_options_unread",
    // One start-up step's duration before `ready`; its `operation` names the step.
    "startup_step",
];

/// The faults the page counts itself.
const CLIENT_FAULTS: &[&str] = &["renderer_error", "renderer_rejection", "panel_options_unread"];

/// The start-up steps a `startup_step` record names, in launch order.
pub const STARTUP_STEPS: &[&str] = &[
    // Taking the owner lock and the startup migrations, with any pre-migration backups.
    "startup_open_store",
    // A new profile's migrations from schema 3 to 12, with its pre-migration backup.
    "startup_prepare_storage",
    "startup_preinstall_srd",
    // Within it, when the SRD was installed: its validation, skipped for the pinned archive
    // (`preinstall`), or run in full.
    "startup_srd_validation_pinned",
    "startup_srd_validation_full",
    "startup_preinstall_riichi",
    "startup_builder_chats",
    "startup_purge_reconcile",
    // From the launch envelope to `ready`.
    "startup_total",
];

const ERROR_CODES: &[&str] = &[
    "command_rejected",
    "internal_error",
    "provider_error",
    "provider_private_deliberation",
    // A tool result longer than Claude Code gives the GM as text.
    "provider_result_over_limit",
    // A saved conversation with a tool call sent twice, or without its result, put right before it
    // went to the model.
    "provider_history_repaired",
    "context_compaction_failed",
    // A reply told to its end that its record refused to end.
    "reply_not_ended",
    // A reply that ended without an answer to the player's out-of-character message.
    "ooc_answer_not_given",
    "stale_character",
    "display_load_cancelled",
    "other_rejection",
    // A data folder on a drive the store refuses (`startup_refusal`).
    "data_folder_removable",
    "data_folder_network",
    "data_folder_memory",
    "data_folder_unsupported",
    "data_folder_unknown",
    "none",
];

const ERROR_TYPES: &[&str] = &[
    "OwnerProtocolError",
    "CommandRejected",
    "AuthorityError",
    "ConfigError",
    "ValueError",
    "TypeError",
    "RuntimeError",
    "KeyError",
    "OSError",
    "PermissionError",
    "FileNotFoundError",
    "TimeoutError",
    "MemoryError",
    "ContextCompactionError",
    "TokenLimitError",
    "ProviderContinuationRequiredError",
    "ProviderRefusalError",
    "ProviderPausedError",
    "ProviderOutputLimitError",
    "ProviderTimeoutError",
    "ModelCapacityError",
    "AuthenticationError",
    "RateLimitError",
    "ModelNotFoundError",
    "ProviderConnectionError",
    "InvalidRequestError",
    "IncompleteProviderStreamError",
    "InvalidToolArgumentsError",
    "InvalidResponseError",
    "ProviderUnavailableError",
    "ProviderError",
    "OtherError",
    "none",
];

/// The operations recorded under their own name.
fn is_operation(name: &str) -> bool {
    crate::method::Method::parse(name).is_some_and(crate::method::Method::diagnostics)
        || STARTUP_STEPS.contains(&name)
}

/// The compiled-in copy of a record's event, operation, error code or error type.
pub fn known(text: &str) -> Option<&'static str> {
    let listed = [EVENTS, ERROR_CODES, ERROR_TYPES, STARTUP_STEPS, OTHERS];
    listed
        .iter()
        .find_map(|list| list.iter().copied().find(|known| *known == text))
        .or_else(|| crate::method::Method::parse(text).map(crate::method::Method::name))
        .or_else(|| sentences::code(text))
        .or_else(|| sentences::class(text))
}

/// A kept warning or error, in the compiled words of the lists above and of [`crate::sentences`].
#[derive(Debug)]
pub struct KeptFault {
    pub event: Option<&'static str>,
    pub operation: Option<&'static str>,
    pub error_code: Option<&'static str>,
    pub error_type: Option<&'static str>,
    /// Which of Sylvia's own sentences the error said.
    pub said: Option<sentences::Said>,
    /// Whether the operation failed, and not only warned.
    pub failed: bool,
    pub last_seen: f64,
    pub count: i64,
}

impl KeptFault {
    fn is_the_same(&self, other: &Self) -> bool {
        let what =
            |fault: &Self| (fault.event, fault.operation, fault.error_code, fault.error_type, fault.said);
        what(self) == what(other)
    }
}

/// What a record says for a value none of the lists has.
const OTHERS: &[&str] = &["other_operation", "other_rejection", "OtherError"];

/// The value when it is one of `choices`, otherwise the fallback.
fn choice(value: Option<&Json>, choices: impl Fn(&str) -> bool, fallback: &str) -> String {
    match value {
        Some(Json::String(text)) if choices(text) => text.clone(),
        _ => fallback.to_owned(),
    }
}

/// A finite, non-negative number clamped to `maximum` and rounded to 0.1, else 0.0. Booleans are
/// not numbers here.
fn number(value: Option<&Json>, maximum: f64) -> f64 {
    let Some(Json::Number(value)) = value else { return 0.0 };
    let Some(numeric) = value.as_f64() else { return 0.0 };
    if !numeric.is_finite() {
        return 0.0;
    }
    python_round1(numeric.min(maximum).max(0.0))
}

fn float(value: f64) -> Json {
    serde_json::Number::from_f64(value).map_or(Json::Null, Json::Number)
}

/// The fixed OS name for a Rust `target_os` (`std::env::consts::OS`): `win32`, `linux` or
/// `darwin`; anything else is `other`.
pub fn os_name(target_os: &str) -> &'static str {
    match target_os {
        "windows" => "windows",
        "linux" => "linux",
        "macos" => "macos",
        _ => "other",
    }
}

/// A fixed OS name and, on Windows, the numeric OS version.
pub fn platform() -> Json {
    let mut result = JsonMap::new();
    result.insert("os".into(), os_name(std::env::consts::OS).into());
    #[cfg(windows)]
    {
        let version = windows_version::OsVersion::current();
        result.insert("major".into(), version.major.into());
        result.insert("minor".into(), version.minor.into());
        result.insert("build".into(), version.build.into());
    }
    Json::Object(result)
}

pub fn runtime() -> &'static str {
    if cfg!(debug_assertions) {
        "source"
    } else {
        "packaged"
    }
}

/// One compact ASCII JSON line per record.
pub fn encode(records: &[JsonMap]) -> Vec<u8> {
    let mut out = Vec::new();
    for row in records {
        out.extend_from_slice(json::dumps(&Json::Object(row.clone()), Dump::WIRE).as_bytes());
        out.push(b'\n');
    }
    out
}

/// `LocalDiagnostics._project(fields)`: every stored field constructed explicitly.
pub fn project(fields: &JsonMap) -> JsonMap {
    let event = choice(fields.get("event"), |text| EVENTS.contains(&text), "request_rejected");
    let outcome = choice(fields.get("outcome"), |text| text == "ok" || text == "error", "ok");
    let error_type = choice(
        fields.get("error_type"),
        |text| ERROR_TYPES.contains(&text) || sentences::class(text).is_some(),
        "OtherError",
    );
    let said = fields.get("message").and_then(Json::as_str).and_then(sentences::of_message);
    let severity = if outcome == "error" {
        "error"
    } else if event == "owner_interrupted" || event == "provider_warning" {
        "warning"
    } else {
        "info"
    };
    let mut row = JsonMap::new();
    row.insert("format".into(), 1.into());
    row.insert("event".into(), event.into());
    row.insert("app_version".into(), VERSION.into());
    row.insert("build_version".into(), VERSION.into());
    row.insert("runtime".into(), runtime().into());
    row.insert("platform".into(), platform());
    row.insert("operation".into(), choice(fields.get("operation"), is_operation, "other_operation").into());
    row.insert("outcome".into(), outcome.into());
    row.insert("severity".into(), severity.into());
    row.insert(
        "error_code".into(),
        choice(
            fields.get("error_code"),
            |text| ERROR_CODES.contains(&text) || sentences::code(text).is_some(),
            "other_rejection",
        )
        .into(),
    );
    row.insert("error_type".into(), error_type.into());
    row.insert("duration_ms".into(), float(number(fields.get("duration_ms"), 24.0 * 60.0 * 60.0 * 1000.0)));
    // Which of Sylvia's sentences the error said, with its blanks empty.
    if let Some(said) = said {
        row.insert("message".into(), said.text().into());
    }
    row
}

/// A `format` of 1: `1`, `1.0` and `true` all pass.
fn is_format_one(value: Option<&Json>) -> bool {
    match value {
        Some(Json::Bool(flag)) => *flag,
        Some(Json::Number(number)) => number.as_f64() == Some(1.0),
        _ => false,
    }
}

fn plain_number(value: Option<&Json>) -> Option<f64> {
    match value {
        Some(Json::Number(number)) => number.as_f64(),
        _ => None,
    }
}

fn is_identity(value: Option<&Json>) -> bool {
    value.and_then(Json::as_str).is_some_and(|text| {
        text.chars().count() == 32 && text.chars().all(|c| "0123456789abcdef".contains(c))
    })
}

/// The key of one retained record: loaded records by their identity, new ones by what they
/// aggregate over (one minute of matching outcomes in one owner session).
#[derive(Debug, Clone, PartialEq)]
enum Key {
    Loaded(String),
    Aggregate { session: String, minute: i64, fields: [String; 6] },
}

struct Inner {
    records: Vec<(Key, JsonMap)>,
    session: String,
    generation: u64,
    persisted: Option<u64>,
    storage: &'static str,
    pending_report: Option<(String, String)>,
    closed: bool,
    stop: bool,
    wake: bool,
}

/// What every [`LocalDiagnostics`] shares with its writer thread.
struct Shared {
    path: PathBuf,
    pending_path: PathBuf,
    clock: Box<dyn Fn() -> f64 + Send + Sync>,
    inner: Mutex<Inner>,
    woken: Condvar,
}

/// `LocalDiagnostics`: capture independent of disk I/O, with one bounded writer thread.
pub struct LocalDiagnostics {
    shared: Arc<Shared>,
    finished: Mutex<Option<mpsc::Receiver<()>>>,
}

/// A plain `ValueError(message)`: code `command_rejected`.
fn value_error(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("ValueError")
}

pub fn wall_clock() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |elapsed| elapsed.as_secs_f64())
}

impl LocalDiagnostics {
    pub fn new(storage_root: &Path) -> Self {
        Self::with_clock(storage_root, Box::new(wall_clock))
    }

    pub fn with_clock(storage_root: &Path, clock: Box<dyn Fn() -> f64 + Send + Sync>) -> Self {
        let path = storage_root.join("diagnostics").join("runtime.jsonl");
        let pending_path = path.with_file_name("runtime.pending.jsonl");
        let shared = Arc::new(Shared {
            path,
            pending_path,
            clock,
            inner: Mutex::new(Inner {
                records: Vec::new(),
                session: uuid4_hex(),
                generation: 0,
                persisted: None,
                storage: "available",
                pending_report: None,
                closed: false,
                stop: false,
                wake: false,
            }),
            woken: Condvar::new(),
        });
        let diagnostics = Self { shared, finished: Mutex::new(None) };
        diagnostics.load();
        let previous_event = last_event(&diagnostics.lock().records);
        if previous_event.is_some_and(|event| event != "owner_stopped") {
            diagnostics.record("owner_interrupted", Fields::default());
        }
        diagnostics.record("owner_started", Fields::default());
        let (done, finished) = mpsc::channel();
        let shared = Arc::clone(&diagnostics.shared);
        let refused = crate::desktop_update::faults::before("diagnostics.writer_start", None, &shared.path);
        let started = refused.and_then(|()| {
            std::thread::Builder::new().name("local-diagnostics".into()).spawn(move || {
                writer(&shared);
                let _ = done.send(());
            })
        });
        match started {
            Ok(_) => *diagnostics.finished.lock().expect("diagnostics lock") = Some(finished),
            Err(_) => diagnostics.lock().storage = "unavailable",
        }
        diagnostics
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.shared.inner.lock().expect("diagnostics lock")
    }

    /// Loads the last snapshot. A closing owner whose last write outlasted [`CLOSE_WAIT`] leaves it
    /// finished but not yet published; its `owner_stopped` line says so, and it is loaded instead.
    /// It must also hold the last published record: a snapshot cut off after an earlier session's
    /// `owner_stopped` lacks it.
    fn load(&self) {
        let now = (self.shared.clock)();
        let published = read_snapshot(&self.shared.path, now).unwrap_or_default();
        let unpublished = read_snapshot(&self.shared.pending_path, now).filter(|records| {
            last_event(records).as_deref() == Some("owner_stopped")
                && published.last().is_none_or(|(last, _)| records.iter().any(|(key, _)| key == last))
        });
        self.lock().records = unpublished.unwrap_or(published);
    }

    /// `record(event, ...)`: aggregate one minute of matching outcomes. Returns the record's
    /// identity, which error replies carry as `diagnostic_id`.
    pub fn record(&self, event: &str, fields: Fields<'_>) -> String {
        let now = (self.shared.clock)();
        let mut input = JsonMap::new();
        input.insert("event".into(), event.into());
        input.insert("operation".into(), fields.operation.map_or(Json::Null, Json::from));
        input.insert("outcome".into(), fields.outcome.unwrap_or("ok").into());
        input.insert("error_code".into(), fields.error_code.unwrap_or("none").into());
        input.insert("error_type".into(), fields.error_type.unwrap_or("none").into());
        input.insert("duration_ms".into(), fields.duration_ms.map_or(Json::Null, float));
        input.insert("message".into(), fields.message.map_or(Json::Null, Json::from));
        let row = project(&input);
        let text = |key: &str| row.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
        let count_delta = fields.count_delta.unwrap_or(1);
        let mut inner = self.lock();
        if inner.closed {
            return inner.session.clone();
        }
        let key = Key::Aggregate {
            session: inner.session.clone(),
            // `int(now // 60)`.
            minute: (now / 60.0).floor() as i64,
            fields: [
                text("event"),
                text("operation"),
                text("outcome"),
                text("error_code"),
                text("error_type"),
                text("message"),
            ],
        };
        let identity =
            if let Some((_, retained)) = inner.records.iter_mut().find(|(existing, _)| *existing == key) {
                let count = retained.get("count").and_then(Json::as_i64).unwrap_or(0);
                // Both terms are bounded (a kept count by MAX_COUNT, a delta by 65535), so the
                // sum cannot overflow; saturating keeps that true if a bound ever moves.
                retained.insert("count".into(), MAX_COUNT.min(count.saturating_add(count_delta)).into());
                retained.insert("last_seen".into(), float(now));
                let duration = row["duration_ms"].as_f64().unwrap_or(0.0);
                let kept = retained.get("duration_ms").and_then(Json::as_f64).unwrap_or(0.0);
                retained.insert("duration_ms".into(), float(duration.max(kept)));
                retained["id"].as_str().unwrap_or_default().to_owned()
            } else {
                let identity = uuid4_hex();
                let mut retained = row;
                retained.insert("id".into(), identity.clone().into());
                retained.insert("session".into(), inner.session.clone().into());
                retained.insert("first_seen".into(), float(now));
                retained.insert("last_seen".into(), float(now));
                retained.insert("count".into(), count_delta.into());
                inner.records.push((key, retained));
                while inner.records.len() > MAX_RECORDS {
                    inner.records.remove(0);
                }
                identity
            };
        inner.generation += 1;
        drop(inner);
        identity
    }

    /// One start-up step's duration: `step` is one of [`STARTUP_STEPS`].
    pub fn record_startup_step(&self, step: &str, elapsed: Duration) {
        debug_assert!(STARTUP_STEPS.contains(&step), "unknown start-up step {step}");
        self.record(
            "startup_step",
            Fields {
                operation: Some(step),
                duration_ms: Some(elapsed.as_secs_f64() * 1000.0),
                ..Fields::default()
            },
        );
    }

    /// `preview(kind=, reproduction=, feedback=)`: freeze the exact export bytes.
    pub fn preview(
        &self,
        kind: Option<&Json>,
        reproduction: Option<&Json>,
        feedback: Option<&Json>,
    ) -> CodedResult<Json> {
        let kind = match kind {
            Some(Json::String(kind)) if kind == "app_problem" || kind == "model_feedback" => kind.clone(),
            _ => return Err(value_error("Choose an app problem or model feedback.")),
        };
        let mut texts = Vec::new();
        for value in [reproduction, feedback] {
            match value {
                Some(Json::String(text)) if text.chars().count() <= MAX_REPORT_TEXT => {
                    texts.push(text.clone())
                }
                _ => return Err(value_error("Report fields must each contain at most 4,000 characters.")),
            }
        }
        let (_, mut rows) = snapshot(&self.shared);
        // The saved file keeps its format and its shorter lists; the problem report shows the rest.
        for row in &mut rows {
            row.shift_remove("message");
            for (key, listed, other) in
                [("error_code", ERROR_CODES, "other_rejection"), ("error_type", ERROR_TYPES, "OtherError")]
            {
                let value = choice(row.get(key), |text| listed.contains(&text), other);
                row.insert(key.into(), value.into());
            }
        }
        let mut application = JsonMap::new();
        application.insert("version".into(), VERSION.into());
        application.insert("build_version".into(), VERSION.into());
        application.insert("runtime".into(), runtime().into());
        application.insert("platform".into(), platform());
        let mut retention = JsonMap::new();
        retention.insert("max_storage_bytes".into(), MAX_STORAGE_BYTES.into());
        retention.insert("max_age_days".into(), 7.into());
        let mut entered = JsonMap::new();
        entered.insert("reproduction_steps".into(), texts[0].clone().into());
        entered.insert("feedback".into(), texts[1].clone().into());
        let storage = self.lock().storage;
        let mut payload = JsonMap::new();
        payload.insert("format".into(), "sylvia-local-report-v1".into());
        payload.insert("application".into(), Json::Object(application));
        payload.insert("retention".into(), Json::Object(retention));
        payload.insert("storage_status".into(), storage.into());
        payload.insert("report_kind".into(), kind.into());
        payload.insert("player_entered".into(), Json::Object(entered));
        payload.insert("diagnostics".into(), Json::Array(rows.into_iter().map(Json::Object).collect()));
        let mut content = json::dumps(&Json::Object(payload), Dump::INDENT2);
        content.push('\n');
        if content.len() > MAX_REPORT_BYTES {
            return Err(value_error("The local report exceeds its size limit."));
        }
        let identity = uuid4_hex();
        let bytes = content.len();
        self.lock().pending_report = Some((identity.clone(), content.clone()));
        let mut result = JsonMap::new();
        result.insert("preview_id".into(), identity.into());
        result.insert("content".into(), content.into());
        result.insert("bytes".into(), bytes.into());
        Ok(Json::Object(result))
    }

    /// The kept warnings and errors, newest first, each once.
    pub fn faults(&self) -> Vec<KeptFault> {
        let mut faults: Vec<KeptFault> = Vec::new();
        for row in snapshot(&self.shared).1.iter().rev() {
            let text = |key: &str| row.get(key).and_then(Json::as_str);
            let number = |key: &str| row.get(key).and_then(Json::as_f64).unwrap_or(0.0);
            let named = |key: &str| text(key).and_then(known);
            let fault = KeptFault {
                event: named("event"),
                operation: named("operation"),
                error_code: named("error_code"),
                error_type: named("error_type"),
                said: text("message").and_then(sentences::of_message),
                failed: text("outcome") == Some("error"),
                last_seen: number("last_seen"),
                count: number("count") as i64,
            };
            let counted = text("severity") != Some("info");
            if counted && !faults.iter().any(|kept| kept.is_the_same(&fault)) {
                faults.push(fault);
            }
        }
        faults
    }

    /// `client_fault(category, delta)`: a renderer failure category, never its value.
    pub fn client_fault(&self, category: Option<&Json>, delta: Option<&Json>) -> CodedResult<Json> {
        let category = match category {
            Some(Json::String(category)) if CLIENT_FAULTS.contains(&category.as_str()) => category.clone(),
            _ => return Err(value_error("Unknown app failure category.")),
        };
        // `type(delta) is not int`: a bool or a float is refused.
        let delta = match delta {
            Some(Json::Number(number)) if number.is_i64() || number.is_u64() => {
                number.as_i64().filter(|delta| (1..=MAX_CLIENT_FAULT_DELTA).contains(delta))
            }
            _ => None,
        };
        let Some(delta) = delta else {
            return Err(value_error("App failure count must be an integer from 1 to 65535."));
        };
        let identity = self.record(
            &category,
            Fields {
                operation: Some("renderer"),
                outcome: Some("error"),
                error_code: Some("internal_error"),
                count_delta: Some(delta),
                ..Fields::default()
            },
        );
        let mut result = JsonMap::new();
        result.insert("diagnostic_id".into(), identity.into());
        Ok(Json::Object(result))
    }

    pub fn cancel(&self, preview_id: &str) {
        let mut inner = self.lock();
        if inner.pending_report.as_ref().is_some_and(|(identity, _)| identity == preview_id) {
            inner.pending_report = None;
        }
    }

    /// `save(preview_id, destination)`: write the previewed bytes through a temporary file.
    pub fn save(&self, preview_id: &str, destination: &Path) -> CodedResult<Json> {
        let pending = self.lock().pending_report.clone();
        let Some((_, content)) = pending.filter(|(identity, _)| identity == preview_id) else {
            return Err(value_error("Preview this report again before saving."));
        };
        let data = content.into_bytes();
        let parent = destination.parent().unwrap_or(Path::new(""));
        let mut temporary: Option<PathBuf> = None;
        let outcome = (|| -> std::io::Result<()> {
            let (path, mut stream) = crate::util::named_temporary(parent, ".sylvia-report-", ".tmp")?;
            temporary = Some(path.clone());
            stream.write_all(&data)?;
            stream.flush()?;
            stream.sync_all()?;
            drop(stream);
            crate::desktop_update::faults::before("diagnostics.replace", Some(&path), destination)?;
            std::fs::rename(&path, destination)
        })();
        if let Some(path) = temporary {
            let _ = std::fs::remove_file(path);
        }
        if outcome.is_err() {
            return Err(value_error("Could not save the report. Choose a writable local file."));
        }
        self.cancel(preview_id);
        let mut result = JsonMap::new();
        result.insert("status".into(), "saved".into());
        result.insert("bytes".into(), data.len().into());
        Ok(Json::Object(result))
    }

    /// `close()`: one final write, which holds shutdown until it ends, for [`CLOSE_WAIT`] at most.
    /// Past that the next start takes the lines from the unpublished snapshot (see `load`). If the
    /// disk never took that either, the next start records `owner_interrupted`, as after a crash.
    pub fn close(&self) {
        self.record("owner_stopped", Fields::default());
        {
            let mut inner = self.lock();
            inner.closed = true;
            inner.stop = true;
            inner.wake = true;
        }
        self.shared.woken.notify_all();
        if let Some(finished) = self.finished.lock().expect("diagnostics lock").take() {
            let _ = finished.recv_timeout(CLOSE_WAIT);
        }
    }

    /// For tests: what a killed owner leaves behind. The writer finishes the write it is in
    /// and stops, nothing more is recorded (no `owner_stopped`), and the call returns only
    /// once the writer has ended, so no stale writer runs beside the next owner.
    #[cfg(test)]
    fn kill(&self) {
        {
            let mut inner = self.lock();
            inner.closed = true;
            inner.stop = true;
            inner.wake = true;
        }
        self.shared.woken.notify_all();
        if let Some(finished) = self.finished.lock().expect("diagnostics lock").take() {
            finished.recv_timeout(Duration::from_secs(60)).expect("the killed writer ends");
        }
    }
}

/// The optional fields of [`LocalDiagnostics::record`].
#[derive(Debug, Clone, Copy, Default)]
pub struct Fields<'a> {
    pub operation: Option<&'a str>,
    /// `outcome=` (default `ok`).
    pub outcome: Option<&'a str>,
    /// `error_code=` (default `none`).
    pub error_code: Option<&'a str>,
    /// `error_type=` (default `none`).
    pub error_type: Option<&'a str>,
    /// The error's message. Only which of Sylvia's own sentences it is gets kept.
    pub message: Option<&'a str>,
    pub duration_ms: Option<f64>,
    /// `count_delta=` (default 1).
    pub count_delta: Option<i64>,
}

/// `bytes.splitlines()`: splits on `\n`, `\r\n` and `\r`.
fn bytes_splitlines(data: &[u8]) -> Vec<&[u8]> {
    let mut lines = Vec::new();
    let mut start = 0;
    let mut index = 0;
    while index < data.len() {
        match data[index] {
            b'\n' => {
                lines.push(&data[start..index]);
                start = index + 1;
            }
            b'\r' => {
                lines.push(&data[start..index]);
                if data.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                start = index + 1;
            }
            _ => {}
        }
        index += 1;
    }
    if start < data.len() {
        lines.push(&data[start..]);
    }
    lines
}

/// Reads a bounded current-format snapshot. Legacy or raw objects are never kept.
fn read_snapshot(path: &Path, now: f64) -> Option<Vec<(Key, JsonMap)>> {
    if std::fs::metadata(path).ok()?.len() > MAX_SNAPSHOT_BYTES as u64 {
        return None;
    }
    let data = std::fs::read(path).ok()?;
    if data.len() > MAX_SNAPSHOT_BYTES {
        return None;
    }
    let lines = bytes_splitlines(&data);
    let start = lines.len().saturating_sub(MAX_RECORDS);
    let mut records: Vec<(Key, JsonMap)> = Vec::new();
    for line in &lines[start..] {
        // `json.loads` raising ValueError skips the line; so does text that is not UTF-8.
        let Ok(text) = std::str::from_utf8(line) else { continue };
        let Ok(Json::Object(row)) = json::loads(text) else { continue };
        if !is_format_one(row.get("format")) || row.get("app_version").and_then(Json::as_str) != Some(VERSION)
        {
            continue;
        }
        let (Some(first), Some(last)) =
            (plain_number(row.get("first_seen")), plain_number(row.get("last_seen")))
        else {
            continue;
        };
        if !(now - MAX_AGE_SECONDS <= first && first <= last && last <= now) {
            continue;
        }
        if !is_identity(row.get("id")) || !is_identity(row.get("session")) {
            continue;
        }
        let identity = row["id"].as_str().expect("checked").to_owned();
        let mut projected = project(&row);
        projected.insert("id".into(), identity.clone().into());
        projected.insert("session".into(), row["session"].clone());
        projected.insert("first_seen".into(), row["first_seen"].clone());
        projected.insert("last_seen".into(), row["last_seen"].clone());
        // `max(1, int(_number(count, 2**31 - 1)))`: int() truncates the rounded value.
        let count = (number(row.get("count"), MAX_COUNT as f64).trunc() as i64).max(1);
        projected.insert("count".into(), count.into());
        let key = Key::Loaded(identity);
        match records.iter_mut().find(|(existing, _)| *existing == key) {
            // A repeated identity replaces the row in its first position, as a dict does.
            Some((_, slot)) => *slot = projected,
            None => records.push((key, projected)),
        }
    }
    Some(records)
}

/// What a snapshot ends with: `owner_stopped` when the owner that wrote it closed normally.
fn last_event(records: &[(Key, JsonMap)]) -> Option<String> {
    records.last().and_then(|(_, row)| row.get("event").and_then(Json::as_str).map(str::to_owned))
}

/// Drops expired records, then copies the rest.
fn snapshot(shared: &Shared) -> (u64, Vec<JsonMap>) {
    let mut inner = shared.inner.lock().expect("diagnostics lock");
    let cutoff = (shared.clock)() - MAX_AGE_SECONDS;
    let before = inner.records.len();
    inner
        .records
        .retain(|(_, row)| row.get("first_seen").and_then(Json::as_f64).is_none_or(|first| first >= cutoff));
    if inner.records.len() != before {
        inner.generation += 1;
    }
    (inner.generation, inner.records.iter().map(|(_, row)| row.clone()).collect())
}

/// Flushes a replacement, then publishes it atomically.
fn write_snapshot(shared: &Shared, mut rows: Vec<JsonMap>) -> std::io::Result<()> {
    crate::desktop_update::faults::before("diagnostics.write", None, &shared.path)?;
    let mut data = encode(&rows);
    while data.len() > MAX_SNAPSHOT_BYTES {
        rows.remove(0);
        data = encode(&rows);
    }
    if let Some(parent) = shared.path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    {
        let mut stream = std::fs::File::create(&shared.pending_path)?;
        stream.write_all(&data)?;
        stream.flush()?;
        stream.sync_all()?;
    }
    crate::desktop_update::faults::before("diagnostics.replace", Some(&shared.pending_path), &shared.path)?;
    std::fs::rename(&shared.pending_path, &shared.path)?;
    // The prior journal owner's sole backup, never a campaign or audit export.
    match std::fs::remove_file(shared.path.with_file_name("runtime.previous.jsonl")) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

/// Writes whenever the records changed, at most once a second.
fn writer(shared: &Shared) {
    loop {
        let (generation, rows) = snapshot(shared);
        let mut failed = false;
        let persisted = shared.inner.lock().expect("diagnostics lock").persisted;
        if persisted != Some(generation) {
            let written = write_snapshot(shared, rows);
            let mut inner = shared.inner.lock().expect("diagnostics lock");
            match written {
                Ok(()) => {
                    inner.persisted = Some(generation);
                    inner.storage = "available";
                }
                Err(_) => {
                    // No stderr or raw error fallback, recursive logging or retry queue.
                    inner.storage = "unavailable";
                    failed = true;
                }
            }
        }
        let mut inner = shared.inner.lock().expect("diagnostics lock");
        if inner.stop {
            if failed || generation == inner.generation {
                return;
            }
            continue;
        }
        let wait = if failed { RETRY_INTERVAL } else { WRITE_INTERVAL };
        if !inner.wake {
            inner = shared.woken.wait_timeout(inner, wait).expect("diagnostics lock").0;
        }
        inner.wake = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::atomic::{AtomicBool, Ordering};

    fn fixed_clock(seconds: f64) -> Box<dyn Fn() -> f64 + Send + Sync> {
        Box::new(move || seconds)
    }

    fn folder(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("sylvia-owner-diag-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn projection_keeps_only_fixed_categories() {
        let row = project(
            json!({"event": "owner_started", "operation": "campaign_index", "outcome": "ok",
            "error_code": "none", "error_type": "none", "duration_ms": 12.345})
            .as_object()
            .unwrap(),
        );
        let keys: Vec<&String> = row.keys().collect();
        assert_eq!(
            keys,
            [
                "format",
                "event",
                "app_version",
                "build_version",
                "runtime",
                "platform",
                "operation",
                "outcome",
                "severity",
                "error_code",
                "error_type",
                "duration_ms"
            ]
        );
        assert_eq!(row["duration_ms"], json!(12.3));
        let odd = project(
            json!({"event": "secret", "operation": "my campaign", "outcome": "maybe",
            "error_code": "boom", "error_type": "Exception", "duration_ms": true})
            .as_object()
            .unwrap(),
        );
        assert_eq!(
            [
                &odd["event"],
                &odd["operation"],
                &odd["outcome"],
                &odd["error_code"],
                &odd["error_type"],
                &odd["duration_ms"]
            ],
            [
                &json!("request_rejected"),
                &json!("other_operation"),
                &json!("ok"),
                &json!("other_rejection"),
                &json!("OtherError"),
                &json!(0.0)
            ]
        );
    }

    #[test]
    fn records_aggregate_by_minute_and_survive_a_restart() {
        let root = folder("restart");
        let diagnostics = LocalDiagnostics::with_clock(&root, fixed_clock(1_800_000_000.0));
        let fields = Fields {
            operation: Some("campaign_index"),
            outcome: Some("error"),
            error_code: Some("command_rejected"),
            error_type: Some("CommandRejected"),
            ..Fields::default()
        };
        let first = diagnostics.record("command_completed", fields);
        let second = diagnostics.record("command_completed", fields);
        assert_eq!(first, second, "one minute of matching outcomes is one record");
        assert_eq!(first.len(), 32);
        diagnostics.close();
        let text = written(&root, "owner_stopped");
        assert_eq!(events_in(&text), ["owner_started", "command_completed", "owner_stopped"]);
        assert!(text.contains("\"count\":2"));

        // A run that did not stop cleanly is reported as interrupted by the next one.
        let again = LocalDiagnostics::with_clock(&root, fixed_clock(1_800_000_100.0));
        again.record("command_completed", fields);
        // Not closed: wait for the writer's own snapshot, as a killed owner leaves it, then
        // stop its writer as the killed process's would be gone.
        written(&root, "1800000100");
        again.kill();
        let resumed = LocalDiagnostics::with_clock(&root, fixed_clock(1_800_000_200.0));
        resumed.close();
        // The resumed owner's final write: every session's rows, the killed one reported.
        let text = written_when(&root, |text| events_in(text).len() == 8);
        assert_eq!(
            events_in(&text),
            [
                "owner_started",
                "command_completed",
                "owner_stopped",
                "owner_started",
                "command_completed",
                "owner_interrupted",
                "owner_started",
                "owner_stopped",
            ],
            "{text}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_last_write_slower_than_a_second_keeps_every_line() {
        let root = folder("slow-close");
        // The writer reads the clock before each write: once `slow`, that takes 1.5 seconds, as
        // a busy disk would.
        let slow = Arc::new(AtomicBool::new(false));
        let writer_is_slow = Arc::clone(&slow);
        let diagnostics = LocalDiagnostics::with_clock(
            &root,
            Box::new(move || {
                let on_writer = std::thread::current().name() == Some("local-diagnostics");
                if on_writer && writer_is_slow.load(Ordering::SeqCst) {
                    std::thread::sleep(Duration::from_millis(1500));
                }
                1_800_000_000.0
            }),
        );
        written(&root, "owner_started");
        slow.store(true, Ordering::SeqCst);
        diagnostics.record("command_completed", Fields::default());
        diagnostics.close();
        // Read at once, as the next start does: the closed owner's process has ended by then.
        let text = std::fs::read_to_string(root.join("diagnostics/runtime.jsonl")).unwrap();
        assert_eq!(events_in(&text), ["owner_started", "command_completed", "owner_stopped"]);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn a_last_write_never_published_is_read_at_the_next_start_unless_the_owner_was_still_running() {
        let clock = 1_800_000_000.0;
        // What the owner leaves when the wait ran out: the published snapshot is an earlier one.
        let left_behind = |name: &str, last: &str| {
            let root = folder(name);
            let diagnostics = LocalDiagnostics::with_clock(&root, fixed_clock(clock));
            let published = written(&root, "owner_started");
            diagnostics.record("command_completed", Fields::default());
            diagnostics.close();
            let whole = written(&root, "owner_stopped");
            let end = whole.lines().position(|line| line.contains(last)).unwrap() + 1;
            let pending: String = whole.lines().take(end).map(|line| format!("{line}\n")).collect();
            std::fs::write(root.join("diagnostics/runtime.pending.jsonl"), pending).unwrap();
            std::fs::write(root.join("diagnostics/runtime.jsonl"), published).unwrap();
            let next = LocalDiagnostics::with_clock(&root, fixed_clock(clock + 100.0));
            next.close();
            let text = std::fs::read_to_string(root.join("diagnostics/runtime.jsonl")).unwrap();
            let _ = std::fs::remove_dir_all(root);
            events_in(&text)
        };
        assert_eq!(
            left_behind("slow-disk", "owner_stopped"),
            ["owner_started", "command_completed", "owner_stopped", "owner_started", "owner_stopped"]
        );
        // The last write of a running owner that was killed: a real interruption stays one.
        assert_eq!(
            left_behind("killed", "command_completed"),
            ["owner_started", "owner_interrupted", "owner_started", "owner_stopped"]
        );
    }

    #[test]
    fn a_killed_owners_snapshot_cut_after_any_line_loses_nothing_published() {
        let root = folder("cut");
        let clock = 1_800_000_000.0;
        for session in 0..2 {
            let owner = LocalDiagnostics::with_clock(&root, fixed_clock(clock + f64::from(session)));
            owner.record("command_completed", Fields::default());
            owner.close();
        }
        let killed = LocalDiagnostics::with_clock(&root, fixed_clock(clock + 2.0));
        killed.record("command_completed", Fields::default());
        let whole = written_when(&root, |text| events_in(text).len() == 8);
        killed.kill();
        let (log, pending) =
            (root.join("diagnostics/runtime.jsonl"), root.join("diagnostics/runtime.pending.jsonl"));
        let mut expected = events_in(&whole);
        expected.extend(["owner_interrupted", "owner_started", "owner_stopped"].map(str::to_owned));
        for lines in 0..=8 {
            let cut: String = whole.lines().take(lines).map(|line| format!("{line}\n")).collect();
            std::fs::write(&log, &whole).unwrap();
            std::fs::write(&pending, cut).unwrap();
            LocalDiagnostics::with_clock(&root, fixed_clock(clock + 100.0)).close();
            let text = std::fs::read_to_string(&log).unwrap();
            assert_eq!(events_in(&text), expected, "cut after {lines} lines");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    /// The `event` of each snapshot row, in order.
    fn events_in(text: &str) -> Vec<String> {
        text.lines()
            .filter_map(|line| serde_json::from_str::<Json>(line).ok())
            .filter_map(|row| row["event"].as_str().map(str::to_owned))
            .collect()
    }

    /// The diagnostics snapshot once it contains `needle`, waiting up to 30 s for the writer.
    fn written(root: &Path, needle: &str) -> String {
        written_when(root, |text| text.contains(needle))
    }

    /// The diagnostics snapshot once `ready` accepts it, waiting up to 30 s for the writer.
    fn written_when(root: &Path, ready: impl Fn(&str) -> bool) -> String {
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            let text = std::fs::read_to_string(root.join("diagnostics/runtime.jsonl")).unwrap_or_default();
            if ready(&text) {
                return text;
            }
            assert!(std::time::Instant::now() < deadline, "the writer did not write within 30 s: {text}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn reports_and_faults_check_their_inputs_with_pythons_messages() {
        let root = folder("report");
        let diagnostics = LocalDiagnostics::with_clock(&root, fixed_clock(1_800_000_000.0));
        let error = |result: CodedResult<Json>| result.unwrap_err().message;
        assert_eq!(
            error(diagnostics.preview(Some(&json!("other")), Some(&json!("")), Some(&json!("")))),
            "Choose an app problem or model feedback."
        );
        assert_eq!(
            error(diagnostics.preview(
                Some(&json!("app_problem")),
                Some(&json!("x".repeat(4001))),
                Some(&json!(""))
            )),
            "Report fields must each contain at most 4,000 characters."
        );
        assert_eq!(
            error(diagnostics.client_fault(Some(&json!("renderer_error")), Some(&json!(true)))),
            "App failure count must be an integer from 1 to 65535."
        );
        assert_eq!(
            error(diagnostics.client_fault(Some(&json!("renderer_error")), Some(&json!(1.0)))),
            "App failure count must be an integer from 1 to 65535."
        );
        assert_eq!(
            error(diagnostics.client_fault(Some(&json!("crash")), Some(&json!(1)))),
            "Unknown app failure category."
        );
        assert!(diagnostics.client_fault(Some(&json!("renderer_error")), Some(&json!(3))).is_ok());

        let preview =
            diagnostics.preview(Some(&json!("app_problem")), Some(&json!("Ré")), Some(&json!(""))).unwrap();
        let content = preview["content"].as_str().unwrap();
        assert!(content.starts_with("{\n  \"format\": \"sylvia-local-report-v1\","));
        assert!(content.contains("\"reproduction_steps\": \"R\\u00e9\""));
        assert!(content.ends_with("}\n"));
        let destination = root.join("report.json");
        assert_eq!(
            error(diagnostics.save("not-it", &destination)),
            "Preview this report again before saving."
        );
        let saved = diagnostics.save(preview["preview_id"].as_str().unwrap(), &destination).unwrap();
        assert_eq!(saved, json!({"status": "saved", "bytes": content.len()}));
        assert_eq!(std::fs::read_to_string(&destination).unwrap(), content);
        assert_eq!(
            error(diagnostics.save(preview["preview_id"].as_str().unwrap(), &destination)),
            "Preview this report again before saving."
        );
        diagnostics.close();
        let _ = std::fs::remove_dir_all(root);
    }

    /// Every coded warning is in the log under its own name, and in the report a player saves.
    #[test]
    fn a_coded_warning_keeps_its_name() {
        let codes = [
            sylvia_provider::log::ANSWER_NOT_GIVEN,
            sylvia_provider::log::HISTORY_REPAIRED,
            sylvia_provider::log::REPLY_NOT_ENDED,
            sylvia_provider::claude::RESULT_OVER_LIMIT,
        ];
        let root = folder("warnings");
        let diagnostics = LocalDiagnostics::with_clock(&root, fixed_clock(1_800_000_000.0));
        for code in codes {
            diagnostics.record("provider_warning", Fields { error_code: Some(code), ..Fields::default() });
        }
        let report =
            diagnostics.preview(Some(&json!("app_problem")), Some(&json!("")), Some(&json!(""))).unwrap();
        diagnostics.close();
        let log = written(&root, "owner_stopped");
        for code in codes {
            assert!(log.contains(&format!("\"{code}\"")), "{code} is not in the log: {log}");
            assert!(report["content"].as_str().unwrap().contains(&format!("\"{code}\"")), "{code}: {report}");
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn splits_lines_like_python_bytes() {
        assert_eq!(bytes_splitlines(b"a\nb\r\nc\rd"), [&b"a"[..], b"b", b"c", b"d"]);
        assert_eq!(bytes_splitlines(b"a\n"), [&b"a"[..]]);
    }
}
