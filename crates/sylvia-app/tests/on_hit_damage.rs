//! Damage a spell adds to each hit is added once however the hit is made, and a marked creature's
//! fall to 0 Hit Points is recorded whatever dropped it.
//!
//! `vectors/on_hit_damage.json` lists the ways to hit and the ways to drop a creature. Which spells
//! add damage to a hit isn't listed: each lasting spell is cast, and the ones that make an Unarmed
//! Strike hurt more are the ones that do.

#[path = "table_play/mod.rs"]
mod table_play;

use serde_json::{json, Value as J};
use table_play::{extend, read_json, rows, text, Game, People, Saved};

/// Every d20 shows 15, which hits; every other die shows this number, or its highest.
struct Hits(i128);

impl sylvia_engine::dice::RollSource for Hits {
    fn randint(&mut self, a: i128, b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(if b == 20 { 15 } else { self.0.clamp(a, b) })
    }
}

/// The dice are the process's, so the tests that roll them take turns.
static DICE: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// A fight as it stands, and the sheets of those in it.
#[derive(Clone)]
struct Fight {
    saved: Saved,
    people: People,
}

impl Fight {
    /// What `path` names in the saved values; `*` stands for the last entry.
    fn at(&self, path: &J) -> J {
        let mut names = rows(path).iter().map(text);
        let mut value = self.saved[names.next().expect("a path")].clone();
        for name in names {
            value = match (&value, name) {
                (J::Array(items), "*") => items.last().cloned().unwrap_or(J::Null),
                (J::Object(fields), "*") => fields.keys().next_back().map_or(J::Null, |key| json!(key)),
                _ => value[name].clone(),
            };
        }
        value
    }

    fn hit_points(&self, creature: &str) -> i64 {
        let held = &self.saved["entities"][creature];
        held["hp"].as_i64().expect("Hit Points") + held["temp_hp"].as_i64().unwrap_or(0)
    }
}

/// A `Game` with the table both files give: the shared one, and this test's own on top.
fn game() -> Game {
    let own = read_json("crates/sylvia-app/tests/vectors/on_hit_damage.json");
    let mut table = read_json(text(&own["shares"]));
    extend(&mut table, &own);
    Game::new(table)
}

/// What `step` tells its action: the facts a cast needs, its own inputs, and the saved values it names.
fn inputs_of(game: &mut Game, fight: &Fight, step: &J) -> J {
    let action = text(&step["action"]);
    let mut inputs = json!({});
    if let Some(by) = step["casts_as"].as_str() {
        inputs = game.facts(action);
        extend(&mut inputs, &json!({"caster": by, "caster_state": by}));
        extend(&mut inputs, &game.table["given"]);
    }
    extend(&mut inputs, &step["inputs"]);
    for (input, path) in step["from_saved"].as_object().into_iter().flatten() {
        inputs[input] = fight.at(path);
    }
    inputs
}

/// Take `steps`, each settled before the next.
fn take(game: &mut Game, fight: &mut Fight, steps: &J) -> Result<(), String> {
    for step in rows(steps) {
        let mut inputs = inputs_of(game, fight, step);
        for _ in 0..step["times"].as_u64().unwrap_or(1) {
            run(game, fight, text(&step["action"]), &mut inputs)?;
            settle(game, fight)?;
            take(game, fight, &step["then"])?;
        }
    }
    Ok(())
}

fn run(game: &mut Game, fight: &mut Fight, action: &str, inputs: &mut J) -> Result<(), String> {
    game.only_declared(action, inputs);
    fight.saved = game
        .run(action, &fight.saved, &fight.people, inputs)
        .map_err(|refusal| format!("{action}: {refusal}"))?;
    Ok(())
}

/// Finish every action that waits on an answer. A stage the table names has an answer of its own.
fn settle(game: &mut Game, fight: &mut Fight) -> Result<(), String> {
    let settle = game.table["settle"].clone();
    for _ in 0..8 {
        let waiting = fight.at(&settle["waiting"]);
        if waiting.is_null() {
            return Ok(());
        }
        let stage = &fight.at(&settle["held"])[text(&waiting)][text(&settle["stage"])];
        let answer = stage.as_str().map_or(&J::Null, |stage| &settle["stages"][stage]);
        let step = if answer.is_null() { &settle } else { answer };
        let mut inputs = inputs_of(game, fight, step);
        inputs[text(&settle["input"])] = waiting;
        run(game, fight, text(&step["action"]), &mut inputs)?;
    }
    Err("an action never finished".into())
}

