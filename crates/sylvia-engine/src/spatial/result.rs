//! Result admission, with the intersection and reference shapes it checks.

use super::kind::{ObjectKind, QueryKind};
use super::query::{grid_cell_counts, scene_bounds};
use super::scene::{
    array, boolean, capture_payload, cell, choice, coordinate, float, floats, identity, integer, metadata,
    number, object, object_kind, reject, Admit, CROSS_MAP, MAX_ENTITIES, MAX_GEOMETRY, MAX_TOTAL_CELLS,
};
use super::{AdmittedSpatialScene, SpatialError, SPATIAL_ALGORITHM_VERSION};
use serde_json::json;
use std::collections::HashSet;
use sylvia_base::{Json, JsonMap};

const RESULT_INVALID: &str = "spatial_result_invalid";
const PROVENANCE: [&str; 5] = ["kind", "map_id", "snapshot_id", "geometry_revision", "algorithm_version"];

/// A result's keys beyond the provenance keys.
const fn result_keys(kind: QueryKind) -> &'static [&'static str] {
    match kind {
        QueryKind::CircleRoute => &["found", "points", "distance", "truncated", "tests"],
        QueryKind::CircleOverlap => &["hit", "entry", "exit", "starts_inside", "ends_inside"],
        QueryKind::BodyProximity => &["hit", "entry", "exit", "minimum_distance"],
        QueryKind::Sweep => &["supported", "clear", "distance", "blockers", "reason"],
        QueryKind::Placement => &["supported", "found", "position", "distance", "reason", "examined"],
        QueryKind::Ray => &["cells", "intersections", "truncated"],
        QueryKind::Exposure => &["samples", "visible_samples", "exposure", "occluders"],
        QueryKind::Path => &["found", "cells", "cost", "expanded", "truncated"],
        QueryKind::CrossedZones => &["crossings", "truncated"],
        QueryKind::CrossedTerrain => &["pieces"],
        QueryKind::Area => &["results", "truncated"],
    }
}

/// One closed canonical result bound to an immutable scene identity.
#[derive(Debug, Clone, PartialEq)]
pub struct AdmittedSpatialResult {
    payload: JsonMap,
    pub kind: QueryKind,
    pub snapshot_id: String,
}

impl AdmittedSpatialResult {
    /// The canonical result.
    pub fn as_payload(&self) -> JsonMap {
        self.payload.clone()
    }
}

/// `value != integer` under numeric equality, where `true == 1` and `3.0 == 3`.
fn differs_from(value: &Json, integer: i64) -> bool {
    match value {
        Json::Bool(flag) => i64::from(*flag) != integer,
        Json::Number(number) => {
            if let Some(int) = number.as_i64() {
                int != integer
            } else if number.as_u64().is_some() {
                true
            } else {
                let x = number.as_f64().unwrap();
                !(x.fract() == 0.0 && (-9.3e18..=9.3e18).contains(&x) && x as i128 == i128::from(integer))
            }
        }
        _ => true,
    }
}

struct SceneIds {
    geometry: HashSet<String>,
    entity: HashSet<String>,
    zone: HashSet<String>,
}

impl SceneIds {
    fn of(&self, kind: ObjectKind) -> &HashSet<String> {
        match kind {
            ObjectKind::Geometry => &self.geometry,
            ObjectKind::Entity => &self.entity,
            ObjectKind::Zone => &self.zone,
        }
    }
}

fn ids(scene: &JsonMap, collection: &str) -> HashSet<String> {
    scene[collection]
        .as_array()
        .expect("admitted")
        .iter()
        .map(|entry| entry["id"].as_str().unwrap().to_owned())
        .collect()
}

