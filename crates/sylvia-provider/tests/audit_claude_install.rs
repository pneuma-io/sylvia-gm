//! Python test audit (lane 4): `test_claude_install.py`'s situations beyond lane 5's
//! `install_vectors.rs`, ported:
//!
//! - every published build the Python test names, from machine, platform and C library;
//! - the setup states move only along Python's table;
//! - the status during a download, then a cancel that stops it and leaves nothing installed;
//! - the release list's signature checked by the real `gpgv` against the test's throwaway key and
//!   signatures (`tests/fixtures/claude-release-signing`), and refused without `gpgv`.
//!
//! No real download, key or account is used: the transport is scripted and the signing fixture is
//! the repository's test key.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use sylvia_base::{Json, JsonMap};
use sylvia_provider::claude::install::{
    release_platform_for, verify_manifest, ClaudeInstaller, InstallState, InstallSystem, RELEASES,
    SIGNING_KEY,
};
use sylvia_provider::claude::process::MINIMUM_VERSION_TEXT;
use sylvia_provider::http::{Piece, ScriptedReply, ScriptedTransport};

#[test]
fn each_computer_gets_its_own_published_build() {
    // `(machine, windows, linux, musl)`, as `test_each_computer_gets_its_own_published_build`.
    for (machine, windows, musl, build) in [
        ("AMD64", true, false, "win32-x64"),
        ("ARM64", true, false, "win32-arm64"),
        ("x86_64", false, false, "linux-x64"),
        ("aarch64", false, false, "linux-arm64"),
        ("x86_64", false, true, "linux-x64-musl"),
    ] {
        assert_eq!(
            release_platform_for(machine, windows, !windows, musl).unwrap(),
            build,
            "{machine} {musl}"
        );
    }
}

#[test]
fn setup_states_only_move_along_pythons_table() {
    use InstallState::*;
    let python: [(InstallState, &[InstallState]); 6] = [
        (Idle, &[Checking]),
        (Checking, &[Downloading, Failed, Ready, Idle]),
        (Downloading, &[Verifying, Failed, Idle]),
        (Verifying, &[Failed, Ready]),
        (Ready, &[Checking]),
        (Failed, &[Checking]),
    ];
    for (state, moves) in python {
        let ours: BTreeSet<&str> = state.moves().iter().map(|next| next.as_str()).collect();
        let theirs: BTreeSet<&str> = moves.iter().map(|next| next.as_str()).collect();
        assert_eq!(ours, theirs, "{}", state.as_str());
    }
    assert!(!Idle.moves().contains(&Ready), "idle cannot jump to ready");
}

