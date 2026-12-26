//! A pending mechanics choice whose prompt shows dice resolves after a restart (#626).
//!
//! A package tool's dice are seeded from its action (`seed_from_basis`, as
//! `sylvia_app::package_mechanic` does). When the tool asks the player a question, the action
//! waits; resolving the answer, possibly in a later run of the owner, runs the tool again from
//! the start with the same seed, and the prompt must come out the same, or the answer is
//! refused ("choice resolution does not match"). A pending choice also survives an upgrade, so
//! the prompts below are the ones 0.4.1 showed: they were written down from the generator on main
//! (`876ca50b`) before the dice moved to `rand_mt`.
//!
//! Each case runs the tool on one `Dice` until it suspends, then resolves the answer on a fresh
//! `Dice` (a new process: its default stream from OS entropy), and checks the prompt, the
//! resolved result and the replacement roll.

use serde_json::json;
use std::cell::Cell;
use std::collections::HashMap;
use sylvia_engine::dice_stream::seed_from_basis;
use sylvia_engine::exec::bridge::json_safe;
use sylvia_engine::exec::context::{ChoiceControl, NestedMode};
use sylvia_engine::exec::{execute_tool, Combat, ExecError, ExecTool, ToolHost, ToolResult};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

/// One tool: roll two d20s, show them, ask whether to keep them or reroll the first.
struct Host {
    tools: HashMap<String, ExecTool>,
    nothing: Value,
}

impl Host {
    fn new() -> Self {
        let effects = json!([
            {"dice": {"expression": "d20"}, "store_as": "_a"},
            {"dice": {"expression": "d20"}, "store_as": "_b"},
            {"set": {"field": "_first", "value": "_a.total"}},
            {"set": {"field": "_second", "value": "_b.total"}},
            {"request_choice": {
                "choice_id": "keep-or-reroll",
                "prompt": "You rolled {_first} and {_second}. Keep them or reroll one die?",
                "options": [
                    {"id": "keep", "label": "Keep {_first} and {_second}"},
                    {"id": "reroll", "label": "Reroll the {_first}"}
                ]
            }, "store_as": "_answer"},
            {"condition": "_answer == 'reroll'", "on_true": [
                {"dice": {"expression": "d20"}, "store_as": "_c"},
                {"set": {"field": "_first", "value": "_c.total"}}
            ]}
        ]);
        // Its texts name a creature that isn't there.
        let asking = json!([{"request_choice": {
            "choice_id": "leave-or-stay",
            "prompt": "{hero.name}: leave as the turn ends?",
            "options": [{"id": "leave", "label": "{hero.name}"}, {"id": "stay", "label": "Stay, {hero.name}"}]
        }, "store_as": "_answer"}]);
        let tool = |(name, effects): (&str, serde_json::Value)| {
            let tool = ExecTool {
                name: name.into(),
                parameters: Vec::new(),
                works_out: Vec::new(),
                pre_conditions: Value::None,
                effects: Value::from_json(&effects),
                range: Value::None,
                spends: None,
                refuses_failed_values: false,
            };
            (name.to_owned(), tool)
        };
        let tools = [("keep_or_reroll", effects), ("leave_or_stay", asking)].map(tool);
        Self { tools: HashMap::from(tools), nothing: Value::None }
    }
}

impl ToolHost for Host {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.nothing
    }
}

fn run(host: &Host, seed: u64, choice: Option<&ChoiceControl>) -> Result<serde_json::Value, ExecError> {
    run_tool("keep_or_reroll", host, seed, choice).map(|result| {
        assert!(result.success, "seed {seed}: {:?}", result.error);
        json_safe(&Value::Dict(result.context.into())).expect("the result is JSON")
    })
}

fn run_tool(
    tool: &str,
    host: &Host,
    seed: u64,
    choice: Option<&ChoiceControl>,
) -> Result<ToolResult, ExecError> {
    let mut dice = Dice::new();
    dice.seeded_rolls(Some(i128::from(seed)), |dice| {
        execute_tool(
            tool,
            &Dict::new(),
            host,
            None,
            Combat::Own(Default::default()),
            None,
            dice,
            choice,
            None,
            NestedMode::Package,
        )
    })
}

/// An action's basis, as `package_mechanic` builds it.
fn basis(action_id: &str) -> serde_json::Value {
    json!({
        "campaign_id": "campaign-0000",
        "turn_id": "turn-7",
        "action_id": action_id,
        "package_id": "sylvia.srd-lite.bg3",
        "package_version": "0.3.29",
        "package_sha256": "0".repeat(64),
        "tool_name": "keep_or_reroll",
        "parameters": {}
    })
}

