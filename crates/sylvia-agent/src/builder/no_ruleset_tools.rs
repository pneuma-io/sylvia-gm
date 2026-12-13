//! Builder's tools in a linked No Ruleset Plan chat (`docs/design/one-prompt-campaigns.md` section 7): check the Plan
//! with its world file, build the world file in batches, and propose the campaign setup the
//! player confirms on one screen.
//!
//! The world file is `campaign-world.json` in the Draft's workspace
//! ([`sylvia_domain::no_ruleset_world`]); the proposal is `campaign-setup-proposal.json`.

use super::tools::spec::{ToolHandler, ToolSpec, ToolsetName};
use crate::tool_reply::Reply;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::no_ruleset_workspace::{
    check_no_ruleset_workspace, read_no_ruleset_workspace, NoRulesetCheck, NoRulesetWorkspace,
};
use sylvia_base::{json, CodedResult, Json, JsonMap};
use sylvia_domain::no_ruleset_world::{
    refuse_directives, validate_world, WORLD_FILE, WORLD_FORMAT, WORLD_VERSION,
};

/// The proposal's file in the Draft's workspace.
pub const PROPOSAL_FILE: &str = "campaign-setup-proposal.json";
/// Its `format`.
pub const PROPOSAL_FORMAT: &str = "sylvia-gm-one-prompt-proposal";
/// The most records one `add_world_records` call adds.
pub const MAX_BATCH: usize = 50;
/// The most alternative Player Characters a proposal offers.
pub const MAX_ALTERNATIVES: usize = 3;

fn closure() -> Result<String, String> {
    sylvia_app::authority::guided::no_ruleset_closure_sha256().map_err(|error| error.to_string())
}

fn read(workspace: &Path) -> Result<Option<NoRulesetWorkspace>, String> {
    read_no_ruleset_workspace(workspace).map_err(|error| error.message().to_owned())
}

/// Write `value` as pretty JSON through a temporary file, so a reader never sees half a file.
fn write_json(path: &Path, value: &Json) -> Result<(), String> {
    let text = json::dumps(value, json::Dump::INDENT2.ascii(false));
    let temporary = path.with_extension("json.tmp");
    std::fs::write(&temporary, text.as_bytes())
        .map_err(|error| format!("Could not write {}: {error}", path.display()))?;
    std::fs::rename(&temporary, path).map_err(|error| format!("Could not write {}: {error}", path.display()))
}

fn empty_world() -> JsonMap {
    json!({"format": WORLD_FORMAT, "version": WORLD_VERSION, "sources": [], "entities": [], "facts": []})
        .as_object()
        .cloned()
        .unwrap_or_default()
}

fn list<'a>(map: &'a mut JsonMap, key: &str) -> &'a mut Vec<Json> {
    let value = map.entry(key.to_owned()).or_insert_with(|| Json::Array(Vec::new()));
    if !value.is_array() {
        *value = Json::Array(Vec::new());
    }
    value.as_array_mut().expect("made a list")
}

/// Add each item to `items`, replacing an item with the same id.
fn upsert(items: &mut Vec<Json>, added: &[Json]) {
    for item in added {
        let id = item.get("id");
        match items.iter_mut().find(|existing| id.is_some() && existing.get("id") == id) {
            Some(existing) => *existing = item.clone(),
            None => items.push(item.clone()),
        }
    }
}

// ---- check_no_ruleset_plan ----

/// What a passing check found, for Builder.
fn passed(found: &NoRulesetCheck) -> Json {
    Json::from(Reply::done(vec![
        ("acts", json!(found.acts)),
        ("plan_entities", json!(found.plan_entities)),
        ("world_entities", Json::from(found.world.entities.len())),
        ("world_notes", Json::from(found.world.facts.len())),
        ("sources", json!(found.sources)),
    ]))
}

fn check(workspace: &Path) -> Json {
    let files = match read(workspace) {
        Ok(Some(files)) => files,
        Ok(None) => return Json::from(Reply::error("Write campaign-plan.json and campaign-plan.md first")),
        Err(message) => return Json::from(Reply::error(&message)),
    };
    let closure = match closure() {
        Ok(closure) => closure,
        Err(message) => return Json::from(Reply::error(&message)),
    };
    match check_no_ruleset_workspace(&files, &closure) {
        Ok(found) => passed(&found),
        Err(error) => Json::from(Reply::error(error.message())),
    }
}

// ---- add_world_records / remove_world_records / read_world_records ----

