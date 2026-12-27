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
//!       text: You see in the dark, and errands after dark go better.
//!       held_by: {trade: lampwright, level: 3}
//!       answers: {at: errand_roll, when: after_dark, changes: {bonus: level // 3}}
//! tools:
//!   run_errand:
//!     effects:
//!     - moment: {name: errand_roll, holder: courier, gives: {errand: errand, after_dark: state.dark}}
//!       store_as: _features          # _features.bonus, _features.reroll_ones, _features.said
//! ```
//!
//! A feature the player uses (a button, a call of the Game Master's) has a `use`: what it needs and
//! costs, how often, how long it stays in effect, and the steps it takes. The section names the one
//! tool that uses them, and `ruleset/feature_uses.rs` writes each feature's conditions, cost and
//! steps into that tool when the Ruleset is read, so a use is checked, paid and refused as any
//! other action is.
//!
//! This module reads the declarations into types. Their findings are the Ruleset check's
//! (`sylvia-app` `ruleset_check/rules_features.rs`); admission has checked their shapes
//! (`package_runtime.json`).

use std::collections::BTreeMap;

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use sylvia_base::yaml::Data;
use sylvia_base::Json;

/// The variable the tool that uses features reads the used one by: its `id`, its `label` and the
/// `level` the holder has it at.
pub const USED: &str = "_feature";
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
/// In `held_by`, a feature that must be in effect on the holder.
pub const WHILE: &str = "while";
/// In an answer of a feature that lasts, what was picked when it was used, by the input's name.
pub const KEPT: &str = "kept";
/// The holder's saved field with each limited feature's uses since its period began, by its id.
pub const FEATURE_USES: &str = "feature_uses";
/// The holder's saved field with a row for each feature in effect on them.
pub const FEATURES_IN_EFFECT: &str = "features_in_effect";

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
    /// The tool that uses a feature.
    pub uses: Option<Uses>,
    /// How the Ruleset tells time, for features that stay in effect.
    pub clock: Option<Clock>,
    /// The Ruleset's own periods a use can be limited to (a rest, a turn, a night).
    #[serde(default)]
    pub periods: BTreeMap<String, Period>,
    /// The features whose declaration can't be read. They never speak, and the others do.
    #[serde(skip)]
    pub unread: Vec<Unread>,
}

/// The one tool that uses features, and the inputs that say whose and which.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Uses {
    pub tool: String,
    /// The input naming who uses it, an entity of the section's kind.
    pub holder: String,
    /// The input naming the feature, by its id.
    pub feature: String,
}

/// The Ruleset's time.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Clock {
    /// The time now, a whole number that only grows, over `state` and `combat`.
    pub now: Option<String>,
    /// How much of it a minute is.
    pub minute: Option<i64>,
    /// How much of it a round of turns is: what lasts turns lasts that long when nobody takes them.
    pub round: Option<i64>,
    /// The holder's field that counts the turns they have started.
    pub turns: Option<String>,
    /// Whose turn it is, an entity's id or null, over `state` and `combat`.
    pub turn_of: Option<String>,
}

/// A stretch of play a use can be limited to.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Period {
    /// When a use comes back, in the player's words: "at the next bell".
    pub back: String,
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
    /// What it does, in a sentence the player reads.
    pub text: Option<String>,
    /// Who has it. Of several, the first the holder meets gives the feature its level.
    #[serde(deserialize_with = "one_or_more")]
    pub held_by: Vec<HeldBy>,
    #[serde(default, deserialize_with = "one_or_more")]
    pub answers: Vec<Answer>,
    /// What using it takes and does; none for a feature nobody uses.
    #[serde(rename = "use")]
    pub used: Option<Use>,
    /// How long it stays in effect on whoever a step puts it on, for one nobody uses.
    lasts: Option<Lasts>,
}

impl Feature {
    /// How long it stays in effect, once used or once a step starts it.
    pub fn lasts(&self) -> Option<&Lasts> {
        self.lasts.as_ref().or_else(|| self.used.as_ref()?.lasts.as_ref())
    }

    /// Whether it answers at `moment` with `change`, under whatever condition.
    pub fn answers_with(&self, moment: &str, change: &str) -> bool {
        self.answers.iter().any(|answer| answer.at == moment && answer.changes.contains_key(change))
    }
}

/// What using a feature takes and does.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Use {
    /// Inputs of the tool that this use needs picked, and where their values come from.
    #[serde(default)]
    pub picks: IndexMap<String, Pick>,
    /// Inputs of the tool that the panel fills with what the player chose on it, such as a creature on
    /// a map, each with the player's words for when nothing is chosen.
    #[serde(default)]
    pub chosen: IndexMap<String, String>,
    /// The older control its own control stands in for, on a panel that has both.
    pub replaces: Option<String>,
    /// What must hold for it to be used, over the tool's inputs.
    #[serde(default, deserialize_with = "one_or_more")]
    pub needs: Vec<Need>,
    /// What it costs, as a tool's `spends` without the holder, who is the one using it.
    #[serde(default)]
    pub spends: Vec<Json>,
    pub limit: Option<Limit>,
    pub lasts: Option<Lasts>,
    /// Which of its `picks` and `chosen` it remembers for as long as it lasts, for its answers to
    /// read as [`KEPT`].
    #[serde(default, deserialize_with = "one_or_more")]
    pub keeps: Vec<String>,
    /// The steps it takes, as a tool's effects.
    #[serde(default)]
    pub steps: Vec<Json>,
}

