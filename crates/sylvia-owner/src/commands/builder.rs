//! Builder chat commands.

use crate::chat_start::{ChatChoice, ChatStart};
use crate::commands::params::{params, protocol, store_error, ArtifactId, Later, Param};
use crate::dispatch_types::DispatchContext;
use sylvia_app::campaign_repair_sessions::{RepairContext, RepairEntry, RepairRecord};
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::session::BuilderChatRecord;

pub(crate) fn builder_chat_value(chat: &BuilderChatRecord) -> Json {
    let mut value = JsonMap::new();
    value.insert("session".into(), crate::owner_json::session_record_value(chat.session()));
    value.insert("display_name".into(), chat.display_name().into());
    value.insert("created_ordinal".into(), chat.created_ordinal().into());
    Json::Object(value)
}

pub(crate) async fn handle_builder_chat_index(ctx: &DispatchContext) -> CodedResult<Json> {
    let _operation = super::operation(ctx)?;
    let chats = ctx.store.call(|store| store.builder_chat_index()).await.map_err(store_error)?;
    Ok(Json::Array(chats.iter().map(builder_chat_value).collect()))
}

/// Save a new chat's start settings and answer the chat as it now stands. A replay answers the
/// saved chat unchanged.
async fn started_builder_chat(
    ctx: &DispatchContext,
    chat: &BuilderChatRecord,
    start: &ChatStart,
    replayed: bool,
) -> CodedResult<Json> {
    let mut value = builder_chat_value(chat);
    if replayed {
        return Ok(value);
    }
    crate::chat_start::apply_chat_start(ctx, chat.session().fields().session_id.as_str(), start).await?;
    if let (Some(effort), Some(session)) = (&start.reasoning_effort, value.get_mut("session")) {
        session["reasoning_effort"] = Json::String(effort.clone());
    }
    Ok(value)
}

params! {
    pub(crate) struct CreateBuilderChat {
        operation_id: String, provider_id: Option<String>, model_id: Option<String>,
        display_name: Later<Option<String>>,
    }
}

/// A new standalone Builder chat. Its session id comes from the operation id, so the same
/// operation replays the same chat. Without both `provider_id` and `model_id` it uses Settings'
/// default model; its start settings are resolved before the chat exists and saved only when
/// this is not a replay.
pub(crate) async fn handle_create_builder_chat(
    ctx: &DispatchContext,
    p: CreateBuilderChat,
    choice: ChatChoice,
) -> CodedResult<Json> {
    let session_id =
        format!("session-builder-{}", &sylvia_base::hash::sha256_hex(p.operation_id.as_bytes())[..24]);
    let (provider_id, model_id) = chat_model(ctx, p.provider_id, p.model_id)?;
    let start = crate::chat_start::chat_start_for(ctx, "builder", &provider_id, &model_id, &choice).await?;
    let replayed = crate::chat_start::session_exists(ctx, &session_id).await?;
    let display_name = p.display_name.get()?.unwrap_or_else(|| "New chat".to_owned());
    let chat = ctx
        .store
        .call(move |store| store.create_builder_chat(&session_id, &provider_id, &model_id, &display_name))
        .await
        .map_err(store_error)?;
    started_builder_chat(ctx, &chat, &start, replayed).await
}

/// A new chat's model: both ids given, or else both from Settings' default model (a missing or
/// non-object default refuses).
fn chat_model(
    ctx: &DispatchContext,
    provider_id: Option<String>,
    model_id: Option<String>,
) -> CodedResult<(String, String)> {
    if let (Some(provider_id), Some(model_id)) = (provider_id, model_id) {
        return Ok((provider_id, model_id));
    }
    let path = crate::commands::provider_config::config_path(ctx);
    let settings = crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::provider_settings(sources, &path)
    })?;
    let settings = sylvia_provider::config::reply_json(&settings)
        .map_err(crate::commands::provider_config::config_error)?;
    let Some(Json::Object(default)) = settings.get("default_model") else {
        return Err(CodedError::rejected("Configure a default model before creating a chat"));
    };
    Ok((
        String::read(default.get("provider_id"), "provider_id")?,
        String::read(default.get("model_id"), "model_id")?,
    ))
}

