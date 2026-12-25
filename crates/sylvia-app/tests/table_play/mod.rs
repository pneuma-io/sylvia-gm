//! A bundled ruleset's own actions, run one after another on saved values the way a campaign runs
//! them, with a table of what the people playing would know.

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

pub fn repository(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

pub fn read_text(path: &str) -> String {
    std::fs::read_to_string(repository(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

pub fn read_json(path: &str) -> J {
    serde_json::from_str(&read_text(path)).unwrap_or_else(|error| panic!("{path}: {error}"))
}

pub fn text(value: &J) -> &str {
    value.as_str().unwrap_or_else(|| panic!("{value} is text"))
}

pub fn rows(value: &J) -> &[J] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// `onto`, with every field `from` names replaced.
pub fn extend(onto: &mut J, from: &J) {
    for (field, value) in from.as_object().into_iter().flatten() {
        onto[field] = value.clone();
    }
}

/// The lowest roll every time, so a creature asked for a save fails it.
pub struct Lowest;

impl sylvia_engine::dice::RollSource for Lowest {
    fn randint(&mut self, a: i128, _b: i128) -> sylvia_engine::EngineResult<i128> {
        Ok(a)
    }
}

/// The saved values a run of actions reaches: the campaign's state, its creatures and its fight.
pub type Saved = BTreeMap<String, J>;

/// The character sheets a run of actions reads, by who holds them.
pub type People = BTreeMap<String, J>;

pub struct Game {
    pub table: J,
    pub rules: J,
    manifest: PackageManifest,
    runtime: Arc<Vec<u8>>,
    actions: BTreeMap<String, PackageMechanic>,
    pub caster: (J, J),
}

impl Game {
    pub fn new(table: J) -> Self {
        let manifest =
            manifest_from_record(&read_json(text(&table["record"])), None).expect("the record loads");
        let source = read_text(text(&table["runtime"]));
        let rules = safe_load(&source).expect("the runtime parses").to_json().expect("as JSON");
        let caster = starter(&table, &manifest);
        let runtime = Arc::new(source.into_bytes());
        Self { table, rules, manifest, runtime, actions: BTreeMap::new(), caster }
    }

    /// Run one of the package's actions, and give what the campaign holds after it.
    pub fn run(&mut self, name: &str, saved: &Saved, people: &People, inputs: &J) -> Result<Saved, String> {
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
        for (id, data) in people {
            participants.insert(
                id.clone(),
                json!({"participant_id": id, "kind": self.table["kind"], "package_id": package,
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
    pub fn lasting_spells(&self) -> Vec<(String, J)> {
        let names = &self.table["spells"];
        let playable = rows(&self.rules["definitions"][text(&names["playable"])]);
        self.rules["definitions"][text(&names["definitions"])]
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
    pub fn caster_of(&self, spell: &str) -> (J, J, String) {
        let names = &self.table["spells"];
        let header = &self.rules["definitions"][text(&names["casting"])][spell];
        let class = rows(&header["classes"]).first().unwrap_or_else(|| panic!("no class teaches {spell}"));
        let ability = &self.rules["definitions"][text(&names["sources"])][text(class)]["ability"];
        let (mut data, mut state) = self.caster.clone();
        data["level"] = json!(20);
        data["classes"] = json!([{"id": class, "level": 20}]);
        data["spellcasting_grants"] = json!([{"source": class, "ability": ability, "spells": [spell]}]);
        data["wizard_spellbook"] = json!([spell]);
        state["prepared_spells"] = json!([spell]);
        self.carries_the_materials(&mut state, spell);
        let slot = match header["level"].as_i64() {
            Some(0) => "cantrip".to_owned(),
            level => format!("spell_slot_{}", level.expect("a spell level")),
        };
        state["resources"][&slot] = json!(2);
        state["resource_maxima"][&slot] = json!(2);
        (data, state, slot)
    }

    /// Put what `spell` consumes or needs in hand with whoever `state` is.
    pub fn carries_the_materials(&self, state: &mut J, spell: &str) {
        let casting = text(&self.table["spells"]["casting"]);
        for part in rows(&self.rules["definitions"][casting][spell]["material_parts"]) {
            state["inventory"].as_array_mut().expect("an inventory").push(part["id"].clone());
            state["inventory_quantities"][text(&part["id"])] = json!(1);
            state["spell_materials"].as_array_mut().expect("materials").push(json!({
                "id": part["id"], "inventory_item": part["id"], "kind": "specific", "components": [part["id"]],
                "quantity": part["quantity"], "value_cp": part["minimum_value_cp"]}));
        }
    }

    /// Every fact the cast can ask the table for, answered in the caster's favour.
    pub fn facts(&self, action: &str) -> J {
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

    pub fn only_declared(&self, action: &str, inputs: &mut J) {
        let tool = self.manifest.tools.iter().find(|tool| tool.name == action).expect("the cast is declared");
        let declared = tool.input_schema["properties"].as_object().expect("inputs");
        inputs.as_object_mut().expect("inputs").retain(|input, _| declared.contains_key(input));
    }
}

pub fn lasts(value: &J) -> bool {
    value.as_bool().unwrap_or_else(|| value.as_f64().is_some_and(|rounds| rounds > 0.0))
}

/// The starting character the table names, as a new campaign holds it: `(sheet, saved state)`.
pub fn starter(table: &J, manifest: &PackageManifest) -> (J, J) {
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
