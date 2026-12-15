//! Opening and reading a campaign: the handshake status, snapshots, the catalog, the player
//! projection and database backups.

use crate::commands::params::{params, store_error, ArtifactId};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// The supervisor's view of the launch handshake. Commands run only after the launch handshake
/// is verified.
pub(crate) async fn handle_handshake_status() -> CodedResult<Json> {
    Ok(serde_json::json!({"verified": true, "role": "owner", "reason": "launch handshake verified"}))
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

params! {
    pub(crate) struct PlayerProjectionUpdate {
        campaign_id: String, after_sequence: Option<i64>, key: Option<String>, kept_cards: Json,
    }
}

/// A page's projection after a sequence (#1012): its items, the newest event they cover, the key
/// to give back and the kept cards' buttons, or `{"stale": true}` when the page reads its window
/// again.
pub(crate) async fn handle_player_projection_update(
    ctx: &DispatchContext,
    p: PlayerProjectionUpdate,
) -> CodedResult<Json> {
    use sylvia_app::authority::player_projection::{player_projection_update, ProjectionUpdate};
    let after_sequence = p.after_sequence.map(Json::from);
    let kept_cards = match p.kept_cards {
        Json::Null => Json::Array(Vec::new()),
        cards => cards,
    };
    let update = player_projection_update(
        &ctx.store,
        &p.campaign_id,
        after_sequence.as_ref(),
        p.key.as_deref(),
        &kept_cards,
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let mut reply = JsonMap::new();
    match update {
        ProjectionUpdate::Stale => {
            reply.insert("stale".into(), true.into());
        }
        ProjectionUpdate::Page { items, through, key, cards } => {
            reply.insert(
                "items".into(),
                Json::Array(items.iter().map(crate::owner_json::player_projection_value).collect()),
            );
            reply.insert("through".into(), through.into());
            reply.insert("key".into(), key.into());
            let cards = cards.into_iter().map(|(action_id, controls)| {
                let mut card = JsonMap::new();
                card.insert("action_id".into(), action_id.into());
                card.insert(
                    "result_card_action_availability".into(),
                    Json::Array(controls.iter().map(|(available, _)| Json::Bool(*available)).collect()),
                );
                card.insert(
                    "result_card_action_reasons".into(),
                    Json::Array(controls.into_iter().map(|(_, reason)| reason).collect()),
                );
                Json::Object(card)
            });
            reply.insert("cards".into(), Json::Array(cards.collect()));
        }
    }
    crate::owner_json::json_value(&Json::Object(reply))
}
