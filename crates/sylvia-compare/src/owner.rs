//! Start an owner executable and speak its line protocol, as the desktop shell does.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use sylvia_base::json::{self, Dump};
use sylvia_base::{Json, JsonMap};

pub(crate) const HANDSHAKE_TRANSCRIPT: &[u8] = b"sylvia-gm-f6-local-owner-handshake-v1";

/// How often an attached step heartbeats its narration stream: the renderer's interval
/// (`startStreamHeartbeat` in play-loop.js).
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(2);
/// The request ids of an attachment's heartbeats and reconnects. Their replies are the tool's
/// own and never reach a recording.
const ATTACHMENT_ID_PREFIX: &str = "~attach-";

/// The narration stream a step stays attached to while its reply is awaited, as the renderer
/// does while a turn runs: `stream_heartbeat` every two seconds, without a generation
/// until one is granted, and `reconnect_stream` when an established attachment's heartbeat is
/// refused. Answers before the attempt is admitted, or after it ends, carry no generation.
#[derive(Debug, Clone)]
pub struct Attachment {
    pub campaign_id: String,
    pub attempt_id: String,
}

/// How to start the owner under test.
#[derive(Debug, Clone, Default)]
pub struct OwnerCommand {
    /// Program to run.
    pub program: String,
    /// Arguments.
    pub args: Vec<String>,
    /// Extra environment variables.
    pub env: Vec<(String, String)>,
    /// Append the owner's stderr to this file instead of passing it through (a session's
    /// `record_stderr`).
    pub stderr_file: Option<std::path::PathBuf>,
    /// The product version this owner reports (`${owner_version}` in a session).
    pub version: String,
}

/// What a launch gave: a ready owner, or the owner's refusal and its exit code.
pub enum Launch {
    Ready(Owner),
    Refused { reply: Json, exit_code: Option<i32> },
}

/// A running owner.
pub struct Owner {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<Option<Json>>,
    /// Replies that arrived while waiting for a different request.
    parked: HashMap<String, Json>,
    /// The `ready` message, without the handshake proof.
    pub ready: Json,
}

