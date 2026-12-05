//! `domain/campaign_sequel.py`: reviewed story additions; source preparation never
//! reinitializes live campaign state.

use crate::error::{DomainError, DomainResult};
use crate::json_read::{list, member, optional_member, owned_text, text};
use crate::package_library::canonical_json_bytes;
use serde_json::json;
use sylvia_base::hash::sha256_hex;
use sylvia_base::pystr::{self, repr_json};
use sylvia_base::{pyjson, Json, JsonMap};

/// `MAX_ADVENTURES`.
pub const MAX_ADVENTURES: usize = 32;

/// `json_object(value)`: narrow an already validated JSON object.
pub fn json_object(value: &Json) -> DomainResult<&JsonMap> {
    value.as_object().ok_or_else(|| DomainError::value("Campaign adventure metadata must be an object"))
}

/// `digest(value)`: SHA-256 of the canonical JSON bytes.
pub fn digest(value: &Json) -> String {
    sha256_hex(canonical_json_bytes(value))
}

/// `mapping[key]` for the identity mapping, with Python's `KeyError` (or `TypeError`).
/// The mapped identity of `key`, which must be text; one the mapping lacks is a `KeyError`.
fn mapped(mapping: &JsonMap, key: &Json) -> DomainResult<String> {
    let name = text(key)?;
    mapping
        .get(name)
        .and_then(Json::as_str)
        .map(str::to_owned)
        .ok_or_else(|| DomainError::uncaught("KeyError", repr_json(key)))
}

/// An item's `id`, as text.
fn id_of(item: &JsonMap) -> DomainResult<String> {
    owned_text(&item["id"])
}

/// `prepare_story(source, number)`: allocate reviewed, deterministic story IDs without
/// renaming world or participant identities. Returns the prepared Plan and the mapping.
pub fn prepare_story(source: &JsonMap, number: i64) -> DomainResult<(JsonMap, JsonMap)> {
    let source_json = Json::Object(source.clone());
    let mut plan = match pyjson::loads(&String::from_utf8(canonical_json_bytes(&source_json)).expect("UTF-8"))
    {
        Ok(Json::Object(plan)) => plan,
        _ => unreachable!("a canonical object reads back as an object"),
    };
    let prefix = format!("adventure-{number}-{}:", &digest(&source_json)[..8]);
    let mut mapping = JsonMap::new();
    for field in ["structure", "objectives", "secrets"] {
        let Some(items) = plan.get(field) else { continue };
        for item in list(items)? {
            if let Json::Object(map) = item {
                if map.contains_key("id") && !map.contains_key("setting_fact_id") {
                    let old = id_of(map)?;
                    if field != "secrets" && mapping.contains_key(&old) {
                        return Err(DomainError::value(
                            "Prepared story identities overlap; author distinct IDs in Builder",
                        ));
                    }
                    mapping.insert(old.clone(), Json::String(format!("{prefix}{old}")));
                }
            }
        }
    }
    let empty = Json::Object(JsonMap::new());
    let ending = plan.get("ending").unwrap_or(&empty);
    let outcomes = optional_member(ending, "outcomes")?.map(list).transpose()?.unwrap_or_default();
    for item in outcomes {
        let old = owned_text(member(item, "id")?)?;
        mapping.insert(old.clone(), Json::String(format!("{prefix}{old}")));
    }
    if mapping.values().any(|item| pystr::len(item.as_str().unwrap_or_default()) > 160) {
        return Err(DomainError::value(
            "An authored identity is too long to keep separate; shorten it in Builder",
        ));
    }
    for field in ["structure", "objectives", "secrets"] {
        // Python iterates the field's own value; only `dict` items are rewritten in place.
        let Some(Json::Array(items)) = plan.get_mut(field) else { continue };
        for item in items.iter_mut() {
            let Json::Object(map) = item else { continue };
            if !map.contains_key("setting_fact_id") && map.contains_key("id") {
                let new = mapped(&mapping, &map["id"])?;
                map.insert("id".into(), Json::String(new));
            }
            if field == "structure" {
                let objectives =
                    map.get("objectives").ok_or_else(|| DomainError::uncaught("KeyError", "'objectives'"))?;
                let mut rewritten = Vec::new();
                for key in list(objectives)? {
                    rewritten.push(Json::String(mapped(&mapping, key)?));
                }
                map.insert("objectives".into(), Json::Array(rewritten));
            }
            if field == "secrets" {
                let reveal =
                    map.get("reveal").ok_or_else(|| DomainError::uncaught("KeyError", "'reveal'"))?;
                let new = mapped(&mapping, member(reveal, "from_act")?)?;
                // The read above proved `reveal` is a dict.
                map.get_mut("reveal")
                    .and_then(Json::as_object_mut)
                    .expect("a dict")
                    .insert("from_act".into(), Json::String(new));
            }
        }
    }
    if let Some(Json::Object(ending)) = plan.get_mut("ending") {
        if let Some(Json::Array(outcomes)) = ending.get_mut("outcomes") {
            for item in outcomes.iter_mut() {
                // The first pass proved each outcome is a dict with an `id`.
                let map = item.as_object_mut().expect("a dict");
                let new = mapped(&mapping, &map["id"])?;
                map.insert("id".into(), Json::String(new));
            }
        }
    }
    Ok((plan, mapping))
}