/// The fight begun, with a caster who knows `spell`: the fight, and the caster's slot for the spell.
fn opening(game: &mut Game, spell: &str) -> (Fight, String) {
    let (mut sheet, mut state, slot) = game.caster_of(spell);
    let party = game.table["party"].clone();
    let (own_sheet, own_state) = game.caster.clone();
    let mut fight = Fight {
        saved: [("state", json!({})), ("entities", json!({})), ("combat", json!({}))]
            .map(|(key, value)| (key.to_owned(), value))
            .into(),
        people: People::new(),
    };
    for (id, member) in party.as_object().expect("the party") {
        let knows_spell = game.table["caster"] == json!(id);
        let (sheet, state) = if knows_spell {
            (&mut sheet, &mut state)
        } else {
            (&mut own_sheet.clone(), &mut own_state.clone())
        };
        takes_levels(sheet, &member["classes"]);
        for grant in rows(&member["grants"]) {
            learns(game, sheet, state, grant);
        }
        for resource in ["resources", "resource_maxima"] {
            extend(&mut state[resource], &member["slots"]);
        }
        extend(sheet, &member["sheet"]);
        extend(state, &member["state"]);
        fight.people.insert(id.clone(), sheet.clone());
        fight.saved.get_mut("entities").expect("creatures")[id] = state.clone();
    }
    let opening = game.table["opening"].clone();
    take(game, &mut fight, &opening).unwrap_or_else(|refusal| panic!("{spell}, the opening: {refusal}"));
    (fight, slot)
}

/// A level 20 character with `others` as levels in other classes and the rest in their first.
fn takes_levels(sheet: &mut J, others: &J) {
    let classes = sheet["classes"].as_array_mut().expect("classes");
    classes.truncate(1);
    let mut left = 20;
    for (class, level) in others.as_object().into_iter().flatten() {
        if classes[0]["id"] != json!(class) {
            left -= level.as_i64().expect("a class level");
            classes.push(json!({"id": class, "level": level}));
        }
    }
    classes[0]["level"] = json!(left);
    sheet["level"] = json!(20);
}

/// Teach the spells of `grant`, beside what its source has taught already.
fn learns(game: &Game, sheet: &mut J, state: &mut J, grant: &J) {
    let grants = sheet["spellcasting_grants"].as_array_mut().expect("grants");
    let held = grants.iter().position(|held| held["source"] == grant["source"]).unwrap_or_else(|| {
        let ability = &game.rules["definitions"][text(&game.table["spells"]["sources"])]
            [text(&grant["source"])]["ability"];
        grants.push(json!({"source": grant["source"], "ability": ability, "spells": []}));
        grants.len() - 1
    });
    for spell in rows(&grant["spells"]) {
        let known = grants[held]["spells"].as_array_mut().expect("spells");
        if !known.contains(spell) {
            known.push(spell.clone());
            state["prepared_spells"].as_array_mut().expect("prepared spells").push(spell.clone());
            game.carries_the_materials(state, text(spell));
        }
    }
}

/// The fight with `spell` on `target`, or on whomever it can be cast.
fn cast(game: &mut Game, spell: &str, target: &str) -> Result<Fight, String> {
    let (fight, slot) = opening(game, spell);
    let mut refusals = Vec::new();
    let aims = [vec![json!({"target": target})], rows(&game.table["aims"]).to_vec()].concat();
    for aim in aims {
        let mut inputs = json!({"spell": spell, "slot_resource": slot});
        extend(&mut inputs, &aim);
        extend(&mut inputs, &game.table["choices"][spell]);
        let step = json!([{"action": "cast_spell", "casts_as": game.table["caster"], "inputs": inputs}]);
        let mut held = fight.clone();
        match take(game, &mut held, &step) {
            Ok(()) => return Ok(held),
            Err(refusal) => refusals.push(format!("{aim}: {refusal}")),
        }
    }
    Err(refusals.join("\n"))
}

/// The Hit Points `steps` cost the target when they start from `fight`.
fn cost(game: &mut Game, mut fight: Fight, steps: &J) -> Result<i64, String> {
    let target = text(&game.table["target"]).to_owned();
    let before = fight.hit_points(&target);
    take(game, &mut fight, steps)?;
    Ok(before - fight.hit_points(&target))
}

/// A spell that changes what a hit costs its target: the fight with it and without it, and the
/// Hit Points it adds to a hit with a weapon and to an Unarmed Strike.
struct OnHit {
    spell: String,
    with: Fight,
    without: Fight,
    weapon: i64,
    any: i64,
}

impl OnHit {
    /// The two fights after the turns `routes` begin with, and what each route then adds.
    fn adds<const N: usize>(
        &self,
        game: &mut Game,
        first: &J,
        routes: [&J; N],
    ) -> Result<[Result<i64, String>; N], String> {
        let (mut with, mut without) = (self.with.clone(), self.without.clone());
        take(game, &mut with, first)?;
        take(game, &mut without, first)?;
        Ok(routes.map(|route| {
            let steps = &route["steps"];
            Ok(cost(game, with.clone(), steps)? - cost(game, without.clone(), steps)?)
        }))
    }
}

