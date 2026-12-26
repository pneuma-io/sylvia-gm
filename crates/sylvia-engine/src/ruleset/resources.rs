//! `resources` and a tool's `spends`: what a tool costs, declared once.
//!
//! A Ruleset declares each counted resource (the field of a state kind that holds the count) and
//! each tool's cost in those resources. The engine then derives the precondition, spends the cost
//! before the effects, states the cost to the player and refreshes the count at the declared turn
//! boundary; the tools' own effects never write the field, except the tools a resource names in
//! `granted_by`. Nothing here names a game; it reads only the declarations.
//!
//! ```yaml
//! resources:
//!   stamina: {label: Stamina, kind: sailor, field: stamina, refresh: {at: turn_start, to: 6}}
//!   shots:   {label: Loaded shot, kind: sailor, field: loaded_shots,
//!             refill: {from: stamina, spend: 1, gives: 2}}
//!   charm_use: {label: Charm use, kind: sailor, field: charms, keyed: true}
//! tools:
//!   brace:
//!     spends:
//!     - one_of:                 # the first the holder can pay pays, in this order
//!       - {resource: nerve, amount: 1, holder: sailor}
//!       - {resource: stamina, amount: 2, holder: sailor}
//!     - {resource: nerve, amount: 1, holder: sailor, when: stance == 'braced'}
//! ```
//!
//! This module reads the declarations into types. Their findings are the Ruleset check's
//! (`sylvia-app` `ruleset_check/rules_resources.rs`); admission has checked their shapes
//! (`package_runtime.json`).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};
use sylvia_base::yaml::Data;

/// The section's key in a runtime.
pub const SECTION: &str = "resources";
/// A tool's key for its cost.
pub const SPENDS: &str = "spends";
/// The one refresh time the engine applies: the holder's own turn start.
pub const TURN_START: &str = "turn_start";
/// The root an expression reads for a character's entity: a resource holder's in a refresh's or
/// refill's count, the character's in a control's `granted_when`.
pub const ENTITY_ROOT: &str = "actor_state";

/// A number, or an expression (or, in a spend, an input's name) that gives one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Amount {
    Number(i64),
    Text(String),
}

/// One counted resource.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Resource {
    pub label: String,
    /// The state kind of the entity that holds it.
    pub kind: String,
    /// The kind's field that holds the count, dotted.
    pub field: String,
    /// One count per key: the field is a map of integers.
    #[serde(default)]
    pub keyed: bool,
    pub refresh: Option<Refresh>,
    /// In the author's order: the first source that can pay refills it.
    #[serde(default, deserialize_with = "one_or_more")]
    pub refill: Vec<Refill>,
    /// The tools that may give it back; each writes the field.
    #[serde(default)]
    pub granted_by: Vec<String>,
}

impl Resource {
    /// The field's path in its kind.
    pub fn path(&self) -> Vec<String> {
        self.field.split('.').map(str::to_owned).collect()
    }
}

/// When the engine sets the count, and to what.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refresh {
    pub at: String,
    pub to: Amount,
}

/// Paying with none left first converts `spend` of resource `from` into `gives` of this one.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Refill {
    pub from: String,
    pub spend: i64,
    pub gives: Amount,
}

/// A `refill` as declared: one source, or a list of them.
fn one_or_more<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<Refill>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Declared {
        One(Refill),
        Ordered(Vec<Refill>),
    }
    Ok(match Declared::deserialize(deserializer)? {
        Declared::One(refill) => vec![refill],
        Declared::Ordered(refills) => refills,
    })
}

/// One payment: `amount` of `resource`, held by the tool input `holder`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Payment {
    pub resource: String,
    /// A number, an integer input's name, or an expression over what `when` reads.
    pub amount: Amount,
    pub holder: String,
    /// For a keyed resource: the tool input that picks the count.
    pub key: Option<String>,
    /// The condition under which this payment is part of the cost, over the tool's inputs and
    /// `definitions`; without one it always is.
    pub when: Option<String>,
}

/// One entry of a tool's `spends`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Spend {
    /// Alternatives in the author's order: the first the holder can pay pays.
    OneOf {
        one_of: Vec<Payment>,
    },
    Pay(Payment),
}

impl Payment {
    /// The expression its amount is worked out from; `None` for a number or an input's name.
    pub fn amount_expression(&self) -> Option<&str> {
        match &self.amount {
            Amount::Text(text) if !names_an_input(text) => Some(text),
            _ => None,
        }
    }
}

/// Whether a payment's `amount` is an input's name, and no expression.
pub fn names_an_input(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_lowercase())
        && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Spend {
    /// Its payments: the one, or each alternative.
    pub fn payments(&self) -> &[Payment] {
        match self {
            Self::OneOf { one_of } => one_of,
            Self::Pay(payment) => std::slice::from_ref(payment),
        }
    }

    /// Its payments, each with its path, for the entry at `path`.
    pub fn located(&self, path: &str) -> Vec<(String, &Payment)> {
        match self {
            Self::OneOf { one_of } => one_of
                .iter()
                .enumerate()
                .map(|(choice, payment)| (format!("{path}.one_of[{choice}]"), payment))
                .collect(),
            Self::Pay(payment) => vec![(path.to_owned(), payment)],
        }
    }
}

