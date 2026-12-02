//! A scripted owner for the desktop's owner-shutdown tests (`src/owner_shutdown_tests.rs`): it
//! answers the launch handshake like the real owner, then misbehaves in one of the ways the
//! tests need: an acknowledged shutdown with slow clean-up, a reply pipe that closes while the
//! process keeps running, a refused or unanswered shutdown, a reply without an id. Test tooling
//! only; `cargo test` builds it beside the test binaries, and nothing ships it.
//!
//!     owner_fixture <mode> <delay seconds> <exit code> <marker file> <release file>
//!
//! After its replies it closes its standard output (unless the mode keeps the pipe open), waits
//! for the release file to appear (stuck modes) or for the delay, writes "cleanup finished" to
//! the marker file and exits with the exit code.

use hmac::{Hmac, Mac};
use serde_json::{json, Value};
use sha2::Sha256;
use std::io::{BufRead, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

const HANDSHAKE_TRANSCRIPT: &[u8] = b"sylvia-gm-f6-local-owner-handshake-v1";

fn read(lines: &mut impl Iterator<Item = std::io::Result<String>>) -> Value {
    let line = lines.next().expect("a request line").expect("a readable request line");
    serde_json::from_str(&line).expect("a JSON request")
}

fn send(value: Value) {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{value}").expect("the reply pipe is open");
    out.flush().expect("the reply pipe is open");
}

/// Close this process's reply pipe while it keeps running.
fn close_stdout() {
    let _ = std::io::stdout().flush();
    #[cfg(windows)]
    {
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        // SAFETY: the standard output handle is this process's own; nothing writes to it again.
        drop(unsafe { OwnedHandle::from_raw_handle(std::io::stdout().as_raw_handle()) });
    }
    #[cfg(unix)]
    {
        use std::os::fd::{FromRawFd, OwnedFd};
        // SAFETY: descriptor 1 is this process's own; nothing writes to it again.
        drop(unsafe { OwnedFd::from_raw_fd(1) });
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [mode, delay, code, marker, release] = &arguments[..] else {
        eprintln!("usage: owner_fixture <mode> <delay> <code> <marker> <release>");
        std::process::exit(2);
    };
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    let launch = read(&mut lines);
    let secret = hex::decode(launch["secret_hex"].as_str().expect("a launch secret")).expect("hex");
    let mut mac = Hmac::<Sha256>::new_from_slice(&secret).expect("any key length");
    mac.update(HANDSHAKE_TRANSCRIPT);
    send(json!({"type": "ready", "ok": true, "response_hex": hex::encode(mac.finalize().into_bytes())}));
    if mode == "missing_id" {
        // A test that never sends its requests must not leave this process behind.
        let done = Arc::new(AtomicBool::new(false));
        let watched = Arc::clone(&done);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(10));
            if !watched.load(Ordering::Acquire) {
                std::process::exit(2);
            }
        });
        let request = read(&mut lines);
        assert_eq!(request["method"], "campaign_index");
        send(json!({"id": null, "ok": false, "error": {"code": "invalid_owner_request"}}));
        let request = read(&mut lines);
        assert_eq!(request["method"], "campaign_index");
        send(json!({"id": request["id"], "ok": true, "result": []}));
        done.store(true, Ordering::Release);
    }
    if mode != "eof" && mode != "eof_stuck" {
        let request = read(&mut lines);
        assert_eq!(request["method"], "shutdown");
        if mode == "reject" || mode == "reject_once" {
            send(json!({"id": request["id"], "ok": false,
                "error": {"code": "shutdown_refused", "message": "fixture remains alive"}}));
            if mode == "reject_once" {
                let request = read(&mut lines);
                assert_eq!(request["method"], "shutdown");
                send(json!({"id": request["id"], "ok": true, "result": {"status": "closed"}}));
            }
        } else if mode != "no_ack" {
            send(json!({"id": request["id"], "ok": true, "result": {"status": "closed"}}));
        }
    }
    if mode != "reject" && mode != "no_ack" {
        close_stdout();
    }
    if ["reject", "no_ack", "ack_stuck", "eof_stuck"].contains(&mode.as_str()) {
        while !Path::new(release).exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
    } else {
        std::thread::sleep(Duration::from_secs_f64(delay.parse().expect("a delay in seconds")));
    }
    std::fs::write(marker, "cleanup finished").expect("the marker file is writable");
    std::process::exit(code.parse().expect("an exit code"));
}
