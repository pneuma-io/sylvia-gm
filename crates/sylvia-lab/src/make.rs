//! Make a fight's files from its folder and its Ruleset package: the saved campaign, ready for the
//! player's first turn, and the Ruleset's prepared rules. Only those two sources go in.

use crate::fight::{CharacterEntry, Fight};
use crate::host::{set_up, Response};
use crate::reads::problems;
use crate::{Lab, OWNER};
use serde_json::json;
use std::path::Path;
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::turns::create_agent_session;
use sylvia_app::initial_character_state::materialize_initial_character_state;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::package_archive::admit_package_archive;

/// The saved campaign's identities. The page reads them from the campaign.
const CAMPAIGN: &str = "combat-lab-fight";
const SESSION: &str = "combat-lab-session";

/// A made fight, in the folder it was asked for.
pub const SAVED: &str = "fight.sqlite3";
pub const RULES: &str = "rules.bin";

/// Make `fight` from its `folder` and its package's `archive`, into `output`.
pub fn make(fight: &Fight, folder: &Path, archive: &[u8], output: &Path) -> Result<(), String> {
    // The store keeps other files beside a campaign, a copy from before each migration among them. Only
    // the two a page needs leave this folder.
    let making = output.join("making");
    let _ = std::fs::remove_dir_all(&making);
    std::fs::create_dir_all(&making).map_err(|error| format!("{}: {error}", making.display()))?;
    let saved = making.join(SAVED);
    let scenario = scenario(fight, folder, archive)?;
    let mut lab = Lab::open(&saved, fight.clone(), folder, Some(i128::from(fight.dice)))?;
    let host = lab.host.clone();
    let (package, turn_id) = lab.runtime.block_on(async {
        let mut create = prepare_campaign(&host.store, archive, &scenario)
            .await
            .map_err(|error| format!("the campaign couldn't be prepared: {error:?}"))?;
        fight.title.clone_into(&mut create.display_name);
        create.campaign_id = Some(CAMPAIGN.into());
        let primary = create.package_lock.primary().ok_or("the archive has no primary Ruleset")?;
        let (id, version, sha256) = primary.identity();
        let package = (id.to_owned(), version.to_owned(), sha256.to_owned());
        let turn_id = create.turn_id.clone();
        create_campaign(&host.store, &create)
            .await
            .map_err(|error| format!("the campaign was refused: {error:?}"))?;
        create_agent_session(&host.store, CAMPAIGN, WriterRole::Dm, OWNER, OWNER, Some(SESSION), None, None)
            .await
            .map_err(|error| error.to_string())?;
        Ok::<_, String>((package, turn_id))
    })?;
    if package.0 != fight.package {
        return Err(format!("the fight is for {}, and the archive holds {}", fight.package, package.0));
    }
    match lab.declared(&package)?.map(|declared| problems(fight, &declared)) {
        Some(found) if !found.is_empty() => {
            return Err(format!(
                "the fight's file doesn't fit the state its Ruleset keeps:\n  {}",
                found.join("\n  ")
            ))
        }
        Some(_) => {}
        None => {
            eprintln!("lab: {} declares no state_kinds, so what the fight reads isn't checked", package.0)
        }
    }
    lab.runtime
        .block_on(set_up(&host, fight, Response::of_setup(CAMPAIGN, SESSION, &turn_id)))
        .map_err(|error| error.message)?;
    let rules = lab.rules_file(package)?;
    drop(host);
    drop(lab);
    in_one_file(&saved)?;
    std::fs::write(output.join(RULES), rules)
        .and_then(|()| std::fs::rename(&saved, output.join(SAVED)))
        .and_then(|()| std::fs::remove_dir_all(&making))
        .map_err(|error| format!("{}: {error}", output.display()))
}

/// A page has no shared memory, so the saved fight can't be in SQLite's WAL mode.
fn in_one_file(saved: &Path) -> Result<(), String> {
    let made = || -> rusqlite::Result<()> {
        let connection = rusqlite::Connection::open(saved)?;
        connection.query_row("PRAGMA journal_mode = DELETE", [], |_| Ok(()))?;
        connection.execute_batch("VACUUM")
    };
    made().map_err(|error| format!("{}: {error}", saved.display()))
}

/// The fight's characters and starting state, as `prepare_campaign` reads them.
fn scenario(fight: &Fight, folder: &Path, archive: &[u8]) -> Result<JsonMap, String> {
    let admitted = admit_package_archive(archive).map_err(|error| error.message().to_owned())?;
    let manifest = admitted
        .manifests
        .iter()
        .find(|manifest| manifest.package_id == fight.package)
        .ok_or_else(|| format!("the archive has no package {}", fight.package))?;
    let [declared] = &manifest.participant_artifacts[..] else {
        return Err("a fight needs a package with one kind of participant".into());
    };
    let calculations: Vec<Json> =
        declared.initial_state_calculations.iter().cloned().map(Json::Object).collect();
    let validation = declared.initial_state_validation.clone().map(Json::Object);
    let state_schema = declared.entity_state_schema.clone().unwrap_or_default();
    let mut participants = Vec::new();
    let mut states = JsonMap::new();
    for character in &fight.characters {
        let (data, authored, setting) = read_character(character, folder)?;
        let state = materialize_initial_character_state(
            &data,
            &authored,
            &state_schema,
            &calculations,
            validation.as_ref(),
            setting.as_ref(),
        )
        .map_err(|error| {
            format!("{}: the Ruleset refused the character: {}", character.id, error.message())
        })?;
        participants.push(json!({
            "id": character.id, "kind": declared.kind, "schema_id": declared.schema_id, "data": data,
        }));
        states.insert(character.id.clone(), Json::Object(state));
    }
    let initial: Vec<Json> = fight
        .state
        .iter()
        .map(|entry| {
            let value =
                if entry.from_characters { Json::Object(states.clone()) } else { entry.value.clone() };
            json!({"key": entry.key, "value": value})
        })
        .collect();
    let mut scenario = JsonMap::new();
    scenario.insert("participants".into(), Json::Array(participants));
    scenario.insert("initial_state".into(), Json::Array(initial));
    Ok(scenario)
}

/// A character's participant data, authored state and Setting data.
fn read_character(entry: &CharacterEntry, folder: &Path) -> Result<(Json, JsonMap, Option<Json>), String> {
    let made = match (&entry.file, &entry.entry) {
        (Some(file), Some(wanted)) => {
            let path = folder.join(file);
            let bytes = std::fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let list: Json =
                serde_json::from_slice(&bytes).map_err(|error| format!("{}: {error}", path.display()))?;
            list.as_array()
                .into_iter()
                .flatten()
                .find(|item| item["id"] == wanted.as_str())
                .cloned()
                .ok_or_else(|| format!("{} has no character {wanted}", path.display()))?
        }
        (None, None) => json!({}),
        _ => return Err(format!("{}: a character's file and entry go together", entry.id)),
    };
    let over = |base: &Json, fields: &JsonMap| {
        let mut merged = base.as_object().cloned().unwrap_or_default();
        merged.extend(fields.clone());
        merged
    };
    Ok((
        Json::Object(over(&made["participant"], &entry.participant)),
        over(&made["entity_state"], &entry.entity_state),
        made.get("setting_data").cloned(),
    ))
}
