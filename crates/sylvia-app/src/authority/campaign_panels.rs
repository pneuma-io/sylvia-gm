//! The package-declared panels of a campaign, projected from canonical campaign records only, with
//! each panel action's current availability, the pending player response, the inventory panel, the
//! Ruleset's starting layout and the shot effects after a revision.
//!
//! Each surface goes through the projection its renderer declares (piece table, tactical grid,
//! coordinate map and network graph), and a surface whose saved data cannot be shown is kept with
//! its unavailable reason, or dropped.

use super::actions::ActionError;
use super::content_reads::{catalog_on, decision_scope_declaration, CatalogTool};
use crate::common::rejected;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    owned_payload, ActionStatus, CampaignState, LifecycleState, PackageLock, PackageRole, WriterRole,
};
use sylvia_domain::json_read::is_set;
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_library::{Renderer, SurfaceDeclaration};
use sylvia_domain::panel_layout::{parse_panel_layout, PANEL_LAYOUT_BYTE_LIMIT, PANEL_LAYOUT_PATH};
use sylvia_domain::player_actions::{ControlKind, PLAYER_ACTION_ORIGIN};
use sylvia_domain::DomainError;
use sylvia_store::snapshots::DisplayQuery;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

fn key_error(key: &str) -> ActionError {
    DomainError::uncaught("KeyError", format!("'{key}'")).into()
}

/// Keep legacy installed packages from projecting private Plan data.
fn player_safe_source(source: Option<&Json>) -> bool {
    let Some(Json::Object(source)) = source else { return false };
    match source.get("kind").and_then(Json::as_str) {
        Some("campaign_plan") => false,
        Some("keyed_values") => match source.get("entries") {
            Some(Json::Array(entries)) => entries.iter().all(|entry| {
                matches!(entry, Json::Object(entry)
                    if player_safe_source(entry.get("key")) && player_safe_source(entry.get("value")))
            }),
            _ => false,
        },
        Some("object") => match source.get("fields") {
            Some(Json::Object(fields)) => fields.values().all(|child| player_safe_source(Some(child))),
            _ => false,
        },
        Some(kind) => matches!(kind, "state" | "participants" | "literal"),
        None => false,
    }
}

/// `{**surface_spec, key: value}`: `surface` with `key` set, keeping its place when present.
fn with(surface: &JsonMap, key: &str, value: Json) -> JsonMap {
    let mut copy = surface.clone();
    copy.insert(key.to_owned(), value);
    copy
}