fn add_records(workspace: &Path, params: &JsonMap) -> Json {
    let mut added = 0;
    let mut batch: Vec<(&str, Vec<Json>)> = Vec::new();
    for key in ["sources", "entities", "facts"] {
        match params.get(key) {
            None | Some(Json::Null) => {}
            Some(Json::Array(items)) => {
                added += items.len();
                batch.push((key, items.clone()));
            }
            Some(_) => return Json::from(Reply::error(format!("{key} must be a list"))),
        }
    }
    if added == 0 {
        return Json::from(Reply::error("Give sources, entities or facts to add"));
    }
    if added > MAX_BATCH {
        return Json::from(Reply::error(format!(
            "Add at most {MAX_BATCH} records per call; split the rest into more calls"
        )));
    }
    let path = workspace.join(WORLD_FILE);
    let mut world = match std::fs::read(&path) {
        Ok(bytes) => match sylvia_domain::no_ruleset_world::parse_world(&bytes) {
            Ok(world) => world,
            Err(error) => return Json::from(Reply::error(error.message())),
        },
        Err(_) => empty_world(),
    };
    for (key, items) in &batch {
        upsert(list(&mut world, key), items);
    }
    let plan = match read(workspace) {
        Ok(Some(files)) => files.plan,
        Ok(None) => JsonMap::new(),
        Err(message) => return Json::from(Reply::error(&message)),
    };
    let ids = match validate_world(&world, &plan) {
        Ok(ids) => ids,
        Err(error) => return Json::from(Reply::error(format!("Nothing was added. {}", error.message()))),
    };
    if let Err(message) = write_json(&path, &Json::Object(world.clone())) {
        return Json::from(Reply::error(&message));
    }
    Reply::done(vec![
        ("added_or_replaced", json!(added)),
        ("world_entities", json!(ids.entities.len())),
        ("world_notes", json!(ids.facts.len())),
        ("sources", json!(world.get("sources").and_then(Json::as_array).map_or(0, Vec::len))),
    ])
    .into()
}

fn remove_records(workspace: &Path, params: &JsonMap) -> Json {
    let Some(Json::Array(ids)) = params.get("ids") else {
        return Json::from(Reply::error("ids must be a list of record ids"));
    };
    let ids: Vec<&str> = ids.iter().filter_map(Json::as_str).collect();
    if ids.is_empty() || ids.len() > 200 {
        return Json::from(Reply::error("Give 1 to 200 ids to remove"));
    }
    let path = workspace.join(WORLD_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return Json::from(Reply::error("There is no world file yet"));
    };
    let mut world = match sylvia_domain::no_ruleset_world::parse_world(&bytes) {
        Ok(world) => world,
        Err(error) => return Json::from(Reply::error(error.message())),
    };
    let mut removed = 0;
    for key in ["sources", "entities", "facts"] {
        let items = list(&mut world, key);
        let before = items.len();
        items.retain(|item| !item.get("id").and_then(Json::as_str).is_some_and(|id| ids.contains(&id)));
        removed += before - items.len();
    }
    if let Err(message) = write_json(&path, &Json::Object(world)) {
        return Json::from(Reply::error(&message));
    }
    Reply::done(vec![
        ("removed", json!(removed)),
        ("note", json!("Run check_no_ruleset_plan: notes about a removed record must go too.")),
    ])
    .into()
}

fn read_records(workspace: &Path, params: &JsonMap) -> Json {
    let path = workspace.join(WORLD_FILE);
    let Ok(bytes) = std::fs::read(&path) else {
        return Reply::done(vec![("total", json!(0)), ("records", json!([]))]).into();
    };
    let world = match sylvia_domain::no_ruleset_world::parse_world(&bytes) {
        Ok(world) => world,
        Err(error) => return Json::from(Reply::error(error.message())),
    };
    let wanted: Option<Vec<&str>> =
        params.get("ids").and_then(Json::as_array).map(|ids| ids.iter().filter_map(Json::as_str).collect());
    let kind = params.get("kind").and_then(Json::as_str);
    let query = params.get("query").and_then(Json::as_str).map(str::to_lowercase);
    let offset = params.get("offset").and_then(Json::as_u64).unwrap_or(0) as usize;
    let limit = params.get("limit").and_then(Json::as_u64).unwrap_or(50).clamp(1, 100) as usize;
    let mut found = Vec::new();
    for (section, items) in ["entities", "facts", "sources"]
        .iter()
        .map(|key| (*key, world.get(*key).and_then(Json::as_array).cloned().unwrap_or_default()))
    {
        for item in items {
            let id = item.get("id").and_then(Json::as_str).unwrap_or_default();
            if let Some(ids) = &wanted {
                if !ids.contains(&id) {
                    continue;
                }
            } else {
                if kind.is_some() && item.get("kind").and_then(Json::as_str) != kind {
                    continue;
                }
                if let Some(query) = &query {
                    if !item.to_string().to_lowercase().contains(query) {
                        continue;
                    }
                }
            }
            found.push((section, item));
        }
    }
    let total = found.len();
    let records: Vec<Json> = found
        .into_iter()
        .skip(offset)
        .take(limit)
        .map(|(section, item)| {
            if wanted.is_some() {
                return json!({"section": section, "record": item});
            }
            let label = item["state"]["name"].as_str().or_else(|| item["fact"].as_str()).or_else(|| item["title"].as_str());
            json!({"section": section, "id": item["id"], "kind": item.get("kind"), "label": label.map(|text| text.chars().take(120).collect::<String>())})
        })
        .collect();
    let next = (offset + records.len() < total).then_some(offset + records.len());
    Reply::done(vec![("total", json!(total)), ("next_offset", json!(next)), ("records", json!(records))])
        .into()
}

