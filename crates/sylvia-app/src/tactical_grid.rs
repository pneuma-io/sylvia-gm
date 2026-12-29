//! Resolving a player-surface source, the player-known scene, the tactical grid and coordinate map
//! projections, and binding a renderer selection to a tactical action's parameters.
//!
//! The action declarations come from the owner's admitted surfaces (`panel_declaration`), so
//! their references are text and their binding sources declared selections. The surface data
//! and the selection are Ruleset state and client input, and are read without trusting their
//! shape.

use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{owned_payload, Participant};
use sylvia_domain::error::DomainResult;
use sylvia_domain::json_read::same_value;
/// The player-known scene lives with the spatial engine, which the bridge's shot presentation needs.
pub use sylvia_engine::spatial::player_known::{player_known_spatial_scene, player_known_spatial_value};

/// What source resolution reads from a participant.
pub trait SurfaceParticipant {
    fn kind(&self) -> Option<&str>;
    fn participant_id(&self) -> Option<&str>;
    fn data(&self) -> Json;
}

impl SurfaceParticipant for Participant {
    fn kind(&self) -> Option<&str> {
        Some(Participant::kind(self))
    }
    fn participant_id(&self) -> Option<&str> {
        Some(Participant::participant_id(self))
    }
    fn data(&self) -> Json {
        Json::Object(Participant::data(self).clone())
    }
}

/// No participants.
pub enum NoParticipant {}

impl SurfaceParticipant for NoParticipant {
    fn kind(&self) -> Option<&str> {
        match *self {}
    }
    fn participant_id(&self) -> Option<&str> {
        match *self {}
    }
    fn data(&self) -> Json {
        match *self {}
    }
}

/// A list, else `None`.
fn sequence(value: Option<&Json>) -> Option<&Vec<Json>> {
    match value {
        Some(Json::Array(items)) => Some(items),
        _ => None,
    }
}

/// Where a resolved surface value holds the campaign's own state.
///
/// A `state` source's value is the campaign's read-only state, while `literal`, `participants`,
/// `keyed_values` and `object` build plain containers. One check tells them apart: a coordinate
/// map's occupied space refuses widths that are a read-only list. These are the key paths of
/// every object or list a `state` source contributed, outermost only; an empty path is the whole
/// value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StatePaths(Vec<Vec<String>>);

impl StatePaths {
    /// No state: every container is plain, as a literal's or a test's value is.
    pub fn none() -> Self {
        Self(Vec::new())
    }

    /// The whole value is one `state` source's.
    pub fn whole() -> Self {
        Self(vec![Vec::new()])
    }

    /// These key paths came from `state` sources.
    pub fn from_paths(paths: Vec<Vec<String>>) -> Self {
        Self(paths)
    }

    /// The key paths, outermost only, in the order they were resolved.
    pub fn paths(&self) -> &[Vec<String>] {
        &self.0
    }

    /// Whether the value at `path` lies inside a `state` source's value.
    pub fn covers(&self, path: &[&str]) -> bool {
        self.0.iter().any(|prefix| prefix.len() <= path.len() && prefix.iter().zip(path).all(|(a, b)| a == b))
    }

    /// Drop the paths at or under `key`, for a keyed value replaced by a later entry.
    fn forget(&mut self, key: &str) {
        self.0.retain(|path| path.first().map(String::as_str) != Some(key));
    }

    /// Add `other`'s paths under `key`.
    fn extend_under(&mut self, key: &str, other: StatePaths) {
        for mut path in other.0 {
            path.insert(0, key.to_owned());
            self.0.push(path);
        }
    }
}

/// Resolve one admitted player-surface query without reading private authorities. No source and
/// no answer are both `Json::Null`.
pub fn resolve_surface_source<P: SurfaceParticipant>(
    source: &Json,
    state: &JsonMap,
    participants: &[P],
) -> DomainResult<Json> {
    Ok(resolve_surface_source_with_state_paths(source, state, participants)?.0)
}