fn home(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-audit-install-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn wait_for(installer: &ClaudeInstaller, state: &str) -> JsonMap {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let progress = installer.progress();
        if progress["state"] == state {
            return progress;
        }
        assert!(Instant::now() < deadline, "never {state}: {progress:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `test_status_reports_a_download_and_cancel_stops_it`: the body arrives only after a pause, so
/// the status is read while the download waits, then the setup is cancelled.
#[test]
fn the_status_reports_a_download_and_cancel_stops_it() {
    use sha2::Digest;
    let home = home("cancel");
    let build = if cfg!(windows) { "win32-x64" } else { "linux-x64" };
    let executable = sylvia_provider::claude::process::executable_name();
    let body = format!("claude-version:{MINIMUM_VERSION_TEXT}").into_bytes();
    let manifest = serde_json::json!({"version": MINIMUM_VERSION_TEXT, "platforms": {build: {
        "binary": executable, "checksum": hex::encode(sha2::Sha256::digest(&body)), "size": body.len()}}});
    let ok = |bytes: Vec<u8>| ScriptedReply::Respond {
        status: 200,
        headers: Vec::new(),
        pieces: vec![Piece::Bytes(bytes)],
    };
    let mut replies =
        vec![ok(format!("{MINIMUM_VERSION_TEXT}\n").into_bytes()), ok(manifest.to_string().into_bytes())];
    if cfg!(not(windows)) {
        replies.push(ok(b"signature-bytes".to_vec()));
        replies.push(ok(b"key-bytes".to_vec()));
    }
    replies.push(ScriptedReply::Respond {
        status: 200,
        headers: Vec::new(),
        pieces: vec![Piece::Delay(Duration::from_millis(500)), Piece::Bytes(body.clone())],
    });
    let transport = ScriptedTransport::new(replies);
    let mut system =
        InstallSystem::new(Arc::new(transport.clone()), Arc::new(|_: &Path| Ok(10 * 1024 * 1024 * 1024)));
    system.release_platform = Arc::new(move || Ok(build.to_owned()));
    system.verify_manifest = Arc::new(|_: &[u8], _: &[u8], _: &[u8]| Ok(()));
    system.verify_publisher = Arc::new(|_: &Path| Ok(()));
    let installer = ClaudeInstaller::new(&home, system);
    installer.start().unwrap();
    let seen = wait_for(&installer, "downloading");
    let mut expected = JsonMap::new();
    expected.insert("state".into(), Json::from("downloading"));
    expected.insert("version".into(), Json::from(MINIMUM_VERSION_TEXT));
    expected.insert("received".into(), Json::from(0));
    expected.insert("total".into(), Json::from(body.len()));
    expected.insert("message".into(), Json::Null);
    assert_eq!(seen, expected);
    installer.cancel();
    wait_for(&installer, "idle");
    // Python's `_finish` reports idle before its `finally` removes the partial download, as the
    // port does; wait for that clean-up rather than racing it.
    let install = home.join("install");
    let listing = || -> Vec<_> {
        std::fs::read_dir(&install)
            .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
            .unwrap_or_default()
    };
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while !listing().is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = listing();
    assert!(left.is_empty(), "nothing installed: {left:?}");
    // Only the published addresses: the release folder and, on Linux, the signing key.
    assert!(transport
        .requests()
        .iter()
        .all(|request| request.url.starts_with(RELEASES) || request.url == SIGNING_KEY));
    std::fs::remove_dir_all(&home).unwrap();
}

fn signing(name: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/claude-release-signing").join(name),
    )
    .unwrap()
}

/// `test_the_release_list_signature_is_checked_with_gpgv` (the pinned key is Anthropic's, so the
/// throwaway key's good signature is refused, and so is every altered list, signature or key), then
/// `test_without_gpgv_the_release_list_cannot_be_checked_and_nothing_is_installed`. One test, as
/// the second empties `PATH` for this process.
#[test]
fn the_release_list_signature_is_checked_with_gpgv() {
    let (manifest, key, good, other) = (
        signing("manifest.json"),
        signing("release-key.asc"),
        signing("manifest.json.sig"),
        signing("manifest.json.other.sig"),
    );
    let refused = |listing: &[u8], signature: &[u8], key: &[u8]| {
        verify_manifest(listing, signature, key).unwrap_err().message
    };
    let first = refused(&manifest, &good, &key);
    if first.contains("needs gpgv") {
        eprintln!("skipped the gpgv half: no gpgv on PATH");
    } else {
        assert!(first.contains("not signed by Anthropic"), "{first}");
        let altered = String::from_utf8(manifest.clone()).unwrap().replace("9.9.9", "9.9.8").into_bytes();
        for (listing, signature, key) in [
            (altered.as_slice(), good.as_slice(), key.as_slice()),
            (&manifest, &other, &key),
            (
                &manifest,
                b"-----BEGIN PGP SIGNATURE-----\n\nAAAA\n-----END PGP SIGNATURE-----\n".as_slice(),
                &key,
            ),
            (&manifest, &good, b"not a key".as_slice()),
            (&manifest, &good, &good),
        ] {
            let message = refused(listing, signature, key);
            assert!(message.contains("not signed by Anthropic"), "{message}");
        }
    }
    let path = std::env::var_os("PATH");
    std::env::set_var("PATH", "");
    let message = refused(b"{}", b"signature", b"key");
    if let Some(path) = path {
        std::env::set_var("PATH", path);
    }
    assert!(message.contains("needs gpgv"), "{message}");
}
