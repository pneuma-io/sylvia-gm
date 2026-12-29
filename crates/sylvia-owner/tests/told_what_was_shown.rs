//! The Game Master is told whether the words it sent with its calls were shown to the player, and what it
//! is told is true: played through the production session loop with a scripted Game Master
//! (`run_scenario`, the owner's `scenario_owner`) on a small made-up Ruleset.

use serde_json::{json, Value as J};
use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_owner::ruleset_test_worker::scenario_owner;

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn action(name: &str) -> J {
    json!({
        "name": name, "family": name, "description": "A beast's move.", "configure": {},
        "capability": "example.beast.moves", "state_predicates": [], "turn_statuses": ["open"],
        "writers": ["dm"], "reference_availability": "included",
        "gameplay_resolution": "engine_family", "deterministic_part": null, "gm_part": null
    })
}

/// A beast that comes closer, and can strike once it is close.
fn archive() -> Vec<u8> {
    let source = json!({
        "format": 1, "id": "example.beast", "version": "1.0.0", "label": "Beast", "publisher": "Tests",
        "mechanic_families": {
            "come_closer": {"parameters": [], "pre_conditions": [],
                "effects": [{"decrement": {"field": "state.paces", "amount": 1}}],
                "narrative": {"success": "It comes closer."}},
            "strike": {"parameters": [],
                "pre_conditions": [{"condition": "state.paces < 1", "error": "The beast is too far away."}],
                "effects": [{"set": {"field": "state.struck", "value": "1"}}],
                "narrative": {"success": "It strikes."}}
        },
        "public_actions": [action("come_closer"), action("strike")],
        "private_mechanics": [], "definitions": {}, "participant_artifacts": [],
        "state_schemas": [{"key": "state", "schema": {"type": "object"}, "references": []}],
        "ui_surfaces": [], "procedures": {}, "operating_guide": "The beast moves by the rules."
    });
    let compiled = compile_ruleset_source(&serde_json::to_vec(&source).unwrap())
        .unwrap_or_else(|error| panic!("the made-up Ruleset compiles: {error:?}"));
    materialize_package_archive(&[compiled.draft]).unwrap().archive
}

/// The scripted dice belong to the whole process, so one scenario plays at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn play(name: &str, steps: J) {
    let _one = ONE_AT_A_TIME.lock().await;
    let scratch = Scratch::new(name);
    let scenario = json!({
        "id": name, "description": name, "covers": [], "participants": [], "rolls": [],
        "initial_state": [{"key": "state", "value": {"paces": 1, "struck": 0}}], "steps": steps
    });
    let result =
        J::Object(run_scenario(&archive(), scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await);
    assert_eq!(result["status"], "passed", "{result:#}");
}

const COMING: &str = "The beast lifts its head. It has your scent. It comes at you through the grass.";

/// A call of `tool` with a `narrate` call beside it that tells `words`.
fn moves(tool: &str, words: &str) -> J {
    json!({"kind": "tool", "tool": tool, "arguments": {}, "narrate": [{"kind": "narration", "text": words}]})
}

/// A call of `tool` through Sylvia's loader, with `words` inside the call itself.
fn moves_with_words_inside(tool: &str, words: &str) -> J {
    json!({"kind": "tool", "tool": tool, "arguments": {}, "words_in_call": words})
}

/// `reply`, whose request must carry `told` and find the player's story showing `shown`.
fn when(mut reply: J, told: &str, shown: J) -> J {
    reply["expect_request"] = json!({"contains": [told], "shown": shown});
    reply
}

fn says(words: &str) -> J {
    json!({"kind": "narration", "text": words})
}

/// Two events told in the same words are both told, each with its card: nothing the Game Master sent is
/// left out because the story already has words like it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_events_told_in_the_same_words_are_both_shown() {
    play(
        "same-words",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves("come_closer", COMING),
            when(moves("strike", COMING), "Shown to the player.", json!([COMING, "card: come_closer"])),
            when(says("What do you do?"), "Shown to the player.",
                 json!([COMING, "card: come_closer", COMING, "card: strike"])),
        ]}]),
    )
    .await;
}