/// [`resolve_surface_source`], with where the answer holds the campaign's state.
///
/// The owner's callers pass these paths to [`project_coordinate_map`] with the value, so a
/// coordinate map's occupied space reads its widths correctly.
pub fn resolve_surface_source_with_state_paths<P: SurfaceParticipant>(
    source: &Json,
    state: &JsonMap,
    participants: &[P],
) -> DomainResult<(Json, StatePaths)> {
    let Json::Object(source) = source else { return Ok((Json::Null, StatePaths::none())) };
    let kind = source.get("kind").and_then(Json::as_str);
    Ok(match kind {
        Some("literal") => {
            (Json::Object(owned_payload(source.get("value").unwrap_or(&Json::Null))?), StatePaths::none())
        }
        Some("state") => {
            let (Some(Json::String(namespace)), Some(Json::String(key))) =
                (source.get("namespace"), source.get("key"))
            else {
                return Ok((Json::Null, StatePaths::none()));
            };
            let value = state_value(state, namespace, key);
            let paths =
                if value.is_object() || value.is_array() { StatePaths::whole() } else { StatePaths::none() };
            (value, paths)
        }
        Some("participants") => {
            let kinds: Vec<&str> =
                sequence(source.get("kinds")).into_iter().flatten().filter_map(Json::as_str).collect();
            let mut result = Vec::new();
            for participant in participants {
                if let (Some(kind), Some(id)) = (participant.kind(), participant.participant_id()) {
                    if kinds.contains(&kind) {
                        let mut entry = JsonMap::new();
                        entry.insert("id".into(), Json::String(id.to_owned()));
                        entry.insert("kind".into(), Json::String(kind.to_owned()));
                        entry.insert("data".into(), participant.data());
                        result.push(Json::Object(entry));
                    }
                }
            }
            (Json::Array(result), StatePaths::none())
        }
        Some("keyed_values") => {
            let mut keyed = JsonMap::new();
            let mut paths = StatePaths::none();
            for entry in sequence(source.get("entries")).into_iter().flatten() {
                let Json::Object(entry) = entry else { continue };
                let (key, _) = resolve_surface_source_with_state_paths(
                    entry.get("key").unwrap_or(&Json::Null),
                    state,
                    participants,
                )?;
                let (value, value_paths) = resolve_surface_source_with_state_paths(
                    entry.get("value").unwrap_or(&Json::Null),
                    state,
                    participants,
                )?;
                if let Json::String(key) = key {
                    if !sylvia_base::text::strip(&key).is_empty() && !value.is_null() {
                        paths.forget(&key);
                        paths.extend_under(&key, value_paths);
                        keyed.insert(key, value);
                    }
                }
            }
            (Json::Object(keyed), paths)
        }
        Some("object") => {
            let Some(Json::Object(fields)) = source.get("fields") else {
                return Ok((Json::Null, StatePaths::none()));
            };
            let mut resolved = JsonMap::new();
            let mut paths = StatePaths::none();
            for (name, child) in fields {
                let (value, child_paths) =
                    resolve_surface_source_with_state_paths(child, state, participants)?;
                paths.extend_under(name, child_paths);
                resolved.insert(name.clone(), value);
            }
            (Json::Object(resolved), paths)
        }
        _ => (Json::Null, StatePaths::none()),
    })
}

/// A `state` source's value: the exact key, else the dotted path below its first segment.
fn state_value(state: &JsonMap, namespace: &str, key: &str) -> Json {
    if let Some(value) = state.get(&format!("{namespace}.{key}")) {
        return value.clone();
    }
    let (root, remainder) = match key.split_once('.') {
        Some((root, remainder)) => (root, Some(remainder)),
        None => (key, None),
    };
    let mut current = state.get(&format!("{namespace}.{root}")).cloned().unwrap_or(Json::Null);
    let Some(remainder) = remainder else { return current };
    for field in remainder.split('.') {
        current = match current {
            Json::Object(map) => match map.get(field).cloned() {
                Some(value) => value,
                None => return Json::Null,
            },
            _ => return Json::Null,
        };
    }
    current
}

use std::collections::HashSet;
use sylvia_base::text::strip;
use sylvia_domain::package_library::{CAST_CHOICE_SELECTIONS, TACTICAL_UI_DYNAMIC_SELECTIONS};

use sylvia_engine::spatial::player_known::{caught, public_display, visible_anchor_ids};
use sylvia_engine::spatial::{admit_spatial_scene, SpatialEngine, SpatialError};

pub const TACTICAL_SELECTION_BINDINGS: &[&str] = TACTICAL_UI_DYNAMIC_SELECTIONS;

/// Whether a selection key may bind a tactical action's input: a tactical selection, or the
/// coordinate map's cast choice.
fn binding_source(source: &str) -> bool {
    TACTICAL_SELECTION_BINDINGS.contains(&source)
        || CAST_CHOICE_SELECTIONS.contains(&source)
        || source == "targets"
}
const MAX_LABEL_BYTES: usize = 256;
const MAX_PATH_POINTS: usize = 256;

/// What the projections and the selection binding raise.
#[derive(Debug, Clone, PartialEq)]
pub enum TacticalGridError {
    /// A safe rejection the owner reports as its own.
    Invalid(String),
    /// An unchecked failure: a spatial validation error from a segment preview's ray, or an objective
    /// status that is a list or object.
    Uncaught(SpatialError),
}

impl TacticalGridError {
    fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid(message.into())
    }

    pub fn python_class(&self) -> &'static str {
        match self {
            Self::Invalid(_) => "TacticalGridError",
            Self::Uncaught(SpatialError::Validation(_)) => "SpatialValidationError",
            Self::Uncaught(SpatialError::Uncaught { error_type, .. }) => error_type,
        }
    }
}

