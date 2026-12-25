//! A scripted owner for WebUI host sessions: the owner end of the pipe misbehaving on purpose.
//!
//! The WebUI host starts `SYLVIA_GM_OWNER_EXECUTABLE` as its owner. A session with
//! `scripted_owner` rules points that at this program, which then runs as the owner instead of
//! the comparison tool (`SYLVIA_COMPARE_SCRIPTED_OWNER` names the rules file). It answers the
//! launch handshake as a real owner does, then each request by the first rule naming its method:
//!
//! - `{"method": m, "do": "answer", "result": {...}}` (the default, with `{}`): an ordinary reply.
//! - `"do": "eof"`: read the request, then end without a reply (exit code 0): a save that may or
//!   may not have been applied.
//! - `"do": "exit", "code": n`: end without a reply, with exit code `n`.
//! - `"do": "refuse", "error": {...}`: an ordinary refusal with that error.
//! - `"do": "no_id"`: reply `{"id": null, "ok": false}`, then carry on.
//! - `"do": "hang"`: never reply to this request; carry on with the next.
//!
//! After an answer or a refusal, `"then_exit": n` ends the owner with exit code `n`, and
//! `"then_hang": true` stops reading and does not exit while the session runs. It leaves after
//! `HANG_SECONDS`, so that nothing stays behind when the session ends its host.
//!
//! A rule with `"times": n` applies to the first `n` requests for its method only. Unmatched
//! `shutdown` replies `{"status": "closed"}` and ends with exit code 0. Every request line is
//! appended to the log file (`SYLVIA_COMPARE_SCRIPTED_OWNER_LOG`), so a session can count what
//! the host actually sent. These sessions run with `browse` only: they have no recording.
//!
//! This lives in the comparison tool, which never ships.

use hmac::{Hmac, Mac};
use serde_json::{json, Value as Json};
use sha2::Sha256;
use std::io::{BufRead, Write};
use std::path::Path;
use std::process::ExitCode;

/// The rules file's variable; when set, `sylvia-compare` runs as this owner.
pub(crate) const RULES_VARIABLE: &str = "SYLVIA_COMPARE_SCRIPTED_OWNER";
/// Where every request line is appended.
pub(crate) const LOG_VARIABLE: &str = "SYLVIA_COMPARE_SCRIPTED_OWNER_LOG";

/// Longer than any session with a `then_hang` rule.
const HANG_SECONDS: u64 = 120;

/// Run as the owner. Returns the exit code the rules call for.
pub(crate) fn serve(rules_path: &Path) -> ExitCode {
    let rules: Vec<Json> = match std::fs::read_to_string(rules_path)
        .ok()
        .and_then(|text| serde_json::from_str::<Json>(&text).ok())
        .and_then(|value| value.get("rules").and_then(Json::as_array).cloned())
    {
        Some(rules) => rules,
        None => {
            eprintln!("scripted owner: no rules in {}", rules_path.display());
            return ExitCode::from(2);
        }
    };
    let log = std::env::var_os(LOG_VARIABLE).map(std::path::PathBuf::from);
    let mut used = vec![0u64; rules.len()];
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let mut stdout = std::io::stdout();
    let mut write =
        |value: &Json| -> bool { writeln!(stdout, "{value}").and_then(|()| stdout.flush()).is_ok() };

    // The launch envelope: prove the secret as the real owner does.
    let Some(Ok(first)) = lines.next() else { return ExitCode::from(2) };
    let Ok(envelope) = serde_json::from_str::<Json>(&first) else { return ExitCode::from(2) };
    let secret = envelope["secret_hex"].as_str().and_then(|text| hex::decode(text).ok()).unwrap_or_default();
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret).expect("HMAC accepts any key length");
    mac.update(crate::owner::HANDSHAKE_TRANSCRIPT);
    let response = hex::encode(mac.finalize().into_bytes());
    if !write(&json!({"ok": true, "type": "ready", "response_hex": response})) {
        return ExitCode::from(2);
    }

    for line in lines {
        let Ok(line) = line else { break };
        if let Some(log) = &log {
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log) {
                let _ = writeln!(file, "{line}");
            }
        }
        let request: Json = serde_json::from_str(&line).unwrap_or(Json::Null);
        let method = request["method"].as_str().unwrap_or_default().to_owned();
        let id = request.get("id").cloned().unwrap_or(Json::Null);
        let rule = rules.iter().enumerate().find(|(index, rule)| {
            rule["method"].as_str() == Some(method.as_str())
                && rule["times"].as_u64().is_none_or(|times| used[*index] < times)
        });
        let action = match rule {
            Some((index, rule)) => {
                used[index] += 1;
                rule.clone()
            }
            None if method == "shutdown" => {
                write(&json!({"id": id, "ok": true, "result": {"status": "closed"}}));
                return ExitCode::SUCCESS;
            }
            None => json!({"do": "answer"}),
        };
        match action["do"].as_str().unwrap_or("answer") {
            "eof" => return ExitCode::SUCCESS,
            "exit" => {
                let code = action["code"].as_u64().and_then(|code| u8::try_from(code).ok()).unwrap_or(1);
                return ExitCode::from(code);
            }
            "no_id" => {
                write(&json!({"id": null, "ok": false}));
            }
            "hang" => {}
            "refuse" => {
                if !write(&json!({"id": id, "ok": false, "error": action["error"]})) {
                    return ExitCode::from(2);
                }
            }
            _ => {
                let result = action.get("result").cloned().unwrap_or_else(|| json!({}));
                if !write(&json!({"id": id, "ok": true, "result": result})) {
                    return ExitCode::from(2);
                }
            }
        }
        if let Some(code) = action["then_exit"].as_u64() {
            return ExitCode::from(u8::try_from(code).unwrap_or(1));
        }
        if action["then_hang"] == true {
            std::thread::sleep(std::time::Duration::from_secs(HANG_SECONDS));
            return ExitCode::SUCCESS;
        }
    }
    ExitCode::SUCCESS
}
