//! The player-known scene: what players are shown of a scene, and each shown object's public
//! display record. It sits with the spatial engine because the bridge's shot presentation
//! needs it too; `sylvia-app::tactical_grid` re-exports it.

use super::{admit_spatial_query, admit_spatial_scene, AdmittedSpatialScene, SpatialError};
use std::collections::{BTreeMap, HashSet};
use sylvia_base::{Json, JsonMap};

/// The closed public presentation record.
const DISPLAY_FIELDS: [&str; 11] = [
    "label",
    "kind",
    "state",
    "stance",
    "side",
    "color",
    "icon",
    "interactive",
    "height_label",
    "material_label",
    "display_geometry",
];
const MAX_LABEL_BYTES: usize = 256;

/// Whether a spatial admission failure is one the caller recovers from (a validation, type or
/// value error).
pub fn caught(error: &SpatialError) -> bool {
    match error {
        SpatialError::Validation(_) => true,
        SpatialError::Uncaught { error_type, .. } => matches!(*error_type, "TypeError" | "ValueError"),
    }
}

/// Not blank, equal to its own strip, within `limit` UTF-8 bytes.
fn trimmed_text(text: &str, limit: usize) -> bool {
    let stripped = sylvia_base::text::strip(text);
    !stripped.is_empty() && stripped == text && text.len() <= limit
}

/// The closed public presentation record, or `None` (hidden). A zone's display geometry is
/// admitted against `scene`.
pub fn public_display(
    metadata: &Json,
    scene: Option<&AdmittedSpatialScene>,
    visible_anchors: Option<&HashSet<String>>,
) -> Result<Option<JsonMap>, SpatialError> {
    let Json::Object(metadata) = metadata else { return Ok(None) };
    match metadata.get("display_anchor") {
        None | Some(Json::Null) => {}
        Some(Json::String(anchor)) if visible_anchors.is_some_and(|anchors| anchors.contains(anchor)) => {}
        Some(_) => return Ok(None),
    }
    let Some(Json::Object(raw)) = metadata.get("player") else { return Ok(None) };
    if raw.keys().any(|key| !DISPLAY_FIELDS.contains(&key.as_str())) {
        return Ok(None);
    }
    let (Some(Json::String(label)), Some(Json::String(kind))) = (raw.get("label"), raw.get("kind")) else {
        return Ok(None);
    };
    if !trimmed_text(label, MAX_LABEL_BYTES) || !trimmed_text(kind, 64) {
        return Ok(None);
    }
    let mut result = JsonMap::new();
    result.insert("label".into(), Json::String(label.clone()));
    result.insert("kind".into(), Json::String(kind.clone()));
    for field in ["state", "stance", "side", "color", "icon", "height_label", "material_label"] {
        match raw.get(field) {
            None | Some(Json::Null) => {}
            Some(Json::String(item)) if trimmed_text(item, MAX_LABEL_BYTES) => {
                result.insert(field.into(), Json::String(item.clone()));
            }
            Some(_) => return Ok(None),
        }
    }
    match raw.get("interactive") {
        None | Some(Json::Null) => {}
        Some(Json::Bool(flag)) => {
            result.insert("interactive".into(), Json::Bool(*flag));
        }
        Some(_) => return Ok(None),
    }
    if let Some(geometry) = raw.get("display_geometry") {
        let Some(scene) = scene else { return Ok(None) };
        let Json::Object(shape) = geometry else { return Ok(None) };
        if !matches!(shape.get("kind").and_then(Json::as_str), Some("cone" | "prism")) {
            return Ok(None);
        }
        // Admission validates a closed public shape without executing a query or reading
        // recipients.
        let query = serde_json::json!({
            "kind": "area", "map_id": scene.map_id, "shape": geometry, "include": ["zones"], "max_results": 1,
        });
        match admit_spatial_query(scene, &query) {
            Ok(admitted) => {
                let shape = admitted.as_payload().get("shape").cloned().unwrap_or(Json::Null);
                result.insert("display_geometry".into(), shape);
            }
            Err(error) if caught(&error) => return Ok(None),
            Err(error) => return Err(error),
        }
    }
    Ok(Some(result))
}

/// Active entities with a public display.
pub fn visible_anchor_ids(scene: &JsonMap) -> Result<HashSet<String>, SpatialError> {
    let mut anchors = HashSet::new();
    for item in scene["entities"].as_array().expect("admitted entities") {
        if item["active"] == Json::Bool(true) && public_display(&item["metadata"], None, None)?.is_some() {
            anchors.insert(item["id"].as_str().expect("an admitted identity").to_owned());
        }
    }
    Ok(anchors)
}