/// A passage that tells the one before it again and goes on is shown whole, beside a call or as the reply's
/// closing words: a part of it could begin in the middle of a sentence.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_longer_telling_is_shown_from_its_beginning() {
    for (first, longer) in [
        (
            r#"The door bursts open. "Run!" he shouts."#,
            r#"The door bursts open. "Run!" he shouts, and pulls you up."#,
        ),
        ("It rains. You wait for Capt. Hale.", "It rains. You wait for Capt. Hale and his dog."),
    ] {
        play(
            "longer-telling",
            json!([
                {"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
                    moves("come_closer", first),
                    moves("strike", longer),
                    when(says(longer), "Shown to the player.",
                         json!([first, "card: come_closer", longer, "card: strike"])),
                ]},
                {"kind": "gm_turn", "message": "I still hold still.", "expect": [], "replies": [
                    when(says("What now?"), "I still hold still.",
                         json!([first, "card: come_closer", longer, "card: strike", longer]))]}
            ]),
        )
        .await;
    }
}

/// Words sent on their own tell the last passage again. They are said to be shown, and they are.
/// This Ruleset never gives the player a turn, so the reply still ends with closing words.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_scene_in_words_already_told_is_shown() {
    let settle = json!({"kind": "tool", "tool": "update_campaign_file", "arguments": {
        "state_change": "unchanged", "state_change_summary": "Nothing lasting changed."}});
    let scene = json!({"kind": "tool", "tool": "narrate",
                         "arguments": {"blocks": [{"kind": "narration", "text": COMING}]}});
    play(
        "told-again",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves("come_closer", COMING),
            scene,
            when(settle, "Shown to the player.",
                 json!([COMING, "card: come_closer", COMING])),
            when(says("What do you do?"), "Shown to the player.",
                 json!([COMING, "card: come_closer", COMING])),
        ]}]),
    )
    .await;
}

/// The strike is refused, so the words beside it are not shown and the Game Master is told so. It sends
/// them again with a move the rules allow, and they are shown whole.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn words_beside_a_refused_call_are_said_to_be_unshown() {
    play(
        "refused-words",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves("strike", COMING),
            when(moves("come_closer", COMING), "Not shown to the player: another call", json!([])),
            when(says("What do you do?"), "Shown to the player.", json!([COMING, "card: come_closer"])),
        ]}]),
    )
    .await;
}

/// Words sent inside a game action's own call have no result of their own, so the action's result says it:
/// the refused strike's words are not shown, and those of the move that is carried out are.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_actions_result_says_whether_the_words_inside_its_call_were_shown() {
    play(
        "words-inside",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves_with_words_inside("strike", COMING),
            when(moves_with_words_inside("come_closer", COMING), r#""narrate":"not shown""#, json!([])),
            when(says("What do you do?"), r#""narrate":"shown to the player""#,
                 json!([COMING, "card: come_closer"])),
        ]}]),
    )
    .await;
}

/// A reply that told part of the scene and failed, and the Retry that told the rest: the next request
/// holds both as the answer to the player's message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_failed_reply_and_its_retry_told_is_all_remembered() {
    let rest = "It stops at your feet.";
    play(
        "failed-then-retried",
        json!([
            {"kind": "gm_turn", "message": "I hold still.", "fails": true, "expect": [], "replies": [
                moves("come_closer", COMING), {"kind": "fail"}]},
            {"kind": "gm_turn", "retry": true, "expect": [], "replies": [says(rest)]},
            {"kind": "gm_turn", "message": "I reach out.", "expect": [], "replies": [
                {"kind": "narration", "text": "It lets you.", "expect_request": {"contains": [
                    "I hold still.", format!("{COMING}\n\n{rest}"), "I reach out."]}}]}
        ]),
    )
    .await;
}
