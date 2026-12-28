//! Ready campaigns, sequels and rules updates: the prepared starts, appending an adventure and
//! adopting a newer Ruleset.

use crate::chat_start::ChatChoice;
use crate::commands::params::{params, refused, store_error, Later};
use crate::dispatch_types::DispatchContext;
use sylvia_app::authority::campaign_sequels as sequels;
use sylvia_base::{CodedResult, Json, JsonMap};

params! {
    pub(crate) struct CampaignSequelContext { campaign_id: String, session_id: String }
}

pub(crate) async fn handle_campaign_sequel_context(
    ctx: &DispatchContext,
    p: CampaignSequelContext,
) -> CodedResult<Json> {
    let answer = sequels::campaign_sequel_context(&ctx.store, &p.campaign_id, &p.session_id)
        .await
        .map_err(store_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}

params! {
    pub(crate) struct PreviewCampaignSequel { campaign_id: String, session_id: String, source_id: String }
}

pub(crate) async fn handle_preview_campaign_sequel(
    ctx: &DispatchContext,
    p: PreviewCampaignSequel,
) -> CodedResult<Json> {
    let answer = sequels::preview_campaign_sequel(
        &ctx.store,
        &ctx.bundled,
        &p.campaign_id,
        &p.session_id,
        &p.source_id,
    )
    .await
    .map_err(store_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}

params! {
    pub(crate) struct AppendCampaignSequel {
        campaign_id: String, session_id: String, source_id: String, operation_id: String,
        expected_revision: i64, preview_sha256: String, review: Json,
    }
}

pub(crate) async fn handle_append_campaign_sequel(
    ctx: &DispatchContext,
    p: AppendCampaignSequel,
) -> CodedResult<Json> {
    let command = sequels::CampaignSequelAppend {
        campaign_id: p.campaign_id,
        session_id: p.session_id,
        operation_id: p.operation_id,
        source_id: p.source_id,
        expected_revision: Json::from(p.expected_revision),
        preview_sha256: p.preview_sha256,
        review: p.review,
    };
    let answer =
        sequels::append_campaign_sequel(&ctx.store, &ctx.bundled, &command).await.map_err(store_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}

/// The domain error a library function raised, as the owner replies to it.
fn domain_error(error: sylvia_domain::DomainError) -> sylvia_base::CodedError {
    store_error(sylvia_store::StoreError::from(error))
}

/// The prepared parties' public previews. A file, value, key or type error is "unavailable or
/// incompatible".
pub(crate) async fn handle_ready_campaign_catalog(ctx: &DispatchContext) -> CodedResult<Json> {
    let catalog = sylvia_app::ready_campaigns::ready_campaign_catalog(&ctx.bundled).map_err(|error| {
        let caught = error.is_value_error()
            || matches!(
                error.python_class(),
                "OSError"
                    | "FileNotFoundError"
                    | "PermissionError"
                    | "IsADirectoryError"
                    | "NotADirectoryError"
                    | "ValueError"
                    | "JSONDecodeError"
                    | "UnicodeError"
                    | "UnicodeDecodeError"
                    | "KeyError"
                    | "TypeError"
            );
        if caught {
            refused("ready_campaign_invalid", "Prepared campaigns are unavailable or incompatible")
        } else {
            domain_error(error)
        }
    })?;
    Ok(Json::Array(catalog.into_iter().map(Json::Object).collect()))
}

params! {
    pub(crate) struct CustomizeReadyCampaign {
        operation_id: String, template_id: String, expected_content_sha256: String,
    }
}

/// Editable copies of a prepared party.
pub(crate) async fn handle_customize_ready_campaign(
    ctx: &DispatchContext,
    p: CustomizeReadyCampaign,
) -> CodedResult<Json> {
    let CustomizeReadyCampaign { operation_id, template_id, expected_content_sha256 } = p;
    {
        let _operation = crate::commands::operation(ctx)?;
        let (storage_root, bundled) = (ctx.storage_root.clone(), std::sync::Arc::clone(&ctx.bundled));
        let reply = ctx
            .store
            .call(move |store| {
                Ok(sylvia_app::ready_campaigns::customize_ready_campaign(
                    store,
                    &bundled,
                    &storage_root,
                    &operation_id,
                    &template_id,
                    &expected_content_sha256,
                ))
            })
            .await
            .map_err(store_error)?
            .map_err(domain_error)?;
        Ok(Json::Object(reply))
    }
}

params! {
    pub(crate) struct StartReadyCampaign {
        operation_id: String, template_id: String, expected_content_sha256: String, provider_id: String,
        model_id: String, display_name: Later<String>,
    }
}

/// A started copy of a prepared campaign. The Game Master's chat choices are settled before
/// anything is created (`display_name` is read after them) and applied once the copy is ready.
pub(crate) async fn handle_start_ready_campaign(
    ctx: &DispatchContext,
    p: StartReadyCampaign,
    choice: ChatChoice,
) -> CodedResult<Json> {
    let start = crate::chat_start::chat_start_for(ctx, "dm", &p.provider_id, &p.model_id, &choice).await?;
    let request = sylvia_app::ready_campaigns::ReadyStart {
        display_name: p.display_name.get()?,
        operation_id: p.operation_id,
        template_id: p.template_id,
        expected_content_sha256: p.expected_content_sha256,
        provider_id: p.provider_id,
        model_id: p.model_id,
    };
    let mut result = sylvia_app::ready_campaigns::start_ready_campaign(
        &ctx.store,
        &ctx.bundled,
        &ctx.storage_root,
        &request,
    )
    .await
    .map_err(store_error)?;
    // A model capability warning returns before any Game Master chat exists.
    let ready = result.get("local_ready").is_some_and(|ready| ready == &Json::Bool(true));
    if let (true, Some(Json::String(session_id))) = (ready, result.get("dm_session_id").cloned()) {
        crate::chat_start::apply_chat_start(ctx, &session_id, &start).await?;
        result.insert("chat_start".into(), crate::chat_start::chat_start_projection(&start));
    }
    Ok(Json::Object(result))
}

/// An activation result's reply: its fields in declaration order, the status as its value.
pub(super) fn activation_value(result: &sylvia_domain::package_library::ActivationResult) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.clone().into());
    value.insert("activation_id".into(), result.activation_id.clone().into());
    value.insert("status".into(), result.status.as_str().into());
    value.insert("old_lock_id".into(), result.old_lock_id.clone().into());
    value.insert("new_lock_id".into(), result.new_lock_id.clone().into());
    value.insert("resulting_revision".into(), result.resulting_revision.into());
    value.insert("payload_sha256".into(), result.payload_sha256.clone().into());
    value.insert("replayed".into(), result.replayed.into());
    value.insert("resolution".into(), result.resolution.clone().into());
    Json::Object(value)
}

/// The installed snapshots this campaign may adopt, the bundled update first.
pub(crate) async fn handle_campaign_rules_update_options(
    ctx: &DispatchContext,
    p: sylvia_commands::campaign_reads::CampaignId,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::campaign_rules_update_options;
    campaign_rules_update_options(&ctx.store, &ctx.bundled, &p.campaign_id)
        .await
        .map(Json::Object)
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)
}

