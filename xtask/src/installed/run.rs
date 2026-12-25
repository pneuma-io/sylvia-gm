//! One run of the Linux installed check: processes, the hidden desktop, WebDriver and the steps.

use super::webdriver::{Failure, Outcome, WebDriver};
use super::*;
use crate::util::{self, sha256_file};
use rustix::process::{kill_process, kill_process_group, Pid, Signal};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::OpenOptions;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

const DATA_FOLDER: &str = ".local/share/com.pneuma-io.sylvia-gm";
const KEY_FILE: &str = ".local/state/sylvia-gm/credential-key";
const WINDOW_TITLE: &str = "Sylvia GM";
// A held owner lock is the one start failure that blames another copy.
const DATA_UNAVAILABLE_TITLE: &str = "Sylvia GM - data folder in use";
const OWNER_CLOSE_FAILED_TITLE: &str = "Sylvia GM - owner close failed";
const NARRATION_MARK: &str = "The stand-in narrator answers.";
const TURN_REPLY_MARK: &str = "The stand-in narrator resolves your action.";
/// Common to both. Depending on the version, the opening is plain narration or, like a player
/// turn, ends with the Campaign File tool call that carries the turn reply.
const STANDIN_MARK: &str = "The stand-in narrator";
const PLAYER_MESSAGE: &str = "I sit by the fire and ask the keeper for tea.";
const CHAT_MESSAGE: &str = "Good evening. Is there a room free tonight?";
const CARD_NAME: &str = "Check Keeper";
const EXPORT_NAME: &str = "installed-check-export.sylvia-gm-campaign";
/// The stand-in reports this context size; the check enters it as the model's context cap, as a
/// person does for a custom service whose loaded limit Sylvia cannot detect.
const CONTEXT_CAP: &str = "4000000";
const REPLY_CAP: &str = "4096";
/// Slow machines (a shared virtual machine, a first start that prepares the database) need
/// generous limits; a step still ends as soon as what it waits for appears.
const APP_START_SECONDS: f64 = 420.0;
const OWNER_SECONDS: f64 = 300.0;
/// The data-folder conflict is found as the app starts, so the box should come well within this.
const BOX_SECONDS: f64 = 180.0;

const JS_VISIBLE: &str = "
const node = document.querySelector(arguments[0]);
if (!node) return false;
const style = getComputedStyle(node);
return !node.closest('[hidden]') && style.display !== 'none' && style.visibility !== 'hidden'
  && node.getClientRects().length > 0;
";
const JS_TEXT: &str = "
const node = document.querySelector(arguments[0]);
return node ? (node.innerText || node.textContent || '').trim() : null;
";
/// Marks the first element matching a selector whose text contains a phrase, so WebDriver can
/// then click it like any element found by id. Options are not laid out, so for them the
/// visibility test is left out.
const JS_MARK_BY_TEXT: &str = r#"
const [selector, phrase, mark, mustShow] = arguments;
for (const old of document.querySelectorAll('[data-installed-check="' + mark + '"]')) {
  old.removeAttribute('data-installed-check');
}
for (const node of document.querySelectorAll(selector)) {
  const text = (node.innerText || node.textContent || '').replace(/\s+/g, ' ').trim();
  if (!text.includes(phrase)) continue;
  if (mustShow && (node.closest('[hidden]') || node.getClientRects().length === 0)) continue;
  node.setAttribute('data-installed-check', mark);
  return text;
}
return null;
"#;

fn step_error(text: impl Into<String>) -> Failure {
    Failure::Step(text.into())
}

/// Call probe until it gives something; a step failure after `timeout` seconds.
fn wait_for<T>(timeout: f64, message: &str, mut probe: impl FnMut() -> Outcome<Option<T>>) -> Outcome<T> {
    let deadline = Instant::now() + Duration::from_secs_f64(timeout);
    loop {
        if let Some(value) = probe()? {
            return Ok(value);
        }
        if Instant::now() >= deadline {
            return Err(step_error(format!("{message} (waited {timeout:.0} s)")));
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn pid(raw: u32) -> Option<Pid> {
    Pid::from_raw(raw as i32)
}

fn signal_group(raw: u32, signal: Signal) {
    if let Some(pid) = pid(raw) {
        let _ = kill_process_group(pid, signal);
    }
}

/// Processes whose environment carries this run's marker, with their command names.
fn marked_processes(marker: &str) -> Vec<(u32, String)> {
    let needle = format!("{MARKER_VARIABLE}={marker}");
    let own = std::process::id();
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else { return found };
    for entry in entries.flatten() {
        let Some(number) = entry.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else { continue };
        if number == own {
            continue;
        }
        let (Ok(environ), Ok(name)) =
            (std::fs::read(entry.path().join("environ")), std::fs::read_to_string(entry.path().join("comm")))
        else {
            continue;
        };
        if environ.split(|b| *b == 0).any(|item| item == needle.as_bytes()) {
            found.push((number, name.trim().to_owned()));
        }
    }
    found.sort();
    found
}

/// This run's processes as "pid parent state name" lines, for evidence in the report.
fn process_tree(marker: &str) -> Vec<String> {
    marked_processes(marker)
        .into_iter()
        .filter_map(|(number, name)| {
            let stat = std::fs::read_to_string(format!("/proc/{number}/stat")).ok()?;
            let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
            Some(format!("{number} parent {} state {} {name}", fields.get(1)?, fields.first()?))
        })
        .collect()
}

/// Kill anything of this run that outlived its parent; return what had to be killed.
fn sweep_marked_processes(marker: &str) -> Vec<String> {
    marked_processes(marker)
        .into_iter()
        .filter(|(number, _)| pid(*number).is_some_and(|p| kill_process(p, Signal::KILL).is_ok()))
        .map(|(number, name)| format!("{number} {name}"))
        .collect()
}

/// Runs a short command and returns its exit code and standard output.
fn run_command(argv: &[&str], env: &BTreeMap<String, String>, timeout: f64) -> (Option<i32>, String) {
    let child = Command::new(argv[0])
        .args(&argv[1..])
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else { return (None, String::new()) };
    let deadline = Instant::now() + Duration::from_secs_f64(timeout);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = std::io::Read::read_to_string(&mut stdout, &mut out);
                }
                return (status.code(), out);
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(50)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return (None, String::new());
            }
        }
    }
}

fn wait_child(child: &mut Child, seconds: f64) -> Option<i32> {
    let deadline = Instant::now() + Duration::from_secs_f64(seconds);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status.code().unwrap_or(-1)),
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            _ => return None,
        }
    }
}

fn running(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

/// Starts helper processes in their own process groups and stops all of them at the end.
struct Processes {
    logs: PathBuf,
    marker: String,
    running: Vec<(u32, Child)>,
}

impl Processes {
    fn start(
        &mut self,
        name: &str,
        argv: &[String],
        env: &BTreeMap<String, String>,
        cwd: Option<&Path>,
    ) -> Outcome<u32> {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.logs.join(format!("{name}.log")))
            .map_err(|e| step_error(format!("log for {name}: {e}")))?;
        let mut command = Command::new(&argv[0]);
        command.args(&argv[1..]).env_clear().envs(env).stdin(Stdio::null()).process_group(0);
        command.stdout(log.try_clone().map_err(|e| step_error(e.to_string()))?).stderr(log);
        if let Some(cwd) = cwd {
            command.current_dir(cwd);
        }
        let child = command.spawn().map_err(|e| step_error(format!("{name} could not start: {e}")))?;
        let id = child.id();
        self.running.push((id, child));
        Ok(id)
    }

    fn child(&mut self, id: u32) -> Option<&mut Child> {
        self.running.iter_mut().find(|(pid, _)| *pid == id).map(|(_, child)| child)
    }

    fn alive(&mut self, id: u32) -> bool {
        self.child(id).is_some_and(running)
    }

    fn poll(&mut self, id: u32) -> Option<i32> {
        self.child(id).and_then(|child| child.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1)))
    }

    fn wait(&mut self, id: u32, seconds: f64) -> Option<i32> {
        self.child(id).and_then(|child| wait_child(child, seconds))
    }

    fn stop(&mut self, id: u32, grace: f64) -> Option<i32> {
        let mut code = None;
        if let Some(child) = self.child(id) {
            if running(child) {
                signal_group(id, Signal::TERM);
                if wait_child(child, grace).is_none() {
                    signal_group(id, Signal::KILL);
                    wait_child(child, 5.0);
                }
            }
            code = child.try_wait().ok().flatten().map(|s| s.code().unwrap_or(-1));
        }
        signal_group(id, Signal::KILL); // anything left in its group
        self.running.retain(|(pid, _)| *pid != id);
        code
    }

    fn stop_all(&mut self) -> Vec<String> {
        let ids: Vec<u32> = self.running.iter().rev().map(|(pid, _)| *pid).collect();
        for id in ids {
            self.stop(id, 5.0);
        }
        sweep_marked_processes(&self.marker)
    }
}

