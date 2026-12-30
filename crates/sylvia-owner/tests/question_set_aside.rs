//! An open question from the rules (a "Choice required" card) and the player's way past it, played
//! through the production session loop with scripted GM turns (`run_scenario`, the owner's
//! `scenario_owner`) on a small made-up Ruleset. Also a step the Ruleset takes by itself and its own
//! rules refuse.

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
        // Two plays may have one name and run at once: each has a folder of its own.
        static MADE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let made = MADE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("sylvia-set-aside-{name}-{}-{made}", std::process::id()));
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

/// Another automatic step, due while the tide stands at `tide`; it asks nothing.
fn wave(name: &str, family: &str, tide: i64) -> J {
    let mut action = signal(name, tide);
    action["family"] = family.into();
    action["configure"] = json!({});
    action["description"] = "The water moves by itself.".into();
    action["state_predicates"] =
        json!([{"namespace": "example.coin-bets", "key": "state.tide", "equals": tide, "negated": false}]);
    action
}

/// What the Game Master can do about the undertow.
fn drop_stone() -> J {
    let mut action = signal("drop_stone", 0);
    action["family"] = "drop".into();
    action["configure"] = json!({});
    action["description"] = "Let the stone go.".into();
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
        }, "undertow": {
            "parameters": [], "pre_conditions": [],
            "effects": [
                {"require": {"condition": "state.stones == 0", "error": "The player still holds a stone."}},
                {"set": {"field": "state.tide", "value": "0"}}
            ],
            "narrative": {"success": "The undertow is past."},
            "metadata": {"model_behavior": "required_engine_transition"}
        }, "whirlpool": {
            "parameters": [], "pre_conditions": [],
            "effects": [{"increment": {"field": "state.sky", "amount": 1}}],
            "narrative": {"success": "The whirlpool is past."},
            "metadata": {"model_behavior": "required_engine_transition"}
        }, "riptide": {
            "parameters": [{"name": "depth", "type": "integer", "source": "gm_judgment", "required": true}], "pre_conditions": [],
            "effects": [{"set": {"field": "state.tide", "value": "depth"}}],
            "narrative": {"success": "The riptide is past."},
            "metadata": {"model_behavior": "required_engine_transition"}
        }, "drop": {
            "parameters": [], "pre_conditions": [],
            "effects": [{"set": {"field": "state.stones", "value": "0"}}],
            "narrative": {"success": "The stone falls."}
        }},
        "public_actions": [
            bet("place_bet", 6), bet("rigged_bet", 0), ferry(), throw("throw_die", 1), throw("rigged_throw", 0), blow("enemy_strikes", 10), blow("rigged_strike", -1),
            signal("tide_comes", 1), signal("tide_goes", 0), tide("tide_turns", 1),
            drop_stone(),
            signal("undertow_comes", 2), wave("undertow_turns", "undertow", 2),
            signal("waves_cross", 3), wave("first_wave", "undertow", 3), wave("second_wave", "undertow", 3),
            signal("whirlpool_comes", 4), wave("whirlpool_turns", "whirlpool", 4),
            signal("riptide_comes", 5), wave("riptide_turns", "riptide", 5)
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
    play_in(&Scratch::new(name), name, rolls, steps).await
}

/// [`play`] in a folder that outlives it.
async fn play_in(scratch: &Scratch, name: &str, rolls: J, steps: J) -> J {
    play_and_look(scratch, name, rolls, steps, |_| {}).await
}

/// [`play`], with a look at the saved campaign afterwards.
async fn play_saved(name: &str, rolls: J, steps: J, look: impl FnOnce(&rusqlite::Connection)) -> J {
    play_and_look(&Scratch::new(name), name, rolls, steps, look).await
}

