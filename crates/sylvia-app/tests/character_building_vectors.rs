//! Levels taken through the package's own character rules (`sylvia_app::character_building`),
//! checked against expectations written by hand from the printed rules
//! (`vectors/character_building_vectors.json`).
//!
//! A case names a starting character and, level by level, the picks that matter to it; every other
//! choice takes the first options on offer. What it expects is fields of the finished character,
//! choices a level must not ask, or the finding that refuses the last level. `participant` changes the
//! character before creation checks it; a level's `saved` changes the sheet the campaign holds by then,
//! its `forget` takes out of the state what an older campaign never wrote there, and its `labels` are
//! what the card calls a choice.
//!
//! What each SRD Lite level asks is held to `docs/reference/srd-lite-level-choices.md`, whose tables
//! name every lasting choice of the printed rules and the choice that asks it.

use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_app::character_building::recommend::{AnswerFrom, Recommendation};
use sylvia_app::character_building::{Character, Offer, OfferedChoice, Rules, Stage};
use sylvia_app::initial_character_state::{
    initialize_campaign_character_state, materialize_initial_character_state,
};
use sylvia_app::package_mechanic::{materialize_player_action_checker, ControlNames, PlayerActionChecker};
use sylvia_domain::package_library::{manifest_from_record, ParticipantArtifactDeclaration, ToolDeclaration};

fn repository(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn read_json(path: &str) -> J {
    let text = std::fs::read_to_string(repository(path)).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
}

/// The text of a changed `runtime`. The rules are read as YAML, where JSON's `1e-6` is a word and not a number.
fn altered(runtime: &J) -> Vec<u8> {
    runtime.to_string().replace("1e-6", "0.000001").into_bytes()
}

/// A runtime file as JSON.
fn runtime_of(path: &str) -> J {
    let text = std::fs::read_to_string(repository(path)).expect("the runtime reads");
    sylvia_base::yaml::safe_load(&text).expect("the runtime parses").to_json().expect("as JSON")
}

/// One package's rules, its starting characters and the campaign they level up in: the one its
/// own `state` example describes.
struct Table {
    rules: Rules,
    declaration: ParticipantArtifactDeclaration,
    starters: J,
    campaign: J,
}

impl Table {
    fn new(vectors: &J) -> Self {
        let path = vectors["runtime"].as_str().expect("runtime is text");
        Self::on(vectors, &std::fs::read(repository(path)).expect("the runtime reads"))
    }

    /// The package's table on another `runtime`.
    fn on(vectors: &J, runtime: &[u8]) -> Self {
        let text = |key: &str| vectors[key].as_str().unwrap_or_else(|| panic!("{key} is text")).to_owned();
        let manifest = manifest_from_record(&read_json(&text("record")), None).expect("the record loads");
        let kind = text("kind");
        let declaration = manifest
            .participant_artifacts
            .iter()
            .find(|item| item.kind == kind)
            .unwrap_or_else(|| panic!("no {kind} in the package"))
            .clone();
        let campaign = manifest.state_schemas.iter().find(|item| item.key == "state");
        let campaign = campaign.and_then(|item| item.example.as_ref()).expect("the package gives an example");
        let rules = Rules::load(&text("package"), runtime, Some(&declaration))
            .unwrap_or_else(|unavailable| panic!("character_building doesn't load: {unavailable:#?}"));
        Self { rules, declaration, starters: read_json(&text("starters")), campaign: campaign.clone() }
    }

    /// A starting character as a campaign holds it, with the sheet fields in `changed` replaced. The Warlock has
    /// the invocation their notes name.
    fn starter(&self, id: &str, changed: &J) -> Character {
        let row = self
            .starters
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["id"] == id))
            .unwrap_or_else(|| panic!("no starting character {id}"));
        let mut participant = row["participant"].clone();
        for (field, value) in changed.as_object().into_iter().flatten() {
            participant[field] = value.clone();
        }
        let mut character = self.joined(participant, &row["entity_state"]);
        if id == "warlock" {
            character.state["class_options"] = json!([{"class_id": "warlock", "set": "eldritch_invocations",
                                                       "id": "eldritch_mind", "name": "Eldritch Mind"}]);
        }
        character
    }

    /// `participant` with the state its file starts it with, as a campaign holds it.
    fn joined(&self, participant: J, entity_state: &J) -> Character {
        let calculations: Vec<J> =
            self.declaration.initial_state_calculations.iter().cloned().map(J::Object).collect();
        let state = materialize_initial_character_state(
            &participant,
            entity_state.as_object().expect("a starter has state"),
            self.declaration.entity_state_schema.as_ref().expect("the kind declares its state"),
            &calculations,
            self.declaration.initial_state_validation.clone().map(J::Object).as_ref(),
            None,
        )
        .expect("the starter's state materializes");
        let state = initialize_campaign_character_state(
            &participant,
            &state,
            &self.declaration,
            &self.campaign,
            None,
        )
        .expect("the starter joins the campaign");
        Character { data: participant, state: J::Object(state), ..self.rules.blank_character() }
    }

    /// `given`, with every other choice the offer reaches answered by its first options.
    fn complete(&self, character: &Character, given: &J) -> J {
        self.complete_with(character, given, first)
    }

    /// `given`, and `pick`'s answer to every choice it leaves open.
    fn complete_with(&self, character: &Character, given: &J, pick: fn(&OfferedChoice) -> J) -> J {
        let mut picks = json!({});
        loop {
            let offer = self.rules.offer(Stage::Advancement, character, &picks, &self.campaign);
            assert!(offer.open, "closed: {:?} {:#?}", offer.reason, offer.findings);
            let mut open = false;
            // One answer at a time, as a later choice may depend on it, but every one left empty.
            for choice in &offer.choices {
                if answer(&picks, choice).is_some() {
                    continue;
                }
                let next = answer(given, choice).cloned().unwrap_or_else(|| pick(choice));
                open = next != json!([]);
                match &choice.row {
                    None => picks[&choice.id] = next,
                    Some(row) => {
                        if picks.get(&choice.id).is_none() {
                            picks[&choice.id] = json!({});
                        }
                        picks[&choice.id][row] = next;
                    }
                }
                if open {
                    break;
                }
            }
            if !open {
                break;
            }
        }
        for (id, wanted) in given.as_object().expect("picks are an object") {
            let asked = match wanted {
                J::Object(rows) => rows.iter().all(|(row, wanted)| picks[id].get(row) == Some(wanted)),
                wanted => picks.get(id) == Some(wanted),
            };
            assert!(asked, "the rules never asked for {id} {wanted}; the picks were {picks}");
        }
        picks
    }
}

/// A choice's answer in `picks`: under its id, or a repeated choice's row under `<id>.<row>`.
fn answer<'a>(picks: &'a J, choice: &OfferedChoice) -> Option<&'a J> {
    let given = picks.get(&choice.id)?;
    choice.row.as_ref().map_or(Some(given), |row| given.get(row))
}

/// The first answer a choice offers, of the options that need no other.
fn first(choice: &OfferedChoice) -> J {
    let open: Vec<_> =
        choice.options.iter().filter(|option| option.available && option.needs.is_empty()).collect();
    match choice.pick {
        "one" => json!(open.first().unwrap_or_else(|| panic!("{} offers nothing", choice.id)).id),
        "many" => {
            let least = usize::try_from(choice.count.map_or(1, |(min, _)| min)).unwrap_or(0);
            json!(open.iter().take(least).map(|offered| &offered.id).collect::<Vec<_>>())
        }
        "allocate" => {
            let mut left = choice.points.unwrap_or(0);
            let mut spread = json!({});
            for offered in open {
                let points = left.min(offered.max.unwrap_or(left));
                if points > 0 {
                    spread[&offered.id] = json!(points);
                    left -= points;
                }
            }
            spread
        }
        other => panic!("{}: a case must answer a {other} choice itself", choice.id),
    }
}

/// The last answer a choice offers, and a spell to replace wherever one may be.
fn last(choice: &OfferedChoice) -> J {
    let mut turned = choice.clone();
    turned.options.reverse();
    if choice.id == "spell_replacement" && choice.options.iter().any(|option| option.available) {
        turned.count = Some((1, 1));
    }
    first(&turned)
}

/// The value at `path` from the character: field names, or an object naming fields a list's row has.
fn at<'a>(character: &'a J, path: &J) -> Option<&'a J> {
    path.as_array().expect("a path is a list").iter().try_fold(character, |value, step| match step {
        J::String(field) => value.get(field),
        J::Object(wanted) => value
            .as_array()?
            .iter()
            .find(|row| wanted.iter().all(|(field, wanted)| row.get(field) == Some(wanted))),
        other => panic!("a path step is a field or a row, not {other}"),
    })
}

fn sorted(value: &J) -> Vec<String> {
    let mut items: Vec<String> = value.as_array().into_iter().flatten().map(J::to_string).collect();
    items.sort();
    items
}

/// What is wrong with the field, if anything.
fn mismatch(character: &J, expected: &J) -> Option<String> {
    let found = at(character, &expected["at"]);
    let value = found.unwrap_or(&J::Null);
    let right = |(test, wanted): (&String, &J)| match test.as_str() {
        "at" => true,
        "is" => value == wanted,
        "items" => value.is_array() && sorted(value) == sorted(wanted),
        "has" => value.as_array().is_some_and(|items| items.contains(wanted)),
        "length" => value.as_array().map(Vec::len) == wanted.as_u64().and_then(|n| usize::try_from(n).ok()),
        other => panic!("unknown expectation {other}"),
    };
    (!expected.as_object().expect("an expectation is an object").iter().all(right))
        .then(|| format!("expected {expected}, found {value}"))
}