impl std::fmt::Display for TacticalGridError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(message) => formatter.write_str(message),
            Self::Uncaught(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for TacticalGridError {}

impl From<SpatialError> for TacticalGridError {
    fn from(error: SpatialError) -> Self {
        Self::Uncaught(error)
    }
}

/// A type error outside the spatial engine.
fn type_error(message: String) -> TacticalGridError {
    TacticalGridError::Uncaught(SpatialError::Uncaught { error_type: "TypeError", message })
}

/// A list of exactly `dimensions` numbers (integers when `integer`), else `None`. JSON numbers are
/// always finite.
fn coordinate(value: Option<&Json>, dimensions: usize, integer: bool) -> Option<&Vec<Json>> {
    let items = sequence(value)?;
    if items.len() != dimensions {
        return None;
    }
    let admitted = items.iter().all(|item| match item {
        Json::Number(number) => !integer || number.is_i64() || number.is_u64(),
        _ => false,
    });
    admitted.then_some(items)
}

/// An admitted number as a float.
fn float(value: &Json) -> f64 {
    value.as_f64().expect("an admitted number")
}

/// Not blank after trimming, within the label byte limit.
fn label_text(value: &str) -> bool {
    !strip(value).is_empty() && value.len() <= MAX_LABEL_BYTES
}

/// The visible, well-formed objectives, by first identity.
fn project_objectives(value: Option<&Json>) -> Result<Vec<Json>, TacticalGridError> {
    let Some(items) = sequence(value).filter(|items| items.len() <= 256) else { return Ok(Vec::new()) };
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let Json::Object(item) = item else { continue };
        if item.get("visible") != Some(&Json::Bool(true)) {
            continue;
        }
        let keys: HashSet<&str> = item.keys().map(String::as_str).collect();
        if keys != HashSet::from(["id", "label", "status", "position", "visible"]) {
            continue;
        }
        let position = coordinate(item.get("position"), 3, false);
        let (Some(Json::String(identity)), Some(Json::String(label))) = (item.get("id"), item.get("label"))
        else {
            continue;
        };
        if identity.is_empty() || seen.contains(identity) || !label_text(label) {
            continue;
        }
        // A list or object status is a type error. A `state` source's containers are read-only; a
        // literal source's are plain.
        let status = &item["status"];
        match status {
            Json::Object(_) => return Err(type_error("unhashable type: 'FrozenJsonDict'".into())),
            Json::Array(_) => return Err(type_error("unhashable type: 'FrozenJsonList'".into())),
            _ => {}
        }
        if !matches!(status.as_str(), Some("active" | "complete" | "failed")) {
            continue;
        }
        let Some(position) = position else { continue };
        seen.insert(identity.clone());
        let mut objective = JsonMap::new();
        objective.insert("id".into(), Json::String(identity.clone()));
        objective.insert("label".into(), Json::String(strip(label).to_owned()));
        objective.insert("status".into(), status.clone());
        objective.insert("position".into(), Json::Array(position.clone()));
        result.push(Json::Object(objective));
    }
    Ok(result)
}

/// The declared selection fields only.
fn project_selection(value: Option<&Json>) -> JsonMap {
    let Some(Json::Object(value)) = value else { return JsonMap::new() };
    value
        .iter()
        .filter(|(key, _)| binding_source(key))
        .map(|(key, item)| (key.clone(), item.clone()))
        .collect()
}

/// The Ruleset's preview facts for this revision.
fn project_preview(value: Option<&Json>, map_revision: &Json) -> JsonMap {
    let mut result = JsonMap::new();
    result.insert("authoritative".into(), Json::Bool(false));
    result.insert("label".into(), Json::from("Preview only — the owner resolves the committed action"));
    result.insert("map_revision".into(), map_revision.clone());
    result.insert("path_cost".into(), Json::Null);
    result.insert("los".into(), Json::Null);
    result.insert("exposure".into(), Json::Null);
    result.insert("crossed_zones".into(), Json::Array(Vec::new()));
    let Some(Json::Object(value)) = value else { return result };
    if !same_value(value.get("map_revision").unwrap_or(&Json::Null), map_revision) {
        return result;
    }
    if let Some(cost @ Json::Number(number)) = value.get("path_cost") {
        if number.as_f64().expect("a JSON number") >= 0.0 {
            result.insert("path_cost".into(), cost.clone());
        }
    }
    if let Some(los @ Json::Bool(_)) = value.get("los") {
        result.insert("los".into(), los.clone());
    }
    if let Some(exposure @ Json::Number(number)) = value.get("exposure") {
        if (0.0..=1.0).contains(&number.as_f64().expect("a JSON number")) {
            result.insert("exposure".into(), exposure.clone());
        }
    }
    if let Some(zones) = sequence(value.get("crossed_zones")) {
        if zones.len() <= 256 && zones.iter().all(Json::is_string) {
            let mut unique: Vec<Json> = Vec::new();
            for zone in zones {
                if !unique.contains(zone) {
                    unique.push(zone.clone());
                }
            }
            result.insert("crossed_zones".into(), Json::Array(unique));
        }
    }
    result
}

