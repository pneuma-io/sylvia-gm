//! Query admission, with the area shapes, includes and metadata selectors it uses.

use super::kind::{ObjectKind, QueryKind};
use super::scene::{
    array, boolean, capture_payload, cell, choice, coordinate, float, floats, identity, integer, number,
    object, object_kind, reject, shape, Admit, Bounds, CROSS_MAP, MAX_ABSOLUTE_COORDINATE, MAX_TOTAL_CELLS,
    OUT_OF_BOUNDS, POSITIVE,
};
use super::{AdmittedSpatialScene, SpatialError};
use crate::float_math::{dist, hypot};
use serde_json::json;
use sylvia_base::{Json, JsonMap};

const QUERY_INVALID: &str = "spatial_query_invalid";
const INCLUDE_ORDER: [&str; 3] = ["geometry", "entities", "zones"];

impl QueryKind {
    /// The query's keys, in the order admission checks them.
    const fn keys(self) -> &'static [&'static str] {
        match self {
            Self::CircleRoute => &[
                "kind",
                "map_id",
                "moving_entity_id",
                "destination",
                "moving_radius",
                "circles",
                "metadata_filter",
                "max_tests",
                "edge_costs",
                "thorough",
            ],
            Self::CircleOverlap => &[
                "kind",
                "map_id",
                "moving_entity_id",
                "fixed_entity_id",
                "destination",
                "moving_radius",
                "fixed_radius",
                "origin",
            ],
            Self::BodyProximity => &[
                "kind",
                "map_id",
                "moving_entity_id",
                "fixed_entity_id",
                "destination",
                "radius",
                "points",
                "start",
                "moving_radius",
                "fixed_radius",
            ],
            Self::Sweep => &[
                "kind",
                "map_id",
                "moving_entity_id",
                "destination",
                "include_entities",
                "exclude_entity_ids",
                "metadata_filter",
                "start",
            ],
            Self::Placement => &[
                "kind",
                "map_id",
                "moving_entity_id",
                "origin",
                "exclude_entity_ids",
                "metadata_filter",
                "max_candidates",
                "containing_zone_id",
                "reference_face",
                "lattice",
            ],
            Self::Ray => &["kind", "map_id", "origin", "destination", "include", "max_intersections"],
            Self::Exposure => {
                &["kind", "map_id", "observer", "target", "samples", "include", "metadata_filter"]
            }
            Self::Path => &[
                "kind",
                "map_id",
                "start",
                "goal",
                "away_from",
                "max_cost",
                "never_nearer",
                "moving_radius",
                "circles",
                "exclude_entity_ids",
                "allow_diagonal",
                "corner_policy",
                "include_entities",
                "moving_entity_id",
                "metadata_filter",
                "max_steps",
            ],
            Self::CrossedZones => &["kind", "map_id", "path", "max_crossings"],
            Self::CrossedTerrain => &["kind", "map_id", "start", "end"],
            Self::Area => &["kind", "map_id", "shape", "shapes", "circles", "include", "max_results"],
        }
    }

    /// The keys a query of this kind may leave out.
    const fn optional_keys(self) -> &'static [&'static str] {
        match self {
            Self::CircleOverlap => &["origin"],
            Self::CircleRoute => &["edge_costs", "thorough"],
            Self::Path => &[
                "goal",
                "away_from",
                "max_cost",
                "never_nearer",
                "moving_radius",
                "circles",
                "exclude_entity_ids",
                "moving_entity_id",
                "metadata_filter",
            ],
            Self::Exposure => &["metadata_filter"],
            Self::Sweep => &["metadata_filter", "exclude_entity_ids", "start"],
            Self::Placement => &["containing_zone_id", "reference_face", "lattice"],
            Self::BodyProximity => &["points", "start", "moving_radius", "fixed_radius"],
            Self::Area => &["shape", "shapes", "circles"],
            Self::Ray | Self::CrossedZones | Self::CrossedTerrain => &[],
        }
    }
}

/// One closed bounded query against an admitted scene.
#[derive(Debug, Clone, PartialEq)]
pub struct AdmittedSpatialQuery {
    payload: JsonMap,
    pub kind: QueryKind,
    pub map_id: String,
}

impl AdmittedSpatialQuery {
    /// The normalized query.
    pub fn as_payload(&self) -> JsonMap {
        self.payload.clone()
    }

    /// The normalized query, borrowed.
    pub fn payload(&self) -> &JsonMap {
        &self.payload
    }
}

/// The scene's bounds.
pub(super) fn scene_bounds(scene: &JsonMap) -> Bounds {
    let bounds = &scene["map"]["bounds"];
    let read = |key: &str| {
        let values = floats(bounds[key].as_array().expect("admitted bounds"));
        [values[0], values[1], values[2]]
    };
    Bounds { lower: read("min"), upper: read("max") }
}