params! {
    pub(crate) struct PreviewCampaignRulesUpdate { campaign_id: String, candidate_id: String }
}

/// The reviewed changes and conflicts of one candidate.
pub(crate) async fn handle_preview_campaign_rules_update(
    ctx: &DispatchContext,
    p: PreviewCampaignRulesUpdate,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::{
        preview_campaign_rules_update, rules_came_with_sylvia,
    };
    let previewed: Result<Json, sylvia_app::authority::actions::ActionError> = async {
        let mut preview = preview_campaign_rules_update(&ctx.store, &p.campaign_id, &p.candidate_id).await?;
        // Who can put right a character the new rules couldn't bring along: the Builder, or us.
        if let Some(Json::Object(saved)) = preview.get_mut("saved_values") {
            let shipped = rules_came_with_sylvia(&ctx.store, &ctx.bundled, &p.candidate_id).await?;
            saved.insert("came_with_sylvia".into(), shipped.into());
        }
        Ok(Json::Object(preview))
    }
    .await;
    previewed.map_err(sylvia_app::authority::actions::ActionError::into_coded)
}

params! {
    pub(crate) struct AdoptCampaignRulesUpdate {
        campaign_id: String, candidate_id: String, activation_id: String, expected_revision: i64,
        expected_lock_id: String, confirmation: String,
    }
}

/// The reviewed adoption of one candidate.
pub(crate) async fn handle_adopt_campaign_rules_update(
    ctx: &DispatchContext,
    p: AdoptCampaignRulesUpdate,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::{adopt_campaign_rules_update, RulesUpdateAdoption};
    let adoption = RulesUpdateAdoption {
        campaign_id: &p.campaign_id,
        candidate_id: &p.candidate_id,
        activation_id: &p.activation_id,
        expected_revision: p.expected_revision,
        expected_lock_id: &p.expected_lock_id,
        confirmation: &p.confirmation,
    };
    adopt_campaign_rules_update(&ctx.store, &adoption)
        .await
        .map(|result| activation_value(&result))
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)
}
