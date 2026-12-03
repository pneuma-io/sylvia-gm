//! What the session command files share: the protocol refusal, the owner's session loop, and a
//! session's saved model settings as the replies show them.

use crate::dispatch_types::DispatchContext;
use std::sync::Arc;
use sylvia_agent::session_loop::campaign::CampaignSessionLoop;
use sylvia_base::{CodedError, CodedResult, Json};
use sylvia_domain::session::SessionRecordFields;
use sylvia_provider::config::Data;

/// `_MAX_USER_TEXT_CHARS`: the steering and input text limit.
pub(super) const MAX_USER_TEXT_CHARS: usize = 131_072;

/// `OwnerProtocolError(message)`.
pub(super) fn protocol(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// The owner's `CampaignSessionLoop` (lane 4). The owner builds one at launch; a context built
/// without it (a unit test) has none.
pub(crate) fn campaign_loop(ctx: &DispatchContext) -> CodedResult<&Arc<CampaignSessionLoop>> {
    ctx.campaign_loop
        .as_ref()
        .ok_or_else(|| CodedError::new("internal_error", "The session loop is not running"))
}

/// A configuration value as the JSON the handlers return.
pub(super) fn config_json(value: &Data) -> CodedResult<Json> {
    sylvia_provider::config::reply_json(value).map_err(crate::commands::provider_config::config_error)
}

/// `session_model_once_settings(config_path, session_id=...)`: a pending next-reply model as
/// `(provider_id, model_id)`, or `None`.
pub(super) fn pending_once_model(
    ctx: &DispatchContext,
    session_id: &str,
) -> CodedResult<Option<(String, String)>> {
    let path = crate::commands::provider_config::config_path(ctx);
    let session = Data::Str(session_id.to_owned());
    let pending = crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::session_model_once_settings(sources, &path, &session)
    })?;
    Ok(match config_json(&pending)? {
        Json::Object(model) => match (model.get("provider_id"), model.get("model_id")) {
            (Some(Json::String(provider)), Some(Json::String(model))) => {
                Some((provider.clone(), model.clone()))
            }
            _ => None,
        },
        _ => None,
    })
}

pub(super) fn once_pair(model: &Option<(String, String)>) -> Option<(&str, &str)> {
    model.as_ref().map(|(provider, model)| (provider.as_str(), model.as_str()))
}

/// `AuthorityOwner.session_context(session_id).session`.
pub(super) async fn session_fields(
    ctx: &DispatchContext,
    session_id: &str,
) -> CodedResult<SessionRecordFields> {
    let context =
        ctx.store.session_context(session_id).await.map_err(crate::commands::params::store_error)?;
    Ok(context.session.fields().clone())
}
