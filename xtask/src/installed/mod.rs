//! Installed-application check for the Sylvia GM Linux AppImage, run from one command.
//!
//!     cargo xtask linux-installed-check --appimage PATH --output NEW_FOLDER
//!         [--work-dir DIR] [--display 90] [--port 8790] [--keep-work]
//!
//! It runs the release AppImage on a hidden X display (Xvfb) with a window manager and its own
//! D-Bus session, a local stand-in for the model service (`cargo xtask standin`: no paid model
//! calls, no sign-ins) and empty private home folders, then works through the
//! installed-application steps of docs/operations/linux-release-checklist.md. It writes
//! report.json, report.md, screenshots and logs to the output folder, stops every process it
//! started and exits 0 only if every step that ran passed (1 if a step failed, 2 if the machine
//! or environment was refused).
//!
//! How the app is driven: through WebDriver (tauri-driver in front of the system's
//! WebKitWebDriver), which finds page elements by id and reads their text, so the check does not
//! depend on screen coordinates. WebDriver starts the unpacked AppImage through its own AppRun,
//! unchanged. Native GTK dialogs (message boxes, save and open dialogs) are outside the web view;
//! the check answers them with xdotool key presses, never clicks. The API key is also typed with
//! xdotool, because WebKitWebDriver drops the connection when it types into a password field.
//! The lifecycle steps (second start, close, the data-folder error box) start the AppImage file
//! itself without WebDriver, so their exit codes are the app's own.
//!
//! Safety rules the check enforces, because the build machine may be a WSL install that shares
//! the user's Windows session and PATH:
//! - the app never sees a Wayland display, so no window can appear on a real desktop;
//! - PATH loses every Windows (/mnt/...) entry, so no Windows program or sign-in is reachable;
//! - every process gets an allow-listed environment: no provider keys, no XDG overrides, no
//!   SYLVIA_GM_* settings, and a home folder made for this run;
//! - files are written only in the output folder and the run's own work folder, apart from what
//!   the system itself keeps in /tmp for the display and the AppImage mount while they run.
//!
//! Machine preparation (once): docs/operations/linux-release-checklist.md, section 5. The guards,
//! report and stand-in are tested in this module's tests.

// Only the Linux runner uses the guards and report outside the tests.
#![cfg_attr(not(target_os = "linux"), expect(dead_code, reason = "the installed check runs only on Linux"))]

#[cfg(target_os = "linux")]
mod run;
pub(crate) mod standin;
pub(crate) mod webdriver;

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub(crate) const REPORT_FORMAT: &str = "sylvia-gm-linux-installed-check";
pub(crate) const REPORT_VERSION: u64 = 1;
pub(crate) const MARKER_VARIABLE: &str = "SYLVIA_INSTALLED_CHECK_RUN";
pub(crate) const LOWEST_DISPLAY: u32 = 90;
pub(crate) const LOWEST_PORT: u16 = 8790;
/// Only these variables pass from the caller's environment to anything the check starts.
/// Everything else (provider keys, XDG overrides, SYLVIA_GM_* settings, Wayland) stays out.
pub(crate) const PASSED_VARIABLES: [&str; 8] =
    ["LANG", "LC_ALL", "LC_CTYPE", "TZ", "USER", "LOGNAME", "SHELL", "TERM"];
pub(crate) const REQUIRED_PROGRAMS: [&str; 8] =
    ["Xvfb", "openbox", "dbus-daemon", "xdotool", "wmctrl", "import", "tauri-driver", "WebKitWebDriver"];

pub(crate) const PASSED: &str = "passed";
pub(crate) const FAILED: &str = "failed";
pub(crate) const NOT_RUN: &str = "not run";

/// The machine or environment is not safe for the check; nothing has been started.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GuardError(pub String);

// ---------------------------------------------------------------------------------------------
// Environment guards

/// Remove Windows folders (WSL mounts them under /mnt/) and empty entries from a PATH.
pub(crate) fn clean_path(value: &str) -> String {
    value
        .split(':')
        .filter(|entry| !entry.is_empty() && !entry.starts_with("/mnt/"))
        .collect::<Vec<_>>()
        .join(":")
}