params! {
    pub(crate) struct StartImportRepair {
        provider_id: Option<String>, model_id: Option<String>, repair_id: Later<String>,
        operation_id: Later<String>,
    }
}

/// A Builder repair chat for a failed import the player chose to fix. Its model is chosen as
/// `create_builder_chat` chooses one and its start settings are resolved first; the chat index
/// is read before the start, so a chat already in it is a replay, answered unchanged.
/// `repair_id` and `operation_id` are read last.
pub(crate) async fn handle_start_import_repair(
    ctx: &DispatchContext,
    p: StartImportRepair,
    choice: ChatChoice,
) -> CodedResult<Json> {
    let (provider_id, model_id) = chat_model(ctx, p.provider_id, p.model_id)?;
    let start = crate::chat_start::chat_start_for(ctx, "builder", &provider_id, &model_id, &choice).await?;
    let existing: Vec<String> = {
        let _operation = super::operation(ctx)?;
        let chats = ctx.store.call(|store| store.builder_chat_index()).await.map_err(store_error)?;
        chats.iter().map(|chat| chat.session().fields().session_id.clone()).collect()
    };
    let repair_id = p.repair_id.get()?;
    let operation_id = p.operation_id.get()?;
    let chat = sylvia_app::import_repair_sessions::start_import_repair_chat(
        &ctx.store,
        &ctx.storage_root,
        &repair_id,
        &operation_id,
        &provider_id,
        &model_id,
    )
    .await
    .map_err(store_error)?;
    let replayed = existing.contains(&chat.session().fields().session_id);
    started_builder_chat(ctx, &chat, &start, replayed).await
}

params! {
    pub(crate) struct RenameBuilderChat { session_id: String, display_name: String }
}

/// A manual rename. The store operation holds the session lane.
pub(crate) async fn handle_rename_builder_chat(
    ctx: &DispatchContext,
    p: RenameBuilderChat,
) -> CodedResult<Json> {
    let chat =
        ctx.store.rename_builder_chat(&p.session_id, &p.display_name, false).await.map_err(store_error)?;
    Ok(builder_chat_value(&chat))
}

params! {
    pub(crate) struct DeleteBuilderChat { session_id: String, confirmation: String }
}

/// The store operation checks the chat's identity and exact confirmation and takes its owner
/// lane without waiting.
pub(crate) async fn handle_delete_builder_chat(
    ctx: &DispatchContext,
    p: DeleteBuilderChat,
) -> CodedResult<Json> {
    let repair = repair_of(ctx, &p.session_id).await;
    let chat = ctx.store.delete_builder_chat(&p.session_id, &p.confirmation).await.map_err(store_error)?;
    end_repair_of(ctx, &p.session_id, repair).await?;
    Ok(builder_chat_value(&chat))
}

params! {
    pub(crate) struct BuilderChatSession { session_id: String }
}

/// The repair the chat was opened for, if it was opened for one. A chat that can't be read is the
/// command's own refusal to give.
async fn repair_of(ctx: &DispatchContext, session_id: &str) -> Option<RepairContext> {
    RepairContext::of_chat(&ctx.store, session_id).await.ok().flatten()
}

/// End the repair of a chat that was just archived or deleted, unless it is over already.
async fn end_repair_of(
    ctx: &DispatchContext,
    session_id: &str,
    repair: Option<RepairContext>,
) -> CodedResult<()> {
    let Some(repair) = repair else { return Ok(()) };
    sylvia_app::campaign_repair_apply::end_repair(&ctx.store, &ctx.storage_root, session_id, &repair)
        .await
        .map_err(store_error)
}

/// Archive a Builder chat, or restore it. Archiving a repair chat ends its repair and unlocks the
/// campaign, unchanged; a restart between the two ends it at start-up.
pub(crate) async fn handle_archive_builder_chat(
    ctx: &DispatchContext,
    p: BuilderChatSession,
    archived: bool,
) -> CodedResult<Json> {
    let repair = if archived { repair_of(ctx, &p.session_id).await } else { None };
    let chat = set_archived(ctx, p.session_id, archived).await?;
    end_repair_of(ctx, &p.session_id, repair).await?;
    Ok(chat)
}

