//! What a weapon's mastery does happens on every way to attack with it, for every weapon of the
//! package.
//!
//! `vectors/weapon_masteries.json` says what each mastery does and lists the ways to attack. Which
//! weapons there are, and the mastery of each, come from the package.

#[path = "table_play/mod.rs"]
#[expect(dead_code, reason = "the tables of a creature's spells are for the other tests that play a rule")]
mod table_play;

#[path = "table_play/fight.rs"]
mod fight;

use fight::{take, Fight};
use serde_json::{json, Value as J};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::Mutex;
use table_play::{extend, read_json, rows, text, Game, People};

/// What the next d20s show. After them a d20 shows 10.
static D20S: Mutex<VecDeque<i128>> = Mutex::new(VecDeque::new());

/// What every other die shows.
static OTHER_DICE: AtomicI64 = AtomicI64::new(1);

struct Dice;

impl sylvia_engine::dice::RollSource for Dice {
    fn randint(&mut self, _: i128, b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(if b == 20 {
            D20S.lock().unwrap().pop_front().unwrap_or(10)
        } else {
            b.min(OTHER_DICE.load(Relaxed).into())
        })
    }
}

fn shows(d20s: &[&J]) {
    *D20S.lock().unwrap() = d20s.iter().map(|value| value.as_i64().expect("a d20").into()).collect();
}

/// The dice are the process's, so the tests that roll them take turns.
static TURNS: Mutex<()> = Mutex::new(());

fn game() -> Game {
    let own = read_json("crates/sylvia-app/tests/vectors/weapon_masteries.json");
    let mut table = read_json(text(&own["shares"]));
    extend(&mut table, &own);
    Game::new(table)
}

/// `value` with each name of `with` replaced by what it stands for.
fn filled(value: &J, with: &J) -> J {
    match value {
        J::String(name) => with.get(name).cloned().unwrap_or_else(|| value.clone()),
        J::Array(items) => items.iter().map(|item| filled(item, with)).collect(),
        J::Object(fields) => {
            J::Object(fields.iter().map(|(key, field)| (key.clone(), filled(field, with))).collect())
        }
        _ => value.clone(),
    }
}

/// How a weapon is used: its name, what it is, and what `$mode`, `$ability` and `$distance` stand
/// for. `$nearer` is a step short of the target, `$reach_end` right behind it, where the reach ends, and
/// `$farther` past that.
struct Use {
    weapon: String,
    info: J,
    with: J,
}

impl Use {
    /// The same use on `route`, which can fix where the target stands.
    fn on(&self, route: &J) -> Use {
        let mut with = self.with.clone();
        extend(&mut with, &route["with"]);
        Use { weapon: self.weapon.clone(), info: self.info.clone(), with }
    }
}

/// Every weapon of the package in each way it can be used: as what it is, and thrown.
fn uses(game: &Game) -> Vec<Use> {
    let weapons = &game.rules["definitions"][text(&game.table["weapons"])];
    let mut uses = Vec::new();
    for (weapon, info) in weapons.as_object().expect("weapons") {
        let has = |property: &str| rows(&info["properties"]).iter().any(|held| held == property);
        let ranged = info["kind"] == "ranged";
        let near = if has("reach") { 10 } else { 5 };
        let mut modes = Vec::new();
        if !(ranged && has("thrown")) {
            modes.push(if ranged { ("ranged", "dexterity", 15) } else { ("melee", "strength", near) });
        }
        if has("thrown") {
            modes.push(("thrown", "strength", 15));
        }
        for (mode, ability, distance) in modes {
            uses.push(Use {
                weapon: weapon.clone(),
                info: info.clone(),
                with: json!({"$weapon": weapon, "$mode": mode, "$ability": ability, "$distance": distance,
                             "$nearer": distance - 5, "$reach_end": distance + 5,
                             "$farther": distance + 10, "$size": 2}),
            });
        }
    }
    uses
}

