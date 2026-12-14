//! One `play_effect` step projected into a typed, player-safe effect event, or suppressed.
//!
//! An event carries facts only (anchors, an area, a resolved path, named params); the look comes
//! from the Ruleset's recipe file when the owner resolves it. A step that names something the
//! player can't see loses that part, and a step that can't be projected answers `None`, which the
//! bridge records as unavailable effects without undoing the mechanic.

use crate::spatial::player_known::player_known_spatial_scene;
use crate::spatial::{admit_effect_area, admit_spatial_scene, grid_of, reach_fan, AdmittedSpatialScene};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use sylvia_base::Json;

/// At most this many named params, each a published field.
pub const MAX_EFFECT_PARAMS: usize = 8;
const MAX_PARAM_TEXT: usize = 32;
/// An event keeps the first 64 targets and moves the player can see; the rest are left out.
const MAX_TARGETS: usize = 64;
const MAX_MOVES: usize = 64;
const MAX_CELLS: usize = 1024;
const MAX_BANDS: usize = 4;
const MAX_INTENSITY: u8 = 4;
const MAX_DELAY_MS: f64 = 60_000.0;
/// Rays in a whole turn of an area's reach; a cone gets its share, at least eight.
const REACH_RAYS: usize = 64;

pub type Point = [f64; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    Hit,
    Critical,
    Miss,
    Failed,
    Saved,
}

/// What a resolved path touched at one contact, as the shot projection names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContactCue {
    Character,
    Cover,
    Penetration,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    pub id: String,
    pub point: Point,
}

/// A target the player can see. `miss_point` is where a missed projectile ends, beside the
/// target and short of anything behind it, when the source is visible. `intensity` (1 to 4) is a
/// degree the mechanic worked out, such as the distance band a target stood in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetAnchor {
    pub id: String,
    pub point: Point,
    pub outcome: Outcome,
    pub miss_point: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity: Option<u8>,
}

/// A geometry the player knows, such as a wall section or a door, as its footprint's long edge.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SegmentAnchor {
    pub id: String,
    pub from: Point,
    pub to: Point,
}

/// A token the mechanic moved, from where it stood to where the snapshot has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveAnchor {
    pub id: String,
    pub from: Point,
    pub to: Point,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PathContact {
    pub point: Point,
    pub cue: ContactCue,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectPath {
    pub origin: Point,
    pub contacts: Vec<PathContact>,
    pub destination: Point,
    pub miss: bool,
}

/// An area exactly as the spatial engine admits a query's area, or a set of grid cells
/// (`[x, y]` from the grid's lower corner, by row then column as the scene orders terrain, with
/// the grid's corner and cell size).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectArea {
    Sphere { center: Point, radius: f64 },
    Cone { apex: Point, direction: Point, length: f64, radius: f64 },
    Prism { origin: Point, direction: Point, up: Point, length: f64, width: f64, height: f64 },
    Cylinder { center: Point, radius: f64, height: f64 },
    Box { min: Point, max: Point },
    Cells { origin: [f64; 2], cell_size: f64, cells: Vec<[i64; 2]> },
}

/// An event's area: its shape, any inner band radii (ascending), and, when the step asked for
/// it, the polygon the area reaches from its origin before solid geometry stops it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AreaFacts {
    #[serde(flatten)]
    pub shape: EffectArea,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bands: Vec<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reach: Option<Vec<[f64; 2]>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum ParamValue {
    Text(String),
    Number(f64),
}

