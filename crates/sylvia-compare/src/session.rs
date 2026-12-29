//! Run one scripted session against an owner and record everything observable.

use crate::owner::{Attachment, Launch, Owner, OwnerCommand};
use crate::standin::{self, Standin};
use serde::Deserialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sylvia_base::{Json, JsonMap};
use sylvia_compare::diff::Rules;
use sylvia_compare::{dbdump, journal_chain};

/// A scripted session: the same requests are sent to whichever owner is under test.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Session {
    /// Short name, also the recording's file name.
    pub name: String,
    /// What the session covers, for people.
    pub description: String,
    /// Start the stand-in model service and expose `${standin_url}`, `${standin_key}` and
    /// `${standin_model}` to the steps.
    #[serde(default)]
    pub standin: bool,
    /// A WebUI host session: `--owner` is the host program, started with `--webui --data-root
    /// <data> --port 0` appended, and the steps are `http` requests. `${origin}` and
    /// `${authority}` name the host; `${cookie}` is what the last `save_cookie` step was set.
    #[serde(default)]
    pub webui: bool,
    /// Start the WebUI host in private HTTPS mode with this origin and access key.
    #[serde(default)]
    pub webui_remote: Option<crate::webui::Remote>,
    /// WebUI sessions only: the host's owner is this tool as a scripted owner following these
    /// rules (`{"rules": [...]}`, see `scripted_owner.rs`) instead of a real owner. Such a session
    /// has no recording and runs with `browse` only. `${owner_log}` names the file of
    /// requests the owner received.
    #[serde(default)]
    pub scripted_owner: Option<Json>,
    /// WebUI sessions: the host must still be serving after the last step (for example after a
    /// Stop that failed); the tool then ends it, and an exited host is a problem.
    #[serde(default)]
    pub host_stays_up: bool,
    /// Record a WebUI response that serves a checkout frontend file against that file instead
    /// of by its bytes (see `webui::frontend_response`): both hosts serve the checkout's
    /// `src-tauri/frontend`, so its content is not port behaviour, and a frontend change must
    /// not make every WebUI recording stale. The host's own edits to `app.html` are still
    /// recorded exactly.
    #[serde(default)]
    pub frontend_files: bool,
    /// What the stand-in narrates: `fixed` (default) or `journey`, which answers "The Game
    /// Master answers: " and the player's message, as the Stop and resume fixtures do.
    #[serde(default)]
    pub standin_narration: standin::Narration,
    /// Milliseconds the stand-in waits before each answer (0, the default, answers at once).
    #[serde(default)]
    pub standin_delay_ms: u64,
    /// `measured`: the stand-in reports about one prompt token per four request bytes, as a real
    /// server would, so Sylvia's learned token estimate is realistic. Unset: 10 tokens each.
    #[serde(default)]
    pub standin_usage: Option<String>,
    /// Seconds to wait for the owner to report ready. A first start installs the bundled
    /// packages, which can take over a minute on a slow machine.
    #[serde(default = "default_ready_timeout")]
    pub ready_timeout_s: u64,
    /// Owner sessions: record the owner's stderr, as its lines, in the recording's `stderr` (for
    /// the startup failure's fixed text). Off by default, so other recordings are unchanged.
    #[serde(default)]
    pub record_stderr: bool,
    /// Owner sessions: strings that must reach nothing the owner kept or printed. After the
    /// session, the owner's stderr and every file under the work folder (diagnostics, saved
    /// reports, the database) are searched for each (as is and JSON-escaped; placeholders filled
    /// in); the recording's `must_not_contain` says `absent` or `present` for each. Replies are not
    /// searched: a refusal may name what the caller sent.
    #[serde(default)]
    pub must_not_contain: Vec<String>,
    /// Regular expressions for tables recorded as a row count and one hash of their rows
    /// instead of every row. Use it for bulk content another session already records in
    /// full (the installed packages), and only for tables without run-specific values.
    #[serde(default)]
    pub summarise_tables: Vec<String>,
    /// Files and folders written under the work folder before the first launch, so a session
    /// can start from state a desktop would leave behind (an interrupted update's receipt, for
    /// example). Placeholders are replaced first.
    #[serde(default)]
    pub seed_files: Vec<SeedFile>,
    /// Extra fields for the launch envelope (the desktop's `desktop_update_context`, for
    /// example). Placeholders are replaced first. A relaunch step may give its own.
    #[serde(default)]
    pub launch: JsonMap,
    /// Environment variables for the owner under test (a forced
    /// context mode, for example). Text keys and values; set after the profile folders, which a
    /// session may not replace, and refused when `--env` names the same variable. A non-empty
    /// map is recorded as the recording's `env`, so a check against a recording made with other
    /// values fails.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Why `env` names `SYLVIA_GM_TOOL_LIST`, in one line: required when it does and refused
    /// otherwise. Without it a session runs on the route's production tool list, the one a
    /// player gets with nothing set (differences D43).
    #[serde(default)]
    pub tool_list_reason: Option<String>,
    /// The requests, in order.
    pub steps: Vec<Step>,
    /// What may differ between runs of this session, on top of the built-in defaults.
    #[serde(default)]
    pub rules: Rules,
}

fn default_ready_timeout() -> u64 {
    600
}

fn default_step_timeout() -> u64 {
    300
}

