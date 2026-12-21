//! Spending a tool's declared cost (`spends`, `ruleset/resources.rs`): whether the holder can
//! pay, the charge (with any refill), and the player's words for the cost and for a cost that
//! can't be paid.
//!
//! The cost is data first ([`Cost`]): each entry of `spends` with its alternatives, their
//! resources' labels and amounts. The two sentences are built from it in [`cost_text`] and
//! [`unpaid_text`] alone, so the player's wording has one place.
//!
//! Nothing here commits: a charge writes the counts on the tool's own bridge, which the caller
//! keeps only when the whole tool succeeds.

use std::collections::BTreeMap;

use super::bridge::StateBridge;
use super::error::ExecError;
use crate::expr::value::{Dict, Value};
use crate::ruleset::resources::{Amount, Payment, Resource, Spend};

/// One payable alternative, as the player is told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Price {
    pub resource: String,
    pub label: String,
    pub amount: i64,
    /// The key's value for a keyed resource (the charm, the slot).
    pub key: Option<String>,
}

/// One entry of a tool's cost: a payment, or alternatives of which the first payable pays.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cost {
    pub alternatives: Vec<Price>,
}

/// One count to take: the holder entity, the field path (with the key), how much, and what a
/// refill first converts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charge {
    pub entity: String,
    pub field: String,
    pub amount: i64,
    pub refill: Option<Refilled>,
}

/// A refill made to pay a charge: `spend` taken from `field`, `gives` added to the charge's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refilled {
    pub field: String,
    pub spend: i64,
    pub gives: i64,
}

/// A tool's cost, ready to charge, or the cost and the entries that can't be paid.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Pay { cost: Vec<Cost>, charges: Vec<Charge> },
    Unpaid { cost: Vec<Cost>, short: Vec<Cost> },
}

/// What the plan reads: the holder's counts and entity, and a count expression's value over the
/// holder's entity.
pub trait Counts {
    /// The integer at `field` of `entity`; `None` when it isn't an integer.
    fn count(&self, entity: &str, field: &str) -> Option<i64>;
    /// A refresh's or refill's count, evaluated over the holder's entity.
    fn evaluate(&self, entity: &str, expression: &str) -> Option<i64>;
}

/// The bridge's counts, with an expression evaluator over the holder's entity.
pub struct BridgeCounts<'a, F: Fn(&Value, &str) -> Option<i64>> {
    pub bridge: &'a dyn StateBridge,
    pub evaluate: F,
}

impl<F: Fn(&Value, &str) -> Option<i64>> Counts for BridgeCounts<'_, F> {
    fn count(&self, entity: &str, field: &str) -> Option<i64> {
        match self.bridge.read_field(entity, field) {
            Ok(Value::Int(count)) => Some(count),
            Ok(Value::None) => Some(0),
            _ => None,
        }
    }

    fn evaluate(&self, entity: &str, expression: &str) -> Option<i64> {
        let snapshot = self.bridge.get_entity(entity).ok()?;
        (self.evaluate)(&snapshot, expression)
    }
}

fn input_text(params: &Dict, name: &str) -> Option<String> {
    match params.get(name)? {
        Value::Str(text) => Some(text.to_string()),
        Value::Int(number) => Some(number.to_string()),
        _ => None,
    }
}

fn amount_of(amount: &Amount, params: &Dict) -> Option<i64> {
    match amount {
        Amount::Number(number) => Some(*number),
        Amount::Text(name) => match params.get(name.as_str())? {
            Value::Int(number) => Some(*number),
            _ => None,
        },
    }
}

/// A count expression's value: a number, or the expression over the holder's entity.
fn count_value(amount: &Amount, entity: &str, counts: &dyn Counts) -> Option<i64> {
    match amount {
        Amount::Number(number) => Some(*number),
        Amount::Text(expression) => {
            expression.trim().parse().ok().or_else(|| counts.evaluate(entity, expression))
        }
    }
}

/// The plan of `spends` for these inputs: every entry payable, each with its charge, or the
/// entries that can't be paid. An input the cost names that isn't given is a failure of the
/// Ruleset's declaration, which admission and the Ruleset check keep from happening.
pub fn plan(
    spends: &[Spend],
    resources: &BTreeMap<String, Resource>,
    params: &Dict,
    counts: &dyn Counts,
) -> Result<Plan, ExecError> {
    let mut cost = Vec::new();
    let mut charges = Vec::new();
    let mut short = Vec::new();
    for spend in spends {
        let mut alternatives = Vec::new();
        let mut paid = None;
        for payment in spend.payments() {
            let (price, charge) = priced(payment, resources, params, counts)?;
            alternatives.push(price);
            if paid.is_none() {
                paid = charge;
            }
        }
        let entry = Cost { alternatives };
        match paid {
            Some(charge) => charges.push(charge),
            None => short.push(entry.clone()),
        }
        cost.push(entry);
    }
    // Two entries may take from the same count (an action and a refill from it): each charge
    // was checked alone, so check them together.
    if short.is_empty() && !together(&charges, counts) {
        short = cost.clone();
    }
    Ok(if short.is_empty() { Plan::Pay { cost, charges } } else { Plan::Unpaid { cost, short } })
}

