//! Player actions above the store. The owner marker checks the store needs are
//! `sylvia_domain::player_actions`; this module has the Ruleset's direct-control policy.

use serde_json::json;
use sylvia_base::text::strip;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::json_read::same_value;

/// Whether the player confirms a direct action before it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confirmation {
    None,
    Required,
}

impl Confirmation {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "required" => Some(Self::Required),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Required => "required",
        }
    }
}

/// When a direct action asks for its GM response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResponsePolicy {
    OnRequest,
    Automatic,
}

impl ResponsePolicy {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "on_request" => Some(Self::OnRequest),
            "automatic" => Some(Self::Automatic),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnRequest => "on_request",
            Self::Automatic => "automatic",
        }
    }
}

/// What a control's spatial query asks its scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialOperation {
    Path,
    Ray,
    Exposure,
    Area,
    CrossedZones,
}

impl SpatialOperation {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "path" => Some(Self::Path),
            "ray" => Some(Self::Ray),
            "exposure" => Some(Self::Exposure),
            "area" => Some(Self::Area),
            "crossed_zones" => Some(Self::CrossedZones),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Path => "path",
            Self::Ray => "ray",
            Self::Exposure => "exposure",
            Self::Area => "area",
            Self::CrossedZones => "crossed_zones",
        }
    }
}

/// A condition the action must meet; when it does not, the player sees `reason`.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlCheck {
    pub condition: String,
    pub reason: String,
}

/// A spatial query on `scene` whose result the control binds as `store_as`.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlQuery {
    pub store_as: String,
    pub scene: String,
    pub operation: SpatialOperation,
    pub query: JsonMap,
}

/// A local scalar: `field` is the expression `value` when `condition` holds (always, when there
/// is none), and null otherwise.
#[derive(Debug, Clone, PartialEq)]
pub struct ControlCalculation {
    pub field: String,
    pub value: String,
    pub condition: Option<String>,
}

/// A line the player reads before using the control, when `when` holds. With `per` it is worked out
/// for each value of that input. It never turns the control off.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlCaution {
    pub per: Option<String>,
    pub when: String,
    /// The words, written like a precondition's `error`.
    pub text: String,
}

/// When using the control helps its target: `when` reads the ruleset's definitions and, with `per`,
/// that input's value.
#[derive(Debug, Clone, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ControlHelps {
    pub per: Option<String>,
    pub when: String,
}

/// The route a preflight owner chooses, drawn on `scene` with the preflight scalar `cost`.
#[derive(Debug, Clone, PartialEq)]
pub struct PreflightPath {
    pub scene: String,
    pub route: String,
    pub cost: String,
}

/// `PlayerControls`: the Ruleset policy for confirming one direct action and requesting its GM
/// response. `available` is false when the declaration is malformed.
#[derive(Debug, Clone, PartialEq)]
pub struct PlayerControls {
    pub confirmation: Confirmation,
    pub response: ResponsePolicy,
    pub preview: Option<JsonMap>,
    pub actor_parameter: Option<String>,
    pub checks: Vec<ControlCheck>,
    pub queries: Vec<ControlQuery>,
    pub calculations: Vec<ControlCalculation>,
    pub cautions: Vec<ControlCaution>,
    pub helps: Option<ControlHelps>,
    /// The queries a map preview draws, by operation, in declaration order.
    pub map_preview: Option<Vec<(SpatialOperation, String)>>,
    pub available: bool,
    pub preflight: Vec<String>,
    pub preflight_path: Option<PreflightPath>,
}

impl Default for PlayerControls {
    fn default() -> Self {
        Self {
            confirmation: Confirmation::None,
            response: ResponsePolicy::OnRequest,
            preview: None,
            actor_parameter: None,
            checks: Vec::new(),
            queries: Vec::new(),
            calculations: Vec::new(),
            cautions: Vec::new(),
            helps: None,
            map_preview: None,
            available: true,
            preflight: Vec::new(),
            preflight_path: None,
        }
    }
}

