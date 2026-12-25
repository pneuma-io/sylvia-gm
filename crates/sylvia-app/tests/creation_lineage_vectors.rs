//! A new character whose species brings a choice is refused until the choice is made, however the
//! sheet writes the species, and refused with another species' choice. The cases are data
//! (`vectors/creation_lineage_vectors.json`), so nothing here names a ruleset.

use serde_json::json;
use sylvia_app::initial_character_state::materialize_initial_character_state;
use sylvia_base::Json;

fn read(path: &str) -> Json {
    let full = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    serde_json::from_str(&std::fs::read_to_string(&full).unwrap()).unwrap()
}

#[test]
fn a_new_character_makes_its_species_choice() {
    let table: Json = serde_json::from_str(include_str!("vectors/creation_lineage_vectors.json")).unwrap();
    let record = read(table["package"].as_str().unwrap());
    let starters = read(table["starters"].as_str().unwrap());
    let declaration = &record["participant_artifacts"][0];
    let mut wrong = Vec::new();
    for case in table["cases"].as_array().unwrap() {
        let starter =
            starters.as_array().unwrap().iter().find(|starter| starter["id"] == case["starter"]).unwrap();
        let mut made_from = starter.clone();
        for (field, value) in case["set"].as_object().unwrap() {
            made_from["participant"][field] = value.clone();
        }
        for (part, lists) in case["append"].as_object().unwrap() {
            for (field, added) in lists.as_object().unwrap() {
                let list = &mut made_from[part][field];
                let mut all = list.as_array().cloned().unwrap_or_default();
                all.extend(added.as_array().unwrap().clone());
                *list = json!(all);
            }
        }
        let made = materialize_initial_character_state(
            &made_from["participant"],
            made_from["entity_state"].as_object().unwrap(),
            declaration["entity_state_schema"].as_object().unwrap(),
            declaration["initial_state_calculations"].as_array().unwrap(),
            declaration.get("initial_state_validation"),
            None,
        );
        let said = made.err().map(|error| format!("{error:?}"));
        let right = match (case["refused"].as_str(), &said) {
            (None, None) => true,
            (Some(reason), Some(said)) => said.contains(reason),
            _ => false,
        };
        if !right {
            wrong.push(format!("{}: {}", case["name"], said.unwrap_or("made".into())));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
