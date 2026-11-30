//! The `sylvia_gm.main` command line: product information and the explicit local browser
//! launch. Two programs run it: the `sylvia-gm` executable, and `sylvia-gm-owner --webui`, the
//! launch the README documents (Python's frozen owner ran `sylvia_gm.main` for `--webui`).
//!
//! The WebUI host starts `sylvia-gm-owner` from the running program's own folder, the Rust
//! counterpart of Python's `sys.executable -m sylvia_gm.interfaces.owner_process`; run from the
//! owner, that is the owner itself. `SYLVIA_GM_OWNER_EXECUTABLE` names another owner, as it does
//! for the desktop shell.

use crate::webui::{host, RemoteAccess};
use std::path::PathBuf;

const USAGE: &str = "usage: sylvia-gm [-h] [--version] [--webui] [--data-root DATA_ROOT] [--port PORT]
                 [--webui-remote-origin WEBUI_REMOTE_ORIGIN]
                 [--webui-access-key-file WEBUI_ACCESS_KEY_FILE]";

const HELP: &str = "
Use the installed Windows desktop or launch the WebUI with an explicit data root.
Campaign and provider authority remains in its supervised owner process.

options:
  -h, --help            show this help message and exit
  --version             show program's version number and exit
  --webui               Run the loopback browser UI
  --data-root DATA_ROOT
                        Explicit local Sylvia data directory
  --port PORT           Loopback port; 0 selects a free port
  --webui-remote-origin WEBUI_REMOTE_ORIGIN
                        Exact private Tailscale HTTPS origin
  --webui-access-key-file WEBUI_ACCESS_KEY_FILE
                        User-managed random access-key file for private HTTPS mode";

/// `parser.error(message)`: usage and the message on stderr, exit 2.
fn usage_error(message: &str) -> u8 {
    eprintln!("{USAGE}\nsylvia-gm: error: {message}");
    2
}

#[derive(Default)]
struct Arguments {
    webui: bool,
    data_root: Option<PathBuf>,
    port: i64,
    remote_origin: Option<String>,
    access_key_file: Option<PathBuf>,
}

enum Parsed {
    Run(Arguments),
    Exit(u8),
}

fn parse() -> Parsed {
    let mut arguments = Arguments::default();
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let (flag, inline) = match word.split_once('=') {
            Some((flag, value)) if flag.starts_with("--") => (flag.to_owned(), Some(value.to_owned())),
            _ => (word.clone(), None),
        };
        let mut value = |name: &str| -> Result<String, u8> {
            inline
                .clone()
                .or_else(|| words.next())
                .ok_or_else(|| usage_error(&format!("argument {name}: expected one argument")))
        };
        match flag.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}\n{HELP}");
                return Parsed::Exit(0);
            }
            "--version" => {
                println!("sylvia-gm {}", env!("CARGO_PKG_VERSION"));
                return Parsed::Exit(0);
            }
            "--webui" => arguments.webui = true,
            "--data-root" => match value("--data-root DATA_ROOT") {
                Ok(text) => arguments.data_root = Some(PathBuf::from(text)),
                Err(code) => return Parsed::Exit(code),
            },
            "--port" => match value("--port PORT") {
                Ok(text) => match text.trim().parse::<i64>() {
                    Ok(port) => arguments.port = port,
                    Err(_) => {
                        return Parsed::Exit(usage_error(&format!(
                            "argument --port: invalid int value: '{text}'"
                        )))
                    }
                },
                Err(code) => return Parsed::Exit(code),
            },
            "--webui-remote-origin" => match value("--webui-remote-origin WEBUI_REMOTE_ORIGIN") {
                Ok(text) => arguments.remote_origin = Some(text),
                Err(code) => return Parsed::Exit(code),
            },
            "--webui-access-key-file" => match value("--webui-access-key-file WEBUI_ACCESS_KEY_FILE") {
                Ok(text) => arguments.access_key_file = Some(PathBuf::from(text)),
                Err(code) => return Parsed::Exit(code),
            },
            other => return Parsed::Exit(usage_error(&format!("unrecognized arguments: {other}"))),
        }
    }
    Parsed::Run(arguments)
}

/// The owner to start: `SYLVIA_GM_OWNER_EXECUTABLE`, or `sylvia-gm-owner` beside this program.
fn owner_program() -> PathBuf {
    if let Some(program) = std::env::var_os("SYLVIA_GM_OWNER_EXECUTABLE").filter(|value| !value.is_empty()) {
        return PathBuf::from(program);
    }
    let name = format!("sylvia-gm-owner{}", std::env::consts::EXE_SUFFIX);
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join(&name)))
        .unwrap_or_else(|| name.into())
}

/// The frontend: `webui` in a packaged build's staged resources folder
/// ([`sylvia_base::resources`]) or beside the program, else the source checkout's
/// `src-tauri/frontend` (Python's `parents[3] / "src-tauri" / "frontend"`).
fn frontend() -> PathBuf {
    let staged = sylvia_base::resources::packaged_root().map(|root| root.join("webui"));
    let beside = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|folder| folder.join("webui")));
    [staged, beside]
        .into_iter()
        .flatten()
        .find(|folder| folder.join("app.html").is_file())
        .unwrap_or_else(unstaged_frontend)
}

#[cfg(debug_assertions)]
fn unstaged_frontend() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src-tauri/frontend")
}

/// A release build expects its staged frontend, and compiles in no build-machine path.
#[cfg(not(debug_assertions))]
fn unstaged_frontend() -> PathBuf {
    sylvia_base::resources::expected_root().join("webui")
}

/// Runs the command line with this process's arguments and returns its exit status.
pub fn run() -> u8 {
    let arguments = match parse() {
        Parsed::Run(arguments) => arguments,
        Parsed::Exit(code) => return code,
    };
    let remote_selected = arguments.remote_origin.is_some() || arguments.access_key_file.is_some();
    if remote_selected && !arguments.webui {
        return usage_error("Private HTTPS options require --webui");
    }
    if arguments.remote_origin.is_none() != arguments.access_key_file.is_none() {
        return usage_error("Private HTTPS requires both --webui-remote-origin and --webui-access-key-file");
    }
    if !arguments.webui {
        println!("{USAGE}\n{HELP}");
        return 0;
    }
    let Some(data_root) = arguments.data_root else {
        return usage_error("--webui requires --data-root; choose a dataset explicitly");
    };
    if !(0..=65535).contains(&arguments.port) {
        return usage_error("--port must be from 0 to 65535");
    }
    let remote = match (&arguments.remote_origin, &arguments.access_key_file) {
        (Some(origin), Some(key_file)) => match RemoteAccess::from_file(origin, key_file) {
            Ok(remote) => Some(remote),
            Err(error) => {
                eprintln!("WebUI could not start: {error}");
                return 1;
            }
        },
        _ => None,
    };
    let runtime =
        tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("the WebUI runtime starts");
    let port = u16::try_from(arguments.port).expect("checked above");
    match runtime.block_on(host::serve(&data_root, port, remote, owner_program(), frontend())) {
        Ok(()) => 0,
        Err(error) => {
            eprintln!("WebUI could not start: {error}");
            1
        }
    }
}
