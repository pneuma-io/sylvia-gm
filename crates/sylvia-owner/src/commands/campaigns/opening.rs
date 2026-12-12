//! Opening and reading a campaign: the handshake status, snapshots, the catalog, the player
//! projection and database backups. Python: `interfaces/commands/campaigns.py`.

use crate::commands::params::{required, required_artifact_id, required_nonnegative_int, store_error};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// `handle_handshake_status`: `ctx.bus.handshake_status()`, the supervisor's view of the
/// launch handshake (`LocalCommandBus.handshake_status` in `interfaces/local_api.py`).
pub async fn handle_handshake_status(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    let verified = ctx.handshake_verified;
    let mut status = JsonMap::new();
    status.insert("verified".into(), verified.into());
    status.insert("role".into(), if verified { "owner" } else { "pending" }.into());
    status.insert(
        "reason".into(),
        if verified { "launch handshake verified" } else { "handshake pending" }.into(),
    );
    Ok(Json::Object(status))
}

/// `handle_player_projection`: the whole campaign's player projection (`bus.player_projection`).
pub async fn handle_player_projection(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let projections = sylvia_app::authority::player_projection::player_projection(&ctx.store, &campaign_id)
        .await
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    crate::owner_json::json_value(&Json::Array(
        projections.iter().map(crate::owner_json::player_projection_value).collect(),
    ))
}

/// `handle_snapshot` and `handle_display_snapshot`: the desktop's snapshot of a campaign
/// (`AuthorityOwner.desktop_snapshot`), complete or, for `display_snapshot`, display-only.
pub async fn handle_snapshot(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::snapshots::{desktop_snapshot, DesktopSnapshot};
    let campaign_id = required(params, "campaign_id")?;
    let display_only = method == crate::method::Method::DisplaySnapshot;
    match desktop_snapshot(&ctx.store, &campaign_id, display_only).await.map_err(store_error)? {
        DesktopSnapshot::Full(snapshot) => crate::owner_json::snapshot_value(&snapshot),
        DesktopSnapshot::Display(snapshot) => crate::owner_json::display_snapshot_value(&snapshot),
    }
}

/// `handle_catalog`: the campaign's admitted tools (`AuthorityOwner.catalog(campaign_id)`), each
/// as its package identity, name, capability and input schema.
pub async fn handle_catalog(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let tools = sylvia_app::authority::content_reads::catalog(&ctx.store, &campaign_id, false)
        .await
        .map_err(store_error)?;
    Ok(Json::Array(
        tools
            .into_iter()
            .map(|tool| {
                let mut entry = JsonMap::new();
                entry.insert("package_id".into(), tool.package_id.into());
                entry.insert("package_version".into(), tool.package_version.into());
                entry.insert("package_sha256".into(), tool.package_sha256.into());
                entry.insert("name".into(), tool.name.into());
                entry.insert("capability".into(), tool.capability.into());
                entry.insert("input_schema".into(), Json::Object(tool.input_schema));
                Json::Object(entry)
            })
            .collect(),
    ))
}

/// `handle_backup_database`: one coherent online copy of the authority database at
/// `backups/<backup_id>.sqlite3` under the storage root.
pub async fn handle_backup_database(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let backup_id = required_artifact_id(params, "backup_id")?;
    let backups = ctx.storage_root.join("backups");
    let target = backups.join(format!("{backup_id}.sqlite3"));
    // `target.parent.mkdir(parents=True, exist_ok=True)`: a failure is an `OSError`.
    std::fs::create_dir_all(&backups).map_err(|error| {
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type("OSError")
    })?;
    let operation = crate::commands::operation(ctx)?;
    ctx.store.call(move |store| store.backup_database(&target)).await.map_err(store_error)?;
    drop(operation);
    let mut reply = JsonMap::new();
    reply.insert("backup_id".into(), backup_id.into());
    reply.insert("status".into(), "created".into());
    Ok(Json::Object(reply))
}

/// `handle_player_projection_page`: `ctx.application_owner.player_projection_page(campaign_id,
/// after_sequence=...)`, each projection as Python's `_json_value` writes a dataclass (its fields,
/// in order).
pub async fn handle_player_projection_page(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = required(params, "campaign_id")?;
    let after_sequence = match params.get("after_sequence") {
        None | Some(Json::Null) => None,
        Some(_) => Some(Json::from(required_nonnegative_int(params, "after_sequence")?)),
    };
    let projections = sylvia_app::authority::player_projection::player_projection_page(
        &ctx.store,
        &campaign_id,
        after_sequence.as_ref(),
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let items = projections.iter().map(crate::owner_json::player_projection_value).collect();
    crate::owner_json::json_value(&Json::Array(items))
}