/// One request, a wait for an earlier background request, a stand-in control, or a fresh
/// launch of the owner on the same data folder.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Step {
    /// Owner method. Omit when `await` is used.
    #[serde(default)]
    pub method: Option<String>,
    /// Parameters. `${name}` is replaced by a saved or built-in value.
    #[serde(default)]
    pub params: Json,
    /// Request id; defaults to `s<index>`.
    #[serde(default)]
    pub id: Option<String>,
    /// Send without waiting; a later step with `await` collects the reply.
    #[serde(default)]
    pub background: bool,
    /// Wait for the reply to the background step with this id.
    #[serde(default, rename = "await")]
    pub await_id: Option<String>,
    /// Control the stand-in: `wait_held` blocks until it holds one more request than earlier
    /// `wait_held` steps waited for (the owner is then inside that model stream); `release`
    /// lets every `[late]` request being held answer.
    #[serde(default)]
    pub standin: Option<StandinControl>,
    /// An HTTP request to the WebUI host (WebUI sessions only); see [`crate::webui::HttpStep`].
    /// Placeholders are replaced before it is read.
    #[serde(default)]
    pub http: Option<Json>,
    /// Keep the cookies this response sets as `${cookie}`.
    #[serde(default)]
    pub save_cookie: bool,
    /// Also keep the cookies this response sets under this name, for a session that holds two
    /// sign-ins at once.
    #[serde(default)]
    pub save_cookie_as: Option<String>,
    /// WebUI sessions: what the response must hold, as JSON pointers into the recorded response
    /// (`/status`, `/json/error/code`, ...) and their values. A mismatch is recorded as
    /// `expect_failed`, which fails `browse`.
    #[serde(default)]
    pub expect: std::collections::BTreeMap<String, Json>,
    /// WebUI sessions: the response's `json` must equal that of the step with this id.
    #[serde(default)]
    pub expect_same_as: Option<String>,
    /// WebUI sessions: write the response body to this file (placeholders allowed), for a
    /// browser test to read.
    #[serde(default)]
    pub save_body: Option<String>,
    /// Scripted-owner sessions: `{"method": m, "count": n}`, the number of requests for `m` the
    /// scripted owner has received so far must be `n`.
    #[serde(default)]
    pub owner_log: Option<Json>,
    /// Run a program against the live WebUI host (WebUI sessions only); see [`RunStep`]. Its
    /// exit code is recorded, and `browse` fails when it is not zero.
    #[serde(default)]
    pub run: Option<RunStep>,
    /// Wait this many seconds, for example for the private sign-in budget's minute to pass
    /// after a browser test signed in, or for a stream lease's real timer to run out.
    #[serde(default)]
    pub sleep_s: Option<u64>,
    /// Hold the saved data's write lock for this many seconds from this step on, without waiting
    /// for them to pass: a command that saves something takes that long, as it can on a slow or
    /// busy computer. The owner waits for the lock; it never sees an error.
    #[serde(default)]
    pub hold_saves_s: Option<u64>,
    /// Start the owner again on the same data folder. Must follow a `shutdown` step or a
    /// refused launch. The recording keeps the previous launch's exit code and the new
    /// launch's ready message. A launch the owner refuses is recorded with its reply and exit
    /// code; only another relaunch may follow it.
    ///
    /// In a WebUI session an earlier `/api/stop` step stops the host; the relaunch waits for it to
    /// exit (one that does not records `expect_failed`), starts it again with the same command on
    /// the same data folder, refreshes `${origin}`, `${authority}`, `${address}` and
    /// `${owner_log}`, and resets `${cookie}`.
    #[serde(default)]
    pub relaunch: bool,
    /// With `relaunch`: files written before the owner starts again.
    #[serde(default)]
    pub seed: Vec<SeedFile>,
    /// With `relaunch`: the extra launch-envelope fields for this launch, instead of the
    /// session's `launch`.
    #[serde(default, rename = "launch")]
    pub relaunch_envelope: Option<JsonMap>,
    /// Values to keep from the reply: variable name to JSON pointer into the reply.
    #[serde(default)]
    pub save: HashMap<String, String>,
    /// Stop the session unless the reply's `ok` equals this. Unset records either outcome.
    #[serde(default)]
    pub expect_ok: Option<bool>,
    /// Send the request again while it is refused with one of these error codes, until
    /// `timeout_s` has passed; only the last reply is recorded, and a step still refused that way
    /// when the time is up fails the recording. For a step that must wait until work the owner
    /// runs after an earlier reply has finished (`campaign_work_in_progress`), so every machine
    /// records the same answer; only on a step whose reference reply is another refusal. A
    /// foreground request only.
    #[serde(default)]
    pub retry_while: Vec<String>,
    /// Seconds to wait for the reply.
    #[serde(default = "default_step_timeout")]
    pub timeout_s: u64,
    /// Keep this narration stream attached while the reply is awaited, as the renderer does
    /// while a turn runs: `{"campaign_id": ..., "attempt_id": ...}` (placeholders replaced). A
    /// foreground request only. The heartbeats are not recorded. Without it, a turn that runs
    /// past the owner's initial attachment lease (120 s) is disconnected mid-turn.
    #[serde(default)]
    pub attach: Option<AttachStep>,
}

/// A step's [`Step::attach`]: the narration stream to heartbeat.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AttachStep {
    pub campaign_id: String,
    pub attempt_id: String,
}

/// A program a WebUI session runs while its host is up, from the checkout root: a browser test
/// pointed at the host through `env` (placeholders such as `${origin}` and `${address}` are
/// replaced). Its output goes to `<work>/run-<step id>.log`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RunStep {
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// Extra environment variables.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
}

/// One file or folder a session writes under its work folder.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SeedFile {
    /// Path relative to the work folder (`data/...` is inside the owner's data folder).
    pub path: String,
    /// Write this text.
    #[serde(default)]
    pub text: Option<String>,
    /// Write this value as canonical JSON (sorted keys, compact, UTF-8), as the updater writes
    /// its receipts.
    #[serde(default)]
    pub json: Option<Json>,
    /// Create a folder (and its parents) instead of a file.
    #[serde(default)]
    pub directory: bool,
    /// Copy this checkout file (relative to the checkout root), byte for byte.
    #[serde(default)]
    pub copy_from: Option<String>,
    /// With `copy_from`: also keep the file's bytes as `${<name>}`, in standard base64 without
    /// a newline, so a step can send the archive inline.
    #[serde(default)]
    pub base64_into: Option<String>,
}

/// A checkout file a session names: relative, inside the checkout, read from the checkout root
/// (the folder the tool runs from).
pub(crate) fn checkout_file(relative: &str) -> Result<Vec<u8>, String> {
    if Path::new(relative).is_absolute() || relative.split(['/', '\\']).any(|part| part == "..") {
        return Err(format!("checkout file {relative} must be a relative path inside the checkout"));
    }
    std::fs::read(relative).map_err(|error| format!("could not read checkout file {relative}: {error}"))
}

/// Write `seeds` under `work`, replacing placeholders first.
fn write_seeds(work: &Path, seeds: &[SeedFile], variables: &mut HashMap<String, Json>) -> Result<(), String> {
    for seed in seeds {
        let relative = match substitute(&Json::String(seed.path.clone()), variables)? {
            Json::String(text) => text,
            other => return Err(format!("seed path {} is not text: {other}", seed.path)),
        };
        if Path::new(&relative).is_absolute() || relative.split(['/', '\\']).any(|part| part == "..") {
            return Err(format!("seed path {relative} must stay inside the work folder"));
        }
        let path = work.join(&relative);
        if seed.directory {
            std::fs::create_dir_all(&path)
                .map_err(|error| format!("could not create {relative}: {error}"))?;
            continue;
        }
        let bytes = match (&seed.text, &seed.json, &seed.copy_from) {
            (Some(text), None, None) => substitute(&Json::String(text.clone()), variables)?
                .as_str()
                .map(|text| text.as_bytes().to_vec())
                .unwrap_or_default(),
            (None, Some(value), None) => sylvia_base::json::canonical_bytes(&substitute(value, variables)?),
            (None, None, Some(source)) => checkout_file(source)?,
            _ => {
                return Err(format!(
                    "seed {relative} needs exactly one of text, json, copy_from or directory"
                ))
            }
        };
        match (&seed.base64_into, &seed.copy_from) {
            (Some(name), Some(_)) => {
                variables.insert(name.clone(), sylvia_base::b64::b2a_base64(&bytes, false).into());
            }
            (Some(_), None) => return Err(format!("seed {relative} has base64_into without copy_from")),
            (None, _) => {}
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("could not create {relative}'s folder: {error}"))?;
        }
        std::fs::write(&path, bytes).map_err(|error| format!("could not write {relative}: {error}"))?;
    }
    Ok(())
}

/// A stand-in control step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum StandinControl {
    /// Wait until the stand-in holds a new request.
    WaitHeld,
    /// Let held `[late]` requests answer.
    Release,
}

/// Load a session file.
pub(crate) fn load(path: &Path) -> Result<Session, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{} is not a valid session: {error}", path.display()))
}

