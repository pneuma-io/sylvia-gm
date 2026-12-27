//! The exported texts a round's tool calls are answered with (`tool_batch_texts.json`).

use serde_json::Value as Json;
use std::sync::OnceLock;

pub(super) fn texts() -> &'static Json {
    static TEXTS: OnceLock<Json> = OnceLock::new();
    TEXTS.get_or_init(|| {
        serde_json::from_str(include_str!("tool_batch_texts.json")).expect("exported texts are JSON")
    })
}

/// One exported `execute_tool_batch` instruction, by its result's code.
pub(super) fn batch_instruction(key: &str) -> &'static str {
    texts()["batch_instructions"][key].as_str().unwrap_or_else(|| panic!("no exported instruction {key}"))
}
