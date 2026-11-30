//! The Python test-suite audit: `test_automatic_model_defaults.py::
//! test_setup_pages_use_fixed_preset_urls_and_handle_no_browser`, ported.
//!
//! Every shipped preset has a setup hint; each one except `custom` opens exactly its own fixed
//! setup page; `custom`, an address and a non-text value are refused; and when no browser starts
//! the answer is `{"opened": false, "url": ...}`. Python's test replaces `webbrowser.open`; here a
//! stand-in `xdg-open` first on `PATH` records each address and answers with the exit code in a
//! file. Unix only, like `audit_host_browser.rs` (Windows opens through the shell, which a test
//! cannot stand in for without starting a real browser). This test binary holds this one test, as
//! it changes its own environment.
#![cfg(unix)]

use serde_json::Value as J;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::Seal;
use sylvia_provider::config::provider_settings::{open_provider_setup, provider_settings, ConfigSources};
use sylvia_provider::config::{reply_json, ConfigFailure, Data};

/// The presets are read from no saved settings, so nothing is ever unsealed.
struct NoSeal;

impl Seal for NoSeal {
    fn seal(&self, _value: &[u8], _decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        unreachable!("no credentials are read")
    }
}

#[test]
fn setup_pages_use_fixed_preset_urls_and_handle_no_browser() {
    let root = std::env::temp_dir().join(format!("audit-setup-pages-{}", std::process::id()));
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let record = root.join("opened.txt");
    let status = root.join("status.txt");
    std::fs::write(&status, "0").unwrap();
    let opener = bin.join("xdg-open");
    std::fs::write(
        &opener,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$1\" >> '{}'\nexit $(cat '{}')\n",
            record.display(),
            status.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&opener, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::remove_var("APPDIR");
    std::env::set_var("PATH", format!("{}:{}", bin.display(), std::env::var("PATH").unwrap_or_default()));

    let environment = Environment::default();
    let default_config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml");
    let sources = ConfigSources { default_config: &default_config, seal: &NoSeal, env: &environment };
    let projection = reply_json(&provider_settings(sources, &root.join("config.yaml")).unwrap()).unwrap();
    let presets = projection["presets"].as_array().unwrap();
    assert!(!presets.is_empty());
    let opened = || {
        std::fs::read_to_string(&record).unwrap_or_default().lines().map(str::to_owned).collect::<Vec<_>>()
    };
    let mut expected = Vec::new();
    for preset in presets {
        let hint = preset["setup_hint"].as_str().unwrap_or_default();
        assert!(!hint.is_empty(), "{}: a setup hint", preset["provider_id"]);
        let id = preset["provider_id"].as_str().unwrap();
        if id == "custom" {
            continue;
        }
        let answer = reply_json(&open_provider_setup(&Data::Str(id.into())).unwrap()).unwrap();
        assert_eq!(answer["opened"], J::Bool(true), "{id}");
        let url = preset["setup_url"].as_str().unwrap();
        expected.push(url.to_owned());
        assert_eq!(opened(), expected, "{id}: the preset's own page, and nothing else");
    }
    for invalid in [Data::Str("custom".into()), Data::Str("https://untrusted.example".into()), Data::None] {
        assert!(open_provider_setup(&invalid).is_err(), "{invalid:?} is refused");
    }
    assert_eq!(opened(), expected, "a refusal opens nothing");

    // No browser starts.
    std::fs::write(&status, "1").unwrap();
    let answer = reply_json(&open_provider_setup(&Data::Str("groq".into())).unwrap()).unwrap();
    assert_eq!(answer, serde_json::json!({"opened": false, "url": "https://console.groq.com/keys"}));
    let _ = std::fs::remove_dir_all(&root);
}
