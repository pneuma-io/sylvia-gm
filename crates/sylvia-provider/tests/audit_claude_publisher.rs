//! Python test audit (lane 4): `test_claude_native_protocol.py::
//! test_publisher_check_accepts_anthropic_and_rejects_other_files`, ported (Windows only, as the
//! Python test is). The real code-signature check accepts a published Claude Code binary and
//! refuses a program signed by another publisher and an unsigned file.
//!
//! Like the Python test, it borrows a published binary only to read its signature
//! (`SYLVIA_TEST_CLAUDE_CODE`, else `~/.local/bin/claude.exe`) and passes without checking when
//! none is installed; nothing is copied, run or changed.
#![cfg(windows)]

use std::path::PathBuf;
use sylvia_provider::claude::install::verify_publisher;

fn published_binary() -> Option<PathBuf> {
    let chosen = std::env::var_os("SYLVIA_TEST_CLAUDE_CODE").map(PathBuf::from);
    let binary = chosen.or_else(|| {
        std::env::var_os("USERPROFILE")
            .map(|home| PathBuf::from(home).join(".local").join("bin").join("claude.exe"))
    })?;
    binary.is_file().then_some(binary)
}

#[test]
fn the_publisher_check_accepts_anthropic_and_rejects_other_files() {
    let Some(binary) = published_binary() else {
        eprintln!("skipped: no published Claude Code binary is available to read");
        return;
    };
    verify_publisher(&binary).expect("Anthropic's signature is accepted");
    let folder = std::env::temp_dir().join(format!("sylvia-audit-publisher-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let unsigned = folder.join("plain.exe");
    std::fs::write(&unsigned, b"not a signed program").unwrap();
    let other_publisher =
        PathBuf::from(std::env::var_os("SYSTEMROOT").unwrap()).join("System32").join("cmd.exe");
    for other in [other_publisher, unsigned] {
        let refused = verify_publisher(&other).unwrap_err();
        assert!(
            refused.message.contains("not signed by Anthropic"),
            "{}: {}",
            other.display(),
            refused.message
        );
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