/// A fight in which both characters hold `weapon`, up to the first turn. `knows` says whether they
/// have its mastery.
fn opening(game: &mut Game, weapon: &str, info: &J, with: &J, knows: bool) -> Fight {
    let (mut sheet, mut state) = game.caster.clone();
    extend(&mut sheet, &game.table["sheet"]);
    extend(&mut state, &game.table["state"]);
    sheet["weapon_masteries"] = if knows { json!([weapon]) } else { json!([]) };
    state["resources"]["darts"] = game.table["darts"].clone();
    state["inventory"].as_array_mut().expect("an inventory").retain(|item| item != weapon);
    state["inventory"].as_array_mut().expect("an inventory").push(json!(weapon));
    state["inventory_quantities"][weapon] = json!(2);
    let property = |name: &str| rows(&info["properties"]).iter().any(|held| held == name);
    let both = ["two_handed", "two_handed_unless_mounted", "light"].iter().any(|name| property(name));
    let set = if info["kind"] == "ranged" { "ranged" } else { "melee" };
    state["weapon_sets"]["active_set"] = json!(set);
    state["weapon_sets"][set] = json!({"main_hand": weapon, "off_hand": both.then_some(weapon)});
    let mut fight = Fight {
        saved: [("state", json!({})), ("entities", json!({})), ("combat", json!({}))]
            .map(|(key, value)| (key.to_owned(), value))
            .into(),
        people: People::new(),
    };
    for who in ["hero", "friend"] {
        let id = text(&game.table[who]).to_owned();
        fight.people.insert(id.clone(), sheet.clone());
        fight.saved.get_mut("entities").expect("creatures")[&id] = state.clone();
    }
    shows(&[]);
    let steps = filled(&game.table["opening"], with);
    take(game, &mut fight, &steps).unwrap_or_else(|refusal| panic!("{weapon}, the opening: {refusal}"));
    fight
}

/// End turns until `who`'s next one begins.
fn to_the_turn_of(game: &mut Game, fight: &mut Fight, who: &J) -> Result<(), String> {
    for _ in 0..6 {
        take(game, fight, &game.table["next_turn"].clone())?;
        if fight.at(&game.table["whose_turn"]) == *who {
            return Ok(());
        }
    }
    Err(format!("{who}'s turn never came"))
}

/// Where the creature the attacks are made at stands on the map.
fn place(game: &Game, fight: &Fight) -> [f64; 2] {
    let bodies = fight.at(&game.table["bodies"]);
    let body = rows(&bodies).iter().find(|body| body["id"] == game.table["target"]).expect("on the map");
    [0, 1].map(|axis| body["position"][axis].as_f64().expect("a position"))
}

/// What the attacks have left on the creature they were made at, which stood at `stood`.
fn left(game: &Game, fight: &Fight, stood: [f64; 2]) -> J {
    let creature = &fight.saved["entities"][text(&game.table["target"])];
    let effects: Vec<J> = rows(&fight.at(&game.table["effects"]))
        .iter()
        .filter(|effect| effect["target"] == game.table["target"])
        .map(|effect| json!([effect["kind"], effect["phase"], effect["magnitude"]]))
        .collect();
    #[expect(clippy::cast_possible_truncation, reason = "a distance on a five-foot grid")]
    let moved = (place(game, fight)[0] - stood[0]).abs().max((place(game, fight)[1] - stood[1]).abs()) as i64;
    json!({"effects": effects, "moved": moved,
           "slower": creature[text(&game.table["slower"])].as_i64().unwrap_or(0),
           "conditions": rows(&creature["conditions"])})
}

/// Attack by `route` with a d20 of `roll`, and say what it did: the Hit Points a miss cost, or what
/// a hit left behind.
fn attack(game: &mut Game, used: &Use, route: &J, knows: bool, roll: &str) -> Result<J, String> {
    let mut fight = opening(game, &used.weapon, &used.info, &used.with, knows);
    if fight.at(&game.table["whose_turn"]) != route["turn"] {
        to_the_turn_of(game, &mut fight, &route["turn"])?;
    }
    let dice = game.table["dice"].clone();
    if let J::Array(_) = &route["before"] {
        shows(&[&dice["misses"]]);
        take(game, &mut fight, &filled(&route["before"], &used.with))?;
    }
    let target = text(&game.table["target"]).to_owned();
    let (mut stood, had) = (place(game, &fight), fight.hit_points(&target));
    // An Opportunity Attack is made where the creature's own steps have taken it.
    stood[0] += route["walks"].as_f64().unwrap_or(0.0);
    shows(&[&dice[roll], &dice["fails_the_save"]]);
    take(game, &mut fight, &filled(&route["steps"], &used.with))?;
    let lost = had - fight.hit_points(&target);
    let left = left(game, &fight, stood);
    if roll == "hits" {
        return if lost > 0 { Ok(left) } else { Err("the hit did no damage".into()) };
    }
    if left != game.table["nothing"] {
        return Err(format!("the miss left {left}"));
    }
    Ok(json!(lost))
}

