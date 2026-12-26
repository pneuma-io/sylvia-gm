//! Levels taken through the package's own character rules (`sylvia_app::character_building`),
//! checked against expectations written by hand from the printed rules
//! (`vectors/character_building_vectors.json`).
//!
//! A case names a starting character and, level by level, the picks that matter to it; every other
//! choice takes the first options on offer. What it expects is fields of the finished character,
//! choices a level must not ask, or the finding that refuses the last level. `participant` changes the
//! character before creation checks it; a level's `saved` changes the sheet the campaign holds by then.

use serde_json::{json, Value as J};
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

/// One package's rules, its starting characters and the campaign they level up in.
struct Table {
    rules: Rules,
    declaration: ParticipantArtifactDeclaration,
    starters: J,
    campaign: J,
    level_due: String,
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
        let runtime = std::fs::read(repository(&text("runtime"))).expect("the runtime reads");
        let rules = Rules::load(&text("package"), &runtime, Some(&declaration))
            .unwrap_or_else(|unavailable| panic!("character_building doesn't load: {unavailable:#?}"));
        Self {
            rules,
            declaration,
            starters: read_json(&text("starters")),
            campaign: vectors["campaign"].clone(),
            level_due: text("level_due"),
        }
    }

    /// A starting character as a campaign holds it, with the sheet fields in `changed` replaced.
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
        Character { data: participant, state: J::Object(state), ..self.rules.blank_character() }
    }

    /// `given`, with every other choice the offer reaches answered by its first options.
    fn complete(&self, character: &Character, given: &J) -> J {
        let mut picks = json!({});
        loop {
            let offer = self.rules.offer(Stage::Advancement, character, &picks, &self.campaign);
            assert!(offer.open, "closed: {:?} {:#?}", offer.reason, offer.findings);
            let Some(choice) = offer.choices.iter().find(|choice| answer(&picks, choice).is_none()) else {
                break;
            };
            let next = answer(given, choice).cloned().unwrap_or_else(|| first(choice));
            match &choice.row {
                None => picks[&choice.id] = next,
                Some(row) => {
                    if picks.get(&choice.id).is_none() {
                        picks[&choice.id] = json!({});
                    }
                    picks[&choice.id][row] = next;
                }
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

/// The first answer a choice offers.
fn first(choice: &OfferedChoice) -> J {
    let open: Vec<_> = choice.options.iter().filter(|option| option.available).collect();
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
                let Character { data: sheet, .. } = &mut character;
                for (field, value) in level["saved"].as_object().into_iter().flatten() {
                    sheet[field] = value.clone();
                }
                for _ in 0..level["times"].as_u64().unwrap_or(1) {
                    assert!(refused.is_null(), "{name}: refused before its last level: {refused}");
                    let offer =
                        table.rules.offer(Stage::Advancement, &character, &json!({}), &table.campaign);
                    character.state[&table.level_due] = json!(offer.next_level);
                    let picks = table.complete(&character, &level["picks"]);
                    for key in level["unasked"].as_array().into_iter().flatten() {
                        let pointer = format!("/{}", key.as_str().expect("a choice's key").replace('.', "/"));
                        if let Some(given) = picks.pointer(&pointer) {
                            wrong.push(format!("{name}: asked for {key}, answered {given}"));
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

/// `character` one level higher in `class`, every other choice answered by its first options.
fn raised(table: &Table, mut character: Character, class: &str) -> Character {
    let offer = table.rules.offer(Stage::Advancement, &character, &json!({}), &table.campaign);
    character.state[&table.level_due] = json!(offer.next_level);
    let picks = table.complete(&character, &json!({"class": class}));
    let applied = table.rules.apply(Stage::Advancement, &character, &picks, &table.campaign, "slots");
    applied.unwrap_or_else(|refusal| panic!("{class}: {:#?}", refusal.findings)).character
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
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let table = Table::new(&vectors[0]);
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
                    character = raised(&table, character, class);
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
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let table = Table::new(&vectors[0]);
    let able = json!({"abilities": {"strength": 15, "dexterity": 15, "constitution": 15, "intelligence": 15,
                                    "wisdom": 15, "charisma": 15}});
    let of = |start: &str, then: &[(&str, usize)]| {
        let mut character = table.starter(start, &able);
        for (class, times) in then {
            for _ in 0..*times {
                character = raised(&table, character, class);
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
    let wizard = raised(&table, wizard, "wizard");
    assert_eq!(slots(&wizard), [[1, 0, 0, 0, 0, 0, 0, 0, 0], [3, 0, 0, 0, 0, 0, 0, 0, 0]]);

    // Slots a saved character has beyond the rules' count stay; ones that are missing come back.
    let mut saved = of("warlock", &[("warlock", 2)]);
    saved.state["resource_maxima"]["spell_slot_1"] = json!(2);
    saved.state["resources"]["spell_slot_1"] = json!(1);
    let saved = raised(&table, saved, "warlock");
    assert_eq!(slots(&saved), [[1, 2, 0, 0, 0, 0, 0, 0, 0], [2, 2, 0, 0, 0, 0, 0, 0, 0]]);
    let mut short = of("cleric", &[("cleric", 3)]);
    short.state["resource_maxima"]["spell_slot_2"] = json!(0);
    short.state["resources"]["spell_slot_2"] = json!(0);
    let short = raised(&table, short, "cleric");
    assert_eq!(slots(&short)[1], printed(WHOLE_CASTER, 5));
}

#[test]
fn a_level_brings_the_scores_and_saves_its_class_gives() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/character_building_vectors.json");
    let table = Table::new(&vectors[0]);
    let at = |class: &str, level: usize| {
        (1..level).fold(table.starter(class, &json!({})), |held, _| raised(&table, held, class))
    };
    // Body and Mind: Dexterity and Wisdom go up by 4, to 25 at most.
    let monk = at("monk", 19);
    let master = raised(&table, monk.clone(), "monk");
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
    rogue = raised(&table, rogue, "rogue");
    assert_eq!(saves(&rogue), "charisma dexterity intelligence wisdom");
    // The next level names no save twice.
    let next = raised(&table, rogue.clone(), "rogue");
    assert_eq!(next.data["saving_throw_proficiencies"].as_array().map(Vec::len), Some(4));
    rogue.data["saving_throw_proficiencies"] = json!(["dexterity", "intelligence"]);
    assert_eq!(saves(&raised(&table, rogue, "rogue")), "charisma dexterity intelligence wisdom");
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
