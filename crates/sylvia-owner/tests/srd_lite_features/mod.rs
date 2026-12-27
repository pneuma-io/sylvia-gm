//! Every class feature SRD Lite declares in `character_features`, played: what each does to a
//! roll, compared with `book.json`, which says what the book says. A row nobody wrote a line of
//! the book for fails, and so does a line whose row is gone, so a wrong row can't prove itself.
//!
//! A new row that changes a roll needs a line in `book.json`; one that does anything else is proven
//! by the book's cases in `cases.rs`. Neither needs a line of code.

use super::*;

mod cases;

/// What the d20s show: with Advantage both roll and the second counts, without it only the first.
const LOW: i64 = 3;
const HIGH: i64 = 17;
/// What a check has to reach. Each comes out, or a feature that raises a failed one would ask first.
const EASY: i64 = 1;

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

/// The starter of the holder's class at `level`, with the subclass the rules ask for from level 3;
/// their sheet loses it again unless `subclass`, as one from before subclasses were recorded.
fn hero(holder: &J, level: i64, subclass: bool) -> (J, J) {
    let class = holder["class"].as_str().unwrap();
    let record = read_json("rulesets/srd-lite/package-record.json");
    let of_class = record["participant_artifacts"][0]["schema"]["properties"]["subclasses"]["properties"]
        [class]["enum"][0]
        .clone();
    let name = holder.get("subclass").cloned().unwrap_or(of_class);
    let (mut character, state) = starter_with(class, HERO, |data, _| {
        data.insert("level".into(), json!(level));
        data.insert("classes".into(), json!([{"id": class, "level": level}]));
        if level >= 3 {
            data.insert("subclasses".into(), json!({class: name}));
        }
    });
    if !subclass {
        character["data"].as_object_mut().unwrap().remove("subclasses");
    }
    (character, state)
}

/// The call that makes one of the book's rolls.
fn call(roll: &J) -> J {
    if let Some(ability) = roll["save"].as_str() {
        return saves(HERO, ability, "blinded");
    }
    let ability = roll["check"].as_str().expect("a roll is a save, a check or Initiative");
    if let Some(skill) = roll["skill"].as_str() {
        let mut check = skill_check(HERO, ability, skill);
        check["arguments"]["disadvantage"] = json!(roll["disadvantage"] == json!(true));
        check["arguments"]["target_number"] = json!(EASY);
        return check;
    }
    let mut arguments = json!({"actor": HERO, "actor_state": HERO, "ability": ability, "target_number": EASY,
                               "circumstantial_modifier": 0, "advantage": false, "disadvantage": false});
    if let Some(name) = roll.get("tool") {
        arguments["tool"] = name.clone();
    }
    tool("ability_check", arguments)
}

/// What one roll of the book must show for one hero.
struct Shown<'a> {
    /// Both d20s roll, and the higher counts.
    advantage: bool,
    total: Option<i64>,
    /// The card's row that names the feature, and the name.
    named: Option<(&'a str, &'a str)>,
}