/// Every lasting spell that adds to a hit, found once for the tests that ask.
fn on_hit_spells(game: &mut Game) -> &'static [OnHit] {
    static FOUND: std::sync::OnceLock<Vec<OnHit>> = std::sync::OnceLock::new();
    FOUND.get_or_init(|| find_on_hit_spells(game))
}

fn find_on_hit_spells(game: &mut Game) -> Vec<OnHit> {
    let target = text(&game.table["target"]).to_owned();
    let compared = game.table["compared_to"].clone();
    let route = |name: &J| {
        let route = rows(&game.table["routes"]).iter().find(|route| route["name"] == *name);
        route.expect("a route to compare the others to").clone()
    };
    let (weapon, any) = (route(&compared["weapon"]), route(&compared["any"]));
    assert_eq!(weapon["first"], any["first"], "the two are played from the same turn");
    let mut found = Vec::new();
    for (spell, _) in game.lasting_spells() {
        let with = match cast(game, &spell, &target) {
            Ok(fight) => fight,
            Err(refusal) => {
                println!("{spell} isn't cast in a fight: {refusal}");
                continue;
            }
        };
        let without = opening(game, &spell).0;
        let mut on_hit = OnHit { spell, with, without, weapon: 0, any: 0 };
        let [weapon, any] = on_hit
            .adds(game, &weapon["first"], [&weapon, &any])
            .unwrap_or_else(|refusal| panic!("{}, the turns before the hit: {refusal}", on_hit.spell));
        println!("{} adds {weapon:?} to a weapon's hit and {any:?} to an Unarmed Strike's", on_hit.spell);
        (on_hit.weapon, on_hit.any) = (weapon.unwrap_or(0).max(0), any.unwrap_or(0).max(0));
        if (on_hit.weapon, on_hit.any) != (0, 0) {
            found.push(on_hit);
        }
    }
    found
}

/// Each spell that adds damage to a hit adds it once, on every way to hit.
#[test]
fn a_spells_damage_on_a_hit_is_added_once_on_every_route() {
    let _turn = DICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Hits(1))).expect("no other roll source");
    let mut game = game();
    let mut wrong = Vec::new();
    let on_hit = on_hit_spells(&mut game);
    for on_hit in on_hit {
        for route in rows(&game.table["routes"].clone()) {
            let expected = if route["weapon"] == true {
                on_hit.weapon
            } else {
                on_hit.any * route["hits"].as_i64().unwrap_or(1)
            };
            let found = if expected == 0 {
                Ok(0)
            } else {
                on_hit.adds(&mut game, &route["first"], [route]).and_then(|[added]| added)
            };
            if found != Ok(expected) {
                wrong.push(format!("{}, {}: {found:?}, not {expected}", on_hit.spell, route["name"]));
            }
        }
    }
    drop(guard);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(on_hit.iter().any(|on_hit| on_hit.any != 0), "no spell adds damage to every hit");
}