#[test]
fn every_weapons_mastery_works_on_every_way_to_attack() {
    let _turn = TURNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Dice)).expect("no other roll source");
    let mut game = game();
    let (mut wrong, mut played) = (Vec::new(), 0);
    for used in uses(&game) {
        for route in rows(&game.table["routes"].clone()) {
            let fits = rows(&route["modes"]).contains(&used.with["$mode"])
                && (route["property"].is_null()
                    || rows(&used.info["properties"]).contains(&route["property"]));
            if !fits {
                continue;
            }
            let used = used.on(route);
            for (roll, says) in [("misses", "miss"), ("hits", "hit")] {
                let nothing = if says == "miss" { json!(0) } else { game.table["nothing"].clone() };
                let does = &game.table["does"][text(&used.info[text(&game.table["mastery"])])][says];
                let does = if does.is_null() { nothing.clone() } else { does.clone() };
                for (knows, expected) in [(true, does), (false, nothing)] {
                    played += 1;
                    let found = attack(&mut game, &used, route, knows, roll);
                    if found.as_ref() != Ok(&expected) {
                        wrong.push(format!(
                            "{} {}, {}, {roll}, mastery {knows}: {found:?}, not {expected}",
                            used.weapon, used.with["$mode"], route["name"]
                        ));
                    }
                }
            }
        }
    }
    drop(guard);
    assert!(wrong.is_empty(), "{} of {played}:\n{}", wrong.len(), wrong.join("\n"));
    assert!(played > 0, "the package has no weapons");
}

#[test]
fn a_mastery_follows_its_wielders_choice_and_ends_when_it_should() {
    let _turn = TURNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Dice)).expect("no other roll source");
    let mut game = game();
    let mut wrong = Vec::new();
    for case in rows(&game.table["turns_it_down"].clone()) {
        if let Err(why) = plays(&mut game, case) {
            wrong.push(format!("{}: {why}", text(&case["name"])));
        }
    }
    drop(guard);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

fn begun(game: &mut Game, case: &J) -> Fight {
    let weapon = text(&case["weapon"]);
    let info = game.rules["definitions"][text(&game.table["weapons"])][weapon].clone();
    let with = json!({"$distance": 5, "$size": case["size"].as_i64().unwrap_or(2)});
    let mut fight = opening(game, weapon, &info, &with, true);
    let creature = text(&game.table["target"]);
    fight.saved.get_mut("entities").expect("creatures")[creature]["condition_immunities"] =
        json!(rows(&case["immune"]));
    let hero = game.table["hero"].clone();
    if fight.at(&game.table["whose_turn"]) != hero {
        to_the_turn_of(game, &mut fight, &hero).expect("the first turn");
    }
    fight
}

fn plays(game: &mut Game, case: &J) -> Result<(), String> {
    let mut fight = begun(game, case);
    for (index, step) in rows(&case["steps"]).iter().enumerate() {
        if !step["turn"].is_null() {
            to_the_turn_of(game, &mut fight, &step["turn"])?;
        }
        let stood = place(game, &fight);
        let unhurt = step["unhurt"].as_str().map(|who| (who, fight.hit_points(who)));
        shows(&rows(&step["d20"]).iter().collect::<Vec<_>>());
        take(game, &mut fight, &step["take"])?;
        let left_over = D20S.lock().unwrap().len();
        if left_over != 0 {
            return Err(format!("step {index} left {left_over} d20s unrolled"));
        }
        let found = left(game, &fight, stood);
        if found != step["then"] {
            return Err(format!("step {index}: {found}, not {}", step["then"]));
        }
        if let Some((who, had)) = unhurt.filter(|(who, had)| fight.hit_points(who) != *had) {
            return Err(format!(
                "step {index}: {who} had {had} Hit Points and has {}",
                fight.hit_points(who)
            ));
        }
    }
    Ok(())
}