/// Whether the charges can all be taken: no count goes below zero once every one is taken.
fn together(charges: &[Charge], counts: &dyn Counts) -> bool {
    let mut taken: BTreeMap<(&str, &str), i64> = BTreeMap::new();
    for charge in charges {
        *taken.entry((&charge.entity, &charge.field)).or_default() += charge.amount;
        if let Some(refill) = &charge.refill {
            *taken.entry((&charge.entity, &refill.field)).or_default() += refill.spend;
            *taken.entry((&charge.entity, &charge.field)).or_default() -= refill.gives;
        }
    }
    taken
        .iter()
        .all(|((entity, field), taken)| counts.count(entity, field).is_some_and(|count| count >= *taken))
}

/// One payment's price, and its charge when the holder can pay it now.
fn priced(
    payment: &Payment,
    resources: &BTreeMap<String, Resource>,
    params: &Dict,
    counts: &dyn Counts,
) -> Result<(Price, Option<Charge>), ExecError> {
    let undeclared =
        |what: &str| ExecError::package_runtime(format!("Tool cost {what}: '{}'", payment.resource));
    let resource =
        resources.get(&payment.resource).ok_or_else(|| undeclared("names an undeclared resource"))?;
    let amount = amount_of(&payment.amount, params).ok_or_else(|| undeclared("amount is not an integer"))?;
    let key = match &payment.key {
        Some(key) => Some(input_text(params, key).ok_or_else(|| undeclared("key is not given"))?),
        None => None,
    };
    let price =
        Price { resource: payment.resource.clone(), label: resource.label.clone(), amount, key: key.clone() };
    let Some(entity) = input_text(params, &payment.holder) else {
        return Err(undeclared("holder is not given"));
    };
    let field = match &key {
        Some(key) => format!("{}.{key}", resource.field),
        None => resource.field.clone(),
    };
    let have = counts.count(&entity, &field).unwrap_or(0);
    if amount <= 0 || have >= amount {
        return Ok((price, Some(Charge { entity, field, amount: amount.max(0), refill: None })));
    }
    let Some(refill) = &resource.refill else { return Ok((price, None)) };
    let Some(from) = resources.get(&refill.from) else { return Ok((price, None)) };
    let gives = count_value(&refill.gives, &entity, counts).unwrap_or(0);
    let available = counts.count(&entity, &from.field).unwrap_or(0);
    if gives <= 0 || available < refill.spend || have + gives < amount {
        return Ok((price, None));
    }
    let refilled = Refilled { field: from.field.clone(), spend: refill.spend, gives };
    Ok((price, Some(Charge { entity, field, amount, refill: Some(refilled) })))
}

/// Takes the charges on the bridge: each refill first, then the count.
pub fn charge(bridge: &mut dyn StateBridge, charges: &[Charge]) -> Result<(), ExecError> {
    for charge in charges {
        if let Some(refill) = &charge.refill {
            bridge.modify_field(&charge.entity, &refill.field, -refill.spend)?;
            bridge.modify_field(&charge.entity, &charge.field, refill.gives)?;
        }
        bridge.modify_field(&charge.entity, &charge.field, -charge.amount)?;
    }
    Ok(())
}

fn price_text(price: &Price) -> String {
    match &price.key {
        Some(key) => format!("{} {} ({key})", price.amount, price.label),
        None => format!("{} {}", price.amount, price.label),
    }
}

