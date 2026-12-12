//! Which Ruleset tools a model is shown in the current campaign state.
//!
//! A Ruleset may annotate a tool's input schema with `x-sylvia-gm-exposure`: conditions, any one
//! of which makes the tool relevant now. A tool whose conditions all fail is left out of the
//! model's tool list; the authority catalog, engine admission and schema validation are
//! unchanged. The conditions are deliberately simple and Ruleset-neutral:
//!
//! - `{"spells": [spell_id, ...]}`: any listed spell can be cast by a current participant or
//!   prepared creature, or the campaign state records it: a lasting effect keeps the id of the
//!   spell that created it under a spell key (see [`records_spell`]). A free-text value that only
//!   equals a spell id, such as a zone named `daylight` or a rest activity `sleep`, doesn't count;
//! - `{"entity_field": "dotted.path", "op": "not_null" | "true" | "gte1"}`: some saved entity in a
//!   `*.entities` state root has that field and it satisfies the operator.
//!
//! A schema without the annotation, or with a condition this host does not understand, is always
//! shown. Nothing here is specific to the GM: any tool list over Ruleset tools can use it.

use serde_json::Value as Json;
use std::collections::BTreeSet;
use sylvia_base::JsonMap;

pub const EXPOSURE_KEY: &str = "x-sylvia-gm-exposure";
pub const SPELL_SCOPE_KEY: &str = "x-sylvia-gm-spell-scope";

/// One exposure condition a Ruleset declared.
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    /// Any of these spells is castable or recorded in the campaign state.
    Spells(Vec<String>),
    /// Some saved entity's field at this dotted path satisfies the operator.
    EntityField { path: String, op: EntityOp },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntityOp {
    NotNull,
    True,
    /// A number of at least one.
    AtLeastOne,
}

impl EntityOp {
    const ALL: [Self; 3] = [Self::NotNull, Self::True, Self::AtLeastOne];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotNull => "not_null",
            Self::True => "true",
            Self::AtLeastOne => "gte1",
        }
    }

    fn holds(self, value: &Json) -> bool {
        match self {
            Self::NotNull => !value.is_null(),
            Self::True => value == &Json::Bool(true),
            Self::AtLeastOne => value.as_f64().is_some_and(|number| number >= 1.0) && !value.is_boolean(),
        }
    }
}

impl Condition {
    /// The condition a mapping declares, or `None` when this host doesn't understand it.
    fn parse(condition: &JsonMap) -> Option<Self> {
        let keys: BTreeSet<&str> = condition.keys().map(String::as_str).collect();
        if keys == BTreeSet::from(["spells"]) {
            let spells = string_list(condition.get("spells"))?;
            return Some(Self::Spells(spells.into_iter().map(str::to_owned).collect()));
        }
        if keys == BTreeSet::from(["entity_field", "op"]) {
            let path = condition["entity_field"]
                .as_str()
                .filter(|path| !path.is_empty() && path.split('.').all(|part| !part.is_empty()))?;
            let op = condition["op"].as_str()?;
            let op = EntityOp::ALL.into_iter().find(|known| known.as_str() == op)?;
            return Some(Self::EntityField { path: path.to_owned(), op });
        }
        None
    }
}

/// A non-empty list of non-empty strings, else `None`.
fn string_list(value: Option<&Json>) -> Option<Vec<&str>> {
    let Some(Json::Array(items)) = value else { return None };
    if items.is_empty() {
        return None;
    }
    items.iter().map(|item| item.as_str().filter(|text| !text.is_empty())).collect()
}

/// The declared conditions, or `None` when the tool is always shown.
pub fn exposure_conditions(schema: &JsonMap) -> Option<Vec<Condition>> {
    let Some(Json::Object(raw)) = schema.get(EXPOSURE_KEY) else { return None };
    let Some(Json::Array(conditions)) = raw.get("any_of") else { return None };
    if conditions.is_empty() {
        return None;
    }
    conditions.iter().map(|condition| condition.as_object().and_then(Condition::parse)).collect()
}