/// A surface whose saved data cannot be shown: the surface (without `source` when `drop_source`),
/// its unavailable reason as its data, and no actions.
fn unavailable(surface: &JsonMap, reason: &str, drop_source: bool) -> JsonMap {
    let mut copy: JsonMap = surface
        .iter()
        .filter(|(key, _)| !(drop_source && *key == "source"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    copy.insert("data".into(), serde_json::json!({"unavailable_reason": reason}));
    copy.insert("actions".into(), Json::Array(Vec::new()));
    copy
}

/// What the owner's in-memory state adds to the store's read: whether campaign work runs.
struct Live {
    busy: bool,
}

fn tactical_uncaught(error: crate::tactical_grid::TacticalGridError) -> Result<(), ActionError> {
    match error {
        crate::tactical_grid::TacticalGridError::Invalid(_) => Ok(()),
        crate::tactical_grid::TacticalGridError::Uncaught(error) => {
            let class = match &error {
                sylvia_engine::spatial::SpatialError::Validation(_) => "SpatialValidationError",
                sylvia_engine::spatial::SpatialError::Uncaught { error_type, .. } => error_type,
            };
            Err(DomainError::uncaught(class, error.to_string()).into())
        }
    }
}

/// The packages' panel declarations, and the surfaces they declare with their data now and a control
/// for each feature a character can use.
fn declared_surfaces(
    store: &AuthorityStore,
    state: &CampaignState,
    lock: &PackageLock,
) -> Result<(Vec<SurfaceDeclaration>, Vec<JsonMap>), ActionError> {
    let capabilities: Vec<String> =
        lock.entries().iter().flat_map(|entry| entry.capabilities().iter().cloned()).collect();
    let (prompts, ui) = store.package_surfaces_for_current_lock(&state.campaign_id)?;
    let surfaces = crate::package_library::project_surfaces(&prompts, &ui, &capabilities)?.ui_surfaces;
    let surfaces = crate::launch_compatibility::player_ui_surfaces(&surfaces, lock)?;
    let surfaces = super::feature_controls::expanded(store, &state.campaign_id, surfaces)?;
    let linked = project_surface_data(store, state, surfaces)?;
    Ok((ui, linked))
}

/// The surfaces as `campaign_panels` projects them, before the controls are added.
fn project_surface_data(
    store: &AuthorityStore,
    state: &CampaignState,
    surfaces: Vec<JsonMap>,
) -> Result<Vec<JsonMap>, ActionError> {
    let mut projected: Vec<JsonMap> = Vec::new();
    for surface in surfaces {
        let source = surface.get("source").cloned();
        if !player_safe_source(source.as_ref()) {
            continue;
        }
        let source = source.unwrap_or(Json::Null);
        let renderer = Renderer::named(surface.get("renderer"));
        let (mut data, state_paths) = crate::tactical_grid::resolve_surface_source_with_state_paths(
            &source,
            &state.state,
            &state.participants,
        )?;
        let mut spec = surface;
        if renderer == Some(Renderer::PieceTable) {
            let declared = decision_scope_declaration(store, state)?;
            let viewers = crate::decision_scope::player_viewer_ids(state, declared.as_ref());
            let mut action_ids = std::collections::BTreeSet::new();
            match spec.get("actions") {
                Some(Json::Array(actions)) => {
                    for action in actions {
                        let id = action.get("id").ok_or_else(|| key_error("id"))?;
                        action_ids.insert(sylvia_domain::json_read::python_text(id));
                    }
                }
                _ => return Err(key_error("actions")),
            }
            match crate::piece_table::project_piece_table(&data, &viewers, &action_ids) {
                Ok(table) => data = Json::Object(table),
                Err(_) => {
                    projected.push(unavailable(&spec, "The saved table cannot be displayed.", true));
                    continue;
                }
            }
            spec.shift_remove("source");
        }
        if let Some(kind) = renderer.filter(|renderer| renderer.is_map()) {
            if kind == Renderer::CoordinateMap {
                if let Json::Object(map) = &data {
                    if map.get("enabled").is_some_and(|enabled| enabled != &Json::Bool(true)) {
                        continue;
                    }
                }
            }
            let result = if kind == Renderer::CoordinateMap {
                crate::tactical_grid::coordinate_actor_reference(spec.get("actions").unwrap_or(&Json::Null))
                    .and_then(|actor| {
                        crate::tactical_grid::project_coordinate_map(&data, actor.as_deref(), &state_paths)
                    })
            } else {
                crate::tactical_grid::project_tactical_grid(&data)
            };
            match result {
                Ok(map) => data = Json::Object(map),
                Err(error) => {
                    tactical_uncaught(error)?;
                    let scene_missing =
                        !matches!(&data, Json::Object(map) if !map.get("scene").is_none_or(Json::is_null));
                    if scene_missing {
                        continue;
                    }
                    projected.push(unavailable(
                        &spec,
                        "The saved map data is invalid. This campaign needs a corrected map.",
                        false,
                    ));
                    continue;
                }
            }
        }
        projected.push(with(&spec, "data", data));
    }
    let as_json: Vec<Json> = projected.iter().cloned().map(Json::Object).collect();
    let visible = crate::network_graph::visible_physical_entity_ids(&as_json)?;
    let mut safe: Vec<Json> = Vec::new();
    for mut surface in projected {
        if Renderer::named(surface.get("renderer")) == Some(Renderer::NetworkGraph) {
            match crate::network_graph::project_network_graph(
                surface.get("data").unwrap_or(&Json::Null),
                &visible,
            ) {
                Ok(graph) => {
                    surface.insert("data".into(), Json::Object(graph));
                }
                Err(error) if error.python_class() == "NetworkGraphError" => continue,
                Err(error) => return Err(error.into()),
            }
        }
        safe.push(Json::Object(surface));
    }
    Ok(crate::network_graph::bind_physical_network_surfaces(&safe)?)
}

/// The declared actor parameter and its current availability.
fn project_control(
    action: &JsonMap,
    available_tools: &[CatalogTool],
    actions_available: bool,
    control_scope: Option<&JsonMap>,
) -> Result<JsonMap, ActionError> {
    // A message action runs nothing: the panels put its words in the player's message box.
    if action.contains_key("say") && !action.contains_key("intent") {
        let mut projected = action.clone();
        projected.insert("available".into(), true.into());
        projected.insert("actor_parameter".into(), Json::Null);
        projected.insert("response_policy".into(), Json::Null);
        projected.insert("checks_required".into(), false.into());
        projected.insert("map_preview_enabled".into(), false.into());
        return Ok(owned_payload(&Json::from(projected))?);
    }
    let intent = action.get("intent").unwrap_or(&Json::Null);
    let tools: Vec<&CatalogTool> =
        available_tools.iter().filter(|tool| same_value(&Json::from(tool.name.as_str()), intent)).collect();
    let empty = JsonMap::new();
    let bindings = match action.get("bindings") {
        None => &empty,
        Some(Json::Object(bindings)) => bindings,
        Some(_) => {
            return Err(DomainError::uncaught("AttributeError", "object has no attribute 'items'").into())
        }
    };
    let one = (tools.len() == 1).then(|| tools[0]);
    let mut actor_parameter = one.and_then(|tool| tool.player_controls.actor_parameter.clone());
    if actor_parameter.as_deref().is_none_or(str::is_empty) {
        actor_parameter =
            bindings.iter().find(|(_, value)| value.as_str() == Some("actor")).map(|(key, _)| key.clone());
    }
    let mut available = actions_available && one.is_some();
    if available && !actor_parameter.as_ref().is_some_and(|parameter| bindings.contains_key(parameter)) {
        let params = match action.get("params") {
            None => JsonMap::new(),
            Some(Json::Object(params)) => params.clone(),
            Some(_) => return Err(DomainError::type_error("Panel action parameters are invalid").into()),
        };
        if let Err(error) =
            crate::player_actions::validate_player_control(control_scope, &params, actor_parameter.as_deref())
        {
            if error.python_class() != "CommandRejected" {
                return Err(error.into());
            }
            available = false;
        }
    }
    let mut projected = action.clone();
    projected.insert("available".into(), available.into());
    projected.insert("actor_parameter".into(), actor_parameter.map_or(Json::Null, Json::from));
    projected.insert(
        "response_policy".into(),
        one.map_or(Json::Null, |tool| Json::from(tool.player_controls.response.as_str())),
    );
    projected
        .insert("checks_required".into(), one.is_some_and(|tool| tool.check_player_action.is_some()).into());
    let preview = is_set(action.get("spatial_preview").unwrap_or(&Json::Null))
        || one.is_some_and(|tool| tool.player_controls.map_preview.is_some());
    projected.insert("map_preview_enabled".into(), preview.into());
    Ok(owned_payload(&Json::Object(projected))?)
}

/// Whether an action's Ruleset asked for a response as soon as it was taken.
fn answers_by_itself(origin: &JsonMap) -> bool {
    let policy = origin.get("policy").and_then(Json::as_object);
    policy.and_then(|policy| policy.get("response")).is_some_and(|response| response == "automatic")
}

/// Whether the player can have an action of theirs answered: one from any control, but one taken on
/// a character's own card only when its Ruleset asked for that. A level or a choice made there is
/// finished, and the Game Master reads it with the next message.
fn asks_for_a_response(marker: &JsonMap) -> bool {
    let Some(origin) = marker.get("origin").and_then(Json::as_object) else { return false };
    let on_a_card = origin.get("control").is_some_and(|control| control == ControlKind::LevelUp.as_str());
    !on_a_card || answers_by_itself(origin)
}

/// The campaign's panels as they are now: what the GM, the engine and the action sequences read.
pub async fn campaign_panels(
    store: &StoreHandle,
    campaign_id: &str,
    after_revision: Option<&Json>,
) -> Result<JsonMap, ActionError> {
    let _operation = store.operation()?;
    let live = Live { busy: store.lanes().work.count(campaign_id) != 0 };
    let transitioning = store.lanes().work.ensure_not_transitioning(campaign_id).err();
    let (campaign, after) = (campaign_id.to_owned(), after_revision.cloned());
    let answer: StoreResult<Result<JsonMap, ActionError>> =
        store.call(move |store| Ok(panels_on(store, &campaign, after.as_ref(), &live, transitioning))).await;
    answer?
}

/// One panel a package declares, with its data now but without its controls' availability; `None`
/// when the campaign has no such panel. A press reads it, so it reads none of the history that
/// [`campaign_panels`] looks through for a player action still waiting for its response.
pub(super) async fn declared_panel(
    store: &StoreHandle,
    campaign_id: &str,
    wanted: &Json,
) -> Result<Option<JsonMap>, ActionError> {
    let _operation = store.operation()?;
    store.lanes().work.ensure_not_transitioning(campaign_id)?;
    let (campaign, wanted) = (campaign_id.to_owned(), wanted.clone());
    let answer: StoreResult<Result<Option<JsonMap>, ActionError>> = store
        .call(move |store| {
            let state = store.campaign_now(&campaign)?.state;
            let lock = store.current_package_lock(&campaign)?.package_lock;
            Ok(declared_surfaces(store, &state, &lock).map(|(_, surfaces)| {
                surfaces
                    .into_iter()
                    .find(|surface| surface.get("id").is_some_and(|id| same_value(id, &wanted)))
            }))
        })
        .await;
    answer?
}

/// The panels the player is shown. While the GM's response is live they are those of the point the
/// player has reached, captured when the point moved, so nothing the response has not yet
/// narrated shows; otherwise they are the campaign's panels now.
pub async fn presented_campaign_panels(
    store: &StoreHandle,
    campaign_id: &str,
    after_revision: Option<&Json>,
) -> Result<Json, ActionError> {
    if let Some(panels) = store.narration().presentation(campaign_id).and_then(|point| point.panels) {
        return Ok(std::sync::Arc::unwrap_or_clone(panels));
    }
    campaign_panels(store, campaign_id, after_revision).await.map(Json::from)
}

#[expect(clippy::too_many_lines, reason = "one sequence of steps, not yet split into smaller functions")]
fn panels_on(
    store: &AuthorityStore,
    campaign_id: &str,
    after_revision: Option<&Json>,
    live: &Live,
    transitioning: Option<sylvia_store::StoreError>,
) -> Result<JsonMap, ActionError> {
    let query = DisplayQuery {
        actions_after_revision: after_revision.and_then(Json::as_i64),
        ..DisplayQuery::default()
    };
    let snapshot = store.display_snapshot(campaign_id, &query)?;
    let revision = snapshot.state.revision;
    let after = match after_revision {
        None | Some(Json::Null) => None,
        Some(value @ Json::Number(number)) if number.is_i64() && !value.is_boolean() => {
            let after = number.as_i64().expect("checked");
            if after < 0 || after > revision {
                return Err(rejected("Shot presentation revision is invalid"));
            }
            Some(after)
        }
        Some(_) => return Err(rejected("Shot presentation revision is invalid")),
    };
    let lock = store.current_package_lock(campaign_id)?.package_lock;
    let (ui, mut linked) = declared_surfaces(store, &snapshot.state, &lock)?;
    let actions_available = !live.busy
        && snapshot.state.writer == WriterRole::Dm
        && snapshot.state.lifecycle == LifecycleState::Active
        && store.current_open_turn(campaign_id)?.is_some()
        && store.pending_mechanics_action(campaign_id)?.is_none();
    if let Some(error) = transitioning {
        return Err(error.into());
    }
    let available_tools: Vec<CatalogTool> = catalog_on(store, campaign_id, false, false)?
        .into_iter()
        .filter(|tool| tool.player_controls.available)
        .collect();
    super::character_lines::fill(&mut linked, store, &snapshot.state, &available_tools)?;
    super::map_sides::fill(&mut linked, &snapshot.state, &available_tools);
    let response_available = actions_available;
    let control_scope =
        super::direct_actions::player_control_scope(store, &snapshot.state).map_err(ActionError::from)?;
    let actions_available = actions_available
        && control_scope.as_ref().is_none_or(|scope| scope.get("available") == Some(&Json::Bool(true)));
    let mut linked_surfaces: Vec<JsonMap> = Vec::new();
    for surface in linked {
        let actions = match surface.get("actions") {
            None => Vec::new(),
            Some(Json::Array(actions)) => actions
                .iter()
                .map(|action| match action {
                    Json::Object(action) => {
                        project_control(action, &available_tools, actions_available, control_scope.as_ref())
                            .map(Json::Object)
                    }
                    _ => Err(DomainError::uncaught("AttributeError", "object has no attribute 'get'").into()),
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(DomainError::type_error("Panel actions are not a sequence").into()),
        };
        linked_surfaces.push(with(&surface, "actions", Json::Array(actions)));
    }
    let (reserved, attempts) = super::player_reads::player_response_reservations(store, campaign_id)?;
    let attempts: Vec<String> = attempts.into_iter().collect();
    let recent = store.response_window_actions(campaign_id, &attempts, None)?;
    let unreserved: Vec<&str> =
        recent.iter().filter(|key| !reserved.contains(*key)).map(String::as_str).collect();
    let markers = store.player_action_markers(campaign_id, &unreserved, PLAYER_ACTION_ORIGIN)?;
    let pending: Vec<&JsonMap> = markers.iter().filter(|item| asks_for_a_response(item)).collect();
    let response_action = match pending.last() {
        None => Json::Null,
        Some(record) => {
            let origin = record.get("origin").and_then(Json::as_object).cloned().unwrap_or_default();
            let automatic = answers_by_itself(&origin);
            serde_json::json!({
                "action_id": record.get("action_id").cloned().ok_or_else(|| key_error("action_id"))?,
                "pending_count": pending.len(),
                "session_id": origin.get("session_id").cloned().unwrap_or(Json::Null),
                "turn_id": record.get("turn_id").cloned().ok_or_else(|| key_error("turn_id"))?,
                "automatic": automatic,
                "available": response_available,
            })
        }
    };
    let primary = lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary);
    let inventory_tool = super::turn_reads::inventory_tool(store, campaign_id)?;
    let binding = match &inventory_tool {
        None => None,
        Some(tool) => match tool.input_schema.get("x-sylvia-gm-inventory") {
            Some(Json::Object(binding)) => Some(binding.clone()),
            Some(_) => return Err(DomainError::type_error("Ruleset inventory binding is invalid").into()),
            None => return Err(key_error("x-sylvia-gm-inventory")),
        },
    };
    let surface_id = |surface: &JsonMap| surface.get("id").cloned().ok_or_else(|| key_error("id"));
    let mut specialised = false;
    for surface in &linked_surfaces {
        // `renderer == "inventory" or (binding is not None and surface["id"] == ...)`.
        let bound = Renderer::named(surface.get("renderer")) == Some(Renderer::Inventory)
            || match &binding {
                Some(binding) => {
                    same_value(&surface_id(surface)?, binding.get("surface_id").unwrap_or(&Json::Null))
                }
                None => false,
            };
        if bound {
            specialised = true;
            break;
        }
    }
    if let Some(binding) =
        binding.as_ref().filter(|binding| binding.get("format") == Some(&Json::from("mechanics")))
    {
        let wanted = binding.get("surface_id").cloned().ok_or_else(|| key_error("surface_id"))?;
        let mut found = false;
        for surface in &linked_surfaces {
            if same_value(&surface_id(surface)?, &wanted) {
                found = true;
                break;
            }
        }
        if !found {
            return Err(rejected("The Ruleset's declared inventory surface is unavailable"));
        }
        specialised = true;
    }
    if !specialised {
        let state_target = match &inventory_tool {
            None => None,
            Some(tool) => match tool.input_schema.get("x-sylvia-gm-character-update") {
                Some(Json::Object(target)) => Some(target.clone()),
                Some(_) => {
                    return Err(DomainError::type_error("Ruleset character update target is invalid").into())
                }
                None => return Err(key_error("x-sylvia-gm-character-update")),
            },
        };
        let entities = store.current_campaign_entities(campaign_id)?;
        linked_surfaces.push(crate::campaign_inventory::generic_inventory_surface(
            &snapshot.state,
            &entities,
            binding.as_ref(),
            state_target.as_ref(),
        )?);
    }
    // A No Ruleset campaign's Party and World panels. The display snapshot above leaves continuity
    // out, so the records are read here.
    if lock.entries().is_empty() {
        let records = store.display_snapshot(
            campaign_id,
            &DisplayQuery { include_continuity: true, ..DisplayQuery::default() },
        )?;
        linked_surfaces.extend(crate::campaign_records::record_surfaces(&records.continuity.facts)?);
    }
    let mut layout = Json::Null;
    if let Some(primary) = primary {
        let bytes = store.package_file_bytes(
            primary.package_id(),
            primary.version(),
            primary.sha256(),
            PANEL_LAYOUT_PATH,
            PANEL_LAYOUT_BYTE_LIMIT as i64,
        )?;
        if let Some(bytes) = bytes {
            layout = Json::Object(parse_panel_layout(&bytes, &ui)?);
        }
    }
    let shot_effects: Vec<Json> = snapshot
        .actions
        .iter()
        .filter(|action| {
            after.is_some_and(|after| action.resulting_revision > after)
                && action.status == ActionStatus::Committed
                && matches!(action.result.get("shot_effects"), Some(Json::Object(_)))
        })
        .map(|action| {
            let effects = action.result["shot_effects"].as_object().expect("checked");
            serde_json::json!({
                "action_id": action.action_id,
                "revision": action.resulting_revision,
                "shots": effects.get("shots").cloned().unwrap_or_else(|| Json::Array(Vec::new())),
                "unavailable": effects.get("unavailable").cloned().unwrap_or(Json::Bool(false)),
            })
        })
        .collect();
    Ok(owned_payload(&serde_json::json!({
        "campaign_id": snapshot.state.campaign_id,
        "revision": revision,
        "direct_actions_available": actions_available,
        "ruleset_id": primary.map_or(Json::Null, |entry| Json::from(entry.package_id())),
        "layout": layout,
        "player_control": control_scope.map_or(Json::Null, Json::Object),
        "response_action": response_action,
        "surfaces": Json::Array(linked_surfaces.into_iter().map(Json::Object).collect()),
        "shot_effects": shot_effects,
    }))?)
}
