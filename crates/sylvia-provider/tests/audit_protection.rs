//! Python test audit (lane 4): `test_protected_provider_settings.py`'s platform-independent
//! situations, ported. Every key and header is a disposable value made here; protection is a
//! reversible stand-in seal (or one that fails or must never be called), and every settings file
//! lives in a folder this test creates and removes. No real settings file or credential is read.
//!
//! - a foreign protection kind is refused before anything is unsealed;
//! - a relabelled, re-versioned or corrupted envelope is unavailable;
//! - the user-facing messages are the platform's own;
//! - a migration whose protection fails part-way leaves the original file byte for byte, with no
//!   temporary file, and a later one completes once and is idempotent;
//! - (Windows) a settings write whose final replace fails keeps the previous file and leaves no
//!   temporary file, and the next write succeeds.

use std::path::{Path, PathBuf};
use sylvia_base::pybase64;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::{
    protect_credentials, unprotect_credentials, Seal, PROTECTION, UNAVAILABLE_MESSAGE, VERIFY_FAILED,
};
use sylvia_provider::config::user_settings::{read_user_settings, MIGRATION_RETRY};
use sylvia_provider::config::{ConfigFailure, Data};

/// A reversible stand-in seal: `FAKE` and the bytes reversed.
struct FakeSeal;

impl Seal for FakeSeal {
    fn seal(&self, value: &[u8], decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        if decrypt {
            let Some(rest) = value.strip_prefix(b"FAKE") else {
                return Err(ConfigFailure::Config(UNAVAILABLE_MESSAGE.into()));
            };
            Ok(rest.iter().rev().copied().collect())
        } else {
            let mut out = b"FAKE".to_vec();
            out.extend(value.iter().rev());
            Ok(out)
        }
    }
}

/// Python's `never_unseal`: a foreign envelope must be refused before unsealing.
struct NeverUnseal;

impl Seal for NeverUnseal {
    fn seal(&self, _value: &[u8], _decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        panic!("A foreign envelope must be refused before unsealing")
    }
}

/// Python's `fail_second`: protecting the second provider's secret fails.
struct FailSecond;

impl Seal for FailSecond {
    fn seal(&self, value: &[u8], decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        if !decrypt && value.windows(16).any(|window| window == b"synthetic-second") {
            return Err(ConfigFailure::Config("Synthetic protection failure".into()));
        }
        FakeSeal.seal(value, decrypt)
    }
}

const FOREIGN: &str = if cfg!(target_os = "linux") { "windows-dpapi-user" } else { "linux-user-key-file" };

fn envelope(version: i64, protection: &str, data: &str) -> Data {
    Data::Dict(vec![
        (Data::Str("version".into()), Data::Int(version)),
        (Data::Str("protection".into()), Data::Str(protection.into())),
        (Data::Str("data".into()), Data::Str(data.into())),
    ])
}