pub(super) fn grid_cell_counts(scene: &JsonMap) -> [i64; 2] {
    let bounds = scene_bounds(scene);
    let size = float(&scene["map"]["grid"]["cell_size"]);
    [0, 1].map(|index| ((bounds.upper[index] - bounds.lower[index]) / size).ceil() as i64)
}

/// Unique include names, in `INCLUDE_ORDER`.
fn query_include(value: &Json, allowed: &[&str], path: &str) -> Admit<Vec<String>> {
    let items = array(value, 1, allowed.len(), QUERY_INVALID, path)?;
    let mut normalized = Vec::new();
    for (index, item) in items.iter().enumerate() {
        normalized.push(choice(item, allowed, QUERY_INVALID, &format!("{path}[{index}]"))?);
    }
    let unique: std::collections::HashSet<&String> = normalized.iter().collect();
    if unique.len() != normalized.len() {
        return reject("Query includes must be unique", QUERY_INVALID, path);
    }
    Ok(INCLUDE_ORDER
        .iter()
        .filter(|name| normalized.iter().any(|item| item == *name))
        .map(|name| (*name).to_owned())
        .collect())
}

/// A text of at most 128 characters.
fn bounded_text(value: &Json) -> bool {
    value.as_str().is_some_and(|text| text.chars().count() <= 128)
}

fn metadata_selector(value: &Json, code: &'static str, path: &str) -> Admit<Json> {
    let selector = object(value, &["key", "value", "missing_matches"], code, path)?;
    if !bounded_text(&selector["key"]) || !bounded_text(&selector["value"]) {
        return reject("Spatial metadata filter requires bounded strings", code, path);
    }
    let missing = boolean(&selector["missing_matches"], code, &format!("{path}.missing_matches"))?;
    Ok(json!({"key": selector["key"], "value": selector["value"], "missing_matches": missing}))
}

/// The largest absolute component.
fn largest_magnitude(values: &[f64]) -> f64 {
    values.iter().fold(f64::NEG_INFINITY, |max, value| if value.abs() > max { value.abs() } else { max })
}

/// A rectangular volume from the centre of its origin face.
fn area_prism(value: &Json, bounds: &Bounds, code: &'static str, path: &str) -> Admit<Json> {
    let item =
        object(value, &["kind", "origin", "direction", "up", "length", "width", "height"], code, path)?;
    let origin = coordinate(&item["origin"], 3, code, &format!("{path}.origin"))?;
    if !bounds.inside(&floats(&origin)) {
        return reject("Area origin is outside map bounds", OUT_OF_BOUNDS, format!("{path}.origin"));
    }
    let mut vectors = Vec::new();
    for field in ["direction", "up"] {
        let vector = floats(&coordinate(&item[field], 3, code, &format!("{path}.{field}"))?);
        let scale = largest_magnitude(&vector);
        if scale == 0.0 {
            return reject("Prism direction and up must be nonzero", code, format!("{path}.{field}"));
        }
        let scaled: Vec<f64> = vector.iter().map(|component| component / scale).collect();
        let magnitude = hypot(&scaled);
        vectors.push(scaled.iter().map(|component| component / magnitude).collect::<Vec<f64>>());
    }
    let (axis, reference) = (&vectors[0], &vectors[1]);
    let perpendicular = [
        reference[1] * axis[2] - reference[2] * axis[1],
        reference[2] * axis[0] - reference[0] * axis[2],
        reference[0] * axis[1] - reference[1] * axis[0],
    ];
    if hypot(&perpendicular) <= 1e-12 {
        return reject("Prism up must be distinguishable from its direction", code, format!("{path}.up"));
    }
    let mut dimensions = Vec::new();
    for field in ["length", "width", "height"] {
        dimensions.push(number(&item[field], Some(POSITIVE), code, &format!("{path}.{field}"))?);
    }
    Ok(json!({
        "kind": "prism", "origin": origin, "direction": vectors[0], "up": vectors[1],
        "length": dimensions[0], "width": dimensions[1], "height": dimensions[2],
    }))
}

