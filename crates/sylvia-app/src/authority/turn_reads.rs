//! The reads a Game Master provider round makes that the opening does not, the application half:
//! the current package lock, provider continuation, actor context, preparation and model decision
//! boundaries and narrative options, with the character update and inventory tools.

use super::content_reads::{
    campaign_secret_catalog, catalog_on, optional_dm_session_plan, retained_preparation,
};
use crate::common::rejected;
use std::collections::HashMap;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::ModelDecisionBoundary;
use sylvia_domain::campaign_ending::{ending_progress_id, intended_endings};
use sylvia_domain::json_read::same_value;
use sylvia_domain::package_library::{PackageLockRecord, ToolDeclaration};

use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

fn key_error(key: &str) -> StoreError {
    StoreError::from(sylvia_domain::DomainError::uncaught("KeyError", format!("'{key}'")))
}

pub async fn current_package_lock(store: &StoreHandle, campaign_id: &str) -> StoreResult<PackageLockRecord> {
    let _operation = store.operation()?;
    let campaign_id = campaign_id.to_owned();
    store.call(move |store| store.current_package_lock(&campaign_id)).await
}

/// An explicit inspection request for actual provider-supplied text.
pub async fn inspect_provider_thinking(
    store: &StoreHandle,
    session_id: &str,
    attempt_id: &str,
    response_id: &str,
) -> StoreResult<Option<String>> {
    let _operation = store.operation()?;
    let (session_id, attempt_id, response_id) =
        (session_id.to_owned(), attempt_id.to_owned(), response_id.to_owned());
    store.call(move |store| store.inspect_provider_thinking(&session_id, &attempt_id, &response_id)).await
}

