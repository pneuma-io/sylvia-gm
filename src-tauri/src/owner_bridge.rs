//! The owner process: launch, handshake, requests and collection.

#[cfg(windows)]
use crate::dictation;
use crate::trust::trusted_caller;
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use serde_json::{json, Value};
use sha2::Sha256;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{Emitter, Manager, WebviewWindow};

pub(crate) const HANDSHAKE_TRANSCRIPT: &[u8] = b"sylvia-gm-f6-local-owner-handshake-v1";

pub(crate) const MAX_MESSAGE_BYTES: usize = 67_108_864;

// The bundled authority sits beside the desktop executable under its platform's file name.
pub(crate) const OWNER_EXECUTABLE: &str =
    if cfg!(windows) { "sylvia-gm-owner.exe" } else { "sylvia-gm-owner" };

pub(crate) type HmacSha256 = Hmac<Sha256>;

/// The requests waiting for a reply, by request id.
pub(crate) type PendingReplies = HashMap<String, mpsc::Sender<Result<Value, String>>>;

pub(crate) const OWNER_CLOSE_PENDING: &str = "Sylvia GM owner is still running; close has not completed";

pub(crate) const OWNER_CLOSE_PIPE_CLOSED: &str =
    "Sylvia GM owner reply pipe closed while its process is still running; close has not completed";

pub(crate) const OWNER_CLOSE_NO_ACK: &str =
    "Sylvia GM owner has not acknowledged shutdown; its process and saved data remain owned";

// This bounds admission of a close request, not the owner's cleanup lifetime.
pub(crate) const OWNER_SHUTDOWN_REPLY_TIMEOUT: Duration = Duration::from_secs(3);

// Every i32 exit status fits below this unknown sentinel. Store only after
// observing actual process exit and, on Windows, an empty owned process job.
pub(crate) const OWNER_EXIT_UNKNOWN: i64 = i64::MAX;

pub(crate) struct OwnerShutdownRequest {
    pub(crate) request_id: String,
    pub(crate) receiver: mpsc::Receiver<Result<Value, String>>,
    pub(crate) started: Instant,
    pub(crate) reply: Option<Result<(), String>>,
    pub(crate) rejected: bool,
}

pub struct OwnerBridge {
    pub(crate) recovery_only: bool,
    pub(crate) child: Arc<Mutex<Child>>,
    pub(crate) input: Arc<Mutex<ChildStdin>>,
    pub(crate) pending: Arc<Mutex<PendingReplies>>,
    pub(crate) next_request_id: AtomicU64,
    pub(crate) closed: Arc<AtomicBool>,
    pub(crate) closing: AtomicBool,
    pub(crate) shutdown_request: Mutex<Option<OwnerShutdownRequest>>,
    pub(crate) exit_code: Arc<AtomicI64>,
    pub(crate) exit_notice: Mutex<Option<mpsc::Receiver<Result<i32, String>>>>,
    pub(crate) close_requested: Arc<AtomicBool>,
    /// Campaigns the owner's replies said were put to one side, until the page is told.
    pub(crate) set_aside: AtomicU64,
    #[cfg(windows)]
    pub(crate) job: Arc<dictation::ProcessJob>,
}

impl OwnerBridge {
    pub fn spawn_packaged(executable: &Path, database: &Path) -> Result<Self, String> {
        Self::spawn_command(Command::new(executable), database, None, None)
    }

    /// The workspace build's owner, through the same launch and handshake as every other owner.
    #[cfg(debug_assertions)]
    pub fn spawn_rust(database: &Path) -> Result<Self, String> {
        Self::spawn_packaged(&crate::development_rust_owner()?, database)
    }

    /// The bundled owner a launch will start, for the installation check made before anything
    /// else: the program folder, the owner program and whether its staged resources must be
    /// there too (release builds). `None` for launches that start some other owner: one named by
    /// `SYLVIA_GM_OWNER_EXECUTABLE`, or a development build's workspace owner.
    pub(crate) fn bundled_owner_program(portable: bool) -> Option<(PathBuf, PathBuf, bool)> {
        if std::env::var_os("SYLVIA_GM_OWNER_EXECUTABLE").is_some() || (cfg!(debug_assertions) && !portable) {
            return None;
        }
        let folder = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let owner = folder.join(OWNER_EXECUTABLE);
        let resources = cfg!(not(debug_assertions)) && std::env::var_os("SYLVIA_GM_RESOURCE_ROOT").is_none();
        Some((folder, owner, resources))
    }

