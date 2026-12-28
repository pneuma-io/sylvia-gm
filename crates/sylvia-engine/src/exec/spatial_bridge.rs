//! The spatial part of the authority state bridge: the package-local spatial engines one
//! mechanic execution opens, their snapshots, query results, mutations and evidence, and which
//! context variables are spatial and so private.
//!
//! The bridge reads each scene from package state itself (and, for a player's preview, through
//! the player-known scene boundary); this part takes the scene value it read.

use super::effect_events::{project_effect, publish_params, EffectEvent, EffectPresentation, EffectRequest};
use super::error::ExecError;
use crate::expr::value::Value;
use crate::spatial::{
    admit_spatial_query, admit_spatial_scene, mutate_spatial_scene, AdmittedSpatialScene, SpatialEngine,
    SpatialError,
};
use indexmap::IndexMap;
use std::collections::{HashMap, HashSet};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_library::canonical_json_bytes;

const MAX_SPATIAL_EVIDENCE: usize = 128;
const MAX_SPATIAL_RESULT_BYTES: usize = 2 * 1024 * 1024;

/// A spatial failure as the bridge raises it: a validation error, or one admission does not
/// classify.
pub fn spatial_error(error: SpatialError) -> ExecError {
    match error {
        SpatialError::Validation(error) => {
            ExecError::Python { class: "SpatialValidationError", message: error.to_string() }
        }
        SpatialError::Uncaught { error_type, message } => ExecError::Python { class: error_type, message },
    }
}

/// The scene's field in package state, from a `state.<field>` scene path.
pub fn scene_field(scene_path: &str) -> Result<&str, ExecError> {
    match scene_path.split_once('.') {
        Some(("state", field)) if !field.is_empty() => Ok(field),
        _ => Err(ExecError::package_runtime("Spatial scene must use a package-owned state path")),
    }
}

/// The scene value read from package state: a mapping, or the "unavailable" refusal.
pub fn scene_value(value: &Value) -> Result<Json, ExecError> {
    match value {
        Value::Dict(_) => super::bridge::json_safe(value),
        _ => Err(ExecError::package_runtime("Package-owned spatial scene is unavailable")),
    }
}

/// Geometry's float arithmetic in proof keys, `0.0` for any zero.
fn proof_number(value: &Json) -> Json {
    let number = value.as_f64().expect("an admitted number");
    let number = if number == 0.0 { 0.0 } else { number };
    Json::from(serde_json::Number::from_f64(number).expect("a finite number"))
}

/// Whether two scenes are the same to the last bit and in the same order, so admitting one gives
/// exactly what admitting the other gave. `==` isn't enough: it ignores the order of an object's
/// keys and takes 0.0 for -0.0.
fn identical(one: &Json, other: &Json) -> bool {
    match (one, other) {
        (Json::Object(one), Json::Object(other)) => {
            one.len() == other.len()
                && one.iter().zip(other).all(|((a, x), (b, y))| a == b && identical(x, y))
        }
        (Json::Array(one), Json::Array(other)) => {
            one.len() == other.len() && one.iter().zip(other).all(|(x, y)| identical(x, y))
        }
        (Json::Number(a), Json::Number(b)) => {
            a == b && a.as_f64().map(f64::to_bits) == b.as_f64().map(f64::to_bits)
        }
        _ => one == other,
    }
}

/// The spatial state of one bridge.
#[derive(Default)]
pub struct SpatialBridge {
    engines: IndexMap<String, SpatialEngine>,
    /// The scene each engine was last opened or advanced with. Every query brings its scene; one
    /// that hasn't changed isn't admitted again.
    admitted: HashMap<String, Json>,
    snapshots: HashMap<String, AdmittedSpatialScene>,
    recorded: HashSet<(String, String)>,
    private: HashSet<String>,
    evidence: Vec<JsonMap>,
    query_results: HashMap<(String, String, bool, Vec<u8>), JsonMap>,
    state_parameters: IndexMap<String, String>,
    aggregates: IndexMap<String, Vec<String>>,
    shots: Vec<JsonMap>,
    shots_unavailable: bool,
    effects: Vec<(EffectEvent, Vec<(String, String)>)>,
    effects_unavailable: bool,
}

impl std::fmt::Debug for SpatialBridge {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SpatialBridge")
            .field("scenes", &self.engines.keys().collect::<Vec<_>>())
            .field("evidence", &self.evidence.len())
            .finish()
    }
}