/// Copy `fields` of an admitted scene row, then its public display.
fn displayed_row(item: &Json, fields: &[&str], display: JsonMap) -> Json {
    let mut row = JsonMap::new();
    for field in fields {
        row.insert((*field).into(), item[*field].clone());
    }
    row.insert("display".into(), Json::Object(display));
    Json::Object(row)
}

/// One bounded player-safe projection from package-owned spatial state.
pub fn project_tactical_grid(value: &Json) -> Result<JsonMap, TacticalGridError> {
    let Json::Object(value) = value else {
        return Err(TacticalGridError::invalid("Tactical grid source must be an object"));
    };
    let admitted = match admit_spatial_scene(value.get("scene").unwrap_or(&Json::Null)) {
        Ok(admitted) => admitted,
        Err(error) if caught(&error) => {
            return Err(TacticalGridError::invalid("Tactical grid scene is invalid"))
        }
        Err(error) => return Err(error.into()),
    };
    let scene = admitted.payload();
    let map = &scene["map"];
    let revision = &map["revision"];
    let rows = |category: &str| scene[category].as_array().expect("admitted rows");

    let mut geometry = Vec::new();
    for item in rows("geometry") {
        if let Some(display) = public_display(&item["metadata"], None, None)? {
            let fields =
                ["id", "map_id", "volume", "active", "movement", "occupies_cells", "visibility", "destroyed"];
            geometry.push(displayed_row(item, &fields, display));
        }
    }
    let mut entities = Vec::new();
    for item in rows("entities") {
        if let Some(display) = public_display(&item["metadata"], None, None)? {
            let fields = [
                "id",
                "map_id",
                "position",
                "footprint",
                "height",
                "facing",
                "active",
                "movement",
                "visibility",
            ];
            entities.push(displayed_row(item, &fields, display));
        }
    }
    let anchors = visible_anchor_ids(scene)?;
    let mut zones = Vec::new();
    for item in rows("zones") {
        if let Some(display) = public_display(&item["metadata"], Some(&admitted), Some(&anchors))? {
            let mut zone = displayed_row(item, &["id", "map_id", "shape"], display);
            // Like a square's own cost, what an area the player sees does to movement is theirs to know.
            if item["metadata"]["difficult"] == Json::Bool(true) {
                zone["difficult"] = Json::Bool(true);
            }
            zones.push(zone);
        }
    }

    let mut result = JsonMap::new();
    result.insert("format".into(), Json::from(1));
    result.insert("map_revision".into(), revision.clone());
    result.insert("map".into(), map.clone());
    result.insert("geometry".into(), Json::Array(geometry));
    result.insert("entities".into(), Json::Array(entities));
    result.insert("zones".into(), Json::Array(zones));
    result.insert("terrain".into(), scene["terrain"].clone());
    result.insert("objectives".into(), Json::Array(project_objectives(value.get("objectives"))?));
    result.insert("selection".into(), Json::Object(project_selection(value.get("selection"))));
    result.insert("preview".into(), Json::Object(project_preview(value.get("preview"), revision)));
    Ok(result)
}

/// The actor metadata reference the map's actor-bound actions consistently declare (admitted
/// actions declare it as text).
pub fn coordinate_actor_reference(actions: &Json) -> Result<Option<String>, TacticalGridError> {
    let mut references: Vec<Option<&str>> = Vec::new();
    for action in sequence(Some(actions)).into_iter().flatten() {
        let Json::Object(action) = action else { continue };
        let Some(Json::Object(bindings)) = action.get("bindings") else { continue };
        if !bindings.values().any(|source| source == "actor") {
            continue;
        }
        let reference = action.get("actor_reference").and_then(Json::as_str);
        if !references.contains(&reference) {
            references.push(reference);
        }
    }
    if references.len() > 1 {
        return Err(TacticalGridError::invalid("Coordinate actions disagree on actor references"));
    }
    Ok(references.into_iter().next().flatten().map(str::to_owned))
}