impl ParamValue {
    /// A short text or a finite number; anything else is not shown.
    pub fn of(value: &Json) -> Option<Self> {
        match value {
            Json::String(text) if text.chars().count() <= MAX_PARAM_TEXT => Some(Self::Text(text.clone())),
            Json::Number(number) => number.as_f64().filter(|value| value.is_finite()).map(Self::Number),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectEvent {
    pub recipe: String,
    pub map_id: String,
    pub delay_ms: u32,
    pub source: Option<Anchor>,
    pub targets: Vec<TargetAnchor>,
    pub point: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aim_point: Option<Point>,
    pub area: Option<AreaFacts>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub segment: Option<SegmentAnchor>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moves: Vec<MoveAnchor>,
    pub path: Option<EffectPath>,
    pub params: BTreeMap<String, ParamValue>,
}

/// What a committed action saves under `result.effects`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectPresentation {
    pub version: u8,
    pub events: Vec<EffectEvent>,
    pub unavailable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum TargetKind {
    #[default]
    Entity,
    Zone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ContactKind {
    Entity,
    Geometry,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ContactRequest {
    kind: ContactKind,
    id: String,
    point: Point,
    cue: ContactCue,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct PathRequest {
    origin: Point,
    target: String,
    #[serde(default)]
    target_kind: Option<TargetKind>,
    destination: Point,
    contacts: Vec<ContactRequest>,
    miss: bool,
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum TargetRequest {
    Id(String),
    Full {
        id: String,
        #[serde(default)]
        outcome: Option<Outcome>,
        #[serde(default)]
        intensity: Option<u8>,
    },
}

impl TargetRequest {
    fn parts(&self) -> (&str, Outcome, Option<u8>) {
        match self {
            Self::Id(id) => (id, Outcome::Hit, None),
            Self::Full { id, outcome, intensity } => (id, outcome.unwrap_or_default(), *intensity),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveRequest {
    id: String,
    from: Point,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum AreaClip {
    LineOfEffect,
}

/// A `play_effect` step's resolved fields, past `scene`, `snapshot` and `params`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectRequest {
    recipe: String,
    #[serde(default)]
    source: Option<String>,
    #[serde(default)]
    targets: Option<Vec<TargetRequest>>,
    #[serde(default)]
    point: Option<Point>,
    #[serde(default)]
    aim_point: Option<Point>,
    #[serde(default)]
    area: Option<Json>,
    #[serde(default)]
    area_clip: Option<AreaClip>,
    #[serde(default)]
    segment: Option<String>,
    #[serde(default)]
    moves: Option<Vec<MoveRequest>>,
    #[serde(default)]
    path: Option<PathRequest>,
    #[serde(default)]
    delay_ms: Option<f64>,
}

impl EffectRequest {
    pub fn parse(value: Json) -> Option<Self> {
        serde_json::from_value(value).ok()
    }
}

/// A recipe name: 1 to 64 of `a-z`, `0-9`, `_`, `.` and `-`.
pub fn valid_recipe_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"_.-".contains(&byte))
}

fn point_of(value: &Json) -> Option<Point> {
    let items = value.as_array().filter(|items| items.len() == 3)?;
    let mut point = [0.0; 3];
    for (slot, item) in point.iter_mut().zip(items) {
        *slot = item.as_f64().filter(|number| number.is_finite())?;
    }
    Some(point)
}

fn finite(point: &Point) -> bool {
    point.iter().all(|value| value.is_finite())
}

/// The scene facts one projection reads, from the admitted snapshot and its player-known view.
struct SceneFacts {
    map_id: String,
    bounds: (Point, Point),
    entities: BTreeMap<String, Json>,
    visible_entities: HashSet<String>,
    geometry: HashSet<String>,
    known_geometry: BTreeMap<String, Json>,
    zones: HashSet<String>,
    visible_zones: HashSet<String>,
    public: Json,
    snapshot: Json,
    admitted: AdmittedSpatialScene,
}

impl SceneFacts {
    fn read(scene: &Json) -> Option<Self> {
        let admitted = admit_spatial_scene(scene).ok()?;
        let payload = Json::from(admitted.as_payload());
        let public = Json::from(player_known_spatial_scene(&payload, false).ok()?);
        let map = &payload["map"];
        let bounds = (point_of(&map["bounds"]["min"])?, point_of(&map["bounds"]["max"])?);
        let entities = payload["entities"]
            .as_array()?
            .iter()
            .filter_map(|row| Some((row["id"].as_str()?.to_owned(), row.clone())))
            .collect();
        let visible_entities = public["entities"]
            .as_array()?
            .iter()
            .filter_map(|row| row["id"].as_str().map(str::to_owned))
            .collect();
        let known_geometry = public["geometry"]
            .as_array()?
            .iter()
            .filter_map(|row| Some((row["id"].as_str()?.to_owned(), row.clone())))
            .collect();
        let ids = |rows: &Json| -> Option<HashSet<String>> {
            Some(rows.as_array()?.iter().filter_map(|row| row["id"].as_str().map(str::to_owned)).collect())
        };
        let geometry = ids(&payload["geometry"])?;
        let zones = ids(&payload["zones"])?;
        let visible_zones = ids(&public["zones"])?;
        Some(Self {
            map_id: map["id"].as_str()?.to_owned(),
            bounds,
            entities,
            visible_entities,
            geometry,
            known_geometry,
            zones,
            visible_zones,
            public,
            snapshot: payload,
            admitted,
        })
    }

    fn inside(&self, point: &Point) -> bool {
        finite(point)
            && (0..3).all(|axis| self.bounds.0[axis] <= point[axis] && point[axis] <= self.bounds.1[axis])
    }

    /// A known entity's position, and whether the player can see it; `None` for an unknown id.
    fn entity(&self, id: &str) -> Option<(Point, bool)> {
        let row = self.entities.get(id)?;
        Some((point_of(&row["position"])?, self.visible_entities.contains(id)))
    }

    /// Whether the player knows a geometry; `None` for an unknown id.
    fn geometry_known(&self, id: &str) -> Option<bool> {
        self.geometry.contains(id).then(|| self.known_geometry.contains_key(id))
    }

    /// Whether the player knows a zone; `None` for an unknown id.
    fn zone_known(&self, id: &str) -> Option<bool> {
        self.zones.contains(id).then(|| self.visible_zones.contains(id))
    }

    /// Whether the player can see every place a path names: its source, its aim and each
    /// contact; `None` when one of them names nothing in the scene.
    fn path_visible(&self, path: &PathRequest, source_id: &str) -> Option<bool> {
        let mut visible = self.entity(source_id)?.1;
        visible &= match path.target_kind.unwrap_or_default() {
            TargetKind::Entity => self.entity(&path.target)?.1,
            TargetKind::Zone => self.zone_known(&path.target)?,
        };
        for contact in &path.contacts {
            visible &= match contact.kind {
                ContactKind::Entity => self.entity(&contact.id)?.1,
                ContactKind::Geometry => self.geometry_known(&contact.id)?,
            };
        }
        Some(visible)
    }
}

/// The resolved path, admitted exactly as a shot is.
fn project_path(
    path: &PathRequest,
    source_id: &str,
    delay_ms: u32,
    facts: &SceneFacts,
) -> Option<EffectPath> {
    let contacts: Vec<Json> = path
        .contacts
        .iter()
        .map(|contact| {
            json!({
                "kind": contact.kind, "id": contact.id, "point": contact.point, "cue": contact.cue,
            })
        })
        .collect();
    let request = json!({
        "source_id": source_id,
        "target_id": path.target,
        "target_kind": path.target_kind.unwrap_or_default(),
        "origin": path.origin,
        "destination": path.destination,
        "delay_ms": delay_ms,
        "miss": path.miss,
        "contacts": contacts,
    });
    let cue = super::shot_effects::project_shot_effect(request.as_object()?, &facts.snapshot)?;
    serde_json::from_value(Json::from(cue)).ok()
}

/// What one step comes to for the player.
#[derive(Debug, Clone, PartialEq)]
pub enum Projected {
    /// An event with something the player can see.
    Shown(Box<EffectEvent>),
    /// A valid step about nothing the player can see: no event, and nothing marked, so the
    /// page can't tell it from no step at all.
    Unseen,
    /// A step naming something unknown, out of range or malformed: no event, and the action's
    /// effects are marked unavailable.
    Invalid,
}

/// A player-safe event for one step against the snapshot it measured with. `params` are filled
/// in at commit from the published result.
pub fn project_effect(request: &EffectRequest, scene: &Json) -> Projected {
    project(request, scene).unwrap_or(Projected::Invalid)
}

/// `None` for an invalid step.
fn project(request: &EffectRequest, scene: &Json) -> Option<Projected> {
    if !valid_recipe_name(&request.recipe) {
        return None;
    }
    let facts = SceneFacts::read(scene)?;
    let delay = request.delay_ms.unwrap_or(0.0);
    if !(0.0..=MAX_DELAY_MS).contains(&delay) {
        return None;
    }
    let delay_ms = delay.round() as u32;
    let source = match &request.source {
        None => None,
        Some(id) => {
            let (point, visible) = facts.entity(id)?;
            visible.then(|| Anchor { id: id.clone(), point })
        }
    };
    let mut targets = Vec::new();
    for item in request.targets.as_deref().unwrap_or_default() {
        let (id, outcome, intensity) = item.parts();
        if intensity.is_some_and(|degree| !(1..=MAX_INTENSITY).contains(&degree)) {
            return None;
        }
        let (point, visible) = facts.entity(id)?;
        let full = targets.len() >= MAX_TARGETS;
        if full || !visible || targets.iter().any(|known: &TargetAnchor| known.id == id) {
            continue;
        }
        let miss_point = match (&source, outcome) {
            (Some(source), Outcome::Miss) => miss_point(&facts, source, id, &point),
            _ => None,
        };
        targets.push(TargetAnchor { id: id.to_owned(), point, outcome, miss_point, intensity });
    }
    let point = match request.point {
        Some(point) if !facts.inside(&point) => return None,
        point => point,
    };
    let aim_point = match request.aim_point {
        Some(point) if !facts.inside(&point) => return None,
        point => point,
    };
    let area = match &request.area {
        None | Some(Json::Null) => {
            if request.area_clip.is_some() {
                return None;
            }
            None
        }
        Some(value) => Some(project_area(value, request.area_clip, &facts)?),
    };
    let segment = match &request.segment {
        None => None,
        Some(id) if facts.geometry_known(id)? => Some(project_segment(id, &facts)?),
        Some(_) => None,
    };
    let mut moves = Vec::new();
    for item in request.moves.as_deref().unwrap_or_default() {
        let (to, visible) = facts.entity(&item.id)?;
        if !facts.inside(&item.from) {
            return None;
        }
        let full = moves.len() >= MAX_MOVES;
        if visible && !full && !moves.iter().any(|known: &MoveAnchor| known.id == item.id) {
            moves.push(MoveAnchor { id: item.id.clone(), from: item.from, to });
        }
    }
    let path = match &request.path {
        None => None,
        Some(path) => {
            let source_id = request.source.as_deref()?;
            if facts.path_visible(path, source_id)? {
                Some(project_path(path, source_id, delay_ms, &facts)?)
            } else {
                None
            }
        }
    };
    if source.is_none()
        && targets.is_empty()
        && point.is_none()
        && area.is_none()
        && segment.is_none()
        && moves.is_empty()
        && path.is_none()
    {
        return Some(Projected::Unseen);
    }
    Some(Projected::Shown(Box::new(EffectEvent {
        recipe: request.recipe.clone(),
        map_id: facts.map_id,
        delay_ms,
        source,
        targets,
        point,
        aim_point,
        area,
        segment,
        moves,
        path,
        params: BTreeMap::new(),
    })))
}

/// A step's area: a cell set, or a shape for the spatial engine to admit, with optional bands.
#[derive(Debug, Deserialize)]
struct AreaRequest {
    kind: String,
    #[serde(default)]
    bands: Vec<f64>,
    #[serde(default)]
    cells: Option<Vec<[i64; 2]>>,
    #[serde(flatten)]
    rest: BTreeMap<String, Json>,
}

/// The step's area: a cell set on the map's grid, or a shape the spatial engine admits, with
/// its inner bands and, for `line_of_effect`, its reach.
fn project_area(value: &Json, clip: Option<AreaClip>, facts: &SceneFacts) -> Option<AreaFacts> {
    let request: AreaRequest = serde_json::from_value(value.clone()).ok()?;
    if request.kind == "cells" {
        let mut cells = request.cells?;
        let (origin, cell_size, counts) = grid_of(&facts.admitted);
        cells.sort_unstable_by_key(|cell| (cell[1], cell[0]));
        cells.dedup();
        let inside = |cell: &[i64; 2]| (0..2).all(|axis| 0 <= cell[axis] && cell[axis] < counts[axis]);
        let plain = clip.is_none() && request.bands.is_empty() && request.rest.is_empty();
        if !plain || cells.is_empty() || cells.len() > MAX_CELLS || !cells.iter().all(inside) {
            return None;
        }
        let shape = EffectArea::Cells { origin, cell_size, cells };
        return Some(AreaFacts { shape, bands: Vec::new(), reach: None });
    }
    if request.cells.is_some() {
        return None;
    }
    let shape_value =
        Json::from_iter(request.rest.into_iter().chain([("kind".to_owned(), Json::from(request.kind))]));
    let shape: EffectArea = serde_json::from_value(admit_effect_area(&facts.admitted, &shape_value)?).ok()?;
    let bands = admit_bands(&shape, request.bands)?;
    let reach = match clip {
        None => None,
        Some(AreaClip::LineOfEffect) => Some(area_reach(&shape, facts)?),
    };
    Some(AreaFacts { shape, bands, reach })
}

/// Up to four distinct radii inside a sphere's or a cylinder's radius, in ascending order.
fn admit_bands(shape: &EffectArea, mut bands: Vec<f64>) -> Option<Vec<f64>> {
    if bands.is_empty() {
        return Some(bands);
    }
    let radius = match shape {
        EffectArea::Sphere { radius, .. } | EffectArea::Cylinder { radius, .. } => *radius,
        _ => return None,
    };
    if bands.len() > MAX_BANDS || !bands.iter().all(|band| band.is_finite() && 0.0 < *band && *band < radius)
    {
        return None;
    }
    bands.sort_by(f64::total_cmp);
    bands.windows(2).all(|pair| pair[0] < pair[1]).then_some(bands)
}

/// Where a sphere, cylinder or cone reaches from its origin before solid geometry the player
/// knows stops it, as a polygon (a cone's starts at its apex).
fn area_reach(shape: &EffectArea, facts: &SceneFacts) -> Option<Vec<[f64; 2]>> {
    let public = admit_spatial_scene(&facts.public).ok()?;
    match shape {
        EffectArea::Sphere { center, radius } | EffectArea::Cylinder { center, radius, .. } => {
            Some(reach_fan(&public, *center, *radius, 0.0, std::f64::consts::TAU, REACH_RAYS))
        }
        EffectArea::Cone { apex, direction, length, radius } => {
            let heading = direction[1].atan2(direction[0]);
            let half = radius.atan2(*length);
            let reach = (length * length + radius * radius).sqrt();
            let rays = ((REACH_RAYS as f64 * half / std::f64::consts::PI).ceil() as usize).max(8) + 1;
            let mut polygon = vec![[apex[0], apex[1]]];
            polygon.extend(reach_fan(&public, *apex, reach, heading - half, 2.0 * half, rays));
            Some(polygon)
        }
        _ => None,
    }
}

/// A geometry the player knows, such as a wall section or a door, as the long edge of its box
/// at its base, through the middle of its short side.
fn project_segment(id: &str, facts: &SceneFacts) -> Option<SegmentAnchor> {
    let volume = &facts.known_geometry.get(id)?["volume"];
    let (min, max) = (point_of(&volume["min"])?, point_of(&volume["max"])?);
    let middle = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    let (from, to) = if max[0] - min[0] >= max[1] - min[1] {
        ([min[0], middle[1], min[2]], [max[0], middle[1], min[2]])
    } else {
        ([middle[0], min[1], min[2]], [middle[0], max[1], min[2]])
    };
    Some(SegmentAnchor { id: id.to_owned(), from, to })
}

/// Where a missed projectile from `source` ends beside the target, by the near-miss rule shots
/// use; `None` when there is no safe end point.
fn miss_point(facts: &SceneFacts, source: &Anchor, target_id: &str, target: &Point) -> Option<Point> {
    let row = facts.entities.get(target_id)?;
    let bounds = facts.snapshot["map"]["bounds"].as_object()?;
    let endpoint = super::shot_effects::miss_destination(
        &source.point,
        target,
        row,
        bounds,
        facts.public["geometry"].as_array()?,
        facts.public["entities"].as_array()?,
        &source.id,
        target_id,
    )
    .ok()??;
    let point = [*endpoint.first()?, *endpoint.get(1)?, *endpoint.get(2)?];
    facts.inside(&point).then_some(point)
}

/// Fills an event's params from the action's published result: each param names a field, and a
/// field that is not published, or not a short text or finite number, is left out.
pub fn publish_params(event: &mut EffectEvent, fields: &[(String, String)], published: &Json) {
    for (name, field) in fields.iter().take(MAX_EFFECT_PARAMS) {
        if let Some(value) = published.get(field).and_then(ParamValue::of) {
            event.params.insert(name.clone(), value);
        }
    }
}
