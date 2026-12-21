//! Spending a tool's declared cost (`spends`, `ruleset/resources.rs`): whether the holder can
//! pay, the charge (with any refill), the player's words for the cost and for a cost that can't
//! be paid, and the refresh of `turn_start` resources at the turn boundaries the Ruleset declares
//! (`action_guarantees.boundaries`, `ruleset/action_guarantees.rs`).
//!
//! The cost is data first ([`Cost`]): each entry of `spends` with its alternatives, their
//! resources' labels and amounts. The two sentences are built from it in [`cost_text`] and
//! [`unpaid_text`] alone, so the player's wording has one place.
//!
//! Turns are running from the first turn-start run until a `fight_end` run: the engine keeps
//! that in the combat state's [`TURNS_RUNNING`]. While they run, every resource is checked and
//! spent as stored; while they don't, a `turn_start` resource costs nothing. A `turn_start`
//! resource whose field is absent reads as its refresh, so creating a holder needn't write it;
//! any other resource's absent field reads as 0.
//!
//! Nothing here commits: a charge or a refresh writes the counts on the tool's own bridge, which
//! the caller keeps only when the whole tool succeeds.

use std::collections::{BTreeMap, BTreeSet};

use super::bridge::StateBridge;
pub use super::charges::{Charge, Cost, Price, Refilled};
use super::error::ExecError;
use crate::expr::value::{Dict, Value};
use crate::ruleset::action_guarantees::ActionGuarantees;
use crate::ruleset::resources::{self, Amount, Payment, Resource, Spend, TURN_START};
use sylvia_base::yaml::Data;

/// The combat state's field that says turns are running: set at a turn-start run, cleared at a
/// `fight_end` run, written only when it changes. Absent reads as false.
pub const TURNS_RUNNING: &str = "turns_running";

/// A tool that begins a turn: the input naming whose turn it is, and that input's declared kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnHolder {
    pub holder: String,
    pub kind: Option<String>,
}

/// What a runtime's tools pay and when its turns start: its resources and its boundaries.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ledger {
    pub resources: BTreeMap<String, Resource>,
    pub turn_start: BTreeMap<String, TurnHolder>,
    pub fight_end: Vec<String>,
}

impl Ledger {
    /// The ledger of a resolved runtime, or `None` when it declares no resources. Admission
    /// validated the sections, so a boundary section that doesn't parse is read as absent.
    pub fn read(runtime: &Data) -> Option<Self> {
        let resources = resources::declared(runtime).filter(|declared| !declared.is_empty())?;
        let tools = match runtime.get_str("tools") {
            Some(Data::Dict(pairs)) => pairs.clone(),
            _ => Vec::new(),
        };
        let guarantees = runtime
            .get_str("action_guarantees")
            .and_then(|section| ActionGuarantees::parse(section, &tools).ok())
            .unwrap_or_default();
        let kind_of = |tool: &str, holder: &str| -> Option<String> {
            let (_, definition) =
                tools.iter().find(|(name, _)| matches!(name, Data::Str(name) if name == tool))?;
            let Some(Data::List(parameters)) = definition.get_str("parameters") else { return None };
            let parameter = parameters.iter().find(
                |parameter| matches!(parameter.get_str("name"), Some(Data::Str(name)) if name == holder),
            )?;
            match parameter.get_str("kind") {
                Some(Data::Str(kind)) => Some(kind.clone()),
                _ => None,
            }
        };
        let turn_start = guarantees
            .boundaries
            .turn_start
            .iter()
            .map(|start| {
                let holder =
                    TurnHolder { holder: start.holder.clone(), kind: kind_of(&start.tool, &start.holder) };
                (start.tool.clone(), holder)
            })
            .collect();
        Some(Self { resources, turn_start, fight_end: guarantees.boundaries.fight_end })
    }

    /// Whether `tool` ends a fight.
    pub fn ends_fight(&self, tool: &str) -> bool {
        self.fight_end.iter().any(|name| name == tool)
    }
}

/// Whether a resource refreshes at the start of its holder's turn.
fn per_turn(resource: &Resource) -> bool {
    resource.refresh.as_ref().is_some_and(|refresh| refresh.at == TURN_START)
}