/// The query-only volumes, whose origin is inside `bounds`, or a scene shape inside `solids`.
fn area_shape(value: &Json, bounds: &Bounds, solids: &Bounds, code: &'static str, path: &str) -> Admit<Json> {
    let kind = value.as_object().and_then(|map| map.get("kind"));
    if kind == Some(&json!("prism")) {
        return area_prism(value, bounds, code, path);
    }
    let kind = match kind.and_then(Json::as_str) {
        Some(kind @ ("sphere" | "cone")) => kind,
        _ => return shape(value, solids, code, path),
    };
    let fields: &[&str] = if kind == "sphere" {
        &["kind", "center", "radius"]
    } else {
        &["kind", "apex", "direction", "length", "radius"]
    };
    let item = object(value, fields, code, path)?;
    let origin_field = if kind == "sphere" { "center" } else { "apex" };
    let origin = coordinate(&item[origin_field], 3, code, &format!("{path}.{origin_field}"))?;
    if !bounds.inside(&floats(&origin)) {
        return reject("Area origin is outside map bounds", OUT_OF_BOUNDS, format!("{path}.{origin_field}"));
    }
    let radius = number(&item["radius"], Some(POSITIVE), code, &format!("{path}.radius"))?;
    let mut normalized = JsonMap::new();
    normalized.insert("kind".into(), json!(kind));
    normalized.insert(origin_field.into(), json!(origin));
    normalized.insert("radius".into(), radius.clone());
    let mut extent = float(&radius);
    if kind == "cone" {
        let direction = coordinate(&item["direction"], 3, code, &format!("{path}.direction"))?;
        let magnitude = hypot(&floats(&direction));
        if magnitude == 0.0 || !magnitude.is_finite() {
            return reject("Cone direction must be finite and nonzero", code, format!("{path}.direction"));
        }
        let length = number(&item["length"], Some(POSITIVE), code, &format!("{path}.length"))?;
        extent += float(&length);
        normalized.insert("direction".into(), json!(direction));
        normalized.insert("length".into(), length);
    }
    if !floats(&origin)
        .iter()
        .all(|component| (component + extent).is_finite() && (component - extent).is_finite())
    {
        return reject("Area extent must be finite", code, path);
    }
    Ok(Json::Object(normalized))
}

/// The creatures whose circle stands in for the drawn body, by identity. A creature with a
/// `destination` moves there in a straight line from `start`, or from where it is. When it is the area
/// that moves, the creature's move is told against it, so it may leave the map.
fn area_circles(value: &Json, active: &[String], code: &'static str) -> Admit<Json> {
    let mut circles: Vec<(String, Json)> = Vec::new();
    for (index, raw) in array(value, 0, 256, code, "$.circles")?.iter().enumerate() {
        let path = format!("$.circles[{index}]");
        let given = |key: &str| raw.get(key).is_some();
        let mut fields = vec!["entity_id", "radius"];
        fields.extend(["start", "destination"].iter().filter(|key| given(key)));
        let item = object(raw, &fields, code, &path)?;
        if given("start") && !given("destination") {
            return reject("An area circle's start needs a destination", code, path);
        }
        let id = identity(&item["entity_id"], code, &format!("{path}.entity_id"))?;
        if !active.contains(&id) || circles.iter().any(|(seen, _)| *seen == id) {
            return reject("Area circles must name distinct active entities", code, path);
        }
        let radius = number(&item["radius"], Some(0.0), code, &format!("{path}.radius"))?;
        if float(&radius) <= 0.0 || float(&radius) > MAX_ABSOLUTE_COORDINATE {
            return reject("Occupied radius must be positive and bounded", code, format!("{path}.radius"));
        }
        let mut circle = json!({"entity_id": id, "radius": radius});
        for name in &fields[2..] {
            let path = format!("{path}.{name}");
            circle[*name] = json!(coordinate(&item[*name], 3, code, &path)?);
        }
        circles.push((id, circle));
    }
    circles.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(circles.into_iter().map(|(_, circle)| circle).collect())
}

/// The ids of a scene collection, optionally only the active ones.
fn ids(scene: &JsonMap, collection: &str, active_only: bool) -> Vec<String> {
    scene[collection]
        .as_array()
        .expect("an admitted collection")
        .iter()
        .filter(|entry| !active_only || entry["active"] == json!(true))
        .map(|entry| entry["id"].as_str().expect("an admitted identity").to_owned())
        .collect()
}

/// Whether a non-empty selector key misses: the metadata's value differs from the selector's,
/// and is not a missing value that `missing_matches` accepts.
fn misses_selector(metadata: &Json, selector: &JsonMap) -> bool {
    let key = selector["key"].as_str().unwrap_or_default();
    if key.is_empty() {
        return false;
    }
    let actual = metadata.get(key).filter(|value| !value.is_null());
    let matches = match actual {
        Some(actual) => actual == &selector["value"],
        None => selector["missing_matches"] == json!(true),
    };
    !matches
}

/// Unique entity ids from `exclude_entity_ids`, each naming an active entity.
fn exclusions(value: &Json, active: &[String], message: &'static str) -> Admit<Vec<String>> {
    let items = array(value, 0, 64, QUERY_INVALID, "$.exclude_entity_ids")?;
    let mut names = Vec::new();
    for item in items {
        names.push(identity(item, QUERY_INVALID, "$.exclude_entity_ids")?);
    }
    let unique: std::collections::HashSet<&String> = names.iter().collect();
    if unique.len() != names.len() || names.iter().any(|name| !active.contains(name)) {
        return reject(message, QUERY_INVALID, "$.exclude_entity_ids");
    }
    Ok(names)
}

