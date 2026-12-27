//! Every spell the rules recommend for a companion's level can be cast.
//!
//! The lists come from the package. Who is where and what the caster knows come from
//! `vectors/first_spell_clock.json`; `vectors/recommended_spells.json` adds what a spell needs named.

#[path = "table_play/mod.rs"]
#[expect(dead_code, reason = "the list of the spells that last is for the other tests that play a rule")]
mod table_play;

use serde_json::{json, Value as J};
use std::collections::BTreeSet;
use table_play::{extend, read_json, read_text, rows, text, Game, People, Saved};

/// The lowest roll every time, so a creature asked for a save fails it.
struct Lowest;

impl sylvia_engine::dice::RollSource for Lowest {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(a)
    }
}

/// Cast `spell` in the first opening, at the first aim, that allows it; or say why each refused.
fn cast(game: &mut Game, vectors: &J, spell: &str, start: &Saved) -> Result<(), String> {
    let (data, state, slot) = game.caster_of(spell);
    let caster = text(&game.table["caster"]).to_owned();
    let mut start = start.clone();
    let creatures = start.get_mut("entities").expect("creatures");
    creatures[&caster] = state;
    for (creature, fields) in vectors["before"][spell].as_object().into_iter().flatten() {
        extend(&mut creatures[creature], fields);
    }
    let people = People::from([(caster.clone(), data)]);
    let definitions = text(&game.table["spells"]["definitions"]).to_owned();
    let casting_time = game.rules["definitions"][&definitions][spell]["casting_time"].clone();
    let mut refusals = BTreeSet::new();
    for opening in rows(&game.table["openings"].clone()) {
        let mut opened = start.clone();
        for step in rows(&opening["steps"]) {
            let action = text(&step["action"]);
            opened = game
                .run(action, &opened, &people, &step["inputs"])
                .unwrap_or_else(|refusal| panic!("{spell}, {action}: {refusal}"));
        }
        let casts = &opening["casts"];
        let steps = casting_steps(casts, &casting_time);
        for aim in rows(&game.table["aims"].clone()) {
            let mut held = Ok(opened.clone());
            for step in rows(steps) {
                let action = text(&step["action"]);
                let mut inputs = json!({"caster_state": caster});
                if step["names_spell"] == true {
                    extend(&mut inputs, &game.facts(action));
                    extend(&mut inputs, &json!({"caster": caster, "spell": spell, "slot_resource": slot}));
                    extend(&mut inputs, &game.table["given"]);
                    extend(&mut inputs, aim);
                    extend(&mut inputs, &game.table["choices"][spell]);
                    extend(&mut inputs, &vectors["choices"][spell]);
                    game.only_declared(action, &mut inputs);
                } else {
                    extend(&mut inputs, &step["inputs"]);
                }
                held = held.and_then(|held| game.run(action, &held, &people, &inputs));
            }
            match held {
                Ok(_) => return Ok(()),
                Err(refusal) => refusals.insert(format!("  {refusal}")),
            };
        }
    }
    Err(refusals.into_iter().collect::<Vec<_>>().join("\n"))
}

/// The spells the lists of every class name, a land's included, and the options that are not spells or
/// values on the sheet.
fn recommended(lists: &J, vectors: &J, definitions: &J) -> (BTreeSet<String>, BTreeSet<String>) {
    let lands = &vectors["lands"];
    let named = |list: &J| rows(list).iter().map(|id| text(id).to_owned()).collect::<Vec<_>>();
    let is = |part: &str, key: &str| rows(&vectors[part]).iter().any(|listed| listed == key);
    let (mut spells, mut options) = (BTreeSet::new(), BTreeSet::new());
    let classes = lists.as_object().expect("a list for each class").values();
    for (key, list) in classes.filter_map(|class| class["choices"].as_object()).flatten() {
        if is("spells", key) {
            spells.extend(named(list));
        } else if lands["list"] == *key {
            for land in rows(list) {
                let source = text(&definitions[text(&lands["sources"])][text(land)]);
                spells.extend(named(&definitions[text(&lands["spells"])][source]));
            }
        } else if !is("sheet", key) {
            options.extend(named(list));
        }
    }
    (spells, options)
}

/// What a casting of this length takes.
fn casting_steps<'a>(casts: &'a J, casting_time: &J) -> &'a J {
    casting_time.as_str().and_then(|time| casts.get(time)).unwrap_or(&casts["any"])
}

#[test]
fn every_recommended_spell_can_be_cast() {
    let vectors = read_json("crates/sylvia-app/tests/vectors/recommended_spells.json");
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Lowest)).expect("no other roll source");
    let mut game = Game::new(read_json(text(&vectors["table"])));
    let mut start: Saved = [("state", json!({})), ("entities", json!({})), ("combat", json!({}))]
        .map(|(key, value)| (key.to_owned(), value))
        .into();
    for id in rows(&game.table["companions"]) {
        start.get_mut("entities").expect("creatures")[text(id)] = game.caster.1.clone();
    }
    for step in rows(&game.table["setup"].clone()) {
        start = game
            .run(text(&step["action"]), &start, &People::new(), &step["inputs"])
            .unwrap_or_else(|refusal| panic!("setup {}: {refusal}", step["action"]));
    }
    let lists = game.rules["definitions"][text(&vectors["recommended"])].clone();
    let (spells, options) = recommended(&lists, &vectors, &game.rules["definitions"]);
    let known: Vec<&J> = ["through", "played"].iter().flat_map(|part| rows(&vectors[part])).collect();
    let unplayed: Vec<_> =
        options.iter().filter(|option| !known.iter().any(|known| text(known) == *option)).collect();
    assert!(unplayed.is_empty(), "nothing plays {unplayed:?}");
    assert!(!spells.is_empty(), "the rules recommend no spell");
    let unused: Vec<&String> =
        vectors["choices"].as_object().into_iter().flatten().map(|(spell, _)| spell).collect();
    let unused: Vec<_> = unused.into_iter().filter(|spell| !spells.contains(*spell)).collect();
    assert!(unused.is_empty(), "nobody recommends {unused:?}");
    let answers = vectors["answers"].as_object().expect("the spells that answer something");
    let plays = read_text("crates/sylvia-owner/tests/srd_lite_scenarios.rs");
    let gone: Vec<_> =
        answers.values().filter(|play| !plays.contains(&format!("fn {}()", text(play)))).collect();
    assert!(gone.is_empty(), "no scenario is called {gone:?}");
    let refused: Vec<String> = spells
        .iter()
        .filter(|spell| !answers.contains_key(*spell))
        .filter_map(|spell| {
            let refusals = cast(&mut game, &vectors, spell, &start).err()?;
            Some(format!("{spell} was never cast:\n{refusals}"))
        })
        .collect();
    let mut back = Vec::new();
    for (spell, issue) in vectors["removed"].as_object().expect("the spells taken off the lists") {
        eprintln!("not recommended until {} is fixed: {spell}", text(issue));
        assert!(!spells.contains(spell), "{spell} is on a list and among the removed ones");
        if cast(&mut game, &vectors, spell, &start).is_ok() {
            back.push(spell);
        }
    }
    drop(guard);
    assert!(back.is_empty(), "these can be cast now, so they go back on their lists: {back:?}");
    assert!(refused.is_empty(), "{} of {} refused\n{}", refused.len(), spells.len(), refused.join("\n"));
}