fn intersection(value: &Json, scene_ids: &SceneIds, path: &str) -> Admit<Json> {
    let code = RESULT_INVALID;
    let item = object(value, &["kind", "id", "distance", "t", "point", "normal", "metadata"], code, path)?;
    let kind = object_kind(
        &item["kind"],
        &[ObjectKind::Geometry, ObjectKind::Entity],
        code,
        &format!("{path}.kind"),
    )?;
    let id = identity(&item["id"], code, &format!("{path}.id"))?;
    if !scene_ids.of(kind).contains(&id) {
        return reject("Intersection identity is unknown", code, format!("{path}.id"));
    }
    let distance = number(&item["distance"], Some(0.0), code, &format!("{path}.distance"))?;
    let parameter = number(&item["t"], Some(0.0), code, &format!("{path}.t"))?;
    if float(&parameter) > 1.0 {
        return reject("Intersection parameter exceeds the ray", code, format!("{path}.t"));
    }
    let point = coordinate(&item["point"], 3, code, &format!("{path}.point"))?;
    let normal = coordinate(&item["normal"], 3, code, &format!("{path}.normal"))?;
    let meta = metadata(&item["metadata"], code, &format!("{path}.metadata"))?;
    Ok(
        json!({"kind": kind, "id": id, "distance": distance, "t": parameter, "point": point, "normal": normal, "metadata": meta}),
    )
}

fn reference(value: &Json, scene_ids: &SceneIds, allowed: &[ObjectKind], path: &str) -> Admit<Json> {
    let code = RESULT_INVALID;
    let item = object(value, &["kind", "id", "metadata"], code, path)?;
    let kind = object_kind(&item["kind"], allowed, code, &format!("{path}.kind"))?;
    let id = identity(&item["id"], code, &format!("{path}.id"))?;
    if !scene_ids.of(kind).contains(&id) {
        return reject("Spatial result identity is unknown", code, format!("{path}.id"));
    }
    let meta = metadata(&item["metadata"], code, &format!("{path}.metadata"))?;
    Ok(json!({"kind": kind, "id": id, "metadata": meta}))
}

/// A thing in an area. A creature whose move was followed has the parts of the move, from 0 to 1, at
/// which it first and last touches the area.
fn area_result(value: &Json, scene_ids: &SceneIds, path: &str) -> Admit<Json> {
    let parts = ["entry", "exit"].map(|name| value.get(name).cloned());
    let [Some(entry), Some(exit)] = parts else {
        return reference(value, scene_ids, &ObjectKind::ALL, path);
    };
    let mut plain = value.clone();
    for name in ["entry", "exit"] {
        plain.as_object_mut().expect("an area result").remove(name);
    }
    let mut row = reference(&plain, scene_ids, &[ObjectKind::Entity], path)?;
    let entry = number(&entry, Some(0.0), RESULT_INVALID, &format!("{path}.entry"))?;
    let exit = number(&exit, Some(0.0), RESULT_INVALID, &format!("{path}.exit"))?;
    if float(&entry) > float(&exit) || float(&exit) > 1.0 {
        return reject("Area entry and exit must be parts of the move", RESULT_INVALID, path);
    }
    row["entry"] = entry;
    row["exit"] = exit;
    Ok(row)
}

fn text(value: &Json, key: &str) -> String {
    value[key].as_str().unwrap_or_default().to_owned()
}

fn sort_references(items: &mut [Json]) {
    items.sort_by_key(|item| (text(item, "kind"), text(item, "id")));
}

/// Checks a result's closed shape and snapshot provenance.
pub fn admit_spatial_result(
    scene: &AdmittedSpatialScene,
    value: &Json,
) -> Result<AdmittedSpatialResult, SpatialError> {
    Ok(admit(scene, value)?)
}