/// A placement's `lattice`: the points it may choose from and the space each needs.
fn lattice(value: &Json, moving: &str, active: &[String]) -> Admit<Json> {
    let (code, path) = (QUERY_INVALID, "$.lattice");
    let given = value.as_object();
    let mut expected = vec!["step", "offset", "width", "reach", "taken"];
    expected.extend(
        ["toward", "surface", "height", "without_geometry", "from_inside"]
            .iter()
            .filter(|key| given.is_some_and(|given| given.contains_key(**key))),
    );
    let item = object(value, &expected, code, path)?;
    let mut normalized = JsonMap::new();
    for name in ["step", "width"] {
        normalized
            .insert(name.to_owned(), number(&item[name], Some(POSITIVE), code, &format!("{path}.{name}"))?);
    }
    normalized.insert("reach".into(), number(&item["reach"], Some(0.0), code, &format!("{path}.reach"))?);
    normalized
        .insert("offset".into(), json!(coordinate(&item["offset"], 2, code, &format!("{path}.offset"))?));
    let mut taken: Vec<(String, Json)> = Vec::new();
    for (index, raw) in array(&item["taken"], 0, 64, code, &format!("{path}.taken"))?.iter().enumerate() {
        let path = format!("{path}.taken[{index}]");
        let space = object(raw, &["entity_id", "width"], code, &path)?;
        let id = identity(&space["entity_id"], code, &format!("{path}.entity_id"))?;
        if id == moving || !active.contains(&id) || taken.iter().any(|(seen, _)| *seen == id) {
            return reject("Taken spaces must name distinct active entities", code, path);
        }
        let width = number(&space["width"], Some(POSITIVE), code, &format!("{path}.width"))?;
        taken.push((id.clone(), json!({"entity_id": id, "width": width})));
    }
    taken.sort_by(|a, b| a.0.cmp(&b.0));
    normalized.insert("taken".into(), taken.into_iter().map(|(_, space)| space).collect());
    if let Some(toward) = item.get("toward") {
        normalized.insert("toward".into(), json!(coordinate(toward, 2, code, &format!("{path}.toward"))?));
    }
    if let Some(surface) = item.get("surface") {
        normalized.insert("surface".into(), metadata_selector(surface, code, &format!("{path}.surface"))?);
    }
    if let Some(height) = item.get("height") {
        normalized.insert("height".into(), number(height, Some(POSITIVE), code, &format!("{path}.height"))?);
    }
    if let Some(ids) = item.get("without_geometry") {
        let path = format!("{path}.without_geometry");
        let ids = array(ids, 0, 64, code, &path)?.iter().map(|id| identity(id, code, &path));
        normalized.insert("without_geometry".into(), json!(ids.collect::<Admit<Vec<String>>>()?));
    }
    if let Some(inside) = item.get("from_inside") {
        let inside = boolean(inside, code, &format!("{path}.from_inside"))?;
        normalized.insert("from_inside".into(), json!(inside));
    }
    Ok(Json::Object(normalized))
}

/// An effect's area against one admitted scene, admitted and normalized as a query's area is:
/// a sphere, cone, prism, box or cylinder inside the map; `None` for any other value.
pub fn admit_effect_area(scene: &AdmittedSpatialScene, value: &Json) -> Option<Json> {
    let bounds = scene_bounds(scene.payload());
    area_shape(value, &bounds, &bounds, QUERY_INVALID, "$.area").ok()
}

/// Validates a bounded query against one admitted scene.
pub fn admit_spatial_query(
    scene: &AdmittedSpatialScene,
    value: &Json,
) -> Result<AdmittedSpatialQuery, SpatialError> {
    Ok(admit(scene, value)?)
}

/// The mover's own space and the spaces of other creatures: `moving_radius` and `circles`.
fn occupied_spaces(
    item: &JsonMap,
    active: &[String],
    moving: &str,
    code: &'static str,
) -> Admit<(Json, Json)> {
    let radius = number(&item["moving_radius"], Some(0.0), code, "$.moving_radius")?;
    if !(0.0 < float(&radius) && float(&radius) <= MAX_ABSOLUTE_COORDINATE) {
        return reject("Occupied radius must be positive and bounded", code, "$.moving_radius");
    }
    let mut circles = Vec::new();
    let mut seen = vec![moving.to_owned()];
    for (index, raw) in array(&item["circles"], 0, 64, code, "$.circles")?.iter().enumerate() {
        let path = format!("$.circles[{index}]");
        let circle = object(raw, &["entity_id", "radius", "blocking"], code, &path)?;
        let id = identity(&circle["entity_id"], code, &format!("{path}.entity_id"))?;
        if !active.contains(&id) || seen.contains(&id) {
            return reject("Route circles must name distinct active entities", code, path);
        }
        seen.push(id.clone());
        let fixed = number(&circle["radius"], Some(0.0), code, &format!("{path}.radius"))?;
        if !(0.0 < float(&fixed) && float(&fixed) <= MAX_ABSOLUTE_COORDINATE) {
            return reject("Occupied radius must be positive and bounded", code, format!("{path}.radius"));
        }
        let blocking = boolean(&circle["blocking"], code, &format!("{path}.blocking"))?;
        circles.push((id.clone(), json!({"entity_id": id, "radius": fixed, "blocking": blocking})));
    }
    circles.sort_by(|a, b| a.0.cmp(&b.0));
    Ok((radius, Json::Array(circles.into_iter().map(|(_, circle)| circle).collect())))
}

