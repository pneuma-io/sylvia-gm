//! Session reads: resuming an agent session, its context and history pages, and the narration
//! attempt status.

use super::common::{config_json, once_pair, pending_once_model};
use super::run_control::SessionId;
use crate::commands::params::{params, store_error};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_commands::session_reads::{history_page, shown_messages, SessionHistoryPage};
use sylvia_provider::config::Data;

/// One explicitly selected stopped writer session made active again.
pub(crate) async fn handle_resume_agent_session(ctx: &DispatchContext, p: SessionId) -> CodedResult<Json> {
    let session_id = p.session_id;
    let _operation = crate::commands::operation(ctx)?;
    let record =
        ctx.store.call(move |store| store.resume_agent_session(&session_id)).await.map_err(store_error)?;
    Ok(crate::owner_json::session_record_value(&record))
}

params! { pub(crate) struct DisplayChanges { campaign_id: String, session_id: String } }

/// What the player's page checks before reading again while a response runs, without waiting for
/// the store: the store's change counters (`sylvia_store::display_changes`), whether a live GM
/// response holds the campaign's presentation point (changes behind it do not show), whether anything
/// holds the campaign's work, which turns the player's buttons off (`busy`), and the
/// session loop's live parts of the history read, which the page takes from here.
pub(crate) async fn handle_display_changes(ctx: &DispatchContext, p: DisplayChanges) -> CodedResult<Json> {
    // Before the counters: the end of a hold moves the count, so one that ends in between is still seen.
    let busy = ctx.store.lanes().work.busy(&p.campaign_id);
    // Before the live parts: a change after this read shows at the next check.
    let changes = sylvia_store::display_changes::display_changes();
    let session_loop = &ctx.campaign_loop;
    let live = serde_json::json!({
        "run": session_loop.run_state(&p.session_id),
        "activity_progress": session_loop.activity_progress(&p.session_id).await?,
        "context_status_hint": session_loop.context_status_hint(&p.session_id),
        "provisional": session_loop.provisional_session_projection(&p.session_id),
    });
    Ok(serde_json::json!({
        "epoch": changes.epoch,
        "messages": changes.messages,
        "campaign": changes.campaign,
        "gated": changes.gated,
        "held": ctx.store.narration().presentation(&p.campaign_id).is_some(),
        "busy": busy,
        "live": live,
    }))
}

/// Which session read: the whole context, or a page of its history.
pub(crate) enum SessionRead {
    Context(SessionId),
    HistoryPage(SessionHistoryPage),
}