/// The public active combat bodies, each with its Ruleset-selected mechanical actor reference and
/// declared occupied space. `state_paths` says where `value` holds the campaign's state, as
/// [`resolve_surface_source_with_state_paths`] reports it; pass `StatePaths::none()` for a plain
/// value.
pub fn project_coordinate_map(
    value: &Json,
    actor_reference: Option<&str>,
    state_paths: &StatePaths,
) -> Result<JsonMap, TacticalGridError> {
    if let Json::Object(map) = value {
        if map.get("enabled").is_some_and(|enabled| enabled != &Json::Bool(true)) {
            return Err(TacticalGridError::invalid("Coordinate map is not active"));
        }
    }
    let mut projected = project_tactical_grid(value)?;
    let Json::Array(entities) = &mut projected["entities"] else { unreachable!("projected entities") };
    entities.retain(|item| item["active"] == Json::Bool(true));
    if let Some(reference_field) = actor_reference {
        let scene = admit_spatial_scene(&value["scene"])?.as_payload();
        let bodies = scene["entities"].as_array().expect("admitted entities");
        let mut references: std::collections::HashMap<&str, Vec<&str>> = std::collections::HashMap::new();
        for item in bodies {
            if let Some(Json::String(reference)) = item["metadata"].get(reference_field) {
                if item["active"] == Json::Bool(true)
                    && strip(reference) == reference
                    && !reference.is_empty()
                    && reference.len() <= MAX_LABEL_BYTES
                {
                    references.entry(reference).or_default().push(item["id"].as_str().expect("an identity"));
                }
            }
        }
        let body = |id: &Json| bodies.iter().find(|item| &item["id"] == id).expect("a projected body");
        let mut assigned = Vec::new();
        for item in projected["entities"].as_array().expect("projected entities") {
            let reference = body(&item["id"])["metadata"].get(reference_field);
            let id = item["id"].as_str().expect("an identity");
            assigned.push(match reference {
                Some(Json::String(reference)) if references.get(reference.as_str()) == Some(&vec![id]) => {
                    Json::String(reference.clone())
                }
                _ => Json::Null,
            });
        }
        projected.insert("actor_reference".into(), Json::from(reference_field));
        let Json::Array(entities) = &mut projected["entities"] else { unreachable!("projected entities") };
        for (item, actor_ref) in entities.iter_mut().zip(assigned) {
            item.as_object_mut().expect("a projected entity").insert("actor_ref".into(), actor_ref);
        }
    }
    if let Some(declaration) = value.get("castable_spells") {
        let Json::Array(entities) = &mut projected["entities"] else { unreachable!("projected entities") };
        for item in entities {
            let item = item.as_object_mut().expect("a projected entity");
            let choices = project_castable_spells(declaration, item.get("actor_ref"));
            item.insert("castable_spells".into(), choices);
        }
    }
    if let Some(declaration) = value.get("occupied_space") {
        let frozen_widths = state_paths.covers(&["occupied_space", "declaration", "widths"]);
        let Json::Array(entities) = &mut projected["entities"] else { unreachable!("projected entities") };
        for item in entities {
            let item = item.as_object_mut().expect("a projected entity");
            let space = project_occupied_space(declaration, item.get("actor_ref"), frozen_widths);
            item.insert("occupied_space".into(), Json::Object(space));
        }
    }
    Ok(projected)
}

/// A package-declared category/diameter table, without inferring a body or category. Widths read
/// from the campaign's state (`frozen_widths`) are always `unavailable`, which identical answers
/// require; SRD Lite's literal declaration is plain, so its widths are read.
fn project_occupied_space(value: &Json, actor_ref: Option<&Json>, frozen_widths: bool) -> JsonMap {
    let mut unavailable = JsonMap::new();
    unavailable.insert("status".into(), Json::from("unavailable"));
    unavailable
        .insert("reason".into(), Json::from("Occupied space needs an explicit supported size category."));
    let exact = |map: &JsonMap, keys: &[&str]| {
        map.len() == keys.len() && keys.iter().all(|key| map.contains_key(*key))
    };
    let Json::Object(value) = value else { return unavailable };
    if !exact(value, &["declaration", "actors"]) {
        return unavailable;
    }
    let Json::Object(declaration) = &value["declaration"] else { return unavailable };
    if !exact(declaration, &["convention", "widths", "category_field"]) {
        return unavailable;
    }
    let (Json::Array(widths), Json::String(field), Json::Object(actors), Json::String(convention)) = (
        &declaration["widths"],
        &declaration["category_field"],
        &value["actors"],
        &declaration["convention"],
    ) else {
        return unavailable;
    };
    let widths_valid = !frozen_widths
        && (1..=32).contains(&widths.len())
        && widths.iter().all(|width| width.as_f64().is_some_and(|width| 0.0 < width && width <= 1_000_000.0));
    if !widths_valid || field.is_empty() || !(1..=128).contains(&convention.chars().count()) {
        return unavailable;
    }
    let actor = match actor_ref {
        Some(Json::String(actor_ref)) => actors.get(actor_ref),
        _ => None,
    };
    let rank = match actor {
        Some(Json::Object(actor)) => actor.get(field),
        _ => None,
    };
    let Some(rank) = rank.and_then(Json::as_u64).filter(|rank| *rank < widths.len() as u64) else {
        return unavailable;
    };
    let mut declared = JsonMap::new();
    declared.insert("status".into(), Json::from("declared"));
    declared.insert("kind".into(), Json::from("circle"));
    declared.insert("diameter".into(), widths[rank as usize].clone());
    declared.insert("convention".into(), Json::String(convention.clone()));
    declared
}