/// The admitted scene with only its publicly displayed geometry, entities and zones. Kept
/// rows carry their mechanical metadata (`retain_metadata`, for internal Ruleset previews)
/// or `{"player": display}`.
pub fn player_known_spatial_scene(value: &Json, retain_metadata: bool) -> Result<JsonMap, SpatialError> {
    let admitted = admit_spatial_scene(value)?;
    let mut scene = admitted.as_payload();
    let anchors = visible_anchor_ids(&scene)?;
    for category in ["geometry", "entities", "zones"] {
        let zones = category == "zones";
        let mut kept = Vec::new();
        for item in scene[category].as_array().expect("admitted rows") {
            let Json::Object(row) = item else { unreachable!("admitted rows are objects") };
            let display =
                public_display(&row["metadata"], zones.then_some(&admitted), zones.then_some(&anchors))?;
            if let Some(display) = display {
                let mut row = row.clone();
                if !retain_metadata {
                    let mut player = JsonMap::new();
                    player.insert("player".into(), Json::Object(display));
                    row.insert("metadata".into(), Json::Object(player));
                }
                kept.push(Json::Object(row));
            }
        }
        scene.insert(category.into(), Json::Array(kept));
    }
    Ok(scene)
}

/// The sections every spatial scene has.
const SCENE_SECTIONS: [&str; 5] = ["map", "entities", "geometry", "zones", "terrain"];

/// The same scene membership boundary applied to every nested scene, before Ruleset preview
/// evaluation.
pub fn player_known_spatial_value(value: &Json) -> Result<Json, SpatialError> {
    Ok(match value {
        Json::Object(map) => {
            if is_scene(map) {
                Json::Object(player_known_spatial_scene(value, true)?)
            } else {
                let mut projected = JsonMap::new();
                for (key, child) in map {
                    projected.insert(key.clone(), player_known_spatial_value(child)?);
                }
                Json::Object(projected)
            }
        }
        Json::Array(items) => {
            Json::Array(items.iter().map(player_known_spatial_value).collect::<Result<_, _>>()?)
        }
        other => other.clone(),
    })
}

/// Whether a value is a saved scene. A `format` of `1`, `1.0` or `true` counts as 1.
fn is_scene(map: &JsonMap) -> bool {
    let format_is_one = match map.get("format") {
        Some(Json::Number(number)) => number.as_f64() == Some(1.0),
        Some(Json::Bool(flag)) => *flag,
        _ => false,
    };
    format_is_one && SCENE_SECTIONS.iter().all(|key| map.contains_key(*key))
}

/// Who each body of the scenes in `state` is, but `mover`, taken out of them, by body: the others
/// then stand where they stood and nothing they might do is known. [`name_bodies`] puts them back.
pub fn bodies_only(state: &mut JsonMap, mover: &str) -> BTreeMap<String, Json> {
    let mut names = BTreeMap::new();
    each_body(state, &mut |id, metadata| {
        if metadata.get(PARTICIPANT).is_some_and(|who| who != mover) {
            names.extend(metadata.remove(PARTICIPANT).map(|who| (id.to_owned(), who)));
        }
    });
    names
}

/// Puts back what [`bodies_only`] took.
pub fn name_bodies(state: &mut JsonMap, names: &BTreeMap<String, Json>) {
    each_body(state, &mut |id, metadata| {
        if let Some(who) = names.get(id) {
            metadata.insert(PARTICIPANT.into(), who.clone());
        }
    });
}

const PARTICIPANT: &str = "participant_ref";

fn each_body(state: &mut JsonMap, visit: &mut impl FnMut(&str, &mut JsonMap)) {
    if !is_scene(state) {
        for value in state.values_mut() {
            match value {
                Json::Object(map) => each_body(map, visit),
                Json::Array(items) => {
                    items.iter_mut().filter_map(Json::as_object_mut).for_each(|map| each_body(map, visit));
                }
                _ => {}
            }
        }
        return;
    }
    let bodies = state.get_mut("entities").and_then(Json::as_array_mut).into_iter().flatten();
    for body in bodies.filter_map(Json::as_object_mut) {
        let id = body.get("id").and_then(Json::as_str).unwrap_or_default().to_owned();
        if let Some(metadata) = body.get_mut("metadata").and_then(Json::as_object_mut) {
            visit(&id, metadata);
        }
    }
}