fn admit(scene: &AdmittedSpatialScene, value: &Json) -> Admit<AdmittedSpatialResult> {
    let code = RESULT_INVALID;
    let payload = capture_payload(value, code)?;
    let Some(kind) = payload.get("kind").and_then(Json::as_str).and_then(QueryKind::parse) else {
        return reject("Spatial result kind is invalid", code, "$.kind");
    };
    let mut expected: Vec<&str> = PROVENANCE.iter().chain(result_keys(kind)).copied().collect();
    // A body_proximity query that asked for `points` carries them too.
    let points = kind == QueryKind::BodyProximity && payload.contains_key("exit_point");
    if points {
        expected.extend(["entry_point", "exit_point"]);
    }
    // A placement on a lattice says what kept the mover from the nearest place.
    let lattice = kind == QueryKind::Placement && payload.contains_key("blocked_by");
    if lattice {
        expected.push("blocked_by");
    }
    let root = Json::Object(payload.clone());
    let item = object(&root, &expected, code, "$")?;
    if item["map_id"].as_str() != Some(scene.map_id.as_str()) {
        return reject("Spatial result belongs to another map", CROSS_MAP, "$.map_id");
    }
    if item["snapshot_id"].as_str() != Some(scene.snapshot_id.as_str()) {
        return reject("Spatial result snapshot is stale", code, "$.snapshot_id");
    }
    if differs_from(&item["geometry_revision"], scene.geometry_revision) {
        return reject("Spatial result revision is stale", code, "$.geometry_revision");
    }
    if item["algorithm_version"].as_str() != Some(SPATIAL_ALGORITHM_VERSION) {
        return reject("Spatial result algorithm version is invalid", code, "$.algorithm_version");
    }
    let admitted = scene.payload();
    let bounds = scene_bounds(admitted);
    let axis_cells = grid_cell_counts(admitted);
    let scene_ids = SceneIds {
        geometry: ids(admitted, "geometry"),
        entity: ids(admitted, "entities"),
        zone: ids(admitted, "zones"),
    };
    let mut normalized = JsonMap::new();
    normalized.insert("kind".into(), json!(kind.as_str()));
    normalized.insert("map_id".into(), json!(scene.map_id));
    normalized.insert("snapshot_id".into(), json!(scene.snapshot_id));
    normalized.insert("geometry_revision".into(), json!(scene.geometry_revision));
    normalized.insert("algorithm_version".into(), json!(SPATIAL_ALGORITHM_VERSION));
    let mut put = |key: &str, value: Json| {
        normalized.insert(key.to_owned(), value);
    };
    let cells_of = |value: &Json, maximum: usize, message: &'static str| -> Admit<Vec<[i64; 2]>> {
        let input = array(value, if message.starts_with("Ray") { 1 } else { 0 }, maximum, code, "$.cells")?;
        let mut cells = Vec::new();
        for (index, raw) in input.iter().enumerate() {
            cells.push(cell(raw, code, &format!("$.cells[{index}]"))?);
        }
        if cells.iter().any(|c| (0..2).any(|i| c[i] >= axis_cells[i])) {
            return reject(message, code, "$.cells");
        }
        Ok(cells)
    };
    match kind {
        QueryKind::Ray => {
            let cells = cells_of(
                &item["cells"],
                (axis_cells[0] + axis_cells[1] + 2) as usize,
                "Ray traversal cell is outside map bounds",
            )?;
            let input = array(&item["intersections"], 0, 1024, code, "$.intersections")?;
            let mut hits = Vec::new();
            for (index, raw) in input.iter().enumerate() {
                hits.push(intersection(raw, &scene_ids, &format!("$.intersections[{index}]"))?);
            }
            hits.sort_by(|a, b| {
                float(&a["t"])
                    .partial_cmp(&float(&b["t"]))
                    .expect("finite")
                    .then_with(|| (text(a, "kind"), text(a, "id")).cmp(&(text(b, "kind"), text(b, "id"))))
            });
            let truncated = boolean(&item["truncated"], code, "$.truncated")?;
            put("cells", json!(cells));
            put("intersections", Json::Array(hits));
            put("truncated", json!(truncated));
        }
        QueryKind::Exposure => {
            let input = array(&item["samples"], 1, 81, code, "$.samples")?;
            let mut samples = Vec::new();
            for (index, raw) in input.iter().enumerate() {
                let path = format!("$.samples[{index}]");
                let sample = object(raw, &["point", "visible", "occluders"], code, &path)?;
                let point = coordinate(&sample["point"], 3, code, &format!("{path}.point"))?;
                if !bounds.inside(&floats(&point)) {
                    return reject("Exposure sample is outside map bounds", code, format!("{path}.point"));
                }
                let occluders_input =
                    array(&sample["occluders"], 0, 1024, code, &format!("{path}.occluders"))?;
                let visible = boolean(&sample["visible"], code, &format!("{path}.visible"))?;
                let mut occluders = Vec::new();
                for (occluder_index, raw) in occluders_input.iter().enumerate() {
                    occluders.push(intersection(
                        raw,
                        &scene_ids,
                        &format!("{path}.occluders[{occluder_index}]"),
                    )?);
                }
                samples.push(json!({"point": point, "visible": visible, "occluders": occluders}));
            }
            let visible_samples =
                integer(&item["visible_samples"], 0, samples.len() as i64, code, "$.visible_samples")?;
            let exposure = number(&item["exposure"], Some(0.0), code, "$.exposure")?;
            if float(&exposure) > 1.0 {
                return reject("Exposure fraction exceeds one", code, "$.exposure");
            }
            let input = array(&item["occluders"], 0, 1024, code, "$.occluders")?;
            let mut occluders = Vec::new();
            for (index, raw) in input.iter().enumerate() {
                occluders.push(reference(
                    raw,
                    &scene_ids,
                    &[ObjectKind::Geometry, ObjectKind::Entity],
                    &format!("$.occluders[{index}]"),
                )?);
            }
            sort_references(&mut occluders);
            put("samples", Json::Array(samples));
            put("visible_samples", json!(visible_samples));
            put("exposure", exposure);
            put("occluders", Json::Array(occluders));
        }
        QueryKind::CircleRoute => {
            let found = boolean(&item["found"], code, "$.found")?;
            let (minimum, maximum) = if found { (2, 258) } else { (0, 0) };
            let mut points = Vec::new();
            for point in array(&item["points"], minimum, maximum, code, "$.points")? {
                points.push(coordinate(point, 3, code, "$.points")?);
            }
            let mut distance = item["distance"].clone();
            if found {
                distance = number(&distance, Some(0.0), code, "$.distance")?;
            } else if !distance.is_null() {
                return reject("Missing route distance must be null", code, "$.distance");
            }
            let truncated = boolean(&item["truncated"], code, "$.truncated")?;
            if found && truncated {
                return reject("A retained route cannot be truncated", code, "$.truncated");
            }
            let tests = integer(&item["tests"], 0, 16384, code, "$.tests")?;
            put("found", json!(found));
            put("points", json!(points));
            put("distance", distance);
            put("truncated", json!(truncated));
            put("tests", json!(tests));
        }
        QueryKind::BodyProximity | QueryKind::CircleOverlap => {
            let hit = boolean(&item["hit"], code, "$.hit")?;
            let mut interval = Vec::new();
            for name in ["entry", "exit"] {
                let mut value = item[name].clone();
                if hit {
                    value = number(&value, Some(0.0), code, &format!("$.{name}"))?;
                    if float(&value) > 1.0 {
                        return reject("Proximity parameter exceeds one", code, format!("$.{name}"));
                    }
                } else if !value.is_null() {
                    return reject("Missed proximity interval must be null", code, format!("$.{name}"));
                }
                interval.push(value);
            }
            if hit && float(&interval[0]) > float(&interval[1]) {
                return reject("Proximity interval is reversed", code, "$");
            }
            put("hit", json!(hit));
            put("entry", interval[0].clone());
            put("exit", interval[1].clone());
            if kind == QueryKind::BodyProximity {
                put(
                    "minimum_distance",
                    number(&item["minimum_distance"], Some(0.0), code, "$.minimum_distance")?,
                );
                if points {
                    for name in ["entry_point", "exit_point"] {
                        let path = format!("$.{name}");
                        let value = &item[name];
                        if hit {
                            let point = coordinate(value, 3, code, &path)?;
                            if !bounds.inside(&floats(&point)) {
                                return reject("Proximity point is outside map bounds", code, path);
                            }
                            put(name, json!(point));
                        } else if value.is_null() {
                            put(name, Json::Null);
                        } else {
                            return reject("Missed proximity point must be null", code, path);
                        }
                    }
                }
            } else {
                for name in ["starts_inside", "ends_inside"] {
                    let flag = boolean(&item[name], code, &format!("$.{name}"))?;
                    put(name, json!(flag));
                    if flag && !hit {
                        return reject("Occupied endpoint requires an overlap", code, format!("$.{name}"));
                    }
                }
            }
        }
        QueryKind::Sweep => {
            let supported = boolean(&item["supported"], code, "$.supported")?;
            let clear = boolean(&item["clear"], code, "$.clear")?;
            let reason = choice(
                &item["reason"],
                &["clear", "blocked", "out_of_bounds", "unsupported_geometry"],
                code,
                "$.reason",
            )?;
            let mut blockers = Vec::new();
            for (index, raw) in array(&item["blockers"], 0, MAX_GEOMETRY + MAX_ENTITIES, code, "$.blockers")?
                .iter()
                .enumerate()
            {
                let path = format!("$.blockers[{index}]");
                let blocker = object(raw, &["kind", "id"], code, &path)?;
                let blocker_kind = object_kind(
                    &blocker["kind"],
                    &[ObjectKind::Geometry, ObjectKind::Entity],
                    code,
                    &format!("{path}.kind"),
                )?;
                let blocker_id = identity(&blocker["id"], code, &format!("{path}.id"))?;
                if !scene_ids.of(blocker_kind).contains(&blocker_id) {
                    return reject("Sweep blocker is unknown", code, format!("{path}.id"));
                }
                blockers.push((blocker_kind, blocker_id));
            }
            if blockers.iter().collect::<HashSet<_>>().len() != blockers.len() {
                return reject("Sweep blockers must be unique", code, "$.blockers");
            }
            if clear != (reason == "clear")
                || supported != (reason != "unsupported_geometry")
                || blockers.is_empty() == (reason == "blocked")
            {
                return reject("Sweep result is inconsistent", code, "$");
            }
            blockers.sort();
            let distance = number(&item["distance"], Some(0.0), code, "$.distance")?;
            put("supported", json!(supported));
            put("clear", json!(clear));
            put("reason", json!(reason));
            put(
                "blockers",
                Json::Array(blockers.iter().map(|(kind, id)| json!({"kind": kind, "id": id})).collect()),
            );
            put("distance", distance);
        }
        QueryKind::Placement => {
            let supported = boolean(&item["supported"], code, "$.supported")?;
            let found = boolean(&item["found"], code, "$.found")?;
            let reason = choice(
                &item["reason"],
                &["placed", "no_placement", "unsupported_geometry", "candidate_limit"],
                code,
                "$.reason",
            )?;
            let position = if item["position"].is_null() {
                None
            } else {
                Some(coordinate(&item["position"], 3, code, "$.position")?)
            };
            let distance = if item["distance"].is_null() {
                None
            } else {
                Some(number(&item["distance"], Some(0.0), code, "$.distance")?)
            };
            if found != (position.is_some() && distance.is_some())
                || (found && (!supported || reason != "placed"))
                || supported != (reason == "placed" || reason == "no_placement")
            {
                return reject("Placement result is inconsistent", code, "$");
            }
            if let Some(point) = &position {
                if !bounds.inside(&floats(point)) {
                    return reject("Placement position is outside map bounds", code, "$.position");
                }
            }
            let examined = integer(&item["examined"], 0, 100_000, code, "$.examined")?;
            put("supported", json!(supported));
            put("found", json!(found));
            put("position", position.map_or(Json::Null, |point| json!(point)));
            put("distance", distance.unwrap_or(Json::Null));
            put("reason", json!(reason));
            put("examined", json!(examined));
            if lattice {
                let blocked_by = &item["blocked_by"];
                if !blocked_by.is_null() {
                    let blockers = ["origin", "bounds", "geometry", "entity", "surface", "reach", "places"];
                    choice(blocked_by, &blockers, code, "$.blocked_by")?;
                }
                if found != blocked_by.is_null() {
                    return reject("Placement result is inconsistent", code, "$.blocked_by");
                }
                put("blocked_by", blocked_by.clone());
            }
        }
        QueryKind::Path => {
            let cells =
                cells_of(&item["cells"], MAX_TOTAL_CELLS as usize, "Path cell is outside map bounds")?;
            let found = boolean(&item["found"], code, "$.found")?;
            let cost = if item["cost"].is_null() {
                None
            } else {
                Some(number(&item["cost"], Some(0.0), code, "$.cost")?)
            };
            if found != !cells.is_empty() || found != cost.is_some() {
                return reject("Path found state is inconsistent", code, "$");
            }
            let expanded = integer(&item["expanded"], 0, MAX_TOTAL_CELLS, code, "$.expanded")?;
            let truncated = boolean(&item["truncated"], code, "$.truncated")?;
            put("found", json!(found));
            put("cells", json!(cells));
            put("cost", cost.unwrap_or(Json::Null));
            put("expanded", json!(expanded));
            put("truncated", json!(truncated));
        }
        QueryKind::CrossedZones => {
            let input = array(&item["crossings"], 0, 4096, code, "$.crossings")?;
            let mut crossings = Vec::new();
            for (index, raw) in input.iter().enumerate() {
                let path = format!("$.crossings[{index}]");
                let crossing = object(
                    raw,
                    &["zone_id", "segment_index", "t", "point", "distance", "metadata"],
                    code,
                    &path,
                )?;
                let zone_id = identity(&crossing["zone_id"], code, &format!("{path}.zone_id"))?;
                if !scene_ids.zone.contains(&zone_id) {
                    return reject("Zone crossing identity is unknown", code, format!("{path}.zone_id"));
                }
                let parameter = number(&crossing["t"], Some(0.0), code, &format!("{path}.t"))?;
                if float(&parameter) > 1.0 {
                    return reject("Zone crossing parameter exceeds segment", code, format!("{path}.t"));
                }
                let segment =
                    integer(&crossing["segment_index"], 0, 254, code, &format!("{path}.segment_index"))?;
                let point = coordinate(&crossing["point"], 3, code, &format!("{path}.point"))?;
                let distance = number(&crossing["distance"], Some(0.0), code, &format!("{path}.distance"))?;
                let meta = metadata(&crossing["metadata"], code, &format!("{path}.metadata"))?;
                crossings.push(json!({
                    "zone_id": zone_id, "segment_index": segment, "t": parameter, "point": point, "distance": distance, "metadata": meta,
                }));
            }
            crossings.sort_by(|a, b| {
                a["segment_index"]
                    .as_i64()
                    .cmp(&b["segment_index"].as_i64())
                    .then_with(|| float(&a["t"]).partial_cmp(&float(&b["t"])).expect("finite"))
                    .then_with(|| text(a, "zone_id").cmp(&text(b, "zone_id")))
            });
            let truncated = boolean(&item["truncated"], code, "$.truncated")?;
            put("crossings", Json::Array(crossings));
            put("truncated", json!(truncated));
        }
        QueryKind::CrossedTerrain => {
            let input = array(&item["pieces"], 0, MAX_TOTAL_CELLS as usize, code, "$.pieces")?;
            let mut pieces = Vec::new();
            let mut reached = 0.0;
            for (index, raw) in input.iter().enumerate() {
                let path = format!("$.pieces[{index}]");
                let piece = object(raw, &["entry", "exit", "cost"], code, &path)?;
                let [entry, exit, cost] = [("entry", 0.0), ("exit", 0.0), ("cost", f64::MIN_POSITIVE)]
                    .map(|(name, least)| number(&piece[name], Some(least), code, &format!("{path}.{name}")));
                let (entry, exit, cost) = (entry?, exit?, cost?);
                if float(&entry) < reached || float(&entry) >= float(&exit) || float(&exit) > 1.0 {
                    return reject("Terrain pieces are out of order", code, path);
                }
                reached = float(&exit);
                pieces.push(json!({"entry": entry, "exit": exit, "cost": cost}));
            }
            put("pieces", Json::Array(pieces));
        }
        QueryKind::Area => {
            let input = array(&item["results"], 0, 4096, code, "$.results")?;
            let mut results = Vec::new();
            for (index, raw) in input.iter().enumerate() {
                results.push(area_result(raw, &scene_ids, &format!("$.results[{index}]"))?);
            }
            sort_references(&mut results);
            let truncated = boolean(&item["truncated"], code, "$.truncated")?;
            put("results", Json::Array(results));
            put("truncated", json!(truncated));
        }
    }
    Ok(AdmittedSpatialResult { payload: normalized, kind, snapshot_id: scene.snapshot_id.clone() })
}