/// The lower and upper bounds and the cell size.
fn map_bounds(map: &Json) -> ([f64; 3], [f64; 3], f64) {
    let read = |key: &str| {
        let values = map["bounds"][key].as_array().expect("admitted bounds");
        [float(&values[0]), float(&values[1]), float(&values[2])]
    };
    (read("min"), read("max"), float(&map["grid"]["cell_size"]))
}

/// The cell count per axis, rounded up; admission keeps the grid within four million cells.
fn cell_counts(map: &Json) -> [i64; 2] {
    let (lower, upper, cell_size) = map_bounds(map);
    [0, 1].map(|index| ((upper[index] - lower[index]) / cell_size).ceil() as i64)
}

fn cell_valid(value: Option<&Json>, map: &Json) -> bool {
    let Some(cell) = coordinate(value, 2, true) else { return false };
    let counts = cell_counts(map);
    cell.iter().zip(counts).all(|(item, count)| item.as_i64().is_some_and(|item| 0 <= item && item < count))
}

fn point_valid(value: Option<&Json>, map: &Json) -> bool {
    let Some(point) = coordinate(value, 3, false) else { return false };
    let (lower, upper, _) = map_bounds(map);
    point.iter().enumerate().all(|(index, item)| (lower[index]..=upper[index]).contains(&float(item)))
}

fn selection_value_valid(source: &str, value: Option<&Json>, projection: &JsonMap, action_id: &str) -> bool {
    let listed = |key: &str, id: &str| {
        let rows = projection.get(key).and_then(Json::as_array).map(Vec::as_slice).unwrap_or(&[]);
        rows.iter().any(|item| item.get("id").and_then(Json::as_str) == Some(id))
    };
    let map = &projection["map"];
    match source {
        "actor" | "target" | "device" => matches!(value, Some(Json::String(id)) if listed("entities", id)),
        "zone" => matches!(value, Some(Json::String(id)) if listed("zones", id)),
        "destination" => cell_valid(value, map),
        "path" => sequence(value).is_some_and(|items| {
            (2..=MAX_PATH_POINTS).contains(&items.len())
                && items.iter().all(|item| cell_valid(Some(item), map))
        }),
        "aim_point" => point_valid(value, map),
        "orientation" => coordinate(value, 2, false)
            .is_some_and(|items| float(&items[0]) != 0.0 || float(&items[1]) != 0.0),
        "declared_action" => value.and_then(Json::as_str) == Some(action_id),
        "area" => {
            let Some(Json::Object(area)) = value else { return false };
            let keys: HashSet<&str> = area.keys().map(String::as_str).collect();
            let positive =
                |key: &str| area.get(key).and_then(Json::as_f64).is_some_and(|number| number > 0.0);
            match area.get("kind").and_then(Json::as_str) {
                Some("box") if keys == HashSet::from(["kind", "min", "max"]) => {
                    point_valid(area.get("min"), map) && point_valid(area.get("max"), map)
                }
                Some("cylinder") if keys == HashSet::from(["kind", "center", "radius", "height"]) => {
                    point_valid(area.get("center"), map) && positive("radius") && positive("height")
                }
                _ => false,
            }
        }
        _ => false,
    }
}

/// A cast choice against the selected actor's projected `castable_spells`: the spell is one of
/// them, and the slot is one that spell lists. Without a selected actor there is no list.
fn cast_choice<'a>(selection: &JsonMap, entities: &'a [Json], action_id: &str) -> Option<&'a Json> {
    let actor = selection.get("actor")?.as_str()?;
    let spell = selection.get("spell")?.as_str()?;
    let slot = selection.get("slot")?.as_str()?;
    let entity = entities.iter().find(|item| item["id"] == actor)?;
    let choice = entity.get("castable_spells")?.as_array()?.iter().find(|item| item["spell"] == spell)?;
    if choice.get("targeting").is_some_and(|aim| aim["action"] != action_id) {
        return None;
    }
    choice["slots"].as_array()?.iter().any(|item| item == slot).then_some(choice)
}

/// The spells an actor can cast from a map's resolved source.
pub(crate) fn cast_choices(source: &Json, actor: &str) -> Json {
    project_castable_spells(&source["castable_spells"], Some(&actor.into()))
}

