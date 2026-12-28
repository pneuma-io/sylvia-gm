//! A declared physical segment preview. No action costs or mechanics are inferred; the owner lets
//! every exception through, so they all keep their class.

use crate::player_actions::SpatialOperation;
use crate::result_cards::project_result_card;
use crate::spatial_preview::project_spatial_preview;
use crate::tactical_grid::{project_coordinate_map, project_tactical_grid, StatePaths, TacticalGridError};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::package_library::Renderer;
use sylvia_engine::spatial::{SpatialEngine, SpatialError};

/// `surface[key]`, a `KeyError` when it is missing.
fn item<'v>(map: &'v JsonMap, key: &str) -> Result<&'v Json, TacticalGridError> {
    map.get(key).ok_or_else(|| {
        TacticalGridError::Uncaught(SpatialError::Uncaught {
            error_type: "KeyError",
            message: format!("'{key}'"),
        })
    })
}

/// The numbers of an admitted point.
fn point(value: &Json) -> Vec<f64> {
    value.as_array().expect("an admitted point").iter().map(|item| item.as_f64().expect("a number")).collect()
}

/// The bodies of a coordinate map as [`project_coordinate_map`] gives them, whose rules declare the
/// circle each controls.
pub fn bodies_with_circles(projection: &JsonMap) -> Vec<Json> {
    let entities = projection.get("entities").and_then(Json::as_array).into_iter().flatten();
    entities.filter(|body| body["occupied_space"]["status"] == "declared").cloned().collect()
}

/// The radius of the circle `body` controls: as the page draws it, never smaller than the body.
fn circle(body: &Json) -> f64 {
    let number = |value: &Json| value.as_f64().unwrap_or(0.0);
    let drawn = match &body["footprint"] {
        footprint if footprint["kind"] == "circle" => number(&footprint["radius"]),
        footprint => {
            footprint["half_extents"].as_array().into_iter().flatten().map(number).fold(0.0, f64::max)
        }
    };
    drawn.max(number(&body["occupied_space"]["diameter"]) / 2.0)
}

/// How far it is in a straight line from the edge of `from`'s circle to `there`, where something `radius`
/// wide and `height` high stands, with a height between them, to a tenth: the page's number, and the rules'.
fn from_its_edge(from: &Json, there: &Json, radius: f64, height: f64) -> f64 {
    let (place, there) = (point(&from["position"]), point(there));
    let across = (place[0] - there[0]).hypot(place[1] - there[1]) - circle(from) - radius;
    let up = (place[2] - there[2] - height).max(there[2] - place[2] - tall(from));
    tenth(across.max(0.0).hypot(up.max(0.0)))
}

fn tall(body: &Json) -> f64 {
    body["height"].as_f64().unwrap_or(0.0)
}

fn tenth(distance: f64) -> f64 {
    (distance * 10.0 + 0.5).floor() / 10.0
}

/// Raw intent measured against the safe known scene through the shared spatial engine, or `None`
/// when the action declares no segment preview or the selection has no endpoints. `circles` are the
/// map's [`bodies_with_circles`]: between them, and from one to a place, the distance runs from edge to
/// edge. A move goes with the body's middle.
pub fn segment_preview(
    surface: &JsonMap,
    data: &Json,
    selection: &Json,
    circles: &[Json],
) -> Result<Option<JsonMap>, TacticalGridError> {
    let Json::Object(selection) = selection else { return Ok(None) };
    let Json::Object(action) = item(surface, "action")? else { unreachable!("an admitted surface action") };
    if action.get("spatial_preview").and_then(Json::as_str) != Some("segment") {
        return Ok(None);
    }
    // Without an actor reference every body's occupied space is unavailable, whatever the widths'
    // source, and the presentation never shows it, so the coordinate map needs no state paths.
    let projected = if Renderer::named(Some(item(surface, "renderer")?)) == Some(Renderer::CoordinateMap) {
        project_coordinate_map(data, None, &StatePaths::none())?
    } else {
        project_tactical_grid(data)?
    };
    let entities = projected["entities"].as_array().expect("projected entities");
    let find = |key: &str| {
        let wanted = selection.get(key);
        entities.iter().find(|row| Some(&row["id"]) == wanted)
    };
    let (actor, target) = (find("actor"), find("target"));
    let aims = action
        .get("bindings")
        .and_then(Json::as_object)
        .is_some_and(|bindings| bindings.values().any(|source| source == "aim_point"));
    let endpoint = if aims { selection.get("aim_point") } else { target.map(|target| &target["position"]) };
    let (Some(actor), Some(endpoint)) = (actor, endpoint.filter(|endpoint| !endpoint.is_null())) else {
        return Ok(None);
    };
    let scene = &data["scene"];
    let query = serde_json::json!({
        "kind": "ray", "map_id": projected["map"]["id"], "origin": actor["position"],
        "destination": endpoint, "include": ["geometry"], "max_intersections": 256,
    });
    let result = SpatialEngine::new(scene)?.query(&query, None)?.as_payload();
    let one = |value: Json| {
        let mut map = JsonMap::new();
        map.insert("segment".into(), value);
        map
    };
    let declaration = [(SpatialOperation::Ray, "segment".to_owned())];
    // One fresh ray on one scene always draws: its map and revision agree with themselves.
    let drawing = project_spatial_preview(
        &declaration,
        &one(Json::Object(result.clone())),
        &one(query.clone()),
        &one(scene.clone()),
    )
    .map_err(|_| {
        TacticalGridError::Uncaught(SpatialError::Uncaught {
            error_type: "ValueError",
            message: "A map preview cannot combine different maps or revisions".into(),
        })
    })?;
    let straight = sylvia_engine::float_math::dist(&point(&actor["position"]), &point(endpoint));
    let with_circle = |body: &Json| circles.iter().find(|known| known["id"] == body["id"]);
    let moves = action.get("cost").is_some_and(|cost| cost["economy"] == "movement");
    let distance = match (with_circle(actor), target.and_then(with_circle)) {
        (Some(_), _) if moves => tenth(straight),
        (Some(from), _) if aims => from_its_edge(from, endpoint, 0.0, 0.0),
        (Some(from), Some(target)) => from_its_edge(from, endpoint, circle(target), tall(target)),
        _ => sylvia_engine::float_math::round_digits(straight, 2),
    };
    let distance = sylvia_base::json::float_repr(distance);
    let distance = distance.strip_suffix(".0").unwrap_or(&distance);
    let unit = projected["map"]["grid"]["unit"].as_str().expect("an admitted unit");
    // Built as a declared preview is, so the page gets every part it asks of a card. The page names the
    // action and what the line meets beside it.
    let none = JsonMap::new();
    let card = project_result_card(
        Some(&serde_json::json!({
            "version": 1, "footprint": "compact",
            "summary": [{"label": "Distance", "value": format!("{distance} {unit}")}],
        })),
        &none,
        &none,
    );
    let mut presentation = JsonMap::new();
    presentation.insert("map_preview".into(), Json::Object(drawing));
    presentation.insert("preview".into(), card.map_or(Json::Null, Json::Object));
    Ok(Some(presentation))
}