#[test]
fn hand_checked_levels_give_the_printed_rules_character() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let mut wrong = Vec::new();
    for package in vectors.as_array().expect("a list of packages") {
        let table = with_every_option(package);
        for case in package["cases"].as_array().expect("a list of cases") {
            let name = case["name"].as_str().expect("a case has a name");
            let mut character =
                table.starter(case["starter"].as_str().expect("a case has a starter"), &case["participant"]);
            let mut refused = J::Null;
            for level in case["levels"].as_array().expect("a case has levels") {
                let Character { data: sheet, state, .. } = &mut character;
                for (field, value) in level["saved"].as_object().into_iter().flatten() {
                    sheet[field] = value.clone();
                }
                for field in level["forget"].as_array().into_iter().flatten() {
                    let state = state.as_object_mut().expect("the state is an object");
                    state.remove(field.as_str().expect("a state field"));
                }
                for _ in 0..level["times"].as_u64().unwrap_or(1) {
                    assert!(refused.is_null(), "{name}: refused before its last level: {refused}");
                    character = table.rules.earn(&character, &table.campaign).expect("the level is earned");
                    let picks = table.complete(&character, &level["picks"]);
                    for key in level["unasked"].as_array().into_iter().flatten() {
                        let pointer = format!("/{}", key.as_str().expect("a choice's key").replace('.', "/"));
                        if let Some(given) = picks.pointer(&pointer) {
                            wrong.push(format!("{name}: asked for {key}, answered {given}"));
                        }
                    }
                    let offer = table.rules.offer(Stage::Advancement, &character, &picks, &table.campaign);
                    for (key, wanted) in level["labels"].as_object().into_iter().flatten() {
                        let label = offer.choices.iter().find(|choice| choice.key() == *key);
                        let label = label.map(|choice| choice.label.as_str());
                        if label != wanted.as_str() {
                            wrong.push(format!("{name}: {key} reads {label:?}"));
                        }
                    }
                    match table.rules.apply(Stage::Advancement, &character, &picks, &table.campaign, name) {
                        Ok(applied) => character = applied.character,
                        Err(refusal) => {
                            let found = &refusal.findings[0];
                            refused =
                                json!({"code": found.code, "choice": found.choice, "reason": found.reason});
                            let expected = case["refused"].as_object();
                            if !expected.is_some_and(|fields| {
                                fields.iter().all(|(field, wanted)| refused[field] == *wanted)
                            }) {
                                wrong.push(format!("{name}: {:#?}", refusal.findings));
                            }
                        }
                    }
                }
            }
            if !case["refused"].is_null() && refused.is_null() {
                wrong.push(format!("{name}: wasn't refused"));
            }
            let Character { data, state, .. } = character;
            let sheet = json!({"data": data, "state": state});
            for expected in case["expect"].as_array().into_iter().flatten() {
                wrong.extend(mismatch(&sheet, expected).map(|text| format!("{name}: {text}")));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The rows of the table under `heading` in the list of what each level asks, by cell.
fn listed(heading: &str) -> Vec<Vec<String>> {
    let path = "docs/reference/srd-lite-level-choices.md";
    let text = std::fs::read_to_string(repository(path)).unwrap_or_else(|error| panic!("{path}: {error}"));
    let section = text.split("\n## ").find(|section| section.starts_with(heading));
    let rows: Vec<Vec<String>> = section
        .unwrap_or_else(|| panic!("no section {heading}"))
        .lines()
        .filter(|line| line.starts_with('|'))
        .skip(2)
        .map(|line| {
            line.trim_matches('|').split('|').map(|cell| cell.trim().trim_matches('`').to_owned()).collect()
        })
        .collect();
    assert!(!rows.is_empty(), "{heading} lists nothing");
    rows
}

/// Whether `level` is among `levels`, such as `2-5, 7`.
fn covers(levels: &str, level: i64) -> bool {
    let number =
        |text: &str| text.trim().parse::<i64>().unwrap_or_else(|_| panic!("'{levels}' isn't levels"));
    levels.split(',').any(|part| {
        let (from, to) = part.split_once('-').unwrap_or((part, part));
        (number(from)..=number(to)).contains(&level)
    })
}

/// The lasting choices a level asks with these picks: not the class, how Hit Points are gained or a
/// feat's own spells, which every class asks alike, or the abilities a feat raises.
fn lasting(table: &Table, character: &Character, picks: &J) -> BTreeSet<String> {
    let offer = table.rules.offer(Stage::Advancement, character, picks, &table.campaign);
    let keys = offer.choices.iter().map(OfferedChoice::key);
    keys.filter(|key| {
        !["class", "hit_points", "increase"].contains(&key.as_str())
            && !key.starts_with("spell_replacement.magic_initiate_")
    })
    .collect()
}

/// `character` one level higher, with `given` and otherwise the first options on offer; and the picks.
fn next_level(table: &Table, character: &Character, given: &J) -> (Character, Character, J) {
    let earned = table.rules.earn(character, &table.campaign).expect("the level is earned");
    let picks = table.complete(&earned, given);
    let applied = table
        .rules
        .apply(Stage::Advancement, &earned, &picks, &table.campaign, "levels")
        .unwrap_or_else(|refusal| panic!("{picks}: {:#?}", refusal.findings));
    (earned, applied.character, picks)
}

/// A starting character of `class` whose sheet lists the options it has.
fn starting(table: &Table, class: &str, changed: &J) -> Character {
    let mut character = table.starter(class, changed);
    if class != "warlock" {
        character.state["class_options"] = json!([]);
    }
    character
}

const SRD_LITE: &str = "rulesets/srd-lite/runtime/ruleset.yaml";
/// The options the rules carry out, by list.
const BUILT: &str = "srd_built_options";

fn srd_lite() -> Table {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    Table::new(&vectors[0])
}

/// SRD Lite as it is once every option has its rule: what the printed rules ask at each level.
fn srd_lite_with_every_option() -> Table {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    with_every_option(&vectors[0])
}

/// The table of `vectors` with its list of working options changed.
fn with_built(vectors: &J, change: impl FnOnce(&mut J)) -> Table {
    let mut runtime = runtime_of(vectors["runtime"].as_str().expect("runtime is text"));
    change(&mut runtime["definitions"][BUILT]);
    Table::on(vectors, &altered(&runtime))
}

/// The table of `vectors` with every option of its rules built.
fn with_every_option(vectors: &J) -> Table {
    let mut runtime = runtime_of(vectors["runtime"].as_str().expect("runtime is text"));
    let definitions = &mut runtime["definitions"];
    let Some(sets) = definitions["srd_class_option_sets"].as_object() else { return Table::new(vectors) };
    let sets = sets.values().filter_map(J::as_array).flatten();
    let ids: Vec<J> = sets.map(|set| set["id"].clone()).collect();
    definitions[BUILT] = json!({"class_option_sets": ids});
    Table::on(vectors, &altered(&runtime))
}

#[test]
fn every_level_of_a_class_asks_the_lasting_choices_the_printed_rules_give() {
    let table = srd_lite_with_every_option();
    let rows = listed("In a class the character has");
    let classes: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(classes.len(), 12);
    let mut wrong = Vec::new();
    for class in classes {
        let mut character = starting(&table, class, &json!({}));
        for level in 2..=20 {
            let (earned, next, picks) = next_level(&table, &character, &json!({"class": class}));
            let asked = lasting(&table, &earned, &picks);
            let mut expected: BTreeSet<String> = rows
                .iter()
                .filter(|row| row[0] == class && covers(&row[1], level))
                .map(|row| row[3].clone())
                .collect();
            // The Fiend leaves the list no spell to take another's place.
            if class == "warlock" && level >= 17 {
                assert!(expected.remove("spell_replacement.warlock_spell"), "{level}");
            }
            // Spells owed from an earlier level are asked for between the printed ones too.
            let offer = table.rules.offer(Stage::Advancement, &earned, &picks, &table.campaign);
            let short = offer.choices.iter().filter(|choice| choice.asks.is_some());
            let owed: BTreeSet<String> = short.map(OfferedChoice::key).collect();
            let left_out: Vec<_> = expected.difference(&asked).collect();
            let unlisted: Vec<_> =
                asked.difference(&expected).filter(|key| !owed.contains(key.as_str())).collect();
            if !left_out.is_empty() || !unlisted.is_empty() {
                wrong.push(format!("{class} {level}: doesn't ask {left_out:?}; asks {unlisted:?} unlisted"));
            }
            character = next;
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn entering_a_class_asks_the_lasting_choices_the_printed_rules_give() {
    let table = srd_lite_with_every_option();
    let rows = listed("In a class new to the character");
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    let entered: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).chain(["monk"]).collect();
    assert_eq!(entered.len(), 12);
    let mut wrong = Vec::new();
    for class in entered {
        let from = if class == "monk" { "fighter" } else { "monk" };
        let mut given = json!({"class": class});
        if class == "druid" {
            given["choice"] = json!({"primal_order": ["warden"]});
        }
        let (earned, _, picks) = next_level(&table, &starting(&table, from, &able), &given);
        let asked = lasting(&table, &earned, &picks);
        let expected: BTreeSet<String> =
            rows.iter().filter(|row| row[0] == class).map(|row| row[2].clone()).collect();
        if asked != expected {
            wrong.push(format!("{class}: asks {asked:?}, listed {expected:?}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_choice_that_brings_another_asks_it() {
    let table = srd_lite_with_every_option();
    let mut wrong = Vec::new();
    for row in listed("Brought by another choice") {
        let [class, level, with, _, key] = &row[..] else { panic!("{row:?}") };
        let mut character = starting(&table, class, &json!({}));
        for _ in 2..level.parse::<i64>().expect("a level") {
            character = next_level(&table, &character, &json!({"class": class})).1;
        }
        let mut given: J = serde_json::from_str(with).unwrap_or_else(|error| panic!("{with}: {error}"));
        given["class"] = json!(class);
        let (earned, _, picks) = next_level(&table, &character, &given);
        let offer = table.rules.offer(Stage::Advancement, &earned, &picks, &table.campaign);
        if !offer.choices.iter().any(|choice| choice.key() == *key) {
            wrong.push(format!("{class} {level} with {with}: doesn't ask {key}"));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// `character` one level higher in `class`, every other choice answered by its first options.
fn raised(table: &Table, character: &Character, class: &str) -> Character {
    next_level(table, character, &json!({"class": class})).1
}

/// A Druid's Wild Shape forms are the Beasts of the level's Challenge Rating that Sylvia can run, with no
/// Fly Speed before level 8: 4 known at level 2, 6 at level 4 and 8 at level 8.
#[test]
fn a_druid_is_offered_the_forms_their_level_allows_and_sylvia_can_run() {
    let table = srd_lite_with_every_option();
    let rules = runtime_of(SRD_LITE);
    let beasts = rules["definitions"]["beast_forms"].as_object().expect("the Beasts");
    let known = |character: &Character| -> BTreeSet<String> {
        let options = character.state["class_options"].as_array().expect("the options");
        let forms = options.iter().filter(|option| option["set"] == "wild_shape_forms");
        forms.map(|option| option["id"].as_str().expect("an id").to_owned()).collect()
    };
    let mut character = starting(&table, "druid", &json!({}));
    for level in 2..=8 {
        let held = known(&character);
        let (earned, next, picks) = next_level(&table, &character, &json!({"class": "druid"}));
        let offer = table.rules.offer(Stage::Advancement, &earned, &picks, &table.campaign);
        let forms = offer.choices.iter().find(|choice| choice.key() == "option_learning.wild_shape_forms");
        let Some((eighths, count)) = [(2, (2, 4)), (4, (4, 6)), (8, (8, 8))]
            .into_iter()
            .find_map(|(at, rating)| (at == level).then_some(rating))
        else {
            assert!(forms.is_none(), "level {level} brings no form");
            character = next;
            continue;
        };
        let offered: BTreeSet<String> =
            forms.expect("the forms are asked").options.iter().map(|option| option.id.clone()).collect();
        let allowed: BTreeSet<String> = beasts
            .iter()
            .filter(|(id, beast)| {
                beast["execution_supported"] == true
                    && beast["challenge_rating_eighths"].as_i64().is_some_and(|rating| rating <= eighths)
                    && (level >= 8 || beast["other_speeds"]["fly"].is_null())
                    && !held.contains(*id)
            })
            .map(|(id, _)| id.clone())
            .collect();
        assert_eq!(offered, allowed, "level {level}");
        character = next;
        assert_eq!(known(&character).len(), count, "level {level}");
    }
}

/// A Druid saved before forms were on the sheet is asked only for the ones their levels don't name. A
/// form is read by its whole name, and one that Sylvia can't run is asked again.
#[test]
fn a_druid_is_asked_only_for_the_forms_no_level_names() {
    let table = srd_lite_with_every_option();
    let mut druid = raised(&table, &starting(&table, "druid", &json!({})), "druid");
    druid.state.as_object_mut().unwrap().shift_remove("class_options");
    let mut asked = |named: &str| {
        druid.data["advancements"][0]["features"] =
            json!([{"id": "wild_shape", "source": "Druid", "choice": named}]);
        let offer = table.rules.offer(Stage::BetweenLevels, &druid, &json!({}), &table.campaign);
        let forms =
            offer.choices.into_iter().find(|choice| choice.key() == "class_options.wild_shape_forms")?;
        Some((forms.count.unwrap().1, forms.options.into_iter().map(|option| option.id).collect::<Vec<_>>()))
    };
    let (every, on_offer) = asked("Four Beasts").expect("four are asked");
    assert_eq!((every, on_offer.len()), (4, 18));
    let (some, left) = asked("Wolf, Rat, Riding Horse, Giant Rat").expect("one is asked");
    assert_eq!((some, left.len()), (1, 15), "a Rat can't be run");
    assert!(!left.iter().any(|id| ["wolf", "riding_horse", "giant_rat"].contains(&id.as_str())), "{left:?}");
    assert_eq!(asked("Wolf, Pony, Riding Horse, Giant Rat, Camel"), None);
}

/// The spell slots on a sheet, left and in all, for slot levels 1 to 9.
fn slots(character: &Character) -> [[i64; 9]; 2] {
    ["resources", "resource_maxima"].map(|field| {
        std::array::from_fn(|index| {
            character.state[field][format!("spell_slot_{}", index + 1)].as_i64().unwrap_or(0)
        })
    })
}

/// The slot columns of the printed class tables (SRD 5.2.1), one row per class level.
const WHOLE_CASTER: &str = "2|3|42|43|432|433|4331|4332|43331|43332|433321|433321|4333211|4333211|43332111|\
                            43332111|433321111|433331111|433332111|433332211";
const HALF_CASTER: &str = "2|2|3|3|42|42|43|43|432|432|433|433|4331|4331|4332|4332|43331|43331|43332|43332";
const PACT_MAGIC: &str = "1|2|02|02|002|002|0002|0002|00002|00002|00003|00003|00003|00003|00003|00003|00004|\
                          00004|00004|00004";

fn printed(table: &str, level: usize) -> [i64; 9] {
    let row = table.split('|').nth(level - 1).expect("a row per level");
    let mut counts = [0; 9];
    for (count, digit) in counts.iter_mut().zip(row.chars()) {
        *count = i64::from(digit.to_digit(10).expect("a digit"));
    }
    counts
}

#[test]
fn every_level_gives_the_printed_spell_slots() {
    let table = srd_lite();
    let mut wrong = Vec::new();
    for (classes, slots_by_level) in [
        (["bard", "cleric", "druid", "sorcerer", "wizard"].as_slice(), WHOLE_CASTER),
        (["paladin", "ranger"].as_slice(), HALF_CASTER),
        (["warlock"].as_slice(), PACT_MAGIC),
        (["fighter"].as_slice(), "0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0|0"),
    ] {
        for class in classes {
            let mut character = table.starter(class, &json!({}));
            for level in 1..=20 {
                if level > 1 {
                    character = raised(&table, &character, class);
                }
                let expected = printed(slots_by_level, level);
                if slots(&character) != [expected; 2] {
                    wrong.push(format!("{class} {level}: {:?}, printed {expected:?}", slots(&character)));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn a_level_keeps_spent_slots_and_adds_up_two_spellcasting_classes() {
    let table = srd_lite();
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    let of = |start: &str, then: &[(&str, usize)]| {
        let mut character = table.starter(start, &able);
        for (class, times) in then {
            for _ in 0..*times {
                character = raised(&table, &character, class);
            }
        }
        character
    };
    // The rules' own example: a level 4 Ranger and level 3 Sorcerer has the slots of level 5.
    let both = of("ranger", &[("ranger", 3), ("sorcerer", 3)]);
    assert_eq!(slots(&both), [[4, 3, 2, 0, 0, 0, 0, 0, 0]; 2]);
    // Two full casters count every level: Bard 1 and Cleric 2 have the slots of level 3.
    assert_eq!(slots(&of("bard", &[("cleric", 2)]))[1], [4, 2, 0, 0, 0, 0, 0, 0, 0]);
    // Half of both classes' levels together, rounded up.
    assert_eq!(slots(&of("ranger", &[("paladin", 1)]))[1], [2, 0, 0, 0, 0, 0, 0, 0, 0]);
    // Pact Magic's slots come on top, at their own level.
    assert_eq!(slots(&of("wizard", &[("warlock", 3)]))[1], [2, 2, 0, 0, 0, 0, 0, 0, 0]);
    // A level in a class without spells changes nothing.
    assert_eq!(slots(&of("wizard", &[("fighter", 1)]))[1], [2, 0, 0, 0, 0, 0, 0, 0, 0]);

    let mut wizard = table.starter("wizard", &json!({}));
    wizard.state["resources"]["spell_slot_1"] = json!(0);
    let wizard = raised(&table, &wizard, "wizard");
    assert_eq!(slots(&wizard), [[1, 0, 0, 0, 0, 0, 0, 0, 0], [3, 0, 0, 0, 0, 0, 0, 0, 0]]);

    // Slots a saved character has beyond the rules' count stay; ones that are missing come back.
    let mut saved = of("warlock", &[("warlock", 2)]);
    saved.state["resource_maxima"]["spell_slot_1"] = json!(2);
    saved.state["resources"]["spell_slot_1"] = json!(1);
    let saved = raised(&table, &saved, "warlock");
    assert_eq!(slots(&saved), [[1, 2, 0, 0, 0, 0, 0, 0, 0], [2, 2, 0, 0, 0, 0, 0, 0, 0]]);
    let mut short = of("cleric", &[("cleric", 3)]);
    short.state["resource_maxima"]["spell_slot_2"] = json!(0);
    short.state["resources"]["spell_slot_2"] = json!(0);
    let short = raised(&table, &short, "cleric");
    assert_eq!(slots(&short)[1], printed(WHOLE_CASTER, 5));
}

/// Text as words: lowercase, without apostrophes, every other mark a space.
fn words(text: &str) -> String {
    let text = text.replace(['\'', '’'], "").to_lowercase();
    let marks = |mark: char| !mark.is_alphanumeric();
    text.split(marks).filter(|word| !word.is_empty()).collect::<Vec<_>>().join(" ")
}

/// Everything the level changed that no row of `context` names, as `field: what`.
fn untold(before: &Character, after: &Character, context: &J) -> Vec<String> {
    let rows = context["changes"].as_array().expect("the level lists its changes");
    let text = |value: &J| value.as_str().map(str::to_owned).unwrap_or_default();
    let labels: Vec<(String, String)> =
        rows.iter().map(|row| (words(&text(&row["label"])), text(&row["value"]))).collect();
    let mut told: Vec<String> = ["new", "new_spells", "expertise"].map(|key| text(&context[key])).to_vec();
    told.extend(labels.iter().map(|(_, value)| value.clone()));
    let told = format!(" {} ", words(&told.join(" | ")));
    let labelled = |label: &str| labels.iter().any(|(held, _)| held == label);
    let mut missing = Vec::new();
    let both = [("sheet", &before.data, &after.data), ("state", &before.state, &after.state)];
    let fields = both.into_iter().flat_map(|(part, before, after)| {
        let keys = [before, after].into_iter().flat_map(|side| side.as_object().unwrap().keys());
        let keys: BTreeSet<&String> = keys.filter(|key| before.get(*key) != after.get(*key)).collect();
        keys.into_iter().map(move |key| (part, key, &before[key.as_str()], &after[key.as_str()]))
    });
    for (part, field, before, after) in fields {
        let mut need = |held: bool, what: &str| {
            if !held {
                missing.push(format!("{part} {field}: {what}"));
            }
        };
        match field.as_str() {
            // The card's own Level and Maximum HP rows, uses left, how each spell is cast, and the
            // record of levels taken.
            "level" | "max_hp" | "hp" | "resources" | "spellcasting_grants" | "advancements" => {}
            "classes" | "fighter_level" => need(labelled("class"), "Class"),
            "hit_dice_pools" => need(labelled("hit dice"), "Hit Dice"),
            "abilities" | "constitution_modifier" => need(labelled("abilities"), "Abilities"),
            "subclasses" => need(labelled("subclass"), "Subclass"),
            "saving_throw_modifiers" => need(labelled("saving throws"), "Saving throws"),
            "initiative_modifier" => need(labelled("initiative"), "Initiative"),
            "armor_untrained" => need(labelled("armor training"), "Armor training"),
            "armor_class" | "speed" | "climb_speed" | "swim_speed" => {
                let label = words(&field.replace('_', " "));
                need(labelled(&label), &label);
            }
            "resource_maxima" => {
                let counts = |value: &J| value.as_object().cloned().unwrap_or_default();
                let (before, after) = (counts(before), counts(after));
                for (id, count) in after.iter().filter(|(id, count)| before.get(*id) != Some(count)) {
                    let label = match (id.as_str(), id.strip_prefix("spell_slot_")) {
                        (_, Some(level)) => format!("level {level} spell slots"),
                        ("hit_die", _) => "hit dice".to_owned(),
                        _ => id.replace('_', " "),
                    };
                    let number = if count == 0 { "None".to_owned() } else { count.to_string() };
                    let shown = |value: &str| value.split(' ').next() == Some(number.as_str());
                    let named = labels.iter().any(|(held, value)| held.starts_with(&label) && shown(value));
                    // A maximum of none that was never written isn't a change.
                    let none = before.get(id).is_none() && count == 0;
                    need(named || none, &format!("{id} {count}"));
                }
            }
            "skill_proficiencies"
            | "tool_proficiencies"
            | "weapon_proficiencies"
            | "weapon_masteries"
            | "saving_throw_proficiencies"
            | "wizard_spellbook"
            | "fighting_styles"
            | "cleric_order"
            | "druid_order"
            | "origin_feats"
            | "class_options"
            | "expertise_skills"
            | "prepared_spells" => {
                let ids = |value: &J| -> BTreeSet<String> {
                    let listed = value.as_array().cloned().unwrap_or_else(|| vec![value.clone()]);
                    let id = |item: &J| item.as_str().or_else(|| item["id"].as_str()).map(str::to_owned);
                    listed.iter().filter_map(id).collect()
                };
                for id in ids(before).symmetric_difference(&ids(after)) {
                    let name = words(id.trim_start_matches("musical_instrument_"));
                    need(told.contains(&format!(" {name} ")), id);
                }
            }
            _ => need(false, &format!("a change no row is held to ({before} to {after})")),
        }
    }
    missing
}

/// The player presses one button on the strength of this list, so nothing a level does may be missing.
#[test]
fn a_level_lists_everything_it_changes() {
    let table = srd_lite_with_every_option();
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    let classes: Vec<String> = {
        let rows = listed("In a class the character has");
        rows.iter().map(|row| row[0].clone()).collect::<BTreeSet<_>>().into_iter().collect()
    };
    assert_eq!(classes.len(), 12);
    let mut wrong = Vec::new();
    let mut level = |character: &Character, class: &str, at: &str| {
        let earned = table.rules.earn(character, &table.campaign).expect("the level is earned");
        let picks = table.complete(&earned, &json!({"class": class}));
        let applied = table
            .rules
            .apply(Stage::Advancement, &earned, &picks, &table.campaign, "levels")
            .unwrap_or_else(|refusal| panic!("{at}: {picks}: {:#?}", refusal.findings));
        for change in untold(&earned, &applied.character, &applied.context) {
            wrong.push(format!("{at}: {change}\n    {}", applied.context));
        }
        applied.character
    };
    for class in &classes {
        let mut character = starting(&table, class, &json!({}));
        for number in 2..=20 {
            character = level(&character, class, &format!("{class} {number}"));
        }
        for second in classes.iter().filter(|second| *second != class) {
            level(&starting(&table, class, &able), second, &format!("{class} then {second}"));
        }
    }
    assert!(wrong.is_empty(), "{} changes have no row:\n{}", wrong.len(), wrong.join("\n"));
}

#[test]
fn a_level_brings_the_scores_and_saves_its_class_gives() {
    let table = srd_lite();
    let at = |class: &str, level: usize| {
        (1..level).fold(starting(&table, class, &json!({})), |held, _| raised(&table, &held, class))
    };
    // Body and Mind: Dexterity and Wisdom go up by 4, to 25 at most.
    let monk = at("monk", 19);
    let master = raised(&table, &monk, "monk");
    for ability in ["dexterity", "wisdom"] {
        let score = |character: &Character| character.data["abilities"][ability].as_i64().unwrap();
        assert_eq!(score(&master), (score(&monk) + 4).min(25), "{ability}");
    }
    assert_eq!(master.data["abilities"]["strength"], monk.data["abilities"]["strength"]);
    // Slippery Mind: Wisdom and Charisma saves, for a Rogue who took the level before too.
    let saves = |character: &Character| {
        let held: std::collections::BTreeSet<String> =
            serde_json::from_value(character.data["saving_throw_proficiencies"].clone()).unwrap();
        held.into_iter().collect::<Vec<_>>().join(" ")
    };
    let mut rogue = at("rogue", 14);
    assert_eq!(saves(&rogue), "dexterity intelligence");
    rogue = raised(&table, &rogue, "rogue");
    assert_eq!(saves(&rogue), "charisma dexterity intelligence wisdom");
    // The next level names no save twice.
    let next = raised(&table, &rogue, "rogue");
    assert_eq!(next.data["saving_throw_proficiencies"].as_array().map(Vec::len), Some(4));
    rogue.data["saving_throw_proficiencies"] = json!(["dexterity", "intelligence"]);
    assert_eq!(saves(&raised(&table, &rogue, "rogue")), "charisma dexterity intelligence wisdom");
}

/// The class levels whose pick nothing is recommended for yet: `(class, levels, choices)`. A row goes when the
/// class's recommended list names options for it. At level 10 the ready-made Bard and Cleric know every cantrip
/// the lists name, from the class or from Magic Initiate, so their last one is the player's.
const NOTHING_RECOMMENDED: [(&str, &[i64], &[&str]); 7] = [
    ("bard", &[10], &["spell_learning.bard_cantrips"]),
    ("cleric", &[10], &["spell_learning.cleric_cantrips"]),
    ("barbarian", &[1, 4, 10], &["choice.weapon_mastery"]),
    ("fighter", &[1, 4, 10, 16], &["choice.weapon_mastery"]),
    ("paladin", &[1], &["choice.weapon_mastery"]),
    ("ranger", &[1], &["choice.weapon_mastery"]),
    ("rogue", &[1], &["choice.weapon_mastery"]),
];

/// The choices level `level` of `class` leaves to the player.
fn left_to_the_player(class: &str, level: i64) -> Vec<&'static str> {
    let rows = NOTHING_RECOMMENDED.iter().filter(|row| row.0 == class && row.1.contains(&level));
    rows.flat_map(|row| row.2).copied().collect()
}

/// `character` one level higher in `class` on the recommended choices, and what is wrong with them.
/// What they leave open takes the first options on offer. Nothing the character had is given up for it.
fn recommended_level(
    table: &Table,
    character: &Character,
    class: &str,
    class_level: i64,
) -> (Character, Recommendation, Vec<String>) {
    let earned = table.rules.earn(character, &table.campaign).expect("the level is earned");
    let given = json!({"class": class});
    let level = table.rules.recommend(Stage::Advancement, &earned, &given, &table.campaign);
    let mut wrong = Vec::new();
    let mut say = |what: String| wrong.push(format!("{class} {class_level}: {what}"));
    let left = left_to_the_player(class, class_level);
    if level.card.missing != left {
        say(format!("leaves {:?} to the player, listed {left:?}", level.card.missing));
    }
    if level.card.offer.findings.iter().any(|finding| finding.code == "ruleset_recommended") {
        say(format!("{:?}", level.card.offer.findings));
    }
    // Both have to be ruled on by the Game Master, so the card doesn't call them recommended.
    for choice in &level.choices {
        let ruled =
            choice.options.iter().any(|name| ["Thaumaturgy", "Speak with Animals"].contains(&&**name));
        if ruled && !matches!(choice.from, AnswerFrom::LastResort | AnswerFrom::Only) {
            say(format!("{:?} are given as {:?}", choice.options, choice.from));
        }
    }
    let picks =
        if left.is_empty() { level.card.picks.clone() } else { table.complete(&earned, &level.card.picks) };
    let next = match table.rules.apply(Stage::Advancement, &earned, &picks, &table.campaign, "recommended") {
        Ok(applied) => applied.character,
        Err(refusal) => {
            say(format!("{picks}: {:#?}", refusal.findings));
            return (raised(table, character, class), level, wrong);
        }
    };
    let (before, after) = (held(character), held(&next));
    let lost: Vec<_> = before.difference(&after).collect();
    if !lost.is_empty() {
        say(format!("gives up {lost:?}"));
    }
    (next, level, wrong)
}

/// Every text in `value`.
fn texts(value: &J, found: &mut Vec<String>) {
    match value {
        J::String(text) => found.push(text.clone()),
        J::Array(items) => items.iter().for_each(|item| texts(item, found)),
        J::Object(fields) => fields.values().for_each(|field| texts(field, found)),
        _ => {}
    }
}

/// The spells, skills, feats and the rest that a sheet and its state list by id.
fn held(character: &Character) -> BTreeSet<(&'static str, String)> {
    const SHEET: [&str; 8] = [
        "spellcasting_grants",
        "wizard_spellbook",
        "skill_proficiencies",
        "saving_throw_proficiencies",
        "tool_proficiencies",
        "weapon_proficiencies",
        "origin_feats",
        "feats",
    ];
    let sheet = SHEET.map(|field| (field, &character.data[field]));
    let state = ["prepared_spells", "class_options"].map(|field| (field, &character.state[field]));
    let mut all = BTreeSet::new();
    for (field, value) in sheet.into_iter().chain(state) {
        let mut found = Vec::new();
        texts(value, &mut found);
        all.extend(found.into_iter().map(|text| (field, text)));
    }
    all
}

/// The texts a character's sheet or state lists under `fields`.
fn listed_under(character: &Character, fields: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    for field in fields {
        for part in [&character.data[field], &character.state[field]] {
            texts(part, &mut found);
        }
    }
    found
}

/// The recommended picks of `level` that `before` already has, or that something else gives at the level
/// that made `after`.
fn wasted(level: &Recommendation, before: &Character, after: &Character) -> Vec<String> {
    const HELD: [&str; 9] = [
        "spellcasting_grants",
        "skill_proficiencies",
        "tool_proficiencies",
        "weapon_proficiencies",
        "weapon_masteries",
        "languages",
        "origin_feats",
        "class_options",
        "prepared_spells",
    ];
    let mut wrong = Vec::new();
    for choice in &level.card.offer.choices {
        let key = choice.key();
        // A class goes on, points go up, an ability can be raised at each of these levels, and one may be used
        // for the spells of more than one source.
        if ["class", "hit_points", "feat", "increase"].contains(&&*choice.id) || key.ends_with("_ability") {
            continue;
        }
        // The last ones on a list are taken, not recommended.
        if level.choices.iter().any(|chosen| chosen.key == key && chosen.from == AnswerFrom::Only) {
            continue;
        }
        let mut fields = HELD.to_vec();
        if key.contains("expertise") || key == "choice.scholar" {
            fields = vec!["expertise_skills"];
        } else if key.starts_with("spellbook") {
            fields.push("wizard_spellbook");
        }
        let had = listed_under(before, &fields);
        let mut spells = Vec::new();
        for grant in after.data["spellcasting_grants"].as_array().into_iter().flatten() {
            spells.extend(grant["spells"].as_array().into_iter().flatten().filter_map(J::as_str));
        }
        let picked = match answer(&level.card.picks, choice) {
            Some(J::Array(ids)) => ids.iter().filter_map(J::as_str).collect(),
            Some(J::String(id)) => vec![id.as_str()],
            _ => Vec::new(),
        };
        for id in picked {
            if had.iter().any(|held| held == id) {
                wrong.push(format!("{key}: {id} is there already"));
            } else if spells.iter().filter(|spell| **spell == id).count() > 1 {
                wrong.push(format!("{key}: {id} comes with the level anyway"));
            }
        }
    }
    wrong
}

/// A recommended pick always gives something: never what the character has, or gets at that level from the
/// class, the subclass, the species, the background or a feat. Every class and subclass from level 2 to 5,
/// for the ready-made character, for each lineage that brings spells, and for one whose earlier picks are
/// the first ones the class recommends.
#[test]
fn a_recommended_pick_is_never_something_the_character_gets_anyway() {
    let table = srd_lite();
    let rules = std::fs::read_to_string(repository("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let rules = sylvia_base::yaml::safe_load(&rules).unwrap().to_json().unwrap();
    let definitions = &rules["definitions"];
    let lineages: Vec<(&String, &J)> = definitions["spell_grants"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(_, grant)| grant["class_id"] == "" && grant["feat"] == "")
        .collect();
    assert_eq!(lineages.len(), 8);
    let (mut wrong, mut subclasses, mut levels) = (Vec::new(), BTreeSet::new(), 0);
    for (class, built) in definitions["srd_advancement_subclasses"].as_object().unwrap() {
        let ready = starting(&table, class, &json!({}));
        let mut parties = vec![("ready-made".to_owned(), ready.clone())];
        for (lineage, grant) in &lineages {
            let mut born = ready.clone();
            let species = lineage.split('_').next().unwrap();
            let names = definitions["srd_species_ids"].as_object().unwrap();
            let name = names.iter().find(|(_, id)| *id == species).expect("a species the rules name").0;
            born.data["species"] = json!(name);
            let first = grant["fixed"].as_object().unwrap().iter().filter(|(_, level)| **level == 1);
            let mut spells: Vec<J> = first.map(|(spell, _)| json!(spell)).collect();
            // The high elves choose their cantrip.
            if let Some(list) = grant["lists"].get(0).and_then(J::as_str) {
                spells.extend(
                    definitions["srd_advancement_spell_lists"][list][0].as_array().unwrap().last().cloned(),
                );
            }
            let grants = born.data["spellcasting_grants"].as_array().cloned().unwrap_or_default();
            born.data["spellcasting_grants"] =
                [grants, vec![json!({"source": lineage, "ability": "charisma", "spells": spells})]]
                    .concat()
                    .into();
            parties.push(((*lineage).clone(), born));
        }
        let advised = &definitions["srd_recommended_choices"][class]["choices"];
        let skills = ["multiclass_skill", "primal_knowledge", "expertise"];
        if let Some(best) = skills.iter().find_map(|list| advised[list].as_array()) {
            let mut skilled = ready.clone();
            skilled.data["skill_proficiencies"] = best[..6].to_vec().into();
            parties.push(("skilled".to_owned(), skilled));
        }
        for subclass in built.as_array().unwrap() {
            let subclass = subclass["id"].as_str().unwrap();
            subclasses.insert(subclass);
            for (who, start) in &parties {
                let mut character = start.clone();
                for level in 2..=5 {
                    let earned = table.rules.earn(&character, &table.campaign).expect("the level is earned");
                    let mut given = json!({"class": class});
                    if level == 3 {
                        given["subclass"] = json!(subclass);
                    }
                    let advice = table.rules.recommend(Stage::Advancement, &earned, &given, &table.campaign);
                    let picks = table.complete(&earned, &advice.card.picks);
                    let taken = table.rules.apply(
                        Stage::Advancement,
                        &earned,
                        &picks,
                        &table.campaign,
                        "recommended",
                    );
                    let taken = taken
                        .unwrap_or_else(|refusal| {
                            panic!("{who} {class} {level}: {picks}: {:#?}", refusal.findings)
                        })
                        .character;
                    let faults = wasted(&advice, &earned, &taken);
                    wrong.extend(faults.iter().map(|fault| format!("{who} {subclass} {level}: {fault}")));
                    character = taken;
                    levels += 1;
                }
            }
        }
    }
    eprintln!("{levels} levels of {} subclasses", subclasses.len());
    assert!(subclasses.len() >= 12, "{subclasses:?}");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every level of every class can be taken on the recommended choices alone, but for the ones listed.
#[test]
fn every_class_reaches_level_20_on_the_recommended_choices() {
    let table = srd_lite();
    let rows = listed("In a class the character has");
    let classes: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(classes.len(), 12);
    let mut wrong = Vec::new();
    for class in classes {
        let mut character = starting(&table, class, &json!({}));
        for level in 2..=20 {
            let (next, _, faults) = recommended_level(&table, &character, class, level);
            wrong.extend(faults);
            character = next;
        }
        assert!(character.data["subclasses"][class].is_string(), "{class} has a subclass");
    }
    // The number is 0 in the end. The levels listed are exactly the ones with an open pick: this test holds 2 to
    // 20 to it, the next one the entries.
    let open: BTreeSet<_> =
        NOTHING_RECOMMENDED.iter().flat_map(|row| row.1.iter().map(|level| (row.0, *level))).collect();
    let entries = open.iter().filter(|(_, level)| *level == 1).count();
    eprintln!(
        "{} of 240 level-ups leave a pick to the player: {} levels of a class, {entries} entries into a second \
         class\n{open:?}",
        open.len(),
        open.len() - entries
    );
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The built subclasses by class.
fn subclasses() -> Vec<(String, String)> {
    let built = &runtime_of(SRD_LITE)["definitions"]["srd_advancement_subclasses"];
    let mut found = Vec::new();
    for (class, rows) in built.as_object().expect("subclasses by class") {
        let rows = rows.as_array().expect("a list of subclasses").iter();
        found.extend(rows.map(|row| (class.clone(), row["id"].as_str().expect("an id").to_owned())));
    }
    found
}

/// No level is refused on the picks at the other end of every list, with a spell replaced wherever the level
/// allows it: every built subclass of every class from level 2 to 20.
#[test]
fn every_subclass_reaches_level_20_on_the_last_choices() {
    let table = srd_lite();
    let built = subclasses();
    assert_eq!(built.iter().map(|(class, _)| class).collect::<BTreeSet<_>>().len(), 12);
    let mut wrong = Vec::new();
    for (class, subclass) in &built {
        let mut character = starting(&table, class, &json!({}));
        for level in 2..=20 {
            let earned = due(&table, &character);
            let mut given = json!({"class": class});
            if level == 3 {
                given["subclass"] = json!(subclass);
            }
            let picks = table.complete_with(&earned, &given, last);
            match table.rules.apply(Stage::Advancement, &earned, &picks, &table.campaign, "last") {
                Ok(applied) => character = applied.character,
                Err(refusal) => {
                    wrong.push(format!("{subclass} {level}: {picks}: {:#?}", refusal.findings));
                    break;
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A level that gives more spells than the lists have left asks for the ones there are, and the places left over
/// are asked for at the class's next level.
#[test]
fn a_level_with_too_few_spells_left_asks_for_those_and_owes_the_rest() {
    let table = srd_lite();
    // Level 4 brings a Ranger's fifth spell, and Hunter's Mark, which the class always gives, leaves four.
    let mut ranger = starting(&table, "ranger", &json!({}));
    for _ in 2..=3 {
        ranger = raised(&table, &ranger, "ranger");
    }
    assert_eq!(leveled(&ranger, "ranger").len(), 4);
    let fourth = due(&table, &ranger);
    let asked = new_spells(&table, &fourth, &json!({"class": "ranger"}), "ranger_spells");
    assert_eq!((asked.asks, asked.count), (Some(1), Some((0, 0))));
    let ranger = takes(&table, &fourth, &json!({"class": "ranger"}));
    assert_eq!(leveled(&ranger, "ranger").len(), 4);
    let fifth = due(&table, &ranger);
    let asked = new_spells(&table, &fifth, &json!({"class": "ranger"}), "ranger_spells");
    assert_eq!((asked.asks, asked.count), (None, Some((2, 2))));
    assert_eq!(leveled(&takes(&table, &fifth, &json!({"class": "ranger"})), "ranger").len(), 6);

    // The Oath of Devotion gives three of the six level 1 spells: a Paladin of level 3 has the other three.
    let paladin = raised(&table, &starting(&table, "paladin", &json!({})), "paladin");
    let third = due(&table, &paladin);
    let devotion = json!({"class": "paladin", "subclass": "oath_of_devotion"});
    let asked = new_spells(&table, &third, &devotion, "paladin_spells");
    let (gives, left) = (asked.asks.expect("fewer are left than the level gives"), asked.count.unwrap().0);
    assert!(gives > left, "{gives} {left}");
    let taken = takes(&table, &third, &devotion);
    let own = leveled(&taken, "paladin");
    assert_eq!(own.len(), 3, "{own:?}");
    // One left out while there is one to take is still sent back.
    if left > 0 {
        let mut fewer = table.complete(&third, &devotion);
        fewer["spell_learning"]["paladin_spells"].as_array_mut().unwrap().pop();
        let refusal = table.rules.apply(Stage::Advancement, &third, &fewer, &table.campaign, "spells");
        let codes: Vec<_> = refusal.expect_err("one is missing").findings.iter().map(|f| f.code).collect();
        assert_eq!(codes, ["count_wrong"]);
    }
}

/// An Evoker whose book has nearly every Evocation spell already takes the ones that are left.
#[test]
fn an_evoker_short_of_evocations_takes_those_that_are_left() {
    let table = srd_lite();
    let mut wizard = raised(&table, &starting(&table, "wizard", &json!({})), "wizard");
    let book = wizard.data["wizard_spellbook"].as_array_mut().expect("a Wizard has a spellbook");
    for spell in ["burning_hands", "chromatic_orb", "magic_missile", "thunderwave"] {
        if !book.contains(&json!(spell)) {
            book.push(json!(spell));
        }
    }
    let third = due(&table, &wizard);
    let given = json!({"class": "wizard", "subclass": "evoker", "spellbook": ["acid_arrow", "shatter"]});
    let offer = table.rules.offer(Stage::Advancement, &third, &given, &table.campaign);
    let bonus = offer.choices.iter().find(|choice| choice.id == "spellbook_bonus").expect("Evocation Savant");
    assert_eq!((bonus.asks, bonus.count), (Some(2), Some((1, 1))));
    let taken = takes(&table, &third, &given);
    let before = third.data["wizard_spellbook"].as_array().unwrap().len();
    assert_eq!(taken.data["wizard_spellbook"].as_array().unwrap().len(), before + 3);
}

/// A Fighter raises an ability at seven levels. To level 20 each of them has a recommendation with something in
/// it, also for one whose Strength, Dexterity and Constitution are at 20 from the start.
#[test]
fn a_fighter_never_gets_an_empty_recommendation() {
    let table = srd_lite();
    for scores in [
        json!({}),
        json!({"abilities": {"strength": 20, "dexterity": 20, "constitution": 20, "intelligence": 8,
                             "wisdom": 10, "charisma": 8}}),
    ] {
        let mut character = starting(&table, "fighter", &scores);
        let mut raises = 0;
        for level in 2..=20 {
            let earned = table.rules.earn(&character, &table.campaign).expect("the level is earned");
            let card = table.rules.recommend(Stage::Advancement, &earned, &json!({}), &table.campaign).card;
            let recommended: Vec<_> = card
                .offer
                .choices
                .iter()
                .filter(|choice| ["feat", "increase"].contains(&&*choice.id))
                .collect();
            for choice in recommended {
                let answer = &card.picks[&choice.id];
                let empty = [J::Null, json!({})].contains(answer);
                assert!(!empty, "{level}: {} in {}", choice.label, card.picks);
                raises += i32::from(choice.id == "increase");
            }
            character = recommended_level(&table, &character, "fighter", level).0;
        }
        assert_eq!(raises, 7);
    }
}

/// The recommendation goes on in the class the character started in, and the card names that class: a
/// Fighter with a level of Wizard is offered Fighter 2.
#[test]
fn a_character_with_two_classes_goes_on_in_the_first() {
    let table = srd_lite();
    let able = json!({"abilities": {"strength": 15, "dexterity": 13, "constitution": 13, "intelligence": 14,
                                    "wisdom": 10, "charisma": 8}});
    let (character, _, faults) = recommended_level(&table, &starting(&table, "fighter", &able), "wizard", 1);
    assert!(faults.is_empty(), "{faults:?}");
    let earned = table.rules.earn(&character, &table.campaign).expect("the level is earned");
    let level = table.rules.recommend(Stage::Advancement, &earned, &json!({}), &table.campaign);
    let class = level.choices.iter().find(|choice| choice.key == "class").expect("the class is shown");
    assert_eq!((&*class.label, &*class.options), ("Class", ["Fighter 2".to_owned()].as_slice()));
}

/// So can a second class, and the level after it.
#[test]
fn every_second_class_is_entered_on_the_recommended_choices() {
    let table = srd_lite();
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    let rows = listed("In a class new to the character");
    let entered: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).chain(["monk"]).collect();
    assert_eq!(entered.len(), 12);
    let mut wrong = Vec::new();
    for class in entered {
        let from = if class == "monk" { "fighter" } else { "monk" };
        let first = starting(&table, from, &able);
        let (second, _, faults) = recommended_level(&table, &first, class, 1);
        wrong.extend(faults);
        wrong.extend(recommended_level(&table, &second, class, 2).2);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every id on a recommended list is an option of its class.
#[test]
fn the_recommended_lists_name_options_the_rules_have() {
    let rules = runtime_of(SRD_LITE);
    let tables = &rules["definitions"];
    fn ids(value: &J, found: &mut BTreeSet<String>) {
        match value {
            J::Object(fields) => {
                found.extend(fields.get("id").and_then(J::as_str).map(str::to_owned));
                fields.values().for_each(|value| ids(value, found));
            }
            J::Array(items) => items.iter().for_each(|item| ids(item, found)),
            _ => {}
        }
    }
    let mut options = BTreeSet::from(
        ["skilled", "magic_initiate", "alert"].map(|feat| format!("lessons_of_the_first_ones_{feat}")),
    );
    for table in ["option_sets", "class_levels", "multiclass_entry", "subclasses", "feats"] {
        ids(&tables[format!("srd_advancement_{table}")], &mut options);
    }
    let abilities = tables["srd_advancement_ability_names"].as_object().expect("the abilities");
    let mut wrong = Vec::new();
    for (class, row) in tables["srd_recommended_choices"].as_object().expect("the lists") {
        let lists = &row["choices"];
        let on = |list: &str| sorted_spells(&tables["srd_advancement_spell_lists"][list]);
        // At level 10 a Bard learns from three other classes too.
        let taught = &tables["srd_advancement_extra_spell_lists"][class]["lists"];
        let taught = taught.as_array().cloned().unwrap_or_else(|| vec![json!(class)]);
        let spells: BTreeSet<String> = taught.iter().flat_map(|list| on(list.as_str().unwrap())).collect();
        let feats: BTreeSet<String> = lists["spell_list"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|list| on(list.as_str().unwrap()))
            .collect();
        for (choice, listed) in lists.as_object().expect("lists by choice") {
            let listed: Vec<&str> = listed.as_array().unwrap().iter().filter_map(J::as_str).collect();
            let known = |id: &&&str| match choice.as_str() {
                "spells" | "spells_left" => spells.contains(**id),
                "magic_initiate" => feats.contains(**id),
                "increase" | "increase_by_dexterity" => abilities.contains_key(**id),
                _ => options.contains(**id),
            };
            wrong.extend(listed.iter().filter(|id| !known(id)).map(|id| format!("{class}.{choice}: {id}")));
            let once: BTreeSet<_> = listed.iter().collect();
            assert_eq!(once.len(), listed.len(), "{class}.{choice} names one twice");
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The spells of a class's list, whatever levels it is split by.
fn sorted_spells(levels: &J) -> Vec<String> {
    let levels = levels.as_array().into_iter().flatten();
    levels
        .flat_map(|spells| spells.as_array().into_iter().flatten())
        .filter_map(J::as_str)
        .map(str::to_owned)
        .collect()
}

/// The options `character` holds of `set`: in its list of class options, and in the sheet field the
/// set names instead.
fn kept(character: &Character, class: &str, set: &J) -> [Vec<J>; 2] {
    let listed = character.state["class_options"].as_array().into_iter().flatten();
    let listed = listed.filter(|row| row["class_id"] == class && row["set"] == set["id"]);
    let field = character.data.get(set["sheet_field"].as_str().expect("a field, or no name"));
    [listed.map(|row| row["id"].clone()).collect(), field.into_iter().cloned().collect()]
}

/// A choice a class level asks for good is kept once: in the class options, or in the sheet's own
/// field where the set names one. A character saved before that list existed has it from its recorded
/// levels. When neither says it, the next level asks for it as something the character has.
#[test]
fn a_lasting_level_choice_is_kept_once_and_asked_for_when_it_is_missing() {
    let table = srd_lite_with_every_option();
    let sets = runtime_of(SRD_LITE)["definitions"]["srd_class_option_sets"].clone();
    let mut checked = 0;
    for (class, sets) in sets.as_object().expect("sets by class") {
        let sets: Vec<&J> = sets.as_array().expect("a class's sets").iter().collect();
        let sets: Vec<&J> = sets.into_iter().filter(|set| set["kind"] == "level_choice").collect();
        if sets.is_empty() {
            continue;
        }
        let mut character = table.starter(class, &json!({}));
        for _ in 2..=19 {
            character = raised(&table, &character, class);
        }
        let asked = |character: &Character| {
            let (_, taken, picks) = next_level(&table, character, &json!({"class": class}));
            (taken, picks["option_recorded"].clone())
        };
        let mut older = character.clone();
        older.state.as_object_mut().expect("the state is an object").remove("class_options");
        let (older, asked_older) = asked(&older);
        let mut bare = character.clone();
        bare.state.as_object_mut().expect("the state is an object").remove("class_options");
        let sheet = bare.data.as_object_mut().expect("the sheet is an object");
        sheet.remove("advancements");
        for set in &sets {
            sheet.remove(set["sheet_field"].as_str().expect("a field, or no name"));
        }
        let (_, asked_bare) = asked(&bare);
        for set in &sets {
            checked += 1;
            let (id, on_sheet) = (set["id"].as_str().expect("an id"), set["sheet_field"] != "");
            let has = kept(&character, class, set);
            let counts = has.each_ref().map(Vec::len);
            assert_eq!(counts, if on_sheet { [0, 1] } else { [1, 0] }, "{class} {id}");
            assert_eq!(kept(&older, class, set), has, "{class} {id}, from the recorded levels");
            assert!(asked_older[id].is_null(), "{class}: asked for {id} again");
            assert!(asked_bare[id].is_array(), "{class}: never asked for the missing {id}");
            let mut given = json!({"class": class});
            given["option_recorded"][id] = json!(has.concat());
            let (_, told, _) = next_level(&table, &bare, &given);
            assert_eq!(kept(&told, class, set), has, "{class} {id}, told at the next level");
        }
    }
    assert_eq!(checked, 7);
}

/// The ids on one list of `srd_built_options`.
fn built(definitions: &J, list: &str) -> BTreeSet<String> {
    let ids = definitions[BUILT][list].as_array().unwrap_or_else(|| panic!("{list} isn't in {BUILT}"));
    ids.iter().map(|id| id.as_str().expect("an id").to_owned()).collect()
}

/// The options of the rules' lists that no rule carries out, by the choice that would offer them.
fn unbuilt(definitions: &J) -> BTreeMap<String, BTreeSet<String>> {
    let mut hidden = BTreeMap::new();
    let whole = built(definitions, "class_option_sets");
    let ids = |rows: &J| -> BTreeSet<String> {
        rows.as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
    };
    for set in
        definitions["srd_class_option_sets"].as_object().unwrap().values().flat_map(J::as_array).flatten()
    {
        let (id, list) = (set["id"].as_str().unwrap(), set["option_set"].as_str().unwrap());
        if list.is_empty() {
            if !whole.contains(id) {
                hidden.insert(id.to_owned(), BTreeSet::from(["*".to_owned()]));
            }
        } else {
            let all = ids(&definitions["srd_advancement_option_sets"][list]);
            hidden.insert(id.to_owned(), &all - &built(definitions, list));
        }
    }
    let properties = built(definitions, "weapon_mastery");
    let weapons = ids(&definitions["srd_advancement_option_sets"]["weapons"]);
    let works =
        |weapon: &String| properties.contains(definitions["weapons"][weapon]["mastery"].as_str().unwrap());
    hidden.insert("weapon_mastery".into(), weapons.into_iter().filter(|weapon| !works(weapon)).collect());
    hidden.insert("feat".into(), &ids(&definitions["srd_advancement_feats"]) - &built(definitions, "feats"));
    hidden
}

/// No card offers an option that would do nothing: at every level of every class, and in every second
/// class. A level asks for no more than the options that work, and can always be taken.
#[test]
fn a_level_offers_only_options_the_rules_carry_out() {
    let table = srd_lite();
    let hidden = unbuilt(&runtime_of(SRD_LITE)["definitions"]);
    let mut wrong = BTreeSet::new();
    let mut look = |class: &str, offer: &Offer| {
        // What may be replaced is what the character has.
        for choice in offer.choices.iter().filter(|choice| choice.id != "option_replacement") {
            let set = choice.row.as_ref().unwrap_or(&choice.id);
            let Some(hidden) = hidden.get(set) else { continue };
            // An option taken with a cantrip or a feat is offered as `<option>_<cantrip>`.
            let is = |id: &str, option: &str| id == option || id.starts_with(&format!("{option}_"));
            for option in &choice.options {
                if hidden.contains("*") || hidden.iter().any(|unbuilt| is(&option.id, unbuilt)) {
                    wrong.insert(format!("{class}: {} offers {}", choice.key(), option.id));
                }
            }
        }
    };
    every_offer(&table, &mut look);
    assert!(wrong.is_empty(), "{}", Vec::from_iter(wrong).join("\n"));
}

/// Look at every card: each level of each class with the choices its picks open, what is still open
/// after it, and each class taken as a second one.
fn every_offer(table: &Table, look: &mut dyn FnMut(&str, &Offer)) {
    let rows = listed("In a class the character has");
    let classes: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    for class in classes {
        let mut character = starting(table, class, &able);
        for _ in 2..=20 {
            let (earned, next, picks) = next_level(table, &character, &json!({"class": class}));
            look(class, &table.rules.offer(Stage::Advancement, &earned, &picks, &table.campaign));
            look(class, &table.rules.offer(Stage::BetweenLevels, &next, &json!({}), &table.campaign));
            character = next;
        }
        let from = if class == "monk" { "fighter" } else { "monk" };
        let (earned, _, picks) = next_level(table, &starting(table, from, &able), &json!({"class": class}));
        look(class, &table.rules.offer(Stage::Advancement, &earned, &picks, &table.campaign));
    }
}

/// Every option a card offers says in a line what it does. Classes, skills, tools, languages and
/// ability scores are names a player knows; the page adds a spell's line, from the Character panel's.
#[test]
fn every_option_a_level_offers_says_what_it_does() {
    let table = srd_lite();
    let definitions = &runtime_of(SRD_LITE)["definitions"];
    let record = read_json("rulesets/srd-lite/package-record.json");
    let panel = record["ui_surfaces"].as_array().unwrap().iter().find(|panel| panel["id"] == "dnd-character");
    let spells = &panel.unwrap()["source"]["fields"]["spell_summaries"]["value"];
    let named: BTreeSet<&str> = ["skills_and_tools", "skills", "languages"]
        .iter()
        .flat_map(|set| definitions["srd_advancement_option_sets"][set].as_array().unwrap())
        .map(|option| option["id"].as_str().unwrap())
        .chain(definitions["srd_advancement_abilities"].as_array().unwrap().iter().filter_map(J::as_str))
        .collect();
    let (mut silent, mut said) = (BTreeSet::new(), BTreeSet::new());
    every_offer(&table, &mut |class, offer| {
        for choice in offer.choices.iter().filter(|choice| choice.id != "class") {
            for option in &choice.options {
                match option.detail.as_deref() {
                    Some(line) if !line.trim().is_empty() => {
                        said.insert(choice.id.clone());
                    }
                    _ if named.contains(&*option.id) || spells[&*option.id].is_string() => {}
                    _ => {
                        silent.insert(format!(
                            "{class}: {} offers {} without a line",
                            choice.key(),
                            option.id
                        ));
                    }
                }
            }
        }
    });
    assert!(silent.is_empty(), "{}", Vec::from_iter(silent).join("\n"));
    for choice in ["subclass", "fighting_style", "feat", "choice", "option_learning", "style_replacement"] {
        assert!(said.contains(choice), "no {choice} was looked at: {said:?}");
    }
}

/// A line that promises spells names the ones the rules give: all of a lineage's, and a land's or a
/// subclass's first ones.
#[test]
fn a_line_names_the_spells_the_option_gives() {
    let definitions = &runtime_of(SRD_LITE)["definitions"];
    // A weapon on a class's list says the line of its own mastery.
    for list in definitions["srd_class_weapon_masteries"].as_object().unwrap().values() {
        for weapon in definitions["srd_advancement_option_sets"][list.as_str().unwrap()].as_array().unwrap() {
            let mastery = &definitions["weapons"][weapon["id"].as_str().unwrap()]["mastery"];
            assert!(mastery.is_string() && weapon["mastery"] == *mastery, "{weapon}");
        }
    }
    let subclass = |class: &str, id: &str| {
        let rows = definitions["srd_advancement_subclasses"][class].as_array().unwrap();
        rows.iter().find(|row| row["id"] == id).expect("the subclass").clone()
    };
    let mut lines: Vec<(String, i64, String)> = Vec::new();
    let text = |value: &J| value.as_str().expect("a line").to_owned();
    for (lineage, line) in definitions["srd_lineage_notes"].as_object().unwrap() {
        lines.push((lineage.clone(), 20, text(line)));
    }
    for land in subclass("druid", "circle_of_land")["choices"][0]["options"].as_array().unwrap() {
        lines.push((format!("land_{}", land["id"].as_str().unwrap()), 3, text(&land["note"])));
    }
    lines.push(("life_domain".into(), 3, text(&subclass("cleric", "life_domain")["note"])));
    lines.push(("fiend_spells".into(), 3, text(&subclass("warlock", "fiend_patron")["note"])));
    let offered: BTreeSet<&str> = definitions["srd_species_lineages"]
        .as_object()
        .unwrap()
        .values()
        .flat_map(|lineages| lineages.as_array().unwrap().iter().filter_map(J::as_str))
        .collect();
    assert!(offered.iter().all(|lineage| lines.iter().any(|(id, _, _)| id == lineage)), "{offered:?}");
    for (source, level, line) in &lines {
        for (spell, from) in definitions["spell_grants"][source]["fixed"].as_object().expect("the spells") {
            let name = definitions["srd_lite_spell_display_names"][spell].as_str().expect("its name");
            if from.as_i64().unwrap() <= *level {
                assert!(line.contains(name), "{source} gives {name}, and its line doesn't say so: {line}");
            }
        }
    }
}

/// A pick a level couldn't offer isn't lost: the version that builds the option asks for it on the
/// "Choices to make" card, as many as the printed levels gave.
#[test]
fn a_pick_no_option_was_there_for_is_asked_once_one_is_built() {
    let (now, later) = (srd_lite(), srd_lite_with_every_option());
    for (class, set, known) in [("sorcerer", "metamagic", 4), ("warlock", "eldritch_invocations", 7)] {
        let mut character = starting(&now, class, &json!({}));
        for _ in 2..=10 {
            character = raised(&now, &character, class);
        }
        let held = character.state["class_options"].as_array().expect("the options").iter();
        let held = held.filter(|row| row["set"] == set).count() as i64;
        let offer = later.rules.offer(Stage::BetweenLevels, &character, &json!({}), &later.campaign);
        let asked = offer.choices.iter().find(|choice| choice.key() == format!("class_options.{set}"));
        let asked = asked.map_or(0, |choice| choice.count.expect("a count").1);
        assert_eq!(held + asked, known, "{class}: {held} known and {asked} asked");
    }
}

/// So are weapon masteries a level brought before enough of them worked, and the ones picked go on the sheet.
#[test]
fn a_weapon_mastery_missed_on_a_level_is_asked_later() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let now = with_built(&vectors[0], |built| built["weapon_mastery"] = json!([]));
    let later = srd_lite();
    let listed =
        |character: &Character| character.data["weapon_masteries"].as_array().map_or(0, Vec::len) as i64;
    for (class, level, known) in [("fighter", 10, 5), ("barbarian", 4, 3), ("rogue", 2, 2)] {
        let mut character = starting(&now, class, &json!({"weapon_masteries": []}));
        for _ in 2..=level {
            character = raised(&now, &character, class);
        }
        assert_eq!(listed(&character), 0, "{class}: a mastery without a rule was taken");
        let asked = |table: &Table, character: &Character| {
            let offer = table.rules.offer(Stage::BetweenLevels, character, &json!({}), &table.campaign);
            offer.choices.into_iter().find(|choice| choice.key() == "class_options.weapon_mastery")
        };
        assert!(asked(&now, &character).is_none(), "{class}: asked for a mastery without a rule");
        let choice = asked(&later, &character).expect("the masteries are asked");
        assert_eq!(choice.count, Some((0, known)), "{class}");
        let picks: Vec<&str> = choice.options.iter().map(|option| &*option.id).take(known as usize).collect();
        let picks = json!({"class_options": {"weapon_mastery": picks}});
        let applied =
            later.rules.apply(Stage::BetweenLevels, &character, &picks, &later.campaign, "masteries");
        let applied = applied.unwrap_or_else(|refusal| panic!("{class}: {:#?}", refusal.findings)).character;
        assert_eq!(applied.data["weapon_masteries"], picks["class_options"]["weapon_mastery"], "{class}");
        assert!(asked(&later, &applied).is_none(), "{class}: asked again");
    }
}

/// The list of options that work names only options there are, brings along what each of them needs, and
/// holds every recommended one. Every set a class picks from has its list.
#[test]
fn the_list_of_working_options_is_whole() {
    let definitions = &runtime_of(SRD_LITE)["definitions"];
    let hidden = unbuilt(definitions);
    let ids = |rows: &J| -> BTreeSet<String> {
        rows.as_array().unwrap().iter().map(|row| row["id"].as_str().unwrap().to_owned()).collect()
    };
    let mut wrong = Vec::new();
    for (list, rows) in definitions[BUILT].as_object().expect("lists by name") {
        let named: Vec<&str> = rows.as_array().expect("a list").iter().filter_map(J::as_str).collect();
        let there: BTreeSet<String> = match list.as_str() {
            "class_option_sets" => {
                let sets =
                    definitions["srd_class_option_sets"].as_object().unwrap().values().flat_map(J::as_array);
                sets.flatten().map(|set| set["id"].as_str().unwrap().to_owned()).collect()
            }
            "weapon_mastery" => {
                let weapons = definitions["weapons"].as_object().unwrap().values();
                weapons.filter_map(|weapon| weapon["mastery"].as_str()).map(str::to_owned).collect()
            }
            "feats" => ids(&definitions["srd_advancement_feats"]),
            set => ids(&definitions["srd_advancement_option_sets"][set]),
        };
        assert_eq!(named.iter().collect::<BTreeSet<_>>().len(), named.len(), "{list} names one twice");
        for id in &named {
            if !there.contains(*id) {
                wrong.push(format!("{list}: there is no {id}"));
            }
            if let Some(need) = definitions["srd_class_option_needs"][id].as_str() {
                if !named.contains(&need) {
                    wrong.push(format!("{list}: {id} needs {need}, which isn't built"));
                }
            }
        }
    }
    for (class, row) in definitions["srd_recommended_choices"].as_object().expect("lists by class") {
        for (choice, listed) in row["choices"].as_object().expect("lists by choice") {
            let Some(hidden) = hidden.get(choice) else { continue };
            let listed = listed.as_array().unwrap().iter().filter_map(J::as_str);
            wrong.extend(
                listed.filter(|id| hidden.contains(*id)).map(|id| format!("{class}: {id} is recommended")),
            );
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const CANTRIPS: [&str; 18] = [
    "acid_splash",
    "eldritch_blast",
    "fire_bolt",
    "guidance",
    "light",
    "mage_hand",
    "mending",
    "poison_spray",
    "ray_of_frost",
    "sacred_flame",
    "shillelagh",
    "shocking_grasp",
    "spare_the_dying",
    "thaumaturgy",
    "true_strike",
    "vicious_mockery",
    "chill_touch",
    "starry_wisp",
];

/// The spells above cantrips one source gives on a sheet, in order.
fn leveled(character: &Character, source: &str) -> Vec<String> {
    let grants = character.data["spellcasting_grants"].as_array().expect("a caster has grants");
    let grant = grants.iter().find(|grant| grant["source"] == source);
    let grant = grant.unwrap_or_else(|| panic!("no {source} in {grants:?}"));
    let mut spells: Vec<String> = serde_json::from_value(grant["spells"].clone()).unwrap();
    spells.retain(|spell| !CANTRIPS.contains(&spell.as_str()));
    spells
}

/// The question for the class's new spells, once `picks` are taken.
fn new_spells(table: &Table, character: &Character, picks: &J, row: &str) -> OfferedChoice {
    let offer = table.rules.offer(Stage::Advancement, character, picks, &table.campaign);
    let found = offer.choices.iter().find(|choice| choice.row.as_deref() == Some(row));
    found.unwrap_or_else(|| panic!("{row} isn't asked: {:#?}", offer.choices)).clone()
}

/// Why `spell` can't be picked, or nothing where it can.
fn closed(choice: &OfferedChoice, spell: &str) -> Option<String> {
    let option = choice.options.iter().find(|option| option.id == spell);
    let option = option.unwrap_or_else(|| panic!("{spell} isn't listed"));
    assert_eq!(option.available, option.reason.is_none(), "{spell}");
    option.reason.clone()
}

/// `character` due its next level.
fn due(table: &Table, character: &Character) -> Character {
    table.rules.earn(character, &table.campaign).expect("the level is earned")
}

fn takes(table: &Table, character: &Character, given: &J) -> Character {
    let picks = table.complete(character, given);
    let applied = table.rules.apply(Stage::Advancement, character, &picks, &table.campaign, "spells");
    applied.unwrap_or_else(|refusal| panic!("{given}: {:#?}", refusal.findings)).character
}

/// A spell the subclass always gives doesn't count as one of the class's own: the level asks for
/// another in its place, and the subclass's spells aren't offered as picks.
#[test]
fn a_spell_the_subclass_always_gives_uses_no_place() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let table = Table::new(&vectors[0]);

    // The Cleric has Bless and Cure Wounds from level 1. Level 3 brings one spell, and the Life
    // Domain, which gives both, frees two places.
    let cleric = due(&table, &raised(&table, &table.starter("cleric", &json!({})), "cleric"));
    let life = json!({"class": "cleric", "subclass": "life_domain"});
    let before = new_spells(&table, &cleric, &json!({"class": "cleric"}), "cleric_spells");
    assert_eq!(before.count, Some((1, 1)));
    assert_eq!(closed(&before, "aid"), None);
    let asked = new_spells(&table, &cleric, &life, "cleric_spells");
    assert_eq!(asked.count, Some((3, 3)));
    assert_eq!(closed(&asked, "aid").as_deref(), Some("Aid comes with Life Domain."));
    assert_eq!(closed(&asked, "hold_person"), None);
    let mut given = life.clone();
    given["spell_learning"] =
        json!({"cleric_spells": ["hold_person", "blindness_deafness", "inflict_wounds"]});
    let healer = takes(&table, &cleric, &given);
    let own = leveled(&healer, "cleric");
    assert_eq!(own.len(), 6, "{own:?}");
    assert!(own.iter().all(|spell| !["bless", "cure_wounds"].contains(&spell.as_str())), "{own:?}");
    assert_eq!(
        sorted(&json!(leveled(&healer, "life_domain"))),
        sorted(&json!(["aid", "bless", "cure_wounds", "lesser_restoration"]))
    );
    // A spell that comes for free is sent back, and nothing about the character changes.
    given["spell_learning"] = json!({"cleric_spells": ["hold_person", "blindness_deafness", "aid"]});
    let mut free = table.complete(&cleric, &life);
    free["spell_learning"] = given["spell_learning"].clone();
    let refusal = table.rules.apply(Stage::Advancement, &cleric, &free, &table.campaign, "spells");
    let refusal = refusal.expect_err("a free spell isn't a pick");
    assert!(refusal.findings.iter().any(|finding| finding.reason.contains("Aid")), "{refusal:#?}");

    // A Cleric saved with the two still counted gets both places back with the next level.
    let mut short = healer;
    let grants = short.data["spellcasting_grants"].as_array_mut().unwrap();
    let own = grants.iter_mut().find(|grant| grant["source"] == "cleric").unwrap();
    for (index, spell) in ["bless", "cure_wounds"].iter().enumerate() {
        let spells = own["spells"].as_array_mut().unwrap();
        let last = spells.len() - 1 - index;
        spells[last] = json!(spell);
    }
    let short = due(&table, &short);
    let asked = new_spells(&table, &short, &json!({"class": "cleric"}), "cleric_spells");
    assert_eq!(asked.count, Some((3, 3)));
    let whole = takes(&table, &short, &json!({"class": "cleric"}));
    assert_eq!(leveled(&whole, "cleric").len(), 7);

    // The Sorcerer who has none of them is asked for two, and is told which come for free. One who
    // learned Chromatic Orb gets its place back, and can't trade it away as well.
    let second =
        json!({"class": "sorcerer", "spell_learning": {"sorcerer_spells": ["false_life", "fog_cloud"]}});
    let sorcerer = next_level(&table, &table.starter("sorcerer", &json!({})), &second).1;
    let sorcerer = due(&table, &sorcerer);
    let dragon = json!({"class": "sorcerer", "subclass": "draconic_sorcery"});
    let asked = new_spells(&table, &sorcerer, &dragon, "sorcerer_spells");
    for (spell, name) in [("alter_self", "Alter Self"), ("dragons_breath", "Dragon’s Breath")] {
        let reason = format!("{name} comes with Draconic Sorcery.");
        assert_eq!(closed(&asked, spell), Some(reason));
    }
    let base = asked.count.unwrap().0;
    let mut knows = sorcerer.clone();
    let grants = knows.data["spellcasting_grants"].as_array_mut().unwrap();
    let own = grants.iter_mut().find(|grant| grant["source"] == "sorcerer").unwrap();
    let spells = own["spells"].as_array_mut().unwrap();
    *spells.iter_mut().find(|spell| **spell == "shield").unwrap() = json!("chromatic_orb");
    let asked = new_spells(&table, &knows, &dragon, "sorcerer_spells");
    assert_eq!(asked.count, Some((base + 1, base + 1)));
    let offer = table.rules.offer(Stage::Advancement, &knows, &dragon, &table.campaign);
    let swaps = offer.choices.iter().find(|choice| {
        choice.id == "spell_replacement" && choice.options.iter().any(|option| option.id == "chromatic_orb")
    });
    assert_eq!(
        closed(
            swaps.unwrap_or_else(|| panic!("a Sorcerer may replace a spell: {:#?}", offer.findings)),
            "chromatic_orb"
        )
        .as_deref(),
        Some("Chromatic Orb comes with Draconic Sorcery now, so its place is already free.")
    );
    let taken = takes(&table, &knows, &dragon);
    assert_eq!(
        leveled(&taken, "sorcerer").len(),
        leveled(&takes(&table, &sorcerer, &dragon), "sorcerer").len()
    );
    assert!(!leveled(&taken, "sorcerer").contains(&"chromatic_orb".to_owned()));
}

/// The Druid's land gives its own spells, so which places are freed depends on the land: this one
/// has Fog Cloud, which the polar land always gives and the arid one doesn't.
#[test]
fn the_druids_land_frees_the_spells_it_gives() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let table = Table::new(&vectors[0]);
    let druid = due(&table, &raised(&table, &table.starter("druid", &json!({})), "druid"));
    let land = |land: &str| json!({"class": "druid", "subclass": "circle_of_land", "subclass_choice": {"land": [land]}});
    let arid = new_spells(&table, &druid, &land("arid"), "druid_spells");
    let polar = new_spells(&table, &druid, &land("polar"), "druid_spells");
    assert_eq!((arid.count, polar.count), (Some((1, 1)), Some((2, 2))));
    assert_eq!(closed(&arid, "hold_person"), None);
    assert_eq!(closed(&polar, "hold_person").as_deref(), Some("Hold Person comes with your chosen land."));
    // What the class itself always gives was never a pick.
    assert!(!arid.options.iter().any(|option| option.id == "speak_with_animals"));
    let taken = takes(&table, &druid, &land("polar"));
    let own = leveled(&taken, "druid");
    assert_eq!(own.len(), leveled(&takes(&table, &druid, &land("arid")), "druid").len());
    assert!(!own.contains(&"fog_cloud".to_owned()), "{own:?}");
    assert!(leveled(&taken, "land_polar").contains(&"fog_cloud".to_owned()));
}

/// What the rules move on a saved character when a campaign takes them: everything on this list, and
/// nothing else.
#[test]
fn an_update_moves_only_what_is_listed_here() {
    let rules = runtime_of(SRD_LITE);
    let tool = rules["character_building"]["after_update"].as_str().expect("the rules name their tool");
    let effects = rules["tools"][tool]["effects"].as_array().expect("it has steps");
    let step = |effect: &J| (effect["condition"].clone(), effect["on_true"].as_array().map(Vec::len));
    // The class options its recorded levels chose, for a character without the list.
    let moves = [(json!("character_state.class_options == null"), Some(3))];
    assert_eq!(effects.iter().map(step).collect::<Vec<_>>(), moves);
    assert_eq!(effects[0]["on_true"][2]["set"]["field"], "{_character_state_id}.class_options");
}

/// No character that comes with the game is ever one an update leaves behind.
#[test]
fn no_shipped_character_is_left_behind_by_an_update() {
    let table = srd_lite();
    let ready = read_json("app-data/campaign/ready-campaigns.json");
    let party = ready["campaigns"].as_array().unwrap().iter().flat_map(|campaign| {
        campaign["party"].as_array().unwrap().iter().filter_map(|member| member.get("character"))
    });
    let rift = read_json("app-data/campaign/the-rift-awakening.json");
    let tavin = read_json("campaign-plans/a-debt-in-iron/setting-files/characters/tavin-bell.json");
    let starters = table.starters.as_array().unwrap();
    let shipped: Vec<&J> = starters
        .iter()
        .chain(party)
        .chain(rift["player_archetypes"].as_array().unwrap())
        .chain(rift["companions"].as_array().unwrap())
        .chain([&tavin])
        .collect();
    assert!(shipped.len() > starters.len() + 4, "the ready campaigns bring their own");
    let left: Vec<String> = shipped
        .iter()
        .filter_map(|file| {
            let (sheet, state) = (file["participant"].clone(), file["entity_state"].clone());
            // A file that names the character in its state holds everything a campaign does.
            let character = match state.get("name") {
                Some(_) => Character { data: sheet, state, ..table.rules.blank_character() },
                None => table.joined(sheet, &state),
            };
            let fault = table.rules.after_update(&character, &table.campaign).err()?;
            Some(format!("{}: {fault}", file["participant"]["name"]))
        })
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

/// Earlier versions named an option only in the level that brought it. An update puts it in the
/// character's list, once. It leaves a character with a list, or with levels that name none, alone, and
/// a Divine Order stays in the sheet's own field.
#[test]
fn an_update_puts_the_options_a_level_names_in_the_list() {
    let table = srd_lite();
    let update = |saved: &Character| {
        table.rules.after_update(saved, &table.campaign).expect("it is brought up to date")
    };
    let saved = |class: &str, feature: Option<(&str, &str)>| {
        let mut saved = raised(&table, &table.starter(class, &json!({})), class);
        saved.state.as_object_mut().unwrap().remove("class_options");
        for level in saved.data["advancements"].as_array_mut().expect("its levels") {
            level["features"] = json!([{"id": "gained", "source": class, "choice": "none"}]);
        }
        if let Some((id, choice)) = feature {
            let level = saved.data["advancements"].as_array_mut().unwrap().last_mut().expect("a level");
            let features = level["features"].as_array_mut().unwrap();
            features.push(json!({"id": id, "source": class, "choice": choice}));
        }
        saved
    };
    let row = |id: &str, name: &str| json!({"class_id": "warlock", "set": "eldritch_invocations", "id": id, "name": name});
    let listed = json!([row("armor_of_shadows", "Armor of Shadows"), row("devils_sight", "Devil's Sight")]);
    for words in ["Armor of Shadows, Devil's Sight", "armor_of_shadows and devils_sight"] {
        let moved = update(&saved("warlock", Some(("eldritch_invocations", words))));
        assert_eq!(moved.state["class_options"], listed, "{words}");
        assert_eq!(update(&moved), moved, "{words}");
    }
    let taken = raised(&table, &table.starter("warlock", &json!({})), "warlock");
    let order = saved("cleric", Some(("divine_order", "Protector")));
    for unchanged in [saved("warlock", None), saved("fighter", None), order, taken] {
        assert_eq!(update(&unchanged), unchanged);
    }
}

/// A class's Hit Point Die in the printed rules.
fn hit_die(class: &str) -> i64 {
    match class {
        "barbarian" => 12,
        "fighter" | "paladin" | "ranger" => 10,
        "sorcerer" | "wizard" => 6,
        _ => 8,
    }
}

/// The maximum Hit Points the printed rules give a character who took the fixed value at every level: the first
/// class's whole die, then half a die and 1, the Constitution modifier each time, and what features and traits add.
fn printed_hit_points(sheet: &J) -> i64 {
    let level = sheet["level"].as_i64().expect("a level");
    let constitution = sheet["abilities"]["constitution"].as_i64().expect("a score");
    let classes = sheet["classes"].as_array().expect("its classes");
    let levels =
        |class: &J| (class["id"].as_str().expect("an id").to_owned(), class["level"].as_i64().unwrap());
    let first = hit_die(&levels(&classes[0]).0);
    let mut most = first - (first / 2 + 1) + level * (constitution - 10).div_euclid(2);
    for (class, taken) in classes.iter().map(levels) {
        most += taken * (hit_die(&class) / 2 + 1);
        // Draconic Resilience: 3 at Sorcerer level 3, and 1 at each Sorcerer level after it.
        if sheet["subclasses"][&class] == "draconic_sorcery" {
            most += taken;
        }
    }
    // Dwarven Toughness: 1, and 1 again at every level.
    most + if sheet["species"] == "Dwarf" { level } else { 0 }
}

/// `character` as a Dwarf, with the Hit Point their trait gives for each level they have.
fn as_a_dwarf(character: &Character) -> Character {
    let mut dwarf = character.clone();
    dwarf.data["species"] = json!("Dwarf");
    for field in ["max_hp", "hp"] {
        let had = character.state[field].as_i64().expect("Hit Points");
        dwarf.state[field] = json!(had + character.data["level"].as_i64().expect("a level"));
    }
    dwarf
}

/// What the Hit Points choice of `character`'s next level says for each way to take them.
fn hit_points_offered(
    table: &Table,
    character: &Character,
    class: &str,
) -> Vec<(Option<String>, Option<String>)> {
    let offer = table.rules.offer(Stage::Advancement, character, &json!({"class": class}), &table.campaign);
    let choice = offer.choices.iter().find(|choice| choice.id == "hit_points").expect("they are asked");
    choice.options.iter().map(|option| (option.detail.clone(), option.aside.clone())).collect()
}

/// Every character that comes with the game, as they are and as a Dwarf, has the printed rules' maximum Hit Points
/// at every level to 5, with every subclass. Current Hit Points rise with it.
#[test]
fn a_ready_made_character_has_the_printed_hit_points_at_every_level_to_5() {
    let table = srd_lite();
    let saved = |file: &J| Character {
        data: file["participant"].clone(),
        state: file["entity_state"].clone(),
        ..table.rules.blank_character()
    };
    let ready = read_json("app-data/campaign/ready-campaigns.json");
    let party = ready["campaigns"].as_array().unwrap().iter().flat_map(|campaign| {
        campaign["party"].as_array().unwrap().iter().filter_map(|member| member.get("character"))
    });
    let rift = read_json("app-data/campaign/the-rift-awakening.json");
    let own = rift["player_archetypes"].as_array().unwrap().iter();
    let mut characters: Vec<Character> = party.chain(own).map(saved).collect();
    assert!(characters.len() > 8, "the ready campaigns bring their own");
    for row in table.starters.as_array().unwrap() {
        characters.push(table.starter(row["id"].as_str().unwrap(), &json!({})));
    }
    let subclasses = subclasses();
    let mut wrong = Vec::new();
    for character in characters.iter().flat_map(|character| [character.clone(), as_a_dwarf(character)]) {
        let class = character.data["classes"][0]["id"].as_str().unwrap().to_owned();
        for (_, subclass) in subclasses.iter().filter(|(of, _)| *of == class) {
            let mut character = character.clone();
            loop {
                let level = character.data["level"].as_i64().unwrap();
                let (has, printed) =
                    (character.state["max_hp"].as_i64(), printed_hit_points(&character.data));
                if has != Some(printed) || character.state["hp"].as_i64() != has {
                    let who = [&character.data["name"], &character.data["species"]];
                    wrong.push(format!("{who:?} {subclass} {level}: {has:?}, printed {printed}"));
                }
                if level == 5 {
                    break;
                }
                let mut given = json!({"class": class, "hit_points": "fixed"});
                if level == 2 {
                    given["subclass"] = json!(subclass);
                }
                if level == 3 {
                    given["feat"] = json!("ability_score_improvement");
                    given["increase"] = json!({"constitution": 2});
                }
                character = next_level(&table, &character, &given).1;
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A character made at level 1 has the printed rules' maximum Hit Points, whatever their maker wrote, and starts with
/// all of them. One made above level 1 keeps what was written: how each level's Hit Points were taken is the maker's to say.
#[test]
fn a_character_made_at_level_1_has_the_printed_hit_points() {
    let mut table = srd_lite();
    let rows = table.starters.clone();
    let mut made = |row: usize, changed: &J, written: &J| {
        table.starters[row]["entity_state"]["max_hp"] = written.clone();
        table.starter(rows[row]["id"].as_str().unwrap(), changed)
    };
    for (row, starter) in rows.as_array().unwrap().iter().enumerate() {
        for species in ["Human", "Dwarf"] {
            for constitution in [8, 14] {
                let mut abilities = starter["participant"]["abilities"].clone();
                abilities["constitution"] = json!(constitution);
                let changed = json!({"species": species, "abilities": abilities});
                for written in [&starter["entity_state"]["max_hp"], &json!(1), &json!(40)] {
                    let new = made(row, &changed, written);
                    let printed = json!(printed_hit_points(&new.data));
                    let has = [&new.state["max_hp"], &new.state["hp"]];
                    let who = format!("{species} {}, Constitution {constitution}, {written}", starter["id"]);
                    assert_eq!(has, [&printed, &printed], "{who}");
                }
            }
        }
    }
    let fighter = rows.as_array().unwrap().iter().position(|row| row["id"] == "fighter").unwrap();
    let level_2 = json!({"level": 2, "classes": [{"id": "fighter", "level": 2}]});
    assert_eq!(made(fighter, &level_2, &json!(17)).state["max_hp"], 17);
}

/// The creation check has copies of two lists the rules' own runtime reads.
#[test]
fn a_new_characters_hit_points_and_a_levels_come_from_the_same_lists() {
    let runtime = runtime_of("rulesets/srd-lite/runtime/ruleset.yaml");
    let creation = read_json("rulesets/srd-lite/content/character-creation-state.json");
    for list in ["srd_advancement_hit_dice", "srd_hit_point_features"] {
        assert!(!runtime["definitions"][list].is_null(), "{list}");
        assert_eq!(creation["initial_state_validation"]["definitions"][list], runtime["definitions"][list]);
    }
}

/// Levels in another class add nothing for Draconic Resilience, and add 1 for Dwarven Toughness. The card names what
/// each level adds before it is taken.
#[test]
fn a_second_class_adds_the_hit_points_its_level_gives() {
    let table = srd_lite();
    let able = json!({"abilities": {"strength": 13, "dexterity": 14, "constitution": 13, "intelligence": 10,
                                    "wisdom": 10, "charisma": 17}});
    let human = starting(&table, "sorcerer", &able);
    let offered = |fixed: (&str, &str), roll: (&str, &str)| {
        [fixed, roll].map(|(detail, aside)| (Some(detail.to_owned()), Some(aside.to_owned()))).to_vec()
    };
    let told = "When the level is applied";
    let plain = offered(("4 + Con 1", "+5"), (told, "1d6 + 1"));
    let fighter = offered(("6 + Con 1", "+7"), (told, "1d10 + 1"));
    let resilient = offered(
        ("4 + Con 1 + Draconic Resilience 1", "+6"),
        (&format!("{told} + Draconic Resilience 1"), "1d6 + 1 + 1"),
    );
    let tough = |detail: &str, aside: &str, die: &str| {
        offered((detail, aside), (&format!("{told} + Dwarven Toughness 1"), &format!("1d{die} + 1 + 1")))
    };
    let both = "Draconic Resilience 1 + Dwarven Toughness 1";
    let runs = [
        (human.clone(), [plain.clone(), plain, fighter, resilient]),
        (
            as_a_dwarf(&human),
            [
                tough("4 + Con 1 + Dwarven Toughness 1", "+6", "6"),
                tough("4 + Con 1 + Dwarven Toughness 1", "+6", "6"),
                tough("6 + Con 1 + Dwarven Toughness 1", "+8", "10"),
                offered((&format!("4 + Con 1 + {both}"), "+7"), (&format!("{told} + {both}"), "1d6 + 1 + 2")),
            ],
        ),
    ];
    for (mut character, says) in runs {
        for (class, says) in ["sorcerer", "sorcerer", "fighter", "sorcerer"].into_iter().zip(says) {
            assert_eq!(hit_points_offered(&table, &due(&table, &character), class), says, "{class}");
            character = next_level(&table, &character, &json!({"class": class, "hit_points": "fixed"})).1;
            assert_eq!(character.state["max_hp"], printed_hit_points(&character.data), "{}", character.data);
        }
    }
}

/// Each button of the panels that only some characters have, with the class levels that give it. The
/// Ranger's Roving and the Thief's Second-Story Work give a Climb Speed.
const HAVE_IT: &[(&str, &[(&str, i64)])] = &[
    ("move-fly", &[]),
    ("move-climb", &[("ranger", 6), ("rogue", 3)]),
    ("bardic-inspiration", &[("bard", 1)]),
    ("second-wind", &[("fighter", 1)]),
    ("action-surge", &[("fighter", 2)]),
    ("indomitable", &[("fighter", 9)]),
    ("rage", &[("barbarian", 1)]),
    ("channel-divinity", &[("cleric", 2), ("paladin", 3)]),
    ("arcane-recovery", &[("wizard", 1)]),
    ("wild-shape", &[("druid", 2)]),
    ("focus-point", &[("monk", 2)]),
    ("wholeness-of-body", &[("monk", 6)]),
    ("innate-sorcery", &[("sorcerer", 1)]),
    ("sorcery-point", &[("sorcerer", 2)]),
    ("lay-on-hands", &[("paladin", 1)]),
    ("cunning-dash", &[("rogue", 2)]),
    ("cunning-disengage", &[("rogue", 2)]),
    ("cunning-hide", &[("rogue", 2)]),
];
/// The buttons that go by what a character carries or how they stand, not by their class.
const BY_STATE: &[&str] = &["healers-kit", "stand-up", "drop-prone"];

/// What the package's panels say of who has each button.
fn who_has(record: &J) -> BTreeMap<&str, &str> {
    let surfaces = record["ui_surfaces"].as_array().expect("the package has panels").iter();
    let controls = surfaces.flat_map(|surface| surface["actions"].as_array().into_iter().flatten());
    controls
        .filter_map(|control| Some((control["id"].as_str()?, control["granted_when"].as_str()?)))
        .collect()
}

/// A checker of the package's rules, to evaluate what its buttons declare.
fn checker(record: &J) -> PlayerActionChecker {
    let tools = record["tools"].as_array().expect("the package has tools");
    let tool = tools.iter().find(|tool| tool["name"] == "resolve_combat_attack").expect("it has the attack");
    let declaration = ToolDeclaration {
        name: "resolve_combat_attack".into(),
        capability: tool["capability"].as_str().expect("a capability").into(),
        input_schema: tool["input_schema"].as_object().expect("a schema").clone(),
        state_predicates: Vec::new(),
        turn_statuses: vec!["open".into()],
        writers: vec!["dm".into()],
    };
    let runtime = std::fs::read(repository(SRD_LITE)).expect("the runtime reads");
    let package = record["id"].as_str().expect("a package id");
    materialize_player_action_checker(package, &declaration, &runtime).expect("the rules load")
}

/// The buttons `character` has, by their own declaration; each has to answer yes or no.
fn has(
    checker: &PlayerActionChecker,
    declared: &BTreeMap<&str, &str>,
    character: &Character,
) -> BTreeSet<String> {
    let names = [("actor", json!({"data": character.data})), ("actor_state", character.state.clone())];
    let names = ControlNames::from(names);
    let granted = |(id, granted_when): (&&str, &&str)| match checker.evaluate(granted_when, &names) {
        Some(J::Bool(granted)) => granted.then(|| (*id).to_owned()),
        answer => panic!("{id} answers {answer:?} for {}", character.data["classes"]),
    };
    declared.iter().filter_map(granted).collect()
}

/// For each class at levels 1 to 7, the buttons that only some characters have are the ones it has:
/// none it lacks is listed, and none it has is left out.
#[test]
fn every_class_has_its_own_buttons_and_no_others() {
    let table = srd_lite();
    let record = read_json("rulesets/srd-lite/package-record.json");
    let (checker, declared) = (checker(&record), who_has(&record));
    let known: BTreeSet<&str> = HAVE_IT.iter().map(|row| row.0).chain(BY_STATE.iter().copied()).collect();
    assert_eq!(declared.keys().copied().collect::<BTreeSet<_>>(), known);
    let classes: BTreeSet<String> =
        listed("In a class the character has").into_iter().map(|row| row[0].clone()).collect();
    assert_eq!(classes.len(), 12);
    let mut wrong = Vec::new();
    for class in &classes {
        let mut character = starting(&table, class, &json!({}));
        for level in 1..=7 {
            if level > 1 {
                character = recommended_level(&table, &character, class, level).0;
            }
            let theirs = |row: &&(&str, &[(&str, i64)])| {
                row.1.iter().any(|(holder, from)| holder == class && level >= *from)
            };
            let expected: BTreeSet<String> =
                HAVE_IT.iter().filter(theirs).map(|row| row.0.to_owned()).collect();
            let mut found = has(&checker, &declared, &character);
            found.retain(|id| !BY_STATE.contains(&id.as_str()));
            if found != expected {
                wrong.push(format!("{class} {level}: has {found:?}, should have {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A Fly or Climb Speed from a spell or a form, and a kit in the pack, bring their buttons; losing
/// them takes the buttons away.
#[test]
fn a_speed_or_a_kit_the_character_gains_brings_its_button() {
    let table = srd_lite();
    let record = read_json("rulesets/srd-lite/package-record.json");
    let (checker, declared) = (checker(&record), who_has(&record));
    let fighter = starting(&table, "fighter", &json!({}));
    for (button, changed, gained) in [
        ("move-fly", json!({"spell_flying_speed": 60}), true),
        ("move-fly", json!({"flying_speed": 30}), true),
        ("move-fly", json!({"flying_speed": null, "spell_flying_speed": null}), false),
        ("move-fly", json!({"flying_speed": null, "spell_flying_speed": 0}), false),
        ("move-climb", json!({"spell_spider_climb": true}), true),
        ("move-climb", json!({"feature_climbs": true}), true),
        ("move-climb", json!({"climb_speed": 20}), true),
        ("move-climb", json!({"climb_speed": null, "spell_spider_climb": false}), false),
        ("healers-kit", json!({"inventory": ["healers_kit"]}), true),
        ("healers-kit", json!({"inventory": []}), false),
    ] {
        let mut character = fighter.clone();
        character.state.as_object_mut().expect("a record").extend(changed.as_object().unwrap().clone());
        let found = has(&checker, &declared, &character);
        assert_eq!(found.contains(button), gained, "{button} with {changed}");
    }
}