/// A mark's die meets the creature's defenses against the mark's own damage type, lasting spells
/// included: Resistance first, then Vulnerability.
#[test]
fn a_marks_die_meets_the_creatures_defenses() {
    let _turn = DICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Hits(1))).expect("no other roll source");
    let mut game = game();
    let on_hit = on_hit_spells(&mut game);
    drop(guard);
    let _guard = sylvia_engine::dice::install_roll_source(Box::new(Hits(5))).expect("no other roll source");
    let names = game.table["defended_routes"].clone();
    let routes: Vec<J> = rows(&game.table["routes"])
        .iter()
        .filter(|route| rows(&names).contains(&route["name"]))
        .cloned()
        .collect();
    assert_eq!(routes.len(), rows(&names).len(), "every route is one of the ways to hit");
    let marks: Vec<&OnHit> = on_hit.iter().filter(|on_hit| on_hit.any != 0).collect();
    assert!(!marks.is_empty(), "no spell adds damage to every hit");
    let mut wrong = Vec::new();
    for mark in marks {
        for defense in rows(&game.table["defenses"].clone()) {
            for route in &routes {
                let found = defended(&mut game, mark, defense, route);
                let meets = defense["only"].is_null() || {
                    let immune = json!({"state": {"damage_immunities": [defense["only"]]}});
                    defended(&mut game, mark, &immune, route) == Ok(0)
                };
                let expected = if meets { defense["leaves"].as_i64().expect("a number") } else { 5 };
                if found != Ok(expected) {
                    wrong.push(format!(
                        "{}, {}, {}: {found:?}, not {expected}",
                        mark.spell, defense["name"], route["name"]
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// What a mark adds to a hit by `route` on a creature with `defense`.
fn defended(game: &mut Game, mark: &OnHit, defense: &J, route: &J) -> Result<i64, String> {
    let target = text(&game.table["target"]).to_owned();
    let mut fights = [mark.with.clone(), mark.without.clone()];
    for fight in &mut fights {
        let creature = &mut fight.saved.get_mut("entities").expect("creatures")[&target];
        extend(creature, &defense["state"]);
        take(game, fight, &defense["steps"])?;
    }
    let [with, without] = fights;
    let guarded = OnHit { spell: mark.spell.clone(), with, without, weapon: mark.weapon, any: mark.any };
    guarded.adds(game, &route["first"], [route]).and_then(|[added]| added)
}

/// Whatever drops a marked creature to 0 Hit Points, the spell on it can move on the caster's next
/// turn; before that it can't.
#[test]
fn a_mark_can_move_whatever_dropped_the_creature() {
    let _turn = DICE.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Hits(1))).expect("no other roll source");
    let mut game = game();
    let mut wrong = Vec::new();
    let marks: Vec<&str> = on_hit_spells(&mut game)
        .iter()
        .filter(|on_hit| on_hit.any != 0)
        .map(|on_hit| on_hit.spell.as_str())
        .collect();
    for spell in &marks {
        if let Err(why) = the_mark_stays(&mut game, spell) {
            wrong.push(format!("{spell}: {why}"));
        }
        for kill in rows(&game.table["kills"].clone()) {
            if let Err(why) = the_mark_moves(&mut game, spell, kill) {
                wrong.push(format!("{spell}, {}: {why}", kill["name"]));
            }
        }
    }
    drop(guard);
    assert!(wrong.is_empty() && !marks.is_empty(), "{}", wrong.join("\n"));
}

/// While the marked creature stands, the mark can't move on the caster's next turn.
fn the_mark_stays(game: &mut Game, spell: &str) -> Result<(), String> {
    let target = text(&game.table["target"]).to_owned();
    let mut fight = cast(game, spell, &target)?;
    to_the_casters_turn(game, &mut fight)?;
    match take(game, &mut fight, &json!([game.table["move"].clone()])) {
        Ok(()) => Err("the mark moved while the creature stood".into()),
        Err(_) => Ok(()),
    }
}

fn the_mark_moves(game: &mut Game, spell: &str, kill: &J) -> Result<(), String> {
    let target = kill["target"].as_str().unwrap_or(text(&game.table["target"])).to_owned();
    let mut fight = cast(game, spell, &target)?;
    take(game, &mut fight, &kill["first"])?;
    fight.saved.get_mut("entities").expect("creatures")[&target]["hp"] = kill["hit_points"].clone();
    take(game, &mut fight, &kill["steps"])?;
    let left = fight.hit_points(&target);
    if left != 0 {
        return Err(format!("the creature still has {left} Hit Points"));
    }
    to_the_casters_turn(game, &mut fight)?;
    take(game, &mut fight, &json!([game.table["move"].clone()]))
}

/// End turns until the caster's next one begins.
fn to_the_casters_turn(game: &mut Game, fight: &mut Fight) -> Result<(), String> {
    for _ in 0..8 {
        take(game, fight, &game.table["next_turn"].clone())?;
        if fight.at(&game.table["whose_turn"]) == game.table["caster"] {
            return Ok(());
        }
    }
    Err("the caster's turn never came".into())
}

/// Every procedure that takes Hit Points away looks, once and afterwards, for a mark on a creature
/// at 0.
#[test]
fn every_way_of_dealing_damage_looks_for_a_mark_at_0() {
    let game = game();
    let (takes, looks) = (text(&game.table["takes_hit_points"]), text(&game.table["looks_for_a_mark"]));
    let mut ways = 0;
    for (name, procedure) in game.rules["tools"].as_object().expect("the rules' procedures") {
        let effects = rows(&procedure["effects"]);
        let taken = effects.iter().position(|effect| count(effect, &|step| !step[takes].is_null()) > 0);
        let calls = count(&procedure["effects"], &|step| step["call"] == looks);
        let last = effects.iter().rposition(|effect| effect["call"] == looks);
        match taken {
            None => assert_eq!(calls, 0, "{name} takes no Hit Points away and looks for a mark at 0"),
            Some(_) => {
                ways += 1;
                assert!(calls == 1 && last > taken, "{name} looks {calls} times for a mark at 0");
            }
        }
    }
    assert!(ways > 0, "no procedure takes Hit Points away");
}

/// How many steps in `value` are the kind `is` tells.
fn count(value: &J, is: &dyn Fn(&J) -> bool) -> usize {
    match value {
        J::Object(fields) => {
            usize::from(is(value)) + fields.values().map(|part| count(part, is)).sum::<usize>()
        }
        J::Array(items) => items.iter().map(|part| count(part, is)).sum(),
        _ => 0,
    }
}