/// `review_payload(value)`: an explicit narrative connection, including treatment of any
/// narrated future.
pub fn review_payload(value: &Json) -> DomainResult<JsonMap> {
    let fields = ["connection", "timeline", "reviewed"];
    let Some(map) =
        value.as_object().filter(|map| map.len() == 3 && fields.iter().all(|f| map.contains_key(*f)))
    else {
        return Err(DomainError::value(
            "Review how the adventure connects to this campaign before appending",
        ));
    };
    let note = match &map["connection"] {
        Json::String(note) if !pystr::strip(note).is_empty() && pystr::len(note) <= 4000 => note,
        _ => return Err(DomainError::value("Describe how this adventure fits the retained campaign facts")),
    };
    if map["timeline"].as_str() != Some("after") || map["reviewed"] != Json::Bool(true) {
        return Err(DomainError::value("Confirm the reviewed timeline and preserved campaign facts"));
    }
    let mut payload = map.clone();
    payload.insert("connection".into(), Json::from(pystr::strip(note)));
    Ok(payload)
}

/// `repr(dict(value))` of the saved identity mapping, the text the GM reads. Sylvia saves it as
/// a mapping; any other value is a damaged record.
fn dict_repr(value: &Json) -> DomainResult<String> {
    match value {
        Json::Object(_) => Ok(repr_json(value)),
        other => Err(DomainError::uncaught(
            "TypeError",
            format!("JSON {} is not an object", crate::json_read::json_type(other)),
        )),
    }
}

/// `metadata["request"]["review"]`.
fn review(metadata: &Json) -> DomainResult<&Json> {
    member(member(metadata, "request")?, "review")
}

/// `sequel_markdown(content)`: make the active preparation and the retained-state rule explicit
/// to the GM.
pub fn sequel_markdown(content: &JsonMap) -> DomainResult<String> {
    let metadata = content.get("sequel");
    let markdown = content.get("campaign_plan_markdown").map(owned_text).transpose()?.unwrap_or_default();
    let Some(metadata @ Json::Object(_)) = metadata else { return Ok(markdown) };
    let review = review(metadata)?;
    let timeline = text(member(review, "timeline")?)?;
    let connection = text(member(review, "connection")?)?;
    let mapping = dict_repr(member(metadata, "identity_mapping")?)?;
    Ok(format!(
        "# Appended authored adventure\n\n\
         This is new private preparation in the SAME campaign. All played history, characters, \
         world facts, boundaries, unresolved consequences and mechanical values remain true. \
         Do not apply this source's initial_state, starting party, starting location, or party \
         placements as a reset. Establish any transition through play. Earlier narrated futures \
         remain binding; do not rewind or erase them.\n\n\
         Reviewed timeline: {timeline}. Connection: {connection}\n\n\
         Read campaign_plan path 'adventures' for the complete retained sequence; use \
         'adventures/N/structured/...' or 'adventures/N/markdown' for earlier preparation. \
         The active structured Plan uses the reviewed identity mapping below. Use its exact \
         IDs in scenes, progress and reveals, even when the original prose uses older IDs.\n\n\
         Identity mapping: {mapping}\n\n{markdown}"
    ))
}

/// `sequel_preparation(content)`: application-owned continuation instructions for the
/// structured GM context.
pub fn sequel_preparation(content: &JsonMap) -> DomainResult<Option<JsonMap>> {
    let Some(metadata @ Json::Object(_)) = content.get("sequel") else { return Ok(None) };
    let review = review(metadata)?;
    let number = member(member(metadata, "preview")?, "number")?.clone();
    let connection = member(review, "connection")?.clone();
    let timeline = member(review, "timeline")?.clone();
    let mapping = member(metadata, "identity_mapping")?.clone();
    let payload = json!({
        "number": number,
        "connection": connection,
        "timeline": timeline,
        "continuity_rule": "Continue the SAME campaign. Keep played events, characters, world \
            facts, boundaries, unresolved consequences and mechanical values true.",
        "setup_rule": "Do not apply this source's initial_state, starting party, starting \
            location or placements as a reset. Establish any transition through play.",
        "timeline_rule": "Already narrated futures remain binding. Follow them; do not rewind \
            or erase them. Read the saved history when their details are needed.",
        "retained_preparation": {
            "source": "campaign_plan",
            "path": "adventures",
            "detail_paths": ["adventures/N/structured/...", "adventures/N/markdown"],
        },
        "identity_rule": "Use the active structured Plan's mapped IDs for scenes, progress \
            and reveals even if source prose uses older IDs. World identities are unchanged.",
        "identity_mapping": mapping,
    });
    Ok(payload.as_object().cloned())
}
