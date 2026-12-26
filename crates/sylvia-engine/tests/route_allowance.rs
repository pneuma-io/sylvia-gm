//! The operations a found route's legs bring to an action, and what may spend them.

use serde_json::{json, Value as Json};
use sylvia_base::yaml::Data;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, ToolHost};
use sylvia_engine::expr::eval::{
    operations_to_price, ExecutionBudget, Limit, RanOut, RanOutAt, MAX_ROUTE_LEGS, MAX_ROUTE_OPERATIONS,
    OPERATIONS_PER_LEG, OPERATIONS_PER_ZONE, OPERATIONS_TO_WALK_A_LEG,
};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::ruleset::validate_effects;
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
        refuses_failed_values: false,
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
    let kept = budget.ran_out_on.take().map(|ran_out| (ran_out.limit, ran_out.at, ran_out.operations));
    assert_eq!(kept, sought.then_some((Limit::Operations, RanOutAt::BeforeTheMove, 10)));
    said
}

/// A preview may go over the route's points too. Only a loop marked as going along the route spends
/// what its legs bring, and only such a loop counts as pricing it.
#[test]
fn a_loop_over_the_points_prices_the_route_only_when_it_says_so() {
    let looks = |along: Json| {
        let mut body = json!({"collection": "_points", "as": "_point",
                              "do": vec![json!({"set": {"field": "_seen", "value": "_point"}}); 10]});
        if along != false {
            body["along_route"] = along;
        }
        json!([{"set": {"field": "_points", "value": (0..=MAX_ROUTE_LEGS).collect::<Vec<_>>()}}, {"for_each": body}])
    };
    let found = |max_operations: u64| {
        let budget = ExecutionBudget { max_operations, ..ExecutionBudget::default() };
        budget.route.seek();
        budget.route.found(&route(MAX_ROUTE_LEGS), 0);
        budget
    };
    let told = "The rules can't find a way there. Choose a nearer spot.";
    assert_eq!(run(&found(40), &looks(json!(true))), None);
    for other in [json!(false), json!("no"), json!("true"), json!(1)] {
        assert_eq!(run(&found(40), &looks(other.clone())).as_deref(), Some(told), "{other}");
    }

    // What is left for the price after a look at the points.
    let to_price = |along: Json| {
        let budget = found(20_000);
        assert_eq!(run(&budget, &looks(along)), None);
        assert!(budget.route.set_out(&route(MAX_ROUTE_LEGS)));
        (0..operations_to_price(MAX_ROUTE_LEGS)).for_each(|_| budget.consume_operation().unwrap());
        budget.route.arrive()
    };
    assert!(to_price(json!(false)), "a preview takes nothing from it");
    assert!(!to_price(json!(true)));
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
    ];
    let between = Json::Array(vec![json!({"set": {"field": "_step", "value": 1}}); 11]);
    let told = "The rules can't find a way there. Choose a nearer spot.";
    for effects in inside.into_iter().map(prepared).chain([between]) {
        assert_eq!(refusal(true, effects.clone()), told, "{effects}");
        let other = refusal(false, effects.clone());
        assert!(other.contains("operation budget exceeded"), "{other}: {effects}");
    }
}

/// Whatever makes a route too dear to price, the refusal keeps what was used. The first loop ends less than
/// a leg past what pricing may take, and the second is stopped a leg past it.
#[test]
fn a_route_too_dear_to_price_leaves_a_record_of_it() {
    let to_price = operations_to_price(MAX_ROUTE_LEGS);
    let a_leg = OPERATIONS_PER_LEG + 7 * OPERATIONS_PER_ZONE;
    for (steps, used) in
        [(520, to_price + 1..to_price + a_leg), (900, to_price + a_leg..to_price + a_leg + 1)]
    {
        let budget = ExecutionBudget::default();
        budget.route.seek();
        budget.route.found(&route(MAX_ROUTE_LEGS), 7);
        let body = vec![json!({"set": {"field": "_seen", "value": 1}}); steps];
        let effects = json!([
            {"set": {"field": "_points", "value": (0..=MAX_ROUTE_LEGS).collect::<Vec<_>>()}},
            {"for_each": {"collection": "_points", "as": "_point", "along_route": true, "do": body}}
        ]);
        let told = "The rules can't find a way there. Choose a nearer spot.";
        assert_eq!(run(&budget, &effects).as_deref(), Some(told));
        let kept = budget.ran_out_on.take().expect("a record");
        assert_eq!((kept.limit, kept.at, kept.legs, kept.zones), (Limit::Price, RanOutAt::OnTheRoute, 48, 7));
        assert!(used.contains(&kept.route_operations), "{used:?}: {kept:?}");
    }
}

/// A rule that never ends once the creature is there has nothing to do with how far it went. The record
/// says so.
#[test]
fn running_out_after_the_move_is_told_from_running_out_on_it() {
    let budget = ExecutionBudget::default();
    budget.route.seek();
    budget.route.found(&route(3), 0);
    assert!(budget.route.set_out(&route(3)));
    budget.route.moves();
    (0..100).for_each(|_| budget.consume_operation().unwrap());
    assert!(budget.route.arrive());
    assert_eq!(left(&budget), 20_000);
    let at = RanOutAt::AfterTheMove;
    let kept =
        RanOut { limit: Limit::Operations, at, operations: 20_000, route_operations: 100, legs: 3, zones: 0 };
    assert_eq!(budget.ran_out_on.take(), Some(kept));
}

#[test]
fn a_loop_goes_along_the_route_or_does_not() {
    let findings = |along: Data| {
        let text = |text: &str| Data::Str(text.into());
        let step = Data::Dict(vec![(
            text("set"),
            Data::Dict(vec![(text("field"), text("_seen")), (text("value"), text("1"))]),
        )]);
        let body = vec![
            (text("collection"), text("_points")),
            (text("as"), text("_point")),
            (text("do"), Data::List(vec![step])),
            (text("along_route"), along),
        ];
        let effect = Data::Dict(vec![(text("for_each"), Data::Dict(body))]);
        validate_effects("walk", &[effect]).expect("checked").into_iter().collect::<Vec<String>>()
    };
    for fits in [true, false] {
        assert_eq!(findings(Data::Bool(fits)), Vec::<String>::new());
    }
    for other in [Data::Str("no".into()), Data::Str("true".into()), Data::Int(1), Data::None] {
        assert_eq!(findings(other), ["Tool 'walk': effect 0 for_each along_route must be true or false"]);
    }
}