/// A package's `castable_spells` declaration for one actor (`{"actors": {actor_ref: [choice]}}`),
/// each choice `{spell, label, slots}`: a non-empty spell id, a label and at least one slot, all
/// text of at most 256 bytes. Its optional `targeting` names the cast's action, and either the
/// number of targets for each slot (`limits`) or an area's `shape` and `size`, with `sizes` for
/// each slot when the area grows with it. A malformed choice is left out; an actor without a list has none.
fn project_castable_spells(value: &Json, actor_ref: Option<&Json>) -> Json {
    let text = |item: Option<&Json>| matches!(item, Some(Json::String(text)) if !text.is_empty() && text.len() <= MAX_LABEL_BYTES);
    let choices = match (value.get("actors").and_then(Json::as_object), actor_ref.and_then(Json::as_str)) {
        (Some(actors), Some(reference)) => actors.get(reference),
        _ => None,
    };
    let Some(Json::Array(choices)) = choices else { return Json::Array(Vec::new()) };
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in choices {
        let Some(choice) = item.as_object() else { continue };
        let Some(Json::Array(slots)) = choice.get("slots") else { continue };
        if let Some(aim) = choice.get("targeting") {
            if !text(aim.get("action"))
                || aim.as_object().is_none_or(|fields| {
                    fields
                        .keys()
                        .any(|key| !matches!(key.as_str(), "action" | "shape" | "size" | "sizes" | "limits"))
                })
                || aim.get("limits").is_some_and(|limits| {
                    slots.iter().any(|slot| {
                        !limits
                            .get(slot.as_str().unwrap_or_default())
                            .and_then(Json::as_u64)
                            .is_some_and(|v| v > 0)
                    })
                })
                || aim.get("sizes").is_some_and(|sizes| {
                    aim.get("shape").is_none()
                        || slots.iter().any(|slot| {
                            !sizes
                                .get(slot.as_str().unwrap_or_default())
                                .and_then(Json::as_f64)
                                .is_some_and(|size| size > 0.0)
                        })
                })
                || aim.get("shape").is_some_and(|shape| {
                    !text(Some(shape))
                        || !aim.get("size").and_then(Json::as_f64).is_some_and(|size| size > 0.0)
                })
            {
                continue;
            }
        }
        if choice.len() != 3 + usize::from(choice.contains_key("targeting"))
            || !text(choice.get("spell"))
            || !text(choice.get("label"))
            || slots.is_empty()
            || !slots.iter().all(|slot| text(Some(slot)))
            || !seen.insert(choice["spell"].as_str().expect("checked text").to_owned())
        {
            continue;
        }
        result.push(item.clone());
    }
    Json::Array(result)
}

/// A bounded route recomputed from raw intent against the complete owner scene.
fn owner_path(
    authoritative_scene: &Json,
    actor_id: Option<&Json>,
    destination: Option<&Json>,
) -> Result<Json, TacticalGridError> {
    let Some(Json::String(actor_id)) = actor_id else {
        return Err(TacticalGridError::invalid("Tactical path actor is invalid"));
    };
    // Key, type and value errors become the refusal.
    let resolved = |error: SpatialError| match error {
        SpatialError::Validation(_) => {
            TacticalGridError::invalid("Tactical owner path could not be resolved")
        }
        SpatialError::Uncaught { error_type: "KeyError" | "TypeError" | "ValueError", .. } => {
            TacticalGridError::invalid("Tactical owner path could not be resolved")
        }
        other => TacticalGridError::Uncaught(other),
    };
    let scene = admit_spatial_scene(authoritative_scene).map_err(resolved)?;
    let payload = scene.payload();
    let actor = payload["entities"]
        .as_array()
        .expect("admitted entities")
        .iter()
        .find(|item| item["id"] == *actor_id);
    let cell = coordinate(destination, 2, true);
    let (Some(actor), Some(cell)) = (actor, cell) else {
        return Err(TacticalGridError::invalid("Tactical path endpoints are invalid"));
    };
    let map = &payload["map"];
    let (lower, _, cell_size) = map_bounds(map);
    let position = actor["position"].as_array().expect("an admitted position");
    let start: Vec<Json> = (0..2)
        .map(|index| Json::from(((float(&position[index]) - lower[index]) / cell_size).floor() as i64))
        .collect();
    let maximum: i64 = cell_counts(map).iter().product();
    let query = serde_json::json!({
        "kind": "path", "map_id": scene.map_id, "start": start, "goal": cell,
        "allow_diagonal": true, "corner_policy": "forbid_cutting", "include_entities": true,
        "moving_entity_id": actor_id, "max_steps": maximum,
    });
    let result = SpatialEngine::new(authoritative_scene)
        .and_then(|mut engine| engine.query(&query, None))
        .map_err(resolved)?
        .as_payload();
    if result["found"] != Json::Bool(true) {
        return Err(TacticalGridError::invalid("Tactical owner path is unavailable"));
    }
    Ok(result["cells"].clone())
}

