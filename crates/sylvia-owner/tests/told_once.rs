//! Each part of a reply is told to the player once, played through the production session loop with a
//! scripted Game Master (`run_scenario`, the owner's `scenario_owner`) on a small made-up Ruleset: the
//! Game Master is told whether its words were shown, and a passage that tells the one before it again
//! goes on from where that one ended.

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

/// `reply`, whose request must carry `told` and find the player's story showing `shown`.
fn when(mut reply: J, told: &str, shown: J) -> J {
    reply["expect_request"] = json!({"contains": [told], "shown": shown});
    reply
}

fn says(words: &str) -> J {
    json!({"kind": "narration", "text": words})
}

/// The beast comes, and the Game Master tells it again before it strikes: the story goes on instead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passage_told_again_goes_on_from_where_it_ended() {
    let longer =
        "The beast lifts its head. It has your scent. It comes at you through the grass, and lunges.";
    let goes_on = "It comes at you through the grass, and lunges.";
    play(
        "told-again",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves("come_closer", COMING),
            when(moves("strike", longer), "Shown to the player.", json!([COMING, "card: come_closer"])),
            when(says("What do you do?"), "Shown to the player.",
                 json!([COMING, "card: come_closer", goes_on, "card: strike"])),
        ]}]),
    )
    .await;
}

/// A passage that only begins with the same words is shown as it was written.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passage_that_only_begins_alike_is_shown_whole() {
    let other = "The beast lifts its head. It has your scent. It leaps.";
    play(
        "begins-alike",
        json!([{"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
            moves("come_closer", COMING),
            moves("strike", other),
            when(says("What do you do?"), "Shown to the player.",
                 json!([COMING, "card: come_closer", other, "card: strike"])),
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

/// The next reply may open with the words the last one ended on: only one reply is looked at.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_next_reply_may_tell_the_same_words() {
    play(
        "next-reply",
        json!([
            {"kind": "gm_turn", "message": "I hold still.", "expect": [], "replies": [
                moves("come_closer", COMING), says("What do you do?")]},
            {"kind": "gm_turn", "message": "I still hold still.", "expect": [], "replies": [
                moves("strike", COMING),
                when(says("What now?"), "Shown to the player.",
                     json!([COMING, "card: come_closer", "What do you do?", COMING, "card: strike"])),
            ]}
        ]),
    )
    .await;
}