/// The keys only a path with `away_from` takes.
const AWAY_KEYS: [&str; 6] =
    ["away_from", "max_cost", "never_nearer", "moving_radius", "circles", "exclude_entity_ids"];

/// Where a path away from a point leads: the [`AWAY_KEYS`] a query gives, in that order.
fn away_from(item: &JsonMap, active: &[String], code: &'static str) -> Admit<Vec<(&'static str, Json)>> {
    let given = |key: &str| item.contains_key(key);
    if given("goal") || !given("max_cost") {
        return reject("A path needs a goal, or away_from with max_cost", code, "$");
    }
    if given("circles") != given("moving_radius") || (given("circles") && !given("moving_entity_id")) {
        return reject("Spaces need a mover and its moving_radius", code, "$.circles");
    }
    let mut end = vec![
        ("away_from", json!(coordinate(&item["away_from"], 2, code, "$.away_from")?)),
        ("max_cost", number(&item["max_cost"], Some(0.0), code, "$.max_cost")?),
    ];
    if let Some(never) = item.get("never_nearer") {
        end.push(("never_nearer", json!(boolean(never, code, "$.never_nearer")?)));
    }
    if given("circles") {
        let mover = identity(&item["moving_entity_id"], code, "$.moving_entity_id")?;
        let (radius, circles) = occupied_spaces(item, active, &mover, code)?;
        end.extend([("moving_radius", radius), ("circles", circles)]);
    }
    if let Some(excluded) = item.get("exclude_entity_ids") {
        let names = exclusions(excluded, active, "Path exclusions must name unique active entities")?;
        end.push(("exclude_entity_ids", json!(names)));
    }
    Ok(end)
}

