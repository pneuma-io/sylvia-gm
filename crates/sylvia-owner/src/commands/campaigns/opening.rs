//! Opening a campaign: the handshake status, the catalog and database backups.

use crate::commands::params::{params, store_error, ArtifactId};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_commands::campaign_reads::CampaignId;

/// The supervisor's view of the launch handshake. Commands run only after the launch handshake
/// is verified.
pub(crate) async fn handle_handshake_status() -> CodedResult<Json> {
    Ok(serde_json::json!({"verified": true, "role": "owner", "reason": "launch handshake verified"}))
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
    let damaged = ctx
        .store
        .call(move |store| {
            let set_aside = store.backup_database(&target)?;
            let named = store.campaign_index_entries()?;
            let named = named.into_iter().filter(|entry| set_aside.campaign(&entry.campaign_id).is_some());
            Ok(named.map(|entry| Json::from(entry.display_name)).collect::<Vec<_>>())
        })
        .await
        .map_err(store_error)?;
    drop(operation);
    let mut reply = JsonMap::new();
    reply.insert("backup_id".into(), backup_id.into());
    reply.insert("status".into(), "created".into());
    // The backup holds a damaged campaign's rows as they are, and its summary says which.
    if !damaged.is_empty() {
        reply.insert("damaged_campaigns".into(), Json::Array(damaged));
    }
    Ok(Json::Object(reply))
}
