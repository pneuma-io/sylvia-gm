//! A fight as data: who is in it, how it starts, what the creatures the player doesn't control do
//! on their turns, and when it is won or lost. The fight's file names the Ruleset's tools and
//! state; nothing here does.
//!
//! `turns` is an ordered list of rules. The host takes the first rule whose `when` holds and whose
//! tool call the Ruleset accepts, then reads the state again, until no rule applies: then it is the
//! player's turn, or the fight is over. The steps the Ruleset marks as the engine's own are not in
//! the list: the host takes them as the app does.

use serde::Deserialize;
use std::collections::BTreeMap;
use sylvia_base::{Json, JsonMap};

/// The file format this program reads.
pub const FORMAT: i64 = 1;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fight {
    pub format: i64,
    /// The campaign's name, as the page shows it.
    pub title: String,
    /// The Ruleset package's id.
    pub package: String,
    /// Files that say whose work the fight uses, relative to its folder: the page shows them.
    #[serde(default)]
    pub credits: Vec<String>,
    /// The dice the fight is set up with, so every build saves the same start.
    pub dice: i64,
    /// The story's first words, saved as the Game Master's.
    pub opening: String,
    /// The story's words after the enemy's turns, taken in order and then from the first again. The
    /// desktop's Game Master always closes its reply with some, and never with the last reply's.
    pub closings: Vec<String>,
    pub characters: Vec<CharacterEntry>,
    pub state: Vec<StateEntry>,
    pub setup: Vec<Call>,
    /// Short names for the places in the Ruleset's state the rules below read.
    pub names: BTreeMap<String, Vec<Json>>,
    pub endings: Vec<Ending>,
    pub turns: Vec<Rule>,
}

/// One character, from a file of ready-made ones beside the fight or written out here.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterEntry {
    pub id: String,
    /// A JSON list of characters, relative to the fight's folder.
    #[serde(default)]
    pub file: Option<String>,
    /// The `id` in that list.
    #[serde(default)]
    pub entry: Option<String>,
    /// Participant fields to set, over the file's.
    #[serde(default)]
    pub participant: JsonMap,
    /// State fields to set, over the file's.
    #[serde(default)]
    pub entity_state: JsonMap,
}

/// One value of the campaign's starting state.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StateEntry {
    pub key: String,
    #[serde(default)]
    pub value: Json,
    /// The value is every character's state by id.
    #[serde(default)]
    pub from_characters: bool,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub tool: String,
    #[serde(default)]
    pub parameters: Json,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ending {
    pub name: String,
    /// What the page says of it.
    pub title: String,
    pub text: String,
    pub when: Vec<Test>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    /// What the rule is for, for whoever reads the file.
    pub about: String,
    pub when: Vec<Test>,
    pub tool: String,
    #[serde(default)]
    pub parameters: Json,
    /// Places to try in order as `{place}`, until the Ruleset accepts one.
    #[serde(default)]
    pub places: Option<Places>,
}

/// Places spaced evenly around `toward`, wherever it stands, that are `within` a distance of `from`: the
/// closest to `toward` first.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Places {
    pub from: Json,
    pub toward: Json,
    pub within: Json,
    pub spacing: f64,
}

/// A value and what must be true of it; every comparison given must hold.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Test {
    pub value: Json,
    #[serde(default, deserialize_with = "given")]
    pub is: Option<Json>,
    #[serde(default, deserialize_with = "given")]
    pub is_not: Option<Json>,
    #[serde(default)]
    pub at_most: Option<f64>,
    #[serde(default)]
    pub above: Option<f64>,
}

/// A field that is present, `null` included.
fn given<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Json>, D::Error> {
    Json::deserialize(deserializer).map(Some)
}

/// How many places a rule tries before it gives way to the next rule.
const PLACES_TRIED: usize = 16;

impl Fight {
    pub fn read(bytes: &[u8]) -> Result<Self, String> {
        let fight: Self =
            serde_json::from_slice(bytes).map_err(|error| format!("the fight's file: {error}"))?;
        if fight.format != FORMAT {
            return Err(format!("the fight's file is format {}, not {FORMAT}", fight.format));
        }
        if fight.closings.len() < 2 {
            return Err("the fight's file needs two closings or more, so none follows itself".into());
        }
        let known = |name: &str| name == "place" || fight.names.contains_key(name);
        for template in fight.templates() {
            if let Some(name) = unknown_name(template, &known) {
                return Err(format!("the fight's file uses {{{name}}} and doesn't name it"));
            }
        }
        Ok(fight)
    }

    fn templates(&self) -> impl Iterator<Item = &Json> {
        let tests = self
            .endings
            .iter()
            .flat_map(|ending| &ending.when)
            .chain(self.turns.iter().flat_map(|rule| &rule.when));
        let places = self.turns.iter().filter_map(|rule| rule.places.as_ref());
        tests
            .map(|test| &test.value)
            .chain(places.flat_map(|places| [&places.from, &places.toward, &places.within]))
            .chain(self.turns.iter().map(|rule| &rule.parameters))
    }

