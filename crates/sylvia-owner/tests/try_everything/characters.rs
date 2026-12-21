//! Where the check's characters come from: one function, [`character_source`], so the rules'
//! own creation and advancement can replace today's source without touching the rest.
//!
//! A package whose player participant is plain enough to fill from its declared schema (a name,
//! the control value that makes it the player's, fixed choices) gets one from that schema alone:
//! [`declared_participants`]. A package whose participant needs a model to compose (SRD Lite's
//! characters: a class, abilities, equipment) can't, so the data file's `characters` entry names
//! ready-made level 1 characters, which the ruleset's own creation calculations complete and
//! check, until the rules can build them.
//! Every level above them is reported as owed, never left out of the count.

use crate::common::{at, read_json, repository};
use crate::roles::Roles;
use serde_json::{json, Value as J};
use sylvia_app::initial_character_state::materialize_initial_character_state;

/// One character the check plays, before it has a campaign identity.
#[derive(Debug, Clone)]
pub struct Character {
    /// What it is, for the report: its class or kind.
    pub label: String,
    pub level: i64,
    /// The participant's kind and schema, and its sheet.
    pub kind: J,
    pub schema_id: J,
    pub data: J,
    /// The complete mechanical state the ruleset calculated and checked.
    pub state: J,
}

impl Character {
    /// The participant record under the campaign identity `id`.
    pub fn participant(&self, id: &str) -> J {
        json!({"id": id, "kind": self.kind, "schema_id": self.schema_id, "data": self.data})
    }
}

/// The characters, and the character-levels the ruleset allows that the source can't make.
#[derive(Debug, Clone, Default)]
pub struct CharacterSource {
    pub characters: Vec<Character>,
    /// `label level N` for every level the schema allows that no character covers.
    pub owed: Vec<String>,
    /// Every character-level the schema allows, by the labels the source knows.
    pub possible: usize,
    /// Why there are no characters, or what limits them.
    pub notes: Vec<String>,
}

/// The package's characters. The one place a character comes from.
pub fn character_source(roles: &Roles) -> CharacterSource {
    let mut source = CharacterSource::default();
    let Ok(entry) = roles.need("characters", "characters") else {
        return declared_participants(roles);
    };
    let Ok(list) = read_json(&repository().join(entry["file"].as_str().unwrap_or_default())) else {
        source.notes.push("no characters: the data file's character list can't be read".into());
        return source;
    };
    let declaration = entry["declaration"]["file"]
        .as_str()
        .and_then(|file| read_json(&repository().join(file)).ok())
        .and_then(|record| {
            at(&record, entry["declaration"]["path"].as_array().map(Vec::as_slice).unwrap_or_default())
                .cloned()
        });
    let Some(declaration) = declaration else {
        source.notes.push("no characters: the participant declaration can't be read".into());
        return source;
    };
    let maximum = at(&declaration, entry["level_cap"].as_array().map(Vec::as_slice).unwrap_or_default())
        .and_then(J::as_i64)
        .unwrap_or(1);
    let calculations: Vec<J> =
        declaration["initial_state_calculations"].as_array().cloned().unwrap_or_default();
    let schema = declaration["entity_state_schema"].as_object().cloned().unwrap_or_default();
    for item in list.as_array().into_iter().flatten() {
        let label = item[entry["label"].as_str().unwrap_or("id")].as_str().unwrap_or("?").to_owned();
        let mut data = item[entry["participant"].as_str().unwrap_or("participant")].clone();
        if let (Some(map), Some(fields)) = (data.as_object_mut(), entry["participant_fields"].as_object()) {
            map.extend(fields.clone());
        }
        let authored =
            item[entry["state"].as_str().unwrap_or("entity_state")].as_object().cloned().unwrap_or_default();
        let level = data["level"].as_i64().unwrap_or(1);
        match materialize_initial_character_state(
            &data,
            &authored,
            &schema,
            &calculations,
            declaration.get("initial_state_validation"),
            item.get("setting_data"),
        ) {
            Ok(state) => source.characters.push(Character {
                label: label.clone(),
                level,
                kind: declaration["kind"].clone(),
                schema_id: declaration["schema_id"].clone(),
                data,
                state: J::Object(state),
            }),
            Err(error) => source.notes.push(format!("{label}: the ruleset refused the character: {error:?}")),
        }
        source.possible += usize::try_from(maximum).unwrap_or(1);
        for owed in 1..=maximum {
            if owed != level {
                source.owed.push(format!("{label} level {owed}"));
            }
        }
    }
    if !source.owed.is_empty() {
        source.notes.push(
            "levels above the ready-made characters are not checked: the format can't build them from the rules (#1158)"
                .into(),
        );
    }
    source
}