/// Archive or restore a Builder chat. The loop refuses while the chat has admitted or queued
/// work and holds its state across the write; the write runs on a blocking thread so no runtime
/// worker waits under the lock.
async fn set_archived(ctx: &DispatchContext, session_id: String, archived: bool) -> CodedResult<Json> {
    let session_loop = std::sync::Arc::clone(&ctx.campaign_loop);
    let store = ctx.store.clone();
    let runtime = tokio::runtime::Handle::current();
    let chat = tokio::task::spawn_blocking(move || {
        session_loop.excluding_admitted_work(&session_id, || {
            runtime.block_on(store.set_builder_chat_archived(&session_id, archived)).map_err(store_error)
        })
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))??;
    Ok(builder_chat_value(&chat))
}

/// One to eight selected local paths.
pub(crate) struct SourcePaths(Vec<std::path::PathBuf>);

impl Param for SourcePaths {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        use sylvia_store::builder_source_ingest::MAX_SOURCE_FILES;
        match value {
            Some(Json::Array(items))
                if (1..=MAX_SOURCE_FILES).contains(&items.len())
                    && items.iter().all(|item| item.as_str().is_some_and(|text| !text.is_empty())) =>
            {
                Ok(Self(items.iter().filter_map(Json::as_str).map(std::path::PathBuf::from).collect()))
            }
            _ => Err(protocol("source_paths must contain one to eight selected paths")),
        }
    }
}

params! {
    pub(crate) struct IngestBuilderSources {
        session_id: String, ingestion_id: ArtifactId, source_paths: SourcePaths,
    }
}

/// Selected local files copied into the Builder's workspace as attached sources under the
/// session's held work, then their path-free projection saved as session evidence. A failed save
/// rolls the batch back.
pub(crate) async fn handle_ingest_builder_sources(
    ctx: &DispatchContext,
    p: IngestBuilderSources,
) -> CodedResult<Json> {
    use sylvia_store::builder_source_ingest::{ingest_builder_sources, rollback_builder_source_batch};
    let (session_id, ingestion_id, paths) = (p.session_id, p.ingestion_id.0, p.source_paths.0);
    let held = ctx.store.builder_session_work(&session_id).await.map_err(store_error)?;
    let workspace = sylvia_agent::builder::submit::builder_workspace(&ctx.storage_root, &held.context)?;
    let batch_id = ingestion_id.clone();
    let batch =
        tokio::task::spawn_blocking(move || ingest_builder_sources(&workspace, &paths, Some(&batch_id)))
            .await
            .map_err(|error| CodedError::new("internal_error", error.to_string()))?
            .map_err(store_error)?;
    let safe_sources: Vec<Json> =
        batch.sources.iter().map(|source| Json::Object(source.safe_projection())).collect();
    let mut result = JsonMap::new();
    result.insert("status".into(), "ingested".into());
    result.insert("source_count".into(), safe_sources.len().into());
    result.insert("sources".into(), Json::Array(safe_sources.clone()));
    result.insert("authoritative".into(), false.into());
    let mut content = JsonMap::new();
    content.insert("tool_name".into(), "attached_local_sources".into());
    content.insert("result".into(), Json::Object(result));
    let message_id =
        format!("builder-sources-{}", &sylvia_base::hash::sha256_hex(ingestion_id.as_bytes())[..24]);
    let appended = ctx
        .store
        .append_agent_message(
            &session_id,
            &message_id,
            sylvia_domain::session::SessionMessageKind::Evidence,
            &content,
        )
        .await;
    let message = match appended {
        Ok(message) => message,
        Err(error) => {
            let rolled = tokio::task::spawn_blocking(move || rollback_builder_source_batch(&batch)).await;
            if let Ok(Err(rollback)) = rolled {
                // A failing rollback's error replaces the save's.
                return Err(store_error(rollback));
            }
            return Err(store_error(error));
        }
    };
    drop(held);
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "ingested".into());
    reply.insert("source_count".into(), safe_sources.len().into());
    reply.insert("sources".into(), Json::Array(safe_sources));
    reply.insert("message_sequence".into(), message.sequence().into());
    Ok(Json::Object(reply))
}

