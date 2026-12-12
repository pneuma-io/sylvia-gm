//! Ready campaigns, sequels and rules updates: the prepared starts, appending an adventure and
//! adopting a newer Ruleset. Python: `interfaces/commands/campaigns.py`.

use crate::commands::params::{required, required_nonnegative_int, store_error};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// `handle_append_campaign_sequel`, for `campaign_sequel_context`, `preview_campaign_sequel` and
/// `append_campaign_sequel`: `campaign_id` and `session_id`, then the context; or `source_id` and
/// the preview; or the append's own arguments in Python's keyword order, on lane 3's
/// `campaign_sequels`.
pub async fn handle_append_campaign_sequel(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_sequels::{
        append_campaign_sequel, campaign_sequel_context, preview_campaign_sequel, CampaignSequelAppend,
    };
    let campaign_id = required(params, "campaign_id")?;
    let session_id = required(params, "session_id")?;
    let answer = if method == crate::method::Method::CampaignSequelContext {
        campaign_sequel_context(&ctx.store, &campaign_id, &session_id).await
    } else {
        let source_id = required(params, "source_id")?;
        if method == crate::method::Method::PreviewCampaignSequel {
            preview_campaign_sequel(&ctx.store, &ctx.bundled, &campaign_id, &session_id, &source_id).await
        } else {
            let operation_id = required(params, "operation_id")?;
            let expected_revision = required_nonnegative_int(params, "expected_revision")?;
            let preview_sha256 = required(params, "preview_sha256")?;
            let command = CampaignSequelAppend {
                campaign_id,
                session_id,
                operation_id,
                source_id,
                expected_revision: Json::from(expected_revision),
                preview_sha256,
                review: params.get("review").cloned().unwrap_or(Json::Null),
            };
            append_campaign_sequel(&ctx.store, &ctx.bundled, &command).await
        }
    }
    .map_err(store_error)?;
    crate::owner_json::json_value(&Json::Object(answer))
}

/// The domain error a library function raised, as the owner replies to it.
fn domain_error(error: sylvia_domain::DomainError) -> sylvia_base::CodedError {
    store_error(sylvia_store::StoreError::from(error))
}

/// `handle_ready_campaign_catalog`: the prepared parties' public previews
/// (`ready_campaign_catalog()`). An `OSError`, `ValueError`, `KeyError` or `TypeError` is
/// "unavailable or incompatible".
pub async fn handle_ready_campaign_catalog(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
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
            sylvia_base::CodedError::new(
                "ready_campaign_invalid",
                "Prepared campaigns are unavailable or incompatible",
            )
            .with_error_type("CommandRejected")
        } else {
            domain_error(error)
        }
    })?;
    Ok(Json::Array(catalog.into_iter().map(Json::Object).collect()))
}

/// `handle_customize_ready_campaign`, for `customize_ready_campaign` and
/// `start_ready_campaign`: editable copies of a prepared party, or a started copy of the
/// campaign. The start settles the Game Master's chat choices before anything is created
/// (`display_name` is read after them, as in Python) and applies them once the copy is ready.
pub async fn handle_customize_ready_campaign(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let template_id = required(params, "template_id")?;
    let expected_content_sha256 = required(params, "expected_content_sha256")?;
    if method == crate::method::Method::CustomizeReadyCampaign {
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
        return Ok(Json::Object(reply));
    }
    let provider_id = required(params, "provider_id")?;
    let model_id = required(params, "model_id")?;
    let start = crate::chat_start::chat_start_for(ctx, "dm", &provider_id, &model_id, params).await?;
    let request = sylvia_app::ready_campaigns::ReadyStart {
        operation_id,
        template_id,
        expected_content_sha256,
        display_name: required(params, "display_name")?,
        provider_id,
        model_id,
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

/// `ActivationResult` as `_json_value` writes a dataclass: its fields in declaration order,
/// the status as its value.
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

/// `handle_campaign_rules_update_options`: the installed snapshots this campaign may adopt,
/// through lane 3's `campaign_rules_update_options` (which first offers the bundled update).
pub async fn handle_campaign_rules_update_options(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::campaign_rules_update_options;
    let campaign_id = required(params, "campaign_id")?;
    campaign_rules_update_options(&ctx.store, &ctx.bundled, &campaign_id)
        .await
        .map(Json::Object)
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)
}

/// `handle_preview_campaign_rules_update`: the reviewed changes and conflicts of one candidate.
pub async fn handle_preview_campaign_rules_update(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::preview_campaign_rules_update;
    let campaign_id = required(params, "campaign_id")?;
    let candidate_id = required(params, "candidate_id")?;
    preview_campaign_rules_update(&ctx.store, &campaign_id, &candidate_id)
        .await
        .map(Json::Object)
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)
}

/// `handle_adopt_campaign_rules_update`: the arguments in Python's keyword order, then the
/// reviewed adoption.
pub async fn handle_adopt_campaign_rules_update(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_app::authority::campaign_rules_update::{adopt_campaign_rules_update, RulesUpdateAdoption};
    let campaign_id = required(params, "campaign_id")?;
    let candidate_id = required(params, "candidate_id")?;
    let activation_id = required(params, "activation_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let expected_lock_id = required(params, "expected_lock_id")?;
    let confirmation = required(params, "confirmation")?;
    let adoption = RulesUpdateAdoption {
        campaign_id: &campaign_id,
        candidate_id: &candidate_id,
        activation_id: &activation_id,
        expected_revision,
        expected_lock_id: &expected_lock_id,
        confirmation: &confirmation,
    };
    adopt_campaign_rules_update(&ctx.store, &adoption)
        .await
        .map(|result| activation_value(&result))
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)
}
