//! A page's command arguments as the commands read them. The desktop host's typed bridge does this
//! itself; the WebUI and a page that holds the engine do it here.

use sylvia_base::{Json, JsonMap};

/// `WRAPPED`: commands whose frontend arguments nest the owner's under `command` or `request`.
pub const WRAPPED: &[&str] = &[
    "start_ready_campaign",
    "customize_ready_campaign",
    "compose_action_sequence",
    "execute_action_sequence",
    "campaign_sequel_context",
    "preview_campaign_sequel",
    "append_campaign_sequel",
];

/// `re.sub(r"(?<!^)(?=[A-Z])", "_", key).lower()`: camelCase to snake_case.
pub fn snake_case(key: &str) -> String {
    let mut out = String::with_capacity(key.len() + 4);
    for (index, character) in key.chars().enumerate() {
        if index > 0 && character.is_ascii_uppercase() {
            out.push('_');
        }
        out.push(character);
    }
    // `str.lower()` is Unicode-aware, as `to_lowercase` is.
    out.to_lowercase()
}

/// The arguments `raw` a page sends with `method`, as the command reads them: unwrapped, in
/// snake_case, a choice's first answer numbered 0. `None` when they aren't an object.
pub fn page_params(method: &str, raw: &Json) -> Option<JsonMap> {
    let mut raw = raw;
    if WRAPPED.contains(&method) {
        if let Some(map) = raw.as_object() {
            raw = map.get("command").or_else(|| map.get("request")).unwrap_or(raw);
        }
    }
    let mut params: JsonMap =
        raw.as_object()?.iter().map(|(key, value)| (snake_case(key), value.clone())).collect();
    if method == "resolve_mechanics_choice" && !params.contains_key("choice_sequence") {
        params.insert("choice_sequence".into(), 0.into());
    }
    Some(params)
}
