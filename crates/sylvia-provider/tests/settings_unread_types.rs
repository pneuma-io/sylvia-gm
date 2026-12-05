//! A hand-edited provider settings file holding a value no Sylvia value can hold (an unquoted
//! date, binary data, a set) still reads, so the providers around it stay available (#625,
//! `docs/rust-port/differences.md` row Y2). Package runtimes and Ruleset sources refuse such a
//! value while loading; the settings reader builds it and leaves the entry that holds it to refuse
//! it, as 0.4.1 did.

use std::path::PathBuf;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::{self, Seal};
use sylvia_provider::config::{load_config, provider_credentials, ConfigFailure};

/// A deterministic stand-in for the platform seal: no real credential is involved.
struct FakeSeal;

impl Seal for FakeSeal {
    fn seal(&self, value: &[u8], decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        if decrypt {
            let Some(rest) = value.strip_prefix(b"FAKE") else {
                return Err(ConfigFailure::Config(protection::UNAVAILABLE_MESSAGE.into()));
            };
            Ok(rest.iter().rev().copied().collect())
        } else {
            let mut out = b"FAKE".to_vec();
            out.extend(value.iter().rev());
            Ok(out)
        }
    }
}

fn folder() -> PathBuf {
    let mut suffix = [0u8; 8];
    getrandom::getrandom(&mut suffix).unwrap();
    let path = std::env::temp_dir().join(format!("sylvia-settings-unread-{}", hex::encode(suffix)));
    std::fs::create_dir_all(&path).unwrap();
    path
}

#[test]
fn a_dated_entry_leaves_the_other_providers_available() {
    let default_config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml");
    let folder = folder();
    let user_path = folder.join("config.yaml");
    let env = Environment::default();
    for (what, broken) in [
        ("an unquoted date", "    added: 2026-01-01\n"),
        ("a date in a model", "    models:\n    - {id: m, when: 2026-01-01}\n"),
        ("binary data", "    note: !!binary aGk=\n"),
        ("a set", "    tags: !!set {x, y}\n"),
    ] {
        let text = format!(
            "providers:\n  openai:\n    enabled: true\n{broken}  lm_studio:\n    enabled: true\n    base_url: http://127.0.0.1:1234/v1\n"
        );
        std::fs::write(&user_path, &text).unwrap();
        let config = load_config(&default_config, Some(&user_path), &FakeSeal, &env)
            .unwrap_or_else(|error| panic!("{what}: the settings file must still read: {error}"));
        let good = config
            .providers
            .iter()
            .find_map(|(id, provider)| (id == "lm_studio").then_some(provider))
            .unwrap_or_else(|| panic!("{what}: lm_studio is missing"));
        assert!(good.enabled, "{what}: lm_studio stays enabled");
        assert_eq!(good.base_url, "http://127.0.0.1:1234/v1", "{what}");
        provider_credentials(good, &FakeSeal, &env).unwrap_or_else(|error| panic!("{what}: {error}"));
        // The file is never rewritten on the way.
        assert_eq!(std::fs::read_to_string(&user_path).unwrap(), text, "{what}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