impl SpatialBridge {
    /// One engine per scene path, advanced when the scene's snapshot changed (past reading the
    /// scene).
    pub fn engine(&mut self, scene_path: &str, scene: &Json) -> Result<&mut SpatialEngine, ExecError> {
        if self.admitted.get(scene_path).is_some_and(|last| identical(last, scene)) {
            return Ok(&mut self.engines[scene_path]);
        }
        let admitted = admit_spatial_scene(scene).map_err(spatial_error)?;
        match self.engines.get_index_of(scene_path) {
            None => {
                let engine = SpatialEngine::new(scene).map_err(spatial_error)?;
                self.engines.insert(scene_path.to_owned(), engine);
            }
            Some(index) => {
                let engine = &mut self.engines[index];
                if admitted.snapshot_id != engine.snapshot().snapshot_id {
                    engine.replace_scene(scene).map_err(spatial_error)?;
                }
            }
        }
        self.admitted.insert(scene_path.to_owned(), scene.clone());
        Ok(&mut self.engines[scene_path])
    }

    fn record_evidence(&mut self, operation: &str, query: &Json, result: &JsonMap) -> Result<(), ExecError> {
        if self.evidence.len() >= MAX_SPATIAL_EVIDENCE {
            return Err(ExecError::package_runtime("Spatial query evidence exceeds the action limit"));
        }
        let bytes = canonical_json_bytes(&Json::Object(result.clone()));
        if bytes.len() > MAX_SPATIAL_RESULT_BYTES {
            return Err(ExecError::package_runtime("Spatial query result exceeds the action byte limit"));
        }
        let digest: String = sylvia_base::hash::sha256(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let mut evidence = JsonMap::new();
        evidence.insert("operation".into(), Json::from(operation));
        for key in ["map_id", "geometry_revision", "snapshot_id", "algorithm_version"] {
            evidence.insert(key.into(), result[key].clone());
        }
        evidence.insert("query".into(), query.clone());
        evidence.insert("ordered_result_sha256".into(), Json::String(digest));
        for key in ["target", "before", "after"] {
            if let Some(value) = result.get(key) {
                evidence.insert(key.into(), value.clone());
            }
        }
        self.evidence.push(evidence);
        Ok(())
    }

    /// The current snapshot's provenance, recorded as evidence once per scene and snapshot.
    pub fn snapshot(&mut self, scene_path: &str, scene: &Json) -> Result<Json, ExecError> {
        let snapshot = self.engine(scene_path, scene)?.snapshot().clone();
        let mut result = JsonMap::new();
        result.insert("kind".into(), Json::from("snapshot"));
        result.insert("map_id".into(), Json::from(snapshot.map_id.as_str()));
        result.insert("geometry_revision".into(), Json::from(snapshot.geometry_revision));
        result.insert("snapshot_id".into(), Json::from(snapshot.snapshot_id.as_str()));
        result.insert("algorithm_version".into(), Json::from(snapshot.algorithm_version));
        let key = (scene_path.to_owned(), snapshot.snapshot_id.clone());
        self.snapshots.insert(snapshot.snapshot_id.clone(), snapshot.clone());
        if !self.recorded.contains(&key) {
            let mut query = JsonMap::new();
            query.insert("kind".into(), Json::from("snapshot"));
            query.insert("map_id".into(), Json::from(snapshot.map_id.as_str()));
            self.record_evidence("snapshot", &Json::Object(query), &result)?;
            self.recorded.insert(key);
        }
        Ok(Json::Object(result))
    }

    /// One admitted query (past its input check), answered from this action's results when the
    /// same proof was already resolved, otherwise resolved and recorded as evidence.
    pub fn query(
        &mut self,
        scene_path: &str,
        scene: &Json,
        operation: &str,
        query: &JsonMap,
        snapshot: &Json,
    ) -> Result<Json, ExecError> {
        self.engine(scene_path, scene)?;
        let selected = if snapshot.is_null() {
            None
        } else {
            let Some(identity) = snapshot.get("snapshot_id").and_then(Json::as_str) else {
                return Err(ExecError::package_runtime("Spatial snapshot reference is invalid"));
            };
            match self.snapshots.get(identity) {
                Some(selected) => Some(selected.clone()),
                None => {
                    return Err(ExecError::package_runtime("Spatial snapshot is unavailable in this action"))
                }
            }
        };
        let admitted_scene = match &selected {
            Some(selected) => selected.clone(),
            None => self.engines[scene_path].snapshot().clone(),
        };
        let mut request = JsonMap::new();
        request.insert("kind".into(), Json::from(operation));
        for (key, value) in query {
            request.insert(key.clone(), value.clone());
        }
        let canonical =
            admit_spatial_query(&admitted_scene, &Json::Object(request)).map_err(spatial_error)?.as_payload();
        // An explicit-origin circle overlap depends only on the two body heights and the fixed
        // position, so its result survives a move that keeps them.
        let mut identity = admitted_scene.snapshot_id.clone();
        let mut proof = canonical.clone();
        if operation == "circle_overlap" {
            for field in ["origin", "destination"] {
                if let Some(Json::Array(items)) = proof.get(field).cloned() {
                    proof.insert(field.into(), Json::Array(items.iter().map(proof_number).collect()));
                }
            }
            for field in ["moving_radius", "fixed_radius"] {
                let value = proof_number(&proof[field]);
                proof.insert(field.into(), value);
            }
            if selected.is_none() && canonical.contains_key("origin") {
                let payload = admitted_scene.payload();
                let body = |field: &str| {
                    payload["entities"]
                        .as_array()
                        .expect("admitted entities")
                        .iter()
                        .find(|row| row["id"] == canonical[field])
                        .expect("an admitted body")
                };
                let (moving, fixed) = (body("moving_entity_id"), body("fixed_entity_id"));
                let facts = Json::Array(vec![
                    proof_number(&moving["height"]),
                    proof_number(&fixed["height"]),
                    Json::Array(
                        fixed["position"].as_array().expect("a position").iter().map(proof_number).collect(),
                    ),
                ]);
                let digest: String = sylvia_base::hash::sha256(canonical_json_bytes(&facts))
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                identity = format!("circle_overlap:{digest}");
            }
        }
        let key =
            (scene_path.to_owned(), identity, selected.is_some(), canonical_json_bytes(&Json::Object(proof)));
        if let Some(cached) = self.query_results.get(&key) {
            return Ok(Json::Object(cached.clone()));
        }
        let engine = &mut self.engines[scene_path];
        let result = engine
            .query(&Json::Object(canonical.clone()), selected.as_ref())
            .map_err(spatial_error)?
            .as_payload();
        self.record_evidence(operation, &Json::Object(canonical), &result)?;
        self.query_results.insert(key, result.clone());
        Ok(Json::Object(result))
    }

    /// The advanced scene (past the input check), which the bridge writes back to package
    /// state, and the mutation's evidence payload.
    pub fn mutation(
        &mut self,
        scene_path: &str,
        scene: &Json,
        request: &Json,
    ) -> Result<(JsonMap, Json), ExecError> {
        let engine = self.engine(scene_path, scene)?;
        let mutation = mutate_spatial_scene(engine.snapshot(), request).map_err(spatial_error)?;
        let advanced = mutation.scene.as_payload();
        let scene = Json::Object(advanced.clone());
        engine.replace_scene(&scene).map_err(spatial_error)?;
        self.admitted.insert(scene_path.to_owned(), scene);
        let result = mutation.as_payload();
        self.record_evidence("scene_mutation", request, &result)?;
        Ok((advanced, Json::Object(result)))
    }

    pub fn register_private(&mut self, name: &str) {
        self.private.insert(name.to_owned());
    }

    pub fn register_state_parameter(&mut self, name: &str, source: &str) {
        self.state_parameters.insert(name.to_owned(), source.to_owned());
    }

    /// Registers every text in the source expression as a spatial aggregate.
    pub fn register_aggregate(&mut self, name: &str, source: &Value) {
        fn visit(value: &Value, expressions: &mut Vec<String>) {
            match value {
                Value::Str(text) => {
                    if !expressions.iter().any(|known| **known == **text) {
                        expressions.push(text.to_string());
                    }
                }
                Value::Dict(map) => map.values().for_each(|child| visit(child, expressions)),
                Value::List(items) | Value::Tuple(items) => {
                    items.iter().for_each(|child| visit(child, expressions))
                }
                _ => {}
            }
        }
        visit(source, self.aggregates.entry(name.to_owned()).or_default());
    }

    /// The spatial results, the state parameters read from an open scene, and every aggregate
    /// built from either, to a fixed point.
    pub fn private_variables(&self) -> HashSet<String> {
        let paths: Vec<&String> = self.engines.keys().collect();
        let mut private = self.private.clone();
        for (name, source) in &self.state_parameters {
            if paths.iter().any(|path| source == *path || source.starts_with(&format!("{path}."))) {
                private.insert(name.clone());
            }
        }
        let mut pending: Vec<(&String, &Vec<String>)> = self.aggregates.iter().collect();
        loop {
            let copied: Vec<String> = pending
                .iter()
                .filter(|(_, expressions)| {
                    expressions.iter().any(|expression| {
                        identifiers(expression).iter().any(|token| private.contains(*token))
                            || paths.iter().any(|path| names_path(expression, path))
                    })
                })
                .map(|(name, _)| (*name).clone())
                .collect();
            if copied.is_empty() {
                break;
            }
            pending.retain(|(name, _)| !copied.contains(name));
            private.extend(copied);
            if pending.is_empty() {
                break;
            }
        }
        private
    }

    pub fn evidence(&self) -> &[JsonMap] {
        &self.evidence
    }

    /// Projects one shot against the snapshot it fired on. An invalid request, an unknown
    /// snapshot, another map or a suppressed cue only marks the presentation unavailable; a
    /// partial or failed action never plays back. `scene_of` reads a scene path's engine.
    pub fn record_shot(
        &mut self,
        request: &Value,
        scene_of: impl FnOnce(&str) -> Result<Json, ExecError>,
    ) -> Result<(), ExecError> {
        match self.shot(request, scene_of) {
            Ok(Some(cue)) => self.shots.push(cue),
            Ok(None) => self.shots_unavailable = true,
            Err(error) => {
                cosmetic(error)?;
                self.shots_unavailable = true;
            }
        }
        Ok(())
    }

    /// Projects one `play_effect` step against the snapshot it measured with, keeping the names
    /// of the published fields its params read. Failures are recorded as for shots.
    pub fn record_effect(
        &mut self,
        request: &Value,
        params: &[(String, String)],
        scene_of: impl FnOnce(&str) -> Result<Json, ExecError>,
    ) -> Result<(), ExecError> {
        match self.effect(request, scene_of) {
            Ok(Some(event)) => self.effects.push((event, params.to_vec())),
            Ok(None) => self.effects_unavailable = true,
            Err(error) => {
                cosmetic(error)?;
                self.effects_unavailable = true;
            }
        }
        Ok(())
    }

    /// The snapshot a cosmetic step names, when it is this execution's and on its scene's map.
    fn measured_snapshot(
        &mut self,
        map: &crate::expr::value::Dict,
        scene_of: impl FnOnce(&str) -> Result<Json, ExecError>,
    ) -> Result<Option<AdmittedSpatialScene>, ExecError> {
        let Some(Value::Dict(reference)) = map.get("snapshot") else { return Ok(None) };
        let snapshot = match reference.get("snapshot_id") {
            Some(Value::Str(identity)) => self.snapshots.get(&**identity).cloned(),
            _ => None,
        };
        let Some(snapshot) = snapshot else { return Ok(None) };
        let Some(Value::Str(scene_path)) = map.get("scene") else { return Ok(None) };
        let scene = scene_of(scene_path)?;
        if self.engine(scene_path, &scene)?.snapshot().map_id != snapshot.map_id {
            return Ok(None);
        }
        Ok(Some(snapshot))
    }

    fn shot(
        &mut self,
        request: &Value,
        scene_of: impl FnOnce(&str) -> Result<Json, ExecError>,
    ) -> Result<Option<JsonMap>, ExecError> {
        let Value::Dict(map) = request else { return Ok(None) };
        if self.shots.len() >= 256 {
            return Ok(None);
        }
        let Some(snapshot) = self.measured_snapshot(map, scene_of)? else { return Ok(None) };
        let mut cue_request = JsonMap::new();
        for (key, value) in map.iter().filter(|(key, _)| *key != "scene" && *key != "snapshot") {
            cue_request.insert(key.clone(), input_json(value)?);
        }
        Ok(super::shot_effects::project_shot_effect(&cue_request, &Json::Object(snapshot.as_payload())))
    }

    fn effect(
        &mut self,
        request: &Value,
        scene_of: impl FnOnce(&str) -> Result<Json, ExecError>,
    ) -> Result<Option<EffectEvent>, ExecError> {
        let Value::Dict(map) = request else { return Ok(None) };
        if self.effects.len() >= 256 {
            return Ok(None);
        }
        let Some(snapshot) = self.measured_snapshot(map, scene_of)? else { return Ok(None) };
        let fields: Vec<(String, Json)> = map
            .iter()
            .filter(|(key, _)| !matches!(key.as_str(), "scene" | "snapshot" | "params"))
            .map(|(key, value)| Ok((key.clone(), input_json(value)?)))
            .collect::<Result<_, ExecError>>()?;
        let Some(parsed) = EffectRequest::parse(Json::from_iter(fields)) else { return Ok(None) };
        Ok(project_effect(&parsed, &Json::from(snapshot.as_payload())))
    }

    /// The events recorded, each with its params read from the action's published result, and
    /// whether any step could not be shown.
    pub fn effect_presentation(&self, published: &Json) -> Option<EffectPresentation> {
        if self.effects.is_empty() && !self.effects_unavailable {
            return None;
        }
        let events = self
            .effects
            .iter()
            .map(|(event, params)| {
                let mut event = event.clone();
                publish_params(&mut event, params, published);
                event
            })
            .collect();
        Some(EffectPresentation { version: 1, events, unavailable: self.effects_unavailable })
    }

    /// `shot_presentation`: the cues recorded and whether any shot could not be shown.
    pub fn shot_presentation(&self) -> Option<JsonMap> {
        if self.shots.is_empty() && !self.shots_unavailable {
            return None;
        }
        let mut presentation = JsonMap::new();
        presentation.insert("version".into(), Json::from(1));
        presentation
            .insert("shots".into(), Json::Array(self.shots.iter().cloned().map(Json::Object).collect()));
        presentation.insert("unavailable".into(), Json::Bool(self.shots_unavailable));
        Some(presentation)
    }
}

/// Type, value, key, package-runtime and spatial validation errors in a cosmetic step are caught
/// and only mark its presentation unavailable; anything else fails the mechanic.
fn cosmetic(error: ExecError) -> Result<(), ExecError> {
    let caught = matches!(
        error.class_name(),
        "TypeError" | "ValueError" | "KeyError" | "PackageRuntimeError" | "SpatialValidationError"
    );
    if caught {
        Ok(())
    } else {
        Err(error)
    }
}

/// The identifiers `[A-Za-z_][A-Za-z0-9_]*` in the expression.
fn identifiers(expression: &str) -> Vec<&str> {
    let bytes = expression.as_bytes();
    let mut tokens = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index].is_ascii_alphabetic() || bytes[index] == b'_' {
            let start = index;
            while index < bytes.len() && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_') {
                index += 1;
            }
            tokens.push(&expression[start..index]);
        } else {
            index += 1;
        }
    }
    tokens
}

