//! A fight as data: who is in it, how it starts, what the creatures the player doesn't control do
//! on their turns, and when it is won or lost. The fight's file names the Ruleset's tools and
//! state; nothing here does.
//!
//! `turns` is an ordered list of rules. The host takes the first rule whose `when` holds and whose
//! tool call the Ruleset accepts, then reads the state again, until no rule applies: then it is the
//! player's turn, or the fight is over. The steps the Ruleset marks as the engine's own are not in
//! the list: the host takes them as the app does.
//!
//! `{name}` in a rule is a value read from the state (`names`) or one of the fight's creatures
//! (`cast`): a rule for `each` foe and hero is tried for every pair of them, the `nearest` first.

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
    /// What the page shows a visitor it can't be played for.
    pub picture: Picture,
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
    /// What the rules call one of several creatures, and which those are.
    #[serde(default)]
    pub cast: BTreeMap<String, Vec<String>>,
    /// Short names for the places in the Ruleset's state the rules below read. A step may be one of
    /// the `cast`, or another name's value.
    pub names: BTreeMap<String, Vec<Json>>,
    pub endings: Vec<Ending>,
    pub turns: Vec<Rule>,
}

/// A picture of the fight on the page.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Picture {
    /// A JPEG, relative to the fight's folder.
    pub file: String,
    /// What is in it, for someone who can't see it.
    pub shows: String,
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
    /// Who of the `cast` the rule is tried for: every combination, in the order given there.
    #[serde(default)]
    pub each: Vec<String>,
    /// A number: the combination with the smallest is tried first.
    #[serde(default)]
    pub nearest: Option<Json>,
    pub when: Vec<Test>,
    pub tool: String,
    #[serde(default)]
    pub parameters: Json,
    /// Places to try in order as `{place}`, until the Ruleset accepts one.
    #[serde(default)]
    pub places: Option<Places>,
}

/// Places all round `toward`, `beside` it by that distance, or as far on the straight way to one as
/// `within` allows: the closest to `toward` first, then the shortest walk. Every distance is from middle
/// to middle.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Places {
    pub from: Json,
    pub toward: Json,
    pub within: Json,
    pub beside: f64,
    pub spacing: f64,
    /// Where others stand: a place nearer to one of these than the spacing is taken.
    #[serde(default)]
    pub clear_of: Vec<Json>,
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

/// How many places a rule tries, for all it is for, before it gives way to the next rule. The desktop app stops its Game
/// Master at the third refused call in a row and asks the player what to do.
const PLACES_TRIED: usize = 2;

/// How many places around another creature are looked at.
const DIRECTIONS: u32 = 24;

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
        if let Some(name) = fight.cast.keys().find(|name| fight.names.contains_key(*name)) {
            return Err(format!("the fight's file gives {{{name}}} two meanings"));
        }
        let tests = |tests: &[Test]| {
            let read = |test: &Test| [Some(test.value.clone()), test.is.clone(), test.is_not.clone()];
            tests.iter().flat_map(read).flatten().collect::<Vec<_>>()
        };
        for ending in &fight.endings {
            fight.knows(&tests(&ending.when), &[], false)?;
        }
        fight.knows(&fight.closings.iter().cloned().map(Json::from).collect::<Vec<_>>(), &[], false)?;
        for rule in &fight.turns {
            let mut templates = tests(&rule.when);
            templates.extend(rule.nearest.clone());
            if let Some(places) = &rule.places {
                templates.extend([places.from.clone(), places.toward.clone(), places.within.clone()]);
                templates.extend(places.clear_of.iter().cloned());
            }
            fight.knows(&templates, &rule.each, false)?;
            fight.knows(std::slice::from_ref(&rule.parameters), &rule.each, rule.places.is_some())?;
        }
        Ok(fight)
    }

    /// Every name the templates use has a value, for a rule tried for `each` of the cast.
    fn knows(&self, templates: &[Json], each: &[String], place: bool) -> Result<(), String> {
        if let Some(name) = each.iter().find(|name| !self.cast.contains_key(*name)) {
            return Err(format!("the fight's file has a rule for each {name}, and no {name} in its cast"));
        }
        let mut used = Vec::new();
        for template in templates {
            names_used(template, &mut used);
        }
        while let Some(name) = used.pop() {
            if (place && name == "place") || each.contains(&name) {
                continue;
            }
            let Some(path) = self.names.get(&name) else {
                return Err(format!("the fight's file uses {{{name}}} and doesn't name it"));
            };
            let steps = |path: &[Json]| {
                let mut within = Vec::new();
                path.iter().for_each(|step| names_used(step, &mut within));
                within
            };
            // A step is one of the cast, or a name that is read without another.
            let plain = |step: &String| self.names.get(step).is_some_and(|path| steps(path).is_empty());
            if let Some(who) = steps(path).iter().find(|step| !each.contains(step) && !plain(step)) {
                return Err(format!("the fight's file reads {{{name}}} where no {who} is meant"));
            }
        }
        Ok(())
    }

    /// The fight in one state of its campaign.
    pub fn at<'a>(&'a self, state: &'a JsonMap) -> Reading<'a> {
        Reading { fight: self, state, who: BTreeMap::new() }
    }
}