/// Run `session` against `command` in a fresh data folder under `work` and return the
/// recording. `work` must not exist yet; it is left in place for inspection.
/// Recordings are per platform: paths inside `<work>` keep the platform's separators.
pub(crate) fn record(session: &Session, command: &OwnerCommand, work: &Path) -> Result<Json, String> {
    if work.exists() {
        return Err(format!("{} already exists; a recording needs a fresh folder", work.display()));
    }
    // The owner gets its own data folder and its own empty user profile, so a run never reads
    // or writes the real profile and both owners start from the same nothing.
    let data_root = work.join("data");
    let home = work.join("home");
    for folder in [&data_root, &home.join("AppData/Roaming"), &home.join("AppData/Local"), &home.join("xdg")]
    {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("could not create {}: {error}", folder.display()))?;
    }
    // Without the `\\?\` prefix: the owner should see the path the desktop would give it.
    let work = PathBuf::from(plain_path(&work.canonicalize().map_err(|error| error.to_string())?));
    let (data_root, home) = (work.join("data"), work.join("home"));
    let database = data_root.join("authority.sqlite3");
    let mut command = command.clone();
    let profile = |path: PathBuf| plain_path(&path);
    for (key, value) in [
        ("USERPROFILE", profile(home.clone())),
        ("HOME", profile(home.clone())),
        ("APPDATA", profile(home.join("AppData/Roaming"))),
        ("LOCALAPPDATA", profile(home.join("AppData/Local"))),
        ("XDG_STATE_HOME", profile(home.join("xdg/state"))),
        ("XDG_CACHE_HOME", profile(home.join("xdg/cache"))),
        ("XDG_CONFIG_HOME", profile(home.join("xdg/config"))),
        ("XDG_DATA_HOME", profile(home.join("xdg/data"))),
    ] {
        // An explicit --env on the command line wins.
        if !command.env.iter().any(|(existing, _)| existing == key) {
            command.env.push((key.to_owned(), value));
        }
    }
    check_tool_list_reason(session)?;
    apply_session_env(&session.env, &mut command)?;
    unset_tool_list(&mut command);
    let stderr_file = work.join("owner-stderr.txt");
    if session.record_stderr {
        command.stderr_file = Some(stderr_file.clone());
    }
    let command = &command;

    let standin = if session.standin {
        let standin =
            Standin::start(session.standin_narration, Duration::from_millis(session.standin_delay_ms))?;
        match session.standin_usage.as_deref() {
            None => {}
            Some("measured") => standin.measure_usage(),
            Some(other) => return Err(format!("unknown standin_usage '{other}'")),
        }
        Some(standin)
    } else {
        None
    };
    let mut variables: HashMap<String, Json> = HashMap::new();
    let plain_work = plain_path(&work);
    variables.insert("data_root".into(), plain_path(&data_root).into());
    // A folder outside the data folder that a session may name as the application copy.
    let app_root = work.join("app");
    std::fs::create_dir_all(&app_root)
        .map_err(|error| format!("could not create {}: {error}", app_root.display()))?;
    variables.insert("app_root".into(), plain_path(&app_root).into());
    variables.insert("work".into(), plain_work.clone().into());
    // What the owner reports as its own version, so an owner of a later version is asked the
    // same thing.
    variables.insert("owner_version".into(), command.version.clone().into());
    write_seeds(&work, &session.seed_files, &mut variables)?;
    if let Some(standin) = &standin {
        variables.insert("standin_url".into(), standin.url.clone().into());
        variables.insert("standin_key".into(), standin::KEY.into());
        variables.insert("standin_model".into(), standin::MODEL.into());
    }

    let outcome = if session.webui {
        run_webui_steps(session, command, &data_root, &mut variables)
    } else {
        run_steps(session, command, &work, &database, &mut variables, standin.as_ref())
    };
    let model_requests = standin.map(Standin::finish).unwrap_or_default();
    let (ready, steps, exit_code, stopped) = outcome?;

    let mut recording = JsonMap::new();
    recording.insert("session".into(), session.name.clone().into());
    if let Some(env) = recorded_env(&session.env) {
        recording.insert("env".into(), env);
    }
    // Present only when the session did not run to the end; a reference never has it.
    if !stopped.is_null() {
        recording.insert("stopped".into(), stopped);
    }
    recording.insert("ready".into(), ready);
    recording.insert("steps".into(), Json::Array(steps));
    recording.insert("exit_code".into(), exit_code.map_or(Json::Null, Json::from));
    if session.record_stderr {
        let text = std::fs::read_to_string(&stderr_file).unwrap_or_default();
        recording.insert(
            "stderr".into(),
            Json::Array(text.lines().map(|line| Json::String(line.into())).collect()),
        );
    }
    if !session.must_not_contain.is_empty() {
        let mut haystack: Vec<u8> = Vec::new();
        if let Some(stderr) = recording.get("stderr") {
            haystack.extend_from_slice(stderr.to_string().as_bytes());
        }
        let mut pending = vec![work.clone()];
        while let Some(folder) = pending.pop() {
            for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else if path != stderr_file || session.record_stderr {
                    haystack.extend_from_slice(&std::fs::read(&path).unwrap_or_default());
                }
            }
        }
        let found = |needle: &[u8]| {
            !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
        };
        let mut verdicts = JsonMap::new();
        for text in &session.must_not_contain {
            // Placeholders (such as `${work}`) are filled in; the verdict keeps the template.
            let needle = substitute(&Json::String(text.clone()), &variables)?;
            let needle = needle.as_str().unwrap_or_default().to_owned();
            let escaped = Json::String(needle.clone()).to_string();
            let escaped = &escaped[1..escaped.len() - 1];
            let present = found(needle.as_bytes()) || found(escaped.as_bytes());
            verdicts.insert(text.clone(), if present { "present" } else { "absent" }.into());
        }
        recording.insert("must_not_contain".into(), Json::Object(verdicts));
    }
    recording.insert("model_requests".into(), Json::Array(model_requests));
    let mut dumped = if database.exists() { dbdump::dump(&database)? } else { Json::Null };
    // Present only when the run saved a context-ledger journal: whether its chain links up, as
    // run (the head values themselves are fresh and not compared).
    if let Some(verdict) = journal_chain::verdict(&dumped) {
        recording.insert("journal_chain".into(), verdict);
    }
    summarise_tables(&mut dumped, &session.summarise_tables)?;
    recording.insert("database".into(), dumped);
    recording.insert("files".into(), list_files(&data_root)?);

    // Run-specific locations become fixed words so recordings from different machines and
    // different owners line up.
    let mut text = Json::Object(recording).to_string();
    let escaped_work = serde_json::to_string(&plain_work).expect("a path is a string");
    let escaped_work = &escaped_work[1..escaped_work.len() - 1];
    text = text.replace(escaped_work, "<work>");
    text = text.replace(&escaped_work.replace("\\\\", "/"), "<work>");
    if let Some(Json::String(address)) = variables.get("address") {
        // Only the loopback address varies between runs; a remote origin is the session's own.
        text = text.replace(&format!("http://{address}"), "<webui_origin>");
        text = text.replace(address.as_str(), "<webui_authority>");
        // The local cookie is named after the port.
        if let Some((_, port)) = address.rsplit_once(':') {
            text = text.replace(&format!("sylvia_webui_{port}"), "sylvia_webui_<port>");
        }
    }
    if let Some(Json::String(url)) = variables.get("standin_url") {
        text = text.replace(url.as_str(), "<standin_url>");
        text = text.replace(url.trim_end_matches("/v1"), "<standin_origin>");
    }
    serde_json::from_str(&text)
        .map_err(|error| format!("recording is not valid JSON after cleaning: {error}"))
}

