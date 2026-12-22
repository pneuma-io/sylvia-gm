//! Keys and tokens in a file brought in from another app: found and blanked before anything of the
//! file is saved, shown or logged.
//!
//! The rule is for story files, so it's narrower than an audit's scrubber: ordinary words, names,
//! ids, emails and links stay. A key is known by where it is or by its shape: everything under a name
//! that says it's a credential goes, whatever it looks like, and so does text with a known key's shape
//! wherever it sits. What such a name holds is never judged harmless and kept, and neither is the rest
//! of a settings block a key was found in: the whole block goes.

use std::borrow::Cow;
use std::sync::OnceLock;
use sylvia_base::{Json, JsonMap};

/// What replaces a key found inside a longer text.
const REMOVED: &str = "[key removed]";

/// Parts of a field name (lower case, letters and digits only) that say its value is a credential.
const CREDENTIAL_NAMES: [&str; 11] = [
    "apikey",
    "token",
    "secret",
    "password",
    "passwd",
    "passphrase",
    "authorization",
    "credential",
    "privatekey",
    "webhook",
    "cookie",
];

/// The shapes of known keys, and of a key written after its name in text. A linear-time engine reads
/// them, whatever a file holds.
fn shapes() -> &'static regex::Regex {
    static SHAPES: OnceLock<regex::Regex> = OnceLock::new();
    SHAPES.get_or_init(|| {
        let shapes = [
            // Model providers and code hosts.
            r"\b(?:sk|rk|pk)-[A-Za-z0-9_-]{16,}",
            r"\b(?:gsk|hf|ghp|gho|ghu|ghs|ghr|glpat|xai|pplx|r8|nvapi)[_-][A-Za-z0-9_-]{16,}",
            r"\bgithub_pat_[A-Za-z0-9_]{16,}",
            r"\bAIza[A-Za-z0-9_-]{30,}",
            r"\bAKIA[A-Z0-9]{16}\b",
            r"\bxox[abposr]-[A-Za-z0-9-]{10,}",
            // Signed web tokens, sign-in headers and private keys.
            r"\beyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]*",
            r"(?i:\b(?:bearer|basic)\s+[A-Za-z0-9._~+/=-]{20,})",
            r"-----BEGIN [A-Z ]*PRIVATE KEY-----[\s\S]*?(?:-----END [A-Z ]*PRIVATE KEY-----|$)",
            // Addresses that are credentials themselves.
            r"(?i:https?://(?:[a-z]+\.)?discord(?:app)?\.com/api/webhooks/[^\s\x22'<>]+)",
            r"(?i:\b[a-z][a-z0-9+.-]*://[^\s/@:\x22'<>]+:[^\s/@\x22'<>]+@)",
            // `"api_key": "..."` and `password=...` written inside a text.
            r"(?i:\b(?:api[_-]?key|access[_-]?token|auth[_-]?token|refresh[_-]?token|client[_-]?secret|secret[_-]?key|password)\\?[\x22']?\s*[:=]\s*\\?[\x22']?[^\s\x22'\\,;}<>]{12,})",
        ];
        regex::Regex::new(&shapes.join("|")).expect("a valid pattern")
    })
}

/// `text` without the keys in it, or `None` when it holds none.
pub fn cleaned_text(text: &str) -> Option<String> {
    match shapes().replace_all(text, REMOVED) {
        Cow::Borrowed(_) => None,
        Cow::Owned(cleaned) => Some(cleaned),
    }
}

/// The objects a character file is made of, whose other members stay when one of them held a key. Any
/// other object is some app's or extension's settings.
const CHARACTER_PARTS: [&str; 7] = [
    "data",
    "character_book",
    "entries",
    "assets",
    "extensions",
    "depth_prompt",
    "creator_notes_multilingual",
];

/// The largest number under a `token` name that is taken for a count, such as a lorebook's token budget.
const MAX_TOKEN_COUNT: f64 = 10_000_000.0;

/// What the names a value sits under say about it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Named {
    Nothing,
    /// A `token`: a credential, or a count of a model's tokens when it's a small number.
    Token,
    Credential,
}

fn named(name: &str) -> Named {
    let plain: String =
        name.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match CREDENTIAL_NAMES.iter().filter(|word| plain.contains(**word)).max_by_key(|word| **word != "token") {
        None => Named::Nothing,
        // The name of a tokenizer, a common setting.
        Some(&"token") if plain.contains("tokenizer") => Named::Nothing,
        Some(&"token") => Named::Token,
        Some(_) => Named::Credential,
    }
}

/// Every key in `value` blanked. Whether there were any.
pub fn clean_json(value: &mut Json) -> bool {
    clean(value, Named::Nothing)
}