/// The chat's display history (a page of it for a history page, read after the activity basis
/// so a completed result includes its final prose), its private-thinking index, the loop's live
/// projections, and its reasoning, speed and model state.
pub(crate) async fn handle_session_context(ctx: &DispatchContext, read: SessionRead) -> CodedResult<Json> {
    use crate::owner_json::{json_value, session_messages_value};
    let (session_id, page) = match read {
        SessionRead::Context(p) => (p.session_id, None),
        SessionRead::HistoryPage(p) => (p.session_id, Some((p.before_sequence.0, p.limit.0))),
    };
    let session_loop = &ctx.campaign_loop;
    let activity = session_loop.builder_activity(&session_id, None).await?;
    let mut page_fields = JsonMap::new();
    let (display_session, display_messages) = if let Some((before, limit)) = page {
        let page = history_page(&ctx.host, &ctx.reads, &session_id, before, limit).await?;
        let mut fields = page.fields;
        let questions: Vec<_> = page
            .builder_question_messages
            .into_iter()
            .filter(|message| {
                sylvia_agent::builder::question_answers::builder_question_details(message.content()).is_some()
            })
            .collect();
        fields.insert("builder_question_messages".into(), session_messages_value(&questions)?);
        page_fields = fields;
        (page.session, page.messages)
    } else {
        let context = ctx.store.session_context(&session_id).await.map_err(store_error)?;
        (context.session, context.messages)
    };
    let path = crate::commands::provider_config::config_path(ctx);
    let settings = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::provider_settings(sources, &path)
    })?)?;
    let pending_value = {
        let session = Data::Str(session_id.clone());
        config_json(&crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_settings::session_model_once_settings(sources, &path, &session)
        })?)?
    };
    let pending_model = pending_once_model(ctx, &session_id)?;
    let thinking = sylvia_app::authority::narration_attempts::private_provider_index(&ctx.store, &session_id)
        .await
        .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let fields = display_session.fields().clone();
    let mut reply = JsonMap::new();
    reply.insert("session".into(), crate::owner_json::session_record_value(&display_session));
    reply.insert("messages".into(), shown_messages(&display_messages)?);
    reply.insert(
        "thinking".into(),
        Json::Array(
            thinking
                .iter()
                .map(|entry| json_value(&Json::Object(entry.clone())))
                .collect::<CodedResult<_>>()?,
        ),
    );
    for (key, value) in page_fields {
        reply.insert(key, value);
    }
    reply.insert(
        "provisional".into(),
        Json::Array(
            session_loop.provisional_session_projection(&session_id).into_iter().map(Json::Object).collect(),
        ),
    );
    reply.insert("activity".into(), activity.map_or(Json::Null, Json::Object));
    reply.insert(
        "activity_progress".into(),
        session_loop.activity_progress(&session_id).await?.map_or(Json::Null, Json::Object),
    );
    reply.insert(
        "context_status_hint".into(),
        session_loop.context_status_hint(&session_id).map_or(Json::Null, Json::String),
    );
    let choices = ctx.providers.model_choices().await?;
    reply.insert(
        "reasoning_state".into(),
        Json::Object(crate::session_reasoning::reasoning_state(
            &fields,
            &choices,
            once_pair(&pending_model),
        )?),
    );
    let saved_speed = {
        let session = Data::Str(session_id.clone());
        config_json(&crate::commands::provider_config::with_sources(|sources| {
            sylvia_provider::config::provider_settings::session_speed_settings(sources, &path, &session)
        })?)?
    };
    let choices = ctx.providers.model_choices().await?;
    reply.insert(
        "speed_state".into(),
        Json::Object(crate::session_reasoning::speed_state(
            &fields,
            &choices,
            saved_speed.as_str(),
            once_pair(&pending_model),
        )?),
    );
    let mut current = JsonMap::new();
    current.insert("provider_id".into(), fields.provider_id.clone().into());
    current.insert("model_id".into(), fields.model_id.clone().into());
    let mut model_state = JsonMap::new();
    model_state.insert("current".into(), Json::Object(current));
    model_state.insert("once".into(), pending_value);
    model_state.insert("default_model".into(), settings.get("default_model").cloned().unwrap_or(Json::Null));
    model_state.insert("chat_defaults".into(), settings.get("chat_defaults").cloned().unwrap_or(Json::Null));
    reply.insert("model_state".into(), Json::Object(model_state));
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct NarrationAttemptStatus { campaign_id: String, attempt_id: String }
}

/// `{"status"}` of one narration attempt.
pub(crate) async fn handle_narration_attempt_status(
    ctx: &DispatchContext,
    p: NarrationAttemptStatus,
) -> CodedResult<Json> {
    let status = sylvia_app::authority::narration_attempts::narration_attempt_status(
        &ctx.store,
        &p.campaign_id,
        &p.attempt_id,
    )
    .await
    .map_err(sylvia_app::authority::actions::ActionError::into_coded)?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), status.into());
    Ok(Json::Object(reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The player's buttons come back when `busy` turns false, whichever of the two held them.
    #[tokio::test]
    async fn a_campaign_is_busy_while_work_or_a_transition_holds_it() {
        let folder = std::env::temp_dir().join(format!("sylvia-page-busy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
            sylvia_store::AuthorityStore::open_for_application_owner(&database, None)
        })
        .unwrap();
        let work = store.lanes().work.clone();
        let bundled = std::sync::Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
            sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::source_root()),
        ));
        let context = DispatchContext::new("owner".into(), folder.clone(), store, bundled);
        let busy = async |campaign: &str| {
            let asked = DisplayChanges { campaign_id: campaign.into(), session_id: "session".into() };
            handle_display_changes(&context, asked).await.unwrap()["busy"].clone()
        };
        let begin =
            || work.begin("campaign", || async { Ok(sylvia_domain::authority::LifecycleState::Active) });

        assert_eq!(busy("campaign").await, false, "at rest");
        let (first, second) = (begin().await.unwrap(), begin().await.unwrap());
        assert_eq!(busy("campaign").await, true, "while work is registered");
        assert_eq!(busy("another").await, false, "only the campaign the work is on");
        drop(first);
        assert_eq!(busy("campaign").await, true, "until the last of it is over");
        drop(second);
        assert_eq!(busy("campaign").await, false, "after it");
        let transition = work.reserve_transition("campaign").await.unwrap();
        assert_eq!(busy("campaign").await, true, "during a transition");
        drop(transition);
        assert_eq!(busy("campaign").await, false, "after the transition");

        drop(context);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
        let _ = std::fs::remove_dir_all(&folder);
    }
}