/// Replace the rows of matching tables with one hash over them.
fn summarise_tables(database: &mut Json, patterns: &[String]) -> Result<(), String> {
    let patterns = patterns
        .iter()
        .map(|pattern| {
            regex::Regex::new(pattern).map_err(|error| format!("bad table pattern {pattern}: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let Some(tables) = database.get_mut("tables").and_then(Json::as_object_mut) else {
        return Ok(());
    };
    for (name, table) in tables.iter_mut() {
        if !patterns.iter().any(|pattern| pattern.is_match(name)) {
            continue;
        }
        if let Some(entry) = table.as_object_mut() {
            if let Some(rows) = entry.shift_remove("rows") {
                entry.insert("rows_sha256".into(), sylvia_base::hash::sha256_hex(rows.to_string()).into());
            }
        }
    }
    Ok(())
}

/// The ready message, the recorded steps, the owner's exit code, and why the session stopped
/// early (`null` when it ran to the end).
type StepsOutcome = (Json, Vec<Json>, Option<i32>, Json);

fn run_steps(
    session: &Session,
    command: &OwnerCommand,
    work: &Path,
    database: &Path,
    variables: &mut HashMap<String, Json>,
    standin: Option<&Standin>,
) -> Result<StepsOutcome, String> {
    let ready_timeout = Duration::from_secs(session.ready_timeout_s);
    let first = launch_fields(&session.launch, variables)?;
    // `owner` is `None` after a refused launch; its exit code is then in `refused_exit`.
    let (mut owner, ready, mut refused_exit) =
        match Owner::launch_with(command, database, "sylvia-compare", &first, ready_timeout)? {
            Launch::Ready(owner) => {
                let ready = owner.ready.clone();
                (Some(owner), ready, None)
            }
            Launch::Refused { reply, exit_code } => (None, reply, Some(exit_code)),
        };
    let mut recorded = Vec::new();
    let mut closed_by_shutdown = false;
    let mut stopped = Json::Null;
    for (index, step) in session.steps.iter().enumerate() {
        let id = step.id.clone().unwrap_or_else(|| format!("s{index}"));
        let mut entry = JsonMap::new();
        if step.relaunch {
            let exit_code = match (owner.take(), refused_exit.take()) {
                (Some(running), _) if closed_by_shutdown => running.close(Duration::from_secs(60))?,
                (None, Some(exit_code)) => exit_code,
                _ => return Err(format!("step {index} relaunches the owner without a shutdown before it")),
            };
            write_seeds(work, &step.seed, variables)?;
            let extra = launch_fields(step.relaunch_envelope.as_ref().unwrap_or(&session.launch), variables)?;
            entry.insert("relaunch".into(), true.into());
            entry.insert("exit_code".into(), exit_code.map_or(Json::Null, Json::from));
            match Owner::launch_with(command, database, "sylvia-compare", &extra, ready_timeout)? {
                Launch::Ready(started) => {
                    entry.insert("ready".into(), started.ready.clone());
                    owner = Some(started);
                }
                Launch::Refused { reply, exit_code } => {
                    entry.insert("ready".into(), reply);
                    refused_exit = Some(exit_code);
                }
            }
            closed_by_shutdown = false;
            recorded.push(Json::Object(entry));
            continue;
        }
        if let Some(seconds) = step.hold_saves_s {
            hold_saves(database, Duration::from_secs(seconds))?;
            entry.insert("hold_saves_s".into(), seconds.into());
        }
        if let Some(seconds) = step.sleep_s {
            std::thread::sleep(Duration::from_secs(seconds));
            entry.insert("sleep_s".into(), seconds.into());
        }
        if step.hold_saves_s.or(step.sleep_s).is_some() {
            recorded.push(Json::Object(entry));
            continue;
        }
        let Some(owner) = owner.as_mut() else {
            return Err(format!("step {index} needs a running owner, but its launch was refused"));
        };
        if let Some(control) = step.standin {
            let standin =
                standin.ok_or(format!("step {index} controls the stand-in, which is not started"))?;
            let name = match control {
                StandinControl::WaitHeld => "wait_held",
                StandinControl::Release => "release",
            };
            entry.insert("standin".into(), name.into());
            recorded.push(Json::Object(entry));
            match control {
                StandinControl::WaitHeld => {
                    if let Err(reason) = standin.wait_held(Duration::from_secs(step.timeout_s)) {
                        stopped = Json::String(format!(
                            "step {index} (wait_held): {reason}; {} of {} steps ran",
                            index + 1,
                            session.steps.len()
                        ));
                        break;
                    }
                }
                StandinControl::Release => standin.release(),
            }
            continue;
        }
        let reply = if let Some(await_id) = &step.await_id {
            entry.insert("await".into(), await_id.clone().into());
            Some(owner.reply(await_id, Duration::from_secs(step.timeout_s))?)
        } else {
            let method =
                step.method.as_deref().ok_or(format!("step {index} has neither method nor await"))?;
            let empty = Json::Object(JsonMap::new());
            let params = substitute(if step.params.is_null() { &empty } else { &step.params }, variables)?;
            entry.insert("id".into(), id.clone().into());
            entry.insert("method".into(), method.into());
            entry.insert("params".into(), recorded_params(&step.params, &empty, variables)?);
            let attachment = match &step.attach {
                Some(_) if step.background => {
                    return Err(format!(
                        "step {index} attaches to a stream, which needs a foreground request"
                    ))
                }
                Some(attach) => {
                    let text = |value: &str| match substitute(&Json::String(value.to_owned()), variables)? {
                        Json::String(text) => Ok(text),
                        other => Err(format!("step {index}'s attach value {other} is not text")),
                    };
                    Some(Attachment {
                        campaign_id: text(&attach.campaign_id)?,
                        attempt_id: text(&attach.attempt_id)?,
                    })
                }
                None => None,
            };
            if step.background && !step.retry_while.is_empty() {
                return Err(format!(
                    "step {index} retries a refused request, which needs a foreground request"
                ));
            }
            owner.request(&id, method, &params)?;
            if step.background {
                // A background shutdown is taken as closing; its reply is collected later.
                closed_by_shutdown |= method == "shutdown";
                entry.insert("background".into(), true.into());
                None
            } else {
                let deadline = Instant::now() + Duration::from_secs(step.timeout_s);
                let mut reply =
                    owner.reply_attached(&id, Duration::from_secs(step.timeout_s), attachment.as_ref())?;
                while refused_with(&reply, &step.retry_while) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(100));
                    owner.request(&id, method, &params)?;
                    reply = owner.reply_attached(
                        &id,
                        deadline.saturating_duration_since(Instant::now()),
                        attachment.as_ref(),
                    )?;
                }
                if refused_with(&reply, &step.retry_while) {
                    let code = reply.pointer("/error/code").and_then(Json::as_str).unwrap_or_default();
                    return Err(format!(
                        "step {index} ({method}) was still refused with {code} after {} s of retries",
                        step.timeout_s
                    ));
                }
                // Only a shutdown the owner accepted closes it; a refused one (the recovery-only
                // owner refuses one with parameters) leaves it running.
                closed_by_shutdown |= method == "shutdown" && reply.get("ok") == Some(&Json::Bool(true));
                Some(reply)
            }
        };
        // A step the session depends on that goes wrong stops the session. What was recorded
        // up to there is kept, so a check still shows how far an owner gets.
        let mut stop = None;
        if let Some(reply) = reply {
            let ok = reply.get("ok").and_then(Json::as_bool);
            let method = step.method.as_deref().unwrap_or("await");
            if let Some(expected) = step.expect_ok.filter(|expected| ok != Some(*expected)) {
                let code = reply.pointer("/error/code").and_then(Json::as_str).unwrap_or("no error code");
                stop = Some(format!("step {index} ({method}) needed ok={expected} and got {code}"));
            }
            for (name, pointer) in &step.save {
                match reply.pointer(pointer) {
                    Some(value) => {
                        variables.insert(name.clone(), value.clone());
                    }
                    None if stop.is_none() => {
                        stop = Some(format!("step {index} ({method}) has nothing at {pointer} to save"));
                    }
                    None => {}
                }
            }
            entry.insert("reply".into(), reply);
        }
        recorded.push(Json::Object(entry));
        if let Some(reason) = stop {
            stopped = Json::String(format!("{reason}; {} of {} steps ran", index + 1, session.steps.len()));
            break;
        }
        // After a shutdown only a relaunch may follow; anything else ends the session.
        if closed_by_shutdown && !session.steps.get(index + 1).is_some_and(|next| next.relaunch) {
            break;
        }
    }
    let exit_code = match owner {
        Some(owner) => owner.close(Duration::from_secs(60))?,
        None => refused_exit.flatten(),
    };
    Ok((ready, recorded, exit_code, stopped))
}

/// [`Step::hold_saves_s`]: take the write lock of `database`, and release it `time` later.
fn hold_saves(database: &Path, time: Duration) -> Result<(), String> {
    let failed = |error: rusqlite::Error| format!("could not hold the saves: {error}");
    let connection = rusqlite::Connection::open(database).map_err(failed)?;
    connection.busy_timeout(Duration::from_secs(30)).map_err(failed)?;
    connection.execute_batch("BEGIN IMMEDIATE").map_err(failed)?;
    std::thread::spawn(move || {
        std::thread::sleep(time);
        // Nothing was written, so ending the transaction only lets the lock go.
        let _ = connection.execute_batch("ROLLBACK");
    });
    Ok(())
}

/// Whether `reply` is a refusal with one of `codes`.
fn refused_with(reply: &Json, codes: &[String]) -> bool {
    reply.get("ok") == Some(&Json::Bool(false))
        && reply
            .pointer("/error/code")
            .and_then(Json::as_str)
            .is_some_and(|code| codes.iter().any(|c| c == code))
}

/// Extra launch-envelope fields with their placeholders replaced.
fn launch_fields(extra: &JsonMap, variables: &HashMap<String, Json>) -> Result<JsonMap, String> {
    match substitute(&Json::Object(extra.clone()), variables)? {
        Json::Object(extra) => Ok(extra),
        _ => unreachable!("an object stays an object"),
    }
}

/// Where the `run` step `id` of a session recorded in `work` leaves its output.
fn run_log(work: &Path, id: &str) -> PathBuf {
    work.join(format!("run-{id}.log"))
}

/// The end of a recorded `run` step's output, or why it can't be read. The recording's own `log`
/// names no real folder: `<work>` stands for it there.
pub(crate) fn run_output(work: &Path, step: &Json, lines: usize) -> String {
    let log = run_log(work, step["id"].as_str().unwrap_or_default());
    match std::fs::read(&log) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let all: Vec<_> = text.lines().collect();
            all[all.len().saturating_sub(lines)..].join("\n")
        }
        Err(error) => format!("its output can't be read: {}: {error}", log.display()),
    }
}