impl PlayerControls {
    fn unavailable() -> Self {
        Self { available: false, ..Self::default() }
    }

    /// Whether the action declares something of its own to show before it is confirmed: a card, a
    /// map preview or a preflight's route.
    pub const fn has_own_preview(&self) -> bool {
        self.map_preview.is_some() || self.preview.is_some() || self.preflight_path.is_some()
    }

    /// The policy as JSON, each declaration in the shape it was declared in.
    pub fn to_json(&self) -> Json {
        let checks: Vec<Json> = self
            .checks
            .iter()
            .map(|check| json!({"condition": check.condition, "reason": check.reason}))
            .collect();
        let queries: Vec<Json> = self
            .queries
            .iter()
            .map(|query| {
                json!({"store_as": query.store_as, "spatial_query": {
                    "scene": query.scene, "operation": query.operation.as_str(), "query": query.query}})
            })
            .collect();
        let calculations: Vec<Json> = self
            .calculations
            .iter()
            .map(|calculation| {
                let mut declared = json!({"set": {"field": calculation.field, "value": calculation.value}});
                if let Some(condition) = &calculation.condition {
                    declared["condition"] = condition.as_str().into();
                }
                declared
            })
            .collect();
        let map_preview = self.map_preview.as_ref().map(|drawn| {
            drawn
                .iter()
                .map(|(operation, name)| (operation.as_str().to_owned(), Json::from(name.as_str())))
                .collect::<JsonMap>()
        });
        json!({
            "confirmation": self.confirmation.as_str(), "response": self.response.as_str(),
            "preview": self.preview, "actor_parameter": self.actor_parameter, "checks": checks,
            "queries": queries, "calculations": calculations, "map_preview": map_preview,
            "available": self.available, "preflight": self.preflight,
            "preflight_path": self.preflight_path.as_ref().map(|path| {
                json!({"scene": path.scene, "route": path.route, "cost": path.cost})
            }),
        })
    }
}

