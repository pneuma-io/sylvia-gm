//! A date (or binary data) in a saved model's metadata leaves the provider settings page working
//! (#674): that model is reported as unreadable, with a message saying which value to quote, and
//! the rest of the page shows as usual. In 0.4.1 the whole page failed ("Owner projection type is
//! not JSON-compatible: date").

use serde_json::Value as J;
use std::path::PathBuf;
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::Seal;
use sylvia_provider::config::provider_settings::{provider_settings, ConfigSources};
use sylvia_provider::config::{reply_json, ConfigFailure};

/// No credential is involved: nothing here is sealed.
struct NoSeal;

impl Seal for NoSeal {
    fn seal(&self, value: &[u8], _decrypt: bool) -> Result<Vec<u8>, ConfigFailure> {
        Ok(value.to_vec())
    }
}

fn folder() -> PathBuf {
    let mut suffix = [0u8; 8];
    getrandom::getrandom(&mut suffix).unwrap();
    let path = std::env::temp_dir().join(format!("sylvia-settings-model-{}", hex::encode(suffix)));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn provider<'a>(page: &'a J, id: &str) -> &'a J {
    page["configured"]
        .as_array()
        .unwrap()
        .iter()
        .find(|provider| provider["provider_id"] == id)
        .unwrap_or_else(|| panic!("{id} is missing from {page}"))
}

#[test]
fn a_dated_model_value_leaves_the_page_and_the_other_providers_working() {
    let default_config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml");
    let environment = Environment::default();
    let sources = ConfigSources { default_config: &default_config, seal: &NoSeal, env: &environment };
    let folder = folder();
    let path = folder.join("config.yaml");
    for (what, model, key, kind) in [
        ("a dated name", "{id: dated, name: 2026-01-01}", "name", "a date"),
        ("a dated documented_at", "{id: dated, documented_at: 2026-01-01}", "documented_at", "a date"),
        (
            "a date and time",
            "{id: dated, documented_at: 2026-01-01 10:00:00}",
            "documented_at",
            "a date and time",
        ),
        ("a date in a list", "{id: dated, service_tiers: [fast, 2026-01-01]}", "service_tiers", "a date"),
        (
            "a date in a nested map",
            "{id: dated, service_tiers: {fast: {since: 2026-01-01}}}",
            "service_tiers",
            "a date",
        ),
        ("binary data", "{id: dated, documented_source: !!binary aGk=}", "documented_source", "binary data"),
        ("a dated id", "{id: 2026-01-01}", "id", "a date"),
    ] {
        let text = format!(
            "providers:\n  openai:\n    enabled: true\n    models:\n    - {{id: good-model, name: Good}}\n    - {model}\n  lm_studio:\n    enabled: true\n    base_url: http://127.0.0.1:1234/v1\n    models:\n    - {{id: local-model}}\n"
        );
        std::fs::write(&path, &text).unwrap();
        let page = provider_settings(sources, &path).unwrap_or_else(|error| panic!("{what}: {error}"));
        let page = reply_json(&page).unwrap_or_else(|error| panic!("{what}: the page must project: {error}"));

        // The other provider is untouched.
        let local = provider(&page, "lm_studio");
        assert_eq!(local["models"][0]["id"], "local-model", "{what}");
        assert!(local.get("unreadable_models").is_none(), "{what}");

        // The good model on the same connection still shows; the bad one is reported, not shown.
        let openai = provider(&page, "openai");
        let ids: Vec<&J> = openai["models"].as_array().unwrap().iter().map(|model| &model["id"]).collect();
        assert_eq!(ids, [&J::from("good-model")], "{what}");
        let unreadable = openai["unreadable_models"].as_array().unwrap();
        assert_eq!(unreadable.len(), 1, "{what}: {unreadable:?}");
        let id = if key == "id" { "2026-01-01" } else { "dated" };
        assert_eq!(unreadable[0]["id"], id, "{what}");
        let message = unreadable[0]["message"].as_str().unwrap();
        assert!(message.contains(&format!("\"{id}\"")), "{what}: {message}");
        assert!(message.contains(&format!("`{key}`")), "{what}: {message}");
        assert!(message.contains(kind), "{what}: {message}");
        assert!(message.contains("quote the value"), "{what}: {message}");

        // Nothing rewrites the file.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text, "{what}");
    }
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_date_the_page_does_not_show_changes_nothing() {
    let default_config = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../config/config.yaml");
    let environment = Environment::default();
    let sources = ConfigSources { default_config: &default_config, seal: &NoSeal, env: &environment };
    let folder = folder();
    let path = folder.join("config.yaml");
    std::fs::write(
        &path,
        "providers:\n  openai:\n    enabled: true\n    models:\n    - {id: m, when: 2026-01-01}\n",
    )
    .unwrap();
    let page = reply_json(&provider_settings(sources, &path).unwrap()).unwrap();
    let openai = provider(&page, "openai");
    assert_eq!(openai["models"][0]["id"], "m");
    assert!(openai.get("unreadable_models").is_none());
    std::fs::remove_dir_all(&folder).unwrap();
}