/// The runtime's resources by name, or `None` when it declares none. A declaration admission
/// would refuse reads as absent.
pub fn declared(raw: &Data) -> Option<BTreeMap<String, Resource>> {
    declared_in(raw.get_str(SECTION)?)
}

/// [`declared`] from the `resources` section itself.
pub fn declared_in(section: &Data) -> Option<BTreeMap<String, Resource>> {
    serde_json::from_value(section.to_loaded().to_json().ok()?).ok()
}

/// A tool's cost, or `None` when it declares none.
pub fn spends(tool: &Data) -> Option<Vec<Spend>> {
    spends_of(tool.get_str(SPENDS)?)
}

/// A `spends` list's entries, or `None` when it isn't one.
pub fn spends_of(spends: &Data) -> Option<Vec<Spend>> {
    serde_json::from_value(spends.to_loaded().to_json().ok()?).ok()
}

/// Each resource's kind and field path: the fields the engine writes (spending, refilling and
/// refreshing them), so the state check counts them as written.
pub fn engine_written(raw: &Data) -> Vec<(String, Vec<String>)> {
    declared(raw)
        .unwrap_or_default()
        .values()
        .map(|resource| (resource.kind.clone(), resource.path()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    const RUNTIME: &str = "
resources:
  stamina: {label: Stamina, kind: sailor, field: stamina, refresh: {at: turn_start, to: 6}}
  shots: {label: Loaded shot, kind: sailor, field: gear.loaded_shots, refill: {from: stamina, spend: 1, gives: 2}}
  charm_use: {label: Charm use, kind: sailor, field: charms, keyed: true}
tools:
  brace:
    spends:
    - one_of:
      - {resource: shots, amount: 1, holder: sailor}
      - {resource: stamina, amount: 2, holder: sailor}
    - {resource: charm_use, amount: effort, holder: sailor, key: charm, when: effort > 1}
";

    #[test]
    fn the_declarations_read_into_types() {
        let raw = data(RUNTIME);
        let resources = declared(&raw).expect("resources");
        assert_eq!(resources["shots"].path(), ["gear", "loaded_shots"]);
        assert_eq!(
            resources["shots"].refill,
            [Refill { from: "stamina".into(), spend: 1, gives: Amount::Number(2) }]
        );
        assert_eq!(
            resources["stamina"].refresh.as_ref().map(|refresh| refresh.at.as_str()),
            Some(TURN_START)
        );
        assert!(resources["charm_use"].keyed);
        let tool = raw.get_str("tools").and_then(|tools| tools.get_str("brace")).expect("brace");
        let spends = spends(tool).expect("spends");
        assert_eq!(spends.len(), 2);
        assert_eq!(spends[0].payments().len(), 2);
        assert_eq!(spends[1].payments()[0].amount, Amount::Text("effort".into()));
        assert_eq!(spends[1].payments()[0].key.as_deref(), Some("charm"));
        assert_eq!(spends[1].payments()[0].when.as_deref(), Some("effort > 1"));
        assert_eq!(spends[0].payments()[0].when, None);
    }

    #[test]
    fn a_refill_is_one_source_or_a_list_in_the_authors_order() {
        let sources = |refill: &str| {
            let raw =
                data(&format!("resources: {{shots: {{label: Shot, kind: sailor, field: shots{refill}}}}}"));
            let shots = declared(&raw).expect("resources").remove("shots").expect("shots");
            shots.refill.into_iter().map(|refill| refill.from).collect::<Vec<_>>()
        };
        assert!(sources("").is_empty());
        assert_eq!(sources(", refill: {from: stamina, spend: 1, gives: 2}"), ["stamina"]);
        assert_eq!(
            sources(", refill: [{from: surge, spend: 1, gives: 2}, {from: stamina, spend: 1, gives: 2}]"),
            ["surge", "stamina"]
        );
    }

    #[test]
    fn each_resource_field_is_written_by_the_engine() {
        let written = engine_written(&data(RUNTIME));
        assert_eq!(
            written,
            [
                ("sailor".to_owned(), vec!["charms".to_owned()]),
                ("sailor".to_owned(), vec!["gear".to_owned(), "loaded_shots".to_owned()]),
                ("sailor".to_owned(), vec!["stamina".to_owned()]),
            ]
        );
    }

    #[test]
    fn a_runtime_without_resources_declares_none() {
        assert_eq!(declared(&data("tools: {}")), None);
        assert!(engine_written(&data("tools: {}")).is_empty());
    }
}