#[test]
fn a_choice_that_is_neither_on_nor_off_is_refused() {
    let _turn = TURNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Dice)).expect("no other roll source");
    let mut game = game();
    let case = game.table["refuses"].clone();
    let mut fight = begun(&mut game, &case);
    let refusal = take(&mut game, &mut fight, &json!([case["step"]])).expect_err("refused");
    drop(guard);
    assert!(refusal.contains(text(&case["says"])), "{refusal}");
}

/// Put another creature beside the one attacked: it's prepared, joins the fight and stands on the
/// map as that one does, at `at`. `toward` is its attitude to the hero, if it's known. `is` changes
/// what the map records of it; null takes a record away.
fn joined_by(opening: &J, first: &str, id: &str, at: &J, toward: Option<&str>, is: &J) -> J {
    let mut steps = opening.as_array().expect("steps").clone();
    let mut prepared = steps.iter().find(|step| step["inputs"]["creature_id"] == first).expect("one").clone();
    prepared["inputs"]["creature_id"] = json!(id);
    prepared["inputs"]["name"] = json!(id);
    let starts = steps.iter_mut().find(|step| step["inputs"]["combatants"].is_array()).expect("a fight");
    starts["inputs"]["combatants"].as_array_mut().expect("combatants").push(json!(id));
    let bodies = starts["inputs"]["combat_scenes"][0]["entities"].as_array_mut().expect("bodies");
    let mut body = bodies.iter().find(|body| body["id"] == first).expect("on the map").clone();
    body["id"] = json!(id);
    body["position"] = at.clone();
    body["metadata"]["participant_ref"] = json!(id);
    extend(&mut body["metadata"], is);
    body["metadata"].as_object_mut().expect("metadata").retain(|_, recorded| !recorded.is_null());
    bodies.push(body);
    if let Some(attitude) = toward {
        let known =
            steps.iter().position(|step| step["inputs"]["actor_state"] == first).expect("an attitude");
        let mut feels = steps[known].clone();
        feels["inputs"]["actor_state"] = json!(id);
        feels["inputs"]["attitude"] = json!(attitude);
        steps.insert(known, feels);
    }
    steps.insert(0, prepared);
    J::Array(steps)
}

/// Play `case` by `route`: after each attack, exactly the creatures it names are hurt, by exactly
/// what the table says, and every d20 it gives is rolled.
fn goes_on(game: &mut Game, used: &Use, route: &J, case: &J) -> Result<(), String> {
    let rule = game.table["goes_on"].clone();
    let (first, beside) = (text(&game.table["target"]).to_owned(), text(&rule["beside"]).to_owned());
    let at = if case["beside_at"].is_null() { &rule["beside_at"] } else { &case["beside_at"] };
    let toward =
        if case["unknown"] == true { None } else { Some(case["toward"].as_str().unwrap_or("hostile")) };
    let plain = (game.table["opening"].clone(), game.table["sheet"].clone());
    let mut joined = joined_by(&plain.0, &first, &beside, at, toward, &J::Null);
    if let J::String(whom) = &case["toward_whom"] {
        for step in joined.as_array_mut().expect("steps") {
            if step["inputs"]["actor_state"] == beside.as_str() {
                step["inputs"]["toward_state"] = json!(whom);
            }
        }
    }
    let mut creatures = vec![first.clone(), beside];
    if !case["third_at"].is_null() {
        let third = text(&rule["third"]).to_owned();
        joined = joined_by(&joined, &first, &third, &case["third_at"], toward, &case["third_is"]);
        creatures.push(third);
    }
    game.table["opening"] = joined;
    extend(&mut game.table["sheet"], &case["sheet"]);
    let mut fight = opening(game, &used.weapon, &used.info, &used.with, true);
    (game.table["opening"], game.table["sheet"]) = plain;
    let lost = if case["lost"].is_null() { &rule["lost"] } else { &case["lost"] };
    OTHER_DICE.store(case["other_dice"].as_i64().unwrap_or(1), Relaxed);
    let played = attacks_of(game, &mut fight, used, route, case, &creatures, lost);
    OTHER_DICE.store(1, Relaxed);
    played
}