/// Run `run` while the host is up and record its exit code (or `null` when it was stopped at
/// the step's timeout).
fn run_program(
    run: &RunStep,
    id: &str,
    data_root: &Path,
    variables: &HashMap<String, Json>,
    timeout: Duration,
) -> Result<Json, String> {
    let text = |value: &str| -> Result<String, String> {
        match substitute(&Json::String(value.to_owned()), variables)? {
            Json::String(text) => Ok(text),
            other => Ok(other.to_string()),
        }
    };
    let argv = run.argv.iter().map(|value| text(value)).collect::<Result<Vec<_>, _>>()?;
    let (program, arguments) = argv.split_first().ok_or("a run step needs a program")?;
    let work = data_root.parent().unwrap_or(data_root);
    let log_path = run_log(work, id);
    let log = std::fs::File::create(&log_path)
        .map_err(|error| format!("could not create {}: {error}", log_path.display()))?;
    let mut command = std::process::Command::new(program);
    command
        .args(arguments)
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log);
    for (name, value) in &run.env {
        command.env(name, text(value)?);
    }
    let mut child = command.spawn().map_err(|error| format!("could not start {program}: {error}"))?;
    let deadline = std::time::Instant::now() + timeout;
    let code = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status.code().map_or(Json::Null, Json::from);
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            break Json::Null;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut entry = JsonMap::new();
    entry.insert("id".into(), id.into());
    entry.insert("run".into(), Json::Array(run.argv.iter().cloned().map(Json::from).collect()));
    entry.insert("exit".into(), code);
    entry.insert("log".into(), plain_path(&log_path).into());
    Ok(Json::Object(entry))
}