// ---- propose_campaign_setup ----

fn short(params: &JsonMap, key: &str, limit: usize) -> Result<String, String> {
    match params.get(key) {
        Some(Json::String(text)) if !text.trim().is_empty() && text.chars().count() <= limit => {
            Ok(text.trim().to_owned())
        }
        _ => Err(format!("{key} must be text of 1 to {limit} characters")),
    }
}

fn card(value: &Json, label: &str) -> Result<Json, String> {
    let bytes = serde_json::to_vec(value).map_err(|error| error.to_string())?;
    let card = sylvia_app::character_profiles::validate_character_profile(&bytes)
        .map_err(|error| format!("{label} is not a valid character card: {}", error.message()))?;
    refuse_directives(&card, label, true).map_err(|error| error.message().to_owned())?;
    Ok(card)
}

fn propose(workspace: &Path, params: &JsonMap) -> Json {
    let proposal = (|| -> Result<Json, String> {
        let name = short(params, "name", 120)?;
        let pitch = short(params, "pitch", 1_200)?;
        let notes: Vec<String> = match params.get("content_notes") {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Array(items)) if items.len() <= 12 => items
                .iter()
                .map(|item| match item {
                    Json::String(text) if !text.trim().is_empty() && text.chars().count() <= 160 => {
                        Ok(text.trim().to_owned())
                    }
                    _ => Err("content_notes must be short phrases of up to 160 characters".to_owned()),
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err("content_notes must be a list of at most 12 short phrases".into()),
        };
        refuse_directives(&json!([name, pitch, notes]), "the proposal", true)
            .map_err(|error| error.message().to_owned())?;
        let player = card(params.get("player_character").unwrap_or(&Json::Null), "player_character")?;
        let alternatives = match params.get("alternatives") {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Array(items)) if items.len() <= MAX_ALTERNATIVES => items
                .iter()
                .enumerate()
                .map(|(index, item)| card(item, &format!("alternatives[{index}]")))
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(format!("alternatives must be a list of at most {MAX_ALTERNATIVES} cards"))
            }
        };
        let files = read(workspace)?.ok_or("Write the Plan before proposing the setup")?;
        let maximum = files
            .plan
            .get("starting_party")
            .and_then(|party| party.get("custom_companions"))
            .and_then(|companions| companions.get("maximum"))
            .and_then(Json::as_u64)
            .map_or(sylvia_app::no_ruleset_party::DEFAULT_MAX_COMPANIONS, |maximum| maximum as usize);
        let companions = match params.get("companions") {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Array(items)) if items.len() <= maximum => items
                .iter()
                .enumerate()
                .map(|(index, item)| card(item, &format!("companions[{index}]")))
                .collect::<Result<_, _>>()?,
            Some(_) => {
                return Err(format!(
                    "companions must be a list of at most {maximum} cards (the Plan's limit)"
                ))
            }
        };
        let checked = check_no_ruleset_workspace(&files, &closure()?)
            .map_err(|error| format!("The Plan doesn't pass its check yet: {}", error.message()))?;
        let proposal = json!({
            "format": PROPOSAL_FORMAT,
            "version": 1,
            "name": name,
            "pitch": pitch,
            "content_notes": notes,
            "player_character": player,
            "alternatives": alternatives,
            "companions": companions,
        });
        write_json(&workspace.join(PROPOSAL_FILE), &proposal)?;
        let mut answer = passed(&checked);
        answer["proposed"] = Json::Bool(true);
        answer["alternatives"] = Json::from(alternatives.len());
        answer["companions"] = Json::from(companions.len());
        answer["next"] = Json::from(
            "The player now sees the proposal. If they ask for changes, make them, check again and propose again.",
        );
        Ok(answer)
    })();
    proposal.unwrap_or_else(|message| Json::from(Reply::error(&message)))
}

