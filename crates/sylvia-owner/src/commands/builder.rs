//! Builder chat commands.

use crate::chat_start::{ChatChoice, ChatStart};
use crate::commands::params::{params, protocol, store_error, ArtifactId, Later, Param};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::session::{BuilderChatRecord, SessionRecord};

/// A session record's reply: its fields in declaration order, enums by value.
pub(crate) fn session_record_value(record: &SessionRecord) -> Json {
    let fields = record.fields();
    let mut value = JsonMap::new();
    value.insert("session_id".into(), fields.session_id.clone().into());
    value.insert("campaign_id".into(), fields.campaign_id.clone().into());
    value.insert("role".into(), fields.role.as_str().into());
    value.insert("provider_id".into(), fields.provider_id.clone().into());
    value.insert("model_id".into(), fields.model_id.clone().into());
    value.insert("status".into(), fields.status.as_str().into());
    value.insert("parent_session_id".into(), fields.parent_session_id.clone().into());
    value.insert("selected_skill".into(), fields.selected_skill.clone().into());
    value.insert("scope".into(), Json::Array(fields.scope.iter().cloned().map(Json::from).collect()));
    value.insert("reasoning_effort".into(), fields.reasoning_effort.clone().into());
    value.insert("reasoning_effort_once".into(), fields.reasoning_effort_once.clone().into());
    Json::Object(value)
}

pub(crate) fn builder_chat_value(chat: &BuilderChatRecord) -> Json {
    let mut value = JsonMap::new();
    value.insert("session".into(), session_record_value(chat.session()));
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
    let chat = ctx.store.delete_builder_chat(&p.session_id, &p.confirmation).await.map_err(store_error)?;
    Ok(builder_chat_value(&chat))
}

params! {
    pub(crate) struct BuilderChatSession { session_id: String }
}

/// Archive or restore a Builder chat. The loop refuses while the chat has admitted or queued
/// work and holds its state across the write; the write runs on a blocking thread so no runtime
/// worker waits under the lock.
pub(crate) async fn handle_archive_builder_chat(
    ctx: &DispatchContext,
    p: BuilderChatSession,
    archived: bool,
) -> CodedResult<Json> {
    let session_id = p.session_id;
    let session_loop = std::sync::Arc::clone(crate::commands::sessions::common::campaign_loop(ctx)?);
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

#[cfg(test)]
mod tests {
    use super::*;
    use sylvia_domain::authority::WriterRole;
    use sylvia_domain::session::{SessionRecordFields, SessionStatus};

    fn text(value: &Json) -> Option<String> {
        value.as_str().map(str::to_owned)
    }

    /// Rebuild a Builder chat from its recorded reply.
    fn chat_from(value: &Json) -> BuilderChatRecord {
        let session = &value["session"];
        let fields = SessionRecordFields {
            session_id: text(&session["session_id"]).unwrap(),
            campaign_id: text(&session["campaign_id"]),
            role: WriterRole::parse(session["role"].as_str().unwrap()).unwrap(),
            provider_id: text(&session["provider_id"]).unwrap(),
            model_id: text(&session["model_id"]).unwrap(),
            status: SessionStatus::parse(session["status"].as_str().unwrap()).unwrap(),
            parent_session_id: text(&session["parent_session_id"]),
            selected_skill: text(&session["selected_skill"]),
            scope: session["scope"].as_array().unwrap().iter().filter_map(text).collect(),
            reasoning_effort: text(&session["reasoning_effort"]),
            reasoning_effort_once: text(&session["reasoning_effort_once"]),
        };
        BuilderChatRecord::new(
            SessionRecord::new(fields).unwrap(),
            value["display_name"].as_str().unwrap(),
            value["created_ordinal"].as_i64().unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn builder_chats_keep_their_field_order() {
        // The recorded run of the Builder chat operations.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/sylvia-store/tests/vectors/sessions/session_runs.json");
        let runs: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let run = &runs["runs"]["builder_chats"];
        let mut checked = 0;
        for (operation, outcome) in
            run["operations"].as_array().unwrap().iter().zip(run["outcomes"].as_array().unwrap())
        {
            if operation["op"] != "builder_chat_index" {
                continue;
            }
            let chats = outcome["ok"].as_array().unwrap();
            for chat in chats {
                assert_eq!(builder_chat_value(&chat_from(chat)).to_string(), chat.to_string());
                checked += 1;
            }
        }
        assert!(checked >= 2, "the run lists Builder chats");
    }

    #[test]
    fn renamed_and_deleted_chats_reply_in_field_order() {
        // The records the recorded run returned from a rename and a delete: the handlers'
        // replies. The owner session `builder-chat-edit` covers the refusals, and
        // `builder-chat-create` a rename and a delete of real chats.
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/sylvia-store/tests/vectors/sessions/session_runs.json");
        let runs: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let run = &runs["runs"]["builder_chats"];
        let mut checked = std::collections::BTreeMap::new();
        for (operation, outcome) in
            run["operations"].as_array().unwrap().iter().zip(run["outcomes"].as_array().unwrap())
        {
            let op = operation["op"].as_str().unwrap();
            if !matches!(op, "rename_builder_chat" | "delete_builder_chat") {
                continue;
            }
            if let Some(chat) = outcome.get("ok") {
                assert_eq!(builder_chat_value(&chat_from(chat)).to_string(), chat.to_string());
                *checked.entry(op).or_insert(0) += 1;
            }
        }
        assert_eq!(checked.get("rename_builder_chat"), Some(&3));
        assert_eq!(checked.get("delete_builder_chat"), Some(&1));
    }
}