fn real_path(entry: &str) -> String {
    std::fs::canonicalize(entry)
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| entry.to_owned())
}

/// PATH entries that still lead to /mnt/, including through a symbolic link.
pub(crate) fn path_problems(value: &str) -> Vec<String> {
    value
        .split(':')
        .filter(|entry| {
            !entry.is_empty() && (entry.starts_with("/mnt/") || real_path(entry).starts_with("/mnt/"))
        })
        .map(str::to_owned)
        .collect()
}

pub(crate) fn display_number(display: &str) -> Result<u32, GuardError> {
    display
        .strip_prefix(':')
        .filter(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|rest| rest.parse().ok())
        .ok_or_else(|| GuardError(format!("the display must look like :{LOWEST_DISPLAY}, not {display:?}")))
}

pub(crate) struct ChildEnvironment<'a> {
    pub home: &'a Path,
    pub runtime: &'a Path,
    pub display: &'a str,
    pub dbus_address: &'a str,
    pub marker: &'a str,
    pub extra_path: &'a [String],
}

/// The allow-listed environment for every process the check starts.
pub(crate) fn child_environment(
    base: &BTreeMap<String, String>,
    settings: &ChildEnvironment<'_>,
) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = PASSED_VARIABLES
        .iter()
        .filter_map(|name| base.get(*name).map(|v| ((*name).to_owned(), v.clone())))
        .collect();
    let mut path_parts: Vec<String> = settings.extra_path.to_vec();
    path_parts.push(base.get("PATH").cloned().unwrap_or_else(|| "/usr/bin:/bin".into()));
    env.insert("PATH".into(), clean_path(&path_parts.join(":")));
    env.insert("HOME".into(), settings.home.to_string_lossy().into_owned());
    env.insert("XDG_RUNTIME_DIR".into(), settings.runtime.to_string_lossy().into_owned());
    env.insert("DISPLAY".into(), settings.display.into());
    env.insert("GDK_BACKEND".into(), "x11".into());
    // A virtual display leaves parts of the web view unpainted with compositing on.
    env.insert("WEBKIT_DISABLE_COMPOSITING_MODE".into(), "1".into());
    env.insert("DBUS_SESSION_BUS_ADDRESS".into(), settings.dbus_address.into());
    // Every process the check starts, and their children, carry this marker, so the final
    // clean-up can find anything that outlived its parent.
    env.insert(MARKER_VARIABLE.into(), settings.marker.into());
    env.entry("LANG".into()).or_insert_with(|| "C.UTF-8".into());
    env
}

/// Refuse an environment that could reach a real desktop, Windows programs or real data.
pub(crate) fn guard_environment(env: &BTreeMap<String, String>, real_home: &str) -> Result<(), GuardError> {
    let refuse = |text: String| Err(GuardError(text));
    if env.get("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || env.get("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty())
    {
        return refuse("WAYLAND_DISPLAY would reach a real desktop session".into());
    }
    if env.get("GDK_BACKEND").map(String::as_str) != Some("x11") {
        return refuse("GDK_BACKEND must be x11 so GTK uses the hidden X display".into());
    }
    if display_number(env.get("DISPLAY").map(String::as_str).unwrap_or_default())? < LOWEST_DISPLAY {
        return refuse(format!("the hidden display must be :{LOWEST_DISPLAY} or higher"));
    }
    let problems = path_problems(env.get("PATH").map(String::as_str).unwrap_or_default());
    if !problems.is_empty() {
        return refuse(format!("PATH still reaches Windows folders: {problems:?}"));
    }
    let home = env.get("HOME").cloned().unwrap_or_default();
    if home.is_empty() || real_path(&home) == real_path(real_home) {
        return refuse("the app must not run against the real home folder".into());
    }
    for name in ["XDG_DATA_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "XDG_STATE_HOME"] {
        if env.contains_key(name) {
            return refuse(format!("{name} must not be set; the app's folders follow HOME"));
        }
    }
    if env.keys().any(|name| name.starts_with("SYLVIA_GM_")) {
        return refuse("SYLVIA_GM_* settings would redirect the app's data".into());
    }
    Ok(())
}

