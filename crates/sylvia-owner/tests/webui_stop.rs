//! Stop in the browser version: the real `sylvia-gm --webui` host over an owner that takes as long to
//! close as the test wants, refuses, or ends badly. `SYLVIA_GM_OWNER_EXECUTABLE` names this test
//! binary, which then runs as that owner. (`harness = false`: the owner must answer before a test
//! harness reads its arguments.)

use serde_json::{json, Value as J};
use std::io::{BufRead, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// The folder an owner and its test share; set only for the owner.
const FOLDER: &str = "SYLVIA_WEBUI_STOP_FOLDER";

/// The owner side: the launch handshake, then `shutdown`. While `refuse` exists it refuses; otherwise
/// it says yes and then goes on "saving" until `end` names its exit code.
fn owner(folder: &Path) {
    let mut lines = std::io::stdin().lock().lines();
    let mut stdout = std::io::stdout();
    let mut send = |value: J| {
        writeln!(stdout, "{value}").unwrap();
        stdout.flush().unwrap();
    };
    let launch: J = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let response =
        sylvia_store::launch::derive_owner_response(launch["secret_hex"].as_str().unwrap()).unwrap();
    send(json!({"type": "ready", "ok": true, "response_hex": response}));
    for line in lines {
        let request: J = serde_json::from_str(&line.unwrap()).unwrap();
        let mut asked =
            std::fs::OpenOptions::new().create(true).append(true).open(folder.join("asked")).unwrap();
        writeln!(asked, "{}", request["method"]).unwrap();
        if folder.join("refuse").exists() {
            let error = json!({"code": "command_rejected", "message": "Not yet."});
            send(json!({"id": request["id"], "ok": false, "error": error}));
            continue;
        }
        send(json!({"id": request["id"], "ok": true, "result": {"status": "closed"}}));
        break;
    }
    let code = loop {
        match std::fs::read_to_string(folder.join("end")) {
            Ok(code) => break code.parse().unwrap(),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    std::process::exit(code);
}

/// A running host and the page's sign-in to it.
struct Host {
    folder: PathBuf,
    child: Child,
    port: u16,
    cookie: String,
}

impl Host {
    fn start(name: &str) -> Self {
        let folder = std::env::temp_dir().join(format!("sylvia-webui-stop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(folder.join("data")).unwrap();
        let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm"))
            .args(["--webui", "--port", "0", "--data-root"])
            .arg(folder.join("data"))
            .env("SYLVIA_GM_OWNER_EXECUTABLE", std::env::current_exe().unwrap())
            .env(FOLDER, &folder)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(std::fs::File::create(folder.join("errors")).unwrap())
            .spawn()
            .unwrap();
        let mut said = std::io::BufReader::new(child.stdout.take().unwrap()).lines();
        let port = loop {
            let line = said.next().expect("the host announces its address").unwrap();
            if let Some(rest) = line.strip_prefix("Sylvia WebUI ready: http://127.0.0.1:") {
                break rest.split('/').next().unwrap().parse().unwrap();
            }
        };
        std::thread::spawn(move || said.for_each(drop));
        let mut host = Self { folder, child, port, cookie: String::new() };
        let page = host.send(
            "GET /app.html",
            "Sec-Fetch-Site: none\r\nSec-Fetch-Mode: navigate\r\nSec-Fetch-Dest: document\r\n",
        );
        let cookie = page.lines().find(|line| line.to_lowercase().starts_with("set-cookie:"));
        let cookie = cookie.expect("the page signs in").split_once(':').unwrap().1;
        host.cookie = cookie.split(';').next().unwrap().trim().to_owned();
        host
    }

    fn send(&self, request: &str, headers: &str) -> String {
        let mut stream = std::net::TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(120))).unwrap();
        let port = self.port;
        write!(stream, "{request} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{headers}Connection: close\r\n\r\n")
            .unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        String::from_utf8_lossy(&answer).into_owned()
    }

    /// One press of Stop, or the page asking again: the answer's body.
    fn stop(&self) -> J {
        let (port, cookie) = (self.port, &self.cookie);
        let answer = self.send(
            "POST /api/stop",
            &format!(
                "Origin: http://127.0.0.1:{port}\r\nX-Sylvia-WebUI: 1\r\nCookie: {cookie}\r\nContent-Length: 0\r\n"
            ),
        );
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1).unwrap_or_else(|_| panic!("{answer}"))
    }

    /// The owner has finished saving, and leaves with `code`.
    fn owner_ends(&self, code: i32) {
        let written = self.folder.join("end.new");
        std::fs::write(&written, code.to_string()).unwrap();
        std::fs::rename(written, self.folder.join("end")).unwrap();
    }

    /// The host ends by itself: its exit code, what it said about it, and how often the owner was asked
    /// to close.
    fn ended(mut self) -> (i32, String, usize) {
        let deadline = Instant::now() + Duration::from_secs(120);
        let code = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status.code().unwrap();
            }
            assert!(Instant::now() < deadline, "the host is still running with its owner gone");
            std::thread::sleep(Duration::from_millis(20));
        };
        let errors = std::fs::read_to_string(self.folder.join("errors")).unwrap();
        let asked = std::fs::read_to_string(self.folder.join("asked")).unwrap().lines().count();
        (code, errors.trim().to_owned(), asked)
    }

    /// Ctrl+C in the terminal the host runs in.
    #[cfg(unix)]
    fn interrupt(&self) {
        let sent = Command::new("kill").args(["-INT", &self.child.id().to_string()]).status().unwrap();
        assert!(sent.success());
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn answered(result: J) -> J {
    json!({"ok": true, "result": result})
}

const BADLY: &str =
    "Sylvia owner did not close cleanly (exit 23). Saved work is retained; launch again to inspect it.";

/// A save that outlasts one ask, and then another, is waited for and never ended. Every ask joins the
/// same close, and the host ends with its owner.
fn a_long_save_is_waited_for() {
    let host = Host::start("long");
    assert_eq!(host.stop(), answered(json!({"status": "closing"})));
    assert_eq!(host.stop(), answered(json!({"status": "closing"})));
    host.owner_ends(0);
    assert_eq!(host.stop(), answered(json!({"status": "closed"})));
    assert_eq!(host.ended(), (0, String::new(), 1));
}

/// The owner ends badly: the page is told so, and the host doesn't stay behind.
fn a_bad_close_is_told_and_ends_the_host() {
    let host = Host::start("badly");
    host.owner_ends(23);
    assert_eq!(host.stop(), answered(json!({"status": "closed", "clean": false, "message": BADLY})));
    assert_eq!(host.ended(), (1, BADLY.to_owned(), 1));
}

/// An owner that refuses is still running, so Stop can be pressed again.
fn a_refused_stop_can_be_tried_again() {
    let host = Host::start("refused");
    std::fs::write(host.folder.join("refuse"), "").unwrap();
    let refused = json!({"ok": false, "error": {"code": "command_rejected", "message": "Not yet."}});
    assert_eq!(host.stop(), refused);
    std::fs::remove_file(host.folder.join("refuse")).unwrap();
    host.owner_ends(0);
    assert_eq!(host.stop(), answered(json!({"status": "closed"})));
    assert_eq!(host.ended(), (0, String::new(), 2));
}

/// The page asked once and went away: nothing is left running when the save is done.
fn a_page_that_left_leaves_nothing_running() {
    let host = Host::start("left");
    assert_eq!(host.stop(), answered(json!({"status": "closing"})));
    host.owner_ends(0);
    assert_eq!(host.ended(), (0, String::new(), 1));
}

/// Ctrl+C waits for the save as Stop does; a second one ends the owner at once and says so.
#[cfg(unix)]
fn ctrl_c_waits_and_a_second_one_does_not() {
    let host = Host::start("ctrl-c");
    host.interrupt();
    host.owner_ends(0);
    assert_eq!(host.ended(), (0, String::new(), 1));

    let host = Host::start("ctrl-c-twice");
    host.interrupt();
    while !host.folder.join("asked").exists() {
        std::thread::sleep(Duration::from_millis(20));
    }
    host.interrupt();
    let (code, said, asked) = host.ended();
    assert_eq!((code, asked), (1, 1));
    assert!(said.contains("was ended before it had finished"), "{said}");
}

fn main() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        return owner(Path::new(&folder));
    }
    let tests: &[(&str, fn())] = &[
        ("a_long_save_is_waited_for", a_long_save_is_waited_for),
        ("a_bad_close_is_told_and_ends_the_host", a_bad_close_is_told_and_ends_the_host),
        ("a_refused_stop_can_be_tried_again", a_refused_stop_can_be_tried_again),
        ("a_page_that_left_leaves_nothing_running", a_page_that_left_leaves_nothing_running),
        #[cfg(unix)]
        ("ctrl_c_waits_and_a_second_one_does_not", ctrl_c_waits_and_a_second_one_does_not),
    ];
    let running: Vec<_> = tests.iter().map(|(name, test)| (name, std::thread::spawn(*test))).collect();
    let mut failed = false;
    for (name, test) in running {
        let passed = test.join().is_ok();
        println!("test {name} ... {}", if passed { "ok" } else { "FAILED" });
        failed |= !passed;
    }
    assert!(!failed, "a Stop test failed");
}
