//! What a launch does about Builder repairs (`docs/design/campaign-repair.md` section 4): a
//! repair check a crash cut short leaves its disposable store under `.repair-checks`, and the
//! owner clears it before it reports `ready`.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn launch_clears_the_scratch_of_a_repair_check_a_crash_cut_short() {
    let root = std::env::temp_dir().join(format!("sylvia-owner-repair-startup-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let database = root.join("authority.sqlite3");
    let mut bytes = Vec::new();
    let seed =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-app/tests/vectors/purge/seed.sqlite3.gz");
    GzDecoder::new(std::fs::File::open(seed).unwrap()).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();
    let stale = sylvia_app::campaign_repair_sessions::check_scratch(&root, "repair-cut-short", "chat");
    std::fs::create_dir_all(&stale).unwrap();
    std::fs::write(stale.join("authority.sqlite3"), b"left by a crash").unwrap();

    let mut child = Command::new(env!("CARGO_BIN_EXE_sylvia-gm-owner"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("the owner starts");
    let mut stdin = child.stdin.take().unwrap();
    let envelope = json!({
        "type": "launch", "secret_hex": "00".repeat(32),
        "database_path": database, "owner_id": "repair-startup-test",
    });
    stdin.write_all(format!("{envelope}\n").as_bytes()).unwrap();
    stdin.flush().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    stdout.read_line(&mut first).unwrap();
    let cleared = !stale.exists();
    drop(stdin);
    let _ = child.wait();
    let _ = std::fs::remove_dir_all(&root);
    assert!(first.contains(r#""type":"ready""#), "the owner reaches ready: {first}");
    assert!(cleared, "the stale check scratch is gone by ready");
}
