//! An open question from the rules (a "Choice required" card) and the player's way past it, played
//! through the production session loop with scripted GM turns (`run_scenario`, the owner's
//! `scenario_owner`) on a small made-up Ruleset.

use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_agent::context_ledger::journal::{chain, genesis};
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_owner::ruleset_test_worker::scenario_owner;

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-set-aside-{name}-{}", std::process::id()));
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

/// A bet: a coin is spent, a die is rolled, and the player is asked whether to keep the roll.
/// `limit` is the most the roll may be for either answer to be accepted.
fn bet(name: &str, limit: i64) -> J {
    json!({
        "name": name, "family": "bet", "description": "Bet one coin on a die.",
        "configure": {"limit": limit},
        "capability": "example.coin-bets.play", "state_predicates": [], "turn_statuses": ["open"],
        "writers": ["dm"], "reference_availability": "included",
        "gameplay_resolution": "engine_family", "deterministic_part": null, "gm_part": null
    })
}

/// The ferry: a coin is spent and the player is asked where to sit before the crossing is rolled.
fn ferry() -> J {
    let mut action = bet("take_ferry", 0);
    action["family"] = "ferry".into();
    action["description"] = "Cross on the ferry.".into();
    action
}

/// A throw of the die, after which the player is offered to spend a stone and throw again. The
/// Ruleset declares the offer's "no"; `limit` of `0` refuses it.
fn throw(name: &str, limit: i64) -> J {
    let mut action = bet(name, limit);
    action["family"] = "throw".into();
    action["description"] = "Throw the die.".into();
    action
}

/// The enemy's blow: it takes 4 health, and the player is offered to spend a guard and lose only 1.
/// The Ruleset declares the "no" of each offer; `limit` is the most health the blow may leave, so
/// that `-1` refuses every answer.
fn blow(name: &str, limit: i64) -> J {
    let mut action = bet(name, limit);
    action["family"] = "blow".into();
    action["description"] = "An enemy hits the player.".into();
    action
}

/// The tide is let in, or held back.
fn signal(name: &str, tide: i64) -> J {
    let mut action = bet(name, 0);
    action["family"] = "signal".into();
    action["description"] = "Move the tide.".into();
    action["configure"] = json!({"tide": tide});
    action
}

/// The Ruleset's own automatic step: due while the tide is in, taken by the app and not by the Game
/// Master, and it asks the player a question. `limit` is the most stones the player may carry for
/// either answer to be accepted, so that `1` refuses both while the stone is still there.
fn tide(name: &str, limit: i64) -> J {
    let mut action = bet(name, limit);
    action["family"] = "tide".into();
    action["description"] = "The tide passes over the player.".into();
    action["state_predicates"] =
        json!([{"namespace": "example.coin-bets", "key": "state.tide", "equals": 1, "negated": false}]);
    action
}

/// The made-up Ruleset, packed as Builder packs one.
fn archive() -> Vec<u8> {
    let source = json!({
        "format": 1, "id": "example.coin-bets", "version": "1.0.0", "label": "Coin bets",
        "publisher": "Tests",
        "mechanic_families": {"bet": {
            "parameters": [],
            "pre_conditions": [{"condition": "state.coins > 0", "error": "No coins are left."}],
            "effects": [
                {"decrement": {"field": "state.coins", "amount": 1}},
                {"dice": {"expression": "1d6"}, "store_as": "_roll"},
                {"request_choice": {
                    "choice_id": "keep-roll", "prompt": "You rolled {_roll.total}. Keep it?",
                    "options": [{"id": "keep", "label": "Keep it"}, {"id": "double", "label": "Double it"}]
                }, "store_as": "_answer"},
                {"require": {"condition": "_roll.total <= {limit}", "error": "The table is closed."}},
                {"set": {"field": "state.shown", "value": "_roll.total"}}
            ],
            "narrative": {"success": "The bet is settled."}
        }, "ferry": {
            "parameters": [], "pre_conditions": [],
            "effects": [
                {"decrement": {"field": "state.coins", "amount": 1}},
                {"request_choice": {
                    "choice_id": "seat", "prompt": "Where do you sit?",
                    "options": [{"id": "bow", "label": "In the bow"}, {"id": "stern", "label": "In the stern"}]
                }, "store_as": "_seat"},
                {"dice": {"expression": "1d6"}, "store_as": "_roll"},
                {"set": {"field": "state.shown", "value": "_roll.total"}}
            ],
            "narrative": {"success": "The ferry lands."}
        }, "throw": {
            "parameters": [], "pre_conditions": [],
            "effects": [
                {"dice": {"expression": "1d6"}, "store_as": "_roll"},
                {"request_choice": {
                    "choice_id": "throw-again", "prompt": "You threw {_roll.total}. Spend a stone and throw again?",
                    "options": [{"id": "keep", "label": "Keep it"}, {"id": "again", "label": "Throw again"}],
                    "decline": "keep"
                }, "store_as": "_answer"},
                {"require": {"condition": "_answer == 'again' or {limit} > 0", "error": "That throw can't be kept."}},
                {"condition": "_answer == 'again'", "on_true": [
                    {"decrement": {"field": "state.stones", "amount": 1}},
                    {"dice": {"expression": "1d6"}, "store_as": "_roll"}
                ]},
                {"set": {"field": "state.shown", "value": "_roll.total"}}
            ],
            "narrative": {"success": "The die lies still."}
        }, "blow": {
            "parameters": [],
            "pre_conditions": [],
            "effects": [
                {"set": {"field": "_harm", "value": "4"}},
                {"request_choice": {
                    "choice_id": "raise-guard", "prompt": "Spend a guard and lose only 1 health?",
                    "options": [{"id": "guard", "label": "Spend it"}, {"id": "take", "label": "Take the blow"}],
                    "decline": "take"
                }, "store_as": "_guard"},
                {"condition": "_guard == 'guard'", "on_true": [
                    {"set": {"field": "_harm", "value": "1"}},
                    {"decrement": {"field": "state.guards", "amount": 1}}
                ]},
                {"request_choice": {
                    "choice_id": "hit-back", "prompt": "Hit back with your last stone?",
                    "options": [{"id": "keep", "label": "Keep it"}, {"id": "throw", "label": "Throw it"}],
                    "decline": "keep"
                }, "store_as": "_stone"},
                {"condition": "_stone == 'throw'", "on_true": [
                    {"decrement": {"field": "state.stones", "amount": 1}}
                ]},
                {"decrement": {"field": "state.health", "amount": "_harm"}},
                {"require": {"condition": "state.health <= {limit}", "error": "The blow can't land."}}
            ],
            "narrative": {"success": "The blow lands."}
        }, "signal": {
            "parameters": [], "pre_conditions": [],
            "effects": [{"set": {"field": "state.tide", "value": "{tide}"}}],
            "narrative": {"success": "The water moves."}
        }, "tide": {
            "parameters": [], "pre_conditions": [],
            "effects": [
                {"request_choice": {
                    "choice_id": "wade", "prompt": "The tide comes in. Wade through it?",
                    "options": [{"id": "wade", "label": "Wade"}, {"id": "wait", "label": "Wait"}]
                }, "store_as": "_wade"},
                {"require": {"condition": "state.stones < {limit}", "error": "The water is too deep."}},
                {"set": {"field": "state.tide", "value": "0"}}
            ],
            "narrative": {"success": "The tide is past."},
            "metadata": {"model_behavior": "required_engine_transition"}
        }},
        "public_actions": [
            bet("place_bet", 6), bet("rigged_bet", 0), ferry(), throw("throw_die", 1), throw("rigged_throw", 0), blow("enemy_strikes", 10), blow("rigged_strike", -1),
            signal("tide_comes", 1), signal("tide_goes", 0), tide("tide_turns", 1)
        ],
        "private_mechanics": [], "definitions": {}, "participant_artifacts": [],
        "state_schemas": [{"key": "state", "schema": {"type": "object"}, "references": []}],
        "ui_surfaces": [], "procedures": {}, "operating_guide": "Bets are settled by the rules."
    });
    let compiled = compile_ruleset_source(&serde_json::to_vec(&source).unwrap())
        .unwrap_or_else(|error| panic!("the made-up Ruleset compiles: {error:?}"));
    materialize_package_archive(&[compiled.draft]).unwrap().archive
}