/// Where the player asked for the repair.
pub(crate) struct EntryPoint(RepairEntry);

impl Param for EntryPoint {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        value
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .map(Self)
            .ok_or_else(|| CodedError::rejected(format!("{key} must be a campaign repair entry")))
    }
}

params! {
    pub(crate) struct StartCampaignRepair {
        campaign_id: String, operation_id: String, entry: EntryPoint, provider_id: Option<String>,
        model_id: Option<String>,
    }
}

async fn repair_chat(ctx: &DispatchContext, session_id: &str) -> CodedResult<BuilderChatRecord> {
    let _operation = super::operation(ctx)?;
    ctx.store
        .call(|store| store.builder_chat_index())
        .await
        .map_err(store_error)?
        .into_iter()
        .find(|chat| chat.session().fields().session_id == session_id)
        .ok_or_else(|| CodedError::rejected("The repair's chat is missing"))
}

/// Builder's repair of a saved campaign, in a new repair chat; or the campaign's open repair,
/// whose chat is answered unchanged. The reply is the chat, with the repair under `repair`.
pub(crate) async fn handle_start_campaign_repair(
    ctx: &DispatchContext,
    p: StartCampaignRepair,
    choice: ChatChoice,
) -> CodedResult<Json> {
    let (provider_id, model_id) = chat_model(ctx, p.provider_id, p.model_id)?;
    let start = crate::chat_start::chat_start_for(ctx, "builder", &provider_id, &model_id, &choice).await?;
    let replayed = sylvia_app::campaign_repair_sessions::is_repairing(&ctx.storage_root, &p.campaign_id);
    let record = sylvia_app::campaign_repair_sessions::start_campaign_repair(
        &ctx.store,
        &ctx.storage_root,
        &p.campaign_id,
        p.entry.0,
        &p.operation_id,
        &provider_id,
        &model_id,
    )
    .await
    .map_err(store_error)?;
    let chat = repair_chat(ctx, &record.session_id).await?;
    let mut value = started_builder_chat(ctx, &chat, &start, replayed).await?;
    if let Some(reply) = value.as_object_mut() {
        let repair = serde_json::to_value(&record)
            .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
        reply.insert("repair".into(), repair);
        let state = sylvia_app::campaign_repair_apply::open_repair_state(&ctx.storage_root, &record);
        let state = serde_json::to_value(state)
            .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
        reply.insert("repair_state".into(), state);
        // Builder has the chat already, so the page doesn't start it again.
        reply.insert("already_open".into(), replayed.into());
    }
    Ok(value)
}

/// The campaign list with what the campaigns' repairs left. An open repair is under `repair`: its
/// chat, whether an apply was cut short, and whether Builder has proposed a repaired version. The
/// chat is `null` when the repair's record can't be read; Cancel repair still ends such a repair.
/// `repair_backups` says that an earlier version is kept.
pub(crate) fn with_repairs(ctx: &DispatchContext, mut campaigns: Json) -> Json {
    use sylvia_app::campaign_repair_apply::{open_repair_state, read_proposal};
    use sylvia_app::campaign_repair_backups::has_backups;
    use sylvia_app::campaign_repair_sessions::{is_repairing, open_repair, repair_folder};
    let root = &ctx.storage_root;
    for entry in campaigns.as_array_mut().into_iter().flatten() {
        let Some(campaign_id) = entry.get("campaign_id").and_then(Json::as_str).map(str::to_owned) else {
            continue;
        };
        if has_backups(root, &campaign_id) {
            entry["repair_backups"] = true.into();
        }
        if !is_repairing(root, &campaign_id) {
            continue;
        }
        let open = open_repair(root, &campaign_id).ok().flatten();
        let proposed = open.as_ref().is_some_and(|open| {
            matches!(read_proposal(&repair_folder(root, &campaign_id, &open.repair_id)), Ok(Some(_)))
        });
        entry["repair"] = serde_json::json!({
            "session_id": open.as_ref().map(|open| &open.session_id),
            "state": open.as_ref().map(|open| open_repair_state(root, open)),
            "proposed": proposed,
        });
    }
    campaigns
}