/// `clean_json` for one value, by what the names above it say.
fn clean(value: &mut Json, above: Named) -> bool {
    match value {
        Json::String(text) if above > Named::Nothing => {
            let held = !text.trim().is_empty();
            text.clear();
            held
        }
        Json::Number(number)
            if above == Named::Credential
                || above == Named::Token && number.as_f64().is_none_or(|n| n.abs() > MAX_TOKEN_COUNT) =>
        {
            *value = Json::Null;
            true
        }
        Json::String(text) => match cleaned_text(text) {
            Some(cleaned) => {
                // Settings saved as text go whole, as settings do.
                *text = if text.trim_start().starts_with(['{', '[']) { String::new() } else { cleaned };
                true
            }
            None => false,
        },
        Json::Array(items) => items.iter_mut().fold(false, |found, item| clean(item, above) | found),
        Json::Object(map) => clean_map(map, above),
        _ => false,
    }
}

/// Members whose name is itself a key, taken out. Whether there were any.
fn remove_key_names(map: &mut JsonMap) -> bool {
    let before = map.len();
    map.retain(|name, _| cleaned_text(name).is_none());
    map.len() < before
}

fn clean_map(map: &mut JsonMap, above: Named) -> bool {
    let mut found = remove_key_names(map);
    map.retain(|name, item| {
        let held = match item {
            // A lorebook's entries may be keyed by their titles, which are story text: "The secret door".
            Json::Object(entries) if name == "entries" => {
                let removed = remove_key_names(entries);
                entries.values_mut().fold(removed, |found, entry| clean(entry, above) | found)
            }
            _ => clean(item, above.max(named(name))),
        };
        found |= held;
        !(held && settings_block(name, item))
    });
    found
}

/// Whether a member is a block of settings, not a part of the character.
fn settings_block(name: &str, item: &Json) -> bool {
    let block = match item {
        Json::Object(_) => true,
        Json::Array(items) => items.iter().any(Json::is_object),
        _ => false,
    };
    block && !CHARACTER_PARTS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Planted keys are put together here, so no key-shaped text sits in the repo.
    fn planted(prefix: &str) -> String {
        format!("{prefix}{}", "Zq7".repeat(9))
    }

    #[test]
    fn known_key_shapes_are_blanked_wherever_they_sit() {
        for prefix in
            ["sk-", "sk-ant-", "hf_", "ghp_", "gsk_", "github_pat_", "Bearer ", "api_key=", "password: "]
        {
            let key = planted(prefix);
            let mut value = json!({"description": format!("Before {key} after."), "list": [[key.clone()]]});
            assert!(clean_json(&mut value), "{prefix}");
            let text = value.to_string();
            assert!(!text.contains("Zq7"), "{prefix}: {text}");
            assert!(text.contains("Before ") && text.contains(" after."), "{prefix}: {text}");
            assert!(!clean_json(&mut value), "{prefix}: clean once, clean for good");
        }
    }

    #[test]
    fn a_settings_block_with_a_key_goes_whole() {
        let mut value = json!({
            "extensions": {
                "tool": {"apiKey": "abcdefgh1", "proxy_password": "hunter2hunter2", "retries": 3},
                "SECRETS": {"api_key_openai": [{"id": "abcdefgh-1", "value": "abcdefgh1"}]},
                "blob": "{\"api_key\": \"abcdefghijkl1\", \"seat\": \"abcdefgh2\"}",
                "deep": {"one": {"note": "abcdefgh3", "apiKey": "x"}, "seat": "abcdefgh4"},
                "clean": {"retries": 3},
                "talkativeness": 0.5,
            }
        });
        assert!(clean_json(&mut value));
        assert_eq!(
            value,
            json!({"extensions": {"blob": "", "clean": {"retries": 3}, "talkativeness": 0.5}})
        );
        assert!(!clean_json(&mut value));
    }

    #[test]
    fn what_a_credentials_name_holds_goes_whatever_it_looks_like() {
        let mut value = json!({
            "password": "open sesame my friend",
            "secret": 4471,
            "session_token": 12345678901234u64,
            "SECRETS": {"unknown_service": ["short", {"value": "two words"}], "active": true},
        });
        assert!(clean_json(&mut value));
        assert_eq!(
            value,
            json!({"password": "", "secret": null, "session_token": null})
        );
        assert!(!clean_json(&mut value));
    }

    #[test]
    fn a_key_as_an_entrys_title_or_text_is_still_found() {
        let key = planted("sk-");
        let mut value = json!({"entries": {"0": {"content": format!("It reads {key}."), "api_key": "abc"}}});
        assert!(clean_json(&mut value));
        assert_eq!(value["entries"]["0"], json!({"content": "It reads [key removed].", "api_key": ""}));
    }

    #[test]
    fn story_text_is_left_alone() {
        let mut value = json!({
            "description": "The password is known to the ferryman. Her secret: she can't swim. Token of esteem.",
            "creator": "someone@example.com",
            "source": ["https://example.com/cards/3f2b9c1e-7a54-4c1d-9c55-0a1b2c3d4e5f"],
            "extensions": {
                "token_budget": 2048,
                "tokenizer": "a-tokenizers-name",
                "password": "",
                "avatar": "data:image/png;base64,iVBORw0KGgoAAAANSUhEUg",
                "id": "4xqaxbyGcLNVPZZv9lu15",
            },
            "character_book": {"entries": {"The secret door": {"content": "Behind the third shelf."}}},
        });
        let before = value.clone();
        assert!(!clean_json(&mut value));
        assert_eq!(value, before);
    }
}