/// One selected provider exchange, never shown to ordinary display reads.
pub async fn provider_continuation(
    store: &StoreHandle,
    session_id: &str,
    response_id: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<Option<Json>> {
    let _operation = store.operation()?;
    let (session_id, response_id, provider_id, model_id) =
        (session_id.to_owned(), response_id.to_owned(), provider_id.to_owned(), model_id.to_owned());
    store
        .call(move |store| store.provider_continuation(&session_id, &response_id, &provider_id, &model_id))
        .await
}

/// [`provider_continuation`] of each given response that has one, in one read.
pub async fn provider_continuations(
    store: &StoreHandle,
    session_id: &str,
    response_ids: &[String],
    provider_id: &str,
    model_id: &str,
) -> StoreResult<HashMap<String, StoreResult<Json>>> {
    let _operation = store.operation()?;
    let (session_id, response_ids, provider_id, model_id) =
        (session_id.to_owned(), response_ids.to_owned(), provider_id.to_owned(), model_id.to_owned());
    store
        .call(move |store| store.provider_continuations(&session_id, &response_ids, &provider_id, &model_id))
        .await
}

/// Only the selected participant's private provider-compatible history.
pub async fn actor_context(
    store: &StoreHandle,
    session_id: &str,
    context_id: &str,
    provider_id: &str,
    model_id: &str,
) -> StoreResult<Option<JsonMap>> {
    let _operation = store.operation()?;
    let (session_id, context_id, provider_id, model_id) =
        (session_id.to_owned(), context_id.to_owned(), provider_id.to_owned(), model_id.to_owned());
    store.call(move |store| store.actor_context(&session_id, &context_id, &provider_id, &model_id)).await
}

/// The declared starting events only, never unrelated ordinary turn state. A projection failure is
/// a `CommandRejected`.
pub async fn campaign_preparation_boundary(
    store: &StoreHandle,
    campaign_id: &str,
) -> StoreResult<Option<ModelDecisionBoundary>> {
    let _operation = store.operation()?;
    let campaign_id = campaign_id.to_owned();
    store.call(move |store| preparation_boundary_on(store, &campaign_id)).await
}

/// [`campaign_preparation_boundary`] on the store, for a caller already inside one store call.
pub(super) fn preparation_boundary_on(
    store: &AuthorityStore,
    campaign_id: &str,
) -> StoreResult<Option<ModelDecisionBoundary>> {
    let head = store.campaign_head(campaign_id)?;
    let Some(declared) = super::content_reads::decision_scope_declaration(store, &head.state)? else {
        return Ok(None);
    };
    if !declared.contains_key("preparation") {
        return Ok(None);
    }
    let state = super::level_trial::in_play(store, &head.state, &declared)?;
    crate::decision_scope::project_campaign_preparation_scope(&state, &declared)
        .map_err(super::common::projection_rejected)
}

/// The Ruleset-declared Player or GM decision boundary now, through
/// `project_model_decision_scope`. Unlike `model_context_snapshot`, it does not replace an isolated
/// participant's state. A projection failure is a `CommandRejected`.
pub async fn model_decision_boundary(
    store: &StoreHandle,
    campaign_id: &str,
) -> StoreResult<Option<ModelDecisionBoundary>> {
    let _operation = store.operation()?;
    let campaign_id = campaign_id.to_owned();
    store
        .call(move |store| {
            let head = store.campaign_head(&campaign_id)?;
            let Some(declared) = super::content_reads::decision_scope_declaration(store, &head.state)? else {
                return Ok(None);
            };
            let state = super::level_trial::in_play(store, &head.state, &declared)?;
            crate::decision_scope::project_model_decision_scope(&state, &declared)
                .map_err(super::common::projection_rejected)
        })
        .await
}

/// A JSON value as a sequence: only a list.
fn sequence(value: Option<&Json>) -> &[Json] {
    match value {
        Some(Json::Array(items)) => items,
        _ => &[],
    }
}

/// The text `id`s of the mappings in `items`.
fn string_ids(items: &[Json]) -> Vec<String> {
    items
        .iter()
        .filter_map(|item| match item {
            Json::Object(item) => match item.get("id") {
                Some(Json::String(id)) => Some(id.clone()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

/// What `campaign_narrative_options` reads before its catalog checks.
struct NarrativeBasis {
    campaign_id: String,
    revision: i64,
    scene_act_ids: Vec<String>,
    plan_item_ids: Vec<String>,
    eligible_secret_ids: Vec<String>,
}

fn narrative_basis(store: &AuthorityStore, session_id: &str) -> StoreResult<NarrativeBasis> {
    let (session, plan) = optional_dm_session_plan(store, session_id)?;
    let campaign_id = session.campaign_id().map(str::to_owned).ok_or_else(|| {
        StoreError::from(sylvia_domain::DomainError::uncaught("AssertionError", String::new()))
    })?;
    let preparation = retained_preparation(store, &campaign_id, &plan)?;
    let acts = sequence(preparation.get("structure"));
    let head = store.campaign_head(&campaign_id)?;
    let scene_act_ids = string_ids(acts);
    let objective_ids = string_ids(sequence(preparation.get("objectives")));
    // `list(dict.fromkeys(...))`: first occurrence kept.
    let mut plan_item_ids: Vec<String> = Vec::new();
    let endings = intended_endings(&plan)
        .into_iter()
        .map(ending_progress_id)
        .collect::<Result<Vec<_>, _>>()
        .map_err(StoreError::from)?;
    for id in objective_ids.into_iter().chain(scene_act_ids.iter().cloned()).chain(endings) {
        if !plan_item_ids.contains(&id) {
            plan_item_ids.push(id);
        }
    }
    let player = Json::from("player");
    let revealed: Vec<&String> = head
        .continuity
        .reveals
        .iter()
        .filter(|(_, audience)| sequence(Some(audience)).iter().any(|item| same_value(&player, item)))
        .map(|(secret_id, _)| secret_id)
        .collect();
    let mut eligible_secret_ids = Vec::new();
    for secret in campaign_secret_catalog(store, &campaign_id, &plan)? {
        if let Some(Json::String(id)) = secret.get("id") {
            if !revealed.contains(&id) {
                eligible_secret_ids.push(id.clone());
            }
        }
    }
    Ok(NarrativeBasis {
        campaign_id,
        revision: head.state.revision,
        scene_act_ids,
        plan_item_ids,
        eligible_secret_ids,
    })
}

/// The active Ruleset's one bookkeeping mechanic, if it declares one, past the transition check.
pub(super) fn character_update_tool(
    store: &AuthorityStore,
    campaign_id: &str,
) -> StoreResult<Option<super::content_reads::CatalogTool>> {
    let tools: Vec<_> = catalog_on(store, campaign_id, true, false)?
        .into_iter()
        .filter(|tool| tool.input_schema.contains_key("x-sylvia-gm-character-update"))
        .collect();
    if tools.len() > 1 {
        return Err(rejected("Character bookkeeping declaration is ambiguous"));
    }
    Ok(tools.into_iter().next())
}

/// The bookkeeping tool's exact package schema with the revision it must name.
pub(super) fn character_update_options(store: &AuthorityStore, campaign_id: &str) -> StoreResult<JsonMap> {
    let Some(tool) = character_update_tool(store, campaign_id)? else { return Ok(JsonMap::new()) };
    // The exact package schema with the revision it must name.
    let object = |value: Option<&Json>, key: &str| match value {
        Some(Json::Object(object)) => Ok(object.clone()),
        Some(_) => Err(StoreError::from(sylvia_domain::DomainError::uncaught(
            "TypeError",
            format!("'{key}' is not a mapping"),
        ))),
        None => Err(key_error(key)),
    };
    let properties = object(tool.input_schema.get("properties"), "properties")?;
    let updates = object(properties.get("updates"), "updates")?;
    let mut schema = object(updates.get("items"), "items")?;
    let mut item_properties = object(schema.get("properties"), "properties")?;
    let mut revision = JsonMap::new();
    revision.insert("type".into(), "integer".into());
    revision.insert("minimum".into(), 0.into());
    item_properties.insert("expected_revision".into(), Json::Object(revision));
    let mut required = match schema.get("required") {
        Some(Json::Array(required)) => required.clone(),
        Some(_) => {
            return Err(StoreError::from(sylvia_domain::DomainError::uncaught(
                "TypeError",
                "'required' is not iterable",
            )))
        }
        None => return Err(key_error("required")),
    };
    required.push("expected_revision".into());
    schema.insert("properties".into(), Json::Object(item_properties));
    schema.insert("required".into(), Json::Array(required));
    let mut options = JsonMap::new();
    options.insert("character_update_schema".into(), Json::Object(schema));
    options.insert("campaign_revision".into(), store.campaign_head(campaign_id)?.state.revision.into());
    Ok(options)
}

/// The one declaration that selects inventory, whatever the current turn, writer or mechanic
/// restrictions, past the transition check.
pub(super) fn inventory_tool(
    store: &AuthorityStore,
    campaign_id: &str,
) -> StoreResult<Option<ToolDeclaration>> {
    let basis = store.package_catalog_basis(campaign_id)?;
    let mut tools: Vec<_> = basis
        .declarations
        .into_iter()
        .map(|(_, tool)| tool)
        .filter(|tool| tool.input_schema.contains_key("x-sylvia-gm-inventory"))
        .collect();
    if tools.len() > 1 {
        return Err(rejected("Ruleset inventory declaration is ambiguous"));
    }
    Ok(tools.pop().map(|tool| ToolDeclaration::clone(&tool)))
}

/// The exact narrative-state mutations available to one DM session. The two catalog checks refuse a
/// transitioning campaign after the plan and secret reads.
pub async fn campaign_narrative_options(store: &StoreHandle, session_id: &str) -> StoreResult<JsonMap> {
    let _operation = store.operation()?;
    let id = session_id.to_owned();
    let basis = store.call(move |store| narrative_basis(store, &id)).await?;
    let mut operations: Vec<Json> =
        vec!["record_memory".into(), "record_entity".into(), "update_scene".into()];
    if !basis.plan_item_ids.is_empty() {
        operations.push("update_plan_progress".into());
    }
    if !basis.eligible_secret_ids.is_empty() {
        operations.push("reveal_secret".into());
    }
    store.lanes().work.ensure_not_transitioning(&basis.campaign_id)?;
    let campaign_id = basis.campaign_id.clone();
    let mut options = store.call(move |store| character_update_options(store, &campaign_id)).await?;
    if !options.is_empty() {
        operations.push("update_character".into());
    }
    store.lanes().work.ensure_not_transitioning(&basis.campaign_id)?;
    let campaign_id = basis.campaign_id.clone();
    if store.call(move |store| inventory_tool(store, &campaign_id)).await?.is_none() {
        operations.push("update_inventory".into());
    }
    let texts = |ids: Vec<String>| Json::Array(ids.into_iter().map(Json::from).collect());
    // `{**character_options, "campaign_revision": ...}`: the revision keeps its place.
    options.insert("campaign_revision".into(), basis.revision.into());
    options.insert("operations".into(), Json::Array(operations));
    options.insert("scene_act_ids".into(), texts(basis.scene_act_ids));
    options.insert("plan_item_ids".into(), texts(basis.plan_item_ids));
    options.insert("eligible_secret_ids".into(), texts(basis.eligible_secret_ids));
    Ok(options)
}