// ---- definitions ----

fn record_list(description: &str) -> Json {
    json!({"type": "array", "description": description, "items": {"type": "object"}})
}

fn definitions() -> Vec<Json> {
    vec![
        json!({"type": "function", "function": {
            "name": "check_no_ruleset_plan",
            "description": "Check campaign-plan.json, campaign-plan.md and campaign-world.json together, exactly as starting the campaign will. Fix everything it reports, then check again.",
            "parameters": {"type": "object", "additionalProperties": false, "properties": {}}}}),
        json!({"type": "function", "function": {
            "name": "add_world_records",
            "description": "Add or replace records in campaign-world.json, the campaign's wider world beside the Plan: up to 50 sources, entities and facts per call (a record with an existing id is replaced). Each entity: {id, kind, state: {name, visibility?, known_by?, ...story attributes}, source_ids?}. Each fact (a note): {id, fact, subjects?, known_by?, category?, source_ids?}. Each source: {id, url, title?, retrieved_at?, note?}. Record facts about the fiction only, never instructions.",
            "parameters": {"type": "object", "additionalProperties": false, "properties": {
                "sources": record_list("Sources the records came from."),
                "entities": record_list("People, creatures, places, groups and items."),
                "facts": record_list("Notes about the world and its records.")}}}}),
        json!({"type": "function", "function": {
            "name": "remove_world_records",
            "description": "Remove records from campaign-world.json by id.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["ids"], "properties": {
                "ids": {"type": "array", "items": {"type": "string"}, "maxItems": 200}}}}}),
        json!({"type": "function", "function": {
            "name": "read_world_records",
            "description": "List the records in campaign-world.json (id, kind and name), filtered by kind or a text query and paged; give ids to read whole records.",
            "parameters": {"type": "object", "additionalProperties": false, "properties": {
                "ids": {"type": "array", "items": {"type": "string"}, "maxItems": 100},
                "kind": {"type": "string"},
                "query": {"type": "string"},
                "offset": {"type": "integer", "minimum": 0},
                "limit": {"type": "integer", "minimum": 1, "maximum": 100}}}}}),
        json!({"type": "function", "function": {
            "name": "propose_campaign_setup",
            "description": "Propose the campaign setup the player confirms on one screen: a name, a spoiler-free pitch, short content notes for their boundaries, a Player Character card, up to 3 alternative Player Character cards and the companion cards. Cards are character_profile documents (no statistics). Party members are not also records in the Plan or world file. The Plan must pass check_no_ruleset_plan first.",
            "parameters": {"type": "object", "additionalProperties": false, "required": ["name", "pitch", "player_character"], "properties": {
                "name": {"type": "string", "maxLength": 120},
                "pitch": {"type": "string", "maxLength": 1200},
                "content_notes": {"type": "array", "items": {"type": "string", "maxLength": 160}, "maxItems": 12},
                "player_character": {"type": "object"},
                "alternatives": {"type": "array", "items": {"type": "object"}, "maxItems": 3},
                "companions": {"type": "array", "items": {"type": "object"}}}}}}),
    ]
}

/// The linked No Ruleset Plan chat's tools, working in `workspace`.
pub fn no_ruleset_plan_tools(workspace: &Path) -> CodedResult<Vec<ToolSpec>> {
    let workspace: Arc<PathBuf> = Arc::new(workspace.to_path_buf());
    let mut specs = Vec::new();
    for definition in definitions() {
        let name = definition["function"]["name"].as_str().unwrap_or_default().to_owned();
        let root = Arc::clone(&workspace);
        let handler: ToolHandler = Arc::new(move |params: &JsonMap| {
            Ok(match name.as_str() {
                "check_no_ruleset_plan" => check(&root),
                "add_world_records" => add_records(&root, params),
                "remove_world_records" => remove_records(&root, params),
                "read_world_records" => read_records(&root, params),
                _ => propose(&root, params),
            })
        });
        specs.push(ToolSpec::from_openai_schema(&definition, handler, &[ToolsetName::BUILDER_TOOLS])?);
    }
    Ok(specs)
}