fn admit(scene: &AdmittedSpatialScene, value: &Json) -> Admit<AdmittedSpatialQuery> {
    let code = QUERY_INVALID;
    let payload = capture_payload(value, code)?;
    let Some(kind) = payload.get("kind").and_then(Json::as_str).and_then(QueryKind::parse) else {
        return reject("Spatial query kind is invalid", code, "$.kind");
    };
    let expected: Vec<&str> = kind
        .keys()
        .iter()
        .filter(|key| {
            !kind.optional_keys().contains(key)
                || payload.contains_key(**key)
                || (**key == "shape" && !payload.contains_key("shapes"))
        })
        .copied()
        .collect();
    let root = Json::Object(payload.clone());
    let item = object(&root, &expected, code, "$")?;
    if item["map_id"].as_str() != Some(scene.map_id.as_str()) {
        return reject("Spatial query belongs to another map", CROSS_MAP, "$.map_id");
    }
    let admitted = scene.payload();
    let bounds = scene_bounds(admitted);
    let mut normalized = JsonMap::new();
    normalized.insert("kind".into(), json!(kind.as_str()));
    normalized.insert("map_id".into(), json!(scene.map_id));
    let mut put = |key: &str, value: Json| {
        normalized.insert(key.to_owned(), value);
    };
    match kind {
        QueryKind::Ray => {
            let origin = coordinate(&item["origin"], 3, code, "$.origin")?;
            let destination = coordinate(&item["destination"], 3, code, "$.destination")?;
            if !bounds.inside(&floats(&origin)) || !bounds.inside(&floats(&destination)) {
                return reject("Ray endpoint is outside map bounds", OUT_OF_BOUNDS, "$");
            }
            let include = query_include(&item["include"], &["geometry", "entities"], "$.include")?;
            let maximum = integer(&item["max_intersections"], 1, 1024, code, "$.max_intersections")?;
            put("origin", json!(origin));
            put("destination", json!(destination));
            put("include", json!(include));
            put("max_intersections", json!(maximum));
        }
        QueryKind::Exposure => {
            let observer = object(&item["observer"], &["point"], code, "$.observer")?;
            let point = coordinate(&observer["point"], 3, code, "$.observer.point")?;
            if !bounds.inside(&floats(&point)) {
                return reject("Observer is outside map bounds", OUT_OF_BOUNDS, "$.observer.point");
            }
            let target = object(&item["target"], &["entity_id"], code, "$.target")?;
            let entity_id = identity(&target["entity_id"], code, "$.target.entity_id")?;
            if !ids(admitted, "entities", false).contains(&entity_id) {
                return reject("Exposure target entity is unknown", code, "$.target.entity_id");
            }
            let samples = object(&item["samples"], &["horizontal", "vertical"], code, "$.samples")?;
            let horizontal = integer(&samples["horizontal"], 1, 9, code, "$.samples.horizontal")?;
            let vertical = integer(&samples["vertical"], 1, 9, code, "$.samples.vertical")?;
            let include = query_include(&item["include"], &["geometry", "entities"], "$.include")?;
            put("observer", json!({"point": point}));
            put("target", json!({"entity_id": entity_id}));
            put("samples", json!({"horizontal": horizontal, "vertical": vertical}));
            put("include", json!(include));
            if item.contains_key("metadata_filter") {
                put(
                    "metadata_filter",
                    metadata_selector(&item["metadata_filter"], code, "$.metadata_filter")?,
                );
            }
        }
        QueryKind::CircleRoute => {
            let active = ids(admitted, "entities", true);
            let moving = identity(&item["moving_entity_id"], code, "$.moving_entity_id")?;
            if !active.contains(&moving) {
                return reject("Moving entity is unavailable", code, "$.moving_entity_id");
            }
            let destination = coordinate(&item["destination"], 3, code, "$.destination")?;
            if !bounds.inside(&floats(&destination)) {
                return reject("Destination is outside map bounds", code, "$.destination");
            }
            let (radius, circles) = occupied_spaces(item, &active, &moving, code)?;
            let filter = metadata_selector(&item["metadata_filter"], code, "$.metadata_filter")?;
            let max_tests = integer(&item["max_tests"], 1, 16384, code, "$.max_tests")?;
            put("moving_entity_id", json!(moving));
            put("destination", json!(destination));
            put("moving_radius", radius);
            put("circles", circles);
            put("metadata_filter", filter);
            put("max_tests", json!(max_tests));
            let empty = Json::Array(Vec::new());
            let mut edge_costs = Vec::new();
            for (index, raw) in
                array(item.get("edge_costs").unwrap_or(&empty), 0, 16384, code, "$.edge_costs")?
                    .iter()
                    .enumerate()
            {
                let path = format!("$.edge_costs[{index}]");
                let edge = object(raw, &["start", "end", "cost"], code, &path)?;
                let start = coordinate(&edge["start"], 3, code, &format!("{path}.start"))?;
                let end = coordinate(&edge["end"], 3, code, &format!("{path}.end"))?;
                let cost = number(&edge["cost"], Some(0.0), code, &format!("{path}.cost"))?;
                if float(&cost) + 1e-9 < dist(&floats(&start), &floats(&end)) {
                    return reject("Route edge cost must cover its geometric distance", code, path);
                }
                edge_costs.push(json!({"start": start, "end": end, "cost": cost}));
            }
            put("edge_costs", Json::Array(edge_costs));
            if let Some(thorough) = item.get("thorough") {
                put("thorough", json!(boolean(thorough, code, "$.thorough")?));
            }
        }
        QueryKind::BodyProximity | QueryKind::CircleOverlap => {
            let active = ids(admitted, "entities", true);
            let mut names = Vec::new();
            for name in ["moving_entity_id", "fixed_entity_id"] {
                let id = identity(&item[name], code, &format!("$.{name}"))?;
                if !active.contains(&id) {
                    return reject("Proximity entity is unavailable", code, format!("$.{name}"));
                }
                put(name, json!(id));
                names.push(id);
            }
            let destination = coordinate(&item["destination"], 3, code, "$.destination")?;
            if !bounds.inside(&floats(&destination)) {
                return reject("Destination is outside map bounds", OUT_OF_BOUNDS, "$.destination");
            }
            put("destination", json!(destination));
            if kind == QueryKind::CircleOverlap && item.contains_key("origin") {
                let origin = coordinate(&item["origin"], 3, code, "$.origin")?;
                if !bounds.inside(&floats(&origin)) {
                    return reject("Origin is outside map bounds", code, "$.origin");
                }
                put("origin", json!(origin));
            }
            if kind == QueryKind::BodyProximity {
                put("radius", number(&item["radius"], Some(0.0), code, "$.radius")?);
                // `points: true` asks for the entry and exit points as well; false is the default.
                if item.contains_key("start") {
                    let start = coordinate(&item["start"], 3, code, "$.start")?;
                    if !bounds.inside(&floats(&start)) {
                        return reject("Start is outside map bounds", OUT_OF_BOUNDS, "$.start");
                    }
                    put("start", json!(start));
                }
                if item.contains_key("points") && boolean(&item["points"], code, "$.points")? {
                    put("points", json!(true));
                }
            } else if names[0] == names[1] {
                return reject("Overlap requires two distinct entities", code, "$");
            }
            // The circles two creatures control. A proximity query may leave one out, or give null for a
            // body that controls no more than it fills.
            for name in ["moving_radius", "fixed_radius"] {
                let given = item.get(name).is_some_and(|radius| !radius.is_null());
                if given || kind == QueryKind::CircleOverlap {
                    let radius = number(&item[name], Some(0.0), code, &format!("$.{name}"))?;
                    if float(&radius) <= 0.0 || float(&radius) > MAX_ABSOLUTE_COORDINATE {
                        return reject(
                            "Occupied radius must be positive and bounded",
                            code,
                            format!("$.{name}"),
                        );
                    }
                    put(name, radius);
                }
            }
        }
        QueryKind::Sweep => {
            let moving = identity(&item["moving_entity_id"], code, "$.moving_entity_id")?;
            let active = ids(admitted, "entities", true);
            if !active.contains(&moving) {
                return reject("Moving entity is unavailable", code, "$.moving_entity_id");
            }
            let empty = Json::Array(Vec::new());
            let excluded = exclusions(
                item.get("exclude_entity_ids").unwrap_or(&empty),
                &active,
                "Sweep exclusions must name unique active entities",
            )?;
            let destination = coordinate(&item["destination"], 3, code, "$.destination")?;
            let include_entities = boolean(&item["include_entities"], code, "$.include_entities")?;
            let default_filter = json!({"key": "", "value": "", "missing_matches": false});
            let filter = metadata_selector(
                item.get("metadata_filter").unwrap_or(&default_filter),
                code,
                "$.metadata_filter",
            )?;
            if item.contains_key("start") {
                put("start", json!(coordinate(&item["start"], 3, code, "$.start")?));
            }
            put("moving_entity_id", json!(moving));
            put("destination", json!(destination));
            put("include_entities", json!(include_entities));
            put("exclude_entity_ids", json!(excluded));
            put("metadata_filter", filter);
        }
        QueryKind::Placement => {
            let moving = identity(&item["moving_entity_id"], code, "$.moving_entity_id")?;
            let active = ids(admitted, "entities", true);
            if !active.contains(&moving) {
                return reject("Moving entity is unavailable", code, "$.moving_entity_id");
            }
            let excluded = exclusions(
                &item["exclude_entity_ids"],
                &active,
                "Placement exclusions must name unique active entities",
            )?;
            let selector = object(
                &item["metadata_filter"],
                &["key", "value", "missing_matches"],
                code,
                "$.metadata_filter",
            )?;
            if !bounded_text(&selector["key"]) || !bounded_text(&selector["value"]) {
                return reject(
                    "Placement metadata filter requires bounded strings",
                    code,
                    "$.metadata_filter",
                );
            }
            let origin = coordinate(&item["origin"], 3, code, "$.origin")?;
            let missing = boolean(&selector["missing_matches"], code, "$.metadata_filter.missing_matches")?;
            let max_candidates = integer(&item["max_candidates"], 1, 100_000, code, "$.max_candidates")?;
            put("moving_entity_id", json!(moving));
            put("origin", json!(origin));
            put("exclude_entity_ids", json!(excluded));
            put(
                "metadata_filter",
                json!({"key": selector["key"], "value": selector["value"], "missing_matches": missing}),
            );
            put("max_candidates", json!(max_candidates));
            if item.contains_key("lattice") {
                if item.contains_key("containing_zone_id") || item.contains_key("reference_face") {
                    return reject("A lattice takes no zone and no reference face", code, "$.lattice");
                }
                put("lattice", lattice(&item["lattice"], &moving, &active)?);
            }
            if item.contains_key("containing_zone_id") {
                let zone_id = identity(&item["containing_zone_id"], code, "$.containing_zone_id")?;
                let zones = admitted["zones"].as_array().expect("admitted zones");
                let Some(zone) = zones.iter().find(|entry| entry["id"].as_str() == Some(zone_id.as_str()))
                else {
                    return reject("Containing zone is unavailable", code, "$.containing_zone_id");
                };
                if misses_selector(&zone["metadata"], selector) {
                    return reject(
                        "Containing zone does not match the placement metadata filter",
                        code,
                        "$.containing_zone_id",
                    );
                }
                put("containing_zone_id", json!(zone_id));
            }
            if item.contains_key("reference_face") {
                let path = "$.reference_face";
                let reference = object(&item["reference_face"], &["target", "face"], code, path)?;
                let target = object(&reference["target"], &["kind", "id"], code, &format!("{path}.target"))?;
                let target_kind = object_kind(
                    &target["kind"],
                    &[ObjectKind::Geometry, ObjectKind::Entity],
                    code,
                    &format!("{path}.target.kind"),
                )?;
                let target_id = identity(&target["id"], code, &format!("{path}.target.id"))?;
                let entries = admitted[target_kind.collection()].as_array().expect("an admitted collection");
                let Some(source) =
                    entries.iter().find(|entry| entry["id"].as_str() == Some(target_id.as_str()))
                else {
                    return reject("Placement reference is unavailable", code, format!("{path}.target.id"));
                };
                if misses_selector(&source["metadata"], selector) {
                    return reject(
                        "Placement reference does not match the placement metadata filter",
                        code,
                        format!("{path}.target"),
                    );
                }
                let face = choice(
                    &reference["face"],
                    &["east", "west", "north", "south", "up", "down"],
                    code,
                    &format!("{path}.face"),
                )?;
                put(
                    "reference_face",
                    json!({"target": {"kind": target_kind, "id": target_id}, "face": face}),
                );
            }
        }
        QueryKind::Path => {
            let start = cell(&item["start"], code, "$.start")?;
            let flees = item.contains_key("away_from");
            let end = if flees {
                away_from(item, &ids(admitted, "entities", true), code)?
            } else if AWAY_KEYS.iter().any(|key| item.contains_key(*key)) || !item.contains_key("goal") {
                return reject("Spatial object uses a closed schema", code, "$");
            } else {
                vec![("goal", json!(cell(&item["goal"], code, "$.goal")?))]
            };
            let axis_cells = grid_cell_counts(admitted);
            let outside = |at: &Json| (0..2).any(|index| at[index].as_i64() >= Some(axis_cells[index]));
            if outside(&json!(start)) {
                return reject("Path start is outside map bounds", OUT_OF_BOUNDS, "$.start");
            }
            if !flees && outside(&end[0].1) {
                return reject("Path goal is outside map bounds", OUT_OF_BOUNDS, "$.goal");
            }
            let include_entities = boolean(&item["include_entities"], code, "$.include_entities")?;
            let mut moving = None;
            if item.contains_key("moving_entity_id") {
                let id = identity(&item["moving_entity_id"], code, "$.moving_entity_id")?;
                if !include_entities || !ids(admitted, "entities", true).contains(&id) {
                    return reject("Moving entity is unavailable", code, "$.moving_entity_id");
                }
                moving = Some(id);
            }
            let diagonal = boolean(&item["allow_diagonal"], code, "$.allow_diagonal")?;
            let corner = choice(
                &item["corner_policy"],
                &["allow_cutting", "forbid_cutting"],
                code,
                "$.corner_policy",
            )?;
            let max_steps = integer(&item["max_steps"], 1, MAX_TOTAL_CELLS, code, "$.max_steps")?;
            put("start", json!(start));
            for (name, value) in end {
                put(name, value);
            }
            put("allow_diagonal", json!(diagonal));
            put("corner_policy", json!(corner));
            put("include_entities", json!(include_entities));
            put("max_steps", json!(max_steps));
            if let Some(id) = moving {
                put("moving_entity_id", json!(id));
            }
            if item.contains_key("metadata_filter") {
                put(
                    "metadata_filter",
                    metadata_selector(&item["metadata_filter"], code, "$.metadata_filter")?,
                );
            }
        }
        QueryKind::CrossedZones => {
            let points = array(&item["path"], 2, 256, code, "$.path")?;
            let mut path = Vec::new();
            for (index, point) in points.iter().enumerate() {
                path.push(coordinate(point, 3, code, &format!("$.path[{index}]"))?);
            }
            if path.iter().any(|point| !bounds.inside(&floats(point))) {
                return reject("Zone path is outside map bounds", OUT_OF_BOUNDS, "$.path");
            }
            let max_crossings = integer(&item["max_crossings"], 1, 4096, code, "$.max_crossings")?;
            put("path", json!(path));
            put("max_crossings", json!(max_crossings));
        }
        QueryKind::CrossedTerrain => {
            for name in ["start", "end"] {
                let point = coordinate(&item[name], 3, code, &format!("$.{name}"))?;
                if !bounds.inside(&floats(&point)) {
                    return reject("Terrain line is outside map bounds", OUT_OF_BOUNDS, format!("$.{name}"));
                }
                put(name, json!(point));
            }
        }
        QueryKind::Area => {
            if item.contains_key("shape") && item.contains_key("shapes") {
                return reject("An area takes one shape or a list of shapes", code, "$.shape");
            }
            let anywhere =
                Bounds { lower: [-MAX_ABSOLUTE_COORDINATE; 3], upper: [MAX_ABSOLUTE_COORDINATE; 3] };
            let mut areas = Vec::new();
            if let Some(shape) = item.get("shape") {
                areas.push(area_shape(shape, &bounds, &anywhere, code, "$.shape")?);
                put("shape", areas[0].clone());
            }
            if let Some(shapes) = item.get("shapes") {
                for (index, shape) in array(shapes, 1, 64, code, "$.shapes")?.iter().enumerate() {
                    areas.push(area_shape(shape, &bounds, &anywhere, code, &format!("$.shapes[{index}]"))?);
                }
                put("shapes", json!(areas));
            }
            let include = query_include(&item["include"], &["geometry", "entities", "zones"], "$.include")?;
            let max_results = integer(&item["max_results"], 1, 4096, code, "$.max_results")?;
            put("include", json!(include));
            if let Some(circles) = item.get("circles") {
                let circles = area_circles(circles, &ids(admitted, "entities", true), code)?;
                let moves = circles
                    .as_array()
                    .expect("circles")
                    .iter()
                    .any(|circle| !circle["destination"].is_null());
                if moves && areas.iter().any(|area| area["kind"] == "cone" || area["kind"] == "prism") {
                    return reject(
                        "A move is followed through a box, a cylinder or a sphere only",
                        code,
                        "$.circles",
                    );
                }
                put("circles", circles);
            }
            put("max_results", json!(max_results));
        }
    }
    Ok(AdmittedSpatialQuery { payload: normalized, kind, map_id: scene.map_id.clone() })
}