/// Run a WebUI session: start the host, send each request, then wait for the host to exit
/// (a session ends with a request to `/api/stop`).
fn run_webui_steps(
    session: &Session,
    command: &OwnerCommand,
    data_root: &Path,
    variables: &mut HashMap<String, Json>,
) -> Result<StepsOutcome, String> {
    let mut scripted = command.clone();
    let owner_log = data_root.parent().unwrap_or(data_root).join("scripted-owner.log");
    if let Some(rules) = &session.scripted_owner {
        let rules_file = data_root.parent().unwrap_or(data_root).join("scripted-owner.json");
        std::fs::write(&rules_file, rules.to_string())
            .map_err(|error| format!("could not write the scripted owner's rules: {error}"))?;
        let program = std::env::current_exe().map_err(|error| error.to_string())?;
        for (name, value) in [
            ("SYLVIA_GM_OWNER_EXECUTABLE", plain_path(&program)),
            (crate::scripted_owner::RULES_VARIABLE, plain_path(&rules_file)),
            (crate::scripted_owner::LOG_VARIABLE, plain_path(&owner_log)),
        ] {
            scripted.env.push((name.to_owned(), value));
        }
        variables.insert("owner_log".into(), plain_path(&owner_log).into());
    }
    let command = &scripted;
    let launch = |variables: &mut HashMap<String, Json>| -> Result<crate::webui::Host, String> {
        let host = crate::webui::Host::launch(
            command,
            data_root,
            session.webui_remote.as_ref(),
            Duration::from_secs(session.ready_timeout_s),
        )?;
        variables.insert("origin".into(), host.origin.clone().into());
        variables.insert("authority".into(), host.authority.clone().into());
        variables.insert("address".into(), host.address.clone().into());
        variables.insert("cookie".into(), "".into());
        if session.scripted_owner.is_some() {
            variables.insert("owner_log".into(), plain_path(&owner_log).into());
        }
        Ok(host)
    };
    let mut host = launch(variables)?;
    let mut recorded = Vec::new();
    let mut stopped = Json::Null;
    // Each response body by step id, for a later `content_from_step` upload.
    let mut bodies: HashMap<String, Vec<u8>> = HashMap::new();
    for (index, step) in session.steps.iter().enumerate() {
        let id = step.id.clone().unwrap_or_else(|| format!("s{index}"));
        if !step.retry_while.is_empty() {
            return Err(format!("step {index} retries a refused request, which WebUI sessions don't do"));
        }
        if step.relaunch {
            // The host stopped by an earlier step (`/api/stop`) is waited for, then started again
            // with the same command on the same data folder; its address, origin and cookie are
            // new. `host_stays_up` applies only to the host the session ends with.
            let (exit_code, output, problem) = host.finish(Duration::from_secs(60));
            write_seeds(data_root.parent().unwrap_or(data_root), &step.seed, variables)?;
            let mut entry = JsonMap::new();
            entry.insert("id".into(), id.clone().into());
            entry.insert("relaunch".into(), true.into());
            entry.insert("exit_code".into(), exit_code.map_or(Json::Null, Json::from));
            entry.insert("output".into(), Json::Array(output.into_iter().map(Json::String).collect()));
            if let Some(problem) = problem {
                // A host that did not stop cleanly fails the session, as any `expect` does.
                entry.insert(
                    "expect_failed".into(),
                    format!("the host before the relaunch: {problem}").into(),
                );
            }
            recorded.push(Json::Object(entry));
            host = launch(variables)?;
            continue;
        }
        if let Some(run) = &step.run {
            recorded.push(run_program(run, &id, data_root, variables, Duration::from_secs(step.timeout_s))?);
            continue;
        }
        if let Some(seconds) = step.sleep_s {
            std::thread::sleep(Duration::from_secs(seconds));
            recorded.push(serde_json::json!({"id": id, "sleep_s": seconds}));
            continue;
        }
        if let Some(check) = &step.owner_log {
            let method = check["method"].as_str().unwrap_or_default();
            let count = std::fs::read_to_string(&owner_log)
                .unwrap_or_default()
                .lines()
                .filter(|line| {
                    serde_json::from_str::<Json>(line)
                        .ok()
                        .and_then(|row| row["method"].as_str().map(str::to_owned))
                        == Some(method.to_owned())
                })
                .count();
            let mut entry = JsonMap::new();
            entry.insert("id".into(), id.clone().into());
            entry.insert("owner_log".into(), serde_json::json!({"method": method, "count": count}));
            if Some(count as u64) != check["count"].as_u64() {
                entry.insert(
                    "expect_failed".into(),
                    format!("the owner received {count} {method} request(s), expected {}", check["count"])
                        .into(),
                );
            }
            recorded.push(Json::Object(entry));
            continue;
        }
        let Some(raw) = &step.http else {
            return Err(format!("step {index} of a WebUI session has no http request"));
        };
        let substituted = substitute(raw, variables)?;
        let mut request: crate::webui::HttpStep = serde_json::from_value(substituted.clone())
            .map_err(|error| format!("step {index} is not a valid http request: {error}"))?;
        for part in request.multipart.iter_mut().flatten() {
            part.content_bytes = match (&part.content_from_step, &part.content_from_file) {
                (Some(source), None) => Some(
                    bodies
                        .get(source)
                        .ok_or(format!("step {index} uploads the body of step {source}, which has not run"))?
                        .clone(),
                ),
                (None, Some(file)) => Some(checkout_file(file)?),
                (None, None) => None,
                (Some(_), Some(_)) => {
                    return Err(format!("step {index} names both content_from_step and content_from_file"));
                }
            };
        }
        let (response, sent) =
            crate::webui::send(&request, &host.authority, &host.address, Duration::from_secs(step.timeout_s))
                .map_err(|error| format!("step {index}: {error}"))?;
        let mut entry = JsonMap::new();
        entry.insert("id".into(), id.clone().into());
        let mut http = JsonMap::new();
        http.insert("method".into(), request.method.clone().into());
        http.insert("path".into(), request.path.clone().into());
        http.insert(
            "headers".into(),
            Json::Array(
                sent.into_iter().map(|(name, value)| Json::Array(vec![name.into(), value.into()])).collect(),
            ),
        );
        for key in ["json", "text", "repeat", "multipart", "chunked"] {
            if let Some(value) = substituted.get(key) {
                http.insert(key.into(), value.clone());
            }
        }
        entry.insert("http".into(), Json::Object(http));
        let mut recorded_response = crate::webui::record_response(&response);
        if session.frontend_files {
            crate::webui::frontend_response(
                &mut recorded_response,
                &request.method,
                &request.path,
                &response.body,
                Path::new(crate::webui::FRONTEND),
            )
            .map_err(|error| format!("step {index}: {error}"))?;
        }
        bodies.insert(id.clone(), response.body.clone());
        if step.save_cookie {
            variables.insert("cookie".into(), crate::webui::cookies(&response).into());
        }
        if let Some(name) = &step.save_cookie_as {
            variables.insert(name.clone(), crate::webui::cookies(&response).into());
        }
        let mut stop = None;
        for (name, pointer) in &step.save {
            match recorded_response.pointer(pointer) {
                Some(value) => {
                    variables.insert(name.clone(), value.clone());
                }
                None => stop = Some(format!("step {index} has nothing at {pointer} to save")),
            }
        }
        let mut problems = Vec::new();
        for (pointer, want) in &step.expect {
            let got = recorded_response.pointer(pointer);
            if got != Some(want) {
                problems.push(format!(
                    "{pointer} is {}, expected {want}",
                    got.map_or("missing".into(), Json::to_string)
                ));
            }
        }
        if let Some(other) = &step.expect_same_as {
            let earlier = recorded
                .iter()
                .find(|row| row["id"].as_str() == Some(other.as_str()))
                .map(|row| row["response"]["json"].clone());
            if earlier.as_ref() != Some(&recorded_response["json"]) {
                problems.push(format!("the body differs from step {other}'s"));
            }
        }
        if !problems.is_empty() {
            entry.insert("expect_failed".into(), problems.join("; ").into());
        }
        if let Some(target) = &step.save_body {
            let target = substitute(&Json::String(target.clone()), variables)?;
            let target = target.as_str().unwrap_or_default();
            std::fs::write(target, &response.body)
                .map_err(|error| format!("step {index}: could not save the body: {error}"))?;
        }
        entry.insert("response".into(), recorded_response);
        recorded.push(Json::Object(entry));
        if let Some(reason) = stop {
            stopped = Json::String(format!("{reason}; {} of {} steps ran", index + 1, session.steps.len()));
            break;
        }
    }
    let (exit_code, output, problem) = if session.host_stays_up {
        host.end_running(Duration::from_secs(2))
    } else {
        host.finish(Duration::from_secs(60))
    };
    if let (Some(problem), true) = (problem, stopped.is_null()) {
        stopped = Json::String(problem);
    }
    let mut ready = JsonMap::new();
    ready.insert("output".into(), Json::Array(output.into_iter().map(Json::String).collect()));
    Ok((Json::Object(ready), recorded, exit_code, stopped))
}