#[test]
fn a_pending_dice_choice_resolves_after_a_restart_with_the_same_prompt() {
    let host = Host::new();
    // (seed, the prompt 0.4.1 showed, the reroll that replaces the first die)
    let cases: Vec<(u64, &str, i64)> = vec![
        (seed_from_basis(&basis("action-1")), EXPECTED[0].0, EXPECTED[0].1),
        (seed_from_basis(&basis("action-2")), EXPECTED[1].0, EXPECTED[1].1),
        (0, EXPECTED[2].0, EXPECTED[2].1),
        (u64::MAX, EXPECTED[3].0, EXPECTED[3].1),
    ];
    for (seed, prompt, reroll) in cases {
        let Err(ExecError::Suspended(request)) = run(&host, seed, None) else {
            panic!("seed {seed}: the tool should wait for the choice");
        };
        assert_eq!(request.prompt, prompt, "seed {seed}: the prompt 0.4.1 showed");

        // A later run of the owner: fresh streams, the same seed, the authorized answer.
        let control = ChoiceControl {
            choice_id: "keep-or-reroll".into(),
            option_id: "reroll".into(),
            expected_request: (*request).clone(),
            consumed: Cell::new(false),
            prior_answers: Vec::new(),
            replayed_answers: Cell::new(0),
        };
        let resolved =
            run(&host, seed, Some(&control)).unwrap_or_else(|error| panic!("seed {seed}: {error:?}"));
        assert!(control.consumed.get(), "seed {seed}: the answer was used");
        let second: i64 = prompt.split(" and ").nth(1).unwrap().split('.').next().unwrap().parse().unwrap();
        assert_eq!(
            (&resolved["_first"], &resolved["_second"]),
            (&json!(reroll), &json!(second)),
            "seed {seed}"
        );

        // Keeping the dice resolves too, without a further roll.
        let keep = ChoiceControl { option_id: "keep".into(), ..control };
        keep.consumed.set(false);
        let first: i64 = prompt.trim_start_matches("You rolled ").split(' ').next().unwrap().parse().unwrap();
        let kept = run(&host, seed, Some(&keep)).unwrap();
        assert_eq!((&kept["_first"], &kept["_second"]), (&json!(first), &json!(second)), "seed {seed}");
        assert!(kept.get("_c").is_none(), "seed {seed}: keeping rolls nothing more");
    }
}

/// A campaign saved while a question was open may hold its text with a placeholder that had no value.
/// The answer still counts.
#[test]
fn a_saved_question_with_an_unfilled_placeholder_is_still_answered() {
    let host = Host::new();
    let Err(ExecError::Suspended(request)) = run_tool("leave_or_stay", &host, 0, None) else {
        panic!("the tool should wait for the choice");
    };
    assert_eq!(request.prompt, ": leave as the turn ends?");
    let labels: Vec<&str> = request.options.iter().map(|option| option.label.as_str()).collect();
    assert_eq!(labels, ["leave", "Stay, "], "an option with no text left shows its id");

    let answer = |prompt: &str| {
        let mut saved = (*request).clone();
        saved.prompt = prompt.into();
        saved.options[0].label = "{hero.name}".into();
        saved.options[1].label = "Stay, {hero.name}".into();
        let control = ChoiceControl {
            choice_id: "leave-or-stay".into(),
            option_id: "stay".into(),
            expected_request: saved,
            consumed: Cell::new(false),
            prior_answers: Vec::new(),
            replayed_answers: Cell::new(0),
        };
        run_tool("leave_or_stay", &host, 0, Some(&control)).unwrap()
    };
    let answered = answer("{hero.name}: leave as the turn ends?");
    assert!(answered.success, "{:?}", answered.error);
    assert_eq!(answered.context.get("_answer"), Some(&Value::str("stay")));
    assert!(!answer("Another question?").success);
}

/// Written down from main at `876ca50b` (the generator 0.4.1 used), before `rand_mt`.
const EXPECTED: [(&str, i64); 4] = [
    ("You rolled 15 and 15. Keep them or reroll one die?", 11),
    ("You rolled 12 and 8. Keep them or reroll one die?", 3),
    ("You rolled 13 and 14. Keep them or reroll one die?", 2),
    ("You rolled 1 and 8. Keep them or reroll one die?", 11),
];