/// A value for one schema field that needs no model: the player's control value for the control
/// field, the first fixed choice, a short name, the least number, false, an empty list, or an
/// object of its required fields. `Err` names the field that needs more.
fn plain_value(name: &str, schema: &J, control: Option<(&str, &[J])>) -> Result<J, String> {
    if let Some((field, players)) = control.filter(|(field, _)| *field == name) {
        let allowed = schema["enum"].as_array();
        return players
            .iter()
            .find(|value| allowed.is_none_or(|allowed| allowed.contains(value)))
            .cloned()
            .ok_or(format!("{field}: no player value the schema allows"));
    }
    if let Some(value) = schema.get("const") {
        return Ok(value.clone());
    }
    if let Some(first) = schema["enum"].as_array().and_then(|choices| choices.first()) {
        return Ok(first.clone());
    }
    match schema["type"].as_str().unwrap_or_default() {
        "string" if schema.get("pattern").is_none() && schema.get("format").is_none() => {
            let shortest = schema["minLength"].as_u64().unwrap_or(1).max(1);
            let longest = schema["maxLength"].as_u64().unwrap_or(64);
            let mut text = String::from("Hero");
            while (text.len() as u64) < shortest {
                text.push('o');
            }
            text.truncate(usize::try_from(longest).unwrap_or(4));
            if text.is_empty() {
                return Err(format!("{name}: a string no length allows"));
            }
            Ok(J::String(text))
        }
        "integer" | "number" => Ok(schema.get("minimum").cloned().unwrap_or(json!(0))),
        "boolean" => Ok(json!(false)),
        "array" if schema["minItems"].as_u64().unwrap_or(0) == 0 => Ok(json!([])),
        "object" => {
            let mut made = serde_json::Map::new();
            for field in schema["required"].as_array().into_iter().flatten().filter_map(J::as_str) {
                made.insert(field.to_owned(), plain_value(field, &schema["properties"][field], None)?);
            }
            Ok(J::Object(made))
        }
        other => Err(format!(
            "{name}: a required {} the check can't fill without a model",
            if other.is_empty() { "value of no declared type" } else { other }
        )),
    }
}

/// One participant of each kind the player controls, filled from the package's declared schema
/// alone, when every required field is plain. Level 1 only: a schema that declares no
/// advancement allows no other level.
fn declared_participants(roles: &Roles) -> CharacterSource {
    let mut source = CharacterSource::default();
    let Some(artifacts) = roles.participants.as_ref().and_then(J::as_array) else {
        source.notes.push(format!(
            "no characters: the package declares no participant, and the data file names none ({})",
            roles.package
        ));
        return source;
    };
    let control = roles.declared.as_ref().map(|declared| &declared["participant_control"]);
    let field = control.and_then(|control| control["field"].as_str());
    let players: Vec<J> =
        control.and_then(|control| control["player_values"].as_array().cloned()).unwrap_or_default();
    for artifact in artifacts {
        let kind = artifact["kind"].as_str().unwrap_or("participant").to_owned();
        let schema = &artifact["schema"];
        // Only a kind the player can control: its schema holds the control field.
        if let Some(field) = field {
            if schema["properties"].get(field).is_none() {
                continue;
            }
        }
        let mut data = serde_json::Map::new();
        let mut refused = None;
        for name in schema["required"].as_array().into_iter().flatten().filter_map(J::as_str) {
            match plain_value(
                name,
                &schema["properties"][name],
                field.map(|field| (field, players.as_slice())),
            ) {
                Ok(value) => {
                    data.insert(name.to_owned(), value);
                }
                Err(reason) => {
                    refused = Some(reason);
                    break;
                }
            }
        }
        source.possible += 1;
        if let Some(reason) = refused {
            source.notes.push(format!(
                "{kind}: no character: the declared participant needs what only a model composes today ({reason}), and the data file names none"
            ));
            source.owed.push(format!("{kind} level 1"));
            continue;
        }
        let data = J::Object(data);
        let schema_state = artifact["entity_state_schema"].as_object().cloned().unwrap_or_default();
        let calculations: Vec<J> =
            artifact["initial_state_calculations"].as_array().cloned().unwrap_or_default();
        match materialize_initial_character_state(
            &data,
            &serde_json::Map::new(),
            &schema_state,
            &calculations,
            artifact.get("initial_state_validation").filter(|value| !value.is_null()),
            None,
        ) {
            Ok(state) => source.characters.push(Character {
                label: kind.clone(),
                level: 1,
                kind: artifact["kind"].clone(),
                schema_id: artifact["schema_id"].clone(),
                data,
                state: J::Object(state),
            }),
            Err(error) => {
                source.notes.push(format!(
                    "{kind}: the ruleset refused the participant made from its schema: {error:?}"
                ));
                source.owed.push(format!("{kind} level 1"));
            }
        }
    }
    if source.possible == 0 {
        source.notes.push(format!(
            "no characters: the package declares no participant the player controls ({})",
            roles.package
        ));
    }
    source
}