params! {
    pub(crate) struct CampaignRepairReview { session_id: String }
}

/// What the repair chat shows above its message box: the repair it is for, and once Builder has
/// proposed a repaired version, Builder's summary with Sylvia's own list of what changes. `null` for
/// a chat that isn't a repair's.
pub(crate) async fn handle_campaign_repair_review(
    ctx: &DispatchContext,
    p: CampaignRepairReview,
) -> CodedResult<Json> {
    use sylvia_app::campaign_repair_apply::{open_repair_state, read_proposal};
    use sylvia_app::campaign_repair_sessions::{open_repair, workspace, ORIGINAL, PRIVATE_RECORDS};
    let Some(repair) = RepairContext::of_chat(&ctx.store, &p.session_id).await.map_err(store_error)? else {
        return Ok(Json::Null);
    };
    let failure = |error: String| CodedError::new("campaign_repair_unreadable", error);
    let mut reply = serde_json::json!({
        "campaign_id": repair.campaign_id, "open": repair.is_open(&ctx.storage_root), "state": null,
        "proposal": null,
    });
    if reply["open"] != true {
        return Ok(reply);
    }
    if let Some(campaign_id) = &repair.campaign_id {
        let open = open_repair(&ctx.storage_root, campaign_id).ok().flatten();
        let state = open.map(|open| open_repair_state(&ctx.storage_root, &open));
        reply["state"] = serde_json::json!(state);
    }
    let folder = repair.folder(&ctx.storage_root);
    let copy = workspace(&ctx.storage_root, &p.session_id);
    let Some(proposal) = read_proposal(&folder).map_err(|error| failure(error.to_string()))? else {
        return Ok(reply);
    };
    // A large campaign takes a moment to compare, so it doesn't hold up other commands.
    let review = tokio::task::spawn_blocking(move || {
        sylvia_app::campaign_repair_review::repair_review(
            &folder.join(ORIGINAL),
            &copy,
            &folder.join(PRIVATE_RECORDS),
        )
    })
    .await
    .map_err(|error| failure(error.to_string()))?
    .map_err(|error| failure(error.to_string()))?;
    reply["proposal"] = serde_json::json!({
        "summary": proposal.summary, "changes": review.changes, "notes": review.notes,
    });
    Ok(reply)
}

params! {
    pub(crate) struct CancelCampaignRepair { campaign_id: String }
}

params! {
    pub(crate) struct ApplyCampaignRepair { campaign_id: String }
}

/// Apply the campaign's open repair once the player confirms Builder's proposal: Sylvia reruns
/// the check, keeps the original as the backup, swaps the repaired copy in and unlocks the
/// campaign, then archives the repair chat as the record of what was done.
pub(crate) async fn handle_apply_campaign_repair(
    ctx: &DispatchContext,
    p: ApplyCampaignRepair,
) -> CodedResult<Json> {
    use sylvia_app::campaign_repair_sessions::open_repair;
    if let Ok(Some(open)) = open_repair(&ctx.storage_root, &p.campaign_id) {
        refuse_while_builder_works(ctx, &open.session_id)?;
    }
    let applied = sylvia_app::campaign_repair_apply::apply_campaign_repair(
        &ctx.store,
        &ctx.storage_root,
        &p.campaign_id,
    )
    .await
    .map_err(store_error)?;
    applied_reply(ctx, &applied.session_id, &applied).await
}

/// Applying a repair while Builder still works on the copy would race its edits.
fn refuse_while_builder_works(ctx: &DispatchContext, session_id: &str) -> CodedResult<()> {
    ctx.campaign_loop.assert_idle(session_id).map_err(|_| {
        CodedError::new(
            "builder_chat_work_in_progress",
            "Builder is still working on this repair. Wait for it to finish, or stop it, then apply again",
        )
        .with_error_type("CommandRejected")
    })
}