impl Owner {
    /// Start the owner with `extra` fields in its launch envelope (the desktop's update context,
    /// for example), send it and verify the handshake reply. A launch the owner refuses with a
    /// reply (`ok` is not true) is a result, not an error: the reply and the owner's exit code
    /// are returned.
    pub fn launch_with(
        command: &OwnerCommand,
        database: &Path,
        owner_id: &str,
        extra: &JsonMap,
        timeout: Duration,
    ) -> Result<Launch, String> {
        // The owner runs inside the data folder. On Linux a relative program path is looked
        // up after that change of folder (on Windows before it), so make a path absolute here.
        let program = std::path::Path::new(&command.program);
        let program = if program.components().count() > 1 && program.is_relative() {
            std::env::current_dir().map_err(|error| error.to_string())?.join(program)
        } else {
            program.to_path_buf()
        };
        let mut process = Command::new(&program);
        process
            .args(&command.args)
            .envs(command.env.iter().cloned())
            .current_dir(database.parent().ok_or("database path has no parent folder")?)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(match &command.stderr_file {
                Some(path) => Stdio::from(
                    std::fs::OpenOptions::new()
                        .create(true)
                        .append(true)
                        .open(path)
                        .map_err(|error| format!("could not open {}: {error}", path.display()))?,
                ),
                None => Stdio::inherit(),
            });
        let mut child =
            process.spawn().map_err(|error| format!("could not start {}: {error}", command.program))?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let value = serde_json::from_str::<Json>(&line)
                    .unwrap_or_else(|_| Json::String(format!("<<not JSON>> {line}")));
                if sender.send(Some(value)).is_err() {
                    return;
                }
            }
            let _ = sender.send(None);
        });

        let mut secret = [0u8; 32];
        getrandom::getrandom(&mut secret).map_err(|error| format!("no random source: {error}"))?;
        let mut mac = Hmac::<Sha256>::new_from_slice(&secret).expect("HMAC accepts any key length");
        mac.update(HANDSHAKE_TRANSCRIPT);
        let expected = hex::encode(mac.finalize().into_bytes());

        let mut owner = Self { child, stdin: Some(stdin), lines, parked: HashMap::new(), ready: Json::Null };
        let mut envelope = JsonMap::new();
        envelope.insert("type".into(), "launch".into());
        envelope.insert("secret_hex".into(), hex::encode(secret).into());
        envelope.insert("database_path".into(), database.to_string_lossy().into_owned().into());
        envelope.insert("owner_id".into(), owner_id.into());
        for (key, value) in extra {
            envelope.insert(key.clone(), value.clone());
        }
        owner.send(&Json::Object(envelope))?;

        let mut ready = match owner.lines.recv_timeout(timeout) {
            Ok(Some(ready)) => ready,
            // An owner that ends its launch without a reply (Python's "startup failed") is a
            // refusal too, recorded with a null reply and its exit code.
            Ok(None) => {
                let exit_code = owner.close(Duration::from_secs(60))?;
                return Ok(Launch::Refused { reply: Json::Null, exit_code });
            }
            Err(_) => return Err(format!("the owner was not ready within {} s", timeout.as_secs())),
        };
        if ready.get("ok") != Some(&Json::Bool(true)) {
            let exit_code = owner.close(Duration::from_secs(60))?;
            return Ok(Launch::Refused { reply: ready, exit_code });
        }
        if ready.get("response_hex").and_then(Json::as_str) != Some(expected.as_str()) {
            return Err("the owner's handshake reply does not match the launch secret".into());
        }
        // The proof is per launch; keep only that it verified.
        ready["response_hex"] = Json::String("<verified>".into());
        owner.ready = ready;
        Ok(Launch::Ready(owner))
    }

    fn send(&mut self, message: &Json) -> Result<(), String> {
        let stdin = self.stdin.as_mut().ok_or("the owner's input is already closed")?;
        // The shell writes plain compact JSON; the owner must accept any valid encoding.
        let mut line = json::dumps(message, Dump::WIRE);
        line.push('\n');
        stdin
            .write_all(line.as_bytes())
            .and_then(|()| stdin.flush())
            .map_err(|error| format!("could not write to the owner: {error}"))
    }

    /// Send a request without waiting for its reply.
    pub fn request(&mut self, id: &str, method: &str, params: &Json) -> Result<(), String> {
        let mut request = JsonMap::new();
        request.insert("id".into(), id.into());
        request.insert("method".into(), method.into());
        request.insert("params".into(), params.clone());
        self.send(&Json::Object(request))
    }

    /// Wait for the reply to `id`. Replies to other requests are kept for their own waiters.
    pub fn reply(&mut self, id: &str, timeout: Duration) -> Result<Json, String> {
        self.reply_attached(id, timeout, None)
    }

    /// [`Owner::reply`], keeping `attachment`'s narration stream attached meanwhile.
    pub fn reply_attached(
        &mut self,
        id: &str,
        timeout: Duration,
        attachment: Option<&Attachment>,
    ) -> Result<Json, String> {
        if let Some(reply) = self.parked.remove(id) {
            return Ok(reply);
        }
        let deadline = Instant::now() + timeout;
        // The renderer's state: the granted generation, one request in flight, the next beat.
        let mut generation: Option<i64> = None;
        let mut in_flight: Option<String> = None;
        let mut next_beat = Instant::now();
        let mut sent = 0u64;
        loop {
            if let Some(attachment) =
                attachment.filter(|_| in_flight.is_none() && Instant::now() >= next_beat)
            {
                sent += 1;
                let beat = format!("{ATTACHMENT_ID_PREFIX}{id}-{sent}");
                let mut params = serde_json::json!({
                    "campaign_id": attachment.campaign_id,
                    "attempt_id": attachment.attempt_id,
                });
                if let Some(generation) = generation {
                    params["attachment_generation"] = generation.into();
                }
                self.request(&beat, "stream_heartbeat", &params)?;
                in_flight = Some(beat);
                next_beat = Instant::now() + HEARTBEAT_INTERVAL;
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(format!("no reply to {id} within {} s", timeout.as_secs()));
            }
            let wait = match attachment {
                Some(_) => deadline.min(next_beat.max(now + Duration::from_millis(50))) - now,
                None => deadline - now,
            };
            match self.lines.recv_timeout(wait) {
                Ok(Some(reply)) => match reply.get("id").and_then(Json::as_str) {
                    Some(found) if found == id => return Ok(reply),
                    Some(found) if in_flight.as_deref() == Some(found) => {
                        in_flight = None;
                        let granted = reply.pointer("/result/attachment_generation").and_then(Json::as_i64);
                        match (reply.get("ok") == Some(&Json::Bool(true)), granted, generation, attachment) {
                            (true, Some(granted), _, _) => generation = Some(granted),
                            // An established attachment's beat was refused: reclaim it during its
                            // disconnect grace, as the renderer does.
                            (false, _, Some(current), Some(attachment)) if !found.ends_with("-reconnect") => {
                                let reconnect = format!("{found}-reconnect");
                                let params = serde_json::json!({
                                    "campaign_id": attachment.campaign_id,
                                    "attempt_id": attachment.attempt_id,
                                    "acknowledged_sequence": 0,
                                    "attachment_generation": current,
                                });
                                self.request(&reconnect, "reconnect_stream", &params)?;
                                in_flight = Some(reconnect);
                            }
                            _ => {}
                        }
                    }
                    // A late reply to an attachment's request: the tool's own, never recorded.
                    Some(found) if found.starts_with(ATTACHMENT_ID_PREFIX) => {}
                    Some(found) => {
                        self.parked.insert(found.to_owned(), reply);
                    }
                    // A reply without an id belongs to whichever request was malformed; hand it
                    // to the current waiter, which is the request that caused it.
                    None => return Ok(reply),
                },
                Ok(None) => return Err(format!("the owner exited before answering {id}")),
                // The deadline is checked above; a beat may be due.
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => {
                    return Err(format!("the owner's output closed before answering {id}"))
                }
            }
        }
    }

    /// Close the owner's input and wait for it to exit. Returns its exit code.
    pub fn close(mut self, timeout: Duration) -> Result<Option<i32>, String> {
        drop(self.stdin.take());
        let deadline = Instant::now() + timeout;
        loop {
            match self.child.try_wait() {
                Ok(Some(status)) => return Ok(status.code()),
                Ok(None) if Instant::now() >= deadline => {
                    // Only this tool's own child; never another process.
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    return Err(format!(
                        "the owner did not exit within {} s and was stopped",
                        timeout.as_secs()
                    ));
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(error) => return Err(format!("could not wait for the owner: {error}")),
            }
        }
    }
}