/// A word character.
fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the expression names `path` with no word character or `.` before it and the end,
/// `.`, whitespace or `[` after it.
fn names_path(expression: &str, path: &str) -> bool {
    let mut start = 0;
    while let Some(offset) = expression[start..].find(path) {
        let at = start + offset;
        let before = expression[..at].chars().next_back();
        let after = expression[at + path.len()..].chars().next();
        let clear_before = !before.is_some_and(|c| word(c) || c == '.');
        let clear_after = match after {
            None => true,
            Some(c) => c == '.' || c == '[' || c.is_whitespace(),
        };
        if clear_before && clear_after {
            return true;
        }
        start = at + expression[at..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// A resolved spatial input as the JSON admission reads.
pub fn input_json(value: &Value) -> Result<Json, ExecError> {
    super::bridge::json_safe(value)
}

/// A mutation's or query's JSON result as an execution value.
pub fn result_value(result: Json) -> Value {
    Value::from_json(&result)
}

/// The advanced scene as the value the bridge writes back.
pub fn scene_value_of(scene: JsonMap) -> Value {
    Value::from_json(&Json::Object(scene))
}

#[cfg(test)]
mod tests {
    use super::identical;
    use serde_json::json;

    #[test]
    fn only_the_very_same_scene_is_identical() {
        let scene = json!({"a": [0.0, 1], "b": {"c": null, "d": "x"}});
        assert!(identical(&scene, &scene.clone()));
        for other in [
            json!({"a": [-0.0, 1], "b": {"c": null, "d": "x"}}),
            json!({"a": [0.0, 1.0], "b": {"c": null, "d": "x"}}),
            json!({"a": [0.0, 1], "b": {"d": "x", "c": null}}),
            json!({"a": [0.0, 1, 2], "b": {"c": null, "d": "x"}}),
            json!({"a": [0.0, 1], "b": {"c": null}}),
        ] {
            assert!(!identical(&scene, &other), "{other}");
        }
    }
}