/// A step's parameters as the recording keeps them: `${owner_version}` written as the
/// recordings' version, so a later owner's own version, which it was sent, is not a difference.
fn recorded_params(params: &Json, empty: &Json, variables: &HashMap<String, Json>) -> Result<Json, String> {
    let mut recorded = variables.clone();
    recorded.insert("owner_version".into(), sylvia_compare::diff::REFERENCE_VERSION.into());
    substitute(if params.is_null() { empty } else { params }, &recorded)
}

/// Replace `${name}` in every string of `value`. A string that is exactly one placeholder
/// takes the saved value's own type; otherwise the value is spliced in as text.
fn substitute(value: &Json, variables: &HashMap<String, Json>) -> Result<Json, String> {
    Ok(match value {
        Json::String(text) => {
            if let Some(name) = text.strip_prefix("${").and_then(|rest| rest.strip_suffix('}')) {
                if !name.contains("${") {
                    return variables.get(name).cloned().ok_or(format!("no saved value named {name}"));
                }
            }
            let mut out = String::new();
            let mut rest = text.as_str();
            while let Some(start) = rest.find("${") {
                let end = rest[start..].find('}').ok_or(format!("unclosed placeholder in {text}"))? + start;
                let name = &rest[start + 2..end];
                out.push_str(&rest[..start]);
                match variables.get(name).ok_or(format!("no saved value named {name}"))? {
                    Json::String(found) => out.push_str(found),
                    other => out.push_str(&other.to_string()),
                }
                rest = &rest[end + 1..];
            }
            out.push_str(rest);
            Json::String(out)
        }
        Json::Array(items) => {
            Json::Array(items.iter().map(|item| substitute(item, variables)).collect::<Result<_, _>>()?)
        }
        Json::Object(map) => {
            let mut out = JsonMap::new();
            for (key, item) in map {
                out.insert(key.clone(), substitute(item, variables)?);
            }
            Json::Object(out)
        }
        other => other.clone(),
    })
}

/// A path without Windows' `\\?\` prefix, as the owner itself would print it.
fn plain_path(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text)
}

/// Text files up to this size are recorded whole; larger files by hash.
const INLINE_TEXT_BYTES: usize = 16 * 1024;

/// Every file under the data folder, in path order.
///
/// Database files are listed by name only: their contents are in the dump and their sizes vary
/// with page reuse. JSON-lines logs are recorded as parsed lines so rules can reach inside.
/// Small text files are recorded whole and everything else by size and SHA-256, so a file the
/// owner writes is compared byte for byte.
fn list_files(root: &Path) -> Result<Json, String> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let entries = std::fs::read_dir(&folder)
            .map_err(|error| format!("could not list {}: {error}", folder.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = path.strip_prefix(root).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            let mut item = JsonMap::new();
            item.insert("path".into(), relative.clone().into());
            if relative.contains(".sqlite") {
                found.push((relative, item));
                continue;
            }
            let bytes = std::fs::read(&path)
                .map_err(|error| format!("could not read {}: {error}", path.display()))?;
            let text = std::str::from_utf8(&bytes).ok();
            if let (true, Some(text)) = (relative.ends_with(".jsonl"), text) {
                let lines = text
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap_or_else(|_| Json::String(line.to_owned())))
                    .collect();
                item.insert("lines".into(), Json::Array(lines));
            } else {
                item.insert("bytes".into(), bytes.len().into());
                // Inline text is compared character for character, and scrub rules can reach
                // into it (a protected credential differs on every save); a hash could not.
                match text {
                    Some(text) if bytes.len() <= INLINE_TEXT_BYTES => {
                        item.insert("text".into(), text.into());
                    }
                    _ => {
                        item.insert("sha256".into(), sylvia_base::hash::sha256_hex(&bytes).into());
                    }
                }
            }
            found.push((relative, item));
        }
    }
    found.sort_by(|left, right| left.0.cmp(&right.0));
    Ok(found.into_iter().map(|(_, item)| Json::Object(item)).collect())
}

/// The variables `record` gives every owner its own empty profile with; a session may not
/// replace them.
const PROFILE_VARIABLES: [&str; 8] = [
    "USERPROFILE",
    "HOME",
    "APPDATA",
    "LOCALAPPDATA",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
];

/// Add a session's `env` to the owner's command, refusing a profile variable, an empty name or
/// one with `=`, and a variable `--env` also sets (which would make the run differ from the
/// session file without the recording showing it).
fn apply_session_env(
    env: &std::collections::BTreeMap<String, String>,
    command: &mut OwnerCommand,
) -> Result<(), String> {
    for (key, value) in env {
        if key.is_empty() || key.contains('=') || key.contains('\0') || value.contains('\0') {
            return Err(format!("session env variable {key:?} is not a valid environment variable"));
        }
        if PROFILE_VARIABLES.iter().any(|reserved| reserved.eq_ignore_ascii_case(key)) {
            return Err(format!(
                "session env may not set {key}: the comparison tool owns the profile folders"
            ));
        }
        if command.env.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(key)) {
            return Err(format!("{key} is set both by --env and by the session's env"));
        }
        command.env.push((key.clone(), value.clone()));
    }
    Ok(())
}

/// The variable that chooses the Game Master's tool list.
const TOOL_LIST: &str = "SYLVIA_GM_TOOL_LIST";

/// Refuse a session that names a tool list without saying why, or gives a reason for none.
fn check_tool_list_reason(session: &Session) -> Result<(), String> {
    let named = session.env.keys().any(|key| key.eq_ignore_ascii_case(TOOL_LIST));
    let reason = session.tool_list_reason.as_deref().is_some_and(|reason| !reason.trim().is_empty());
    match (named, reason) {
        (true, false) => Err(format!("session env names {TOOL_LIST}; tool_list_reason must say why")),
        (false, true) => Err(format!("tool_list_reason is given but env does not name {TOOL_LIST}")),
        _ => Ok(()),
    }
}

/// Set the tool list empty, which the owner reads as unset, unless `--env` or the session names
/// one: the route's production list, whatever the shell running the tool has set.
fn unset_tool_list(command: &mut OwnerCommand) {
    if !command.env.iter().any(|(existing, _)| existing.eq_ignore_ascii_case(TOOL_LIST)) {
        command.env.push((TOOL_LIST.to_owned(), String::new()));
    }
}