/// Every spell id any exposure condition asks about.
pub fn exposure_spell_ids<'a>(schemas: impl IntoIterator<Item = &'a JsonMap>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for schema in schemas {
        for condition in exposure_conditions(schema).unwrap_or_default() {
            if let Condition::Spells(spells) = condition {
                found.extend(spells);
            }
        }
    }
    found
}

/// Whether a state key records a spell: `spell`, `spell_id`, `source_spell`, or a key whose last
/// word is spell or spell id (`concentration_spell_id`, `last_spell_source_spell`, `smite_spell`).
/// Lists of prepared or known spells are not records: what a participant can cast comes from the
/// castable list.
pub fn records_spell(key: &str) -> bool {
    matches!(key, "spell" | "spell_id" | "source_spell")
        || key.ends_with("_spell")
        || key.ends_with("_spell_id")
}

/// Which of `wanted` the campaign state records, as the value of a key that [`records_spell`] (a
/// list under such a key counts item by item).
pub fn spell_ids_in_state(state: &JsonMap, wanted: &BTreeSet<String>) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    if wanted.is_empty() {
        return found;
    }
    let mut stack: Vec<(Option<&str>, &Json)> = state.values().map(|value| (None, value)).collect();
    while let Some((key, value)) = stack.pop() {
        match value {
            Json::String(text) if key.is_some_and(records_spell) && wanted.contains(text) => {
                found.insert(text.clone());
            }
            Json::Object(map) => stack.extend(map.iter().map(|(name, child)| (Some(name.as_str()), child))),
            Json::Array(items) => stack.extend(items.iter().map(|item| (key, item))),
            _ => {}
        }
    }
    found
}

/// The value at a dotted path, if every part is present.
fn field<'a>(entity: &'a JsonMap, path: &str) -> Option<&'a Json> {
    let mut parts = path.split('.');
    let mut value = entity.get(parts.next()?)?;
    for part in parts {
        value = value.as_object()?.get(part)?;
    }
    Some(value)
}

/// Whether some saved entity's field at `path` satisfies `op`.
fn entity_field_holds(state: &JsonMap, path: &str, op: EntityOp) -> bool {
    let entities = state
        .iter()
        .filter(|(key, _)| key.ends_with(".entities"))
        .filter_map(|(_, root)| root.as_object())
        .flat_map(|root| root.values().filter_map(Json::as_object));
    for entity in entities {
        if field(entity, path).is_some_and(|value| op.holds(value)) {
            return true;
        }
    }
    false
}

/// Exposure conditions evaluated against one campaign state, which is scanned at most once.
pub struct ExposureContext<'a> {
    state: &'a JsonMap,
    present_spells: BTreeSet<String>,
}

impl<'a> ExposureContext<'a> {
    pub fn new(
        state: &'a JsonMap,
        castable_spell_ids: &BTreeSet<String>,
        asked_spell_ids: &BTreeSet<String>,
    ) -> Self {
        let unasked: BTreeSet<String> = asked_spell_ids.difference(castable_spell_ids).cloned().collect();
        let mut present_spells = castable_spell_ids.clone();
        present_spells.extend(spell_ids_in_state(state, &unasked));
        Self { state, present_spells }
    }

    /// Whether the tool is shown now.
    pub fn exposed(&self, schema: &JsonMap) -> bool {
        let Some(conditions) = exposure_conditions(schema) else { return true };
        conditions.iter().any(|condition| match condition {
            Condition::Spells(spells) => spells.iter().any(|spell| self.present_spells.contains(spell)),
            Condition::EntityField { path, op } => entity_field_holds(self.state, path, *op),
        })
    }
}