fn display_is_free(number: u32) -> bool {
    !(Path::new(&format!("/tmp/.X{number}-lock")).exists()
        || Path::new(&format!("/tmp/.X11-unix/X{number}")).exists())
}

/// True when nothing listens on the port. The services the check starts bind with SO_REUSEADDR,
/// so a run that has just ended (connections in TIME_WAIT) does not hold the port; std's
/// listener binds the same way on Linux.
fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

fn real_home() -> String {
    let uid = rustix::process::getuid().as_raw().to_string();
    std::fs::read_to_string("/etc/passwd")
        .ok()
        .and_then(|text| {
            text.lines().find_map(|line| {
                let fields: Vec<&str> = line.split(':').collect();
                (fields.len() >= 6 && fields[2] == uid).then(|| fields[5].to_owned())
            })
        })
        .unwrap_or_else(|| std::env::var("HOME").unwrap_or_default())
}

fn system_name() -> String {
    let kernel = std::fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default().trim().to_owned();
    if let Ok(text) = std::fs::read_to_string("/etc/os-release") {
        for line in text.lines() {
            if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
                return format!("{}, kernel {kernel}", value.trim_matches('"'));
            }
        }
    }
    format!("Linux {kernel}")
}

fn mode(path: &Path) -> String {
    std::fs::metadata(path).map(|m| format!("0o{:o}", m.permissions().mode() & 0o777)).unwrap_or_default()
}

/// The files under `root` that contain `needle`, to show no saved file holds the key.
fn files_containing(root: &Path, needle: &[u8]) -> Vec<PathBuf> {
    util::files_under(root)
        .unwrap_or_default()
        .into_iter()
        .map(|relative| root.join(relative))
        .filter(|path| std::fs::read(path).is_ok_and(|raw| raw.windows(needle.len()).any(|w| w == needle)))
        .collect()
}

fn local_time() -> String {
    Command::new("date")
        .arg("+%Y-%m-%dT%H:%M:%S%z")
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default()
}

struct Check {
    options: Options,
    output: PathBuf,
    shots: PathBuf,
    logs: PathBuf,
    work: PathBuf,
    marker: String,
    key: String,
    display: String,
    driver_port: u16,
    native_port: u16,
    standin_port: u16,
    processes: Processes,
    real_home: String,
    base_env: BTreeMap<String, String>,
    dbus_address: String,
    webdriver: WebDriver,
    driver_process: Option<u32>,
    application: String,
    appimage_copy: Option<PathBuf>,
    started: Instant,
    campaign_name: String,
    export_path: Option<PathBuf>,
    first_copy: Option<u32>,
    steps: BTreeMap<u32, Step>,
}

type StepAction = fn(&mut Check, &mut Step) -> Outcome<()>;

impl Check {
    fn new(options: Options) -> std::io::Result<Self> {
        let output = options.output.clone();
        let parent = options.work_dir.clone().unwrap_or_else(std::env::temp_dir);
        let work = util::temporary_folder(&parent, "sylvia-installed-check-")
            .map_err(|e| std::io::Error::other(e.0))?;
        let marker = util::random_hex(8);
        // A fresh random key for each run: it shows the saved key reached the stand-in, and the
        // check can look for it in saved files without ever printing it.
        let key = format!("standin-{}", util::random_hex(12));
        Ok(Self {
            shots: output.join("screenshots"),
            logs: output.join("logs"),
            processes: Processes { logs: output.join("logs"), marker: marker.clone(), running: Vec::new() },
            display: format!(":{}", options.display),
            driver_port: options.port,
            native_port: options.port + 1,
            standin_port: options.port + 2,
            webdriver: WebDriver::new(options.port),
            real_home: real_home(),
            base_env: std::env::vars().collect(),
            dbus_address: String::new(),
            driver_process: None,
            application: String::new(),
            appimage_copy: None,
            started: Instant::now(),
            campaign_name: String::new(),
            export_path: None,
            first_copy: None,
            steps: step_plan().into_iter().map(|step| (step.number, step)).collect(),
            output,
            work,
            marker,
            key,
            options,
        })
    }

    // -- folders and environments

    fn profile(&self, name: &str) -> (PathBuf, PathBuf) {
        let home = self.work.join("homes").join(name);
        let runtime = self.work.join("runtime").join(name);
        let _ = std::fs::create_dir_all(&home);
        let _ = std::fs::create_dir_all(&runtime);
        let _ = std::fs::set_permissions(&runtime, std::fs::Permissions::from_mode(0o700));
        (home, runtime)
    }

    fn home(&self, profile: &str) -> PathBuf {
        self.profile(profile).0
    }

    fn env_for(
        &self,
        profile: &str,
        dbus_address: Option<&str>,
    ) -> Result<BTreeMap<String, String>, GuardError> {
        let (home, runtime) = self.profile(profile);
        // tauri-driver is usually installed with cargo.
        let extra = [format!("{}/.cargo/bin", self.real_home)];
        let address = dbus_address.map(str::to_owned).unwrap_or_else(|| {
            if self.dbus_address.is_empty() {
                "disabled:".into()
            } else {
                self.dbus_address.clone()
            }
        });
        let env = child_environment(
            &self.base_env,
            &ChildEnvironment {
                home: &home,
                runtime: &runtime,
                display: &self.display,
                dbus_address: &address,
                marker: &self.marker,
                extra_path: &extra,
            },
        );
        guard_environment(&env, &self.real_home)?;
        Ok(env)
    }

    fn tools(&self) -> BTreeMap<String, String> {
        self.env_for("tools", None).expect("the tools profile passed the guard at preflight")
    }

    // -- the desktop

    fn screenshot(&self, step: &mut Step, name: &str) {
        let target = self.shots.join(format!("{:02}-{name}.png", step.number));
        let target_text = target.to_string_lossy().into_owned();
        let (code, _) = run_command(
            &["import", "-display", &self.display, "-window", "root", &target_text],
            &self.tools(),
            60.0,
        );
        if code == Some(0) {
            step.screenshots.push(format!("screenshots/{}", target.file_name().unwrap().to_string_lossy()));
        }
    }

    /// (window id, title) for every window the window manager knows.
    fn windows(&self) -> Vec<(String, String)> {
        list_windows(&self.tools())
    }

    fn main_windows(&self) -> Vec<String> {
        self.windows().into_iter().filter(|(_, title)| title == WINDOW_TITLE).map(|(id, _)| id).collect()
    }

    /// Wait for a window by title and give it the keyboard focus; return its id.
    fn wait_window(&self, title: &str, timeout: f64, exact: bool) -> Outcome<String> {
        let window = wait_for(timeout, &format!("no window titled {title:?} appeared"), || {
            Ok(self
                .windows()
                .into_iter()
                .find(|(_, name)| name == title || (!exact && name.contains(title)))
                .map(|(id, _)| id))
        })?;
        self.xdotool(&["windowactivate", "--sync", &window]);
        std::thread::sleep(Duration::from_millis(500));
        Ok(window)
    }

    fn xdotool(&self, arguments: &[&str]) {
        let mut argv = vec!["xdotool"];
        argv.extend_from_slice(arguments);
        run_command(&argv, &self.tools(), 60.0);
    }