fn says(text: &str) -> J {
    json!({"kind": "narration", "text": text})
}

fn coins(left: i64) -> J {
    json!({"subject": "state", "path": ["example.coin-bets.state", "coins"], "equals": left})
}

fn state(field: &str, value: i64) -> J {
    json!({"subject": "state", "path": ["example.coin-bets.state", field], "equals": value})
}

/// The scripted dice belong to the whole process, so one scenario plays at a time.
static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The scenario's steps played on three coins, one scripted die a bet; its whole result.
async fn play(name: &str, rolls: J, steps: J) -> J {
    play_and_read(name, rolls, steps, |_| ()).await.0
}

/// [`play`], and what `read` finds in the saved campaign afterwards.
async fn play_and_read<T>(
    name: &str,
    rolls: J,
    steps: J,
    read: impl FnOnce(&rusqlite::Connection) -> T,
) -> (J, T) {
    play_reopened(name, rolls, steps, |_| (), read).await
}

/// [`play_and_read`], with `reopened` given the saved campaign's file each time it is opened again.
async fn play_reopened<T>(
    name: &str,
    rolls: J,
    steps: J,
    reopened: impl Fn(&Path) + Sync + 'static,
    read: impl FnOnce(&rusqlite::Connection) -> T,
) -> (J, T) {
    let _one = ONE_AT_A_TIME.lock().await;
    let scratch = Scratch::new(name);
    let scenario = json!({
        "id": name, "description": name, "covers": [], "participants": [], "rolls": rolls,
        "initial_state": [{"key": "state", "value": {"coins": 3, "health": 10, "guards": 1, "stones": 1, "tide": 0}}], "steps": steps
    });
    let file = scratch.0.join("campaign.sqlite3");
    let (opened, saved_campaign) = (AtomicBool::new(false), file.clone());
    let owner = move |store: sylvia_store::StoreHandle, id: &str| {
        if opened.swap(true, Ordering::Relaxed) {
            reopened(&saved_campaign);
        }
        scenario_owner(store, id)
    };
    let result = J::Object(run_scenario(&archive(), scenario.as_object().unwrap(), &scratch.0, &owner).await);
    // Whatever happened to the question, the saved campaign passes the check Sylvia opens it with.
    let saved = rusqlite::Connection::open(&file).unwrap();
    if let Err(error) = sylvia_store::stored::verify_stored_authority(&saved) {
        panic!("{name}: the saved campaign can't be opened again: {error:?}\n{result:#}");
    }
    let found = read(&saved);
    (result, found)
}

/// The question is on the page.
fn asked() -> J {
    json!({"subject": "receipt", "path": ["choice", "choice_id"], "equals": "keep-roll"})
}

/// The player answers, and the rules refuse the answer with `code`. Nothing is spent.
fn answer_refused(option: &str, code: &str) -> J {
    json!({"kind": "resolve_choice", "option": option, "refused": code, "expect": [coins(3)]})
}

/// The Game Master's own operation for a question the player wants to go on without, called when the
/// player asked for that in words. No rules action is offered beside it.
fn sets_it_aside() -> J {
    json!({"kind": "tool", "tool": "set_question_aside", "arguments": {}, "expect_request": {
        "available_tools": ["set_question_aside"],
        "unavailable_tools": ["place_bet", "rigged_bet", "enemy_strikes", "tide_turns"]}})
}

