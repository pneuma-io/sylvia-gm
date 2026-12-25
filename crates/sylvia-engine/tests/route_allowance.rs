//! The operations a found route's legs bring to an action, and what may spend them.

use serde_json::{json, Value as Json};
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, ToolHost};
use sylvia_engine::expr::eval::{
    operations_to_price, ExecutionBudget, MAX_ROUTE_LEGS, MAX_ROUTE_OPERATIONS, OPERATIONS_PER_LEG,
    OPERATIONS_PER_ZONE, OPERATIONS_TO_WALK_A_LEG,
};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::Dice;

/// The points of a route with so many legs.
fn route(legs: u64) -> Value {
    Value::list((0..=legs).map(|index| Value::Int(index as i64)).collect())
}

/// The operations left until one is refused.
fn left(budget: &ExecutionBudget) -> u64 {
    let mut count = 0;
    while budget.consume_operation().is_ok() {
        count += 1;
    }
    count
}

#[test]
fn an_action_without_a_route_has_its_own_operations_only() {
    let budget = ExecutionBudget::default();
    assert!(!budget.route.set_out(&route(5)), "no route was found");
    assert_eq!(left(&budget), 20_000);
}

#[test]
fn only_a_loop_over_the_route_found_spends_what_its_legs_bring() {
    let budget = ExecutionBudget::default();
    budget.route.found(&route(5), 0);
    assert!(!budget.route.set_out(&route(4)), "another list isn't the route");
    assert!(budget.route.set_out(&route(5)));
    for _ in 0..5 * OPERATIONS_PER_LEG {
        budget.consume_operation().unwrap();
    }
    assert_eq!(budget.operations.get(), 0, "the action's own are untouched");
    budget.route.arrive();
    // A second look at the same route brings nothing more.
    budget.route.found(&route(5), 0);
    assert!(budget.route.set_out(&route(5)));
    assert_eq!(left(&budget), 20_000);

    let elsewhere = ExecutionBudget::default();
    elsewhere.route.found(&route(5), 0);
    assert_eq!(left(&elsewhere), 20_000, "off the route");
}

#[test]
fn a_longer_route_brings_only_its_further_legs_and_the_total_has_a_ceiling() {
    let budget = ExecutionBudget::default();
    for legs in [3, 5, MAX_ROUTE_LEGS + 30] {
        budget.route.found(&route(legs), 0);
    }
    assert!(budget.route.set_out(&route(MAX_ROUTE_LEGS + 30)));
    budget.route.moves();
    assert_eq!(left(&budget), 20_000 + MAX_ROUTE_OPERATIONS);
}

#[test]
fn a_leg_brings_more_for_each_zone_on_the_map_under_the_same_ceiling() {
    let budget = ExecutionBudget::default();
    budget.route.found(&route(1), 40);
    assert!(budget.route.set_out(&route(1)));
    assert_eq!(left(&budget), 20_000 + OPERATIONS_PER_LEG + 40 * OPERATIONS_PER_ZONE);

    let crowded = ExecutionBudget::default();
    crowded.route.found(&route(MAX_ROUTE_LEGS), 4096);
    assert!(crowded.route.set_out(&route(MAX_ROUTE_LEGS)));
    crowded.route.moves();
    assert_eq!(left(&crowded), 20_000 + MAX_ROUTE_OPERATIONS);
}

#[test]
fn pricing_a_route_leaves_enough_to_walk_it() {
    let spend = |budget: &ExecutionBudget, count: u64| {
        (0..count).for_each(|_| budget.consume_operation().unwrap());
    };
    let to_price = operations_to_price(MAX_ROUTE_LEGS);
    // Walked for what a leg takes and a third more than was priced, it ends within what it brings.
    assert!(to_price + MAX_ROUTE_LEGS * OPERATIONS_TO_WALK_A_LEG + to_price * 4 / 3 <= MAX_ROUTE_OPERATIONS);
    assert!(operations_to_price(3) > to_price, "fewer legs to walk leave more for the price");
    assert_eq!(operations_to_price(1_000), 0);

    let budget = ExecutionBudget::default();
    budget.route.found(&route(MAX_ROUTE_LEGS), 0);
    // Two looks at the route, together as dear as pricing may be: it can be walked.
    for part in [to_price - 1_000, 1_000] {
        assert!(budget.route.set_out(&route(MAX_ROUTE_LEGS)));
        spend(&budget, part);
        assert!(budget.route.arrive());
    }
    // The walk's loop looks at its first leg before it moves. From there the rest is its own.
    assert!(budget.route.set_out(&route(MAX_ROUTE_LEGS)));
    spend(&budget, OPERATIONS_PER_LEG);
    budget.route.moves();
    assert_eq!(left(&budget), 20_000 + MAX_ROUTE_OPERATIONS - to_price - OPERATIONS_PER_LEG);
    assert!(budget.route.arrive());

    // One operation dearer, and the check refuses it as the move would.
    let dear = ExecutionBudget::default();
    dear.route.found(&route(MAX_ROUTE_LEGS), 0);
    assert!(dear.route.set_out(&route(MAX_ROUTE_LEGS)));
    spend(&dear, to_price + 1);
    assert!(!dear.route.arrive());
    // However dear it is, pricing stops within a leg of that.
    let dearest = ExecutionBudget::default();
    dearest.route.found(&route(MAX_ROUTE_LEGS), 0);
    assert!(dearest.route.set_out(&route(MAX_ROUTE_LEGS)));
    assert_eq!(left(&dearest), to_price + OPERATIONS_PER_LEG);
}