/// Raw renderer intent bound to the action's parameters, with a derived path recomputed under owner
/// authority. No scene is `None` or `Some(Json::Null)`.
pub fn resolve_tactical_action_parameters(
    action: &JsonMap,
    selection: &Json,
    projection: &JsonMap,
    authoritative_scene: Option<&Json>,
) -> Result<JsonMap, TacticalGridError> {
    let authoritative_scene = authoritative_scene.filter(|scene| !scene.is_null());
    let (Some(Json::Object(bindings)), Some(Json::Object(fixed))) =
        (action.get("bindings"), action.get("params"))
    else {
        return Err(TacticalGridError::invalid("Tactical action declaration is invalid"));
    };
    let (Some(Json::String(action_id)), Json::Object(selection)) = (action.get("id"), selection) else {
        return Err(TacticalGridError::invalid("Tactical selection is invalid"));
    };
    if !same_value(
        selection.get("map_revision").unwrap_or(&Json::Null),
        projection.get("map_revision").unwrap_or(&Json::Null),
    ) {
        return Err(TacticalGridError::invalid("Tactical selection is stale"));
    }
    let declared = bindings.values().all(|source| source.as_str().is_some_and(binding_source));
    let mut expected: HashSet<&str> =
        bindings.values().filter_map(Json::as_str).filter(|source| *source != "path").collect();
    expected.insert("map_revision");
    let selected_keys: HashSet<&str> = selection.keys().map(String::as_str).collect();
    if !declared || selected_keys != expected {
        return Err(TacticalGridError::invalid("Tactical selection contains undeclared input"));
    }
    let mut parameters = fixed.clone();
    if bindings.keys().any(|key| parameters.contains_key(key)) {
        return Err(TacticalGridError::invalid("Tactical action binds a fixed parameter"));
    }
    let entities = projection.get("entities").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
    let choice = cast_choice(selection, entities, action_id);
    for (parameter, source) in bindings {
        let Json::String(source) = source else {
            return Err(TacticalGridError::invalid("Tactical selection binding is invalid"));
        };
        let mut selected = match (source.as_str(), authoritative_scene) {
            ("path", Some(scene)) => {
                Some(owner_path(scene, selection.get("actor"), selection.get("destination"))?)
            }
            ("path", None) => return Err(TacticalGridError::invalid("Tactical owner path is unavailable")),
            _ => selection.get(source).cloned(),
        };
        if source == "targets" {
            let limit = choice
                .and_then(|choice| choice["targeting"]["limits"].get(selection.get("slot")?.as_str()?))
                .and_then(Json::as_u64)
                .unwrap_or(0);
            let ids = selected
                .as_ref()
                .and_then(Json::as_array)
                .filter(|ids| !ids.is_empty() && ids.len() as u64 <= limit)
                .ok_or_else(|| TacticalGridError::invalid("Choose the allowed number of recipients"))?;
            let mut recipients = Vec::new();
            for id in ids {
                let Some(entity) = entities.iter().find(|e| e.get("id") == Some(id)) else {
                    return Err(TacticalGridError::invalid("Choose a visible recipient"));
                };
                let reference = if let Some(reference) = action.get("target_reference") {
                    if Some(reference) != projection.get("actor_reference") {
                        return Err(TacticalGridError::invalid("Coordinate actor reference is unavailable"));
                    }
                    &entity["actor_ref"]
                } else {
                    id
                };
                if reference.as_str().is_none_or(str::is_empty) || recipients.contains(reference) {
                    return Err(TacticalGridError::invalid("Choose distinct, unambiguous recipients"));
                }
                recipients.push(reference.clone());
            }
            parameters.insert(parameter.clone(), Json::Array(recipients));
            continue;
        }
        let valid = if CAST_CHOICE_SELECTIONS.contains(&source.as_str()) {
            choice.is_some()
        } else {
            selection_value_valid(source, selected.as_ref(), projection, action_id)
        };
        if !valid {
            return Err(TacticalGridError::invalid(format!("Tactical {source} selection is invalid")));
        }
        let reference = action.get(if source == "actor" { "actor_reference" } else { "target_reference" });
        if matches!(source.as_str(), "actor" | "target")
            && reference.is_some_and(|reference| !reference.is_null())
        {
            if reference != projection.get("actor_reference").or(Some(&Json::Null)) {
                return Err(TacticalGridError::invalid("Coordinate actor reference is unavailable"));
            }
            let id = selected.as_ref().expect("a valid entity selection");
            let entity = entities.iter().find(|item| &item["id"] == id).expect("a valid entity selection");
            selected = entity.get("actor_ref").cloned();
            if !matches!(&selected, Some(Json::String(reference)) if !reference.is_empty()) {
                return Err(TacticalGridError::invalid("Coordinate actor reference is invalid or ambiguous"));
            }
        }
        parameters.insert(parameter.clone(), selected.expect("a valid selection"));
    }
    Ok(parameters)
}
