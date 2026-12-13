//! One `play_effect` step projected into a typed, player-safe effect event, or suppressed.
//!
//! An event carries facts only (anchors, an area, a resolved path, named params); the look comes
//! from the Ruleset's recipe file when the owner resolves it. A step that names something the
//! player can't see loses that part, and a step that can't be projected answers `None`, which the
//! bridge records as unavailable effects without undoing the mechanic.

use crate::spatial::player_known::player_known_spatial_scene;
use crate::spatial::{admit_effect_area, admit_spatial_scene, AdmittedSpatialScene};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::{BTreeMap, HashSet};
use sylvia_base::Json;

/// At most this many named params, each a published field.
pub const MAX_EFFECT_PARAMS: usize = 8;
const MAX_PARAM_TEXT: usize = 32;
const MAX_TARGETS: usize = 64;
const MAX_DELAY_MS: f64 = 60_000.0;

pub type Point = [f64; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    #[default]
    Hit,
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
/// target and short of anything behind it, when the source is visible.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TargetAnchor {
    pub id: String,
    pub point: Point,
    pub outcome: Outcome,
    pub miss_point: Option<Point>,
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

/// An area exactly as the spatial engine admits a query's area.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EffectArea {
    Sphere { center: Point, radius: f64 },
    Cone { apex: Point, direction: Point, length: f64, radius: f64 },
    Prism { origin: Point, direction: Point, up: Point, length: f64, width: f64, height: f64 },
    Cylinder { center: Point, radius: f64, height: f64 },
    Box { min: Point, max: Point },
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
    pub area: Option<EffectArea>,
    pub path: Option<EffectPath>,
    pub params: BTreeMap<String, ParamValue>,
}

/// What a committed action saves under `result.effects`.
#[derive(Debug, Clone, PartialEq, Serialize)]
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
    },
}

impl TargetRequest {
    fn parts(&self) -> (&str, Outcome) {
        match self {
            Self::Id(id) => (id, Outcome::Hit),
            Self::Full { id, outcome } => (id, outcome.unwrap_or_default()),
        }
    }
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
    area: Option<Json>,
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
        Some(Self {
            map_id: map["id"].as_str()?.to_owned(),
            bounds,
            entities,
            visible_entities,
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

/// A player-safe event for one step against the snapshot it measured with, or `None` to
/// suppress an invalid step. `params` are filled in at commit from the published result.
pub fn project_effect(request: &EffectRequest, scene: &Json) -> Option<EffectEvent> {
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
    let requested = request.targets.as_deref().unwrap_or_default();
    if requested.len() > MAX_TARGETS {
        return None;
    }
    let mut targets = Vec::new();
    for item in requested {
        let (id, outcome) = item.parts();
        let (point, visible) = facts.entity(id)?;
        if !visible || targets.iter().any(|known: &TargetAnchor| known.id == id) {
            continue;
        }
        let miss_point = match (&source, outcome) {
            (Some(source), Outcome::Miss) => miss_point(&facts, source, id, &point),
            _ => None,
        };
        targets.push(TargetAnchor { id: id.to_owned(), point, outcome, miss_point });
    }
    let point = match request.point {
        Some(point) if !facts.inside(&point) => return None,
        point => point,
    };
    let area = match &request.area {
        None | Some(Json::Null) => None,
        Some(value) => Some(serde_json::from_value(admit_effect_area(&facts.admitted, value)?).ok()?),
    };
    let path = match &request.path {
        None => None,
        Some(path) => Some(project_path(path, request.source.as_deref()?, delay_ms, &facts)?),
    };
    if source.is_none() && targets.is_empty() && point.is_none() && area.is_none() && path.is_none() {
        return None;
    }
    Some(EffectEvent {
        recipe: request.recipe.clone(),
        map_id: facts.map_id,
        delay_ms,
        source,
        targets,
        point,
        area,
        path,
        params: BTreeMap::new(),
    })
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
