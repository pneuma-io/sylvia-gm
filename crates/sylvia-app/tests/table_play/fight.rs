//! A fight a [`Game`] runs one step after another, each settled before the next.

use crate::table_play::{extend, rows, text, Game, People, Saved};
use serde_json::{json, Value as J};

/// A fight as it stands, and the sheets of those in it.
#[derive(Clone)]
pub struct Fight {
    pub saved: Saved,
    pub people: People,
}

impl Fight {
    /// What `path` names in the saved values; `*` stands for the last entry.
    pub fn at(&self, path: &J) -> J {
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

    pub fn hit_points(&self, creature: &str) -> i64 {
        let held = &self.saved["entities"][creature];
        held["hp"].as_i64().expect("Hit Points") + held["temp_hp"].as_i64().unwrap_or(0)
    }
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
pub fn take(game: &mut Game, fight: &mut Fight, steps: &J) -> Result<(), String> {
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
