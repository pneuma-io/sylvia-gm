//! Opening and reading a campaign: the handshake status, snapshots, the catalog, the player
//! projection and database backups.

use crate::commands::params::{params, store_error, ArtifactId};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// The supervisor's view of the launch handshake.
pub(crate) async fn handle_handshake_status(ctx: &DispatchContext) -> CodedResult<Json> {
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

params! {
    pub(crate) struct CampaignId { campaign_id: String }
}

/// The whole campaign's player projection.
pub(crate) async fn handle_player_projection(ctx: &DispatchContext, p: CampaignId) -> CodedResult<Json> {
    let projections = sylvia_app::authority::player_projection::player_projection(&ctx.store, &p.campaign_id)
        .await
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    crate::owner_json::json_value(&Json::Array(
        projections.iter().map(crate::owner_json::player_projection_value).collect(),
    ))
}

/// The desktop's snapshot of a campaign, complete or display-only.
pub(crate) async fn handle_snapshot(
    ctx: &DispatchContext,
    p: CampaignId,
    display_only: bool,
) -> CodedResult<Json> {
    use sylvia_app::authority::snapshots::{desktop_snapshot, DesktopSnapshot};
    match desktop_snapshot(&ctx.store, &p.campaign_id, display_only).await.map_err(store_error)? {
        DesktopSnapshot::Full(snapshot) => crate::owner_json::snapshot_value(&snapshot),
        DesktopSnapshot::Display(snapshot) => crate::owner_json::display_snapshot_value(&snapshot),
    }
}

/// The campaign's admitted tools, each as its package identity, name, capability and input
/// schema.
pub(crate) async fn handle_catalog(ctx: &DispatchContext, p: CampaignId) -> CodedResult<Json> {
    let tools = sylvia_app::authority::content_reads::catalog(&ctx.store, &p.campaign_id, false)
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

params! {
    pub(crate) struct BackupDatabase { backup_id: ArtifactId }
}

/// One coherent online copy of the authority database at `backups/<backup_id>.sqlite3` under
/// the storage root.
pub(crate) async fn handle_backup_database(ctx: &DispatchContext, p: BackupDatabase) -> CodedResult<Json> {
    let backup_id = p.backup_id.0;
    let backups = ctx.storage_root.join("backups");
    let target = backups.join(format!("{backup_id}.sqlite3"));
    // A failure to make the folder is an internal error.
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

params! {
    pub(crate) struct PlayerProjectionPage { campaign_id: String, after_sequence: Option<i64> }
}

/// The player projections after a sequence, each with its fields in order.
pub(crate) async fn handle_player_projection_page(
    ctx: &DispatchContext,
    p: PlayerProjectionPage,
) -> CodedResult<Json> {
    let after_sequence = p.after_sequence.map(Json::from);
    let projections = sylvia_app::authority::player_projection::player_projection_page(
        &ctx.store,
        &p.campaign_id,
        after_sequence.as_ref(),
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let items = projections.iter().map(crate::owner_json::player_projection_value).collect();
    crate::owner_json::json_value(&Json::Array(items))
}