fn folder(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("sylvia-audit-protection-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn temporaries(folder: &Path) -> Vec<String> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("provider-settings-"))
        .collect()
}

fn unavailable(result: Result<(String, Vec<(String, String)>), ConfigFailure>) {
    assert_eq!(result.unwrap_err().to_string(), UNAVAILABLE_MESSAGE);
}

#[test]
fn a_foreign_protection_kind_is_unavailable_without_unsealing() {
    let data = pybase64::b64encode(&(0u8..48).collect::<Vec<_>>());
    unavailable(unprotect_credentials(
        &NeverUnseal,
        &envelope(1, FOREIGN, &data),
        true,
        &Environment::default(),
    ));
}

#[test]
fn a_relabelled_reversioned_or_corrupted_envelope_is_unavailable() {
    let env = Environment::default();
    let sealed =
        protect_credentials(&FakeSeal, "synthetic-key", &[("X-Private".into(), "synthetic-header".into())])
            .unwrap();
    let data = sealed.get_str("data").unwrap().as_str().unwrap().to_owned();
    assert_eq!(
        unprotect_credentials(&FakeSeal, &sealed, true, &env).unwrap(),
        ("synthetic-key".to_owned(), vec![("X-Private".to_owned(), "synthetic-header".to_owned())])
    );
    unavailable(unprotect_credentials(&NeverUnseal, &envelope(1, FOREIGN, &data), true, &env));
    unavailable(unprotect_credentials(&NeverUnseal, &envelope(999, PROTECTION, &data), true, &env));
    unavailable(unprotect_credentials(&FakeSeal, &envelope(1, PROTECTION, "AAAA"), true, &env));
}

#[test]
fn the_user_facing_messages_match_the_platform() {
    if cfg!(target_os = "linux") {
        assert_eq!(
            UNAVAILABLE_MESSAGE,
            "This computer could not unlock this connection's saved credentials. \
             Re-enter its API key and private headers, or remove the connection."
        );
        assert!(!MIGRATION_RETRY.contains("Windows"));
        assert!(!VERIFY_FAILED.contains("Windows"));
    } else {
        assert_eq!(
            UNAVAILABLE_MESSAGE,
            "Windows could not unlock this connection's saved credentials. \
             Re-enter its API key and private headers, or remove the connection."
        );
        assert_eq!(MIGRATION_RETRY, "retry after Windows protection and settings-file access are available.");
        assert_eq!(VERIFY_FAILED, "Windows credential protection could not be verified");
    }
}

#[test]
fn a_migration_is_all_or_nothing_and_idempotent() {
    let root = folder("migration");
    let path = root.join("config.yaml");
    // `yaml.safe_dump(legacy)` of the Python test's document.
    let original = "app:\n  name: Synthetic preserved setting\nproviders:\n  first:\n    api_key: synthetic-first\n    models: []\n  second:\n    headers:\n      X-Synthetic: synthetic-second\n    models: []\n";
    std::fs::write(&path, original).unwrap();
    let refused = read_user_settings(&FailSecond, &path).unwrap_err().to_string();
    assert!(refused.contains("migration did not complete"), "{refused}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), original, "the original file is unchanged");
    assert!(temporaries(&root).is_empty(), "no temporary file is left");

    let migrated = read_user_settings(&FakeSeal, &path).unwrap();
    let encoded = std::fs::read(&path).unwrap();
    for secret in [&b"synthetic-first"[..], &b"synthetic-second"[..]] {
        assert!(!encoded.windows(secret.len()).any(|window| window == secret), "a secret left in the file");
    }
    let app = migrated.get_str("app").unwrap();
    assert_eq!(app.get_str("name").unwrap().as_str(), Some("Synthetic preserved setting"));
    assert_eq!(read_user_settings(&FakeSeal, &path).unwrap(), migrated, "a second read changes nothing");
    assert_eq!(std::fs::read(&path).unwrap(), encoded, "and writes nothing");
    std::fs::remove_dir_all(&root).unwrap();
}

/// The settings file held open without delete sharing: Windows refuses the final replace, as
/// Python's test makes `os.replace` fail.
#[cfg(windows)]
#[test]
fn a_failed_replace_keeps_the_previous_settings_and_leaves_no_temporary() {
    use std::os::windows::fs::OpenOptionsExt;
    let root = folder("replace");
    let path = root.join("config.yaml");
    let document = |key: &str| {
        Data::Dict(vec![(
            Data::Str("providers".into()),
            Data::Dict(vec![(
                Data::Str("openrouter".into()),
                Data::Dict(vec![(Data::Str("api_key".into()), Data::Str(key.into()))]),
            )]),
        )])
    };
    sylvia_provider::config::user_settings::write_user_settings(&FakeSeal, &path, &document("synthetic-key"))
        .unwrap();
    let before = std::fs::read(&path).unwrap();
    {
        let _held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&path).unwrap();
        let refused = sylvia_provider::config::user_settings::write_user_settings(
            &FakeSeal,
            &path,
            &document("synthetic-new"),
        )
        .unwrap_err()
        .to_string();
        assert!(refused.contains("previous file is unchanged"), "{refused}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(temporaries(&root).is_empty(), "no temporary file is left");
    sylvia_provider::config::user_settings::write_user_settings(&FakeSeal, &path, &document("synthetic-new"))
        .unwrap();
    assert_ne!(std::fs::read(&path).unwrap(), before);
    std::fs::remove_dir_all(&root).unwrap();
}
