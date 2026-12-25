//! `character_features`: what a character has from who they are (a class, a trade, a pick), and
//! what each of those does when the rules reach a moment it speaks to.
//!
//! A Ruleset declares its *moments* (a test is rolled, an attack hits), and raises them from its
//! own tools with a `moment` step. It declares its *sources*: the lists on a character that say
//! what they have. Each *feature* then says who holds it and what it answers at which moment. The
//! engine finds the features a holder has, combines their answers and hands the result to the tool
//! that raised the moment. Nothing here names a game; it reads only the declarations.
//!
//! ```yaml
//! character_features:
//!   kind: courier
//!   sources:
//!     trade: {from: actor.data.trades, id: row.id, level: row.rank, names: trades}
//!     knack: {from: actor_state.knacks, id: row}
//!   moments:
//!     errand_roll:
//!       gives: {errand: [deliver, search, sneak], after_dark: boolean}
//!       changes: {bonus: sum, reroll_ones: any}
//!   features:
//!     night_eyes:
//!       label: Night Eyes
//!       held_by: {trade: lampwright, level: 3}
//!       answers: {at: errand_roll, when: after_dark, changes: {bonus: level // 3}}
//! tools:
//!   run_errand:
//!     effects:
//!     - moment: {name: errand_roll, holder: courier, gives: {errand: errand, after_dark: state.dark}}
//!       store_as: _features          # _features.bonus, _features.reroll_ones, _features.said
//! ```
//!
//! This module reads the declarations into types. Their findings are the Ruleset check's
//! (`sylvia-app` `ruleset_check/rules_features.rs`); admission has checked their shapes
//! (`package_runtime.json`).

use std::collections::BTreeMap;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer};
use sylvia_base::yaml::Data;
use sylvia_base::Json;

/// The section's key in a runtime.
pub const SECTION: &str = "character_features";
/// The step a tool raises a moment with.
pub const MOMENT_STEP: &str = "moment";
/// The root an expression here reads the holder's participant record by.
pub const RECORD_ROOT: &str = "actor";
/// The root a source's `id` and `level` read one of its rows by.
pub const ROW: &str = "row";
/// In an answer, how far the holder is in the source that gives them the feature.
pub const LEVEL: &str = "level";
/// The result's list of the features that spoke, by label.
pub const SAID: &str = "said";

/// The whole section.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterFeatures {
    /// The state kind of the entities that hold features.
    pub kind: String,
    pub sources: BTreeMap<String, Source>,
    pub moments: BTreeMap<String, Moment>,
    /// In the author's order, the order they are combined and named in.
    pub features: IndexMap<String, Feature>,
    /// The features whose declaration can't be read. They never speak, and the others do.
    #[serde(skip)]
    pub unread: Vec<Unread>,
}

/// A feature whose declaration can't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unread {
    pub feature: String,
    /// Where in the feature, as `held_by[1]`; empty for the whole of it.
    pub at: String,
    pub problem: String,
}

/// A list on the holder whose rows say what they have.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Source {
    /// The list, over `actor` and `actor_state`. Null is an empty list.
    pub from: String,
    /// One row's id, over `row` too.
    pub id: String,
    /// How far the holder is in that row (a class level, a rank).
    pub level: Option<String>,
    /// The definitions table whose keys are the ids that exist.
    pub names: Option<String>,
}

/// A point the Ruleset's tools reach, where features may speak.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Moment {
    /// What the tool that raises it tells the features.
    #[serde(default)]
    pub gives: BTreeMap<String, Given>,
    /// What a feature may change, and how several features' changes combine.
    pub changes: IndexMap<String, Combine>,
}

/// What a moment's given value may be: one of the listed texts, or anything of a type. A given
/// value may always be null.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Given {
    Type(GivenType),
    OneOf(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GivenType {
    Text,
    Number,
    Boolean,
    List,
    Object,
}

/// How the changes several features make to one thing become one value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// True when any says true; false when none speaks.
    Any,
    /// Added up; 0 when none speaks.
    Sum,
    /// The highest; null when none speaks.
    Highest,
    /// The lowest; null when none speaks.
    Lowest,
    /// Every value, in the features' order; a list's elements are added one by one.
    List,
}