/// The attacks of `case`, one after another. One made `again` repeats only the attack itself, not
/// what leads up to it.
fn attacks_of(
    game: &mut Game,
    fight: &mut Fight,
    used: &Use,
    route: &J,
    case: &J,
    creatures: &[String],
    loses: &J,
) -> Result<(), String> {
    if fight.at(&game.table["whose_turn"]) != route["turn"] {
        to_the_turn_of(game, fight, &route["turn"])?;
    }
    for (index, attack) in rows(&case["attacks"]).iter().enumerate() {
        if !attack["turn"].is_null() {
            to_the_turn_of(game, fight, &attack["turn"])?;
        }
        let mut steps = filled(&route["steps"], &used.with);
        if attack["with"].is_object() {
            let made = steps.as_array_mut().and_then(|steps| steps.last_mut()).expect("the attack");
            extend(&mut made["inputs"], &attack["with"]);
        }
        if attack["again"] == true {
            steps = json!([rows(&steps).last()]);
        }
        let had: Vec<i64> = creatures.iter().map(|who| fight.hit_points(who)).collect();
        shows(&rows(&attack["d20"]).iter().collect::<Vec<_>>());
        let taken = take(game, fight, &steps);
        if attack["refuses"].is_array() {
            let refusal = taken.err().ok_or(format!("attack {index} wasn't refused"))?;
            if !rows(&attack["refuses"]).iter().all(|says| refusal.contains(text(says))) {
                return Err(format!("attack {index}: {refusal}"));
            }
            continue;
        }
        taken?;
        let left_over = D20S.lock().unwrap().len();
        if left_over != 0 {
            return Err(format!("attack {index} left {left_over} d20s unrolled"));
        }
        for (who, had) in creatures.iter().zip(had) {
            let hurt = rows(&attack["hurt"]).iter().any(|named| named == who);
            let expected = if hurt { loses[who].as_i64().expect("what it loses") } else { 0 };
            let lost = had - fight.hit_points(who);
            if lost != expected {
                return Err(format!("attack {index}: {who} lost {lost}, not {expected}"));
            }
        }
    }
    Ok(())
}

#[test]
fn a_hit_goes_on_to_a_second_creature_when_the_weapon_lets_it() {
    let _turn = TURNS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Dice)).expect("no other roll source");
    let mut game = game();
    let rule = game.table["goes_on"].clone();
    let (mut wrong, mut played) = (Vec::new(), 0);
    for used in uses(&game) {
        if used.info[text(&game.table["mastery"])] != rule["mastery"] {
            continue;
        }
        for route in rows(&game.table["routes"].clone()) {
            if !rows(&route["modes"]).contains(&used.with["$mode"]) || !route["property"].is_null() {
                continue;
            }
            let used = used.on(route);
            for case in rows(&rule["cases"]) {
                // An attack that asks for something of its own, or follows another in the turn, is
                // one the wielder takes on their turn.
                if case["asks"] == true && route["turn"] != game.table["hero"] {
                    continue;
                }
                // A route that rolls other dice for the case, or answers it otherwise.
                let other = !case["only_by"].is_null() && case["only_by"] != route["name"];
                let elsewhere = !case["weapon"].is_null() && case["weapon"] != used.weapon.as_str();
                if other || elsewhere || case["not_by"] == route["name"] {
                    continue;
                }
                played += 1;
                if let Err(why) = goes_on(&mut game, &used, route, case) {
                    wrong.push(format!("{}, {}, {}: {why}", used.weapon, route["name"], case["name"]));
                }
            }
        }
    }
    drop(guard);
    assert!(wrong.is_empty(), "{} of {played}:\n{}", wrong.len(), wrong.join("\n"));
    assert!(played > 0, "no weapon of the package goes on to a second creature");
}