    /// The fight's ending in this state, if it has one.
    pub fn ending(&self, state: &JsonMap) -> Option<&str> {
        let reading = Reading { fight: self, state };
        self.endings.iter().find(|ending| reading.all(&ending.when)).map(|ending| ending.name.as_str())
    }

    /// The story's words at the end of the response `answered` others came before.
    pub fn closing(&self, answered: usize) -> &str {
        &self.closings[answered % self.closings.len()]
    }

    /// The calls to try now, in order: each rule that applies, with each place it may try.
    pub fn next_calls(&self, state: &JsonMap) -> Vec<Call> {
        let reading = Reading { fight: self, state };
        self.turns
            .iter()
            .filter(|rule| reading.all(&rule.when))
            .flat_map(|rule| reading.calls(rule))
            .collect()
    }
}

/// `{name}` as a whole string is a name; anything else is itself.
fn name_in(text: &str) -> Option<&str> {
    text.strip_prefix('{')?.strip_suffix('}')
}

fn unknown_name<'a>(template: &'a Json, known: &dyn Fn(&str) -> bool) -> Option<&'a str> {
    match template {
        Json::String(text) => name_in(text).filter(|name| !known(name)),
        Json::Array(items) => items.iter().find_map(|item| unknown_name(item, known)),
        Json::Object(map) => map.values().find_map(|item| unknown_name(item, known)),
        _ => None,
    }
}

/// The fight's names read in one state.
struct Reading<'a> {
    fight: &'a Fight,
    state: &'a JsonMap,
}

impl Reading<'_> {
    fn named(&self, name: &str) -> Json {
        let Some((key, path)) = self.fight.names.get(name).and_then(|path| path.split_first()) else {
            return Json::Null;
        };
        let key = format!("{}.{}", self.fight.package, key.as_str().unwrap_or_default());
        let Some(root) = self.state.get(&key) else { return Json::Null };
        path.iter()
            .try_fold(root, |value, step| match step {
                Json::String(key) => value.get(key.as_str()),
                Json::Number(index) => value.get(usize::try_from(index.as_u64()?).ok()?),
                // The list's item whose fields these are.
                Json::Object(fields) => value
                    .as_array()?
                    .iter()
                    .find(|item| fields.iter().all(|(key, wanted)| item.get(key.as_str()) == Some(wanted))),
                _ => None,
            })
            .cloned()
            .unwrap_or(Json::Null)
    }

    /// `template` with every name replaced by its value, and every `gap` by its size.
    fn fill(&self, template: &Json, place: Option<&Json>) -> Json {
        match template {
            Json::String(text) => match name_in(text) {
                Some("place") => place.cloned().unwrap_or(Json::Null),
                Some(name) => self.named(name),
                None => template.clone(),
            },
            Json::Array(items) => Json::Array(items.iter().map(|item| self.fill(item, place)).collect()),
            Json::Object(map) => {
                if let (1, Some(Json::Array(ends))) = (map.len(), map.get("gap")) {
                    let ends: Vec<_> = ends.iter().filter_map(|end| point(&self.fill(end, place))).collect();
                    return match ends[..] {
                        [a, b] => Json::from(gap(a, b)),
                        _ => Json::Null,
                    };
                }
                Json::Object(map.iter().map(|(key, item)| (key.clone(), self.fill(item, place))).collect())
            }
            other => other.clone(),
        }
    }

    fn all(&self, tests: &[Test]) -> bool {
        tests.iter().all(|test| {
            let value = self.fill(&test.value, None);
            let number = value.as_f64();
            test.is.as_ref().is_none_or(|wanted| value == *wanted)
                && test.is_not.as_ref().is_none_or(|unwanted| value != *unwanted)
                && test.at_most.is_none_or(|most| number.is_some_and(|number| number <= most))
                && test.above.is_none_or(|least| number.is_some_and(|number| number > least))
        })
    }

    fn calls(&self, rule: &Rule) -> Vec<Call> {
        let call = |place: Option<&Json>| Call {
            tool: rule.tool.clone(),
            parameters: match self.fill(&rule.parameters, place) {
                Json::Null => Json::Object(JsonMap::new()),
                parameters => parameters,
            },
        };
        match &rule.places {
            None => vec![call(None)],
            Some(places) => self.places(places).iter().map(|place| call(Some(place))).collect(),
        }
    }

    fn places(&self, places: &Places) -> Vec<Json> {
        let read = |value: &Json| point(&self.fill(value, None));
        let (Some(from), Some(toward), Some(within)) =
            (read(&places.from), read(&places.toward), self.fill(&places.within, None).as_f64())
        else {
            return Vec::new();
        };
        let now = gap(from, toward);
        let reach = ((within + now) / places.spacing).floor();
        let mut found = Vec::new();
        let mut across = -reach;
        while across <= reach {
            let mut along = -reach;
            while along <= reach {
                let place =
                    [toward[0] + across * places.spacing, toward[1] + along * places.spacing, from[2]];
                let walked = (place[0] - from[0]).hypot(place[1] - from[1]);
                // Closer than now, and not where the other one stands.
                if walked <= within && gap(place, toward) < now && (across, along) != (0.0, 0.0) {
                    found.push((gap(place, toward), walked, place));
                }
                along += 1.0;
            }
            across += 1.0;
        }
        found.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));
        found.truncate(PLACES_TRIED);
        found.into_iter().map(|(_, _, place)| Json::from(place.to_vec())).collect()
    }
}