#[test]
fn a_whole_number_and_the_same_decimal_are_one_place() {
    let budget = ExecutionBudget::default();
    budget.route.found(&Value::list(vec![Value::Float(1.0), Value::Float(2.0)]), 0);
    assert!(budget.route.set_out(&Value::list(vec![Value::Int(1), Value::Int(2)])));
}

struct OneTool(ExecTool);

impl ToolHost for OneTool {
    fn tool(&self, _name: &str) -> Option<&ExecTool> {
        Some(&self.0)
    }
    fn ruleset_config(&self) -> &Value {
        &Value::None
    }
    fn definitions(&self) -> &Value {
        &Value::None
    }
}

/// Runs a tool of `effects` on `budget`: the refusal, if it is refused.
fn run(budget: &ExecutionBudget, effects: &Json) -> Option<String> {
    let host = OneTool(ExecTool {
        name: "probe".into(),
        parameters: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(effects),
        range: Value::None,
        spends: None,
    });
    let result = execute_tool(
        "probe",
        &Dict::new(),
        &host,
        None,
        Combat::own(Dict::new()),
        Some(budget),
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .unwrap();
    (!result.success).then(|| result.error.unwrap())
}

/// What the action says when `effects` take more than the ten operations it has.
fn refusal(sought: bool, effects: Json) -> String {
    let budget = ExecutionBudget { max_operations: 10, ..ExecutionBudget::default() };
    if sought {
        budget.route.seek();
    }
    let said = run(&budget, &effects).expect("ten operations aren't enough");
    assert!(budget.ran_out.get());
    said
}

/// A preview may go over the route's points too. Only a loop marked as going along the route spends
/// what its legs bring, and only such a loop counts as pricing it.
#[test]
fn a_loop_over_the_points_prices_the_route_only_when_it_says_so() {
    let looks = |along: bool| {
        let mut body = json!({"collection": "_points", "as": "_point",
                              "do": vec![json!({"set": {"field": "_seen", "value": "_point"}}); 10]});
        if along {
            body["along_route"] = json!(true);
        }
        json!([{"set": {"field": "_points", "value": [0, 1, 2, 3, 4, 5]}}, {"for_each": body}])
    };
    let found = |max_operations: u64| {
        let budget = ExecutionBudget { max_operations, ..ExecutionBudget::default() };
        budget.route.seek();
        budget.route.found(&route(5), 0);
        budget
    };
    let told = "There is no way there that Sylvia can work out. Choose a nearer place.";
    assert_eq!(run(&found(40), &looks(true)), None);
    assert_eq!(run(&found(40), &looks(false)).as_deref(), Some(told));

    // What is left for the price after a look at the points.
    let to_price = |along: bool| {
        let budget = found(20_000);
        assert_eq!(run(&budget, &looks(along)), None);
        assert!(budget.route.set_out(&route(5)));
        (0..operations_to_price(5)).for_each(|_| budget.consume_operation().unwrap());
        budget.route.arrive()
    };
    assert!(to_price(false), "a preview takes nothing from it");
    assert!(!to_price(true));
}

/// The search for patterns takes an operation for each try, inside one expression. Whether the last
/// operation goes there or on a step, a move says the same plain words, and any other action what it
/// always said.
#[test]
fn a_move_that_runs_out_inside_an_expression_says_the_same_as_between_steps() {
    let pieces = json!([1, 1, 2, 2, 3, 3, 4, 4]);
    let search = "partitions(_pieces, _patterns, _sizes)";
    let prepared = |last: Json| {
        json!([
            {"set": {"field": "_pieces", "value": pieces}},
            {"set": {"field": "_patterns", "value": [[1], [2], [3], [4]]}},
            {"set": {"field": "_sizes", "value": [1, 1, 1, 1, 1, 1, 1, 1]}},
            last
        ])
    };
    let inside = [
        json!({"set": {"field": "_found", "value": search}}),
        json!({"set": {"field": "_found", "value": 1}, "condition": format!("len({search}) > 0")}),
        json!({"require": {"condition": format!("len({search}) > 0"), "error": "Nothing fits."}}),
        json!({"for_each": {"collection": search, "as": "_row", "do": []}}),
    ];
    let between = Json::Array(vec![json!({"set": {"field": "_step", "value": 1}}); 11]);
    let told = "There is no way there that Sylvia can work out. Choose a nearer place.";
    for effects in inside.into_iter().map(prepared).chain([between]) {
        assert_eq!(refusal(true, effects.clone()), told, "{effects}");
        let other = refusal(false, effects.clone());
        assert!(other.contains("operation budget exceeded"), "{other}: {effects}");
    }
}