impl Combine {
    pub const fn name(self) -> &'static str {
        match self {
            Self::Any => "any",
            Self::Sum => "sum",
            Self::Highest => "highest",
            Self::Lowest => "lowest",
            Self::List => "list",
        }
    }
}

/// Something a character has.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Feature {
    /// Its name in the player's words.
    pub label: String,
    /// Who has it. Of several, the first the holder meets gives the feature its level.
    #[serde(deserialize_with = "one_or_more")]
    pub held_by: Vec<HeldBy>,
    #[serde(deserialize_with = "one_or_more")]
    pub answers: Vec<Answer>,
}

/// One way to have a feature, written `{<source>: <id>, level: <at least>}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBy {
    pub source: String,
    pub id: String,
    /// The least level that gives it; without one, having the row does.
    pub level: Option<i64>,
}

/// What a feature does at one moment.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Answer {
    pub at: String,
    /// The condition under which it speaks, over what the moment gives and the holder.
    pub when: Option<String>,
    /// Each a literal, or an expression over the same.
    pub changes: IndexMap<String, Json>,
}

impl<'de> Deserialize<'de> for HeldBy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let mut declared = BTreeMap::<String, Json>::deserialize(deserializer)?;
        let level = match declared.remove(LEVEL) {
            None => None,
            Some(level) => {
                Some(level.as_i64().ok_or_else(|| D::Error::custom("its level isn't a whole number"))?)
            }
        };
        let named: Vec<&str> = declared.keys().map(String::as_str).collect();
        let problem = match named.as_slice() {
            [] => "it says a level and no source".to_owned(),
            [source] => format!("what it needs of '{source}' isn't a text"),
            several => format!("it names {} sources in one entry: {}", several.len(), several.join(", ")),
        };
        let mut sources = declared.into_iter();
        match (sources.next(), sources.next()) {
            (Some((source, Json::String(id))), None) => Ok(Self { source, id, level }),
            _ => Err(D::Error::custom(problem)),
        }
    }
}

/// One value, or a list of them.
fn one_or_more<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Vec<T>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Declared<T> {
        Several(Vec<T>),
        One(T),
    }
    Ok(match Declared::deserialize(deserializer)? {
        Declared::One(one) => vec![one],
        Declared::Several(several) => several,
    })
}

/// The path of entry `index` of a value written on its own or as a list of `count`.
pub fn entry_path(at: &str, index: usize, count: usize) -> String {
    if count == 1 {
        at.to_owned()
    } else {
        format!("{at}[{index}]")
    }
}

/// The runtime's features, or `None` when it declares none. A section admission would refuse reads
/// as absent.
pub fn declared(raw: &Data) -> Option<CharacterFeatures> {
    read(raw.get_str(SECTION)?).ok()
}

/// The section, or why it can't be read. A feature that can't be read is left out on its own, in
/// [`CharacterFeatures::unread`].
pub fn read(section: &Data) -> Result<CharacterFeatures, String> {
    let mut section = section.to_loaded().to_json().map_err(|error| error.to_string())?;
    let features = match section.get_mut("features") {
        Some(Json::Object(features)) => std::mem::take(features),
        _ => return Err("features isn't an object".into()),
    };
    let mut declared: CharacterFeatures =
        serde_json::from_value(section).map_err(|error| error.to_string())?;
    for (name, feature) in features {
        match read_feature(&feature) {
            Ok(feature) => {
                declared.features.insert(name, feature);
            }
            Err((at, problem)) => declared.unread.push(Unread { feature: name, at, problem }),
        }
    }
    Ok(declared)
}