/// Whether the combat state says turns are running.
pub fn turns_running(combat: &Dict) -> bool {
    matches!(combat.get(TURNS_RUNNING), Some(Value::Bool(true)))
}

/// Sets [`TURNS_RUNNING`], writing only when it changes.
pub fn set_turns_running(bridge: &mut dyn StateBridge, running: bool) {
    if turns_running(bridge.combat()) != running {
        bridge.combat_mut().insert(TURNS_RUNNING.into(), Value::Bool(running));
    }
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
    /// The integer at `field` of `entity`; `None` when it is absent or isn't an integer.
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

/// What a resource's count at `field` reads as: the stored integer, or, when absent, its
/// refresh for a `turn_start` resource and 0 for any other.
fn held(resource: &Resource, entity: &str, field: &str, counts: &dyn Counts) -> i64 {
    counts.count(entity, field).unwrap_or_else(|| match &resource.refresh {
        Some(refresh) if per_turn(resource) => count_value(&refresh.to, entity, counts).unwrap_or(0),
        _ => 0,
    })
}

/// The part of a cost an option's check can decide before the player picks its open inputs: a
/// payment whose holder, amount or key is still to pick is left to the check on the pick, and
/// an entry left with no payment goes. Every payment when nothing is open.
pub fn decided_part(spends: &[Spend], open: &BTreeSet<String>) -> Vec<Spend> {
    let decided = |payment: &&Payment| {
        let named = |name: &str| open.contains(name);
        let amount = match &payment.amount {
            Amount::Number(_) => false,
            Amount::Text(name) => named(name),
        };
        !(named(&payment.holder) || amount || payment.key.as_deref().is_some_and(named))
    };
    spends
        .iter()
        .filter_map(|spend| {
            let kept: Vec<Payment> = spend.payments().iter().filter(decided).cloned().collect();
            match (spend, kept.len()) {
                (_, 0) => None,
                (Spend::Pay(_), _) => Some(Spend::Pay(kept.into_iter().next().expect("one kept"))),
                (Spend::OneOf { .. }, _) => Some(Spend::OneOf { one_of: kept }),
            }
        })
        .collect()
}

/// The plan of `spends` for these inputs: every entry payable, each with its charge, or the
/// entries that can't be paid. While turns aren't running a `turn_start` resource is free. An
/// input the cost names that isn't given is a failure of the Ruleset's declaration, which
/// admission and the Ruleset check keep from happening.
pub fn plan(
    spends: &[Spend],
    resources: &BTreeMap<String, Resource>,
    params: &Dict,
    counts: &dyn Counts,
    running: bool,
) -> Result<Plan, ExecError> {
    let mut cost = Vec::new();
    let mut charges = Vec::new();
    let mut short = Vec::new();
    for spend in spends {
        let mut alternatives = Vec::new();
        let mut paid = None;
        for payment in spend.payments() {
            let (price, charge) = priced(payment, resources, params, counts, running)?;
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
    if short.is_empty() && after(&charges).values().any(|count| *count < 0) {
        short = cost.clone();
    }
    Ok(if short.is_empty() { Plan::Pay { cost, charges } } else { Plan::Unpaid { cost, short } })
}

/// Each count the charges touch, as it holds once every charge is taken.
fn after(charges: &[Charge]) -> BTreeMap<(String, String), i64> {
    let mut counts: BTreeMap<(String, String), i64> = BTreeMap::new();
    for charge in charges {
        let at = (charge.entity.clone(), charge.field.clone());
        counts.entry(at.clone()).or_insert(charge.have);
        if let Some(refill) = &charge.refill {
            let from = (charge.entity.clone(), refill.field.clone());
            *counts.entry(from).or_insert(refill.have) -= refill.spend;
            *counts.entry(at.clone()).or_default() += refill.gives;
        }
        *counts.entry(at).or_default() -= charge.amount;
    }
    counts
}

/// One payment's price, and its charge when the holder can pay it now.
fn priced(
    payment: &Payment,
    resources: &BTreeMap<String, Resource>,
    params: &Dict,
    counts: &dyn Counts,
    running: bool,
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
    let have = held(resource, &entity, &field, counts);
    // Outside running turns a per-turn count is neither checked nor spent.
    let amount = if !running && per_turn(resource) { 0 } else { amount.max(0) };
    if have >= amount {
        return Ok((price, Some(Charge { entity, field, have, amount, refill: None })));
    }
    let Some(refill) = &resource.refill else { return Ok((price, None)) };
    let Some(from) = resources.get(&refill.from) else { return Ok((price, None)) };
    let gives = count_value(&refill.gives, &entity, counts).unwrap_or(0);
    let available = held(from, &entity, &from.field, counts);
    // Outside running turns a per-turn source is free too: the conversion takes nothing from it.
    let spend = if !running && per_turn(from) { 0 } else { refill.spend };
    if gives <= 0 || available < spend || have + gives < amount {
        return Ok((price, None));
    }
    let refilled = Refilled { field: from.field.clone(), have: available, spend, gives };
    Ok((price, Some(Charge { entity, field, have, amount, refill: Some(refilled) })))
}

/// Takes the charges on the bridge: each count touched is written once, as it holds after every
/// charge (a refill first converts), and only when it changed.
pub fn charge(bridge: &mut dyn StateBridge, charges: &[Charge]) -> Result<(), ExecError> {
    let mut before: BTreeMap<(String, String), i64> = BTreeMap::new();
    for charge in charges {
        before.entry((charge.entity.clone(), charge.field.clone())).or_insert(charge.have);
        if let Some(refill) = &charge.refill {
            before.entry((charge.entity.clone(), refill.field.clone())).or_insert(refill.have);
        }
    }
    for ((entity, field), count) in after(charges) {
        if before.get(&(entity.clone(), field.clone())) != Some(&count) {
            bridge.write_field(&entity, &field, Value::Int(count))?;
        }
    }
    Ok(())
}

/// Refreshes `entity`'s `turn_start` resources: those of `kind`, or, without one, every
/// `turn_start` resource whose field the entity holds. A count is written only where it holds
/// a number other than its refresh; an absent count already reads as its refresh. Returns
/// whether anything was written.
pub fn refresh(
    bridge: &mut dyn StateBridge,
    resources: &BTreeMap<String, Resource>,
    kind: Option<&str>,
    entity: &str,
    evaluate: &dyn Fn(&Value, &str) -> Option<i64>,
) -> Result<bool, ExecError> {
    let mut writes = Vec::new();
    {
        let counts = BridgeCounts { bridge: &*bridge, evaluate };
        for resource in resources.values().filter(|resource| per_turn(resource)) {
            if kind.is_some_and(|kind| kind != resource.kind) {
                continue;
            }
            let Some(refresh) = &resource.refresh else { continue };
            let Some(to) = count_value(&refresh.to, entity, &counts) else { continue };
            let fields: Vec<String> = if resource.keyed {
                match bridge.read_field(entity, &resource.field) {
                    Ok(Value::Dict(map)) => {
                        map.keys().map(|key| format!("{}.{key}", resource.field)).collect()
                    }
                    _ => Vec::new(),
                }
            } else {
                vec![resource.field.clone()]
            };
            for field in fields {
                if counts.count(entity, &field).is_some_and(|count| count != to) {
                    writes.push((field, to));
                }
            }
        }
    }
    let wrote = !writes.is_empty();
    for (field, to) in writes {
        bridge.write_field(entity, &field, Value::Int(to))?;
    }
    Ok(wrote)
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

/// A cost that can't be paid, in the player's words: "Not enough Nerve or Stamina left".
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
            self.0.get(&(entity.to_owned(), field.to_owned())).copied()
        }
        fn evaluate(&self, _entity: &str, expression: &str) -> Option<i64> {
            (expression == "hands").then_some(2)
        }
    }

    fn counts(counts: &[(&str, i64)]) -> Held {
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
            plan(&brace(), &resources(), &params(), &counts(&[("stamina", 2)]), true)
        else {
            panic!("payable")
        };
        assert_eq!(
            charges,
            [Charge { entity: "ann".into(), field: "stamina".into(), have: 2, amount: 2, refill: None }]
        );
        assert_eq!(cost_text(&cost), "1 Nerve or 2 Stamina");
        let Ok(Plan::Pay { charges, .. }) =
            plan(&brace(), &resources(), &params(), &counts(&[("nerve", 1), ("stamina", 2)]), true)
        else {
            panic!("payable")
        };
        assert_eq!(charges[0].field, "nerve");
    }

    #[test]
    fn a_cost_no_alternative_can_pay_is_unpaid_with_its_reason() {
        let Ok(Plan::Unpaid { short, .. }) =
            plan(&brace(), &resources(), &params(), &counts(&[("stamina", 1)]), true)
        else {
            panic!("unpaid")
        };
        assert_eq!(unpaid_text(&short), "Not enough Nerve or Stamina left");
    }

    #[test]
    fn a_refill_converts_another_count_when_none_is_left() {
        let fire = vec![Spend::Pay(pay("shots", Amount::Number(1)))];
        let Ok(Plan::Pay { charges, .. }) =
            plan(&fire, &resources(), &params(), &counts(&[("stamina", 1)]), true)
        else {
            panic!("payable by refill")
        };
        let refill = Refilled { field: "stamina".into(), have: 1, spend: 1, gives: 2 };
        assert_eq!(charges[0].refill, Some(refill));
        assert!(matches!(plan(&fire, &resources(), &params(), &counts(&[]), true), Ok(Plan::Unpaid { .. })));
    }

    #[test]
    fn a_keyed_count_and_an_input_amount_are_charged_from_the_inputs() {
        let mut keyed = pay("charm_use", Amount::Number(1));
        keyed.key = Some("charm".into());
        let spends = vec![Spend::Pay(keyed), Spend::Pay(pay("nerve", Amount::Text("effort".into())))];
        let Ok(Plan::Pay { cost, charges }) =
            plan(&spends, &resources(), &params(), &counts(&[("charms.storm", 1), ("nerve", 3)]), true)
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
            plan(&spends, &resources(), &params(), &counts(&[("nerve", 1)]), true),
            Ok(Plan::Unpaid { .. })
        ));
        assert!(matches!(
            plan(&spends, &resources(), &params(), &counts(&[("nerve", 2)]), true),
            Ok(Plan::Pay { .. })
        ));
    }

    #[test]
    fn an_absent_per_turn_count_reads_as_its_refresh_and_any_other_as_none() {
        let mut stamina = resource("Stamina", "stamina");
        stamina.refresh = Some(Refresh { at: "turn_start".into(), to: Amount::Text("hands".into()) });
        let resources = BTreeMap::from([
            ("stamina".to_owned(), stamina),
            ("nerve".to_owned(), resource("Nerve", "nerve")),
        ]);
        let two = vec![Spend::Pay(pay("stamina", Amount::Number(2)))];
        let Ok(Plan::Pay { charges, .. }) = plan(&two, &resources, &params(), &counts(&[]), true) else {
            panic!("an absent stamina reads as its refresh, 2")
        };
        assert_eq!(charges[0].have, 2);
        let nerve = vec![Spend::Pay(pay("nerve", Amount::Number(1)))];
        assert!(matches!(plan(&nerve, &resources, &params(), &counts(&[]), true), Ok(Plan::Unpaid { .. })));
    }

    #[test]
    fn outside_running_turns_a_per_turn_count_is_free_and_any_other_is_spent() {
        let fire =
            vec![Spend::Pay(pay("shots", Amount::Number(1))), Spend::Pay(pay("nerve", Amount::Number(1)))];
        let Ok(Plan::Pay { charges, .. }) =
            plan(&fire, &resources(), &params(), &counts(&[("nerve", 1)]), false)
        else {
            panic!("the shot is free outside turns")
        };
        assert_eq!((charges[0].amount, charges[1].amount), (0, 1));
        assert!(matches!(
            plan(&fire, &resources(), &params(), &counts(&[("nerve", 1)]), true),
            Ok(Plan::Unpaid { .. })
        ));
    }

    fn bridge(sailor: &str) -> crate::exec::MemoryStateBridge {
        let entities = serde_json::from_str::<serde_json::Value>(&format!(
            r#"{{"ann": {sailor}, "eel": {{"bite": 1}}}}"#
        ))
        .expect("JSON");
        let mut state = Dict::new();
        state.insert("tide.entities".into(), Value::from_json(&entities));
        crate::exec::MemoryStateBridge::new("tide", &state, None).expect("bridge")
    }

    #[test]
    fn a_charge_writes_each_count_once_as_it_holds_after_every_charge() {
        let mut bridge = bridge(r#"{"stamina": 3}"#);
        let charges = vec![
            Charge {
                entity: "ann".into(),
                field: "shots".into(),
                have: 0,
                amount: 1,
                refill: Some(Refilled { field: "stamina".into(), have: 3, spend: 1, gives: 2 }),
            },
            Charge { entity: "ann".into(), field: "stamina".into(), have: 3, amount: 2, refill: None },
            Charge { entity: "ann".into(), field: "nerve".into(), have: 0, amount: 0, refill: None },
        ];
        charge(&mut bridge, &charges).expect("charged");
        assert_eq!(bridge.read_field("ann", "shots").ok(), Some(Value::Int(1)));
        assert_eq!(bridge.read_field("ann", "stamina").ok(), Some(Value::Int(0)));
        // A free charge writes nothing: the absent count stays absent.
        assert_eq!(bridge.read_field("ann", "nerve").ok(), Some(Value::None));
    }

    #[test]
    fn a_refresh_writes_only_a_held_count_that_differs_and_only_for_the_kind() {
        let hands = |_: &Value, expression: &str| (expression == "hands").then_some(2);
        let mut resources = resources();
        resources.get_mut("stamina").expect("stamina").refresh =
            Some(Refresh { at: "turn_start".into(), to: Amount::Text("hands".into()) });
        let mut bridge = bridge(r#"{"stamina": 0, "shots": 0}"#);
        assert!(refresh(&mut bridge, &resources, Some("sailor"), "ann", &hands).expect("refreshed"));
        assert_eq!(bridge.read_field("ann", "stamina").ok(), Some(Value::Int(2)));
        // Shots already hold their refresh, 0: nothing to write.
        assert!(!refresh(&mut bridge, &resources, Some("sailor"), "ann", &hands).expect("refreshed"));
        assert!(!refresh(&mut bridge, &resources, Some("eel"), "ann", &hands).expect("no eel resources"));
        // Without a kind, only the fields an entity holds: the eel has none.
        assert!(!refresh(&mut bridge, &resources, None, "eel", &hands).expect("nothing held"));
        assert_eq!(bridge.read_field("eel", "stamina").ok(), Some(Value::None));
    }

    #[test]
    fn outside_running_turns_a_refill_takes_nothing_from_a_per_turn_source() {
        let mut resources = resources();
        let mut stamina = resource("Stamina", "stamina");
        stamina.refresh = Some(Refresh { at: "turn_start".into(), to: Amount::Number(3) });
        resources.insert("stamina".into(), stamina);
        let mut nerve = resource("Nerve", "nerve");
        nerve.refill = Some(Refill { from: "stamina".into(), spend: 2, gives: Amount::Number(1) });
        resources.insert("nerve".into(), nerve);
        let steady = vec![Spend::Pay(pay("nerve", Amount::Number(1)))];
        let held = counts(&[("stamina", 2)]);
        let Ok(Plan::Pay { charges, .. }) = plan(&steady, &resources, &params(), &held, false) else {
            panic!("payable by a free refill")
        };
        let refill = Refilled { field: "stamina".into(), have: 2, spend: 0, gives: 1 };
        assert_eq!(charges[0].refill, Some(refill));
        // In running turns the same refill takes its stamina.
        let Ok(Plan::Pay { charges, .. }) = plan(&steady, &resources, &params(), &held, true) else {
            panic!("payable by a refill")
        };
        assert_eq!(charges[0].refill.as_ref().map(|refill| refill.spend), Some(2));
        // Out of turns, even an empty per-turn source refills for nothing.
        let empty = counts(&[("stamina", 0)]);
        assert!(matches!(plan(&steady, &resources, &params(), &empty, false), Ok(Plan::Pay { .. })));
    }
}
