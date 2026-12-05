//! #658: the built owner, launched with its data folder on a drive the store refuses, replies
//! `startup_refused` with the kind of drive instead of exiting without a word, and records that
//! kind in its diagnostics instead of `internal_error`. Linux's `/dev/shm` is tmpfs, the one
//! refused kind every test machine has; the other kinds are unit tests in `startup_refusal`.
#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};

fn launch(data: &std::path::Path) -> (Value, Option<i32>) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the owner starts");
    let mut stdin = child.stdin.take().unwrap();
    let envelope = json!({
        "type": "launch", "secret_hex": "00".repeat(32),
        "database_path": data.join("authority.sqlite3"), "owner_id": "startup-refusal-test",
    });
    stdin.write_all(format!("{envelope}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    drop(stdin);
    let status = child.wait().unwrap();
    (serde_json::from_str(&first).unwrap_or(Value::Null), status.code())
}

#[test]
fn a_data_folder_in_memory_only_storage_is_refused_by_name() {
    let shm = std::path::Path::new("/dev/shm");
    if sylvia_store::safe_file::volume_filesystem_type(&shm.join("probe")).as_deref() != Some("tmpfs") {
        eprintln!("/dev/shm is not tmpfs here; nothing to check");
        return;
    }
    let data = shm.join(format!("sylvia-startup-refusal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    std::fs::create_dir_all(&data).unwrap();
    let (reply, code) = launch(&data);
    assert_eq!(reply["type"], "startup_refused", "{reply}");
    assert_eq!(reply["ok"], false);
    assert_eq!(reply["error"]["code"], "data_folder_memory");
    assert_eq!(reply["error"]["filesystem"], "tmpfs");
    assert_eq!(code, Some(2), "the owner still ends as a failed start");
    let diagnostics =
        std::fs::read_to_string(data.join("diagnostics").join("runtime.jsonl")).unwrap_or_default();
    assert!(diagnostics.contains(r#""error_code":"data_folder_memory""#), "{diagnostics}");
    assert!(!diagnostics.contains(r#""error_code":"internal_error""#), "{diagnostics}");
    let _ = std::fs::remove_dir_all(&data);
}