fn keys_are(object: &JsonMap, keys: &[&str]) -> bool {
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn local_name(name: &str) -> bool {
    let mut chars = name.chars();
    chars.next() == Some('_')
        && chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && name.chars().count() <= 65
        && name.chars().skip(2).all(ident_char)
}

fn preflight_name(name: &str) -> bool {
    name.chars().next().is_some_and(ident_start)
        && name.chars().count() <= 128
        && name.chars().all(ident_char)
}

fn preflight_scene(scene: &str) -> bool {
    let Some(rest) = scene.strip_prefix("state.") else {
        return false;
    };
    rest.chars().next().is_some_and(ident_start)
        && rest.chars().count() <= 128
        && rest.chars().all(|c| ident_char(c) || c == '.')
}

/// `len(text)` in code points.
fn chars(text: &str) -> usize {
    text.chars().count()
}

fn valid_control_queries(queries: &Json, calculations: &Json) -> bool {
    let (Json::Array(queries), Json::Array(calculations)) = (queries, calculations) else {
        return false;
    };
    if queries.len() > 8 || calculations.len() > 24 {
        return false;
    }
    let mut names: Vec<&str> = Vec::new();
    for item in queries {
        let Json::Object(item) = item else { return false };
        if !keys_are(item, &["spatial_query", "store_as"]) {
            return false;
        }
        let (Json::String(name), Json::Object(body)) = (&item["store_as"], &item["spatial_query"]) else {
            return false;
        };
        if !local_name(name)
            || names.contains(&name.as_str())
            || !keys_are(body, &["scene", "operation", "query"])
        {
            return false;
        }
        let scene_ok = matches!(&body["scene"], Json::String(scene) if scene.starts_with("state."));
        let operation_ok = matches!(&body["operation"], Json::String(op)
            if matches!(op.as_str(), "path" | "ray" | "exposure" | "area" | "crossed_zones"));
        let query_ok = matches!(&body["query"], Json::Object(query) if !query.contains_key("kind"));
        if !(scene_ok && operation_ok && query_ok) {
            return false;
        }
        names.push(name);
    }
    for item in calculations {
        let Json::Object(item) = item else { return false };
        if !item.contains_key("set") || item.keys().any(|key| key != "set" && key != "condition") {
            return false;
        }
        let Json::Object(body) = &item["set"] else { return false };
        if !keys_are(body, &["field", "value"]) {
            return false;
        }
        let condition = item.get("condition").cloned().unwrap_or_else(|| Json::String("true".into()));
        let (Json::String(name), Json::String(expression), Json::String(condition)) =
            (&body["field"], &body["value"], &condition)
        else {
            return false;
        };
        if !local_name(name)
            || names.contains(&name.as_str())
            || !(1..=500).contains(&chars(expression))
            || !(1..=500).contains(&chars(condition))
        {
            return false;
        }
        names.push(name);
    }
    true
}

/// The most lines a tool may declare for before it is used.
pub(crate) const MAX_CAUTIONS: usize = 8;

/// The declared lines that can be read; the ruleset check reports the others, which cost the player
/// nothing but the line.
fn cautions(declared: Option<&Json>) -> Vec<ControlCaution> {
    let listed = declared.and_then(Json::as_array).into_iter().flatten().take(MAX_CAUTIONS);
    listed.filter_map(|item| serde_json::from_value(item.clone()).ok()).collect()
}

/// A tool's player controls with what its `player_notes` add. The notes stand beside `player_controls`,
/// not in it: Sylvia up to 0.4.2 takes a tool with a control key it doesn't know off the panels, and
/// passes over a metadata key it doesn't know.
pub(crate) fn controls_and_notes(controls: Option<&Json>, notes: Option<&Json>) -> PlayerControls {
    let noted = |name: &str| notes.and_then(|notes| notes.get(name));
    PlayerControls {
        cautions: cautions(noted("cautions")),
        // The ruleset check reports one that can't be read; the target then keeps its ordinary mark.
        helps: noted("helps").and_then(|helps| serde_json::from_value(helps.clone()).ok()),
        ..parse_player_controls(controls)
    }
}

/// Disable malformed direct controls without withdrawing the underlying chat mechanic. `None`
/// stands for an absent declaration.
pub fn parse_player_controls(value: Option<&Json>) -> PlayerControls {
    let value = match value {
        None | Some(Json::Null) => return PlayerControls::default(),
        Some(Json::Object(value)) => value,
        Some(_) => return PlayerControls::unavailable(),
    };
    const ALLOWED: [&str; 10] = [
        "confirmation",
        "response",
        "preview",
        "actor_parameter",
        "checks",
        "queries",
        "calculations",
        "map_preview",
        "preflight",
        "preflight_path",
    ];
    if value.keys().any(|key| !ALLOWED.contains(&key.as_str())) {
        return PlayerControls::unavailable();
    }
    let field = |name: &str| value.get(name).filter(|item| !item.is_null());
    let empty = Json::Array(Vec::new());
    let confirmation = value.get("confirmation").cloned().unwrap_or_else(|| Json::String("none".into()));
    let response = value.get("response").cloned().unwrap_or_else(|| Json::String("on_request".into()));
    let checks = value.get("checks").unwrap_or(&empty);
    let queries = value.get("queries").unwrap_or(&empty);
    let calculations = value.get("calculations").unwrap_or(&empty);
    if !valid_control_queries(queries, calculations) {
        return PlayerControls::unavailable();
    }
    let map_preview = field("map_preview");
    let preflight = value.get("preflight").unwrap_or(&empty);
    let preflight_path = field("preflight_path");
    let Json::Array(preflight) = preflight else {
        return PlayerControls::unavailable();
    };
    if preflight.len() > 4
        || preflight.iter().any(|name| !matches!(name, Json::String(name) if preflight_name(name)))
    {
        return PlayerControls::unavailable();
    }
    if let Some(path) = preflight_path {
        let valid = !preflight.is_empty()
            && matches!(path, Json::Object(path)
                if keys_are(path, &["scene", "route", "cost"])
                && matches!(&path["scene"], Json::String(scene) if preflight_scene(scene))
                && ["route", "cost"].iter().all(|key| matches!(&path[*key], Json::String(name) if local_name(name))))
            && map_preview.is_none();
        if !valid {
            return PlayerControls::unavailable();
        }
    }
    let queries = queries.as_array().expect("checked above");
    if let Some(map_preview) = map_preview {
        let kind_of = |name: &str| {
            queries
                .iter()
                .rev()
                .find(|item| item["store_as"] == name)
                .map(|item| &item["spatial_query"]["operation"])
        };
        let valid = matches!(map_preview, Json::Object(map) if !map.is_empty()
            && map.keys().all(|key| matches!(key.as_str(), "path" | "ray" | "exposure" | "crossed_zones"))
            && map.iter().all(|(kind, name)| matches!(name, Json::String(name)
                if kind_of(name).is_some_and(|op| op == kind))));
        if !valid {
            return PlayerControls::unavailable();
        }
    }
    let Json::Array(checks) = checks else {
        return PlayerControls::unavailable();
    };
    let check_ok = |check: &Json| {
        matches!(check, Json::Object(check) if keys_are(check, &["condition", "reason"])
            && matches!(&check["condition"], Json::String(text) if !strip(text).is_empty() && chars(text) <= 4096)
            && matches!(&check["reason"], Json::String(text) if !strip(text).is_empty() && chars(text) <= 256))
    };
    if checks.len() > 32 || !checks.iter().all(check_ok) {
        return PlayerControls::unavailable();
    }
    let preview = field("preview");
    let actor_parameter = field("actor_parameter");
    let (Json::String(confirmation), Json::String(response)) = (&confirmation, &response) else {
        return PlayerControls::unavailable();
    };
    let (Some(confirmation), Some(response)) =
        (Confirmation::parse(confirmation), ResponsePolicy::parse(response))
    else {
        return PlayerControls::unavailable();
    };
    if preview.is_some_and(|preview| !preview.is_object())
        || actor_parameter
            .is_some_and(|name| !matches!(name, Json::String(name) if !name.is_empty() && chars(name) <= 128))
    {
        return PlayerControls::unavailable();
    }
    // Every shape below was checked above.
    let text = |value: &Json| value.as_str().unwrap_or_default().to_owned();
    PlayerControls {
        confirmation,
        response,
        preview: preview.and_then(Json::as_object).cloned(),
        actor_parameter: actor_parameter.and_then(Json::as_str).map(str::to_owned),
        checks: checks
            .iter()
            .map(|check| ControlCheck {
                condition: text(&check["condition"]),
                reason: text(&check["reason"]),
            })
            .collect(),
        queries: queries
            .iter()
            .map(|item| {
                let body = &item["spatial_query"];
                ControlQuery {
                    store_as: text(&item["store_as"]),
                    scene: text(&body["scene"]),
                    operation: body["operation"]
                        .as_str()
                        .and_then(SpatialOperation::parse)
                        .expect("a checked operation"),
                    query: body["query"].as_object().cloned().unwrap_or_default(),
                }
            })
            .collect(),
        calculations: calculations
            .as_array()
            .expect("checked above")
            .iter()
            .map(|item| ControlCalculation {
                field: text(&item["set"]["field"]),
                value: text(&item["set"]["value"]),
                condition: item.get("condition").and_then(Json::as_str).map(str::to_owned),
            })
            .collect(),
        cautions: Vec::new(),
        helps: None,
        map_preview: map_preview.and_then(Json::as_object).map(|drawn| {
            drawn
                .iter()
                .map(|(kind, name)| (SpatialOperation::parse(kind).expect("a checked operation"), text(name)))
                .collect()
        }),
        available: true,
        preflight: preflight.iter().filter_map(Json::as_str).map(str::to_owned).collect(),
        preflight_path: preflight_path.map(|path| PreflightPath {
            scene: text(&path["scene"]),
            route: text(&path["route"]),
            cost: text(&path["cost"]),
        }),
    }
}

/// Each action's saved owner marker origin, by action, the last marker of an action winning as a
/// later dict entry does.
pub fn player_action_origins(
    snapshot: &sylvia_domain::authority::CampaignSnapshot,
) -> Vec<(String, JsonMap)> {
    let mut origins: Vec<(String, JsonMap)> = Vec::new();
    for record in &snapshot.consequences {
        let marker = record.payload.get("kind")
            == Some(&Json::from(sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN));
        if let (true, Some(Json::Object(origin))) = (marker, record.payload.get("origin")) {
            match origins.iter_mut().find(|(action_id, _)| *action_id == record.action_id) {
                Some(entry) => entry.1 = origin.clone(),
                None => origins.push((record.action_id.clone(), origin.clone())),
            }
        }
    }
    origins
}

/// Every action with a saved origin, in snapshot order, as its saved outcome (its result without
/// `spatial_evidence`).
pub fn player_action_records(snapshot: &sylvia_domain::authority::CampaignSnapshot) -> Vec<JsonMap> {
    let origins = player_action_origins(snapshot);
    snapshot
        .actions
        .iter()
        .filter_map(|action| {
            let (_, origin) = origins.iter().find(|(action_id, _)| *action_id == action.action_id)?;
            let mut record = JsonMap::new();
            record.insert("action_id".into(), action.action_id.as_str().into());
            record.insert("turn_id".into(), action.turn_id.as_str().into());
            record.insert("revision".into(), action.resulting_revision.into());
            record.insert("status".into(), action.status.as_str().into());
            record.insert("origin".into(), Json::Object(origin.clone()));
            record.insert("package_id".into(), action.package_id.as_str().into());
            record.insert("tool_name".into(), action.tool_name.as_str().into());
            record.insert("parameters".into(), Json::Object(action.parameters.clone()));
            let result: JsonMap = action
                .result
                .iter()
                .filter(|(key, _)| *key != "spatial_evidence")
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            record.insert("result".into(), Json::Object(result));
            Some(record)
        })
        .collect()
}

/// Every requested item equals the stored origin's, compared by value (`1 == 1.0 == true`); a
/// missing stored item is `None`, so it matches only a `None` request.
pub fn player_action_request_matches(stored: Option<&JsonMap>, request: &JsonMap) -> bool {
    stored.is_some_and(|stored| {
        request.iter().all(|(key, value)| same_value(stored.get(key).unwrap_or(&Json::Null), value))
    })
}

// ── The owner's player-control checks and parameter bindings ───────────────────────────────

use sylvia_domain::error::{DomainError, DomainResult};
use sylvia_domain::value_ops::py_type_name;

/// `TypeError: unhashable type` for a list or object `value`. The owner's action declarations,
/// control scope and state are read-only, so the type is `FrozenJsonDict` or `FrozenJsonList`
/// (a literal surface source is plain, so it is `dict` or `list` there; `differences.md`).
fn hashable(value: &Json) -> DomainResult<()> {
    match value {
        Json::Object(_) => Err(DomainError::type_error("unhashable type: 'FrozenJsonDict'")),
        Json::Array(_) => Err(DomainError::type_error("unhashable type: 'FrozenJsonList'")),
        _ => Ok(()),
    }
}

/// A list, or text (whose characters are never mappings).
fn sequence_items(value: Option<&Json>) -> Option<&[Json]> {
    match value {
        Some(Json::Array(items)) => Some(items),
        Some(Json::String(_)) => Some(&[]),
        _ => None,
    }
}

/// `{item.get("id") for item in participants if isinstance(item, Mapping)}`, as the text ids a
/// text identity can match.
fn participant_ids(participants: &[Json]) -> DomainResult<std::collections::HashSet<&str>> {
    let mut ids = std::collections::HashSet::new();
    for item in participants.iter().filter_map(Json::as_object) {
        if let Some(id) = item.get("id") {
            hashable(id)?;
            if let Json::String(id) = id {
                ids.insert(id.as_str());
            }
        }
    }
    Ok(ids)
}

/// `value["id"]` on one item of a scope's frozen `actors` (a `FrozenJsonList` is a tuple).
fn subscript_id(value: &Json) -> DomainResult<&Json> {
    match value {
        Json::Object(map) => map.get("id").ok_or_else(|| DomainError::uncaught("KeyError", "'id'")),
        Json::String(_) => Err(DomainError::type_error("string indices must be integers, not 'str'")),
        Json::Array(_) => Err(DomainError::type_error("tuple indices must be integers or slices, not str")),
        other => {
            Err(DomainError::type_error(format!("'{}' object is not subscriptable", py_type_name(other))))
        }
    }
}

/// Direct actor selection stays inside the Ruleset's current player decision scope
/// (`project_player_control_scope`).
pub fn validate_player_control(
    scope: Option<&JsonMap>,
    parameters: &JsonMap,
    actor_parameter: Option<&str>,
) -> DomainResult<()> {
    let Some(scope) = scope else { return Ok(()) };
    if scope.get("available") != Some(&Json::Bool(true)) {
        return Err(DomainError::command_rejected("The Ruleset currently requires a GM decision"));
    }
    let Some(actor_parameter) = actor_parameter else { return Ok(()) };
    let mut allowed = std::collections::HashSet::new();
    let mut add = |actor: &Json| -> DomainResult<()> {
        let id = subscript_id(actor)?;
        hashable(id)?;
        if let Json::String(id) = id {
            allowed.insert(id.clone());
        }
        Ok(())
    };
    match scope.get("actors") {
        None => return Err(DomainError::uncaught("KeyError", "'actors'")),
        Some(Json::Array(items)) => items.iter().try_for_each(&mut add)?,
        // Iterating text or a mapping gives text, which `["id"]` refuses.
        Some(Json::String(text)) if !text.is_empty() => add(&Json::String(String::new()))?,
        Some(Json::Object(map)) if !map.is_empty() => add(&Json::String(String::new()))?,
        Some(Json::String(_) | Json::Object(_)) => {}
        Some(other) => {
            return Err(DomainError::type_error(format!("'{}' object is not iterable", py_type_name(other))))
        }
    }
    match parameters.get(actor_parameter) {
        Some(Json::String(actor_id)) if allowed.contains(actor_id) => Ok(()),
        _ => Err(DomainError::command_rejected("This actor is not currently controlled by the player")),
    }
}

/// The chosen visible party member bound to the Ruleset's declared actor parameter, and every
/// visible party member bound to a `party` parameter. `allow_entity_ids` marks a Character panel
/// (`unit_list`): it may also choose a projected entity, and it may give the chosen character to
/// several parameters (a tool that reads both the character and its state), as an inventory
/// action may. A party panel binds the chosen member to one parameter.
pub fn resolve_party_action_parameters(
    action: &JsonMap,
    selection: &Json,
    data: &Json,
    allow_entity_ids: bool,
) -> DomainResult<JsonMap> {
    let invalid = || DomainError::command_rejected("Party action selection is invalid");
    let (Some(Json::Object(bindings)), Some(Json::Object(fixed))) =
        (action.get("bindings"), action.get("params"))
    else {
        return Err(invalid());
    };
    bindings.values().try_for_each(hashable)?;
    let party_bound = bindings.values().filter(|value| *value == "party").count();
    let actor_bound = bindings.len() - party_bound;
    if bindings.is_empty()
        || (actor_bound > 1 && !allow_entity_ids)
        || bindings.values().any(|value| value != "actor" && value != "party")
    {
        return Err(invalid());
    }
    let Some(selection) =
        selection.as_object().filter(|selection| selection.len() == 1 && selection.contains_key("actor"))
    else {
        return Err(invalid());
    };
    let Some(participants) = sequence_items(data.get("participants")) else { return Err(invalid()) };
    let mut visible = participant_ids(participants)?;
    // In the panel's own order, each once.
    let mut party: Vec<Json> = Vec::new();
    for id in participants.iter().filter_map(|item| item.get("id")).filter_map(Json::as_str) {
        if !party.iter().any(|known| known == id) {
            party.push(Json::from(id));
        }
    }
    if allow_entity_ids {
        if let Some(Json::Object(entities)) = data.get("entities") {
            visible.extend(entities.keys().map(String::as_str));
        }
    }
    let actor_id = match &selection["actor"] {
        Json::String(id) if visible.contains(id.as_str()) => id,
        _ => return Err(DomainError::command_rejected("The selected party member is unavailable")),
    };
    let mut parameters = fixed.clone();
    for (key, source) in bindings {
        let value =
            if source == "party" { Json::Array(party.clone()) } else { Json::String(actor_id.clone()) };
        parameters.insert(key.clone(), value);
    }
    Ok(parameters)
}

/// The UI provenance saved in the same transaction as the real mechanics result.
pub fn retain_player_action_origin(
    mut outcome: sylvia_domain::authority::MechanicOutcome,
    origin: Option<&JsonMap>,
) -> sylvia_domain::authority::MechanicOutcome {
    if let Some(origin) = origin {
        let mut marker = JsonMap::new();
        marker.insert("kind".into(), Json::from(sylvia_domain::player_actions::PLAYER_ACTION_ORIGIN));
        marker.insert("origin".into(), Json::Object(origin.clone()));
        outcome.consequences.push(marker);
    }
    outcome
}

/// An owned visible actor and bounded form data bound to a declared inventory operation.
pub fn resolve_inventory_action_parameters(
    action: &JsonMap,
    selection: &Json,
    data: &Json,
) -> DomainResult<JsonMap> {
    let invalid = || DomainError::command_rejected("Inventory action selection is invalid");
    let (Some(Json::Object(bindings)), Some(Json::Object(fixed))) =
        (action.get("bindings"), action.get("params"))
    else {
        return Err(invalid());
    };
    let Some(selection) = selection.as_object() else { return Err(invalid()) };
    let Some(participants) = sequence_items(data.get("participants")) else { return Err(invalid()) };
    bindings.values().try_for_each(hashable)?;
    let declared =
        bindings.values().all(|source| matches!(source.as_str(), Some("actor" | "declared_action")));
    let sources: std::collections::HashSet<&str> = bindings.values().filter_map(Json::as_str).collect();
    let selected: std::collections::HashSet<&str> = selection.keys().map(String::as_str).collect();
    if !declared || selected != sources || !selection.contains_key("actor") {
        return Err(invalid());
    }
    // `not isinstance(actor, str) or actor not in {...}`: the ids are read only for text.
    let available = match &selection["actor"] {
        Json::String(actor) => participant_ids(participants)?.contains(actor.as_str()),
        _ => false,
    };
    if !available {
        return Err(DomainError::command_rejected("The selected inventory owner is unavailable"));
    }
    let mut parameters = fixed.clone();
    for (parameter, source) in bindings {
        let source = source.as_str().expect("every binding source is checked as text");
        parameters.insert(parameter.clone(), selection[source].clone());
    }
    Ok(parameters)
}

#[cfg(test)]
mod tests {
    use super::parse_player_controls;
    use serde_json::json;

    /// An action that only checks its rules first has nothing to draw, so the button's own line
    /// on the map stays.
    #[test]
    fn a_preflight_alone_is_no_preview_of_its_own() {
        for (declared, own) in [
            (json!({}), false),
            (json!({"preflight": ["check_reach"]}), false),
            (json!({"preflight": ["check_reach"], "preview": {"title": "Reach"}}), true),
            (
                json!({"preflight": ["check_reach"],
                       "preflight_path": {"scene": "state.deck", "route": "_route", "cost": "_cost"}}),
                true,
            ),
        ] {
            let controls = parse_player_controls(Some(&declared));
            assert!(controls.available, "{declared}");
            assert_eq!(controls.has_own_preview(), own, "{declared}");
        }
    }
}