    pub(crate) fn spawn_default(
        database: &Path,
        portable: bool,
        startup: Option<Value>,
    ) -> Result<Self, String> {
        if startup.is_some()
            && (!cfg!(all(windows, target_arch = "x86_64"))
                || (cfg!(debug_assertions) && !portable)
                || std::env::var_os("SYLVIA_GM_OWNER_EXECUTABLE").is_some()
                || std::env::var_os("SYLVIA_GM_AUTHORITY_DATABASE").is_some())
        {
            return Err("Update restart is unavailable with this engineering launch".into());
        }
        if let Some(executable) = std::env::var_os("SYLVIA_GM_OWNER_EXECUTABLE") {
            return Self::spawn_packaged(Path::new(&executable), database);
        }

        // A development build (not portable) starts the workspace build's owner.
        #[cfg(debug_assertions)]
        if !portable {
            return Self::spawn_rust(database);
        }

        let executable = std::env::current_exe()
            .map_err(|_| "Sylvia GM executable path is unavailable".to_string())?
            .parent()
            .ok_or_else(|| "Sylvia GM executable directory is unavailable".to_string())?
            .join(OWNER_EXECUTABLE);
        let application =
            std::env::current_exe().map_err(|_| "Sylvia GM executable path is unavailable".to_string())?;
        let context = if !cfg!(all(windows, target_arch = "x86_64"))
            || std::env::var_os("SYLVIA_GM_AUTHORITY_DATABASE").is_some()
        {
            None
        } else {
            Some(crate::commands::updates::desktop_update_launch_context(&application, database, portable)?)
        };
        Self::spawn_command(Command::new(executable), database, context, startup)
    }

