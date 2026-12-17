//! Session reads: resuming an agent session, its context and history pages, and the narration
//! attempt status.

use super::common::{config_json, once_pair, pending_once_model};
use super::run_control::SessionId;
use crate::commands::params::{params, store_error, Param};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_provider::config::Data;

/// One explicitly selected stopped writer session made active again.
pub(crate) async fn handle_resume_agent_session(ctx: &DispatchContext, p: SessionId) -> CodedResult<Json> {
    let session_id = p.session_id;
    let _operation = crate::commands::operation(ctx)?;
    let record =
        ctx.store.call(move |store| store.resume_agent_session(&session_id)).await.map_err(store_error)?;
    Ok(crate::commands::builder::session_record_value(&record))
}

params! { pub(crate) struct DisplayChanges { campaign_id: String, session_id: String } }

/// What the player's page checks before reading again while a response runs, without waiting for
/// the store: the store's change counters (`sylvia_store::display_changes`), whether a live GM
/// response holds the campaign's presentation point (changes behind it do not show), and the
/// session loop's live parts of the history read, which the page takes from here.
pub(crate) async fn handle_display_changes(ctx: &DispatchContext, p: DisplayChanges) -> CodedResult<Json> {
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
        "live": live,
    }))
}

/// A history page's `before_sequence` or `limit`, as the store reads it: an integer (not a
/// bool) passes as itself; anything else is given a value the store refuses. An integer beyond
/// 64 bits keeps its sign: a positive cursor past every sequence reads from the end, a limit past
/// 200 is refused.
fn page_integer(value: &Json, refused: i64) -> i64 {
    match value {
        Json::Number(number) if number.is_i64() => number.as_i64().unwrap_or(refused),
        Json::Number(number) if number.is_u64() => i64::MAX,
        _ => refused,
    }
}

/// A history page's `before_sequence`: none when absent or null.
pub(crate) struct PageCursor(Option<i64>);

impl Param for PageCursor {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(Self(value.filter(|value| !value.is_null()).map(|value| page_integer(value, 0))))
    }
}

/// A history page's `limit`: 50 when absent.
pub(crate) struct PageLimit(i64);

impl Param for PageLimit {
    fn read(value: Option<&Json>, _: &str) -> CodedResult<Self> {
        Ok(Self(value.map_or(50, |value| page_integer(value, 0))))
    }
}

params! {
    pub(crate) struct SessionHistoryPage { session_id: String, before_sequence: PageCursor, limit: PageLimit }
}

/// Which session read: the whole context, or a page of its history.
pub(crate) enum SessionRead {
    Context(SessionId),
    HistoryPage(SessionHistoryPage),
}

/// The history's saved TALK lines without their speakers' identities. The history keeps a line as
/// it was saved; the page takes a speaker's identity only from the player projection, which labels
/// each line as its speaker is shown now and never carries a hidden speaker's identity.
fn without_saved_speaker_identities(messages: &mut Json) {
    let Json::Array(messages) = messages else { return };
    for message in messages.iter_mut() {
        if message["kind"] != "canonical_reference" || message["content"]["event_type"] != "talk" {
            continue;
        }
        if let Some(payload) = message.pointer_mut("/content/safe_payload") {
            sylvia_domain::authority::without_speaker_identities(payload);
        }
    }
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
        let id = session_id.clone();
        let _operation = crate::commands::operation(ctx)?;
        let page = ctx
            .store
            .call(move |store| store.session_history_page(&id, before, limit))
            .await
            .map_err(store_error)?;
        let number = |value: Option<i64>| value.map_or(Json::Null, Json::from);
        let records = |records: &[JsonMap]| -> CodedResult<Json> {
            Ok(Json::Array(
                records
                    .iter()
                    .map(|record| json_value(&Json::Object(record.clone())))
                    .collect::<CodedResult<_>>()?,
            ))
        };
        page_fields.insert("next_before_sequence".into(), number(page.next_before_sequence));
        page_fields.insert("latest_sequence".into(), number(page.latest_sequence));
        page_fields.insert("latest_user_sequence".into(), number(page.latest_user_sequence));
        page_fields.insert("launch_messages".into(), session_messages_value(&page.launch_messages)?);
        page_fields.insert("latest_canonical_sequence".into(), number(page.latest_canonical_sequence));
        page_fields.insert("act_markers".into(), records(&page.act_markers)?);
        page_fields.insert(
            "campaign_ending".into(),
            match &page.campaign_ending {
                Some(ending) => json_value(&Json::Object(ending.clone()))?,
                None => Json::Null,
            },
        );
        page_fields.insert("campaign_endings".into(), records(&page.campaign_endings)?);
        let questions: Vec<_> = page
            .builder_question_messages
            .iter()
            .filter(|message| {
                sylvia_agent::builder::question_answers::builder_question_details(message.content()).is_some()
            })
            .cloned()
            .collect();
        page_fields.insert("builder_question_messages".into(), session_messages_value(&questions)?);
        // Each player character's earned level, for the story's level-up card.
        let offers = match page.session.campaign_id() {
            Some(campaign_id) => sylvia_app::authority::advancement::level_up_offers(&ctx.store, campaign_id)
                .await
                .map_err(sylvia_app::authority::actions::ActionError::into_coded)?,
            None => Vec::new(),
        };
        page_fields.insert("level_up_offers".into(), records(&offers)?);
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
    reply.insert("session".into(), crate::commands::builder::session_record_value(&display_session));
    let mut messages = session_messages_value(&display_messages)?;
    without_saved_speaker_identities(&mut messages);
    reply.insert("messages".into(), messages);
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
    use super::without_saved_speaker_identities;
    use serde_json::json;

    /// The history gives the page no speaker's identity: only the player projection does, labelled
    /// as each speaker is shown now.
    #[test]
    fn the_history_gives_no_speaker_identity() {
        let line = |speaker_id: &str, label: &str| json!({"kind": "npc_dialogue", "speaker_id": speaker_id, "speaker_label": label, "text": "Psst."});
        let mut messages = json!([
            {"kind": "canonical_reference", "canonical_sequence": 4, "content": {
                "event_type": "talk", "visibility": "player_safe",
                "safe_payload": {"text": "Unknown speaker: Psst.\n\nMara: Psst.", "response_blocks": [
                    line("smuggler", "Unknown speaker"), line("mara", "Mara")]}}},
            {"kind": "user", "canonical_sequence": null, "content": {"text": "speaker_id stays in what I wrote"}},
        ]);
        let before = messages.clone();
        without_saved_speaker_identities(&mut messages);
        let blocks = &messages[0]["content"]["safe_payload"]["response_blocks"];
        assert_eq!(
            blocks[0],
            json!({"kind": "npc_dialogue", "speaker_label": "Unknown speaker", "text": "Psst."})
        );
        assert_eq!(blocks[1], json!({"kind": "npc_dialogue", "speaker_label": "Mara", "text": "Psst."}));
        assert!(!messages.to_string().contains("smuggler"));
        assert_eq!(messages[1], before[1], "other messages are left as they are");
    }
}