/// Both answers are refused, and the player says so in words. The Game Master is offered the way out
/// and no rules action, because the rules take none until the question is settled; once it is, the
/// rules actions are back and the way out is gone. An answer rolls the question's own die again, so
/// each one uses one scripted die, and so does each answer tried before a rolled action is dropped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_can_be_set_aside_by_typing() {
    let four = json!({"sides": 6, "value": 4});
    let result = play(
        "typed-aside",
        json!([four, four, four, four, four, four, four, four]),
        json!([
            {"kind": "gm_turn", "message": "I bet a coin.",
             "replies": [{"kind": "tool", "tool": "rigged_bet", "arguments": {}}],
             "expect": [asked(), coins(3)]},
            answer_refused("keep", "mechanics_choice_resolution_failed"),
            answer_refused("double", "mechanics_choice_resolution_failed"),
            {"kind": "gm_turn", "message": "OOC: neither answer works. Skip it, I'd like a plain bet instead.",
             "replies": [
                sets_it_aside(),
                {"kind": "tool", "tool": "place_bet", "arguments": {}, "expect_request": {
                    "available_tools": ["place_bet"], "unavailable_tools": ["set_question_aside"],
                    "contains": ["the action has not happened"]}}],
             "expect": [
                asked(), coins(3),
                {"subject": "tool_results", "path": [0, "result", "status"], "equals": "question_set_aside"}]},
            {"kind": "resolve_choice", "option": "keep", "expect": [coins(2)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// Two offers declined in words, one message each: the blow goes on to its next offer, then lands, and
/// the Game Master reads its result as it would any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_can_be_declined_by_typing() {
    let result = play(
        "typed-offers",
        json!([]),
        json!([
            a_blow_is_asked_about("enemy_strikes"),
            {"kind": "gm_turn", "message": "OOC: no, skip that.",
             "replies": [sets_it_aside(),
                {"kind": "narration", "text": "There is one more thing to decide.",
                 "expect_request": {"available_tools": ["set_question_aside"], "contains": ["Hit back with your last stone?"]}}],
             "expect": [state("health", 10), state("guards", 1)]},
            {"kind": "gm_turn", "message": "OOC: skip that too.",
             "replies": [sets_it_aside(),
                {"kind": "narration", "text": "The blow lands.",
                 "expect_request": {"unavailable_tools": ["set_question_aside"], "contains": [
                    "\"status\":\"committed\",\"tool\":\"enemy_strikes\"", "\"set_aside\":{\"action\":\"declined\""]}}],
             "expect": [state("health", 6), state("guards", 1), state("stones", 1)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The Ruleset's own automatic step asks a question no answer settles. The player types first: the step
/// is not tried again beside its open question, so the message is answered. Set aside, the step is not
/// repeated by itself: the Game Master is told and may take it when play needs it, which works once
/// what stood in its way is gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_automatic_step_set_aside_goes_to_the_game_master() {
    let wade = || json!({"subject": "receipt", "path": ["choice", "choice_id"], "equals": "wade"});
    let result = play(
        "automatic-aside",
        json!([]),
        json!([
            {"kind": "gm_turn", "message": "I wait on the beach.",
             "replies": [{"kind": "tool", "tool": "tide_comes", "arguments": {}}],
             "expect": [state("tide", 1), wade()]},
            {"kind": "resolve_choice", "option": "wade", "refused": "mechanics_choice_resolution_failed",
             "expect": [state("tide", 1)]},
            {"kind": "gm_turn", "message": "OOC: what is this about?",
             "replies": [{"kind": "narration", "text": "The tide is in.",
                "expect_request": {"available_tools": ["set_question_aside"], "unavailable_tools": ["tide_turns"]}}],
             "expect": [state("tide", 1)]},
            {"kind": "set_choice_aside", "expect": [
                state("tide", 1), receipt(json!(["result", "set_aside", "action"]), json!("dropped"))]},
            {"kind": "reopen"},
            {"kind": "gm_turn", "message": "I look for my boat.",
             "replies": [{"kind": "narration", "text": "The boat is dry.",
                "expect_request": {"available_tools": ["tide_turns", "tide_goes"],
                    "contains": ["Sylvia does not take it again by itself"]}}],
             "expect": [state("tide", 1)]},
            {"kind": "gm_turn", "message": "I walk up the beach, away from the water.",
             "replies": [{"kind": "tool", "tool": "tide_goes", "arguments": {}}, says("The water falls back.")],
             "expect": [state("tide", 0), state("stones", 1), state("health", 10)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The player types instead of clicking, and the Game Master answers and saves a note.
fn typed_beside_the_question(sees: &str, expect: J) -> J {
    json!({"kind": "gm_turn", "message": format!("First I look for {sees}."),
     "replies": [
        {"kind": "tool", "tool": "update_campaign_file", "arguments": {
            "state_change": "changed", "state_change_summary": format!("The player has seen {sees}."),
            "scenes": [{"summary": format!("A room with {sees}.")}],
            "revised_player_facing_response": [says(&format!("You find {sees}."))]}}],
     "expect": expect})
}

fn a_bet_is_asked_about_with(left: i64) -> J {
    json!({"kind": "gm_turn", "message": "I bet a coin.",
     "replies": [{"kind": "tool", "tool": "place_bet", "arguments": {}}], "expect": [asked(), coins(left)]})
}

fn a_bet_is_asked_about() -> J {
    a_bet_is_asked_about_with(3)
}

/// The player types instead of clicking, and the Game Master only answers.
fn typed_and_nothing_saved() -> J {
    json!({"kind": "gm_turn", "message": "OOC: what happens if I double it?",
     "replies": [says("The stake is doubled.")], "expect": [coins(3)]})
}

/// The bet's answer is accepted: its coin is spent once, and the die the player saw is the one kept.
fn answer_accepted(option: &str) -> J {
    json!({"kind": "resolve_choice", "option": option, "expect": [
        receipt(json!(["status"]), json!("committed")), coins(2), state("shown", 4)]})
}

/// The player types before answering and the Game Master saves notes, twice in a row. The question is
/// still open, on its own page card, after Sylvia is closed and opened again too, and either answer
/// is accepted and paid for once. With the old check (nothing at all may have been saved since the
/// question) every answer here is refused with `stale_revision`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_can_still_be_answered_after_typed_messages_and_notes() {
    let four = json!({"sides": 6, "value": 4});
    for option in ["keep", "double"] {
        let result = play(
            &format!("typed-then-{option}"),
            json!([four, four, four, four]),
            json!([
                a_bet_is_asked_about(),
                typed_beside_the_question("a table", json!([coins(3),
                    {"subject": "tool_results", "path": [0, "result", "status"], "equals": "campaign_file_updated"}])),
                typed_and_nothing_saved(),
                typed_beside_the_question("a door", json!([coins(3)])),
                {"kind": "reopen"},
                answer_accepted(option),
                {"kind": "reopen"},
                a_bet_is_asked_about_with(2),
                {"kind": "resolve_choice", "option": "keep", "expect": [coins(1)]},
            ]),
        )
        .await;
        assert_eq!(result["status"], "passed", "{option}: {result:#}");
    }
}

/// An offer in the middle of an action, answered after a note: the next question comes, a note is
/// saved beside that one too, and the whole action is settled once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_note_beside_each_of_two_questions_loses_neither() {
    let note = |sees| typed_beside_the_question(sees, json!([state("health", 10)]));
    let result = play(
        "note-beside-each",
        json!([]),
        json!([
            a_blow_is_asked_about("enemy_strikes"),
            note("a chair"),
            {"kind": "resolve_choice", "option": "guard",
             "expect": [receipt(json!(["choice", "choice_id"]), json!("hit-back"))]},
            note("a lamp"),
            {"kind": "resolve_choice", "option": "throw",
             "expect": [state("health", 9), state("guards", 0), state("stones", 0)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The rules come to a different question than the one on the card (here the die they roll again is
/// not the one the player saw). Every answer is refused, nothing is spent, and setting the question
/// aside is the way out. No dice are shown as dropped, because these are not the ones asked about.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_to_a_question_the_rules_no_longer_ask_is_refused() {
    let (four, five) = (json!({"sides": 6, "value": 4}), json!({"sides": 6, "value": 5}));
    let result = play(
        "question-changed",
        json!([four, five, five, five]),
        json!([
            a_bet_is_asked_about(),
            typed_beside_the_question("a table", json!([coins(3)])),
            answer_refused("keep", "mechanics_choice_resolution_failed"),
            {"kind": "set_choice_aside", "expect": [
                coins(3), receipt(json!(["result", "set_aside", "action"]), json!("dropped"))]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The receipt of the action whose question was set aside.
fn receipt(path: J, value: J) -> J {
    json!({"subject": "receipt", "path": path, "equals": value})
}

/// The player sets the question of a bet aside. The bet has not happened: the coin is still there,
/// and the saved entry says so and shows the die that was dropped.
fn the_bet_is_dropped() -> J {
    json!({"kind": "set_choice_aside", "expect": [
        coins(3),
        receipt(json!(["status"]), json!("failed")),
        receipt(json!(["result", "code"]), json!("question_set_aside")),
        receipt(json!(["result", "set_aside", "action"]), json!("dropped")),
        receipt(json!(["result", "set_aside", "question", "prompt"]), json!("You rolled 4. Keep it?")),
        receipt(json!(["result", "set_aside", "dice"]), json!([{"sides": 6, "value": 4}])),
    ]})
}

/// A new bet is asked about, answered, and spends its coin once.
fn play_goes_on() -> [J; 2] {
    let spent = json!([receipt(json!(["status"]), json!("committed")), coins(2), state("shown", 4)]);
    [a_bet_is_asked_about(), json!({"kind": "resolve_choice", "option": "keep", "expect": spent})]
}

/// The question whose every answer is refused, with the way out: set aside, and play goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_the_rules_refuse_to_settle_can_be_set_aside() {
    let four = json!({"sides": 6, "value": 4});
    let [bet_again, answer] = play_goes_on();
    let result = play(
        "refused-then-aside",
        json!([four, four, four, four, four, four, four]),
        json!([
            {"kind": "gm_turn", "message": "I bet a coin.",
             "replies": [{"kind": "tool", "tool": "rigged_bet", "arguments": {}}],
             "expect": [asked(), coins(3)]},
            answer_refused("keep", "mechanics_choice_resolution_failed"),
            the_bet_is_dropped(),
            bet_again,
            answer,
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The ferry's question comes before anything is rolled.
fn a_seat_is_asked_about() -> J {
    json!({"kind": "gm_turn", "message": "I take the ferry.",
     "replies": [{"kind": "tool", "tool": "take_ferry", "arguments": {}}],
     "expect": [receipt(json!(["choice", "choice_id"]), json!("seat")), coins(3)]})
}

fn the_crossing_is_dropped() -> J {
    json!({"kind": "set_choice_aside", "expect": [
        coins(3),
        receipt(json!(["status"]), json!("failed")),
        receipt(json!(["result", "set_aside", "action"]), json!("dropped")),
        receipt(json!(["result", "set_aside", "dice"]), json!([])),
    ]})
}

/// A question that could have been answered, set aside instead. Nothing was rolled before it, so no
/// roll is taken back; the coin is still there, and the next crossing spends it once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_before_any_roll_can_be_set_aside() {
    let result = play(
        "answerable-aside",
        json!([{"sides": 6, "value": 4}]),
        json!([
            a_seat_is_asked_about(),
            the_crossing_is_dropped(),
            {"kind": "reopen", "expect": [coins(3)]},
            a_seat_is_asked_about(),
            {"kind": "resolve_choice", "option": "bow", "expect": [
                receipt(json!(["status"]), json!("committed")), coins(2), state("shown", 4)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The player has seen the bet's die and an answer works, so the roll stands: setting the question
/// aside is refused from the card, after closing and opening too, and in words to the Game Master, who
/// reads why. The question is still there and its answer spends the coin once, on the die they saw.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_roll_the_player_has_seen_is_not_taken_back() {
    let four = json!({"sides": 6, "value": 4});
    let refused = || json!({"kind": "set_choice_aside", "refused": "roll_stands", "expect": [coins(3)]});
    let result = play(
        "roll-stands",
        // Asked; each refusal rolls up to the question and tries its first answer; the answer.
        json!([four, four, four, four, four, four, four, four]),
        json!([
            a_bet_is_asked_about(),
            refused(),
            {"kind": "reopen"},
            refused(),
            {"kind": "gm_turn", "message": "OOC: take that bet back.",
             "replies": [sets_it_aside(),
                {"kind": "narration", "text": "The die is cast: keep it, or double it.",
                 "expect_request": {"available_tools": ["set_question_aside"], "contains": [
                    "roll_stands", "The dice are already rolled, so the roll stands"]}}],
             "expect": [coins(3)]},
            answer_accepted("keep"),
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// An offer made after a roll, with its "no" declared: set aside, the roll stands and the action
/// finishes without the offer. Where the rules refuse the "no" and take the other answer, the roll
/// still isn't taken back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_after_a_roll_is_declined_and_the_roll_stands() {
    let throws = |tool: &str| {
        json!({"kind": "gm_turn", "message": "I throw the die.",
            "replies": [{"kind": "tool", "tool": tool, "arguments": {}}],
            "expect": [receipt(json!(["choice", "choice_id"]), json!("throw-again"))]})
    };
    let (two, five) = (json!({"sides": 6, "value": 2}), json!({"sides": 6, "value": 5}));
    let result = play(
        "offer-after-a-roll",
        // Thrown and kept. Thrown again: the "no" tried, the roll read, both answers tried, answered.
        json!([two, two, two, two, two, two, two, five, two, five]),
        json!([
            throws("throw_die"),
            {"kind": "set_choice_aside", "expect": [
                receipt(json!(["status"]), json!("committed")),
                receipt(json!(["result", "set_aside", "action"]), json!("declined")),
                state("shown", 2), state("stones", 1)]},
            throws("rigged_throw"),
            {"kind": "set_choice_aside", "refused": "roll_stands", "expect": [state("stones", 1)]},
            {"kind": "resolve_choice", "option": "again", "expect": [state("shown", 5), state("stones", 0)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

fn a_blow_is_asked_about(tool: &str) -> J {
    json!({"kind": "gm_turn", "message": "I hold my ground.",
     "replies": [{"kind": "tool", "tool": tool, "arguments": {}}],
     "expect": [receipt(json!(["choice", "choice_id"]), json!("raise-guard")), state("health", 10)]})
}

/// Two offers inside an enemy's blow, both set aside. The blow still lands, whole, and nothing of the
/// player's is spent; the saved result says which offers were set aside.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_inside_an_enemys_blow_is_declined_and_the_blow_lands() {
    let result = play(
        "offers-aside",
        json!([]),
        json!([
            a_blow_is_asked_about("enemy_strikes"),
            {"kind": "set_choice_aside", "expect": [
                receipt(json!(["choice", "choice_id"]), json!("hit-back")), state("health", 10), state("guards", 1)]},
            {"kind": "set_choice_aside", "expect": [
                receipt(json!(["status"]), json!("committed")),
                receipt(json!(["result", "set_aside", "action"]), json!("declined")),
                receipt(json!(["result", "mechanics_choice_answers", 0, "set_aside"]), json!(true)),
                state("health", 6), state("guards", 1), state("stones", 1)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// An offer whose "no" the rules refuse as well: the whole blow has not happened, and the saved entry
/// says that the rules refused to go on without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_offer_the_rules_refuse_to_decline_drops_the_whole_blow() {
    let result = play(
        "offer-stuck",
        json!([]),
        json!([
            a_blow_is_asked_about("rigged_strike"),
            {"kind": "resolve_choice", "option": "guard",
             "expect": [receipt(json!(["choice", "choice_id"]), json!("hit-back"))]},
            {"kind": "set_choice_aside", "expect": [
                receipt(json!(["result", "set_aside", "action"]), json!("dropped")),
                receipt(json!(["result", "set_aside", "decline_refused"]), json!("The blow can't land")),
                state("health", 10), state("guards", 1), state("stones", 1)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The player typed a message first and a note was saved; setting aside still works.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_can_be_set_aside_after_a_typed_message() {
    let result = play(
        "typed-then-aside",
        json!([]),
        json!([
            a_seat_is_asked_about(),
            typed_beside_the_question("a table", json!([coins(3)])),
            the_crossing_is_dropped()
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// What the Game Master's requests were built from, in the order they were sent: each request's own
/// new part, with why it started the history again if it did. Requests sent while a question was open
/// have a history of their own and are left out.
fn requests_sent(saved: &rusqlite::Connection) -> Vec<J> {
    requests_of(saved, |request| request["context_owner"]["open_question"].is_null())
}

/// The saved requests that `which` picks.
fn requests_of(saved: &rusqlite::Connection, which: impl Fn(&J) -> bool) -> Vec<J> {
    let mut rows = saved
        .prepare("SELECT content_json FROM agent_session_messages ORDER BY session_id, sequence")
        .unwrap();
    let rows = rows.query_map([], |row| row.get::<_, String>(0)).unwrap();
    rows.map(|row| serde_json::from_str::<J>(&row.unwrap()).unwrap())
        .filter(|record| record["kind"] == "gm_wire_journal" && which(record))
        .collect()
}

/// Every request goes on from the whole history of the one before, and what the last one carries tells
/// each of `once` once. Claude Code keeps its own records of a request, which these plays don't have, so
/// its history is built again each time. The whole history the last request carries is returned.
fn assert_told_once<'a>(name: &str, requests: &'a [J], once: &[&str]) -> Vec<&'a J> {
    let mut history: Vec<&J> = Vec::new();
    for (index, request) in requests.iter().enumerate() {
        let kept = usize::try_from(request["base_count"].as_u64().unwrap()).unwrap();
        if name.contains("claude_code") {
            history.truncate(kept);
        }
        assert_eq!(kept, history.len(), "{name}: request {index} starts again: {}", request["reset"]);
        history.extend(request["entries"].as_array().unwrap());
    }
    for words in once {
        let told: Vec<&&J> = history
            .iter()
            .filter(|entry| entry["c"] == "conversation")
            .filter(|entry| entry["m"]["content"].as_str().is_some_and(|text| text.contains(words)))
            .collect();
        assert_eq!(told.len(), 1, "{name}: {words:?} is told in {told:#?}");
    }
    history
}

/// How often `history` holds `words`, in messages, calls and results.
fn times_said(history: &[&J], words: &str) -> usize {
    history.iter().map(|entry| entry["m"].to_string().matches(words).count()).sum()
}

/// Every kind of connection a Game Master's request goes out on.
const CONNECTIONS: [&str; 7] = [
    "chat_completions",
    "responses",
    "anthropic_messages",
    "claude_code",
    "codex_app_server",
    "gemini_generate_content",
    "ollama",
];

/// The player says something, and the Game Master answers in words after reading each of `reads`.
fn talks_on(message: &str, reads: &[&str]) -> J {
    json!({"kind": "gm_turn", "message": message, "expect": [], "replies": [
        {"kind": "narration", "text": "The table nods.", "expect_request": {"contains": reads}}]})
}

/// The player acts, the rules ask a question before the Game Master has said a word, and the player
/// answers it, also after typing beside it. Every later request carries what the player said, the
/// action and what the answer brought, once, and goes on from the request before. Without the fix the
/// message and the action are in no later request, and the next one is sent from the start.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_remembers_a_message_that_led_to_a_question() {
    let four = json!({"sides": 6, "value": 4});
    let answer = "\"player_answer\":{\"answer\":\"keep\",\"question\":\"keep-roll\"}";
    let answered = ["I bet a coin.", answer];
    // The reply carries one action out before the one that asks.
    let mut bet = a_bet_is_asked_about();
    bet["replies"]
        .as_array_mut()
        .unwrap()
        .insert(0, json!({"kind": "tool", "tool": "tide_goes", "arguments": {}}));
    let plays = CONNECTIONS.map(|connection| (connection, false)).into_iter().chain([(CONNECTIONS[0], true)]);
    for (connection, beside) in plays {
        let name = format!("remembered-{connection}{}", if beside { "-typed" } else { "" });
        let mut steps = vec![talks_on("Good evening.", &[]), bet.clone()];
        if beside {
            steps.push(talks_on(
                "OOC: what happens if I keep it?",
                &["I bet a coin.", "\"status\":\"awaiting_choice\"", "You rolled 4. Keep it?"],
            ));
        }
        steps.extend([
            json!({"kind": "resolve_choice", "option": "keep", "expect": [coins(2), state("shown", 4)]}),
            talks_on("I take my winnings.", &answered),
            json!({"kind": "reopen"}),
            talks_on("I leave the table.", &answered),
        ]);
        for step in &mut steps {
            for reply in step.get_mut("replies").and_then(J::as_array_mut).into_iter().flatten() {
                reply["connection"] = json!(connection);
            }
        }
        let (result, requests) =
            play_and_read(&name, json!([four, four]), J::Array(steps), requests_sent).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        assert_told_once(
            &name,
            &requests,
            &["Good evening.", "I bet a coin.", "\"tool\":\"tide_goes\"", answer, "I take my winnings."],
        );
    }
}

/// The model service fails while the Game Master answers `message`, after `done`.
fn reply_fails(message: &str, done: &[&str]) -> J {
    let mut replies: Vec<J> =
        done.iter().map(|tool| json!({"kind": "tool", "tool": tool, "arguments": {}})).collect();
    replies.push(json!({"kind": "fail"}));
    json!({"kind": "gm_turn", "message": message, "fails": true, "replies": replies,
        "expect": [receipt(json!(["retry_offered"]), json!(true))]})
}

/// The player presses Retry, and the Game Master answers with `reply`.
fn retried(reply: J) -> J {
    json!({"kind": "gm_turn", "retry": true, "replies": [reply],
        "expect": [receipt(json!(["retried"]), json!(true))]})
}

/// A reply fails and the player presses Retry. Later requests carry the message with the actions of both
/// tries and the words the player read, also when the Retry ends at a question, and each goes on
/// from the one before. Without the fix the message, its actions and its reply are in none of them, and
/// the next request is sent from the start. The reply's words are carried as often as after the same
/// turn without a Retry.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_remembers_a_message_whose_reply_was_retried() {
    let four = json!({"sides": 6, "value": 4});
    let words = "The dealer waves back.";
    let waves_back = || json!({"kind": "narration", "text": words});
    let told = ["I wave to the dealer.", words];
    let after_an_action = ["I wave to the dealer.", "\"tool\":\"tide_goes\"", words];
    let answered = ["I bet a coin.", "\"player_answer\":{\"answer\":\"keep\",\"question\":\"keep-roll\"}"];
    let bets = json!({"kind": "tool", "tool": "place_bet", "arguments": {}});
    let keeps = json!({"kind": "resolve_choice", "option": "keep", "expect": [coins(2), state("shown", 4)]});
    let plays: [(&str, J, Vec<J>, &[&str]); 3] = [
        ("retried", json!([]), vec![reply_fails(told[0], &[]), retried(waves_back())], &told),
        (
            "retried-after-an-action",
            json!([]),
            vec![reply_fails(told[0], &["tide_goes"]), retried(waves_back())],
            &after_an_action,
        ),
        (
            "retried-to-a-question",
            json!([four, four]),
            vec![reply_fails(answered[0], &[]), retried(bets), keeps],
            &answered,
        ),
    ];
    for (name, rolls, retried, reads) in plays {
        // The same turn when nothing fails.
        let mut as_usual = json!({"kind": "gm_turn", "message": retried[0]["message"], "expect": [],
            "replies": retried[0]["replies"]});
        *as_usual["replies"].as_array_mut().unwrap().last_mut().unwrap() = waves_back();
        let mut said = Vec::new();
        for mut steps in [retried, vec![as_usual]] {
            steps.extend([
                talks_on("I take my seat.", reads),
                json!({"kind": "reopen"}),
                talks_on("I leave the table.", reads),
            ]);
            let (result, requests) = play_and_read(name, rolls.clone(), J::Array(steps), requests_sent).await;
            assert_eq!(result["status"], "passed", "{name}: {result:#}");
            // The Game Master's own words are also in the call that settled them, and in its result.
            let once: Vec<&str> = reads.iter().copied().filter(|read| *read != words).collect();
            let history = assert_told_once(name, &requests, &[&once[..], &["I take my seat."]].concat());
            said.push(times_said(&history, words));
            if !reads.contains(&words) {
                // A Retry that ends at a question has no words to compare.
                break;
            }
        }
        println!("{name}: the reply's words, after a Retry and without one: {said:?}");
        assert!(
            said.iter().all(|times| *times == said[0]) && (said[0] > 0) == reads.contains(&words),
            "{name}: {said:?}"
        );
    }
}

/// A reply fails, and the next one ends at a question from the rules: the player pressed Retry, or sent
/// another message instead. The Game Master reads the question as it does when nothing failed: with the
/// action that asked it, never as words of its own, which it could take for a question it has just asked.
/// The same holds while the question is open and the player types beside it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_after_a_failed_reply_is_not_told_as_the_game_masters_words() {
    let four = json!({"sides": 6, "value": 4});
    let (text, answer) = ("You rolled 4. Keep it?", "\"player_answer\":{\"answer\":\"keep\"");
    let mut again = a_bet_is_asked_about();
    again["redirect"] = json!(true);
    again["discard"] = json!(true);
    let bets = json!({"kind": "tool", "tool": "place_bet", "arguments": {}});
    let plays = [
        ("question-as-usual", vec![a_bet_is_asked_about()]),
        ("question-after-a-retry", vec![reply_fails("I bet a coin.", &[]), retried(bets)]),
        ("question-after-another-message", vec![reply_fails("I wait.", &[]), again]),
    ];
    let mut told = Vec::new();
    for (name, mut steps) in plays {
        steps.extend([
            talks_on("OOC: what happens if I keep it?", &["I bet a coin."]),
            json!({"kind": "resolve_choice", "option": "keep", "expect": [coins(2), state("shown", 4)]}),
            talks_on("I take my seat.", &[answer]),
            json!({"kind": "reopen"}),
            talks_on("I leave the table.", &[answer]),
        ]);
        let all_requests = |saved: &rusqlite::Connection| requests_of(saved, |_| true);
        let (result, requests) =
            play_and_read(name, json!([four, four]), J::Array(steps), all_requests).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        let content = |entry: &J| entry["m"]["content"].as_str().unwrap_or_default().to_owned();
        let (mut asked, mut answered) = (0, 0);
        for request in &requests {
            for entry in request["entries"].as_array().unwrap() {
                let own_words = entry["m"]["role"] == "assistant" && content(entry).contains(text);
                assert!(!own_words, "{name}: {entry:#}");
                // A request sent while the question is open has a history of its own.
                if request["context_owner"]["open_question"].is_null() {
                    asked += content(entry).matches(text).count();
                    answered += content(entry).matches(answer).count();
                }
            }
        }
        told.push((name, asked, answered));
    }
    println!("the question's text and its answer in the requests after it: {told:?}");
    assert!(told.iter().all(|(_, asked, answered)| *asked == told[0].1 && *answered == 1), "{told:?}");
}

/// Writes the campaign's saved request history as 0.4.2 left it: without what `lost` names.
fn lose_from_history(file: &Path, lost: &str) {
    let saved = rusqlite::Connection::open(file).unwrap();
    let mut rows =
        saved.prepare("SELECT rowid, content_json FROM agent_session_messages ORDER BY sequence").unwrap();
    let rows: Vec<(i64, String)> =
        rows.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect();
    let mut heads: HashMap<String, (usize, String)> = HashMap::new();
    let mut left_out = 0;
    for (row, content) in rows {
        let mut record: J = serde_json::from_str(&content).unwrap();
        if record["kind"] != "gm_wire_journal" {
            continue;
        }
        let (count, head) = heads
            .entry(format!("{} {}", record["epoch"], record["generation"]))
            .or_insert_with(|| (0, genesis(record["epoch"].as_str().unwrap(), &record["generation"])));
        let mut entries = record["entries"].as_array().unwrap().clone();
        let before = entries.len();
        entries.retain(|entry| !entry["k"].as_str().is_some_and(|key| key.contains(lost)));
        left_out += before - entries.len();
        record["base_count"] = json!(count);
        record["previous_head"] = json!(head);
        *head = chain(head, &entries);
        *count += entries.len();
        record["head"] = json!(head);
        record["entries"] = J::Array(entries);
        let content = sylvia_base::json::dumps(&record, sylvia_base::json::Dump::CANONICAL);
        saved
            .execute("UPDATE agent_session_messages SET content_json = ?1 WHERE rowid = ?2", (content, row))
            .unwrap();
    }
    assert!(left_out > 0, "nothing in the saved history names {lost}");
}

/// Campaigns saved by 0.4.2, whose request history lacks a message with its reply after a Retry, or only
/// the action when the Game Master wrote words before the question. The first request after opening one
/// holds what was lost, where it was said and done, and the requests after it go on from that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_older_save_gets_back_what_its_history_lost() {
    let four = json!({"sides": 6, "value": 4});
    let waves_back = json!({"kind": "narration", "text": "The dealer waves back."});
    let told = ["I wave to the dealer.", "The dealer waves back."];
    let answered = ["I bet a coin.", "\"player_answer\":{\"answer\":\"keep\",\"question\":\"keep-roll\"}"];
    let mut bets = a_bet_is_asked_about();
    bets["replies"][0]["text"] = json!("The table goes quiet.");
    let keeps = json!({"kind": "resolve_choice", "option": "keep", "expect": [coins(2), state("shown", 4)]});
    let plays = [
        (
            "lost-at-a-retry",
            json!([]),
            [reply_fails(told[0], &[]), retried(waves_back)],
            "scenario-message-0",
            told,
        ),
        ("lost-at-a-question", json!([four, four]), [bets, keeps], "scenario-call-0-", answered),
    ];
    for (name, rolls, begins, lost, reads) in plays {
        let mut steps = Vec::from(begins);
        steps.extend([
            talks_on("I take my seat.", &[]),
            json!({"kind": "reopen"}),
            talks_on("I leave the table.", &reads),
            talks_on("I walk home.", &reads),
        ]);
        let forget = move |file: &Path| lose_from_history(file, lost);
        let (result, requests) = play_reopened(name, rolls, J::Array(steps), forget, requests_sent).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        let restored = |request: &J| request["reset"] == "message_restored";
        assert_eq!(requests.iter().filter(|request| restored(request)).count(), 1, "{name}");
        let from = requests.iter().position(restored).unwrap();
        assert_told_once(name, &requests[from..], &[reads[0], "I take my seat.", "I leave the table."]);
        let said: Vec<&str> = requests[from]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|entry| entry["k"].as_str()?.strip_prefix("user:"))
            .collect();
        assert!(said.is_sorted() && said.len() == 3, "{name}: {said:?}");
    }
}

/// The Game Master opens the campaign with an action that asks the player a question. Later requests
/// carry that action and what the answer brought, once. Without the fix neither is in any of them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_remembers_an_opening_that_led_to_a_question() {
    let four = json!({"sides": 6, "value": 4});
    let answered = ["\"player_answer\":{\"answer\":\"keep\",\"question\":\"keep-roll\"}"];
    let steps = json!([
        {"kind": "gm_turn", "opening": true, "expect": [asked()],
         "replies": [{"kind": "tool", "tool": "place_bet", "arguments": {}}]},
        {"kind": "resolve_choice", "option": "keep", "expect": [coins(2), state("shown", 4)]},
        talks_on("I take my seat.", &answered),
        {"kind": "reopen"},
        talks_on("I leave the table.", &answered),
    ]);
    let (result, requests) =
        play_and_read("opened-with-a-question", json!([four, four]), steps, requests_sent).await;
    assert_eq!(result["status"], "passed", "{result:#}");
    assert_told_once("opened-with-a-question", &requests, &[answered[0], "I take my seat."]);
}

/// The player answers on the card while the Game Master is still replying to a message typed beside the
/// question. The rest of that reply, and every later request, carries the answer and what it brought, and
/// none calls the question open. That reply had been given it as open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_is_told_an_answer_given_while_it_replies() {
    let four = json!({"sides": 6, "value": 4});
    let answered = ["I bet a coin.", "\"player_answer\":{\"answer\":\"keep\",\"question\":\"keep-roll\"}"];
    let mut at_work = sets_it_aside();
    at_work["player_chooses"] = json!("keep");
    let steps = json!([
        a_bet_is_asked_about(),
        {"kind": "gm_turn", "message": "OOC: what happens if I keep it?", "expect": [coins(2)], "replies": [
            at_work,
            {"kind": "narration", "text": "You keep it.",
             "expect_request": {"contains": answered, "omits": ["has not answered yet"]}}]},
        talks_on("I take my winnings.", &answered),
        {"kind": "reopen"},
        talks_on("I leave the table.", &answered),
    ]);
    let (result, requests) =
        play_and_read("answered-meanwhile", json!([four, four]), steps, requests_sent).await;
    assert_eq!(result["status"], "passed", "{result:#}");
    assert_told_once("answered-meanwhile", &requests, &[answered[0], answered[1], "I take my winnings."]);
    assert!(!J::from(requests).to_string().contains("has not answered yet"));
}

/// The same with the question set aside, on its card or in words: the Game Master reads what the player
/// had asked for and that it did not happen, and no request after that calls the question open. In words,
/// it is settled in the middle of a reply that was given it as open.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_remembers_a_message_whose_question_was_set_aside() {
    let dropped = ["I take the ferry.", "\"code\":\"question_set_aside\"", "the action has not happened"];
    let in_words = json!({"kind": "gm_turn", "message": "OOC: no, skip that.", "expect": [], "replies": [
        sets_it_aside(),
        {"kind": "narration", "text": "The ferry leaves.", "expect_request": {"contains": dropped}}]});
    for (name, aside) in [("remembered-aside", the_crossing_is_dropped()), ("remembered-in-words", in_words)]
    {
        let steps = json!([
            a_seat_is_asked_about(),
            aside,
            talks_on("I'd rather walk.", &dropped),
            {"kind": "reopen"},
            talks_on("I follow the river.", &dropped),
        ]);
        let (result, requests) = play_and_read(name, json!([]), steps, requests_sent).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        assert_told_once(name, &requests, &["I take the ferry.", dropped[1], "I'd rather walk."]);
        assert!(!J::from(requests).to_string().contains("has not answered yet"), "{name}");
    }
}