/// One feature, or where in it the reading stops and why.
fn read_feature(declared: &Json) -> Result<Feature, (String, String)> {
    fn entry<T: serde::de::DeserializeOwned>(entry: &Json) -> Option<String> {
        T::deserialize(entry).err().map(|error| error.to_string())
    }
    for (key, problem) in
        [("held_by", entry::<HeldBy> as fn(&Json) -> Option<String>), ("answers", entry::<Answer>)]
    {
        let entries = match declared.get(key) {
            None => continue,
            Some(Json::Array(entries)) => entries.as_slice(),
            Some(one) => std::slice::from_ref(one),
        };
        for (index, entry) in entries.iter().enumerate() {
            if let Some(problem) = problem(entry) {
                return Err((entry_path(key, index, entries.len()), problem));
            }
        }
    }
    Feature::deserialize(declared).map_err(|error| (String::new(), error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(yaml: &str) -> Data {
        sylvia_base::yaml::safe_load(yaml).expect("YAML").to_data().expect("data").expect("a value")
    }

    const RUNTIME: &str = "
character_features:
  kind: courier
  sources:
    trade: {from: actor.data.trades, id: row.id, level: row.rank, names: trades}
    knack: {from: actor_state.knacks, id: row}
  moments:
    errand_roll:
      gives: {errand: [deliver, sneak], after_dark: boolean}
      changes: {reroll_ones: any, bonus: sum}
  features:
    night_eyes:
      label: Night Eyes
      held_by: {trade: lampwright, level: 3}
      answers: {at: errand_roll, when: after_dark, changes: {bonus: level // 3}}
    light_feet:
      label: Light Feet
      held_by: [{trade: runner, level: 2}, {knack: light_feet}]
      answers:
      - {at: errand_roll, when: errand == 'sneak', changes: {bonus: 1}}
      - {at: errand_roll, changes: {reroll_ones: true}}
";

    #[test]
    fn the_declarations_read_into_types() {
        let features = declared(&data(RUNTIME)).expect("features");
        let moment = &features.moments["errand_roll"];
        assert_eq!(moment.gives["errand"], Given::OneOf(vec!["deliver".into(), "sneak".into()]));
        assert_eq!(moment.gives["after_dark"], Given::Type(GivenType::Boolean));
        assert_eq!(moment.changes["bonus"], Combine::Sum);
        let night_eyes = &features.features["night_eyes"];
        assert_eq!(
            night_eyes.held_by,
            [HeldBy { source: "trade".into(), id: "lampwright".into(), level: Some(3) }]
        );
        assert_eq!(night_eyes.answers[0].when.as_deref(), Some("after_dark"));
        let light_feet = &features.features["light_feet"];
        assert_eq!(
            light_feet.held_by[1],
            HeldBy { source: "knack".into(), id: "light_feet".into(), level: None }
        );
        assert_eq!(light_feet.answers.len(), 2);
        assert_eq!(features.features.keys().collect::<Vec<_>>(), ["night_eyes", "light_feet"]);
    }

    #[test]
    fn a_feature_is_held_through_one_source_at_a_time() {
        let unread = |held_by: &str| {
            let features = declared(&data(&RUNTIME.replace("{trade: lampwright, level: 3}", held_by)))
                .expect("the rest of the section reads");
            assert!(features.features.contains_key("light_feet"), "{held_by}: the others stay");
            assert_eq!(features.features.contains_key("night_eyes"), features.unread.is_empty());
            features.unread.into_iter().map(|unread| (unread.feature, unread.at, unread.problem)).next()
        };
        let because = |at: &str, problem: &str| Some(("night_eyes".into(), at.into(), problem.into()));
        assert_eq!(unread("{trade: lampwright}"), None);
        assert_eq!(
            unread("{trade: lampwright, knack: lamps}"),
            because("held_by", "it names 2 sources in one entry: knack, trade")
        );
        assert_eq!(unread("{level: 3}"), because("held_by", "it says a level and no source"));
        assert_eq!(
            unread("[{knack: lamps}, {trade: lampwright, level: three}]"),
            because("held_by[1]", "its level isn't a whole number")
        );
    }

    #[test]
    fn a_section_that_cant_be_read_says_why() {
        let section = |text: &str| read(&data(text)).map(|_| ());
        assert_eq!(section("{kind: courier}"), Err("features isn't an object".into()));
        assert!(section("{kind: courier, features: {}}").is_err_and(|problem| problem.contains("sources")));
    }

    #[test]
    fn a_runtime_without_the_section_declares_none() {
        assert_eq!(declared(&data("tools: {}")), None);
    }
}