/// Plays `roll` by the hero `(character, state)`, closes the campaign, opens it and plays it
/// again. What went against `shown`, either time, joins `wrong`.
fn plays(id: &str, (character, mut state): (J, J), roll: &J, shown: &Shown, wrong: &mut Vec<String>) {
    if let Some(conditions) = roll.get("conditions") {
        state["conditions"] = conditions.clone();
    }
    let modifier = state["initiative_modifier"].as_i64().unwrap();
    let low = roll["die"].as_i64().unwrap_or(LOW);
    // As they fall, and as the card lists them: the one that counts first.
    let (faces, results) = if shown.advantage {
        (vec![low, HIGH], vec![HIGH, low])
    } else if roll["disadvantage"] == json!(true) {
        (vec![HIGH, low], vec![low, HIGH])
    } else {
        (vec![low], vec![low])
    };
    let (rolls, steps) = if roll["initiative"] == json!(true) {
        let start = tool(
            "start_combat_encounter_entities",
            json!({"first_actor": HERO, "second_actor": "wolf-1",
                   "first_surprised": roll["surprised"] == json!(true),
                   "second_surprised": false, "tie_winner": "first",
                   "combat_scenes": [field(vec![body(HERO, [0.0, 0.0, 0.0], "humanoid"),
                                                body("wolf-1", [30.0, 0.0, 0.0], "beast")])]}),
        );
        let total = modifier + if shown.advantage { HIGH } else { low };
        let expect = json!([committed(1),
            {"subject": "state", "path": [COMBAT, "initiative_first_total"], "equals": total}]);
        let kept = json!({"kind": "resume", "expect": [expect[1].clone()]});
        // The wolf's 1 leaves the hero the first turn.
        (
            [rolled(20, &faces), rolled(20, &[1])].concat(),
            vec![step("I face the wolf.", vec![wolf(), start], expect), kept],
        )
    } else {
        let row = |row: usize, label: &str, value: J| {
            json!({"subject": "tool_results", "path": [0, "result", "result", "result_card", "details", row],
                   "equals": {"label": label, "value": value, "emphasis": false}})
        };
        let mut expect = vec![committed(0), row(0, "D20 results", json!(results))];
        if let Some((label, feature)) = shown.named {
            expect.push(row(1, label, json!([feature])));
        }
        if let Some(total) = shown.total {
            expect.push(json!({"subject": "tool_results",
                "path": [0, "result", "result", "context", "_adjusted_total"], "equals": total}));
        }
        let turn = |message: &str| step(message, vec![call(roll)], J::Array(expect.clone()));
        (
            [rolled(20, &faces), rolled(20, &faces)].concat(),
            vec![turn("I try it."), json!({"kind": "resume", "expect": []}), turn("I try it again.")],
        )
    };
    let result = play(json!({
        "id": id, "description": format!("One roll by a hero: {roll}."),
        "covers": [], "initial_state": [{"key": "entities", "value": {HERO: state}}],
        "participants": [character], "rolls": rolls, "steps": steps
    }));
    if !passed(&result) {
        wrong.push(format!("{id}: {roll}\n{}", serde_json::to_string_pretty(&result).unwrap()));
    }
}

/// The book and the rules name the same features: each has its line of `book.json`, or every case
/// the book has of it is played, or (a part of a feature, such as ending it) a play uses it.
#[test]
fn every_declared_feature_has_its_line_of_the_book() {
    let (book, rows, played) = (book(), rows(), cases::features_played());
    let missing: Vec<&String> =
        rows.keys().filter(|id| !book.contains_key(*id) && !played.contains(*id)).collect();
    assert!(
        missing.is_empty(),
        "say what the book says of these in book.json, or play their cases: {missing:?}"
    );
    let gone: Vec<&String> = book.keys().filter(|id| !rows.contains_key(*id)).collect();
    assert!(gone.is_empty(), "book.json names features the ruleset doesn't declare: {gone:?}");
}

/// Every feature changes the rolls the book says, by what the book says, names itself on the
/// card, and leaves the others alone; a hero one level short, or without the subclass, has none
/// of it.
#[test]
#[ignore = "a long SRD Lite scenario: docs/rust-port/check.sh runs it (srd-scenarios-<i>)"]
fn every_declared_feature_does_what_the_book_says() {
    let rows = rows();
    let mut wrong = Vec::new();
    for (feature, line) in book() {
        let label = rows[&feature]["label"].as_str().unwrap();
        let (holder, level) = (&line["holder"], line["holder"]["level"].as_i64().unwrap());
        for (index, roll) in line["rolls"].as_array().unwrap().iter().enumerate() {
            let advantage = roll["advantage"] == json!(true);
            // The feature's Advantage meets a Disadvantage, and one d20 rolls.
            let cancelled = roll["cancelled"] == json!(true);
            let named = match roll["raised"].as_str() {
                Some("die") => Some("Die raised by"),
                Some("total") => Some("Total raised by"),
                Some(other) => panic!("{feature}: a roll's die or total is raised, not its {other:?}"),
                None => (advantage || cancelled).then_some("Advantage from"),
            };
            let shown =
                Shown { advantage, total: roll["total"].as_i64(), named: named.map(|row| (row, label)) };
            plays(&format!("{feature}-{index}"), hero(holder, level, true), roll, &shown, &mut wrong);
            if named.is_none() || cancelled {
                continue;
            }
            let without = Shown { advantage: false, total: roll["early_total"].as_i64(), named: None };
            plays(
                &format!("{feature}-{index}-early"),
                hero(holder, level - 1, true),
                roll,
                &without,
                &mut wrong,
            );
            if holder.get("subclass").is_some() {
                let other = hero(holder, level, false);
                plays(&format!("{feature}-{index}-without"), other, roll, &without, &mut wrong);
            }
        }
    }
    assert!(wrong.is_empty(), "{} plays went wrong:\n{}", wrong.len(), wrong.join("\n"));
}
