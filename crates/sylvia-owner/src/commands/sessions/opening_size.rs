//! `opening_size`: whether a campaign's opening fits its Game Master's model, before it is sent.

use super::run_control::{admitted_dm_campaign_plan, dm_adapter, session_provider};
use crate::commands::params::{params, store_error};
use crate::dispatch_types::DispatchContext;
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;
use sylvia_agent::provider_session::context::SessionProviderInput;
use sylvia_agent::session_loop::ProviderControl;
use sylvia_base::{CodedError, CodedResult, Json};
use sylvia_domain::authority::WriterRole;
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind};
use sylvia_provider::small_window::before_start;
use sylvia_provider::types::ModelInfo;

params! {
    pub(crate) struct OpeningSize { campaign_id: String, session_id: String }
}

/// How long a local model's server may take to say what it has loaded. A player is looking at the
/// card, and a size that comes later than this is asked for again.
const SERVER_ANSWERS_WITHIN: Duration = Duration::from_secs(5);

/// The window and the size of the opening request that `start_dm_session` would send now, with the
/// sentence the player reads when it is too large. `{"unread": true}` when a local model's server
/// doesn't say which window it loaded, whether it is silent or answers without a size.
/// `{"unread": true, "asks": false}` when a model at home was saved as another kind of connection
/// and has no limit set: Sylvia has nothing to ask such a server. `null` when there is no window to
/// compare: nobody has declared a hosted model's window, or the model's own runtime manages it.
///
/// Nothing is saved, and nothing of the campaign is sent. A local model's server is asked which
/// models it has and how large a window it loaded, as before every reply.
pub(crate) async fn handle_opening_size(ctx: &DispatchContext, p: OpeningSize) -> CodedResult<Json> {
    let OpeningSize { campaign_id, session_id } = p;
    let context = ctx.store.session_context(&session_id).await.map_err(store_error)?;
    if context.session.role() != WriterRole::Dm || context.session.campaign_id() != Some(campaign_id.as_str())
    {
        return Err(CodedError::rejected("Campaign start session authority does not match"));
    }
    let asked = session_provider(ctx, &context.session, "opening_size");
    let provider = tokio::time::timeout(SERVER_ANSWERS_WITHIN, asked).await.map_err(|_| {
        CodedError::new("provider_unavailable", "The model's server did not say what it has loaded")
    })??;
    // A size the player typed in stands without the server.
    let typed = provider.model_info().and_then(|model| model.configured_context_window).is_some();
    let local = provider.model_info().is_some_and(ModelInfo::local_server);
    let at_home = ctx.providers.at_home_address(&context.session.fields().model_id);
    if !typed && !ctx.providers.window_was_read(&context.session.fields().model_id) {
        return Ok(json!({"unread": true}));
    }
    let (plan_text, plan) = admitted_dm_campaign_plan(ctx, &campaign_id, &session_id).await?;
    let adapter = Arc::into_inner(dm_adapter(ctx, provider, plan_text, plan)?)
        .ok_or_else(|| CodedError::rejected("The Game Master is busy"))?
        // Its own identity, so measuring draws none from the campaign's.
        .with_ledger_ids(Arc::new(|| "opening-size".to_owned()));
    // The start event the opening saves first, without saving it.
    let mut messages = context.messages;
    let next = messages.iter().map(SessionMessage::sequence).max().unwrap_or(0) + 1;
    let start = json!({"kind": "campaign_start", "event": "campaign_start"});
    messages.push(
        SessionMessage::new(
            &session_id,
            next,
            "opening-size-start",
            SessionMessageKind::Evidence,
            &start,
            None,
        )
        .map_err(|error| CodedError::rejected(error.message()))?,
    );
    let input = SessionProviderInput::new(
        context.session.clone(),
        SessionContext { session: context.session, messages },
        Vec::new(),
        Arc::new(ProviderControl::new()),
    );
    let Some(size) = Arc::new(adapter).opening_size(&input).await? else {
        return Ok(if local {
            json!({"unread": true})
        } else if at_home {
            json!({"unread": true, "asks": false})
        } else {
            Json::Null
        });
    };
    Ok(json!({
        "window": size.window,
        "needed": size.needed,
        "too_large": size.too_large(),
        "sentence": before_start(size.window, size.needed),
    }))
}
