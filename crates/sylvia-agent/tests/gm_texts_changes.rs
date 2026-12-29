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
        "automatic_step_left_prefix",
        "a71fd03d858bf6171684aca7a3a80d7f044328c184bcc8decd2a67c7f7999dc4",
        "#1291: new, names the control that hands over an automatic step whose question was set aside",
    ),
    (
        "automatic_step_left_suffix",
        "63ffe0ece9098f046ab568460ad150d5cd397d56f64e937ae9551cf0113446cc",
        "#1291: new, the step has not happened and Sylvia does not take it again by itself",
    ),
    (
        "automatic_step_refused_prefix",
        "5c60808aaa29daf4d52bd5990f150042bed3997a58ae387b2233c70708814eb7",
        "#1292: new, names the control that hands over an automatic step the rules refused",
    ),
    (
        "automatic_step_refused_suffix",
        "8f26637d812d6b6fbfcb9c9e6c65774fe03d2ec50e50d082c062827183f4c0a6",
        "#1292: new, the step has not happened, and Sylvia takes it again after another operation",
    ),
    (
        "gm_system_contract_version",
        "ad57366865126e55649ecb23ae1d48887544976efea46a48eb5d85a6eeb4d306",
        "#952: GM contract 97 to 98 for the paragraph below; #1029: 98 to 99, words beside calls \
         are never shown; #1044: 99 to 100 for the closing scene",
    ),
    (
        "gm_system_prompt",
        "bab61492abd539edc63eb1845f7c6db13a95b63f21c59a84dc19338b9873d1e9",
        "#952: the paragraph against out-of-character notes the player didn't ask for; #956: the \
         response is shown in beats as it is played; #976: a fight is against the creatures \
         established before it began; #952: words beside calls are shown as narration, so no \
         plans there, and each result is shown as it is carried out; #1029: narrate carries the \
         words between calls, or the disposition's response where it is not offered, and text \
         beside a call outside narrate is never shown; #1044: the closing scene is shown first in a \
         narrate call where it is offered, and the Campaign File disposition follows with no words",
    ),
    (
        "campaign_file_disposition_prefix",
        "6679a2a3ccedbc9ac7f427cdac15a5ae7a3d50eb7013919af125718c49fe6840",
        "#956: the disposition covers the whole response, words already shown included",
    ),
    (
        "gm_decision_suffix",
        "3005241c991e0d520bca79f81b920851f7ac95d3cbe185989432a5229eec12ed",
        "#956: an actor's decision narrates with each call and closes the actor's turn in words",
    ),
    (
        "narration_facts_gm_actor",
        "01fc46210afd6ff17bc0d506d6ec7a26ee82c07d10d59379bc766bb507749f55",
        "#1011: new, in a fight a GM-controlled actor's action is described in a narrate call",
    ),
    (
        "narration_facts_provisional",
        "7613802697ed5223d0931b83187ed47eb164717fd5243583d6db0ed59dfbdda0",
        "#956: words already shown are part of the story; continue after them; #1029: words \
         beside calls outside narrate were not shown, so put words to show in narrate",
    ),
    (
        "narration_facts_unworded",
        "710bf979d1a38d11c33dbdaec20ed8fc69494bd7b99f79f37b45d1a83f9eed7b",
        "#1011: new, in a fight the player has seen results with no words since the GM's last",
    ),
    (
        "player_boundary_suffix",
        "b8d0416d8672fbd9f944647a9cec849f6c3e5bac8f45acc86f9c517337c27d02",
        "#1033: a clear, legal declared action is carried out, even an unwise one, with its \
         consequence narrated; an out-of-reach attack moves in, throws or shoots, or strikes unarmed; \
         ask once at most, and only when intent is ambiguous or routes differ materially",
    ),
    (
        "refused_batch_words",
        "a56fd1cedeb9fc72a15971139e4a6edab39a9e9a7cba4e27a2b10f342dba0a08",
        "#956: new, a refused batch's correction says its words beside the calls were not shown; \
         #1029: the words to show go in a narrate call",
    ),
    (
        "response_format_contract",
        "247ee9db5b29edcd55bc366934aafa2e7db0e39d0197a9d7c651d196475b6cf6",
        "#956: the final call carries only the part of the response not yet shown; speech in a \
         beat goes in a narrate call beside the calls it describes; #952: such as a line before a \
         roll or an attack; #1029: where narrate is offered, all words in a beat go in it, \
         and words beside calls without it are never shown",
    ),
    (
        "story_goes_back_prefix",
        "63bd65cfb25a226e20badffbf1a5efde4c80476da9944770c23fd093b60f1897",
        "#1423: new, the player is owed a say before another turn begins",
    ),
    (
        "story_goes_back_suffix",
        "0c77d9c371c0b51c2f6a1ac3d8505bc58a99ad6b0af882d7672b14b443d2c173",
        "#1423: new, tell what happened and stop for the player",
    ),
    (
        "unsettled_beats_control",
        "e40ea199555c10e54df48caa0470c5b26815b1c881d7afcff4ca7d313b629fea",
        "#956: new, the words a stopped response already showed",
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
