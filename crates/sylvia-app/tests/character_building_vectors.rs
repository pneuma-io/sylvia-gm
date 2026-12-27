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
use std::collections::BTreeSet;
use sylvia_app::character_building::recommend::{AnswerFrom, Recommendation};
use sylvia_app::character_building::{Character, OfferedChoice, Rules, Stage};
use sylvia_app::initial_character_state::{
    initialize_campaign_character_state, materialize_initial_character_state,
};
use sylvia_domain::package_library::{manifest_from_record, ParticipantArtifactDeclaration};

fn repository(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn read_json(path: &str) -> J {
    let text = std::fs::read_to_string(repository(path)).unwrap_or_else(|error| panic!("{path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{path}: {error}"))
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
        let runtime = std::fs::read(repository(&text("runtime"))).expect("the runtime reads");
        let rules = Rules::load(&text("package"), &runtime, Some(&declaration))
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
        let calculations: Vec<J> =
            self.declaration.initial_state_calculations.iter().cloned().map(J::Object).collect();
        let state = materialize_initial_character_state(
            &participant,
            row["entity_state"].as_object().expect("a starter has state"),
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
        let mut state = J::Object(state);
        if id == "warlock" {
            state["class_options"] = json!([{"class_id": "warlock", "set": "eldritch_invocations",
                                             "id": "eldritch_mind", "name": "Eldritch Mind"}]);
        }
        Character { data: participant, state, ..self.rules.blank_character() }
    }

    /// `given`, with every other choice the offer reaches answered by its first options.
    fn complete(&self, character: &Character, given: &J) -> J {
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
                let next = answer(given, choice).cloned().unwrap_or_else(|| first(choice));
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
        let table = Table::new(package);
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

fn srd_lite() -> Table {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    Table::new(&vectors[0])
}

#[test]
fn every_level_of_a_class_asks_the_lasting_choices_the_printed_rules_give() {
    let table = srd_lite();
    let rows = listed("In a class the character has");
    let classes: BTreeSet<&str> = rows.iter().map(|row| row[0].as_str()).collect();
    assert_eq!(classes.len(), 12);
    let mut wrong = Vec::new();
    for class in classes {
        let mut character = starting(&table, class, &json!({}));
        for level in 2..=20 {
            let (earned, next, picks) = next_level(&table, &character, &json!({"class": class}));
            let asked = lasting(&table, &earned, &picks);
            let expected: BTreeSet<String> = rows
                .iter()
                .filter(|row| row[0] == class && covers(&row[1], level))
                .map(|row| row[3].clone())
                .collect();
            let left_out: Vec<_> = expected.difference(&asked).collect();
            let unlisted: Vec<_> = asked.difference(&expected).collect();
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
    let table = srd_lite();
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
    let table = srd_lite();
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
    let table = srd_lite();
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

/// The class levels that ask for something the rules can't carry out yet, so nothing is recommended:
/// `(class, levels, choices)`. A row goes when the option's own rules are built.
const NOTHING_RECOMMENDED: [(&str, &[i64], &[&str]); 15] = [
    ("barbarian", &[1, 4, 10], &["choice.weapon_mastery"]),
    ("cleric", &[7], &["choice.blessed_strikes"]),
    ("druid", &[2, 4, 8], &["option_learning.wild_shape_forms"]),
    ("druid", &[7], &["choice.elemental_fury"]),
    ("fighter", &[1, 4, 10, 16], &["choice.weapon_mastery"]),
    ("paladin", &[1], &["choice.weapon_mastery"]),
    ("ranger", &[1], &["choice.weapon_mastery"]),
    ("ranger", &[3], &["subclass_choice.hunters_prey"]),
    ("ranger", &[7], &["choice.defensive_tactics"]),
    ("rogue", &[1], &["choice.weapon_mastery"]),
    ("sorcerer", &[2, 10, 17], &["option_learning.metamagic"]),
    ("sorcerer", &[6], &["choice.elemental_affinity"]),
    ("warlock", &[5, 7, 9, 12, 15, 18], &["option_learning.eldritch_invocations"]),
    ("wizard", &[18], &["option_learning.spell_mastery_level_1", "option_learning.spell_mastery_level_2"]),
    ("wizard", &[20], &["option_learning.signature_spells"]),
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
        // A class goes on, points go up and an ability can be raised at each of these levels.
        if ["class", "hit_points", "feat", "increase"].contains(&&*choice.id) {
            continue;
        }
        let mut fields = HELD.to_vec();
        if key.contains("expertise") {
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
            let spells: Vec<&String> = first.map(|(spell, _)| spell).collect();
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
    }
    // Each list goes in with the change that makes its options work; the number is 0 in the end. The levels
    // listed are exactly the ones with an open pick: this test holds 2 to 20 to it, the next one the entries.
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
    let text =
        std::fs::read_to_string(repository("rulesets/srd-lite/runtime/ruleset.yaml")).expect("it reads");
    let rules = sylvia_base::yaml::safe_load(&text).expect("it parses").to_json().expect("as JSON");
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
    let mut options =
        BTreeSet::from(["skilled", "magic_initiate"].map(|feat| format!("lessons_of_the_first_ones_{feat}")));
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
fn due(table: &Table, mut character: Character) -> Character {
    let offer = table.rules.offer(Stage::Advancement, &character, &json!({}), &table.campaign);
    character.state[&table.level_due] = json!(offer.next_level);
    character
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
    let cleric = due(&table, raised(&table, table.starter("cleric", &json!({})), "cleric"));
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
    assert!(refusal.findings.iter().any(|finding| finding.message.contains("Aid")), "{refusal:#?}");

    // A Cleric saved with the two still counted gets both places back with the next level.
    let mut short = healer;
    let grants = short.data["spellcasting_grants"].as_array_mut().unwrap();
    let own = grants.iter_mut().find(|grant| grant["source"] == "cleric").unwrap();
    for (index, spell) in ["bless", "cure_wounds"].iter().enumerate() {
        let spells = own["spells"].as_array_mut().unwrap();
        let last = spells.len() - 1 - index;
        spells[last] = json!(spell);
    }
    let short = due(&table, short);
    let asked = new_spells(&table, &short, &json!({"class": "cleric"}), "cleric_spells");
    assert_eq!(asked.count, Some((3, 3)));
    let whole = takes(&table, &short, &json!({"class": "cleric"}));
    assert_eq!(leveled(&whole, "cleric").len(), 7);

    // The Sorcerer who has none of them is asked for two, and is told which come for free. One who
    // learned Chromatic Orb gets its place back, and can't trade it away as well.
    let sorcerer = raised(&table, table.starter("sorcerer", &json!({})), "sorcerer");
    let sorcerer = due(&table, sorcerer);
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
        choice.id == "spell_replacement"
            && choice.options.iter().any(|option| option.id == "sorcerer_chromatic_orb")
    });
    assert_eq!(
        closed(swaps.expect("a Sorcerer may replace a spell"), "sorcerer_chromatic_orb").as_deref(),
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
    let druid = due(&table, raised(&table, table.starter("druid", &json!({})), "druid"));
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