type Point = [f64; 3];

fn point(value: &Json) -> Option<Point> {
    let numbers: Vec<f64> = value.as_array()?.iter().map(Json::as_f64).collect::<Option<_>>()?;
    numbers.try_into().ok()
}

/// How far apart two points are along the grid: their largest difference on one axis.
fn gap(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f64::max)
}

#[cfg(test)]
mod tests {
    use super::Fight;
    use serde_json::json;
    use sylvia_base::{Json, JsonMap};

    fn fight() -> Json {
        json!({
            "format": 1, "title": "A test", "package": "made.up", "dice": 1, "opening": "It begins.", "closings": ["It waits.", "It looks at you."], "characters": [], "state": [], "setup": [],
            "names": {
                "turn": ["round", "whose"], "hp": ["bodies", 0, "hp"],
                "me": ["bodies", {"id": "foe"}, "at"], "you": ["bodies", {"id": "friend"}, "at"], "steps": ["round", "steps"]
            },
            "endings": [{"name": "won", "title": "Won", "text": "", "when": [{"value": "{hp}", "at_most": 0}]}],
            "turns": [
                {"about": "strike", "when": [{"value": "{turn}", "is": "foe"}, {"value": {"gap": ["{me}", "{you}"]}, "at_most": 1}],
                 "tool": "strike", "parameters": {"who": "friend"}},
                {"about": "walk", "when": [{"value": "{turn}", "is": "foe"}], "tool": "walk",
                 "places": {"from": "{me}", "toward": "{you}", "within": "{steps}", "spacing": 1}, "parameters": {"to": "{place}"}},
                {"about": "stop", "when": [{"value": "{turn}", "is_not": null}, {"value": "{turn}", "is_not": "friend"}], "tool": "stop"}
            ]
        })
    }

    fn state(whose: &str, foe: [i64; 3], steps: i64) -> JsonMap {
        let state = json!({
            "made.up.round": {"whose": whose, "steps": steps},
            "made.up.bodies": [{"id": "foe", "hp": 3, "at": foe}, {"id": "friend", "hp": 5, "at": [0, 0, 0]}]
        });
        state.as_object().unwrap().clone()
    }

    fn read(fight: &Json) -> Result<Fight, String> {
        Fight::read(fight.to_string().as_bytes())
    }

    #[test]
    fn rules_are_offered_in_order_with_the_nearest_place_first() {
        let fight = read(&fight()).unwrap();
        let calls = fight.next_calls(&state("foe", [5, 0, 0], 2));
        assert_eq!(calls[0].tool, "walk");
        assert_eq!(calls[0].parameters, json!({"to": [3.0, 0.0, 0.0]}));
        assert_eq!(calls.last().unwrap().tool, "stop");
        let beside = fight.next_calls(&state("foe", [1, 1, 0], 2));
        assert_eq!((beside[0].tool.as_str(), &beside[0].parameters), ("strike", &json!({"who": "friend"})));
        // A friend between two squares is still reached: the places are around the friend.
        let mut between = state("foe", [3, 0, 0], 4);
        between["made.up.bodies"][1]["at"] = json!([0.5, 0.5, 0]);
        assert_eq!(fight.next_calls(&between)[0].parameters, json!({"to": [1.5, -0.5, 0.0]}));
        assert!(fight.next_calls(&state("friend", [5, 0, 0], 2)).is_empty(), "the player's turn has no rule");
    }

    #[test]
    fn an_ending_is_read_from_the_state() {
        let fight = read(&fight()).unwrap();
        let mut now = state("foe", [5, 0, 0], 2);
        assert_eq!(fight.ending(&now), None);
        now["made.up.bodies"][0]["hp"] = json!(0);
        assert_eq!(fight.ending(&now), Some("won"));
        assert_eq!(fight.ending(&JsonMap::new()), None, "a state that isn't there ends nothing");
    }

    #[test]
    fn no_closing_follows_itself() {
        let mut file = fight();
        let said =
            |fight: &Fight| (0..3).map(|answered| fight.closing(answered).to_owned()).collect::<Vec<_>>();
        assert_eq!(said(&read(&file).unwrap()), ["It waits.", "It looks at you.", "It waits."]);
        file["closings"] = json!(["It waits."]);
        assert!(read(&file).unwrap_err().contains("two closings"));
    }

    #[test]
    fn a_name_the_file_never_gives_is_refused() {
        let mut wrong = fight();
        wrong["turns"][0]["parameters"]["who"] = json!("{nobody}");
        assert_eq!(read(&wrong).unwrap_err(), "the fight's file uses {nobody} and doesn't name it");
    }
}