/// The reply of a repair that was applied. Its chat is archived as the record of what was done; the
/// repair stands whether or not that succeeds.
async fn applied_reply(
    ctx: &DispatchContext,
    session_id: &str,
    applied: &impl serde::Serialize,
) -> CodedResult<Json> {
    let _ = set_archived(ctx, session_id.to_owned(), true).await;
    serde_json::to_value(applied).map_err(|error| CodedError::new("internal_error", error.to_string()))
}

params! {
    pub(crate) struct CampaignFileRepairOffer { recovery_id: String }
}

/// The campaign file the import `recovery_id` refused, when Fix with Builder can work on it, or
/// `null`.
pub(crate) async fn handle_campaign_file_repair_offer(
    ctx: &DispatchContext,
    p: CampaignFileRepairOffer,
) -> CodedResult<Json> {
    serde_json::to_value(sylvia_app::campaign_file_repair::offered(&ctx.storage_root, &p.recovery_id))
        .map_err(|error| CodedError::new("internal_error", error.to_string()))
}

params! {
    pub(crate) struct StartCampaignFileRepair {
        recovery_id: String, operation_id: String, provider_id: Option<String>, model_id: Option<String>,
    }
}

/// Builder's repair of the campaign file the import `recovery_id` refused, in a new repair chat.
/// The reply is the chat, with the repair's context under `repair`.
pub(crate) async fn handle_start_campaign_file_repair(
    ctx: &DispatchContext,
    p: StartCampaignFileRepair,
    choice: ChatChoice,
) -> CodedResult<Json> {
    let (provider_id, model_id) = chat_model(ctx, p.provider_id, p.model_id)?;
    let start = crate::chat_start::chat_start_for(ctx, "builder", &provider_id, &model_id, &choice).await?;
    let (context, session_id) = sylvia_app::campaign_file_repair::start_campaign_file_repair(
        &ctx.store,
        &ctx.storage_root,
        &p.recovery_id,
        &p.operation_id,
        &provider_id,
        &model_id,
    )
    .await
    .map_err(store_error)?;
    let chat = repair_chat(ctx, &session_id).await?;
    let mut value = started_builder_chat(ctx, &chat, &start, false).await?;
    if let Some(reply) = value.as_object_mut() {
        let repair = serde_json::to_value(&context)
            .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
        reply.insert("repair".into(), repair);
    }
    Ok(value)
}

params! {
    pub(crate) struct ApplyCampaignFileRepair { session_id: String }
}

/// Import the repaired copy of a campaign file as a new campaign, once the player confirms
/// Builder's proposal, then archive the repair chat.
pub(crate) async fn handle_apply_campaign_file_repair(
    ctx: &DispatchContext,
    p: ApplyCampaignFileRepair,
) -> CodedResult<Json> {
    refuse_while_builder_works(ctx, &p.session_id)?;
    let applied = sylvia_app::campaign_file_repair::apply_campaign_file_repair(
        &ctx.store,
        &ctx.storage_root,
        &p.session_id,
    )
    .await
    .map_err(store_error)?;
    applied_reply(ctx, &p.session_id, &applied).await
}

/// What cancelling a repair did.
#[derive(serde::Serialize)]
struct CancelledRepair {
    campaign_id: String,
    /// The repair that was open, or `None` when there was none.
    repair: Option<RepairRecord>,
    /// The repair had already been applied, so the campaign is the repaired one and its backup is
    /// kept; only the lock was removed.
    already_applied: bool,
}

/// Archive the campaign's repair chat and end its repair. A repair that wasn't applied leaves the
/// campaign as it was; one that was already applied is only unlocked. Cancelling a campaign with
/// no open repair answers `repair: null`. While Builder is working in the chat nothing changes and
/// the refusal says to stop it first; a chat that can't be archived for any other reason, one that
/// is gone say, never keeps the campaign locked.
pub(crate) async fn handle_cancel_campaign_repair(
    ctx: &DispatchContext,
    p: CancelCampaignRepair,
) -> CodedResult<Json> {
    use sylvia_app::campaign_repair_apply::{cancel_campaign_repair, CancelOutcome};
    if let Ok(Some(open)) =
        sylvia_app::campaign_repair_sessions::open_repair(&ctx.storage_root, &p.campaign_id)
    {
        match set_archived(ctx, open.session_id, true).await {
            Err(error) if error.code == "builder_chat_work_in_progress" => return Err(error),
            _ => {}
        }
    }
    let outcome =
        cancel_campaign_repair(&ctx.store, &ctx.storage_root, &p.campaign_id).await.map_err(store_error)?;
    let already_applied = matches!(outcome, CancelOutcome::AlreadyApplied(_));
    let repair = match outcome {
        CancelOutcome::NotOpen => None,
        CancelOutcome::Cancelled(open) | CancelOutcome::AlreadyApplied(open) => Some(open),
    };
    serde_json::to_value(CancelledRepair { campaign_id: p.campaign_id, repair, already_applied })
        .map_err(|error| CodedError::new("internal_error", error.to_string()))
}