/// Where a picked input's values come from, written as a control's `choices` entry: a list with a
/// label for each value, a number between two, or the player's own words.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<PickRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<PickText>,
    /// Another pick of the same use, whose value the expressions may read by its name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PickText {
    /// The most characters.
    pub max: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PickRange {
    pub min: String,
    pub max: String,
}

/// A condition of a use, with the Game Master's words and the player's.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    pub condition: String,
    /// The Game Master's words; the player's, when left out.
    pub error: Option<String>,
    pub reason: String,
    /// The card that answers it, as a tool's own condition names one.
    pub opens: Option<String>,
}

/// How often it can be used.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limit {
    pub times: Count,
    /// One of the section's periods.
    pub per: String,
}

/// How long it stays in effect, written `{minutes: 10}`, `{turns: 1}`, `{turn_ends: 1}` or
/// `{this_turn: true}`. The last three are over at once when turns stop. Used while nobody takes
/// turns, turns are counted on the clock where it says how long a round is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Lasts {
    /// On the clock.
    Minutes(Count),
    /// To the start of the user's turn that many turns on.
    Turns(Count),
    /// To the end of the user's turn that many turns on.
    TurnEnds(Count),
    /// To the end of the turn it is used in, whoever's that is.
    ThisTurn(Always),
}

/// `true`, the one value of a key that only says something is so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(try_from = "bool")]
pub struct Always;

impl TryFrom<bool> for Always {
    type Error = &'static str;

    fn try_from(said: bool) -> Result<Self, Self::Error> {
        if said {
            Ok(Self)
        } else {
            Err("write true, or leave it out")
        }
    }
}

/// A whole number, or an expression over `actor`, `actor_state`, `level` and `definitions`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Count {
    Number(i64),
    Expression(String),
}

/// One way to have a feature, written `{<source>: <id>, level: <at least>}`, `{while: <feature>}`
/// or both.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldBy {
    /// The row that gives it; none when being under a feature's effect is enough.
    pub row: Option<HeldRow>,
    /// A feature that must be in effect on the holder.
    pub during: Option<String>,
}

/// A row of a source, by its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRow {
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
        let during = match declared.remove(WHILE) {
            None => None,
            Some(Json::String(feature)) => Some(feature),
            Some(_) => return Err(D::Error::custom("its while isn't a feature's name")),
        };
        if declared.is_empty() && level.is_none() && during.is_some() {
            return Ok(Self { row: None, during });
        }
        let named: Vec<&str> = declared.keys().map(String::as_str).collect();
        let problem = match named.as_slice() {
            [] => "it says a level and no source".to_owned(),
            [source] => format!("what it needs of '{source}' isn't a text"),
            several => format!("it names {} sources in one entry: {}", several.len(), several.join(", ")),
        };
        let mut sources = declared.into_iter();
        match (sources.next(), sources.next()) {
            (Some((source, Json::String(id))), None) => {
                Ok(Self { row: Some(HeldRow { source, id, level }), during })
            }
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
    let mut section = section.to_loaded().to_json().map_err(|error| error.0)?;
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
    for (key, problem) in [
        ("held_by", entry::<HeldBy> as fn(&Json) -> Option<String>),
        ("answers", entry::<Answer>),
        ("use", entry::<Use>),
    ] {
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
    let feature = Feature::deserialize(declared).map_err(|error| (String::new(), error.to_string()))?;
    if feature.lasts.is_some() && feature.used.is_some() {
        let problem = "it has a use, so how long it lasts is said there";
        return Err(("lasts".into(), problem.into()));
    }
    Ok(feature)
}

/// The holder's fields the engine writes: the counts of limited uses, and what is in effect.
pub fn engine_written(raw: &Data) -> Vec<(String, Vec<String>)> {
    let Some(declared) = declared(raw) else { return Vec::new() };
    saved_fields(&declared).map(|field| (declared.kind.clone(), vec![field.to_owned()])).collect()
}

/// The saved fields a section's holders need.
pub fn saved_fields(declared: &CharacterFeatures) -> impl Iterator<Item = &'static str> {
    let any = |has: fn(&Feature) -> bool| declared.features.values().any(has);
    let limited = |one: &Feature| one.used.as_ref().is_some_and(|used| used.limit.is_some());
    [(FEATURE_USES, any(limited)), (FEATURES_IN_EFFECT, any(|one| one.lasts().is_some()))]
        .into_iter()
        .filter_map(|(field, needed)| needed.then_some(field))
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

    fn by(source: &str, id: &str, level: Option<i64>) -> HeldBy {
        HeldBy { row: Some(HeldRow { source: source.into(), id: id.into(), level }), during: None }
    }

    #[test]
    fn the_declarations_read_into_types() {
        let features = declared(&data(RUNTIME)).expect("features");
        let moment = &features.moments["errand_roll"];
        assert_eq!(moment.gives["errand"], Given::OneOf(vec!["deliver".into(), "sneak".into()]));
        assert_eq!(moment.gives["after_dark"], Given::Type(GivenType::Boolean));
        assert_eq!(moment.changes["bonus"], Combine::Sum);
        let night_eyes = &features.features["night_eyes"];
        assert_eq!(night_eyes.held_by, [by("trade", "lampwright", Some(3))]);
        assert_eq!(night_eyes.answers[0].when.as_deref(), Some("after_dark"));
        let light_feet = &features.features["light_feet"];
        assert_eq!(light_feet.held_by[1], by("knack", "light_feet", None));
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
        assert_eq!(unread("{while: light_feet}"), None);
        assert_eq!(unread("{trade: lampwright, level: 3, while: light_feet}"), None);
        assert_eq!(
            unread("{level: 3, while: light_feet}"),
            because("held_by", "it says a level and no source")
        );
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