    pub(crate) fn spawn_command(
        mut command: Command,
        database: &Path,
        update_context: Option<Value>,
        update_start: Option<Value>,
    ) -> Result<Self, String> {
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
            command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        }
        command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child =
            command.spawn().map_err(|_| "Sylvia GM authority process could not be launched".to_string())?;
        #[cfg(windows)]
        let job = match dictation::ProcessJob::own(&child) {
            Ok(job) => Arc::new(job),
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        #[cfg(windows)]
        if let Err(error) = dictation::ProcessJob::resume(&child) {
            drop(job);
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        let mut input =
            child.stdin.take().ok_or_else(|| "Sylvia GM authority input pipe is unavailable".to_string())?;
        let output = child
            .stdout
            .take()
            .ok_or_else(|| "Sylvia GM authority output pipe is unavailable".to_string())?;
        let mut output = BufReader::new(output);

        let mut secret = [0_u8; 32];
        OsRng.fill_bytes(&mut secret);
        let mut secret_hex = hex::encode(secret);
        let owner_id = format!("owner-desktop-{}", &secret_hex[..16]);
        let mut launch = json!({
            "type": "launch",
            "secret_hex": secret_hex,
            "database_path": database.to_string_lossy(),
            "owner_id": owner_id,
        });
        if let Some(context) = update_context {
            launch["desktop_update_context"] = context;
        }
        if let Some(start) = update_start {
            launch["desktop_update_start"] = start;
        }
        Self::write_to(&mut input, &launch)?;
        let ready = Self::read_from(&mut output)?;

        let mut mac = HmacSha256::new_from_slice(&secret)
            .map_err(|_| "Sylvia GM authority handshake could not be prepared".to_string())?;
        mac.update(HANDSHAKE_TRANSCRIPT);
        let expected = hex::encode(mac.finalize().into_bytes());
        secret.fill(0);
        secret_hex.clear();

        let response = ready.get("response_hex").and_then(Value::as_str).unwrap_or_default();
        if ready.get("type").and_then(Value::as_str) == Some("startup_refused") {
            // The owner refused the data folder's drive and closes by itself.
            let _ = child.wait();
            let code = ready.pointer("/error/code").and_then(Value::as_str).unwrap_or_default();
            let filesystem = ready.pointer("/error/filesystem").and_then(Value::as_str).unwrap_or_default();
            return Err(format!("{}{code}:{filesystem}", crate::startup::STARTUP_REFUSED));
        }
        if ready.get("type").and_then(Value::as_str) == Some("update_recovery_required") {
            // The owner rejects before opening data and closes normally. No forced shutdown.
            let _ = child.wait();
            return Err("Update recovery is required before opening saved data".into());
        }
        if ready.get("ok") != Some(&Value::Bool(true))
            || ready.get("type").and_then(Value::as_str) != Some("ready")
            || response != expected
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Sylvia GM authority launch verification failed".to_string());
        }

        let pending = Arc::new(Mutex::new(PendingReplies::new()));
        let reader_pending = Arc::clone(&pending);
        let closed = Arc::new(AtomicBool::new(false));
        let reader_closed = Arc::clone(&closed);
        let child = Arc::new(Mutex::new(child));
        let reader_child = Arc::clone(&child);
        #[cfg(windows)]
        let reader_job = Arc::clone(&job);
        let exit_code = Arc::new(AtomicI64::new(OWNER_EXIT_UNKNOWN));
        let reader_exit_code = Arc::clone(&exit_code);
        let (exit_sender, exit_receiver) = mpsc::channel();
        std::thread::Builder::new()
            .name("sylvia-gm-owner-replies".to_string())
            .spawn(move || {
              loop {
                let reply = Self::read_from(&mut output);
                let request_id = reply
                    .as_ref()
                    .ok()
                    .and_then(|value| value.get("id"))
                    .and_then(Value::as_str)
                    .filter(|id| !id.is_empty())
                    .map(str::to_owned);
                match (request_id, reply) {
                    (Some(request_id), result) => {
                        let sender = reader_pending
                            .lock()
                            .ok()
                            .and_then(|mut pending| pending.remove(&request_id));
                        if let Some(sender) = sender {
                            let _ = sender.send(result);
                        }
                    }
                    (_, Err(error)) => {
                        reader_closed.store(true, Ordering::Release);
                        if let Ok(mut pending) = reader_pending.lock() {
                            for (_, sender) in pending.drain() {
                                let _ = sender.send(Err(error.clone()));
                            }
                        }
                        break;
                    }
                    (None, Ok(_)) => {
                        if let Ok(mut pending) = reader_pending.lock() {
                            for (_, sender) in pending.drain() {
                                let _ = sender.send(Err(
                                    "outcome_unknown: The Sylvia owner replied without a request ID. Reload to inspect saved work."
                                        .to_string(),
                                ));
                            }
                        }
                    }
                }
              }
              // The existing reply reader retains the exact child/job after bridge Drop.
              // EOF is transport failure; collection is a separate actual process observation.
              #[cfg(windows)]
              let drained = reader_job.wait_empty();
              #[cfg(not(windows))]
              let drained: Result<(), String> = Ok(());
              let result = drained.and_then(|_| loop {
                  let status = reader_child.lock()
                      .map_err(|_| "The owned authority handle is unavailable".to_string())?
                      .try_wait()
                      .map_err(|_| "The owned authority exit could not be checked".to_string())?;
                  if let Some(status) = status { break Ok(status.code().unwrap_or(-1)); }
                  std::thread::sleep(Duration::from_millis(20));
              });
              if let Ok(code) = result {
                  reader_exit_code.store(i64::from(code), Ordering::Release);
              }
              let _ = exit_sender.send(result);
            })
            .map_err(|_| "Sylvia GM authority response reader could not start".to_string())?;

        Ok(Self {
            recovery_only: ready.get("recovery_only") == Some(&Value::Bool(true)),
            child,
            input: Arc::new(Mutex::new(input)),
            pending,
            next_request_id: AtomicU64::new(1),
            closed,
            closing: AtomicBool::new(false),
            shutdown_request: Mutex::new(None),
            exit_code,
            exit_notice: Mutex::new(Some(exit_receiver)),
            close_requested: Arc::new(AtomicBool::new(false)),
            set_aside: AtomicU64::new(0),
            #[cfg(windows)]
            job,
        })
    }