/// `{name}` as a whole string is a name; anything else is itself.
pub(crate) fn name_in(text: &str) -> Option<&str> {
    text.strip_prefix('{')?.strip_suffix('}').filter(|name| !name.contains('{'))
}

/// `text` in turn as words and the `{name}`s between them.
fn pieces(text: &str) -> impl Iterator<Item = (&str, Option<&str>)> {
    text.split_inclusive('}').map(|part| match part.rsplit_once('{') {
        Some((words, name)) if name.ends_with('}') => (words, name.strip_suffix('}')),
        _ => (part, None),
    })
}

fn names_used(template: &Json, used: &mut Vec<String>) {
    match template {
        Json::String(text) => used.extend(pieces(text).filter_map(|(_, name)| name.map(str::to_owned))),
        Json::Array(items) => items.iter().for_each(|item| names_used(item, used)),
        Json::Object(map) => map.values().for_each(|item| names_used(item, used)),
        _ => {}
    }
}

/// The fight read in one state of its campaign, for some of its cast.
#[derive(Clone)]
pub struct Reading<'a> {
    fight: &'a Fight,
    state: &'a JsonMap,
    who: BTreeMap<&'a str, &'a str>,
}

impl<'a> Reading<'a> {
    /// The fight's ending, if it has one here.
    pub fn ending(&self) -> Option<&'a str> {
        self.fight.endings.iter().find(|ending| self.all(&ending.when)).map(|ending| ending.name.as_str())
    }

    /// The story's words at the end of the response `answered` others came before.
    pub fn closing(&self, answered: usize) -> String {
        self.text(&self.fight.closings[answered % self.fight.closings.len()])
    }

    /// The calls to try now, in order: each rule that applies, for each of the cast it is for, with
    /// each place it may try.
    pub fn next_calls(&self) -> Vec<Call> {
        self.fight.turns.iter().flat_map(|rule| self.calls_of(rule)).collect()
    }

    fn calls_of(&self, rule: &'a Rule) -> Vec<Call> {
        let mut readings = vec![self.clone()];
        for name in &rule.each {
            readings = readings
                .iter()
                .flat_map(|reading| {
                    self.fight.cast[name].iter().map(|one| {
                        let mut reading = reading.clone();
                        reading.who.insert(name, one);
                        reading
                    })
                })
                .collect();
        }
        readings.retain(|reading| reading.all(&rule.when));
        if let Some(nearest) = &rule.nearest {
            let how_near = |reading: &Reading| reading.fill(nearest, None).as_f64().unwrap_or(f64::INFINITY);
            readings.sort_by(|a, b| how_near(a).total_cmp(&how_near(b)));
        }
        let offered: Vec<Vec<Call>> = readings.iter().map(|reading| reading.calls(rule)).collect();
        if rule.places.is_none() {
            return offered.into_iter().flatten().collect();
        }
        // The best place of each comes before anyone's second best.
        let nth = |nth: usize| offered.iter().filter_map(move |calls| calls.get(nth).cloned());
        (0..PLACES_TRIED).flat_map(nth).take(PLACES_TRIED).collect()
    }

    fn named(&self, name: &str) -> Json {
        if let Some(one) = self.who.get(name) {
            return Json::from(*one);
        }
        let Some((key, path)) = self.fight.names.get(name).and_then(|path| path.split_first()) else {
            return Json::Null;
        };
        let key = format!("{}.{}", self.fight.package, key.as_str().unwrap_or_default());
        let Some(root) = self.state.get(&key) else { return Json::Null };
        path.iter()
            .try_fold(root, |value, step| match &self.fill(step, None) {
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
                None => Json::from(self.text(text)),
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

    /// `template` with every name in it written out.
    fn text(&self, template: &str) -> String {
        let mut text = String::with_capacity(template.len());
        for (words, name) in pieces(template) {
            text.push_str(words);
            match name.map(|name| self.named(name)) {
                Some(Json::String(value)) => text.push_str(&value),
                Some(value) => text.push_str(&value.to_string()),
                None => {}
            }
        }
        text
    }

    fn all(&self, tests: &[Test]) -> bool {
        tests.iter().all(|test| {
            let value = self.fill(&test.value, None);
            let number = value.as_f64();
            test.is.as_ref().is_none_or(|wanted| value == self.fill(wanted, None))
                && test.is_not.as_ref().is_none_or(|unwanted| value != self.fill(unwanted, None))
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
        let now = straight(from, toward);
        let taken: Vec<Point> = places.clear_of.iter().filter_map(read).filter(|at| *at != from).collect();
        let free = |place| taken.iter().all(|at| gap(place, *at) >= places.spacing);
        let facing = (from[1] - toward[1]).atan2(from[0] - toward[0]);
        let mut found = Vec::new();
        for step in 0..DIRECTIONS {
            let angle = facing + std::f64::consts::TAU * f64::from(step) / f64::from(DIRECTIONS);
            let way = [
                toward[0] + places.beside * angle.cos() - from[0],
                toward[1] + places.beside * angle.sin() - from[1],
            ];
            // As much of the way as can be walked, cut to a hundredth so that it is never longer.
            let part = (within / way[0].hypot(way[1])).min(1.0);
            let [across, along] = way.map(|side| (side * part * 100.0).trunc() / 100.0);
            let place = [from[0] + across, from[1] + along, from[2]];
            let apart = if part < 1.0 { straight(place, toward) } else { places.beside };
            // The way to the far side leads over the other one: nobody stops there.
            if apart >= places.beside && apart < now && free(place) {
                found.push((apart, across.hypot(along), place));
            }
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

/// How far apart two points are in a straight line.
fn straight(a: Point, b: Point) -> f64 {
    a.iter().zip(b).map(|(a, b)| (a - b).powi(2)).sum::<f64>().sqrt()
}

/// The same to a tenth, as the rules measure it.
fn gap(a: Point, b: Point) -> f64 {
    (straight(a, b) * 10.0).round() / 10.0
}

#[cfg(test)]
mod tests {
    use super::Fight;
    use serde_json::json;
    use sylvia_base::{Json, JsonMap};

    fn fight() -> Json {
        json!({
            "format": 1, "title": "A test", "package": "made.up", "picture": {"file": "", "shows": ""}, "dice": 1, "opening": "It begins.", "closings": ["It waits.", "It looks at the {turn}."], "characters": [], "state": [], "setup": [],
            "names": {
                "turn": ["round", "whose"], "hp": ["bodies", 0, "hp"],
                "me": ["bodies", {"id": "foe"}, "at"], "you": ["bodies", {"id": "friend"}, "at"], "steps": ["round", "steps"]
            },
            "endings": [{"name": "won", "title": "Won", "text": "", "when": [{"value": "{hp}", "at_most": 0}]}],
            "turns": [
                {"about": "strike", "when": [{"value": "{turn}", "is": "foe"}, {"value": {"gap": ["{me}", "{you}"]}, "at_most": 1.5}],
                 "tool": "strike", "parameters": {"who": "friend"}},
                {"about": "walk", "when": [{"value": "{turn}", "is": "foe"}], "tool": "walk",
                 "places": {"from": "{me}", "toward": "{you}", "within": "{steps}", "beside": 1.5, "spacing": 1}, "parameters": {"to": "{place}"}},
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
        let calls = fight.at(&state("foe", [5, 0, 0], 2)).next_calls();
        assert_eq!(calls[0].tool, "walk");
        assert_eq!(calls[0].parameters, json!({"to": [3.0, 0.0, 0.0]}));
        assert_eq!(calls.last().unwrap().tool, "stop");
        let beside = fight.at(&state("foe", [1, 1, 0], 2)).next_calls();
        assert_eq!((beside[0].tool.as_str(), &beside[0].parameters), ("strike", &json!({"who": "friend"})));
        // With steps to spare the walk ends at the first place beside the friend, on the straight way.
        let near = fight.at(&state("foe", [3, 4, 0], 9)).next_calls();
        let [x, y] = [0, 1].map(|axis| near[0].parameters["to"][axis].as_f64().unwrap());
        assert!((x - 0.9).abs() < 0.02 && (y - 1.2).abs() < 0.02, "{x}, {y}");
        assert!(
            fight.at(&state("friend", [5, 0, 0], 2)).next_calls().is_empty(),
            "the player's turn has no rule"
        );
    }

    #[test]
    fn a_place_someone_stands_on_is_not_tried() {
        let mut file = fight();
        file["names"]["other"] = json!(["bodies", {"id": "other"}, "at"]);
        file["turns"][1]["places"]["clear_of"] = json!(["{me}", "{you}", "{other}", "{gone}"]);
        assert!(read(&file).is_err(), "a name the file doesn't give");
        file["turns"][1]["places"]["clear_of"] = json!(["{me}", "{you}", "{other}"]);
        let mut state = state("foe", [5, 0, 0], 4);
        let walks = |state: &JsonMap| {
            let calls = read(&file).unwrap().at(state).next_calls();
            calls
                .iter()
                .filter(|call| call.tool == "walk")
                .map(|call| call.parameters["to"].clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(walks(&state)[0], json!([1.5, 0.0, 0.0]), "nobody else is there");
        state["made.up.bodies"].as_array_mut().unwrap().push(json!({"id": "other", "at": [1.5, 0, 0]}));
        assert!(!walks(&state).contains(&json!([1.5, 0.0, 0.0])));
        assert!(
            !walks(&state).is_empty() && walks(&state).len() < 3,
            "the app takes two refusals, not three"
        );
        // A step so short that it ends where it began isn't one.
        state["made.up.round"]["steps"] = json!(0.004);
        assert!(walks(&state).is_empty());
    }

    /// However many a rule is for, it tries two places in all: the best one for each first.
    #[test]
    fn two_places_are_tried_whoever_they_are_for() {
        let mut file = fight();
        file["cast"] = json!({"friend": ["ann", "ben"]});
        file["names"]["friend_at"] = json!(["bodies", {"id": "{friend}"}, "at"]);
        let walk = &mut file["turns"][1];
        walk["each"] = json!(["friend"]);
        walk["nearest"] = json!({"gap": ["{me}", "{friend_at}"]});
        walk["places"]["toward"] = json!("{friend_at}");
        let mut state = state("foe", [5, 0, 0], 9);
        let bodies = state["made.up.bodies"].as_array_mut().unwrap();
        bodies.extend([json!({"id": "ann", "at": [-4, 0, 0]}), json!({"id": "ben", "at": [11, 0, 0]})]);
        let calls = read(&file).unwrap().at(&state).next_calls();
        let walks: Vec<_> =
            calls.iter().filter(|call| call.tool == "walk").map(|call| &call.parameters).collect();
        assert_eq!(walks, [&json!({"to": [9.5, 0.0, 0.0]}), &json!({"to": [-2.5, 0.0, 0.0]})]);
    }

    /// Two of each side: the one whose turn it is goes for the nearest friend still standing.
    #[test]
    fn a_rule_for_each_is_offered_for_the_nearest_first() {
        let fight = read(&json!({
            "format": 1, "title": "A test", "package": "made.up", "picture": {"file": "", "shows": ""}, "dice": 1, "opening": "", "closings": ["a", "b"],
            "characters": [], "state": [], "setup": [], "endings": [],
            "cast": {"foe": ["fox", "stoat"], "hero": ["ann", "ben", "cat"]},
            "names": {
                "turn": ["turn"], "hp": ["bodies", "{hero}", "hp"], "called": ["bodies", "{hero}", "name"],
                "foe_at": ["bodies", "{foe}", "at"], "hero_at": ["bodies", "{hero}", "at"]
            },
            "turns": [{
                "about": "strike the nearest", "each": ["foe", "hero"], "nearest": {"gap": ["{foe_at}", "{hero_at}"]},
                "when": [{"value": "{turn}", "is": "{foe}"}, {"value": "{hp}", "above": 0}],
                "tool": "strike", "parameters": {"who": "{hero}", "says": "{foe} goes for {called}!"}
            }]
        }))
        .unwrap();
        let state = json!({"made.up.turn": "stoat", "made.up.bodies": {
            "fox": {"at": [1, 0, 0]}, "stoat": {"at": [9, 0, 0]},
            "ann": {"hp": 3, "at": [0, 0, 0], "name": "Ann"}, "ben": {"hp": 2, "at": [6, 0, 0], "name": "Ben"},
            "cat": {"hp": 0, "at": [8, 0, 0], "name": "Cat"}
        }});
        let calls = fight.at(state.as_object().unwrap()).next_calls();
        let found: Vec<_> = calls.iter().map(|call| call.parameters.clone()).collect();
        assert_eq!(
            found,
            [
                json!({"who": "ben", "says": "stoat goes for Ben!"}),
                json!({"who": "ann", "says": "stoat goes for Ann!"})
            ]
        );
    }

    #[test]
    fn an_ending_is_read_from_the_state() {
        let fight = read(&fight()).unwrap();
        let mut now = state("foe", [5, 0, 0], 2);
        assert_eq!(fight.at(&now).ending(), None);
        now["made.up.bodies"][0]["hp"] = json!(0);
        assert_eq!(fight.at(&now).ending(), Some("won"));
        assert_eq!(fight.at(&JsonMap::new()).ending(), None, "a state that isn't there ends nothing");
    }

    #[test]
    fn no_closing_follows_itself() {
        let mut file = fight();
        let said = |fight: &Fight| {
            (0..3)
                .map(|answered| fight.at(&state("friend", [5, 0, 0], 2)).closing(answered))
                .collect::<Vec<_>>()
        };
        assert_eq!(said(&read(&file).unwrap()), ["It waits.", "It looks at the friend.", "It waits."]);
        file["closings"] = json!(["It waits."]);
        assert!(read(&file).unwrap_err().contains("two closings"));
    }

    #[test]
    fn a_name_the_file_never_gives_is_refused() {
        let mut wrong = fight();
        wrong["turns"][0]["parameters"]["who"] = json!("{nobody}");
        assert_eq!(read(&wrong).unwrap_err(), "the fight's file uses {nobody} and doesn't name it");
        let mut wrong = fight();
        wrong["cast"] = json!({"hero": ["friend"]});
        wrong["names"]["hero_hp"] = json!(["bodies", {"id": "{hero}"}, "hp"]);
        wrong["turns"][0]["when"][0]["value"] = json!("{hero_hp}");
        assert_eq!(read(&wrong).unwrap_err(), "the fight's file reads {hero_hp} where no hero is meant");
        wrong["turns"][0]["each"] = json!(["hero"]);
        assert!(read(&wrong).is_ok());
        wrong["turns"][0]["each"] = json!(["hero", "rival"]);
        assert!(read(&wrong).unwrap_err().contains("no rival in its cast"));
    }
}
