//! The operations a found route's legs bring to an action, and what may spend them.

use sylvia_engine::expr::eval::{ExecutionBudget, MAX_ROUTE_LEGS, OPERATIONS_PER_LEG};
use sylvia_engine::expr::value::Value;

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
    budget.route.found(&route(5));
    assert!(!budget.route.set_out(&route(4)), "another list isn't the route");
    assert!(budget.route.set_out(&route(5)));
    for _ in 0..5 * OPERATIONS_PER_LEG {
        budget.consume_operation().unwrap();
    }
    assert_eq!(budget.operations.get(), 0, "the action's own are untouched");
    budget.route.arrive();
    // A second look at the same route brings nothing more.
    budget.route.found(&route(5));
    assert!(budget.route.set_out(&route(5)));
    assert_eq!(left(&budget), 20_000);

    let elsewhere = ExecutionBudget::default();
    elsewhere.route.found(&route(5));
    assert_eq!(left(&elsewhere), 20_000, "off the route");
}

#[test]
fn a_longer_route_brings_only_its_further_legs_and_the_total_has_a_ceiling() {
    let budget = ExecutionBudget::default();
    for legs in [3, 5, MAX_ROUTE_LEGS + 30] {
        budget.route.found(&route(legs));
    }
    assert!(budget.route.set_out(&route(MAX_ROUTE_LEGS + 30)));
    assert_eq!(left(&budget), 20_000 + MAX_ROUTE_LEGS * OPERATIONS_PER_LEG);
}