params! {
    pub(crate) struct ListRepairBackups { campaign_id: String }
}

/// The versions the campaign's repairs and restores kept, newest first, under `backups`: when each
/// was made, what replaced it, its size, and whether it can be put back as it is.
pub(crate) async fn handle_list_repair_backups(
    ctx: &DispatchContext,
    p: ListRepairBackups,
) -> CodedResult<Json> {
    let backups =
        sylvia_app::campaign_repair_backups::list_backups(&ctx.store, &ctx.storage_root, &p.campaign_id)
            .await
            .map_err(store_error)?;
    Ok(serde_json::json!({"campaign_id": p.campaign_id, "backups": backups}))
}

params! {
    pub(crate) struct RestoreRepairBackup { campaign_id: String, backup_id: String, operation_id: String }
}

/// Put a kept version back as the campaign, keeping the version it replaces. One that no longer
/// passes the checks is refused in the player's words and the campaign stays as it is.
pub(crate) async fn handle_restore_repair_backup(
    ctx: &DispatchContext,
    p: RestoreRepairBackup,
) -> CodedResult<Json> {
    let restored = sylvia_app::campaign_repair_backups::restore_backup(
        &ctx.store,
        &ctx.storage_root,
        &p.campaign_id,
        &p.backup_id,
        &p.operation_id,
    )
    .await
    .map_err(store_error)?;
    serde_json::to_value(restored).map_err(|error| CodedError::new("internal_error", error.to_string()))
}

params! {
    pub(crate) struct DeleteRepairBackup { campaign_id: String, backup_id: String }
}

/// Delete a kept version for good. The page asks first; the campaign and its other versions stay.
pub(crate) async fn handle_delete_repair_backup(
    ctx: &DispatchContext,
    p: DeleteRepairBackup,
) -> CodedResult<Json> {
    sylvia_app::campaign_repair_backups::delete_backup(
        &ctx.store,
        &ctx.storage_root,
        &p.campaign_id,
        &p.backup_id,
    )
    .await
    .map_err(store_error)?;
    Ok(serde_json::json!({"campaign_id": p.campaign_id, "backup_id": p.backup_id}))
}

/// Refuse a campaign-changing command ([`crate::method::Method::writes`]) while Builder is
/// repairing the campaign it names, directly or through its session.
pub(crate) async fn refuse_while_repairing(
    ctx: &DispatchContext,
    campaign_id: Option<&Json>,
    session_id: Option<&Json>,
) -> CodedResult<()> {
    use sylvia_app::campaign_repair_sessions::{any_repairing, is_repairing, repairing_refusal};
    if !any_repairing(&ctx.storage_root) {
        return Ok(());
    }
    let campaign_id = match (campaign_id, session_id) {
        (Some(Json::String(campaign_id)), _) => Some(campaign_id.clone()),
        (_, Some(Json::String(session_id))) => {
            match ctx.store.session_context(session_id).await {
                Ok(context) => context.session.campaign_id().map(str::to_owned),
                // An unknown session is the command's own refusal to give.
                Err(_) => None,
            }
        }
        _ => None,
    };
    match campaign_id {
        Some(campaign_id) if is_repairing(&ctx.storage_root, &campaign_id) => {
            Err(repairing_refusal().rejection().expect("a rejected command is a rejection"))
        }
        _ => Ok(()),
    }
}