async fn play_and_look(
    scratch: &Scratch,
    name: &str,
    rolls: J,
    steps: J,
    look: impl FnOnce(&rusqlite::Connection),
) -> J {
    let _one = ONE_AT_A_TIME.lock().await;
    let scenario = json!({
        "id": name, "description": name, "covers": [], "participants": [], "rolls": rolls,
        "initial_state": [{"key": "state", "value": {"coins": 3, "health": 10, "guards": 1, "stones": 1, "tide": 0, "sky": "grey"}}], "steps": steps
    });
    let result =
        J::Object(run_scenario(&archive(), scenario.as_object().unwrap(), &scratch.0, &scenario_owner).await);
    // Whatever happened to the question, the saved campaign passes the check Sylvia opens it with.
    let saved = rusqlite::Connection::open(scratch.0.join("campaign.sqlite3")).unwrap();
    if let Err(error) = sylvia_store::stored::verify_stored_authority(&saved) {
        panic!("{name}: the saved campaign can't be opened again: {error:?}\n{result:#}");
    }
    look(&saved);
    result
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
                    "\"status\":\"committed\",\"tool\":\"enemy_strikes\"", "\"set_aside\":{\"action\":\"declined\""],
                    "omits": ["These are the saved game-control"]}}],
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

/// The rules refuse a step Sylvia takes by itself. The Game Master is told why and puts it right, and
/// Sylvia then takes the step.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_automatic_step_goes_to_the_game_master_with_the_reason() {
    let result = play(
        "refused-step",
        json!([]),
        json!([
            {"kind": "gm_turn", "message": "I wade out.",
             "replies": [
                {"kind": "tool", "tool": "undertow_comes", "arguments": {}},
                {"kind": "tool", "tool": "drop_stone", "arguments": {}, "expect_request": {
                    "available_tools": ["undertow_turns", "drop_stone"],
                    "contains": ["SYLVIA_GM_AUTOMATIC_STEP_REFUSED", "The player still holds a stone."]}},
                says("You let the stone go, and the water lets you go.")],
             "expect": [state("tide", 0), state("stones", 0)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// How many of the saved session's records name an operation: its calls and its results.
fn records_of(saved: &rusqlite::Connection, operation: &str) -> i64 {
    let sql = "SELECT count(*) FROM agent_session_messages \
               WHERE kind = 'canonical_reference' AND content_json LIKE '%\"' || ?1 || '\"%'";
    saved.query_row(sql, [operation], |row| row.get(0)).unwrap()
}

/// Refused and not put right, the step doesn't stop the story: each of the player's messages is
/// answered, also after the campaign is closed and opened again. Of two steps due at once Sylvia takes
/// neither, and one that needs inputs is never taken with made-up ones: nothing of them is saved.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_refused_automatic_step_never_stops_the_answers() {
    let never_taken: [(&str, &str, i64, &[&str]); 4] = [
        ("refused-again", "undertow_comes", 2, &[]),
        ("two-due", "waves_cross", 3, &["first_wave", "second_wave"]),
        ("broken-step", "whirlpool_comes", 4, &[]),
        ("needs-inputs", "riptide_comes", 5, &["riptide_turns"]),
    ];
    for (name, comes, tide, never) in never_taken {
        let answer = |message: &str, text: &str| {
            json!({"kind": "gm_turn", "message": message,
             "replies": [{"kind": "narration", "text": text,
                "expect_request": {"available_tools": ["drop_stone"],
                    "contains": ["SYLVIA_GM_AUTOMATIC_STEP_REFUSED"]}}],
             "expect": [state("stones", 1), state("tide", tide)]})
        };
        let result = play_saved(
            name,
            json!([]),
            json!([
                {"kind": "gm_turn", "message": "I wade out.",
                 "replies": [{"kind": "tool", "tool": comes, "arguments": {}}, says("The water pulls.")],
                 "expect": [state("stones", 1), state("tide", tide)]},
                answer("I look for my boat.", "The boat is dry."),
                {"kind": "reopen"},
                answer("I call to the shore.", "Someone waves back."),
            ]),
            |saved| {
                assert!(records_of(saved, comes) > 0, "{name}: {comes} was saved");
                for step in never {
                    assert_eq!(records_of(saved, step), 0, "{name}: {step} was never taken");
                }
            },
        )
        .await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
    }
}

/// The two faults of a Ruleset are the Game Master's to settle: of two steps due at once they carry
/// out the first, and a step that needs inputs gets them. Play goes on.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_game_master_carries_out_a_step_sylvia_cannot_take() {
    let takes = |tool: &str, arguments: J, reason: &str| {
        json!({"kind": "tool", "tool": tool, "arguments": arguments,
               "expect_request": {"available_tools": [tool], "contains": ["SYLVIA_GM_AUTOMATIC_STEP_REFUSED", reason]}})
    };
    for (name, comes, step) in [
        (
            "first-of-two",
            "waves_cross",
            takes("first_wave", json!({}), "More than one automatic step is due."),
        ),
        ("gives-the-inputs", "riptide_comes", takes("riptide_turns", json!({"depth": 0}), "needs inputs")),
    ] {
        let drops = json!({"kind": "tool", "tool": "drop_stone", "arguments": {}});
        let result = play(
            name,
            json!([]),
            json!([
                {"kind": "gm_turn", "message": "I wade out.",
                 "replies": [drops, {"kind": "tool", "tool": comes, "arguments": {}}, step, says("The water is still.")],
                 "expect": [state("tide", 0)]},
                {"kind": "gm_turn", "message": "I swim back.", "replies": [says("You reach the shore.")], "expect": [state("tide", 0)]},
            ]),
        )
        .await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
    }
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

/// The player leaves with a question open, comes back, and it is there to answer: Stop Session, the
/// application closed and opened again, then Resume Session. The answer carries the asking action out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_waits_for_the_player_who_stops_the_session() {
    let four = json!({"sides": 6, "value": 4});
    let result = play(
        "stop-then-answer",
        json!([four, four]),
        json!([
            a_bet_is_asked_about(),
            {"kind": "stop_session", "expect": [coins(3)]},
            {"kind": "reopen"},
            {"kind": "resume", "expect": [receipt(json!(["retry_offered"]), json!(false)), coins(3)]},
            {"kind": "resolve_choice", "option": "keep",
             "expect": [receipt(json!(["status"]), json!("committed")), coins(2)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The player asks for two bets in one message. The first bet's question ends the reply, so once it
/// is answered Sylvia replies by herself, with the player's message and the answer's outcome in front
/// of her, and the second bet is asked about without another word from the player. The last answer
/// is replied to as well, and later requests keep the message without asking for it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_is_replied_to_and_the_rest_of_the_message_goes_on() {
    let four = json!({"sides": 6, "value": 4});
    let asks = "I bet a coin, and when that's settled I bet another.";
    let still_waits = "Go on with whatever else the player's last message asked for";
    let answered = |left| json!({"kind": "resolve_choice", "option": "keep", "expect": [coins(left)]});
    let result = play(
        "both-bets",
        json!([four, four, four, four]),
        json!([
            {"kind": "gm_turn", "message": asks,
             "replies": [{"kind": "tool", "tool": "place_bet", "arguments": {}}], "expect": [asked(), coins(3)]},
            answered(2),
            {"kind": "player_action_response", "automatic": true,
             "replies": [{"kind": "tool", "tool": "place_bet", "arguments": {}, "expect_request": {
                "available_tools": ["place_bet"],
                "contains": [asks, still_waits, "\"question\": \"You rolled 4. Keep it?\"",
                             "\"answer\": \"Keep it\""]}}],
             "expect": [asked(), coins(2)]},
            answered(1),
            {"kind": "player_action_response", "automatic": true,
             "replies": [says("Both bets are settled.")], "expect": [coins(1)]},
            {"kind": "gm_turn", "message": "I pocket the last coin.",
             "replies": [{"kind": "narration", "text": "It's yours.",
                "expect_request": {"contains": [asks], "new_omits": [still_waits]}}],
             "expect": [coins(1)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The same with the Game Master at work: the player typed beside the question and pressed Stop
/// Session before the reply was told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_waits_when_the_reply_beside_it_is_stopped() {
    let result = play(
        "stopped-beside-a-question",
        json!([]),
        json!([
            a_seat_is_asked_about(),
            {"kind": "gm_turn", "message": "Who runs this table?", "replies": [], "stopped": true,
             "expect": [coins(3)]},
            {"kind": "resume", "expect": [coins(3)]},
            the_crossing_is_dropped(),
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The offers of an enemy's blow, one set aside before the player stops the session: only the other is
/// asked again, and until it is settled nothing of the blow is applied.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_offers_of_an_enemys_blow_wait_for_the_player_who_stops() {
    let untouched = || json!([state("health", 10), state("guards", 1), state("stones", 1)]);
    let stop = || json!({"kind": "stop_session", "expect": untouched()});
    let resume = || json!({"kind": "resume", "expect": untouched()});
    let result = play(
        "offers-stopped",
        json!([]),
        json!([
            a_blow_is_asked_about("enemy_strikes"),
            stop(),
            {"kind": "reopen"},
            resume(),
            {"kind": "set_choice_aside", "expect": [
                receipt(json!(["choice", "choice_id"]), json!("hit-back")), state("health", 10)]},
            stop(),
            {"kind": "reopen"},
            resume(),
            {"kind": "resolve_choice", "option": "throw", "expect": [
                receipt(json!(["status"]), json!("committed")),
                state("health", 6), state("guards", 1), state("stones", 0)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The save a played scenario left in `scratch`, opened as Sylvia opens it.
fn saved_store(scratch: &Scratch) -> (sylvia_store::StoreHandle, sylvia_store::StoreThread) {
    let path = scratch.0.join("campaign.sqlite3");
    let open = move || sylvia_store::AuthorityStore::open_for_application_owner(&path, None);
    sylvia_store::StoreHandle::spawn(open).unwrap()
}

/// A `campaign` step: what the player does to the whole campaign, and how it is kept afterwards.
fn whole_campaign(does: &str, lifecycle: &str) -> J {
    json!({"kind": "campaign", "do": does,
           "expect": [receipt(json!(["lifecycle"]), json!(lifecycle)), coins(3)]})
}

/// A question outlives everything a player does to the whole campaign, each with Sylvia closed and
/// opened again behind it: a new name, the archive (after Stop Session, as the page asks), and the
/// Trash. The answer then carries the action out, once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_outlives_a_rename_the_archive_and_the_trash() {
    let four = json!({"sides": 6, "value": 4});
    let reopen = || json!({"kind": "reopen"});
    let answered = || {
        json!({"kind": "resolve_choice", "option": "keep",
               "expect": [receipt(json!(["status"]), json!("committed")), coins(2)]})
    };
    let renamed = json!([a_bet_is_asked_about(), whole_campaign("rename", "active"), reopen(), answered()]);
    let archived = json!([
        a_bet_is_asked_about(),
        {"kind": "stop_session", "expect": [coins(3)]},
        whole_campaign("archive", "archived"),
        reopen(),
        whole_campaign("restore", "active"),
        reopen(),
        answered()
    ]);
    let trashed = json!([
        a_bet_is_asked_about(),
        whole_campaign("trash", "tombstoned"),
        reopen(),
        whole_campaign("restore", "active"),
        reopen(),
        answered()
    ]);
    for (name, steps) in [("renamed", renamed), ("archived", archived), ("trashed", trashed)] {
        let result = play(name, json!([four, four]), steps).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
    }
}

/// The rules are not updated under a question they asked: the review names the question, and not Stop
/// Session, which the player has already pressed. It names the ways on that the question's card offers:
/// setting it aside only where that takes back no roll.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rules_update_waits_for_the_open_question() {
    use sylvia_app::authority::campaign_rules_update::preview_campaign_rules_update;
    use sylvia_app::authority::player_projection::player_projection;
    use sylvia_domain::authority::PlayerProjectionKind;
    let throw = json!({"kind": "gm_turn", "message": "I throw the die.",
        "replies": [{"kind": "tool", "tool": "throw_die", "arguments": {}}],
        "expect": [receipt(json!(["choice", "choice_id"]), json!("throw-again"))]});
    let (answer, either) =
        ("Answer the open question first.", "Answer or set aside the open question first.");
    for (name, asked, dice, says, roll_stands) in [
        ("after-a-roll", a_bet_is_asked_about(), json!([{"sides": 6, "value": 4}]), answer, true),
        ("before-any-roll", a_seat_is_asked_about(), json!([]), either, false),
        // An offer's own "no" keeps the roll.
        ("offer-after-a-roll", throw, json!([{"sides": 6, "value": 2}]), either, false),
    ] {
        let scratch = Scratch::new(name);
        let result =
            play_in(&scratch, name, dice, json!([asked, {"kind": "stop_session", "expect": [coins(3)]}]))
                .await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        let (store, thread) = saved_store(&scratch);
        let shown = player_projection(&store, "scenario-campaign").await.unwrap();
        let card = shown.iter().find(|item| item.kind == PlayerProjectionKind::MechanicsChoice).expect(name);
        assert_eq!(
            card.safe_payload.get("roll_stands") == Some(&json!(true)),
            roll_stands,
            "{name}: the card"
        );
        let candidates = store.call(|store| store.package_candidates()).await.unwrap();
        let candidate = candidates.first().expect("the campaign's own rules").candidate_id().to_owned();
        let preview = preview_campaign_rules_update(&store, "scenario-campaign", &candidate).await.unwrap();
        let said = serde_json::to_string(&preview).unwrap();
        assert!(said.contains(says), "{name}: {said}");
        assert!(!said.contains("Stop Session"), "{name}: {said}");
        drop(store);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }
}

/// A campaign with a question open, and one answered before it, is deleted for good: nothing of either
/// question is left behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_campaign_with_a_question_open_is_deleted_for_good() {
    let four = json!({"sides": 6, "value": 4});
    let scratch = Scratch::new("deleted");
    let result = play_in(
        &scratch,
        "deleted",
        json!([four, four, four]),
        json!([
            a_bet_is_asked_about(),
            {"kind": "resolve_choice", "option": "keep", "expect": [coins(2)]},
            a_bet_is_asked_about_with(2),
            {"kind": "campaign", "do": "trash", "expect": [coins(2)]},
        ]),
    )
    .await;
    assert_eq!(result["status"], "passed", "{result:#}");

    deleted_for_good(&scratch).await;
}

/// The campaign in `scratch`, already in the Trash, holds an answered question and an open one. It is
/// deleted permanently, and nothing of either question is left behind.
async fn deleted_for_good(scratch: &Scratch) {
    use sylvia_app::authority::{lifecycle, snapshots};
    let database = scratch.0.join("campaign.sqlite3");
    let left = |table: &str| -> i64 {
        let saved = rusqlite::Connection::open(&database).unwrap();
        saved.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap()
    };
    assert_eq!((left("pending_mechanics_actions"), left("mechanics_choice_resolutions")), (1, 1));
    let campaign: String = rusqlite::Connection::open(&database)
        .unwrap()
        .query_row("SELECT campaign_id FROM campaigns", [], |row| row.get(0))
        .unwrap();
    let (store, thread) = saved_store(scratch);
    let revision = snapshots::snapshot(&store, &campaign).await.unwrap().state.revision;
    let words = format!("permanently purge {campaign}");
    lifecycle::purge_campaign(&store, "delete", &campaign, revision, &words, None, None).await.unwrap();
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    for table in
        ["pending_mechanics_actions", "pending_mechanics_action_aliases", "mechanics_choice_resolutions"]
    {
        assert_eq!(left(table), 0, "{table}");
    }
}

/// The same for a campaign made and played by Sylvia 0.4.2, with one question answered and the next one
/// open. `question_042.sqlite3.gz` is that save: this file's bet, played by 0.4.2's own scenario runner.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_campaign_from_0_4_2_with_an_answered_question_is_deleted_for_good() {
    use sylvia_app::authority::{lifecycle, snapshots};
    let scratch = Scratch::new("deleted-042");
    let mut saved = std::fs::File::create(scratch.0.join("campaign.sqlite3")).unwrap();
    let packed: &[u8] = include_bytes!("vectors/question_042.sqlite3.gz");
    std::io::copy(&mut flate2::read::GzDecoder::new(packed), &mut saved).unwrap();
    drop(saved);
    let (store, thread) = saved_store(&scratch);
    let revision = snapshots::snapshot(&store, "scenario-campaign").await.unwrap().state.revision;
    lifecycle::trash_campaign(&store, "trash", "scenario-campaign", revision, Some("scenario-session"))
        .await
        .unwrap();
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    deleted_for_good(&scratch).await;
}

/// One bet's die: thrown to ask the question, and read again when the answer is saved.
fn thrown_and_kept() -> J {
    let four = json!({"sides": 6, "value": 4});
    json!([four, four])
}

/// A question answered, `then` what follows: the answer's reply, or something in its place.
fn one_bet_then(then: Vec<J>) -> J {
    let mut steps = vec![a_bet_is_asked_about(), answer_accepted("keep")];
    steps.extend(then);
    steps.into()
}

/// A second reply to the same answer, refused with `code`. Nothing changes.
fn asked_for_again(code: &str) -> J {
    json!({"kind": "player_action_response", "automatic": true, "again": true, "replies": [],
           "refused": code, "expect": [coins(2)]})
}

/// An answer gets one reply, however often it is asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_gets_one_reply() {
    let steps = one_bet_then(vec![
        json!({"kind": "player_action_response", "automatic": true,
               "replies": [says("The coin is spent.")], "expect": [coins(2)]}),
        asked_for_again("player_action_response_started"),
    ]);
    let result = play("one-reply", thrown_and_kept(), steps).await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The player's next message, sent before the reply starts, is answered in its place. It brings the
/// answer's outcome with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_first_takes_the_place_of_the_reply() {
    let steps = one_bet_then(vec![
        json!({"kind": "gm_turn", "message": "I look for the exit.",
               "replies": [{"kind": "narration", "text": "The coin is spent, and the door is behind you.",
                   "expect_request": {"contains": [
                       "I look for the exit.", "\"question\": \"You rolled 4. Keep it?\""]}}],
               "expect": [coins(2)]}),
        asked_for_again("command_rejected"),
    ]);
    let result = play("message-first", thrown_and_kept(), steps).await;
    assert_eq!(result["status"], "passed", "{result:#}");
}

/// The reply to an answer fails: the answer stays saved, and the player can Retry it or leave it
/// behind and send a message.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_reply_keeps_the_answer_and_the_player_goes_on() {
    let retried = json!({"kind": "gm_turn", "retry": true, "replies": [says("The coin is spent.")],
        "expect": [receipt(json!(["retried"]), json!(true)), coins(2), state("shown", 4)]});
    let left = json!({"kind": "gm_turn", "message": "I look for the exit.", "redirect": true, "discard": true,
        "replies": [says("The door is behind you.")], "expect": [coins(2), state("shown", 4)]});
    for (name, goes_on) in [("failed-then-retried", retried), ("failed-then-left", left)] {
        let steps = one_bet_then(vec![
            json!({"kind": "player_action_response", "automatic": true, "fails": true,
                   "replies": [{"kind": "fail"}],
                   "expect": [receipt(json!(["retry_offered"]), json!(true)), coins(2), state("shown", 4)]}),
            goes_on,
            json!({"kind": "gm_turn", "message": "I walk on.", "replies": [says("The street is quiet.")],
                   "expect": [coins(2)]}),
        ]);
        let result = play(name, thrown_and_kept(), steps).await;
        assert_eq!(result["status"], "passed", "{result:#}");
    }
}

/// Why the Game Master's history began again in each saved request, with the epoch it was in.
fn restarts(saved: &rusqlite::Connection) -> Vec<(J, J)> {
    let mut journals = saved
        .prepare(
            "SELECT content_json FROM agent_session_messages WHERE message_id GLOB 'wire-journal-*' \
             ORDER BY sequence",
        )
        .unwrap();
    let journals = journals.query_map([], |row| row.get::<_, String>(0)).unwrap();
    let read = journals.map(|journal| serde_json::from_str::<J>(&journal.unwrap()).unwrap());
    read.map(|journal| (journal["epoch"].clone(), journal["reset"].clone())).collect()
}

const FIRST: &str = "I drop the stone and look for a table.";
const NEXT: &str = "I look for the exit.";

/// The player's first message: the stone is dropped, and then `ends` ends its reply.
fn dropped_and(ends: &[J], how: J) -> J {
    let mut replies = vec![json!({"kind": "tool", "tool": "drop_stone", "arguments": {}})];
    replies.extend_from_slice(ends);
    let mut step =
        json!({"kind": "gm_turn", "message": FIRST, "replies": replies, "expect": [state("stones", 0)]});
    step.as_object_mut().unwrap().extend(how.as_object().unwrap().clone());
    step
}

/// The player's next message, whose request carries `request`.
fn next_message(request: J, how: J) -> J {
    let mut step = json!({"kind": "gm_turn", "message": NEXT, "expect": [], "replies": [
        {"kind": "narration", "text": "The door is behind you.", "expect_request": request}]});
    step.as_object_mut().unwrap().extend(how.as_object().unwrap().clone());
    step
}

/// A message whose reply ended without words stays in front of the next one the player types, with the
/// calls made for it: after a question from the rules, a failed connection, and three mistakes. A Retry's
/// words stay with it too. The history goes on from them. Only the player's own Stop takes one back.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_without_a_reply_stays_when_the_player_types_on() {
    let bet = json!({"kind": "tool", "tool": "place_bet", "arguments": {}});
    let fail = json!({"kind": "fail"});
    let mistake = json!({"kind": "tool", "tool": "no_such_action", "arguments": {}, "not_offered": true});
    let three = [mistake.clone(), mistake.clone(), mistake];
    let failed = json!({"fails": true});
    let left_behind = json!({"redirect": true, "discard": true});
    let both = json!({"contains": [FIRST, "\"tool\":\"drop_stone\"", NEXT]});
    let told = json!({"contains": [FIRST, "\"tool\":\"drop_stone\"", "The stone sinks.", NEXT]});
    let retried =
        json!({"kind": "gm_turn", "retry": true, "replies": [says("The stone sinks.")], "expect": []});
    let cases = [
        ("asked", vec![dropped_and(&[bet], json!({})), next_message(both.clone(), json!({}))]),
        (
            "service-failed",
            vec![
                dropped_and(std::slice::from_ref(&fail), failed.clone()),
                next_message(both.clone(), left_behind.clone()),
            ],
        ),
        ("three-mistakes", vec![dropped_and(&three, failed.clone()), next_message(both, left_behind)]),
        ("retried", vec![dropped_and(&[fail], failed), retried, next_message(told, json!({}))]),
        (
            "stopped",
            vec![
                dropped_and(&[], json!({"stopped": true})),
                json!({"kind": "resume", "expect": []}),
                next_message(json!({"contains": [NEXT], "omits": [FIRST]}), json!({})),
            ],
        ),
    ];
    let says_and_hears = |message: &str, told: &str| json!({"kind": "gm_turn", "message": message, "replies": [says(told)], "expect": []});
    for (name, mut steps) in cases {
        steps.insert(0, says_and_hears("I sit down.", "The table is yours."));
        steps.push(says_and_hears("I walk on.", "The street is quiet."));
        let rolls = if name == "asked" { json!([{"sides": 6, "value": 4}]) } else { json!([]) };
        let mut seen = Vec::new();
        let result = play_saved(name, rolls, steps.into(), |saved| seen = restarts(saved)).await;
        assert_eq!(result["status"], "passed", "{name}: {result:#}");
        // An open question has a history of its own, which starts once. A message taken back was sent
        // before, so the history without it is another one.
        if name == "stopped" {
            assert!(seen.iter().any(|(_, reset)| reset == "identity_missing"), "{seen:?}");
            continue;
        }
        let mut known = Vec::new();
        for (epoch, reset) in seen {
            let first = !known.contains(&epoch);
            assert_eq!(reset.is_null(), !first, "{name}: the history started over: {reset}");
            known.push(epoch);
        }
    }
}