    fn keys(&self, names: &[&str]) {
        for name in names {
            self.xdotool(&["key", "--clearmodifiers", name]);
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn type_keys(&self, text: &str) {
        self.xdotool(&["type", "--delay", "40", "--", text]);
    }

    // -- set-up and tear-down

    fn preflight(&self) -> Result<(), GuardError> {
        let path = self.env_for("tools", None)?["PATH"].clone();
        let missing = missing_programs(&path);
        if !missing.is_empty() {
            return Err(GuardError(format!(
                "missing programs: {} (see the checklist, section 5)",
                missing.join(", ")
            )));
        }
        let number = self.options.display;
        if number < LOWEST_DISPLAY {
            return Err(GuardError(format!("use display :{LOWEST_DISPLAY} or higher")));
        }
        if !display_is_free(number) {
            return Err(GuardError(format!("display :{number} is in use")));
        }
        if self.options.port < LOWEST_PORT {
            return Err(GuardError(format!("use ports {LOWEST_PORT} or higher")));
        }
        for port in [self.driver_port, self.native_port, self.standin_port] {
            if !port_is_free(port) {
                return Err(GuardError(format!("port {port} is in use")));
            }
        }
        if std::fs::File::open(&self.options.appimage).is_err() {
            return Err(GuardError(format!("cannot read the AppImage {}", self.options.appimage.display())));
        }
        Ok(())
    }

    fn start_desktop(&mut self) -> Result<(), GuardError> {
        let guard = |e: Failure| GuardError(e.to_string());
        let tools = self.tools();
        let argv: Vec<String> = ["Xvfb", &self.display, "-screen", "0", "1600x1000x24", "-nolisten", "tcp"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        self.processes.start("xvfb", &argv, &tools, None).map_err(guard)?;
        let number = self.options.display;
        wait_for(30.0, "the hidden display did not start", || Ok((!display_is_free(number)).then_some(())))
            .map_err(guard)?;
        std::thread::sleep(Duration::from_secs(1));
        self.dbus_address = self.start_dbus("bus").map_err(guard)?;
        let env = self.tools();
        self.processes.start("openbox", &["openbox".to_owned()], &env, None).map_err(guard)?;
        let program = std::env::current_exe().map_err(|e| GuardError(e.to_string()))?;
        let standin = vec![
            program.to_string_lossy().into_owned(),
            "standin".into(),
            "--port".into(),
            self.standin_port.to_string(),
            "--key".into(),
            self.key.clone(),
            "--log".into(),
            self.output.join("standin-requests.jsonl").to_string_lossy().into_owned(),
        ];
        self.processes.start("standin", &standin, &env, None).map_err(guard)?;
        let port = self.standin_port;
        wait_for(30.0, "the stand-in did not start", || Ok((!port_is_free(port)).then_some(())))
            .map_err(guard)?;
        Ok(())
    }

    fn start_dbus(&mut self, name: &str) -> Outcome<String> {
        let socket = self.work.join(format!("{name}.socket"));
        let address = format!("unix:path={}", socket.display());
        let argv: Vec<String> =
            vec!["dbus-daemon".into(), "--session".into(), "--nofork".into(), format!("--address={address}")];
        let tools = self.tools();
        self.processes.start(&format!("dbus-{name}"), &argv, &tools, None)?;
        wait_for(20.0, "the D-Bus session did not start", || Ok(socket.exists().then_some(())))?;
        Ok(address)
    }

    fn unpack(&mut self) -> Result<(), GuardError> {
        let target = self.work.join("app");
        std::fs::create_dir(&target).map_err(|e| GuardError(e.to_string()))?;
        let copy = target.join("sylvia-gm.AppImage");
        std::fs::copy(&self.options.appimage, &copy).map_err(|e| GuardError(e.to_string()))?;
        std::fs::set_permissions(&copy, std::fs::Permissions::from_mode(0o755))
            .map_err(|e| GuardError(e.to_string()))?;
        let tools = self.tools();
        let status = Command::new(&copy)
            .arg("--appimage-extract")
            .current_dir(&target)
            .env_clear()
            .envs(&tools)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let app_run = target.join("squashfs-root/AppRun");
        if !status.is_ok_and(|s| s.success()) || !app_run.exists() {
            return Err(GuardError("could not unpack the AppImage".into()));
        }
        self.application = app_run.to_string_lossy().into_owned();
        self.appimage_copy = Some(copy);
        Ok(())
    }

    fn tear_down(&mut self) -> Vec<String> {
        let _ = self.webdriver.end();
        self.processes.stop_all()
    }

    // -- the app under WebDriver

    /// Start the app for a profile under WebDriver and wait until Home is shown.
    fn open_app(&mut self, profile: &str, step: &mut Step) -> Outcome<()> {
        // The app inherits tauri-driver's environment, so each profile has its own driver.
        if self.driver_process.is_some() {
            self.close_app();
        }
        let env = self.env_for(profile, None).map_err(|e| step_error(e.0))?;
        let argv: Vec<String> = vec![
            "tauri-driver".into(),
            "--port".into(),
            self.driver_port.to_string(),
            "--native-port".into(),
            self.native_port.to_string(),
        ];
        self.driver_process =
            Some(self.processes.start(&format!("tauri-driver-{profile}"), &argv, &env, None)?);
        wait_for(30.0, "tauri-driver did not start", || Ok(self.webdriver.ready().then_some(())))?;
        let started = Instant::now();
        let application = self.application.clone();
        self.webdriver.start(&application, APP_START_SECONDS)?;
        wait_for(APP_START_SECONDS, "Home did not appear", || Ok(self.visible("#home-view")?.then_some(())))?;
        step.facts
            .entry("window_and_home_seconds")
            .or_insert(json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
        if self.visible("#tutorial-welcome-explore")? {
            self.webdriver.click("#tutorial-welcome-explore")?;
            wait_for(20.0, "the welcome dialog did not close", || {
                Ok((!self.visible("#tutorial-welcome-explore")?).then_some(()))
            })?;
        }
        Ok(())
    }

    /// End the WebDriver session and make sure the app it started has gone.
    fn close_app(&mut self) -> Map<String, Value> {
        let mut facts = Map::new();
        if let Err(error) = self.webdriver.end() {
            facts.insert("session_end_error".into(), json!(error.to_string()));
        }
        if wait_for(60.0, "", || Ok(self.app_processes().is_empty().then_some(()))).is_err() {
            facts.insert("app_processes_killed".into(), json!(sweep_marked_processes(&self.marker)));
        }
        if let Some(driver) = self.driver_process.take() {
            self.processes.stop(driver, 10.0);
        }
        // WebKitWebDriver can outlive tauri-driver; nothing of this session may remain.
        for (number, name) in marked_processes(&self.marker) {
            if name.starts_with("WebKitWebDriver")
                || name.starts_with("WebKit")
                || name.starts_with("sylvia-gm")
            {
                if let Some(p) = pid(number) {
                    let _ = kill_process(p, Signal::KILL);
                }
            }
        }
        facts
    }

    fn app_processes(&self) -> Vec<(u32, String)> {
        marked_processes(&self.marker).into_iter().filter(|(_, name)| name.starts_with("sylvia-gm")).collect()
    }

    fn visible(&self, css: &str) -> Outcome<bool> {
        Ok(truthy(&self.webdriver.js(JS_VISIBLE, vec![json!(css)])?))
    }

    fn text(&self, css: &str) -> Outcome<String> {
        Ok(self.webdriver.js(JS_TEXT, vec![json!(css)])?.as_str().unwrap_or_default().to_owned())
    }

    fn js_true(&self, script: &str) -> Outcome<bool> {
        Ok(truthy(&self.webdriver.js(script, vec![])?))
    }

    fn click_text(&self, selector: &str, phrase: &str, must_show: bool) -> Outcome<String> {
        let mark = "target";
        let found = self
            .webdriver
            .js(JS_MARK_BY_TEXT, vec![json!(selector), json!(phrase), json!(mark), json!(must_show)])?;
        let Some(text) = found.as_str().filter(|t| !t.is_empty()).map(str::to_owned) else {
            return Err(step_error(format!("no {selector} showing {phrase:?}")));
        };
        self.webdriver.click(&format!("[data-installed-check=\"{mark}\"]"))?;
        Ok(text)
    }

    /// Wait until an element's text contains a phrase; stop early on a visible failure.
    fn wait_text(&self, css: &str, phrase: &str, timeout: f64, watch_turn: bool) -> Outcome<String> {
        wait_for(timeout, &format!("{css} never showed {phrase:?}"), || {
            if watch_turn {
                if let Some(problem) = self.turn_failure()? {
                    return Err(step_error(problem));
                }
            }
            let value = self.text(css)?;
            Ok(value.contains(phrase).then_some(value))
        })
    }

    fn turn_failure(&self) -> Outcome<Option<String>> {
        let status = self.text("#session-status-text")?;
        Ok((status.contains("provider_error") || status.to_lowercase().contains("rejected"))
            .then(|| format!("the app reported: {status}")))
    }

    fn go_home(&self) -> Outcome<()> {
        if self.visible("#close-settings-btn")? {
            self.webdriver.click("#close-settings-btn")?;
        }
        self.webdriver.click("#home-btn")?;
        wait_for(30.0, "Home did not open", || Ok(self.visible("#home-view")?.then_some(())))
    }

    fn open_settings(&self, tab: &str) -> Outcome<()> {
        if !self.visible("#close-settings-btn")? {
            self.webdriver.click("#rail-settings-btn")?;
            wait_for(30.0, "Settings did not open", || {
                Ok(self.visible("#close-settings-btn")?.then_some(()))
            })?;
        }
        self.webdriver.click(&format!("#settings-tab-{tab}"))?;
        wait_for(30.0, &format!("the {tab} settings page did not open"), || {
            Ok(self.visible(&format!("#settings-panel-{tab}"))?.then_some(()))
        })
    }

    fn standin_requests(&self) -> Vec<Value> {
        std::fs::read_to_string(self.output.join("standin-requests.jsonl"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// After a failed step, close native dialogs and overlays so later steps can run.
    fn recover_ui(&self) {
        for (window, title) in self.windows() {
            if title != WINDOW_TITLE {
                self.xdotool(&["windowactivate", "--sync", &window]);
                self.keys(&["Escape"]);
            }
        }
        if self.webdriver.session.is_some() {
            let _ = self.webdriver.js(
                "for (const d of document.querySelectorAll('dialog[open]')) d.close(); return true",
                vec![],
            );
            if self.visible("#close-settings-btn").unwrap_or(false) {
                let _ = self.webdriver.click("#close-settings-btn");
            }
        }
    }

    // -- the steps

    fn step_first_start(&mut self, step: &mut Step) -> Outcome<()> {
        self.open_app("a", step)?;
        let data = self.home("a").join(DATA_FOLDER);
        if !data.is_dir() {
            return Err(step_error("the data folder was not created"));
        }
        let folder_mode = mode(&data);
        step.facts.insert("data_folder".into(), json!(format!("~/{DATA_FOLDER}")));
        step.facts.insert("data_folder_mode".into(), json!(folder_mode));
        step.facts
            .insert("windows".into(), json!(self.windows().into_iter().map(|(_, t)| t).collect::<Vec<_>>()));
        self.screenshot(step, "home");
        if folder_mode != "0o700" {
            return Err(step_error(format!("the data folder has mode {folder_mode}, not 0o700")));
        }
        if self.main_windows().len() != 1 {
            return Err(step_error("expected exactly one Sylvia GM window"));
        }
        Ok(())
    }

    fn step_provider(&mut self, step: &mut Step) -> Outcome<()> {
        let wd = &self.webdriver;
        self.open_settings("models")?;
        wd.click("#add-model-btn")?;
        wd.click("[data-model-route=api]")?;
        wait_for(60.0, "the service list did not load", || {
            Ok(self.js_true("return !document.querySelector('#provider-preset').disabled")?.then_some(()))
        })?;
        wd.click("#provider-preset option[value=custom]")?;
        wd.type_text("#provider-endpoint", &format!("http://127.0.0.1:{}/v1", self.standin_port))?;
        // The key goes in through real key presses (see the module notes) and is never printed.
        wd.click("#provider-credential")?;
        self.keys(&["ctrl+a", "BackSpace"]);
        self.type_keys(&self.key);
        wait_for(60.0, "the API key field did not receive the key", || {
            let value = wd.js(
                "return document.querySelector('#provider-credential').value === arguments[0]",
                vec![json!(self.key)],
            )?;
            Ok(truthy(&value).then_some(()))
        })?;
        self.screenshot(step, "connection");
        wd.click("#provider-continue-btn")?;
        wait_for(OWNER_SECONDS, "no model was found", || {
            let count = wd.js(
                "return document.querySelectorAll('#provider-discovered-models option').length",
                vec![],
            )?;
            Ok(truthy(&count).then_some(()))
        })?;
        step.facts.insert("models_found".into(), json!(self.text("#provider-settings-status")?));
        wd.click("#provider-discovered-models option[value='0']")?;
        wd.click("#provider-model-advanced > summary")?;
        wd.type_text("#provider-context-window", CONTEXT_CAP)?;
        wd.type_text("#provider-output-limit", REPLY_CAP)?;
        step.facts.insert("context".into(), json!(self.text("#provider-context-summary")?));
        self.screenshot(step, "model");
        wd.click("#save-provider-btn")?;
        wait_for(OWNER_SECONDS, "the model was not saved", || {
            Ok(self.visible("#set-added-model-default-btn")?.then_some(()))
        })?;
        wd.click("#set-added-model-default-btn")?;
        wait_for(OWNER_SECONDS, "the model was not made the default", || {
            Ok((!self.visible("#set-added-model-default-btn")?).then_some(()))
        })?;
        let default_model = self.text("#model-status")?;
        step.facts.insert("default_model".into(), json!(default_model));
        step.facts.insert("saved_models".into(), json!(self.text("#configured-provider-list")?));
        // The storage explanation sits in a closed disclosure; open it for the screenshot.
        wd.js(
            "const d = document.querySelector('[data-platform-copy=key-protection]').closest('details'); if (d) d.open = true; return true",
            vec![],
        )?;
        wd.js("document.querySelector('[data-platform-copy=key-protection]').scrollIntoView({block: 'center'}); return true", vec![])?;
        let storage = format!(
            "{} {}",
            self.text("[data-platform-copy=key-protection]")?,
            self.text("[data-platform-copy=key-protection-limits]")?
        );
        step.facts.insert("storage_explanation".into(), json!(storage));
        self.screenshot(step, "saved-default");
        let mut problems: Vec<String> = Vec::new();
        let home = self.home("a");
        for (label, path) in [
            ("config.yaml", home.join(DATA_FOLDER).join("config.yaml")),
            ("credential-key", home.join(KEY_FILE)),
        ] {
            if !path.is_file() {
                problems.push(format!("{label} is missing"));
                continue;
            }
            let file_mode = mode(&path);
            step.facts.insert(format!("{label}_mode"), json!(file_mode));
            if file_mode != "0o600" {
                problems.push(format!("{label} has mode {file_mode}, not 0o600"));
            }
        }
        let holders = files_containing(&home, self.key.as_bytes());
        step.facts.insert(
            "files_with_plain_key".into(),
            json!(holders
                .iter()
                .map(|p| util::posix(p.strip_prefix(&home).unwrap_or(p)))
                .collect::<Vec<_>>()),
        );
        if !holders.is_empty() {
            problems.push("a saved file contains the API key in plain text".into());
        }
        let matched = self
            .standin_requests()
            .iter()
            .filter(|row| {
                row["path"].as_str().unwrap_or_default().ends_with("/models")
                    && row["key_matched"] == json!(true)
            })
            .count();
        step.facts.insert("standin_model_lists_with_right_key".into(), json!(matched));
        if matched == 0 {
            problems.push("the stand-in never received the right key".into());
        }
        if !storage.contains("Linux") || storage.contains("Windows") {
            problems.push("the storage explanation does not name Linux, or names Windows".into());
        }
        if !default_model.contains("standin-narrator") {
            problems.push("the stand-in model is not the default".into());
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(step_error(problems.join("; ")))
        }
    }

    fn step_prepared_campaign(&mut self, step: &mut Step) -> Outcome<()> {
        self.go_home()?;
        self.webdriver.click("#home-ready-campaign-btn")?;
        wait_for(OWNER_SECONDS, "the prepared adventures did not load", || {
            let enabled = !self.js_true("return document.querySelector('#ready-campaign-start').disabled")?;
            Ok((enabled && self.text("#ready-campaign-dialog")?.contains("premade party")).then_some(()))
        })?;
        self.campaign_name =
            plain(&self.webdriver.js("return document.querySelector('#ready-campaign-name').value", vec![])?);
        step.facts.insert("campaign".into(), json!(self.campaign_name));
        self.screenshot(step, "ready-campaigns");
        self.webdriver.click("#ready-campaign-start")?;
        wait_for(OWNER_SECONDS, "the Start Game Master dialog did not open", || {
            Ok(self.visible("#chat-start-confirm")?.then_some(()))
        })?;
        self.webdriver.click("#chat-start-confirm")?;
        let mut confirmed = false;
        wait_for(OWNER_SECONDS, "the Play view did not open", || {
            // An unrated model needs one explicit confirmation; answer it once.
            if !confirmed
                && self.visible("#ready-campaign-start")?
                && self.text("#ready-campaign-start")?.contains("Continue with this model")
            {
                confirmed = true;
                self.webdriver.click("#ready-campaign-start")?;
                return Ok(None);
            }
            Ok((!self.visible("#home-view")? && self.text("#session-title")? == self.campaign_name)
                .then_some(()))
        })?;
        if confirmed {
            step.facts.insert("unrated_model_confirmed".into(), json!(true));
        }
        let text = self.wait_text("#chronology", STANDIN_MARK, OWNER_SECONDS, true)?;
        let index = text.find(STANDIN_MARK).unwrap_or(0);
        step.facts.insert("opening_text".into(), json!(text[index..].chars().take(200).collect::<String>()));
        self.screenshot(step, "opening");
        let openings: Vec<Value> = self
            .standin_requests()
            .into_iter()
            .filter(|row| {
                row["path"].as_str().unwrap_or_default().ends_with("/chat/completions")
                    && row["key_matched"] == json!(true)
            })
            .collect();
        let Some(first) = openings.first() else {
            return Err(step_error("the stand-in received no chat request"));
        };
        step.facts.insert(
            "opening_request".into(),
            json!({"tools": first["tools"], "bytes": first["bytes"], "reply": first["reply"]}),
        );
        Ok(())
    }

    fn step_player_turn(&mut self, step: &mut Step) -> Outcome<()> {
        // The opening may already show the turn-reply text, so wait for one more of it.
        let before = self.text("#chronology")?.matches(TURN_REPLY_MARK).count();
        let requests_before = self.standin_requests().len();
        self.webdriver.type_text("#player-input", PLAYER_MESSAGE)?;
        self.webdriver.click("#send-btn")?;
        wait_for(OWNER_SECONDS, "no turn reply appeared", || {
            if let Some(problem) = self.turn_failure()? {
                return Err(step_error(problem));
            }
            Ok((self.text("#chronology")?.matches(TURN_REPLY_MARK).count() > before).then_some(()))
        })?;
        wait_for(OWNER_SECONDS, "the message box did not become ready again", || {
            Ok((!self.js_true("return document.querySelector('#player-input').disabled")?).then_some(()))
        })?;
        self.screenshot(step, "turn-reply");
        let with_tools: Vec<Value> = self
            .standin_requests()
            .into_iter()
            .skip(requests_before)
            .filter(|row| row["key_matched"] == json!(true) && row["tools"].as_u64().unwrap_or(0) > 0)
            .collect();
        let Some(last) = with_tools.last() else {
            return Err(step_error("no request with tools reached the stand-in"));
        };
        step.facts.insert("tools_offered".into(), last["tools"].clone());
        step.facts.insert("request_bytes".into(), last["bytes"].clone());
        step.facts.insert("standin_reply".into(), last["reply"].clone());
        Ok(())
    }

    fn step_character_chat(&mut self, step: &mut Step) -> Outcome<()> {
        let card = self.work.join("installed-check-card.json");
        std::fs::write(&card, serde_json::to_vec(&made_up_card(CARD_NAME)).unwrap())
            .map_err(|e| step_error(e.to_string()))?;
        self.open_settings("packages")?;
        self.webdriver.click("#import-character-card-btn")?;
        self.wait_window("Open File", 60.0, true)?;
        self.keys(&["ctrl+l"]);
        self.type_keys(&card.to_string_lossy());
        self.screenshot(step, "open-dialog");
        self.keys(&["Return"]);
        wait_for(OWNER_SECONDS, "the card preview did not appear", || {
            Ok(self.visible("#confirm-character-card-btn")?.then_some(()))
        })?;
        step.facts.insert("card_preview".into(), json!(self.text("#character-card-preview")?));
        self.webdriver.click("#confirm-character-card-btn")?;
        self.wait_text("#package-install-status", "Saved", OWNER_SECONDS, false)?;
        self.go_home()?;
        self.webdriver.click("#home-character-chat-btn")?;
        wait_for(OWNER_SECONDS, "the character list did not load", || {
            Ok(truthy(
                &self
                    .webdriver
                    .js("return document.querySelectorAll('#character-chat-card option').length", vec![])?,
            )
            .then_some(()))
        })?;
        self.click_text("#character-chat-card option", CARD_NAME, false)?;
        wait_for(60.0, "Start chat stayed disabled", || {
            Ok((!self.js_true("return document.querySelector('#character-chat-start').disabled")?)
                .then_some(()))
        })?;
        self.webdriver.click("#character-chat-start")?;
        wait_for(OWNER_SECONDS, "the chat did not open", || {
            Ok((!self.js_true("return document.querySelector('#character-chat-input').disabled")?)
                .then_some(()))
        })?;
        self.webdriver.type_text("#character-chat-input", CHAT_MESSAGE)?;
        self.webdriver.click("#character-chat-send")?;
        let log = wait_for(OWNER_SECONDS, "no character reply appeared", || {
            let status = self.text("#character-chat-status")?;
            if self
                .js_true("return document.querySelector('#character-chat-status').dataset.kind === 'error'")?
            {
                return Err(step_error(format!("character chat reported: {status}")));
            }
            let log = self.text("#character-chat-log")?;
            Ok(log.contains(NARRATION_MARK).then_some(log))
        })?;
        step.facts.insert("chat_log".into(), json!(log));
        self.screenshot(step, "reply");
        self.webdriver.click("#character-chat-close")
    }

    fn step_export(&mut self, step: &mut Step) -> Outcome<()> {
        let home = self.home("a");
        let target = home.join(EXPORT_NAME);
        // Export works on the campaign open in Play, so open it from Home first.
        self.go_home()?;
        self.click_text("#campaign-shelves .campaign-shelf-item", &self.campaign_name.clone(), true)?;
        wait_for(OWNER_SECONDS, "the campaign did not open", || {
            Ok((!self.visible("#home-view")? && self.text("#session-title")? == self.campaign_name)
                .then_some(()))
        })?;
        self.open_settings("campaign-data")?;
        self.webdriver.click("#export-campaign-btn")?;
        self.wait_window("Export campaign", OWNER_SECONDS, true)?;
        self.screenshot(step, "confirmation");
        // Cancel has the focus; Tab moves it to OK.
        self.keys(&["Tab", "Return"]);
        self.wait_window("Save File", 120.0, true)?;
        self.screenshot(step, "save-dialog");
        // A bare file name saves in the dialog's starting folder, which must be the home folder.
        self.keys(&["ctrl+a"]);
        self.type_keys(EXPORT_NAME);
        self.keys(&["Return"]);
        let status = self.wait_text("#campaign-data-status", "Exported", OWNER_SECONDS * 2.0, false)?;
        step.facts.insert("status".into(), json!(status));
        self.screenshot(step, "exported");
        if !target.is_file() {
            let elsewhere: Vec<String> = util::files_under(&self.work)
                .unwrap_or_default()
                .into_iter()
                .filter(|p| p.ends_with(EXPORT_NAME))
                .map(|p| self.work.join(p).to_string_lossy().into_owned())
                .collect();
            return Err(step_error(format!("the export is not in the home folder (found: {elsewhere:?})")));
        }
        let size = std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0);
        step.facts.insert("file".into(), json!(format!("~/{EXPORT_NAME}")));
        step.facts.insert("bytes".into(), json!(size));
        step.facts.insert("mode".into(), json!(mode(&target)));
        step.facts.insert("sha256".into(), json!(sha256_file(&target).unwrap_or_default()));
        if size == 0 {
            return Err(step_error("the exported file is empty"));
        }
        // The app's working copy of the archive goes once the chosen file is saved (issue 111).
        let exports = home.join(DATA_FOLDER).join("exports");
        let left: Vec<String> = std::fs::read_dir(&exports)
            .map(|entries| {
                let mut names: Vec<String> = entries
                    .flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect();
                names.sort();
                names
            })
            .unwrap_or_default();
        step.facts.insert("working_copies_left".into(), json!(left));
        if !left.is_empty() {
            return Err(step_error(format!("the export left a copy in the app's data folder: {left:?}")));
        }
        self.export_path = Some(target);
        Ok(())
    }

    fn step_linux_notes(&mut self, step: &mut Step) -> Outcome<()> {
        self.open_settings("dictation")?;
        let dictation = self.text("#settings-panel-dictation")?;
        step.facts.insert("dictation_page".into(), json!(dictation));
        self.screenshot(step, "dictation");
        self.open_settings("about")?;
        let about = self.text("#settings-panel-about")?;
        let update_status = self.text("[data-update-role=status]")?;
        step.facts.insert("update_status".into(), json!(update_status));
        step.facts
            .insert("unsigned_note".into(), json!(self.text("[data-platform-copy=unsigned-download]")?));
        self.screenshot(step, "about");
        self.open_settings("accounts")?;
        step.facts.insert(
            "chatgpt_page_status".into(),
            json!(self.text("#settings-panel-accounts .model-status")?),
        );
        self.webdriver.click("#settings-panel-accounts [data-account-view=claude]")?;
        wait_for(30.0, "the Claude page did not open", || {
            Ok(self.visible("#account-view-claude")?.then_some(()))
        })?;
        let before = self.text("#claude-connection-status")?;
        // Only the status check: never install Claude Code or sign in.
        self.webdriver.click("#account-view-claude [data-claude-action=status]")?;
        let status = wait_for(120.0, "Check Claude Code gave no answer", || {
            let value = self.text("#claude-connection-status")?;
            Ok((!value.is_empty() && value != before && !value.ends_with('…')).then_some(value))
        })?;
        step.facts.insert("claude_status".into(), json!(status));
        let detail = self.text("#claude-connection-detail")?;
        if !detail.is_empty() {
            step.facts.insert("claude_detail".into(), json!(detail));
        }
        step.facts.insert(
            "claude_visible_buttons".into(),
            self.webdriver.js(
                "return Array.from(document.querySelectorAll('#account-view-claude button')).filter(b => b.getClientRects().length).map(b => b.textContent.trim())",
                vec![],
            )?,
        );
        self.screenshot(step, "claude");
        self.go_home()?;
        let mut problems = Vec::new();
        if !(dictation.contains("not available in the Linux app")
            || dictation.contains("not available on Linux"))
        {
            problems.push("the Dictation page does not say dictation is not available on Linux");
        }
        if dictation.contains("Windows") || about.contains("Windows") {
            problems.push("the Dictation or About page names Windows");
        }
        if !update_status.contains("not supported") {
            problems.push("the About page does not say in-app updates are not supported");
        }
        // The Claude page wording is being changed for Linux; it is recorded, not judged.
        if problems.is_empty() {
            Ok(())
        } else {
            Err(step_error(problems.join("; ")))
        }
    }

    fn finish_session_a(&mut self) {
        let facts = self.close_app();
        if !facts.is_empty() {
            if let Some(step) = self.steps.get_mut(&12) {
                step.facts.entry("session_end").or_insert(Value::Object(facts));
            }
        }
    }

    fn start_direct(&mut self, name: &str, profile: &str, dbus_address: Option<&str>) -> Outcome<u32> {
        let copy = self.appimage_copy.clone().expect("the AppImage was unpacked");
        let env = self.env_for(profile, dbus_address).map_err(|e| step_error(e.0))?;
        let work = self.work.clone();
        self.processes.start(name, &[copy.to_string_lossy().into_owned()], &env, Some(&work))
    }

    fn step_second_start(&mut self, step: &mut Step) -> Outcome<()> {
        let started = Instant::now();
        self.first_copy = Some(self.start_direct("app-first", "a", None)?);
        wait_for(APP_START_SECONDS, "the AppImage window did not appear", || {
            Ok((!self.main_windows().is_empty()).then_some(()))
        })?;
        step.facts
            .insert("window_seconds".into(), json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
        std::thread::sleep(Duration::from_secs(3));
        let second = self.start_direct("app-second", "a", None)?;
        let Some(code) = self.processes.wait(second, 180.0) else {
            self.processes.stop(second, 10.0);
            return Err(step_error("the second copy did not exit within 180 s"));
        };
        std::thread::sleep(Duration::from_secs(3));
        let windows = self.main_windows();
        let first = self.first_copy.unwrap();
        let first_running = self.processes.alive(first);
        step.facts.insert("second_copy_exit_code".into(), json!(code));
        step.facts.insert("main_windows".into(), json!(windows.len()));
        step.facts.insert("first_copy_running".into(), json!(first_running));
        self.screenshot(step, "one-window");
        if code != 0 {
            return Err(step_error(format!("the second copy exited with code {code}")));
        }
        if windows.len() != 1 || !first_running {
            return Err(step_error("expected the first copy to keep exactly one window"));
        }
        Ok(())
    }

    fn step_data_unavailable_box(&mut self, step: &mut Step) -> Outcome<()> {
        let first = self.first_copy.expect("step 7 started the first copy");
        if !self.processes.alive(first) {
            return Err(step_error("the first copy is no longer running"));
        }
        // A separate D-Bus session hides the running copy from the single-instance check, so this
        // copy reaches the data folder the first copy holds.
        let other_bus = self.start_dbus("bus-other")?;
        let before: BTreeSet<u32> = marked_processes(&self.marker).into_iter().map(|(p, _)| p).collect();
        let started = Instant::now();
        let third = self.start_direct("app-same-data", "a", Some(&other_bus))?;
        // Which app processes this copy started, and when: the owner is expected to start, find
        // the data folder taken and exit, and the shell then to show the box.
        let mut appeared: Vec<(u32, String)> = Vec::new();
        let tools = self.tools();
        let marker = self.marker.clone();
        let processes = &mut self.processes;
        let seen = wait_for(BOX_SECONDS, "", || {
            let alive: BTreeMap<u32, String> = marked_processes(&marker).into_iter().collect();
            for (number, name) in &alive {
                if !before.contains(number)
                    && !appeared.iter().any(|(p, _)| p == number)
                    && name.starts_with("sylvia-gm")
                {
                    appeared
                        .push((*number, format!("{name} after {:.1} s", started.elapsed().as_secs_f64())));
                }
            }
            let shown: Vec<String> = appeared
                .iter()
                .map(|(number, label)| {
                    format!("{label}{}", if alive.contains_key(number) { "" } else { ", since exited" })
                })
                .collect();
            step.facts.insert("copy_processes".into(), json!(shown));
            let windows = list_windows(&tools);
            if windows.iter().any(|(_, title)| title == DATA_UNAVAILABLE_TITLE) {
                return Ok(Some("box"));
            }
            if windows.iter().filter(|(_, title)| title == WINDOW_TITLE).count() > 1 {
                return Ok(Some("second window"));
            }
            if processes.poll(third).is_some() {
                return Ok(Some("exited"));
            }
            Ok(None)
        })
        .unwrap_or("nothing");
        step.facts.insert("outcome".into(), json!(seen));
        step.facts
            .insert("outcome_seconds".into(), json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
        if seen != "box" {
            step.facts.insert(
                "windows".into(),
                json!(self.windows().into_iter().map(|(_, t)| t).collect::<Vec<_>>()),
            );
            let code = self.processes.poll(third);
            step.facts.insert("copy_exit_code".into(), json!(code));
            // Which of this run's processes were alive, to show where the copy stopped.
            step.facts.insert("processes".into(), json!(process_tree(&self.marker)));
            self.screenshot(step, "no-box");
            self.processes.stop(third, 10.0);
            let explanation = match seen {
                "second window" => "a second window opened on the same data folder".to_owned(),
                "exited" => format!(
                    "the copy exited with code {} without showing the box",
                    code.map_or("None".to_owned(), |c| c.to_string())
                ),
                _ => format!(
                    "the copy showed no box and no window and was still running after {BOX_SECONDS:.0} s (stopped by the check)"
                ),
            };
            return Err(step_error(explanation));
        }
        self.wait_window(DATA_UNAVAILABLE_TITLE, 10.0, true)?;
        step.facts.insert("box_title".into(), json!(DATA_UNAVAILABLE_TITLE));
        self.screenshot(step, "box");
        self.keys(&["Return"]);
        let Some(code) = self.processes.wait(third, 120.0) else {
            self.processes.stop(third, 10.0);
            return Err(step_error("the copy did not exit after its box was answered"));
        };
        let first_running = self.processes.alive(first);
        let windows = self.main_windows().len();
        step.facts.insert("copy_exit_code".into(), json!(code));
        step.facts.insert("first_copy_running".into(), json!(first_running));
        step.facts.insert("main_windows".into(), json!(windows));
        if !first_running || windows != 1 {
            return Err(step_error("the running copy was disturbed"));
        }
        Ok(())
    }

    fn step_close(&mut self, step: &mut Step) -> Outcome<()> {
        let first = self.first_copy.expect("step 7 started the first copy");
        let windows = self.main_windows();
        if windows.len() != 1 {
            return Err(step_error(format!("expected one window to close, found {}", windows.len())));
        }
        run_command(&["wmctrl", "-i", "-c", &windows[0]], &self.tools(), 30.0);
        let Some(code) = self.processes.wait(first, 180.0) else {
            return Err(step_error("the app did not exit within 180 s of closing its window"));
        };
        let left: Vec<String> = match wait_for(30.0, "", || Ok(self.app_processes().is_empty().then_some(())))
        {
            Ok(()) => Vec::new(),
            Err(_) => self.app_processes().into_iter().map(|(p, n)| format!("{p} {n}")).collect(),
        };
        step.facts.insert("exit_code".into(), json!(code));
        step.facts.insert("processes_left".into(), json!(left));
        self.screenshot(step, "closed");
        if code != 0 {
            return Err(step_error(format!("the app exited with code {code}")));
        }
        if !left.is_empty() {
            return Err(step_error(format!("processes were left behind: {left:?}")));
        }
        Ok(())
    }

    fn step_owner_close_failed(&mut self, step: &mut Step) -> Outcome<()> {
        // A copy of its own on a fresh profile: its owner is stopped from outside, as a crash would.
        let before: BTreeSet<u32> = marked_processes(&self.marker).into_iter().map(|(p, _)| p).collect();
        let copy = self.start_direct("app-owner-dies", "c", None)?;
        let owner = |marker: &str| -> Vec<u32> {
            // The packaged owner runs as a launcher and its child, both with this name.
            marked_processes(marker)
                .into_iter()
                .filter(|(p, name)| !before.contains(p) && name == "sylvia-gm-owner")
                .map(|(p, _)| p)
                .collect()
        };
        let outcome = (|| -> Outcome<Option<i32>> {
            wait_for(APP_START_SECONDS, "the AppImage window did not appear", || {
                Ok((!self.main_windows().is_empty()).then_some(()))
            })?;
            wait_for(OWNER_SECONDS, "the copy's owner process did not start", || {
                Ok((!owner(&self.marker).is_empty()).then_some(()))
            })?;
            std::thread::sleep(Duration::from_secs(5));
            let stopped = owner(&self.marker);
            for number in &stopped {
                if let Some(p) = pid(*number) {
                    let _ = kill_process(p, Signal::KILL);
                }
            }
            wait_for(30.0, "the owner did not stop", || Ok(owner(&self.marker).is_empty().then_some(())))?;
            step.facts.insert("owner_processes_stopped".into(), json!(stopped.len()));
            let windows = self.main_windows();
            if windows.len() != 1 {
                return Err(step_error(format!("expected one window to close, found {}", windows.len())));
            }
            run_command(&["wmctrl", "-i", "-c", &windows[0]], &self.tools(), 30.0);
            self.wait_window(OWNER_CLOSE_FAILED_TITLE, BOX_SECONDS, true)?;
            step.facts.insert("box_title".into(), json!(OWNER_CLOSE_FAILED_TITLE));
            self.screenshot(step, "box");
            self.keys(&["Return"]);
            match self.processes.wait(copy, 120.0) {
                Some(code) => Ok(Some(code)),
                None => Err(step_error("the app did not exit after the box was answered")),
            }
        })();
        if self.processes.alive(copy) {
            self.processes.stop(copy, 10.0);
        }
        let code = outcome?.unwrap_or(-1);
        let left: Vec<String> = match wait_for(30.0, "", || Ok(self.app_processes().is_empty().then_some(())))
        {
            Ok(()) => Vec::new(),
            Err(_) => self.app_processes().into_iter().map(|(p, n)| format!("{p} {n}")).collect(),
        };
        step.facts.insert("exit_code".into(), json!(code));
        step.facts.insert("processes_left".into(), json!(left));
        if code != 1 {
            return Err(step_error(format!(
                "the app exited with code {code} after a failed close; expected 1"
            )));
        }
        if !left.is_empty() {
            return Err(step_error(format!("processes were left behind: {left:?}")));
        }
        Ok(())
    }

    fn step_restart(&mut self, step: &mut Step) -> Outcome<()> {
        self.open_app("a", step)?;
        let shelves =
            self.wait_text("#campaign-shelves", &self.campaign_name.clone(), OWNER_SECONDS, false)?;
        step.facts.insert("campaigns_listed".into(), json!(shelves));
        self.screenshot(step, "listed");
        let facts = self.close_app();
        step.facts.extend(facts);
        Ok(())
    }

    fn step_restore(&mut self, step: &mut Step) -> Outcome<()> {
        let export = self.export_path.clone().expect("step 6 exported the campaign");
        self.open_app("b", step)?;
        if self.text("#campaign-shelves")?.contains(&self.campaign_name) {
            return Err(step_error("the new profile is not empty"));
        }
        self.open_settings("campaign-data")?;
        self.webdriver.click("#recover-campaign-btn")?;
        self.wait_window("Open File", 120.0, false)?;
        self.keys(&["ctrl+l"]);
        self.type_keys(&export.to_string_lossy());
        self.screenshot(step, "open-dialog");
        self.keys(&["Return"]);
        // The app recovers the file, then opens the recovered campaign by itself.
        let status = wait_for(OWNER_SECONDS * 2.0, "the recovery gave no answer", || {
            let value = self.text("#campaign-data-status")?;
            Ok((!value.is_empty() && !value.contains('…')).then_some(value))
        })?;
        step.facts.insert("status".into(), json!(status));
        self.screenshot(step, "recovered");
        if !status.starts_with("Recovered") {
            return Err(step_error(format!("the recovery reported: {status}")));
        }
        self.webdriver.click("#close-settings-btn")?;
        let text = self.wait_text("#chronology", TURN_REPLY_MARK, OWNER_SECONDS, false)?;
        step.facts.insert("opened_campaign".into(), json!(self.text("#session-title")?));
        step.facts.insert("story_restored".into(), json!(text.contains(TURN_REPLY_MARK)));
        self.screenshot(step, "opened");
        self.go_home()?;
        let listed =
            self.wait_text("#campaign-shelves", &self.campaign_name.clone(), OWNER_SECONDS, false)?;
        step.facts.insert("campaigns_listed".into(), json!(listed));
        self.screenshot(step, "listed");
        let facts = self.close_app();
        step.facts.extend(facts);
        Ok(())
    }

    // -- running the steps

    fn session_alive(&self) -> bool {
        self.webdriver.session.is_some() && self.webdriver.js("return 1", vec![]).is_ok_and(|v| v == json!(1))
    }

    fn run_step(&mut self, number: u32, action: StepAction, webdriver_step: bool) {
        let mut step = self.steps.remove(&number).expect("a planned step");
        let blocked =
            step.needs.iter().find(|need| self.steps.get(need).is_none_or(|s| s.status != PASSED)).copied();
        if let Some(need) = blocked {
            let title = self.steps.get(&need).map_or("", |s| s.title);
            step.reason = format!("not run: needs step {need} ({title}), which did not pass");
        } else if webdriver_step && !self.session_alive() {
            step.reason = "not run: the app session under WebDriver had already ended".into();
        } else {
            let started = Instant::now();
            println!("step {number}: {} ...", step.title);
            match action(self, &mut step) {
                Ok(()) => step.status = PASSED,
                Err(error) => {
                    step.status = FAILED;
                    step.reason = match &error {
                        Failure::Step(text) => text.clone(),
                        Failure::Driver(text) => format!("WebDriverError: {text}"),
                    };
                    if let Ok(mut log) =
                        OpenOptions::new().create(true).append(true).open(self.logs.join("failures.log"))
                    {
                        let _ = std::io::Write::write_all(
                            &mut log,
                            format!("--- step {number}\n{}\n\n", step.reason).as_bytes(),
                        );
                    }
                    self.screenshot(&mut step, "failure");
                    self.recover_ui();
                }
            }
            step.seconds = started.elapsed().as_secs_f64();
            println!("step {number}: {} ({:.0} s) {}", step.status, step.seconds, step.reason);
        }
        self.steps.insert(number, step);
    }

    fn run_all(&mut self) {
        self.run_step(1, Check::step_first_start, false);
        let webdriver_steps: [(u32, StepAction); 6] = [
            (2, Check::step_provider),
            (3, Check::step_prepared_campaign),
            (4, Check::step_player_turn),
            (5, Check::step_character_chat),
            (6, Check::step_export),
            (12, Check::step_linux_notes),
        ];
        for (number, action) in webdriver_steps {
            self.run_step(number, action, true);
        }
        self.finish_session_a();
        self.run_step(7, Check::step_second_start, false);
        self.run_step(11, Check::step_data_unavailable_box, false);
        self.run_step(8, Check::step_close, false);
        self.run_step(13, Check::step_owner_close_failed, false);
        if let Some(first) = self.first_copy {
            if self.processes.alive(first) {
                self.processes.stop(first, 10.0);
            }
        }
        self.run_step(9, Check::step_restart, false);
        if self.driver_process.is_some() {
            self.close_app();
        }
        self.run_step(10, Check::step_restore, false);
        if self.driver_process.is_some() {
            self.close_app();
        }
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(items) => !items.is_empty(),
        Value::Object(map) => !map.is_empty(),
    }
}

/// `wmctrl -l`'s title: everything after the window id, desktop and host fields.
fn title_from_line(line: &str) -> Option<String> {
    let mut rest = line;
    for index in 0..3 {
        rest = rest.trim_start();
        if rest.is_empty() {
            return None;
        }
        match rest.find(char::is_whitespace) {
            Some(end) => rest = &rest[end..],
            None if index == 2 => return Some(String::new()),
            None => return None,
        }
    }
    Some(rest.trim_start().to_owned())
}

/// (window id, title) for every window `wmctrl -l` lists.
fn list_windows(env: &BTreeMap<String, String>) -> Vec<(String, String)> {
    let (_, out) = run_command(&["wmctrl", "-l"], env, 20.0);
    out.lines()
        .filter_map(|line| Some((line.split_whitespace().next()?.to_owned(), title_from_line(line)?)))
        .collect()
}

pub(super) fn main(mut options: Options) -> i32 {
    options.appimage = util::absolute(&options.appimage);
    options.output = util::absolute(&options.output);
    let output = options.output.clone();
    if output.exists() && std::fs::read_dir(&output).map(|mut e| e.next().is_some()).unwrap_or(true) {
        eprintln!("refused: {} exists and is not empty", output.display());
        return 2;
    }
    for sub in ["", "screenshots", "logs"] {
        if let Err(e) = std::fs::create_dir_all(output.join(sub)) {
            eprintln!("refused: {e}");
            return 2;
        }
    }
    let mut check = match Check::new(options.clone()) {
        Ok(check) => check,
        Err(e) => {
            eprintln!("refused: {e}");
            return 2;
        }
    };
    let mut context = Map::new();
    context.insert("appimage".into(), json!(options.appimage.to_string_lossy()));
    context.insert("started".into(), json!(local_time()));
    context.insert(
        "method".into(),
        json!("WebDriver (tauri-driver and WebKitWebDriver) for the web view; xdotool keys for native GTK dialogs and the API key; direct AppImage starts for steps 7, 8 and 11"),
    );
    context.insert("system".into(), json!(system_name()));
    let prepared = check
        .preflight()
        .and_then(|()| {
            context
                .insert("appimage_sha256".into(), json!(sha256_file(&options.appimage).unwrap_or_default()));
            check.unpack()
        })
        .and_then(|()| check.start_desktop());
    match &prepared {
        Ok(()) => check.run_all(),
        Err(GuardError(reason)) => {
            context.insert("refused".into(), json!(reason));
            eprintln!("refused: {reason}");
        }
    }
    let left = check.tear_down();
    context.insert("duration_seconds".into(), json!(check.started.elapsed().as_secs_f64().round() as u64));
    context.insert("processes_killed_at_end".into(), json!(left));
    context.insert("standin_requests".into(), summarise_requests(&check.standin_requests()));
    if options.keep_work {
        context.insert("work_folder".into(), json!(check.work.to_string_lossy()));
    } else {
        let _ = std::fs::remove_dir_all(&check.work);
    }
    let steps: Vec<&Step> = check.steps.values().collect();
    let report = build_report(&steps, &context);
    let _ = std::fs::write(output.join("report.json"), util::pretty_json(&report));
    let _ = std::fs::write(output.join("report.md"), render_markdown(&report));
    let counts = &report["summary"]["counts"];
    println!(
        "{} passed, {} failed, {} not run; report: {}",
        counts[PASSED],
        counts[FAILED],
        counts[NOT_RUN],
        output.join("report.md").display()
    );
    if prepared.is_err() {
        2
    } else {
        exit_code(&report["summary"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmctrl_titles_keep_their_spaces() {
        assert_eq!(title_from_line("0x01000003  0 host Sylvia GM").as_deref(), Some("Sylvia GM"));
        assert_eq!(
            title_from_line("0x01200001 -1 host Sylvia GM - selected data unavailable").as_deref(),
            Some("Sylvia GM - selected data unavailable")
        );
        assert_eq!(title_from_line("0x01000003  0 host"), Some(String::new()));
    }

    #[test]
    fn truthiness_follows_python() {
        assert!(!truthy(&json!(0)) && truthy(&json!(3)) && !truthy(&json!("")) && truthy(&json!("x")));
        assert!(!truthy(&Value::Null) && !truthy(&json!(false)));
    }
}