/// One `spell` choice list narrowed to castable spells this tool accepts. `scope` is the optional
/// `x-sylvia-gm-spell-scope` list; an alias stays when the spell it names stays.
pub fn scoped_spell_choices(
    choices: &[Json],
    castable_spell_ids: Option<&BTreeSet<String>>,
    scope: Option<&Json>,
    aliases: Option<&Json>,
) -> Vec<Json> {
    let mut allowed: Option<BTreeSet<String>> = castable_spell_ids.cloned();
    if let Some(scope_ids) = string_list(scope) {
        let scope_ids: BTreeSet<String> = scope_ids.into_iter().map(str::to_owned).collect();
        allowed = Some(match allowed {
            None => scope_ids,
            Some(allowed) => allowed.intersection(&scope_ids).cloned().collect(),
        });
    }
    let Some(allowed) = allowed else { return choices.to_vec() };
    let alias_targets: JsonMap = match aliases {
        Some(Json::Object(map)) => map.clone(),
        _ => JsonMap::new(),
    };
    let target = |value: &str| -> Option<String> {
        alias_targets.get(value).map(|target| match target {
            Json::String(text) => text.clone(),
            other => sylvia_base::text::repr_json(other),
        })
    };
    choices
        .iter()
        .filter(|value| {
            value.as_str().is_some_and(|value| {
                allowed.contains(value) || target(value).is_some_and(|target| allowed.contains(&target))
            })
        })
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn found(state: Json, wanted: &[&str]) -> Vec<String> {
        let wanted: BTreeSet<String> = wanted.iter().map(|spell| (*spell).to_owned()).collect();
        spell_ids_in_state(state.as_object().unwrap(), &wanted).into_iter().collect()
    }

    #[test]
    fn a_free_text_value_equal_to_a_spell_id_records_no_spell() {
        let state = json!({
            "lite.state": {"spatial_scene": {"zones": [{"id": "daylight", "label": "daylight"}]},
                           "rest_activity": "sleep", "minor_operation": "light"},
            "lite.entities": {"hex": {"id": "hex", "prepared_spells": ["daylight", "light"]}},
        });
        assert!(found(state, &["daylight", "sleep", "light", "hex"]).is_empty());
    }

    #[test]
    fn a_spell_key_records_its_spell() {
        let state = json!({
            "lite.entities": {"hero": {"concentration_spell_id": "fog_cloud", "last_spell_source_spell": "sleep"},
                              "guard": {"timed_charm_by_spell": {"charm_monster": {"spell_id": "charm_monster"}}}},
            "lite.state": {"turn_effects": [{"spell": "arcane_eye"}], "steed": {"source_spell": "find_steed"},
                           "lights": [{"spell": "daylight"}]},
        });
        assert_eq!(
            found(
                state,
                &["fog_cloud", "sleep", "charm_monster", "arcane_eye", "find_steed", "daylight", "web"]
            ),
            ["arcane_eye", "charm_monster", "daylight", "find_steed", "fog_cloud", "sleep"]
        );
    }

    #[test]
    fn exposure_follows_a_recorded_spell_not_a_zone_name() {
        let schema = json!({"type": "object", EXPOSURE_KEY: {"any_of": [{"spells": ["daylight", "light"]}]}});
        let schema = schema.as_object().unwrap();
        let asked = exposure_spell_ids([schema]);
        let zone = json!({"lite.state": {"spatial_scene": {"zones": [{"id": "daylight"}]}}});
        assert!(!ExposureContext::new(zone.as_object().unwrap(), &BTreeSet::new(), &asked).exposed(schema));
        let cast = json!({"lite.state": {"illumination": [{"spell": "daylight"}]}});
        assert!(ExposureContext::new(cast.as_object().unwrap(), &BTreeSet::new(), &asked).exposed(schema));
        let castable = BTreeSet::from(["light".to_owned()]);
        assert!(ExposureContext::new(zone.as_object().unwrap(), &castable, &asked).exposed(schema));
    }
}
