//! Departure D51 (`docs/rust-port/differences.md`): the tests that replay 0.4.1's recordings run
//! the GM on a frozen copy of 0.4.1's fixed texts (`tests/frozen/gm_texts_0.4.1.json`). This test
//! keeps that gap pinned: the shipped `gm_texts.json` may differ from the frozen copy only in the
//! texts listed here, each with the SHA-256 of its shipped value and the change that made it. Any
//! other change to a shipped text, or a listed text changed again, fails until it is listed.
//!
//! Every shipped text is held byte for byte: an unlisted one equals the frozen copy, whose own
//! SHA-256 is fixed below, and a listed one has its hash here.

use serde_json::{Map, Value as J};
use std::collections::BTreeMap;
use sylvia_base::hash::sha256_hex;

/// 0.4.1's `gm_texts.json`, byte for byte.
const FROZEN: &str = include_str!("frozen/gm_texts_0.4.1.json");
const FROZEN_SHA256: &str = "9897d30d64f48da2163a139996209166321eabd49d898dd04fe78954b258be1c";
const SHIPPED: &str = include_str!("../src/provider_session/gm_texts.json");

/// Each shipped text that differs from 0.4.1: its key, the SHA-256 of its shipped value (compact
/// JSON) and why it changed.
const CHANGED: &[(&str, &str, &str)] = &[
    (
        "gm_system_contract_version",
        "29db0c6782dbd5000559ef4d9e953e300e2b479eed26d887ef3f92b921c06a67",
        "#952: GM contract 97 to 98 for the paragraph below",
    ),
    (
        "gm_system_prompt",
        "cc78d9eb956b7951dadf628fe633f06e40d2e19acb0db1f522696e51d7b80538",
        "#952: the paragraph against out-of-character notes the player didn't ask for",
    ),
];

fn texts(source: &str) -> Map<String, J> {
    match serde_json::from_str(source) {
        Ok(J::Object(texts)) => texts,
        _ => panic!("GM texts are a JSON object"),
    }
}

#[test]
fn the_shipped_gm_texts_differ_from_0_4_1_only_as_listed() {
    assert_eq!(sha256_hex(FROZEN), FROZEN_SHA256, "the frozen 0.4.1 texts are unchanged");
    let (frozen, shipped) = (texts(FROZEN), texts(SHIPPED));
    let mut keys: Vec<&String> = frozen.keys().chain(shipped.keys()).collect();
    keys.sort();
    keys.dedup();
    let differing: BTreeMap<&str, String> = keys
        .into_iter()
        .filter(|key| frozen.get(*key) != shipped.get(*key))
        .map(|key| {
            let value = shipped.get(key).map_or_else(
                || "removed".to_owned(),
                |value| sha256_hex(serde_json::to_string(value).expect("a JSON value serialises")),
            );
            (key.as_str(), value)
        })
        .collect();
    let listed: BTreeMap<&str, String> =
        CHANGED.iter().map(|(key, sha256, _reason)| (*key, (*sha256).to_owned())).collect();
    assert_eq!(
        differing, listed,
        "a shipped GM text changed from 0.4.1 without a line in CHANGED (key, SHA-256 of the shipped \
         value, reason), or a listed one changed again"
    );
}