pub(crate) fn missing_programs(path: &str) -> Vec<String> {
    REQUIRED_PROGRAMS
        .iter()
        .filter(|name| crate::util::which_in(name, std::ffi::OsStr::new(path)).is_none())
        .map(|name| (*name).to_owned())
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Report

#[derive(Debug, Clone)]
pub(crate) struct Step {
    pub number: u32,
    pub key: &'static str,
    pub title: &'static str,
    pub needs: &'static [u32],
    pub status: &'static str,
    pub reason: String,
    pub facts: Map<String, Value>,
    pub screenshots: Vec<String>,
    pub seconds: f64,
}

impl Step {
    fn new(number: u32, key: &'static str, title: &'static str, needs: &'static [u32]) -> Self {
        Self {
            number,
            key,
            title,
            needs,
            status: NOT_RUN,
            reason: String::new(),
            facts: Map::new(),
            screenshots: Vec::new(),
            seconds: 0.0,
        }
    }

    pub(crate) fn as_value(&self) -> Value {
        json!({
            "number": self.number, "key": self.key, "title": self.title, "status": self.status,
            "reason": self.reason, "facts": self.facts, "screenshots": self.screenshots,
            "seconds": (self.seconds * 10.0).round() / 10.0,
        })
    }
}

pub(crate) fn summarise(steps: &[&Step]) -> Value {
    let count = |status: &str| steps.iter().filter(|step| step.status == status).count();
    let counts = json!({PASSED: count(PASSED), FAILED: count(FAILED), NOT_RUN: count(NOT_RUN)});
    json!({"counts": counts, "passed": count(FAILED) == 0 && count(PASSED) > 0})
}

pub(crate) fn exit_code(summary: &Value) -> i32 {
    if summary["passed"] == json!(true) {
        0
    } else {
        1
    }
}

pub(crate) const NOT_COVERED: [&str; 7] = [
    "How the app looks with the desktop's own compositing, including a Wayland session: the check uses a hidden X display with web-view compositing turned off.",
    "Open drop-down lists and file dialogs in the desktop's theme.",
    "Starting from the application menu, which decides whether separately installed programs such as the Codex runtime are found.",
    "The clipboard and detached panel windows.",
    "Real model services, sign-ins and paid calls: the model service is a local stand-in, and the Claude page is only checked, never installed or signed in.",
    "Where the save dialog opens is shown in its screenshot, and the check confirms it by saving a bare file name, which lands in the dialog's starting folder.",
    "The WebDriver steps run the unpacked AppImage through its own AppRun; only the lifecycle steps (7, 8 and 11) mount the AppImage file itself.",
];

pub(crate) fn build_report(steps: &[&Step], context: &Map<String, Value>) -> Value {
    let mut report = Map::new();
    report.insert("format".into(), json!(REPORT_FORMAT));
    report.insert("version".into(), json!(REPORT_VERSION));
    for (name, value) in context {
        report.insert(name.clone(), value.clone());
    }
    report.insert("summary".into(), summarise(steps));
    let mut ordered: Vec<&&Step> = steps.iter().collect();
    ordered.sort_by_key(|step| step.number);
    report.insert("steps".into(), Value::Array(ordered.iter().map(|step| step.as_value()).collect()));
    report.insert("not_covered".into(), json!(NOT_COVERED));
    Value::Object(report)
}

fn cell(text: &Value) -> String {
    plain(text).replace('|', "\\|").replace('\n', " ")
}

/// `str(value)` for the report's strings and numbers.
fn plain(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

/// A readable report; report.json holds the same facts for tools.
pub(crate) fn render_markdown(report: &Value) -> String {
    let summary = &report["summary"];
    let counts = &summary["counts"];
    let verdict = if summary["passed"] == json!(true) { "PASSED" } else { "FAILED" };
    let mut lines = vec![
        "# Sylvia GM Linux installed-application check".to_owned(),
        String::new(),
        format!(
            "**Result: {verdict}**: {} passed, {} failed, {} not run.",
            counts[PASSED], counts[FAILED], counts[NOT_RUN]
        ),
        String::new(),
    ];
    for (label, key) in [
        ("AppImage", "appimage"),
        ("AppImage SHA-256", "appimage_sha256"),
        ("Started", "started"),
        ("Duration", "duration_seconds"),
        ("Driving method", "method"),
        ("System", "system"),
        ("Refused", "refused"),
    ] {
        let value = &report[key];
        let truthy = match value {
            Value::Null => false,
            Value::String(text) => !text.is_empty(),
            Value::Number(number) => number.as_f64() != Some(0.0),
            _ => true,
        };
        if truthy {
            let shown = if key == "duration_seconds" { format!("{} s", plain(value)) } else { plain(value) };
            lines.push(format!("- {label}: {shown}"));
        }
    }
    lines.extend([
        "".to_owned(),
        "| # | Step | Result | Time | Reason |".to_owned(),
        "|---|---|---|---|---|".to_owned(),
    ]);
    let steps = report["steps"].as_array().cloned().unwrap_or_default();
    for step in &steps {
        lines.push(format!(
            "| {} | {} | {} | {} s | {} |",
            step["number"],
            cell(&step["title"]),
            plain(&step["status"]),
            step["seconds"],
            cell(&step["reason"])
        ));
    }
    for step in &steps {
        lines.extend([
            String::new(),
            format!("## {}. {}: {}", step["number"], plain(&step["title"]), plain(&step["status"])),
            String::new(),
        ]);
        if step["reason"].as_str().is_some_and(|r| !r.is_empty()) {
            lines.extend([plain(&step["reason"]), String::new()]);
        }
        for (name, value) in step["facts"].as_object().into_iter().flatten() {
            let shown = match value {
                Value::String(text) => text.clone(),
                other => sylvia_base::json::dumps(
                    other,
                    sylvia_base::json::Dump { ensure_ascii: false, ..sylvia_base::json::Dump::DEFAULT },
                ),
            };
            // Page text spans lines; keep each fact on one list line.
            let joined: Vec<&str> = shown.lines().map(str::trim).filter(|part| !part.is_empty()).collect();
            lines.push(format!("- {name}: {}", joined.join(" / ")));
        }
        for shot in step["screenshots"].as_array().into_iter().flatten() {
            let shot = plain(shot);
            lines.push(format!("- screenshot: [{shot}]({shot})"));
        }
    }
    if report["not_covered"].as_array().is_some_and(|notes| !notes.is_empty()) {
        lines.extend(["".to_owned(), "## Not covered by this check".to_owned(), String::new()]);
        for note in report["not_covered"].as_array().into_iter().flatten() {
            lines.push(format!("- {}", plain(note)));
        }
    }
    lines.join("\n") + "\n"
}

/// The steps, numbered as in the checklist; `needs` names steps that must have passed.
pub(crate) fn step_plan() -> Vec<Step> {
    vec![
        Step::new(1, "first-start", "First start shows Home; data folder mode 700", &[]),
        Step::new(2, "provider", "API-key connection to the stand-in, saved and made default", &[1]),
        Step::new(3, "prepared-campaign", "Prepared campaign starts; the opening narration arrives", &[2]),
        Step::new(4, "player-turn", "A full player turn with tools offered completes", &[3]),
        Step::new(5, "character-chat", "Character chat with an imported card gets a reply", &[2]),
        Step::new(6, "export", "Export the campaign to a file in the home folder; no copy left behind", &[3]),
        Step::new(7, "second-start", "A second start while running exits 0; one window remains", &[1]),
        Step::new(8, "close", "Closing the window exits 0 and leaves no process", &[7]),
        Step::new(9, "restart", "Restart on the same home: the campaign is still listed", &[3]),
        Step::new(10, "restore", "Recover the exported file into an empty profile and open it", &[6]),
        Step::new(
            11,
            "data-unavailable-box",
            "A copy on the same data folder (separate D-Bus) shows the error box",
            &[7],
        ),
        Step::new(12, "linux-notes", "What Linux leaves out is stated plainly", &[1]),
        Step::new(
            13,
            "owner-close-failed",
            "After the owner dies, closing shows the failure box and exits with code 1",
            &[1],
        ),
    ]
}

/// Counts only: the request log holds no content, and this keeps the report short.
pub(crate) fn summarise_requests(rows: &[Value]) -> Value {
    let truthy = |row: &Value| row["key_matched"] == json!(true);
    json!({
        "total": rows.len(),
        "with_right_key": rows.iter().filter(|row| truthy(row)).count(),
        "without_right_key": rows.iter().filter(|row| !truthy(row)).count(),
        "chat_with_tools": rows.iter().filter(|row| row["tools"].as_u64().unwrap_or(0) > 0).count(),
        "tool_call_replies": rows.iter().filter(|row| row["reply"] == "tool_call").count(),
    })
}

/// A minimal character card (format v2) for the character-chat step; no real asset.
pub(crate) fn made_up_card(name: &str) -> Value {
    json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": name, "description": "An innkeeper made up for an automated check.",
        "personality": "Calm.", "scenario": "A quiet inn.", "first_mes": "", "mes_example": "",
        "creator_notes": "", "system_prompt": "", "post_history_instructions": "",
        "alternate_greetings": [], "tags": [], "creator": "installed check",
        "character_version": "1", "extensions": {},
    }})
}