/// The recording's `env`: the session's variables in name order, or nothing when it sets none,
/// so recordings of sessions without `env` stay as they were.
fn recorded_env(env: &std::collections::BTreeMap<String, String>) -> Option<Json> {
    (!env.is_empty()).then(|| {
        Json::Object(env.iter().map(|(key, value)| (key.clone(), Json::String(value.clone()))).collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session_with_env(env: Json) -> Result<Session, serde_json::Error> {
        serde_json::from_value(json!({"name": "s", "description": "d", "steps": [], "env": env}))
    }

    #[test]
    fn a_step_retries_only_a_refusal_it_names() {
        let codes = ["campaign_work_in_progress".to_owned()];
        let busy = json!({"ok": false, "error": {"code": "campaign_work_in_progress"}});
        let stale = json!({"ok": false, "error": {"code": "stale_revision"}});
        assert!(refused_with(&busy, &codes));
        assert!(!refused_with(&stale, &codes));
        assert!(!refused_with(&json!({"ok": true, "result": {}}), &codes));
        assert!(!refused_with(&busy, &[]));
        let step: Step =
            serde_json::from_value(json!({"method": "m", "retry_while": ["campaign_work_in_progress"]}))
                .unwrap();
        assert_eq!(step.retry_while, codes);
    }

    #[test]
    fn a_failed_run_step_shows_what_it_printed() {
        let work = std::env::temp_dir().join(format!("sylvia-compare-run-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        // This test program, given an option it doesn't have.
        let program = std::env::current_exe().unwrap();
        let run: RunStep =
            serde_json::from_value(json!({"argv": [plain_path(&program), "--not-an-option"]})).unwrap();
        let step = run_program(&run, "browser", &work.join("data"), &HashMap::new(), Duration::from_secs(60))
            .unwrap();
        // As the recording keeps it, with the work folder's name replaced.
        let mut recorded = step.clone();
        recorded["log"] = json!("<work>/run-browser.log");
        let shown = run_output(&work, &recorded, 60);
        let missing = run_output(&work, &json!({"id": "another"}), 60);
        std::fs::remove_dir_all(&work).unwrap();
        assert_ne!(step["exit"], json!(0));
        assert!(shown.contains("not-an-option"), "{shown}");
        assert!(missing.contains("can't be read"), "{missing}");
    }

    #[test]
    fn the_tool_list_is_the_production_one_unless_named() {
        let mut command = OwnerCommand::default();
        unset_tool_list(&mut command);
        assert_eq!(command.env, [("SYLVIA_GM_TOOL_LIST".to_owned(), String::new())]);
        let mut named = OwnerCommand::default();
        named.env.push(("SYLVIA_GM_TOOL_LIST".into(), "stable".into()));
        unset_tool_list(&mut named);
        assert_eq!(named.env, [("SYLVIA_GM_TOOL_LIST".to_owned(), "stable".to_owned())]);
    }

    #[test]
    fn a_named_tool_list_needs_a_reason() {
        let session = |env: Json, reason: Json| -> Session {
            serde_json::from_value(
                json!({"name": "s", "description": "d", "steps": [], "env": env, "tool_list_reason": reason}),
            )
            .unwrap()
        };
        assert!(check_tool_list_reason(&session(json!({}), Json::Null)).is_ok());
        assert!(
            check_tool_list_reason(&session(json!({"SYLVIA_GM_TOOL_LIST": "fixed"}), json!("why"))).is_ok()
        );
        let error = check_tool_list_reason(&session(json!({"SYLVIA_GM_TOOL_LIST": "fixed"}), json!(" ")))
            .unwrap_err();
        assert!(error.contains("must say why"), "{error}");
        let error = check_tool_list_reason(&session(json!({"A_FLAG": "1"}), json!("why"))).unwrap_err();
        assert!(error.contains("does not name"), "{error}");
    }

    #[test]
    fn session_env_is_text_applied_to_the_owner_and_recorded() {
        let session = session_with_env(json!({"SYLVIA_GM_TOOL_LIST": "stable", "A_FLAG": "1"})).unwrap();
        let mut command = OwnerCommand {
            program: "owner".into(),
            args: Vec::new(),
            env: vec![("HOME".into(), "h".into())],
            stderr_file: None,
            version: String::new(),
        };
        apply_session_env(&session.env, &mut command).unwrap();
        assert_eq!(
            command.env,
            vec![
                ("HOME".to_owned(), "h".to_owned()),
                ("A_FLAG".to_owned(), "1".to_owned()),
                ("SYLVIA_GM_TOOL_LIST".to_owned(), "stable".to_owned()),
            ]
        );
        // Recorded in name order, so a recording made with other values differs.
        assert_eq!(
            recorded_env(&session.env).map(|env| env.to_string()),
            Some(r#"{"A_FLAG":"1","SYLVIA_GM_TOOL_LIST":"stable"}"#.to_owned())
        );
        let other = session_with_env(json!({"SYLVIA_GM_TOOL_LIST": "fixed", "A_FLAG": "1"})).unwrap();
        assert_ne!(recorded_env(&session.env), recorded_env(&other.env));
        // A session without `env` records nothing, so existing recordings are unchanged.
        let plain: Session =
            serde_json::from_value(json!({"name": "s", "description": "d", "steps": []})).unwrap();
        assert!(plain.env.is_empty());
        assert_eq!(recorded_env(&plain.env), None);
    }

    #[test]
    fn session_env_refuses_non_text_profile_and_conflicting_variables() {
        assert!(session_with_env(json!({"FLAG": 1})).is_err());
        assert!(session_with_env(json!({"FLAG": null})).is_err());
        assert!(session_with_env(json!(["FLAG"])).is_err());
        let command = || OwnerCommand {
            program: "owner".into(),
            args: Vec::new(),
            env: vec![("FLAG".into(), "cli".into())],
            stderr_file: None,
            version: String::new(),
        };
        for (env, message) in [
            (json!({"HOME": "/elsewhere"}), "may not set HOME"),
            (json!({"xdg_data_home": "/elsewhere"}), "may not set xdg_data_home"),
            (json!({"flag": "session"}), "set both by --env"),
            (json!({"": "x"}), "not a valid environment variable"),
            (json!({"A=B": "x"}), "not a valid environment variable"),
        ] {
            let session = session_with_env(env).unwrap();
            let error = apply_session_env(&session.env, &mut command()).unwrap_err();
            assert!(error.contains(message), "{error}");
        }
    }

    #[test]
    fn a_step_may_attach_to_a_narration_stream() {
        let session: Session = serde_json::from_value(json!({"name": "s", "description": "d", "steps": [
            {"method": "submit_session_input", "params": {},
             "attach": {"campaign_id": "${campaign_id}", "attempt_id": "attempt-1"}},
            {"method": "snapshot", "params": {}},
        ]}))
        .unwrap();
        let attach = session.steps[0].attach.as_ref().unwrap();
        assert_eq!(
            (attach.campaign_id.as_str(), attach.attempt_id.as_str()),
            ("${campaign_id}", "attempt-1")
        );
        assert!(session.steps[1].attach.is_none());
        let unknown = json!({"name": "s", "description": "d", "steps": [
            {"method": "m", "params": {}, "attach": {"campaign_id": "c", "attempt_id": "a", "generation": 1}},
        ]});
        assert!(serde_json::from_value::<Session>(unknown).is_err());
    }

    #[test]
    fn placeholders_keep_types_or_splice_text() {
        let mut variables = HashMap::new();
        variables.insert("revision".to_owned(), json!(3));
        variables.insert("name".to_owned(), json!("Rift"));
        let value =
            json!({"expected": "${revision}", "label": "${name}-draft-${revision}", "n": [1, "${name}"]});
        assert_eq!(
            substitute(&value, &variables).unwrap(),
            json!({"expected": 3, "label": "Rift-draft-3", "n": [1, "Rift"]})
        );
        assert!(substitute(&json!("${missing}"), &variables).is_err());
    }
}
