//! #117 (differences row 74): where Sylvia's loader is only the shipped default, a session whose
//! whole catalog has room is sent it instead. The catalogs here are real: the fixed listings of
//! the recorded `srd-mechanics-turn` (SRD Lite) and `ruleless-turn` (No Ruleset) turns in
//! `listing_vectors.json`, made into a session's catalog as the ledger makes it, and measured
//! with the offline estimate the ledger uses (three bytes a token, plus 32).

mod common;

use common::Recorded;
use serde_json::Value as J;
use std::collections::BTreeSet;
use sylvia_agent::context_ledger::tools::{deferred_definitions, loader_for_room, FIXED_ROOM_PERCENT};
use sylvia_agent::context_ledger::LOADER_DEFERRAL;
use sylvia_agent::provider_session::ledger_route::session_catalog;
use sylvia_agent::stateless_mcp::action_sequence_model_tools;
use sylvia_agent::stateless_mcp::listing::list_tools_with_discovery;
use sylvia_base::JsonMap;
use sylvia_provider::token_estimate::TokenEstimateHook;

/// `{"__shared__": key}` written back as the shared value, recursively.
fn expand(value: &J, shared: &J) -> J {
    match value {
        J::Object(map) => match map.get("__shared__") {
            Some(J::String(key)) if map.len() == 1 => expand(&shared[key.as_str()], shared),
            _ => J::Object(map.iter().map(|(key, item)| (key.clone(), expand(item, shared))).collect()),
        },
        J::Array(items) => J::Array(items.iter().map(|item| expand(item, shared)).collect()),
        other => other.clone(),
    }
}

/// The session catalog of a recorded turn's fixed listing, and its names that are not mechanics.
async fn catalog(session: &str, packages: bool) -> (Vec<JsonMap>, BTreeSet<String>) {
    let vectors: J = serde_json::from_str(include_str!("vectors/listing_vectors.json")).unwrap();
    let cases = expand(&vectors["cases"], &vectors["shared"]);
    let case = cases
        .as_array()
        .unwrap()
        .iter()
        .find(|case| case["session"] == session && case["variant"] == "fixed")
        .unwrap_or_else(|| panic!("{session}: a fixed listing"));
    let owner = Recorded::new(case["calls"].as_array().unwrap());
    let mut listed = list_tools_with_discovery(
        &owner,
        case["campaign_id"].as_str().unwrap(),
        case["purpose"].as_str().unwrap(),
        case["discovery_id"].as_str().unwrap(),
        case["session_id"].as_str(),
        true,
    )
    .await
    .unwrap();
    if packages {
        listed.extend(action_sequence_model_tools());
    }
    session_catalog(&listed).unwrap()
}

fn tokens(tools: Vec<JsonMap>) -> i64 {
    TokenEstimateHook::new().estimate(&J::Array(tools.into_iter().map(J::Object).collect()), None)
}

#[tokio::test]
async fn a_catalog_with_room_is_sent_whole() {
    let offline = TokenEstimateHook::new();
    let estimate = |value: &J| offline.estimate(value, None);
    let windows = [32_000, 64_000, 128_000, 200_000, 1_000_000];
    // SRD Lite: the loader until the catalog is under a tenth of the window.
    let (srd, srd_core) = catalog("srd-mechanics-turn", true).await;
    let (whole, loader) =
        (tokens(srd.clone()), tokens(deferred_definitions(&srd, &srd_core, LOADER_DEFERRAL)));
    eprintln!("SRD Lite: {} tools, whole {whole} tokens, loader surface {loader}", srd.len());
    assert!(whole > loader, "SRD Lite's whole catalog outweighs the loader's surface");
    for window in windows {
        let fits = whole * 100 < window * FIXED_ROOM_PERCENT;
        assert_eq!(loader_for_room(&srd, &srd_core, Some(window), estimate), !fits, "SRD Lite at {window}");
    }
    // SRD Lite's whole catalog (192 tools, about 132.5k tokens) has room only from a window of
    // about 1.33M; 0.4.1's per-round lists (88 tools, about 44.3k) were a part of it.
    assert!(loader_for_room(&srd, &srd_core, Some(200_000), estimate), "SRD Lite at 200k: the loader");
    assert!(!loader_for_room(&srd, &srd_core, Some(whole * 10 + 1), estimate), "SRD Lite with room: whole");
    assert!(loader_for_room(&srd, &srd_core, None, estimate), "SRD Lite, unknown window: the loader");
    // No Ruleset: a catalog no larger than the loader's own surface is always sent whole.
    let (ruleless, ruleless_core) = catalog("ruleless-turn", false).await;
    let (whole, loader) =
        (tokens(ruleless.clone()), tokens(deferred_definitions(&ruleless, &ruleless_core, LOADER_DEFERRAL)));
    eprintln!("No Ruleset: {} tools, whole {whole} tokens, loader surface {loader}", ruleless.len());
    for window in windows.map(Some).into_iter().chain([None]) {
        assert!(!loader_for_room(&ruleless, &ruleless_core, window, estimate), "No Ruleset at {window:?}");
    }
}

/// The rule's two clauses on their own, on a made-up catalog.
#[test]
fn room_is_a_tenth_of_the_window_or_the_loaders_own_size() {
    let tool = |name: &str, bytes: usize| -> JsonMap {
        serde_json::from_value(serde_json::json!({"type": "function", "function": {
            "name": name, "description": "x".repeat(bytes), "parameters": {"type": "object"}}}))
        .unwrap()
    };
    let fixed: Vec<JsonMap> = (0..20).map(|index| tool(&format!("mechanic_{index}"), 3_000)).collect();
    let core = BTreeSet::new();
    let offline = TokenEstimateHook::new();
    let estimate = |value: &J| offline.estimate(value, None);
    let whole = tokens(fixed.clone());
    // Just under a tenth fits; at a tenth it does not.
    assert!(!loader_for_room(&fixed, &core, Some(whole * 10 + 1), estimate));
    assert!(loader_for_room(&fixed, &core, Some(whole * 10), estimate));
    assert!(loader_for_room(&fixed, &core, Some(0), estimate));
    // One small tool is no larger than the loader's reader and mechanic tools.
    let small = vec![tool("only", 10)];
    assert!(!loader_for_room(&small, &core, None, estimate));
}
