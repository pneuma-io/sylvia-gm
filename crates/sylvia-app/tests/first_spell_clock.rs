//! Every spell that lasts, cast as a new campaign's first action, gets a real end time.
//!
//! The rules' clock has no value until something starts it. A cast that reads it first saves a
//! sum it couldn't work out, as text, and the spell ends early. The spells come from the package's
//! own table; `vectors/first_spell_clock.json` holds what a table would know when it casts one
//! (who is where, what the caster aims at) and the few spells that need a choice of their own.
//!
//! The same table casts every spell whose range is Self with nobody named, and every playable spell in a
//! fight twice, on a map drawn with a floor and a lit zone and on a bare one.

use serde_json::{json, Value as J};
use std::collections::BTreeMap;
use std::sync::Arc;
use sylvia_app::initial_character_state::{
    initialize_campaign_character_state, materialize_initial_character_state,
};
use sylvia_app::package_mechanic::{materialize_package_mechanic, PackageMechanic};
use sylvia_base::yaml::safe_load;
use sylvia_base::JsonMap;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::{manifest_from_record, PackageManifest};

fn repository(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn read_text(path: &str) -> String {
    std::fs::read_to_string(repository(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn read_json(path: &str) -> J {
    serde_json::from_str(&read_text(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn text(value: &J) -> &str {
    value.as_str().unwrap_or_else(|| panic!("{value} is text"))
}

fn rows(value: &J) -> &[J] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// `onto`, with every field `from` names replaced.
fn extend(onto: &mut J, from: &J) {
    for (field, value) in from.as_object().into_iter().flatten() {
        onto[field] = value.clone();
    }
}

/// The lowest roll every time, so a creature asked for a save fails it.
struct Lowest;

impl sylvia_engine::dice::RollSource for Lowest {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(a)
    }
}

/// The tests share the one roll source.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The saved values a run of actions reaches: the campaign's state, its creatures and its fight.
type Saved = BTreeMap<String, J>;

struct Game {
    table: J,
    definitions: J,
    manifest: PackageManifest,
    runtime: Arc<Vec<u8>>,
    actions: BTreeMap<String, PackageMechanic>,
    caster: (J, J),
}

impl Game {
    fn new(table: J) -> Self {
        let manifest =
            manifest_from_record(&read_json(text(&table["record"])), None).expect("the record loads");
        let source = read_text(text(&table["runtime"]));
        let definitions = safe_load(&source).expect("the runtime parses").to_json().expect("as JSON")
            ["definitions"]
            .clone();
        let caster = starter(&table, &manifest);
        let runtime = Arc::new(source.into_bytes());
        Self { table, definitions, manifest, runtime, actions: BTreeMap::new(), caster }
    }

    /// Run one of the package's actions, and give what the campaign holds after it.
    fn run(&mut self, name: &str, saved: &Saved, caster: Option<&J>, inputs: &J) -> Result<Saved, String> {
        let package = self.manifest.package_id.clone();
        if !self.actions.contains_key(name) {
            let declaration = self
                .manifest
                .tools
                .iter()
                .find(|tool| tool.name == name)
                .unwrap_or_else(|| panic!("the package has no {name}"));
            let action =
                materialize_package_mechanic(&package, "1.0.0", &"a".repeat(64), declaration, &self.runtime)
                    .unwrap_or_else(|failure| panic!("{name}: {failure:?}"));
            self.actions.insert(name.to_owned(), action);
        }
        let mut participants = JsonMap::new();
        if let Some(data) = caster {
            participants.insert(
                text(&self.table["caster"]).to_owned(),
                json!({"participant_id": self.table["caster"], "kind": self.table["kind"], "package_id": package,
                       "package_version": "1.0.0", "validation_status": "validated", "data": data}),
            );
        }
        let context = MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: saved.iter().map(|(key, value)| (format!("{package}.{key}"), value.clone())).collect(),
            parameters: inputs.as_object().expect("inputs are an object").clone(),
            participants,
            choice_resolution: None,
        };
        let outcome = self.actions[name].execute(&context).map_err(|failure| format!("{failure:?}"))?;
        if let Some(choice) = outcome.choice {
            return Err(format!("asks for a choice: {choice:?}"));
        }
        let mut after = saved.clone();
        for mutation in outcome.mutations {
            after.insert(mutation.key, mutation.value);
        }
        Ok(after)
    }

    /// The spells a player can cast that last: `(id, definition)`.
    fn lasting_spells(&self) -> Vec<(String, J)> {
        let names = &self.table["spells"];
        let playable = rows(&self.definitions[text(&names["playable"])]);
        self.definitions[text(&names["definitions"])]
            .as_object()
            .expect("spell definitions")
            .iter()
            .filter(|(id, _)| playable.iter().any(|row| row == *id))
            .filter(|(_, spell)| rows(&names["lasts"]).iter().any(|field| lasts(&spell[text(field)])))
            .map(|(id, spell)| (id.clone(), spell.clone()))
            .collect()
    }

    /// The caster with `spell` prepared from the first class that teaches it, and what it needs
    /// to cast it. `(sheet, saved state, slot)`.
    fn caster_of(&self, spell: &str) -> (J, J, String) {
        let names = &self.table["spells"];
        let header = &self.definitions[text(&names["casting"])][spell];
        let class = rows(&header["classes"]).first().unwrap_or_else(|| panic!("no class teaches {spell}"));
        let ability = &self.definitions[text(&names["sources"])][text(class)]["ability"];
        let (mut data, mut state) = self.caster.clone();
        data["level"] = json!(20);
        data["classes"] = json!([{"id": class, "level": 20}]);
        data["spellcasting_grants"] = json!([{"source": class, "ability": ability, "spells": [spell]}]);
        data["wizard_spellbook"] = json!([spell]);
        state["prepared_spells"] = json!([spell]);
        for part in rows(&header["material_parts"]) {
            state["inventory"].as_array_mut().expect("an inventory").push(part["id"].clone());
            state["inventory_quantities"][text(&part["id"])] = json!(1);
            state["spell_materials"].as_array_mut().expect("materials").push(json!({
                "id": part["id"], "inventory_item": part["id"], "kind": "specific", "components": [part["id"]],
                "quantity": part["quantity"], "value_cp": part["minimum_value_cp"]}));
        }
        let slot = match header["level"].as_i64() {
            Some(0) => "cantrip".to_owned(),
            level => format!("spell_slot_{}", level.expect("a spell level")),
        };
        state["resources"][&slot] = json!(2);
        state["resource_maxima"][&slot] = json!(2);
        (data, state, slot)
    }

    /// Every fact the cast can ask the table for, answered in the caster's favour.
    fn facts(&self, action: &str) -> J {
        let tool = self.manifest.tools.iter().find(|tool| tool.name == action).expect("the cast is declared");
        let mut facts = json!({});
        for (input, declared) in tool.input_schema["properties"].as_object().expect("inputs") {
            let fact = &declared["x-sylvia-gm-fact"];
            if fact.is_null() {
                continue;
            }
            match declared["type"].as_str() {
                Some("boolean") => facts[input] = json!(true),
                Some("number") => facts[input] = json!(5),
                Some("array") => facts[input] = json!([]),
                _ => {}
            }
        }
        facts
    }

    /// Cast `spell` first thing, in the first opening that allows it: what the campaign holds
    /// then, or every refusal.
    fn cast(&mut self, spell: &str, duration: &J, start: &Saved) -> Result<Saved, String> {
        let (data, state, slot) = self.caster_of(spell);
        let caster = text(&self.table["caster"]).to_owned();
        let mut start = start.clone();
        start.get_mut("entities").expect("creatures")[&caster] = state;
        let mut refusals = Vec::new();
        for opening in rows(&self.table["openings"].clone()) {
            let saved = self.opened(opening, spell, &data, &start);
            self.clock_has_not_started(&saved);
            let casts = &opening["casts"];
            let steps = casts.get(text(&duration["casting_time"])).unwrap_or(&casts["any"]);
            match self.cast_at_anyone(spell, (&data, &slot), &saved, steps) {
                Ok(after) => return Ok(after),
                Err(refused) => refusals.extend(refused),
            }
        }
        Err(refusals.join("\n"))
    }

    /// What the campaign holds once `opening`'s own steps are taken.
    fn opened(&mut self, opening: &J, spell: &str, data: &J, start: &Saved) -> Saved {
        let mut saved = start.clone();
        for step in rows(&opening["steps"]) {
            let action = text(&step["action"]);
            saved = self
                .run(action, &saved, Some(data), &step["inputs"])
                .unwrap_or_else(|refusal| panic!("{spell}, {action}: {refusal}"));
        }
        saved
    }

    /// The spells a player can cast whose range is Self and that land on their caster, with the
    /// steps their casting time takes.
    fn spells_on_yourself(&self) -> Vec<(String, J)> {
        let (names, own) = (&self.table["spells"], &self.table["on_yourself"]);
        let definitions = &self.definitions[text(&names["definitions"])];
        rows(&self.definitions[text(&names["playable"])])
            .iter()
            .map(|spell| (text(spell), &definitions[text(spell)]))
            .filter(|(_, definition)| definition[text(&own["range"])] == own["yourself"])
            .filter(|(spell, _)| own["aimed_at_others"].get(*spell).is_none())
            .map(|(spell, definition)| {
                (spell.to_owned(), own["casts"][text(&definition["casting_time"])].clone())
            })
            .collect()
    }

    /// Cast `spell` in the first opening that allows it, naming nobody and saying nothing of a
    /// target. `long` is what a casting longer than an action takes.
    fn cast_on_yourself(&mut self, spell: &str, long: &J, start: &Saved) -> Result<(), String> {
        let (data, state, slot) = self.caster_of(spell);
        let caster = text(&self.table["caster"]).to_owned();
        let mut start = start.clone();
        start.get_mut("entities").expect("creatures")[&caster] = state;
        let mut refusals = Vec::new();
        for opening in rows(&self.table["openings"].clone()) {
            let mut held = Ok(self.opened(opening, spell, &data, &start));
            for step in rows(if long.is_null() { &opening["casts"]["any"] } else { long }) {
                let action = text(&step["action"]);
                let mut inputs = json!({"caster_state": caster});
                if step["names_spell"] == true {
                    extend(&mut inputs, &self.facts(action));
                    extend(&mut inputs, &self.table["given"]);
                    inputs.as_object_mut().expect("inputs").retain(|input, _| !input.contains("target"));
                    extend(&mut inputs, &json!({"caster": caster, "spell": spell, "slot_resource": slot}));
                    extend(&mut inputs, &self.table["choices"][spell]);
                    extend(&mut inputs, &self.table["on_yourself"]["choices"][spell]);
                    self.only_declared(action, &mut inputs);
                } else {
                    extend(&mut inputs, &step["inputs"]);
                }
                held = held.and_then(|held| self.run(action, &held, Some(&data), &inputs));
            }
            match held {
                Ok(_) => return Ok(()),
                Err(refusal) => refusals.push(format!("  {refusal}")),
            }
        }
        Err(refusals.join("\n"))
    }

    /// Cast `spell` in each of `fights`, at the first aim the first fight allows: every fight's
    /// refusal, if it has one.
    fn cast_in_each(&mut self, spell: &str, fights: &[J], start: &Saved) -> Vec<Option<String>> {
        let (data, state, slot) = self.caster_of(spell);
        let caster = text(&self.table["caster"]).to_owned();
        let mut start = start.clone();
        start.get_mut("entities").expect("creatures")[&caster] = state;
        let saved: Vec<Saved> = fights.iter().map(|fight| self.opened(fight, spell, &data, &start)).collect();
        let mut refusals = Vec::new();
        for aim in rows(&self.table["aims"].clone()) {
            let answers: Vec<Option<String>> = fights
                .iter()
                .zip(&saved)
                .map(|(fight, saved)| {
                    let mut held = Ok(saved.clone());
                    for step in rows(&fight["casts"]["any"]) {
                        let action = text(&step["action"]);
                        let mut inputs = json!({"caster_state": caster});
                        extend(&mut inputs, &self.facts(action));
                        extend(
                            &mut inputs,
                            &json!({"caster": caster, "spell": spell, "slot_resource": slot}),
                        );
                        extend(&mut inputs, &self.table["given"]);
                        extend(&mut inputs, aim);
                        extend(&mut inputs, &self.table["choices"][spell]);
                        extend(&mut inputs, &self.table["bare_map"]["choices"][spell]);
                        self.only_declared(action, &mut inputs);
                        held = held.and_then(|held| self.run(action, &held, Some(&data), &inputs));
                    }
                    held.err()
                })
                .collect();
            if answers[0].is_none() {
                return answers;
            }
            refusals.extend(answers[0].as_ref().map(|refusal| format!("  {aim}: {refusal}")));
        }
        vec![Some(refusals.join("\n")); fights.len()]
    }

    fn clock_has_not_started(&self, saved: &Saved) {
        let clock = text(&self.table["clock_field"]);
        assert!(saved["state"].get(clock).is_none_or(J::is_null), "the clock runs: {}", saved["state"]);
    }

    /// Take `steps` to cast `spell` from `saved`, at each aim until one lasts.
    fn cast_at_anyone(
        &mut self,
        spell: &str,
        (data, slot): (&J, &str),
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
                held = held.and_then(|held| self.run(action, &held, Some(data), &inputs));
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

    fn only_declared(&self, action: &str, inputs: &mut J) {
        let tool = self.manifest.tools.iter().find(|tool| tool.name == action).expect("the cast is declared");
        let declared = tool.input_schema["properties"].as_object().expect("inputs");
        inputs.as_object_mut().expect("inputs").retain(|input, _| declared.contains_key(input));
    }
}

fn lasts(value: &J) -> bool {
    value.as_bool().unwrap_or_else(|| value.as_f64().is_some_and(|rounds| rounds > 0.0))
}

/// The starting character the table names, as a new campaign holds it: `(sheet, saved state)`.
fn starter(table: &J, manifest: &PackageManifest) -> (J, J) {
    let kind = text(&table["kind"]);
    let declaration = manifest.participant_artifacts.iter().find(|item| item.kind == kind).expect("the kind");
    let starters = read_json(text(&table["starters"]));
    let row = rows(&starters).iter().find(|row| row["id"] == table["starter"]).expect("the starter");
    let calculations: Vec<J> =
        declaration.initial_state_calculations.iter().cloned().map(J::Object).collect();
    let state = materialize_initial_character_state(
        &row["participant"],
        row["entity_state"].as_object().expect("a starter has state"),
        declaration.entity_state_schema.as_ref().expect("the kind declares its state"),
        &calculations,
        declaration.initial_state_validation.clone().map(J::Object).as_ref(),
        None,
    )
    .expect("the starter's state materializes");
    let state = initialize_campaign_character_state(
        &row["participant"],
        &state,
        declaration,
        &table["campaign"],
        None,
    )
    .expect("the starter joins the campaign");
    (row["participant"].clone(), J::Object(state))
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

/// The table's game, and what its campaign holds before anybody acts.
fn first_day() -> (Game, Saved) {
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
            .run(text(&step["action"]), &opening, None, &step["inputs"])
            .unwrap_or_else(|refusal| panic!("setup {}: {refusal}", step["action"]));
    }
    (game, opening)
}

/// Each spell with a duration, cast before anything else has happened, ends at a time the clock
/// can reach.
#[test]
fn a_campaigns_first_spell_has_an_end_time() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Lowest)).expect("no other roll source");
    let (mut game, opening) = first_day();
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

/// A spell whose range is Self is cast with nobody named: its caster is the only one it can land on.
#[test]
fn a_spell_cast_on_yourself_needs_no_target() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Lowest)).expect("no other roll source");
    let (mut game, opening) = first_day();
    let spells = game.spells_on_yourself();
    let refused: Vec<String> = spells
        .iter()
        .filter_map(|(spell, long)| {
            game.cast_on_yourself(spell, long, &opening).err().map(|refusals| format!("{spell}:\n{refusals}"))
        })
        .collect();
    drop(guard);
    assert!(spells.len() > 5, "the table finds the Self spells: {spells:?}");
    assert!(refused.is_empty(), "{} of {} are refused:\n{}", refused.len(), spells.len(), refused.join("\n"));
    println!("{} spells cast on their caster with nobody named", spells.len());
}

/// Every spell that casts in a fight on a map with a floor and a lit zone casts on a map drawn with
/// neither. Nothing asks the Game Master to draw them.
#[test]
fn a_bare_map_takes_every_spell_a_drawn_one_does() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let guard = sylvia_engine::dice::install_roll_source(Box::new(Lowest)).expect("no other roll source");
    let (mut game, opening) = first_day();
    let drawn = rows(&game.table["openings"]).last().expect("a fight").clone();
    let fights = [drawn, game.table["bare_map"]["opening"].clone()];
    let elsewhere = game.table["bare_map"]["not_cast_in_a_fight"].clone();
    let playable = game.definitions[text(&game.table["spells"]["playable"])].clone();
    let (mut cast, mut wrong) = (0, Vec::new());
    for spell in rows(&playable).iter().map(text) {
        let answers = game.cast_in_each(spell, &fights, &opening);
        match (&answers[0], &answers[1], elsewhere.get(spell)) {
            (None, None, None) => cast += 1,
            (Some(_), _, Some(_)) => {}
            (None, _, Some(_)) => wrong.push(format!("{spell} casts in a fight; the table says it can't")),
            (Some(refusals), _, None) => wrong.push(format!("{spell} was never cast:\n{refusals}")),
            (None, Some(refusal), None) => {
                wrong.push(format!("{spell} is refused on the bare map: {refusal}"))
            }
        }
    }
    drop(guard);
    assert!(wrong.is_empty(), "{cast} spells cast on both maps; wrong:\n{}", wrong.join("\n"));
    println!("{cast} spells cast on both maps");
}