    pub(crate) fn write_to(input: &mut ChildStdin, value: &Value) -> Result<(), String> {
        let encoded = serde_json::to_string(value)
            .map_err(|_| "Sylvia GM authority request could not be encoded".to_string())?;
        if encoded.len() > MAX_MESSAGE_BYTES {
            return Err("Sylvia GM authority request is too large".to_string());
        }
        input
            .write_all(encoded.as_bytes())
            .and_then(|_| input.write_all(b"\n"))
            .and_then(|_| input.flush())
            .map_err(|_| "Sylvia GM authority request pipe closed".to_string())
    }

    pub(crate) fn read_from(output: &mut BufReader<ChildStdout>) -> Result<Value, String> {
        let mut line = String::new();
        let read = output
            .read_line(&mut line)
            .map_err(|_| "Sylvia GM authority response could not be read".to_string())?;
        if read == 0 {
            return Err("Sylvia GM authority reply pipe closed".to_string());
        }
        if line.len() > MAX_MESSAGE_BYTES || !line.ends_with('\n') {
            return Err("Sylvia GM authority response exceeded its bounded protocol".to_string());
        }
        serde_json::from_str(&line).map_err(|_| "Sylvia GM authority response was invalid".to_string())
    }

    pub fn request(&self, method: &str, params: Value) -> Result<Value, String> {
        if self.closing.load(Ordering::Acquire) {
            return Err("Sylvia GM authority is closing; editing is suspended".into());
        }
        if self.closed.load(Ordering::Acquire) {
            return Err("Sylvia GM authority process is closed".to_string());
        }
        if !params.is_object() {
            return Err("Sylvia GM authority parameters must be an object".to_string());
        }
        let request_id = format!("desktop-{}", self.next_request_id.fetch_add(1, Ordering::Relaxed));
        let (sender, receiver) = mpsc::channel();
        self.pending
            .lock()
            .map_err(|_| "Sylvia GM authority reply registry is unavailable".to_string())?
            .insert(request_id.clone(), sender);
        let write_result = self
            .input
            .lock()
            .map_err(|_| "Sylvia GM authority input pipe is unavailable".to_string())
            .and_then(|mut input| {
                Self::write_to(
                    &mut input,
                    &json!({
                        "id": request_id,
                        "method": method,
                        "params": params,
                    }),
                )
            });
        if let Err(error) = write_result {
            if let Ok(mut pending) = self.pending.lock() {
                pending.remove(&request_id);
            }
            return Err(error);
        }
        let reply =
            receiver.recv().map_err(|_| "Sylvia GM authority response channel closed".to_string())??;
        if reply.get("id").and_then(Value::as_str) != Some(request_id.as_str()) {
            return Err("Sylvia GM authority response identity did not match".to_string());
        }
        // Beside a result or an error alike.
        if let Some(campaigns) = reply.get("campaigns_set_aside").and_then(Value::as_u64) {
            self.set_aside.fetch_add(campaigns, Ordering::AcqRel);
        }
        if reply.get("ok") == Some(&Value::Bool(true)) {
            return Ok(reply.get("result").cloned().unwrap_or(Value::Null));
        }
        let code = reply.pointer("/error/code").and_then(Value::as_str).unwrap_or("command_rejected");
        let message = reply
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("Authority command was rejected");
        let diagnostic_details = reply
            .pointer("/error/diagnostics")
            .and_then(Value::as_array)
            .map(|diagnostics| {
                diagnostics
                    .iter()
                    .filter_map(|diagnostic| {
                        let diagnostic_code = diagnostic.get("code")?.as_str()?;
                        let diagnostic_message = diagnostic.get("message")?.as_str()?;
                        let file = diagnostic.get("file").and_then(Value::as_str).unwrap_or("");
                        let path = diagnostic.get("path").and_then(Value::as_str).unwrap_or("");
                        Some(format!("{diagnostic_code} · {file}{path}: {diagnostic_message}"))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if diagnostic_details.is_empty() {
            Err(format!("{code}: {message}"))
        } else {
            Err(format!("{code}: {message}\n\n{}", diagnostic_details.join("\n")))
        }
    }

    // Never hold a child lock across a wait. A live job is retained, not called clean.
    pub(crate) fn poll_owner_exit(&self) -> Result<Option<i32>, String> {
        let verified = self.exit_code.load(Ordering::Acquire);
        if verified != OWNER_EXIT_UNKNOWN {
            return Ok(Some(verified as i32));
        }
        let status = self
            .child
            .try_lock()
            .map_err(|error| match error {
                std::sync::TryLockError::WouldBlock => OWNER_CLOSE_PENDING.to_string(),
                std::sync::TryLockError::Poisoned(_) => {
                    "The owned authority handle is unavailable".to_string()
                }
            })?
            .try_wait()
            .map_err(|_| "The owned authority exit could not be checked".to_string())?;
        let Some(status) = status else {
            return Ok(None);
        };
        #[cfg(windows)]
        if !self.job.is_empty()? {
            return Ok(None);
        }
        let code = status.code().unwrap_or(-1);
        self.exit_code.store(i64::from(code), Ordering::Release);
        Ok(Some(code))
    }

    // Bound only the reply wait. Acknowledgement and EOF never substitute for exit.
    // Repeated observations use one request, including a reply arriving after its deadline.
    pub fn shutdown(&self) -> Result<(), String> {
        if let Some(code) = self.poll_owner_exit()? {
            return if code == 0 {
                Ok(())
            } else {
                Err(format!("Sylvia GM authority did not close cleanly (exit {code})"))
            };
        }
        self.closing.store(true, Ordering::Release);
        let mut shutdown_request =
            self.shutdown_request.try_lock().map_err(|_| OWNER_CLOSE_PENDING.to_string())?;
        if shutdown_request.is_none() {
            if self.closed.load(Ordering::Acquire) {
                return Err(OWNER_CLOSE_PIPE_CLOSED.into());
            }
            let request_id = format!("desktop-{}", self.next_request_id.fetch_add(1, Ordering::Relaxed));
            let (sender, receiver) = mpsc::channel();
            self.pending
                .try_lock()
                .map_err(|_| {
                    self.closing.store(false, Ordering::Release);
                    "The authority reply registry is busy".to_string()
                })?
                .insert(request_id.clone(), sender);
            let input = Arc::clone(&self.input);
            let pending = Arc::clone(&self.pending);
            let write_id = request_id.clone();
            let spawn = std::thread::Builder::new().name("sylvia-gm-owner-close".into()).spawn(move || {
                let result = input
                    .lock()
                    .map_err(|_| "The authority input pipe is unavailable".to_string())
                    .and_then(|mut input| {
                        Self::write_to(
                            &mut input,
                            &json!({
                                "id": write_id, "method": "shutdown", "params": {}
                            }),
                        )
                    });
                if let Err(error) = result {
                    if let Ok(mut registry) = pending.lock() {
                        if let Some(sender) = registry.remove(&write_id) {
                            let _ = sender.send(Err(error));
                        }
                    }
                }
            });
            if spawn.is_err() {
                if let Ok(mut pending) = self.pending.try_lock() {
                    pending.remove(&request_id);
                }
                self.closing.store(false, Ordering::Release);
                return Err("The owned shutdown request could not be started".into());
            }
            *shutdown_request = Some(OwnerShutdownRequest {
                request_id,
                receiver,
                started: Instant::now(),
                reply: None,
                rejected: false,
            });
        }
        let request = shutdown_request.as_mut().unwrap();
        if request.reply.is_none() {
            let remaining = OWNER_SHUTDOWN_REPLY_TIMEOUT.saturating_sub(request.started.elapsed());
            match request.receiver.recv_timeout(remaining) {
                Ok(Ok(reply)) => {
                    request.rejected = reply.get("id").and_then(Value::as_str)
                        == Some(request.request_id.as_str())
                        && reply.get("ok") == Some(&Value::Bool(false));
                    request.reply = Some(
                        if reply.get("id").and_then(Value::as_str) != Some(request.request_id.as_str()) {
                            Err("The shutdown reply identity did not match".into())
                        } else if reply.get("ok") != Some(&Value::Bool(true)) {
                            Err("The authority rejected shutdown; its process and saved data remain owned"
                                .into())
                        } else if reply.pointer("/result/status").and_then(Value::as_str) != Some("closed") {
                            Err("The authority did not acknowledge shutdown; its process remains owned"
                                .into())
                        } else {
                            Ok(())
                        },
                    );
                }
                Ok(Err(error)) => {
                    request.reply = Some(Err(if self.closed.load(Ordering::Acquire) {
                        OWNER_CLOSE_PIPE_CLOSED.into()
                    } else {
                        error
                    }))
                }
                Err(mpsc::RecvTimeoutError::Timeout) => return Err(OWNER_CLOSE_NO_ACK.into()),
                Err(mpsc::RecvTimeoutError::Disconnected) => return Err(OWNER_CLOSE_PIPE_CLOSED.into()),
            }
        }
        if let Some(Err(error)) = &request.reply {
            let error = error.clone();
            if request.rejected {
                self.closing.store(false, Ordering::Release);
                // Only a definite refusal permits a later new close request.
                *shutdown_request = None;
            }
            return Err(error);
        }
        match self.poll_owner_exit()? {
            Some(0) => Ok(()),
            Some(code) => Err(format!("Sylvia GM authority did not close cleanly (exit {code})")),
            None => Err(OWNER_CLOSE_PENDING.into()),
        }
    }

    pub fn shutdown_for_update(&self, operation: &str) -> Result<(), String> {
        let reply = self.request("desktop_update_shutdown", json!({"operation_id": operation}))?;
        if reply.get("status").and_then(Value::as_str) != Some("closed") {
            return Err("The update owner did not admit a safe close".into());
        }
        let status = self
            .child
            .lock()
            .map_err(|_| "The owned authority handle is unavailable".to_string())?
            .wait()
            .map_err(|_| "The authority's normal exit could not be verified".to_string())?;
        self.closed.store(true, Ordering::Release);
        if !status.success() {
            return Err("The authority did not finish update shutdown normally".into());
        }
        Ok(())
    }

    pub(crate) fn shutdown_for_recovery(&self) -> Result<(), String> {
        if !self.recovery_only {
            return Err("This is not the recovery server".into());
        }
        if self.closed.load(Ordering::Acquire) {
            return Ok(());
        }
        let reply = self.request("shutdown", json!({}))?;
        if reply.get("status").and_then(Value::as_str) != Some("closed") {
            return Err("The recovery server did not admit a safe close".into());
        }
        let status = self
            .child
            .lock()
            .map_err(|_| "The owned recovery handle is unavailable")?
            .wait()
            .map_err(|_| "The recovery server exit could not be verified")?;
        self.closed.store(true, Ordering::Release);
        if !status.success() {
            return Err("The recovery server did not close normally".into());
        }
        Ok(())
    }
}

pub(crate) async fn owner_call_async(
    window: WebviewWindow,
    method: &'static str,
    params: Value,
) -> Result<Value, String> {
    trusted_caller(&window)?;
    owner_request_async(window, method, params).await
}

// Caller checks stay at each command; backend waits never belong on the desktop thread.
pub(crate) async fn owner_request_async(
    window: WebviewWindow,
    method: &'static str,
    params: Value,
) -> Result<Value, String> {
    let app = window.app_handle().clone();
    let asked = app.clone();
    let answer =
        tauri::async_runtime::spawn_blocking(move || asked.state::<OwnerBridge>().request(method, params))
            .await
            .map_err(|_| "Sylvia GM authority worker could not complete".to_string())?;
    // The page then reads the campaign list again and says why there was a pause.
    if app.state::<OwnerBridge>().set_aside.swap(0, Ordering::AcqRel) > 0 {
        let _ = app.emit("campaigns-set-aside", ());
    }
    answer
}
