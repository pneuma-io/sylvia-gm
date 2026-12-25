//! Every class feature SRD Lite declares in `character_features`, played: what each does to a
//! roll, compared with `book.json`, which says what the book says. A row nobody wrote a line of
//! the book for fails, and so does a line whose row is gone, so a wrong row can't prove itself.
//!
//! A new row needs a line in `book.json` and nothing here.

use super::*;

/// What the d20s show: with Advantage both roll and the second counts, without it only the first.
const LOW: i64 = 3;
const HIGH: i64 = 17;

/// The hero who holds (or, in a play of what comes too early, doesn't yet hold) a feature.
const HERO: &str = "hero";

fn book() -> JsonMap {
    let book: J = serde_json::from_str(include_str!("book.json")).unwrap();
    book.as_object().unwrap().clone()
}

/// The rows of the shipped ruleset.
fn rows() -> JsonMap {
    let text = std::fs::read_to_string(repository().join("rulesets/srd-lite/runtime/ruleset.yaml"))
        .unwrap()
        .replace("\r\n", "\n");
    // The section alone: the whole ruleset takes a minute to read as YAML in a debug build.
    let start = text.find("\ncharacter_features:\n").expect("SRD Lite declares character_features") + 1;
    let end = text[start..].find("\ntools:\n").map_or(text.len(), |at| start + at + 1);
    let section = sylvia_base::yaml::safe_load(&text[start..end]).unwrap().to_json().unwrap();
    section["character_features"]["features"].as_object().unwrap().clone()
}

/// The starter of the holder's class at `level`, with the subclass when `subclass`.
fn hero(holder: &J, level: i64, subclass: bool) -> (J, J) {
    let class = holder["class"].as_str().unwrap();
    let (mut character, state) = starter(class, HERO);
    character["data"]["level"] = json!(level);
    character["data"]["classes"] = json!([{"id": class, "level": level}]);
    if let Some(name) = holder["subclass"].as_str().filter(|_| subclass) {
        character["data"]["subclasses"] = json!({class: name});
    }
    (character, state)
}

/// The call that makes one of the book's rolls.
fn call(roll: &J) -> J {
    if let Some(ability) = roll["save"].as_str() {
        return saves(HERO, ability, "restrained");
    }
    let ability = roll["check"].as_str().expect("a roll is a save, a check or Initiative");
    match roll["skill"].as_str() {
        Some(skill) => skill_check(HERO, ability, skill),
        None => tool(
            "ability_check",
            json!({"actor": HERO, "actor_state": HERO, "ability": ability, "target_number": 10,
                   "circumstantial_modifier": 0, "advantage": false, "disadvantage": false}),
        ),
    }
}

/// One of the card's rows of the call at `index`.
fn detail(index: usize, row: usize, equals: J) -> J {
    json!({"subject": "tool_results",
           "path": [index, "result", "result", "result_card", "details", row], "equals": equals})
}

/// Plays `roll` by the hero `(character, state)`, closes the campaign, opens it and plays it
/// again: `advantage` says whether both d20s roll, and then the card names `label`.
fn plays(id: &str, (character, mut state): (J, J), roll: &J, label: &str, advantage: bool) {
    if let Some(conditions) = roll.get("conditions") {
        state["conditions"] = conditions.clone();
    }
    let modifier = state["initiative_modifier"].as_i64().unwrap();
    let faces: &[i64] = if advantage { &[LOW, HIGH] } else { &[LOW] };
    let initiative = roll["initiative"] == json!(true);
    let (rolls, steps) = if initiative {
        let start = tool(
            "start_combat_encounter_entities",
            json!({"first_actor": HERO, "second_actor": "wolf-1", "first_surprised": false,
                   "second_surprised": false, "tie_winner": "first",
                   "combat_scenes": [field(vec![body(HERO, [0.0, 0.0, 0.0], "humanoid"),
                                                body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
        );
        let total = modifier + if advantage { HIGH } else { LOW };
        let expect = json!([committed(1),
            {"subject": "state", "path": [COMBAT, "initiative_first_total"], "equals": total}]);
        (
            [rolled(20, faces), rolled(20, &[5])].concat(),
            vec![step("I face the wolf.", vec![wolf(), start], expect)],
        )
    } else {
        let results = if advantage { json!([HIGH, LOW]) } else { json!([LOW]) };
        let mut expect = vec![
            committed(0),
            detail(0, 0, json!({"label": "D20 results", "value": results, "emphasis": false})),
        ];
        if advantage {
            expect.push(detail(
                0,
                1,
                json!({"label": "Advantage from", "value": [label], "emphasis": false}),
            ));
        }
        let turn = |message: &str| step(message, vec![call(roll)], J::Array(expect.clone()));
        (
            [rolled(20, faces), rolled(20, faces)].concat(),
            vec![turn("I try it."), json!({"kind": "resume", "expect": []}), turn("I try it again.")],
        )
    };
    let result = play(json!({
        "id": id, "description": format!("{label}: {roll}, by a hero with Advantage: {advantage}."),
        "covers": [], "initial_state": [{"key": "entities", "value": {HERO: state}}],
        "participants": [character], "rolls": rolls, "steps": steps
    }));
    assert!(passed(&result), "{id}: {}", serde_json::to_string_pretty(&result).unwrap());
}

/// The book and the rules name the same features.
#[test]
fn every_declared_feature_has_its_line_of_the_book() {
    let (book, rows) = (book(), rows());
    let missing: Vec<&String> = rows.keys().filter(|id| !book.contains_key(*id)).collect();
    assert!(missing.is_empty(), "say what the book says of these in book.json: {missing:?}");
    let gone: Vec<&String> = book.keys().filter(|id| !rows.contains_key(*id)).collect();
    assert!(gone.is_empty(), "book.json names features the ruleset doesn't declare: {gone:?}");
}

/// Every feature gives its Advantage where the book says, says so on the card, and gives none
/// elsewhere; a hero one level short, or without the subclass, has none of it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_declared_feature_does_what_the_book_says() {
    let rows = rows();
    for (feature, line) in book() {
        let label = rows[&feature]["label"].as_str().unwrap();
        let (holder, level) = (&line["holder"], line["holder"]["level"].as_i64().unwrap());
        for (index, roll) in line["rolls"].as_array().unwrap().iter().enumerate() {
            let advantage = roll["advantage"].as_bool().unwrap();
            plays(&format!("{feature}-{index}"), hero(holder, level, true), roll, label, advantage);
            if advantage {
                plays(&format!("{feature}-{index}-early"), hero(holder, level - 1, true), roll, label, false);
            }
            if advantage && holder.get("subclass").is_some() {
                let without = hero(holder, level, false);
                plays(&format!("{feature}-{index}-without"), without, roll, label, false);
            }
        }
    }
}