/// The options of one run.
#[derive(Debug, Clone)]
pub(crate) struct Options {
    pub appimage: PathBuf,
    pub output: PathBuf,
    pub work_dir: Option<PathBuf>,
    pub display: u32,
    pub port: u16,
    pub keep_work: bool,
}

pub(crate) fn parse_arguments(arguments: &[String]) -> Result<Options, String> {
    let (mut appimage, mut output, mut work_dir) = (None, None, None);
    let (mut display, mut port, mut keep_work) = (LOWEST_DISPLAY, LOWEST_PORT, false);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--appimage" => appimage = iter.next().map(PathBuf::from),
            "--output" => output = iter.next().map(PathBuf::from),
            "--work-dir" => work_dir = iter.next().map(PathBuf::from),
            "--display" => {
                display = iter.next().and_then(|v| v.parse().ok()).ok_or("--display needs a number")?
            }
            "--port" => port = iter.next().and_then(|v| v.parse().ok()).ok_or("--port needs a number")?,
            "--keep-work" => keep_work = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }
    match (appimage, output) {
        (Some(appimage), Some(output)) => {
            Ok(Options { appimage, output, work_dir, display, port, keep_work })
        }
        _ => Err("--appimage and --output are required".into()),
    }
}

pub(crate) fn main(arguments: &[String]) -> i32 {
    let options = match parse_arguments(arguments) {
        Ok(options) => options,
        Err(e) => {
            eprintln!("{e}\nusage: cargo xtask linux-installed-check --appimage FILE --output DIR [--work-dir DIR] [--display N] [--port N] [--keep-work]");
            return 2;
        }
    };
    #[cfg(target_os = "linux")]
    {
        run::main(options)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = options;
        eprintln!("refused: the installed check runs on Linux");
        2
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> BTreeMap<String, String> {
        [
            ("PATH", "/usr/bin:/mnt/c/Windows:/bin::/mnt/c/Program Files/x"),
            ("LANG", "en_GB.UTF-8"),
            ("OPENAI_API_KEY", "secret"),
            ("XDG_CONFIG_HOME", "/home/me/.config"),
            ("SYLVIA_GM_AUTHORITY_DATABASE", "/x"),
            ("WAYLAND_DISPLAY", "wayland-0"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
    }

    fn settings<'a>(home: &'a Path, runtime: &'a Path) -> ChildEnvironment<'a> {
        ChildEnvironment {
            home,
            runtime,
            display: ":90",
            dbus_address: "unix:path=/tmp/x",
            marker: "m",
            extra_path: &[],
        }
    }

    #[test]
    fn the_child_environment_is_allow_listed_and_passes_the_guard() {
        let (home, runtime) = (Path::new("/tmp/check/homes/a"), Path::new("/tmp/check/runtime/a"));
        let env = child_environment(&base(), &settings(home, runtime));
        assert_eq!(env["PATH"], "/usr/bin:/bin");
        assert_eq!(env["LANG"], "en_GB.UTF-8");
        assert_eq!(env[MARKER_VARIABLE], "m");
        for name in ["OPENAI_API_KEY", "XDG_CONFIG_HOME", "SYLVIA_GM_AUTHORITY_DATABASE", "WAYLAND_DISPLAY"] {
            assert!(!env.contains_key(name), "{name}");
        }
        assert_eq!(guard_environment(&env, "/home/me"), Ok(()));
    }

    #[test]
    fn the_guard_refuses_each_unsafe_setting() {
        let (home, runtime) = (Path::new("/tmp/check/homes/a"), Path::new("/tmp/check/runtime/a"));
        let good = child_environment(&BTreeMap::new(), &settings(home, runtime));
        let damages: [(&str, Option<&str>); 7] = [
            ("WAYLAND_DISPLAY", Some("wayland-0")),
            ("GDK_BACKEND", Some("wayland")),
            ("DISPLAY", Some(":0")),
            ("PATH", Some("/usr/bin:/mnt/c/Windows")),
            ("HOME", Some("/home/me")),
            ("XDG_DATA_HOME", Some("/x")),
            ("SYLVIA_GM_DATA", Some("/x")),
        ];
        for (name, value) in damages {
            let mut env = good.clone();
            env.insert(name.to_owned(), value.unwrap().to_owned());
            assert!(guard_environment(&env, "/home/me").is_err(), "{name}");
        }
        assert!(display_number("90").is_err() && display_number(":9a").is_err());
        assert_eq!(display_number(":95"), Ok(95));
    }

    #[test]
    fn the_report_counts_steps_and_renders_every_fact_on_one_line() {
        let mut steps = step_plan();
        steps[0].status = PASSED;
        steps[0].facts.insert("page".into(), json!("Home\n  Campaigns \n"));
        steps[0].facts.insert("windows".into(), json!(["Sylvia GM"]));
        steps[0].screenshots.push("screenshots/01-home.png".into());
        steps[1].status = FAILED;
        steps[1].reason = "the model | was not saved".into();
        let refs: Vec<&Step> = steps.iter().collect();
        let mut context = Map::new();
        context.insert("appimage".into(), json!("/x/app.AppImage"));
        context.insert("duration_seconds".into(), json!(12));
        let report = build_report(&refs, &context);
        assert_eq!(
            report["summary"],
            json!({"counts": {"passed": 1, "failed": 1, "not run": 11}, "passed": false})
        );
        assert_eq!(exit_code(&report["summary"]), 1);
        let text = render_markdown(&report);
        assert!(text.contains("**Result: FAILED**: 1 passed, 1 failed, 11 not run."));
        assert!(text.contains("- Duration: 12 s"));
        assert!(text.contains("- page: Home / Campaigns"));
        assert!(text.contains("- windows: [\"Sylvia GM\"]"));
        assert!(text.contains("| 2 | API-key connection to the stand-in, saved and made default | failed | 0.0 s | the model \\| was not saved |"));
        assert!(text.contains("- screenshot: [screenshots/01-home.png](screenshots/01-home.png)"));
        assert!(text.ends_with(&format!("- {}\n", NOT_COVERED[6])));
    }

    #[test]
    fn request_summaries_count_without_content() {
        let rows = vec![
            json!({"key_matched": true, "tools": 3, "reply": "tool_call"}),
            json!({"key_matched": false, "tools": 0, "reply": null}),
        ];
        assert_eq!(
            summarise_requests(&rows),
            json!({"total": 2, "with_right_key": 1, "without_right_key": 1, "chat_with_tools": 1, "tool_call_replies": 1})
        );
        assert_eq!(made_up_card("Check Keeper")["data"]["name"], "Check Keeper");
    }
}