/// The cost in the player's words: "1 Nerve or 2 Stamina, 1 Charm use (storm)".
pub fn cost_text(cost: &[Cost]) -> String {
    cost.iter()
        .map(|entry| entry.alternatives.iter().map(price_text).collect::<Vec<_>>().join(" or "))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A cost that can't be paid, in the player's words: "No Loaded shot or Stamina left".
pub fn unpaid_text(short: &[Cost]) -> String {
    let mut labels: Vec<&str> = Vec::new();
    for price in short.iter().flat_map(|entry| &entry.alternatives) {
        if !labels.contains(&price.label.as_str()) {
            labels.push(&price.label);
        }
    }
    format!("Not enough {} left", labels.join(" or "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ruleset::resources::{Refill, Refresh};

    struct Held(BTreeMap<(String, String), i64>);

    impl Counts for Held {
        fn count(&self, entity: &str, field: &str) -> Option<i64> {
            Some(self.0.get(&(entity.to_owned(), field.to_owned())).copied().unwrap_or(0))
        }
        fn evaluate(&self, _entity: &str, expression: &str) -> Option<i64> {
            (expression == "hands").then_some(2)
        }
    }

    fn held(counts: &[(&str, i64)]) -> Held {
        Held(counts.iter().map(|(field, count)| (("ann".to_owned(), (*field).to_owned()), *count)).collect())
    }

    fn resource(label: &str, field: &str) -> Resource {
        Resource {
            label: label.into(),
            kind: "sailor".into(),
            field: field.into(),
            keyed: false,
            refresh: None,
            refill: None,
            granted_by: Vec::new(),
        }
    }

    fn resources() -> BTreeMap<String, Resource> {
        let mut shots = resource("Loaded shot", "shots");
        shots.refresh = Some(Refresh { at: "turn_start".into(), to: Amount::Number(0) });
        shots.refill = Some(Refill { from: "stamina".into(), spend: 1, gives: Amount::Text("hands".into()) });
        let mut charms = resource("Charm use", "charms");
        charms.keyed = true;
        BTreeMap::from([
            ("stamina".to_owned(), resource("Stamina", "stamina")),
            ("nerve".to_owned(), resource("Nerve", "nerve")),
            ("shots".to_owned(), shots),
            ("charm_use".to_owned(), charms),
        ])
    }

    fn pay(resource: &str, amount: Amount) -> Payment {
        Payment { resource: resource.into(), amount, holder: "sailor".into(), key: None }
    }

    fn params() -> Dict {
        let mut params = Dict::new();
        params.insert("sailor".into(), Value::Str("ann".into()));
        params.insert("charm".into(), Value::Str("storm".into()));
        params.insert("effort".into(), Value::Int(3));
        params
    }

    fn brace() -> Vec<Spend> {
        vec![Spend::OneOf {
            one_of: vec![pay("nerve", Amount::Number(1)), pay("stamina", Amount::Number(2))],
        }]
    }

    #[test]
    fn the_first_payable_alternative_pays() {
        let Ok(Plan::Pay { cost, charges }) =
            plan(&brace(), &resources(), &params(), &held(&[("stamina", 2)]))
        else {
            panic!("payable")
        };
        assert_eq!(
            charges,
            [Charge { entity: "ann".into(), field: "stamina".into(), amount: 2, refill: None }]
        );
        assert_eq!(cost_text(&cost), "1 Nerve or 2 Stamina");
        let Ok(Plan::Pay { charges, .. }) =
            plan(&brace(), &resources(), &params(), &held(&[("nerve", 1), ("stamina", 2)]))
        else {
            panic!("payable")
        };
        assert_eq!(charges[0].field, "nerve");
    }

    #[test]
    fn a_cost_no_alternative_can_pay_is_unpaid_with_its_reason() {
        let Ok(Plan::Unpaid { short, .. }) =
            plan(&brace(), &resources(), &params(), &held(&[("stamina", 1)]))
        else {
            panic!("unpaid")
        };
        assert_eq!(unpaid_text(&short), "Not enough Nerve or Stamina left");
    }

    #[test]
    fn a_refill_converts_another_count_when_none_is_left() {
        let fire = vec![Spend::Pay(pay("shots", Amount::Number(1)))];
        let Ok(Plan::Pay { charges, .. }) = plan(&fire, &resources(), &params(), &held(&[("stamina", 1)]))
        else {
            panic!("payable by refill")
        };
        let refill = Refilled { field: "stamina".into(), spend: 1, gives: 2 };
        assert_eq!(charges[0].refill, Some(refill));
        assert!(matches!(plan(&fire, &resources(), &params(), &held(&[])), Ok(Plan::Unpaid { .. })));
    }

    #[test]
    fn a_keyed_count_and_an_input_amount_are_charged_from_the_inputs() {
        let mut keyed = pay("charm_use", Amount::Number(1));
        keyed.key = Some("charm".into());
        let spends = vec![Spend::Pay(keyed), Spend::Pay(pay("nerve", Amount::Text("effort".into())))];
        let Ok(Plan::Pay { cost, charges }) =
            plan(&spends, &resources(), &params(), &held(&[("charms.storm", 1), ("nerve", 3)]))
        else {
            panic!("payable")
        };
        assert_eq!(charges[0].field, "charms.storm");
        assert_eq!(charges[1].amount, 3);
        assert_eq!(cost_text(&cost), "1 Charm use (storm), 3 Nerve");
    }

    #[test]
    fn two_entries_taking_from_one_count_are_checked_together() {
        let spends =
            vec![Spend::Pay(pay("nerve", Amount::Number(1))), Spend::Pay(pay("nerve", Amount::Number(1)))];
        assert!(matches!(
            plan(&spends, &resources(), &params(), &held(&[("nerve", 1)])),
            Ok(Plan::Unpaid { .. })
        ));
        assert!(matches!(
            plan(&spends, &resources(), &params(), &held(&[("nerve", 2)])),
            Ok(Plan::Pay { .. })
        ));
    }
}
