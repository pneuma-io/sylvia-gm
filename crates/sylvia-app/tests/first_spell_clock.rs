//! Every spell that lasts, cast as a new campaign's first action, gets a real end time.
//!
//! The rules' clock has no value until something starts it. A cast that reads it first saves a
//! sum it couldn't work out, as text, and the spell ends early. The spells come from the package's
//! own table; `vectors/first_spell_clock.json` holds what a table would know when it casts one
//! (who is where, what the caster aims at) and the few spells that need a choice of their own.

#[path = "table_play/mod.rs"]
mod table_play;

use serde_json::{json, Value as J};
use table_play::{extend, read_json, rows, text, Game, People, Saved};

/// The lowest roll every time, so a creature asked for a save fails it.
struct Lowest;

impl sylvia_engine::dice::RollSource for Lowest {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(a)
    }
}

impl Game {
    /// Cast `spell` first thing, in the first opening that allows it: what the campaign holds
    /// then, or every refusal.
    fn cast(&mut self, spell: &str, duration: &J, start: &Saved) -> Result<Saved, String> {
        let (data, state, slot) = self.caster_of(spell);
        let caster = text(&self.table["caster"]).to_owned();
        let mut start = start.clone();
        start.get_mut("entities").expect("creatures")[&caster] = state;
        let people = People::from([(caster, data)]);
        let mut refusals = Vec::new();
        for opening in rows(&self.table["openings"].clone()) {
            let mut saved = start.clone();
            for step in rows(&opening["steps"]) {
                let action = text(&step["action"]);
                saved = self
                    .run(action, &saved, &people, &step["inputs"])
                    .unwrap_or_else(|refusal| panic!("{spell}, {action}: {refusal}"));
            }
            self.clock_has_not_started(&saved);
            let casts = &opening["casts"];
            let steps = casts.get(text(&duration["casting_time"])).unwrap_or(&casts["any"]);
            match self.cast_at_anyone(spell, (&people, &slot), &saved, steps) {
                Ok(after) => return Ok(after),
                Err(refused) => refusals.extend(refused),
            }
        }
        Err(refusals.join("\n"))
    }

    fn clock_has_not_started(&self, saved: &Saved) {
        let clock = text(&self.table["clock_field"]);
        assert!(saved["state"].get(clock).is_none_or(J::is_null), "the clock runs: {}", saved["state"]);
    }

    /// Take `steps` to cast `spell` from `saved`, at each aim until one lasts.
    fn cast_at_anyone(
        &mut self,
        spell: &str,
        (people, slot): (&People, &str),
        saved: &Saved,
        steps: &J,
    ) -> Result<Saved, Vec<String>> {
        let caster = text(&self.table["caster"]).to_owned();
        let mut refusals = Vec::new();
        for aim in rows(&self.table["aims"].clone()) {
            let mut held = Ok(saved.clone());
            for step in rows(steps) {
                let action = text(&step["action"]);
                let mut inputs = json!({"caster_state": caster});
                if step["names_spell"] == true {
                    extend(&mut inputs, &self.facts(action));
                    extend(&mut inputs, &json!({"caster": caster, "spell": spell, "slot_resource": slot}));
                    extend(&mut inputs, &self.table["given"]);
                    extend(&mut inputs, aim);
                    extend(&mut inputs, &self.table["choices"][spell]);
                    self.only_declared(action, &mut inputs);
                } else {
                    extend(&mut inputs, &step["inputs"]);
                }
                held = held.and_then(|held| self.run(action, &held, people, &inputs));
            }
            match held {
                Ok(after) if !ends(&after, text(&self.table["end_field"])).is_empty() => return Ok(after),
                Ok(_) => refusals.push(format!("  {aim}: cast, and nothing lasts")),
                Err(refusal) => refusals.push(format!("  {aim}: {refusal}")),
            }
        }
        refusals.dedup_by(|a, b| {
            a.split_once(": ").map(|row| row.1.to_owned()) == b.split_once(": ").map(|row| row.1.to_owned())
        });
        Err(refusals)
    }
}

/// Every saved field whose name ends in `suffix`, with its path.
fn fields(value: &J, suffix: &str, path: &str, found: &mut Vec<(String, J)>) {
    match value {
        J::Object(fields_of) => {
            for (name, value) in fields_of {
                let path = format!("{path}.{name}");
                if name.ends_with(suffix) {
                    found.push((path.clone(), value.clone()));
                }
                fields(value, suffix, &path, found);
            }
        }
        J::Array(items) => {
            for (index, value) in items.iter().enumerate() {
                fields(value, suffix, &format!("{path}.{index}"), found);
            }
        }
        _ => {}
    }
}

fn ends(saved: &Saved, suffix: &str) -> Vec<(String, J)> {
    let mut found = Vec::new();
    for (key, value) in saved {
        fields(value, suffix, key, &mut found);
    }
    found.retain(|(_, value)| !value.is_null());
    found
}

/// Each spell with a duration, cast before anything else has happened, ends at a time the clock
/// can reach.
#[test]
fn a_campaigns_first_spell_has_an_end_time() {
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Lowest)).expect("no other roll source");
    let mut game = Game::new(read_json("crates/sylvia-app/tests/vectors/first_spell_clock.json"));
    let mut opening: Saved = [("state", json!({})), ("entities", json!({})), ("combat", json!({}))]
        .map(|(key, value)| (key.to_owned(), value))
        .into();
    let caster_state = game.caster.1.clone();
    for id in rows(&game.table["companions"]) {
        opening.get_mut("entities").expect("creatures")[text(id)] = caster_state.clone();
    }
    for step in rows(&game.table["setup"].clone()) {
        opening = game
            .run(text(&step["action"]), &opening, &People::new(), &step["inputs"])
            .unwrap_or_else(|refusal| panic!("setup {}: {refusal}", step["action"]));
    }
    let suffix = text(&game.table["end_field"]).to_owned();
    let left_out = game.table["left_out"].clone();
    let spells = game.lasting_spells();
    let (mut cast, mut wrong) = (0, Vec::new());
    for (spell, definition) in &spells {
        if left_out.get(spell).is_some() {
            continue;
        }
        match game.cast(spell, definition, &opening) {
            Err(refusals) => wrong.push(format!("{spell} was never cast:\n{refusals}")),
            Ok(after) => {
                cast += 1;
                let text_times: Vec<String> = ends(&after, &suffix)
                    .iter()
                    .filter(|(_, end)| !end.is_number())
                    .map(|(path, end)| format!("  {path} = {end}"))
                    .collect();
                if !text_times.is_empty() {
                    wrong.push(format!("{spell} ends at no time:\n{}", text_times.join("\n")));
                }
            }
        }
    }
    drop(guard);
    let stale: Vec<&String> = ["left_out", "choices"]
        .iter()
        .flat_map(|list| game.table[*list].as_object().into_iter().flatten().map(|(spell, _)| spell))
        .filter(|spell| !spells.iter().any(|(id, _)| id == *spell))
        .collect();
    assert!(stale.is_empty(), "the test's table names spells that don't last: {stale:?}");
    assert!(wrong.is_empty(), "{cast} of {} spells are right; wrong:\n{}", spells.len(), wrong.join("\n"));
    println!("{cast} spells cast first, each with an end time");
}
