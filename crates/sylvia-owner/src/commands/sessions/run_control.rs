//! Running a session: submitting input, starting the DM, steering, stopping and retrying a turn,
//! and the narration stream commands.

use super::common::{config_json, session_only, take_next_reply_leftover, MAX_USER_TEXT_CHARS};
use super::model_settings::{selection_from_reference, switch_session_model};
use crate::commands::params::{field, params, protocol, store_error, Later, Param};
use crate::dispatch_types::DispatchContext;
use crate::leases::StreamAttachment;
use std::sync::Arc;
use sylvia_agent::session_loop::StartingLevelChoice;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_provider::config::Data;

/// Steering text within the session input limit.
pub(crate) struct SteeringText(String);

impl Param for SteeringText {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        let text = String::read(value, key)?;
        if sylvia_base::text::len(&text) > MAX_USER_TEXT_CHARS {
            return Err(protocol(&format!("{key} exceeds the session steering limit")));
        }
        Ok(Self(text))
    }
}

params! {
    pub(crate) struct SteerSession { text: SteeringText, session_id: String, message_id: String }
}

/// One steering message for the session's live run. With no live run the loop refuses it
/// (`Agent session has no active provider work`).
pub(crate) async fn handle_steer_session(ctx: &DispatchContext, p: SteerSession) -> CodedResult<Json> {
    ctx.campaign_loop.steer(&p.session_id, &p.text.0, &p.message_id).await?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "accepted".into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct InterruptStream { campaign_id: String, attempt_id: String }
}

/// Interrupt the attempt, then release its lease.
pub(crate) async fn handle_interrupt_stream(ctx: &DispatchContext, p: InterruptStream) -> CodedResult<Json> {
    let interruption = ctx.leases.interrupt_narration(&p.campaign_id, &p.attempt_id).await?;
    Ok(crate::owner_json::interruption_value(&interruption))
}

params! {
    pub(crate) struct DisconnectStream { campaign_id: String, attempt_id: String, attachment_generation: i64 }
}

/// `{"disconnect_deadline"}` for the given attachment generation.
pub(crate) async fn handle_disconnect_stream(
    ctx: &DispatchContext,
    p: DisconnectStream,
) -> CodedResult<Json> {
    let deadline =
        ctx.leases.signal_disconnect(&p.campaign_id, &p.attempt_id, Some(p.attachment_generation)).await?;
    let mut reply = JsonMap::new();
    reply.insert("disconnect_deadline".into(), crate::owner_json::float_value(deadline)?);
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct StreamHeartbeat {
        campaign_id: String, attempt_id: String, attachment_generation: Option<i64>,
    }
}

/// Renew a tracked renderer attachment lease. A beat before the attempt is admitted or after it
/// has ended is answered with its [`unattached_value`].
pub(crate) async fn handle_stream_heartbeat(ctx: &DispatchContext, p: StreamHeartbeat) -> CodedResult<Json> {
    match ctx.leases.heartbeat_narration(&p.campaign_id, &p.attempt_id, p.attachment_generation).await? {
        StreamAttachment::Attached((deadline, generation)) => attachment_value(deadline, generation),
        StreamAttachment::Pending => Ok(unattached_value(None)),
        StreamAttachment::Ended(outcome) => Ok(unattached_value(Some(&outcome))),
    }
}

params! {
    pub(crate) struct ReconnectStream {
        campaign_id: String, attempt_id: String, acknowledged_sequence: i64, attachment_generation: i64,
    }
}

/// The canonical replay and the next attachment generation. The replayed provisional tokens are
/// ignored. A reconnect after the attempt has ended is answered with its [`unattached_value`].
pub(crate) async fn handle_reconnect_stream(ctx: &DispatchContext, p: ReconnectStream) -> CodedResult<Json> {
    let (generation, acknowledged) = (Some(p.attachment_generation), p.acknowledged_sequence);
    match ctx.leases.reconnect_narration(&p.campaign_id, &p.attempt_id, acknowledged, generation).await? {
        StreamAttachment::Attached((replay, generation)) => {
            crate::owner_json::reconnected_stream_value(&replay, generation)
        }
        StreamAttachment::Pending => Ok(unattached_value(None)),
        StreamAttachment::Ended(outcome) => Ok(unattached_value(Some(&outcome))),
    }
}

/// A renewed attachment: `{"attachment_deadline", "attachment_generation"}`.
pub(crate) fn attachment_value(deadline: f64, generation: i64) -> CodedResult<Json> {
    let deadline = crate::owner_json::float_value(deadline)?;
    Ok(serde_json::json!({"attachment_deadline": deadline, "attachment_generation": generation}))
}

/// A stream heartbeat's or reconnect's answer when there was no attachment to renew, at a
/// stream's start or end: `{"status": "pending"}` before the attempt is admitted, and
/// `{"status": "ended", "outcome": ...}` (the attempt's saved status) once it has ended. A renewed
/// attachment's reply has no `status`.
pub(crate) fn unattached_value(ended: Option<&str>) -> Json {
    match ended {
        None => serde_json::json!({"status": "pending"}),
        Some(outcome) => serde_json::json!({"status": "ended", "outcome": outcome}),
    }
}

/// The DM session's admitted Plan text and structured Plan, from the latest adventure descended from its
/// handoff.
pub(super) async fn admitted_dm_campaign_plan(
    ctx: &DispatchContext,
    campaign_id: &str,
    session_id: &str,
) -> CodedResult<(String, Option<JsonMap>)> {
    let suffix = &sylvia_base::hash::sha256_hex(campaign_id.as_bytes())[..24];
    let (plan_id, handoff_id) = (format!("campaign-plan-{suffix}"), format!("builder-dm-handoff-{suffix}"));
    let admitted = || CodedError::rejected("DM session requires an admitted Builder campaign plan");
    // The Plan, the handoff and the adventures: each its own operation.
    let operation = crate::commands::operation(ctx)?;
    let plan = ctx.store.call(move |store| store.campaign_plan_hit(&plan_id)).await.map_err(store_error)?;
    drop(operation);
    let Some(plan) = plan else { return Err(admitted()) };
    let operation = crate::commands::operation(ctx)?;
    let handoff = ctx.store.call(move |store| store.handoff_hit(&handoff_id)).await.map_err(store_error)?;
    drop(operation);
    let Some(handoff) = handoff else { return Err(admitted()) };
    let (plan_fields, handoff_fields) = (plan.fields(), handoff.fields());
    if plan_fields.campaign_id != campaign_id
        || handoff_fields.campaign_id != campaign_id
        || handoff_fields.plan_id != plan_fields.plan_id
        || handoff_fields.dm_session_id != session_id
    {
        return Err(CodedError::rejected("DM session does not match the admitted campaign plan"));
    }
    let id = campaign_id.to_owned();
    let operation = crate::commands::operation(ctx)?;
    let adventures =
        ctx.store.call(move |store| store.campaign_adventures(&id)).await.map_err(store_error)?;
    drop(operation);
    if adventures.first().is_none_or(|first| first.fields().plan_id != plan_fields.plan_id) {
        return Err(CodedError::rejected("Current adventure is not descended from the admitted handoff"));
    }
    let current = adventures.last().expect("nonempty");
    let content = current.content();
    let has_text = matches!(
        content.get("campaign_plan_markdown"),
        Some(Json::String(text)) if !sylvia_base::text::strip(text).is_empty()
    );
    if !has_text {
        return Err(CodedError::rejected("Admitted campaign plan content is unavailable"));
    }
    let domain = |error: sylvia_domain::error::DomainError| {
        sylvia_app::authority::actions::ActionError::Domain(error).into_coded()
    };
    let mut structured = match content.get("campaign_plan") {
        Some(Json::Object(plan)) => Some(plan.clone()),
        _ => None,
    };
    let continuation = sylvia_domain::campaign_sequel::sequel_preparation(content).map_err(domain)?;
    if let (Some(continuation), Some(plan)) = (continuation, structured.as_mut()) {
        // This application projection is not a change to the authored or accepted Plan bytes.
        plan.insert("_app_adventure_continuation".into(), Json::Object(continuation));
    }
    let markdown = sylvia_domain::campaign_sequel::sequel_markdown(content).map_err(domain)?;
    Ok((markdown, structured))
}

/// The submit shell's ending choice: absent, or exactly `{"ending_id": text, "choice":
/// "continue"|"finish"}`.
fn ending_choice(params: &JsonMap) -> CodedResult<Option<JsonMap>> {
    let Some(value) = params.get("campaign_ending_choice").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let valid = match value {
        Json::Object(choice) => {
            let keys: std::collections::BTreeSet<&str> = choice.keys().map(String::as_str).collect();
            keys == ["choice", "ending_id"].into_iter().collect()
                && matches!(choice.get("ending_id"), Some(Json::String(_)))
                && matches!(choice.get("choice"), Some(Json::String(text)) if text == "continue" || text == "finish")
        }
        _ => false,
    };
    if !valid {
        return Err(protocol("Campaign ending choice is invalid"));
    }
    Ok(value.as_object().cloned())
}

/// The submit shell's level-up card choices: absent, or an object naming its character. The
/// owner checks the rest against the character's offer.
pub(crate) fn level_up_choice(params: &JsonMap) -> CodedResult<Option<JsonMap>> {
    let Some(value) = params.get("level_up_choice").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let valid = match value {
        Json::Object(choice) => {
            matches!(choice.get("character"), Some(Json::String(id)) if !id.is_empty())
                && sylvia_domain::package_library::canonical_json_bytes(value).len() <= 16 * 1024
        }
        _ => false,
    };
    if !valid {
        return Err(protocol("Level-up choice is invalid"));
    }
    Ok(value.as_object().cloned())
}

/// One player input to a DM session or a Builder chat. Its parameters are read as its checks
/// reach them, before the loop runs. A provider failure keeps the provider-error reply.
pub(crate) async fn handle_submit_session_input(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> crate::dispatch_types::DispatchResult {
    use crate::dispatch_types::Failure;
    use sylvia_domain::authority::WriterRole;
    let ending = ending_choice(params)?;
    let level_up = level_up_choice(params)?;
    let builder_start: bool = field(params, "builder_start")?;
    let player_action_id: Option<String> = field(params, "player_action_id")?;
    let automatic_response: bool = field(params, "automatic_response")?;
    if automatic_response && player_action_id.is_none() {
        return Err(protocol("Automatic response requires its saved player action").into());
    }
    if builder_start && player_action_id.is_some() {
        return Err(protocol("Builder start cannot respond to a gameplay action").into());
    }
    let user_text = match params.get("user_text") {
        None => String::new(),
        Some(Json::String(text)) => text.clone(),
        Some(_) => return Err(protocol("user_text must be text").into()),
    };
    let ooc_text = match params.get("ooc_text") {
        None | Some(Json::Null) => None,
        Some(Json::String(text)) => {
            Some(text.clone()).filter(|text| !sylvia_base::text::strip(text).is_empty())
        }
        Some(_) => return Err(protocol("ooc_text must be text").into()),
    };
    let blank = sylvia_base::text::strip(&user_text).is_empty();
    if blank
        && ooc_text.is_none()
        && !builder_start
        && player_action_id.is_none()
        && ending.is_none()
        && level_up.is_none()
    {
        return Err(protocol("user_text or ooc_text must be nonempty").into());
    }
    if player_action_id.is_some() && (!user_text.is_empty() || ooc_text.is_some()) {
        return Err(protocol("Action responses do not contain player speech").into());
    }
    if builder_start && (!user_text.is_empty() || ooc_text.is_some()) {
        return Err(protocol("Builder start does not accept invented player input").into());
    }
    if sylvia_base::text::len(&user_text) > MAX_USER_TEXT_CHARS {
        return Err(protocol("user_text exceeds the session input limit").into());
    }
    if ooc_text.as_deref().is_some_and(|text| sylvia_base::text::len(text) > MAX_USER_TEXT_CHARS) {
        return Err(protocol("ooc_text exceeds the session input limit").into());
    }
    let session_id: String = field(params, "session_id")?;
    let question_answers = params.get("builder_question_answers").filter(|value| !value.is_null());
    // A reply loads a Game Master's chat once, when it takes the campaign's work.
    let session = session_only(ctx, &session_id).await?;
    let mut context = None;
    if question_answers.is_some() || session.role() == WriterRole::Builder {
        context = Some(ctx.store.session_context(&session_id).await.map_err(store_error)?);
    }
    let redirect_given = redirect_requested(params.get("redirect_interruption_id"));
    if let Some(answers) = question_answers {
        if builder_start
            || player_action_id.is_some()
            || ending.is_some()
            || level_up.is_some()
            || ooc_text.is_some()
            || redirect_given
        {
            return Err(protocol("Question answers cannot be combined with other input").into());
        }
        if let Some(context) = &context {
            sylvia_agent::builder::question_answers::builder_question_answer_content(
                context, answers, &user_text,
            )?;
        }
    }
    let model_command = if ooc_text.is_none() {
        crate::commands::sessions::model_settings::model_slash_command(&user_text)?
    } else {
        None
    };
    if let Some((reference, mode)) = model_command {
        let Some(reference) = reference else {
            ctx.campaign_loop.assert_idle(&session_id)?;
            let mut reply = JsonMap::new();
            reply.insert("status".into(), "model_picker_requested".into());
            reply.insert("mode".into(), mode.into());
            return Ok(Json::Object(reply));
        };
        let (provider_id, model_id) =
            selection_from_reference(&ctx.providers.model_choices().await?, &reference)?;
        let choices = ctx.providers.model_choices().await?;
        return Ok(switch_session_model(
            ctx,
            &session_id,
            &Data::Str(provider_id),
            &Data::Str(model_id),
            mode,
            &choices,
        )
        .await?);
    }
    let role = session.role();
    if ending.is_some()
        && (role != WriterRole::Dm
            || builder_start
            || player_action_id.is_some()
            || !user_text.is_empty()
            || ooc_text.is_some()
            || redirect_given)
    {
        return Err(protocol("Ending choices require an idle GM ending without other input").into());
    }
    if level_up.is_some()
        && (role != WriterRole::Dm
            || ending.is_some()
            || builder_start
            || player_action_id.is_some()
            || !user_text.is_empty()
            || ooc_text.is_some()
            || redirect_given)
    {
        return Err(protocol("Level-up choices require an idle GM session without other input").into());
    }
    if builder_start && role != WriterRole::Builder {
        return Err(protocol("builder_start is available only to Builder sessions").into());
    }
    if role == WriterRole::Builder && ooc_text.is_some() {
        return Err(protocol("ooc_text is available only to DM sessions").into());
    }
    let turn_id = match session.campaign_id() {
        Some(_) => field(params, "turn_id")?,
        None => field::<Option<String>>(params, "turn_id")?
            .unwrap_or_else(|| format!("builder-chat-{session_id}")),
    };
    if let Some(action_id) = &player_action_id {
        let response_basis = sylvia_app::authority::player_reads::player_action_response_basis(
            &ctx.store,
            &session_id,
            action_id,
            automatic_response,
        )
        .await
        .map_err(store_error)?;
        // `response_basis["turn_id"] != turn_id`.
        if response_basis.get("turn_id") != Some(&Json::String(turn_id.clone())) {
            return Err(protocol("The saved player action belongs to another turn").into());
        }
    }
    let path = crate::commands::provider_config::config_path(ctx);
    let session_key = Data::Str(session_id.clone());
    let next_reply = take_next_reply_leftover(ctx, session.fields(), true).await?;
    let effective_fields = next_reply.fields;
    let effective_session = sylvia_domain::session::SessionRecord::new(effective_fields.clone())
        .map_err(|error| sylvia_app::authority::actions::ActionError::Domain(error).into_coded())?;
    let resolver = &ctx.providers;
    let mut provider = resolver.resolve(&effective_session).await?;
    let reads = crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone());
    let full_audit = {
        let _operation = crate::commands::operation(ctx)?;
        ctx.store.narration().admin_full_audit_enabled()
    };
    if full_audit {
        let sink_reads = reads.clone();
        provider = Arc::new(sylvia_provider::admin_audit::AdminAuditedProvider::new(
            provider,
            Arc::new(move |payload| {
                let _ = sink_reads.record_admin_full_audit(payload);
            }),
            session_id.clone(),
            effective_fields.role.as_str(),
            effective_fields.provider_id.clone(),
            effective_fields.model_id.clone(),
            if next_reply.model_applied { "once" } else { "session" },
        ));
    }
    let saved_speed = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::session_speed_settings(sources, &path, &session_key)
    })?)?;
    let bound = sylvia_provider::reasoning::bind_session_reasoning(
        provider,
        effective_fields.role.as_str(),
        effective_fields.reasoning_effort.as_deref(),
        effective_fields.reasoning_effort_once.as_deref(),
        saved_speed.as_str(),
    )?;
    let provider: Arc<dyn sylvia_provider::provider::Provider> =
        Arc::new(sylvia_provider::context_fit::context_fitted_provider(Arc::new(bound)));
    if sylvia_base::text::strip(&user_text) == "/compact" && ooc_text.is_none() {
        if role == WriterRole::Builder {
            if let Some(campaign_id) = session.campaign_id() {
                let basis =
                    sylvia_app::authority::guided::campaign_construction_basis(&ctx.store, campaign_id)
                        .await
                        .map_err(store_error)?;
                if basis.builder_session_id == session_id && basis.completion_revision.is_none() {
                    return Err(protocol(
                        "The campaign Interview keeps its exact transcript. Compaction is unavailable.",
                    )
                    .into());
                }
            }
        }
        // `compact_provider`: a Builder chat's saved history as its provider is sent it, or the
        // DM request a bare adapter (the owner and provider only) assembles.
        let messages: sylvia_agent::working_context::CompactMessages = if role == WriterRole::Builder {
            Arc::new(|input: sylvia_agent::session_loop::SessionProviderInput| {
                Box::pin(
                    async move { sylvia_agent::builder::history::provider_history(&input.history, None) },
                )
            })
        } else {
            dm_compact_messages(ctx, &provider)
        };
        let compact = sylvia_agent::working_context::compact_provider(Arc::clone(&provider), messages);
        return match field::<String>(params, "attempt_id") {
            Err(error) => Err(Failure::from(error)),
            Ok(attempt_id) => match ctx.campaign_loop.run_compaction(&session_id, &attempt_id, compact).await
            {
                Ok(()) => {
                    let mut reply = JsonMap::new();
                    reply.insert("session_id".into(), Json::from(session_id.as_str()));
                    reply.insert("status".into(), Json::from("context_compacted"));
                    reply.insert("messages".into(), Json::Array(Vec::new()));
                    reply.insert("interruption".into(), Json::Null);
                    Ok(Json::Object(reply))
                }
                Err(error) => session_run_reply(Err(error)),
            },
        };
    }
    if role == WriterRole::Builder {
        // The rest of the Builder branch.
        let context = match context {
            Some(context) => context,
            None => ctx.store.session_context(&session_id).await.map_err(store_error)?,
        };
        let owner: Arc<dyn sylvia_agent::builder::turn::BuilderOwner> =
            Arc::new(crate::builder_owner::DispatchBuilderOwner::new(ctx));
        let answers = question_answers.map(|answers| {
            answers.as_array().map_or_else(Vec::new, |items| {
                items.iter().filter_map(|item| item.as_object().cloned()).collect()
            })
        });
        let input = sylvia_agent::builder::submit::BuilderSubmitInput {
            params,
            session_id: session_id.clone(),
            turn_id: turn_id.clone(),
            user_text: user_text.clone(),
            builder_start,
            question_answers: answers,
        };
        let submitted = sylvia_agent::builder::submit::submit_builder_input(
            owner,
            &ctx.campaign_loop,
            provider,
            context,
            input,
        )
        .await;
        return match submitted {
            Ok(submitted) => {
                let mut reply = JsonMap::new();
                reply.insert("session_id".into(), Json::from(submitted.session_id));
                reply.insert("tool_calls_made".into(), serde_json::json!(submitted.tool_calls_made));
                reply.insert(
                    "messages".into(),
                    crate::owner_json::session_messages_value(&submitted.messages)?,
                );
                reply.insert("interruption".into(), Json::Null);
                Ok(Json::Object(reply))
            }
            Err(failure) => session_failure_reply(failure),
        };
    }
    if field::<bool>(params, "allow_public_web")? {
        return Err(protocol("allow_public_web is available only to Builder sessions").into());
    }
    let Some(campaign_id) = session.campaign_id() else {
        return Err(protocol("DM sessions require campaign authority").into());
    };
    let (plan_text, plan) = admitted_dm_campaign_plan(ctx, campaign_id, &session_id).await?;
    let turn_provider = Arc::clone(&provider);
    let adapter = Arc::new(
        crate::provider_adapter::provider_adapter(
            Arc::new(reads) as Arc<dyn sylvia_agent::owner_port::OpeningReads>,
            provider,
            &ctx.owner_id,
            Some(plan_text),
            plan,
            None,
            &sylvia_provider::config::env::Environment::current(),
        )?
        .with_record_warning(Arc::clone(&ctx.record_provider_warning))
        // The GM turn's owner (the loop's `OwnerReads`) and the opening preflight's ranker.
        .with_turn_owner(
            Arc::new(crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone()))
                as Arc<dyn sylvia_agent::owner_port::TurnOwner>,
            Arc::new(crate::preflight::rank_references),
        ),
    );
    let attempt_id: String = field(params, "attempt_id")?;
    let message_id: String = field(params, "message_id")?;
    let mut request = sylvia_agent::session_loop::SessionRunRequest::new(
        session_id.clone(),
        turn_id.clone(),
        attempt_id,
        message_id,
        user_text.clone(),
    );
    request.ooc_text = ooc_text.clone();
    request.campaign_ending_choice = ending.clone();
    request.level_up_choice = level_up.clone();
    request.input_kind = if player_action_id.is_some() {
        sylvia_agent::session_loop::SessionInputKind::PlayerActionResponse
    } else {
        sylvia_agent::session_loop::SessionInputKind::User
    };
    request.player_action_id = player_action_id.clone();
    request.automatic_response = automatic_response;
    request.redirect_interruption_id = field(params, "redirect_interruption_id")?;
    request.discard_interruption = field(params, "discard_interruption")?;
    let mut result = ctx.campaign_loop.run(request, adapter.for_turn(&turn_id)).await;
    if let Ok(reply) = &mut result {
        compact_between_turns(ctx, &session_id, turn_provider, reply.chat.take());
    }
    session_run_reply(result)
}

/// The DM request a bare adapter (the owner and provider only) assembles, built when the
/// compaction's provider runs.
fn dm_compact_messages(
    ctx: &DispatchContext,
    provider: &Arc<dyn sylvia_provider::provider::Provider>,
) -> sylvia_agent::working_context::CompactMessages {
    let (store, owner_id, adapter_provider) = (ctx.store.clone(), ctx.owner_id.clone(), Arc::clone(provider));
    Arc::new(move |input: sylvia_agent::session_loop::SessionProviderInput| {
        let reads = crate::owner_reads::OwnerReads::for_owner(store.clone(), owner_id.clone());
        let (provider, owner_id) = (Arc::clone(&adapter_provider), owner_id.clone());
        Box::pin(async move {
            let adapter = crate::provider_adapter::provider_adapter(
                Arc::new(reads) as Arc<dyn sylvia_agent::owner_port::OpeningReads>,
                provider,
                &owner_id,
                None,
                None,
                None,
                &sylvia_provider::config::env::Environment::current(),
            )?;
            let messages = adapter.messages_with(&input, &crate::preflight::rank_references, None).await?;
            Ok(messages.into_iter().map(|tagged| tagged.message).collect())
        })
    })
}

/// After a GM turn hands back: compact ahead of need while the player reads and types, with the
/// turn's own provider, whose token counts the turn has calibrated. The player's next input
/// cancels it; it compacts only once history has passed the between-turns line.
fn compact_between_turns(
    ctx: &DispatchContext,
    session_id: &str,
    provider: Arc<dyn sylvia_provider::provider::Provider>,
    chat: Option<Arc<sylvia_domain::session::SessionContext>>,
) {
    let messages = dm_compact_messages(ctx, &provider);
    let compact = sylvia_agent::working_context::compact_ahead_provider(provider, messages);
    let campaign_loop = Arc::clone(&ctx.campaign_loop);
    let warn = Arc::clone(&ctx.record_provider_warning);
    let session_id = session_id.to_owned();
    let attempt_id = format!("compact-ahead-{}", sylvia_agent::working_context::uuid4_hex());
    tokio::spawn(async move {
        if let Err(failure) = campaign_loop.run_maintenance(&session_id, &attempt_id, compact, chat).await {
            let reason = match failure {
                sylvia_agent::session_loop::SessionFailure::Turn(
                    sylvia_agent::provider_turn::TurnFailure::Provider(error),
                ) => error.category().as_str().to_owned(),
                _ => "local".to_owned(),
            };
            warn(&format!(
                "Compaction between turns did not finish ({reason}); the next request compacts if it must."
            ));
        }
    });
}

/// A loop failure as the owner replies (see [`session_run_reply`]).
fn session_failure_reply(
    failure: sylvia_agent::session_loop::SessionFailure,
) -> crate::dispatch_types::DispatchResult {
    use crate::dispatch_types::Failure;
    use sylvia_agent::provider_turn::TurnFailure;
    use sylvia_agent::session_loop::SessionFailure;
    match failure {
        SessionFailure::Turn(TurnFailure::Coded(error)) => Err(Failure::from(error)),
        SessionFailure::Turn(TurnFailure::Provider(error)) => Err(Failure::Provider(error)),
        SessionFailure::AgentLoop { .. } => Err(Failure::Internal { error_type: "AgentLoopError" }),
    }
}

/// A loop run's result as the owner replies: the run's payload, or its failure (a loop error is
/// the fixed internal-error reply).
fn session_run_reply(
    result: Result<sylvia_agent::session_loop::SessionRunResult, sylvia_agent::session_loop::SessionFailure>,
) -> crate::dispatch_types::DispatchResult {
    use crate::dispatch_types::Failure;
    use sylvia_agent::provider_turn::TurnFailure;
    use sylvia_agent::session_loop::SessionFailure;
    match result {
        Ok(result) => Ok(session_run_value(&result)?),
        Err(SessionFailure::Turn(TurnFailure::Coded(error))) => Err(Failure::from(error)),
        Err(SessionFailure::Turn(TurnFailure::Provider(error))) => Err(Failure::Provider(error)),
        Err(SessionFailure::AgentLoop { .. }) => Err(Failure::Internal { error_type: "AgentLoopError" }),
    }
}

/// The GM turn's provider for a session, as `submit_session_input` and `start_dm_session`
/// build it: the resolved provider, wrapped for Full Audit when it is on, bound to the session's
/// reasoning and saved speed, and context-fitted.
pub(super) async fn session_provider(
    ctx: &DispatchContext,
    session: &sylvia_domain::session::SessionRecord,
    selection_mode: &str,
) -> CodedResult<Arc<dyn sylvia_provider::provider::Provider>> {
    let provider = ctx.providers.resolve(session).await?;
    session_provider_from(ctx, session, provider, selection_mode)
}

/// [`session_provider`] past the resolver: the Full Audit wrapper, the session's reasoning and
/// speed, and context fitting.
fn session_provider_from(
    ctx: &DispatchContext,
    session: &sylvia_domain::session::SessionRecord,
    mut provider: Arc<dyn sylvia_provider::provider::Provider>,
    selection_mode: &str,
) -> CodedResult<Arc<dyn sylvia_provider::provider::Provider>> {
    let fields = session.fields();
    let full_audit = {
        let _operation = crate::commands::operation(ctx)?;
        ctx.store.narration().admin_full_audit_enabled()
    };
    if full_audit {
        let reads = crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone());
        provider = Arc::new(sylvia_provider::admin_audit::AdminAuditedProvider::new(
            provider,
            Arc::new(move |payload| {
                let _ = reads.record_admin_full_audit(payload);
            }),
            fields.session_id.clone(),
            fields.role.as_str(),
            fields.provider_id.clone(),
            fields.model_id.clone(),
            selection_mode,
        ));
    }
    let path = crate::commands::provider_config::config_path(ctx);
    let session_key = Data::Str(fields.session_id.clone());
    let saved_speed = config_json(&crate::commands::provider_config::with_sources(|sources| {
        sylvia_provider::config::provider_settings::session_speed_settings(sources, &path, &session_key)
    })?)?;
    let bound = sylvia_provider::reasoning::bind_session_reasoning(
        provider,
        fields.role.as_str(),
        fields.reasoning_effort.as_deref(),
        fields.reasoning_effort_once.as_deref(),
        saved_speed.as_str(),
    )?;
    Ok(Arc::new(sylvia_provider::context_fit::context_fitted_provider(Arc::new(bound))))
}

/// The provider session adapter for a DM turn, with the campaign's admitted Plan and the
/// diagnostics warning recorder.
pub(super) fn dm_adapter(
    ctx: &DispatchContext,
    provider: Arc<dyn sylvia_provider::provider::Provider>,
    plan_text: String,
    plan: Option<JsonMap>,
) -> CodedResult<Arc<sylvia_agent::provider_session::context::ProviderSessionAdapter>> {
    let reads = crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone());
    Ok(Arc::new(
        crate::provider_adapter::provider_adapter(
            Arc::new(reads) as Arc<dyn sylvia_agent::owner_port::OpeningReads>,
            provider,
            &ctx.owner_id,
            Some(plan_text),
            plan,
            None,
            &sylvia_provider::config::env::Environment::current(),
        )?
        .with_record_warning(Arc::clone(&ctx.record_provider_warning))
        // The GM turn's owner (the loop's `OwnerReads`) and the opening preflight's ranker.
        .with_turn_owner(
            Arc::new(crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone()))
                as Arc<dyn sylvia_agent::owner_port::TurnOwner>,
            Arc::new(crate::preflight::rank_references),
        ),
    ))
}

params! {
    pub(crate) struct StartDmSession { campaign_id: String, session_id: String, turn_id: String }
}

/// The campaign's opening GM turn, once. A session whose start event and opening narration are
/// both saved answers `already_started`; otherwise the opening runs through the loop.
///
/// A `level_up_choice` from the level-up card before the start goes to the GM with the opening's
/// application event once the card's own check admits it. A refused choice leaves the opening as
/// it would be without one, and the reply's `level_up_choice_refused` says why.
pub(crate) async fn handle_start_dm_session(
    ctx: &DispatchContext,
    p: StartDmSession,
    level_up: Option<Json>,
) -> crate::dispatch_types::DispatchResult {
    use sylvia_domain::authority::WriterRole;
    use sylvia_domain::session::SessionMessageKind;
    let StartDmSession { campaign_id, session_id, turn_id } = p;
    let context = ctx.store.session_context(&session_id).await.map_err(store_error)?;
    let mismatch = || CodedError::rejected("Campaign start session authority does not match");
    if context.session.role() != WriterRole::Dm || context.session.campaign_id() != Some(campaign_id.as_str())
    {
        return Err(mismatch().into());
    }
    let open_turn = sylvia_app::authority::turns::current_open_turn(&ctx.store, &campaign_id)
        .await
        .map_err(store_error)?;
    if open_turn.as_deref() != Some(turn_id.as_str()) {
        return Err(mismatch().into());
    }
    let has_start_event = context.messages.iter().any(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message.content().get("kind") == Some(&Json::String("campaign_start".into()))
    });
    let has_opening_narration = context.messages.iter().any(|message| {
        message.kind() == SessionMessageKind::CanonicalReference
            && message.content().get("event_type") == Some(&Json::String("talk".into()))
    });
    if has_start_event && has_opening_narration {
        let mut reply = JsonMap::new();
        reply.insert("status".into(), "already_started".into());
        reply.insert("session_id".into(), session_id.into());
        return Ok(Json::Object(reply));
    }
    // A campaign start answers with the chat's model; a 0.4.1 profile's next-reply effort applies.
    let next_reply = take_next_reply_leftover(ctx, context.session.fields(), false).await?;
    let session = sylvia_domain::session::SessionRecord::new(next_reply.fields)
        .map_err(|error| sylvia_app::authority::actions::ActionError::Domain(error).into_coded())?;
    let provider = session_provider(ctx, &session, "session").await?;
    let (plan_text, plan) = admitted_dm_campaign_plan(ctx, &campaign_id, &session_id).await?;
    let adapter = dm_adapter(ctx, provider, plan_text, plan)?;
    let suffix = &sylvia_base::hash::sha256_hex(campaign_id.as_bytes())[..24];
    let message_id = format!("message-campaign-start-{suffix}");
    let (starting_level_choice, refused) = match has_start_event {
        // A start already saved keeps the choices it was saved with.
        true => (saved_starting_level_choice(&context.messages, &message_id), None),
        false => match level_up.as_ref().and_then(Json::as_object) {
            Some(fields) => {
                let checked = sylvia_app::authority::advancement::level_up_choice_text(
                    &ctx.store,
                    &session_id,
                    &message_id,
                    fields,
                )
                .await
                .map_err(sylvia_app::authority::actions::ActionError::into_coded);
                checked_starting_level(level_up.clone().unwrap_or_default(), checked)
            }
            None => (None, None),
        },
    };
    let mut request = sylvia_agent::session_loop::SessionRunRequest::new(
        session_id,
        turn_id.clone(),
        format!("attempt-campaign-start-{suffix}"),
        message_id,
        "",
    );
    request.input_kind = sylvia_agent::session_loop::SessionInputKind::CampaignStart;
    request.starting_level_choice = starting_level_choice;
    let mut reply = session_run_reply(ctx.campaign_loop.run(request, adapter.for_turn(&turn_id)).await)?;
    if let (Some(reason), Some(fields)) = (refused, reply.as_object_mut()) {
        fields.insert("level_up_choice_refused".into(), reason.into());
    }
    Ok(reply)
}

/// The card's choices with their request once checked; refused, no choices and the reason the
/// player is shown. Only a refusal's own words reach the player.
fn checked_starting_level(
    choice: Json,
    checked: Result<String, CodedError>,
) -> (Option<StartingLevelChoice>, Option<String>) {
    match checked {
        Ok(text) => (Some(StartingLevelChoice { choice, text }), None),
        Err(error) if error.code == "command_rejected" => (None, Some(error.message)),
        Err(_) => (None, Some("The level-up choices could not be checked".to_owned())),
    }
}

/// The level-up choices a saved campaign start carries, so the same start is appended again.
fn saved_starting_level_choice(
    messages: &[sylvia_domain::session::SessionMessage],
    message_id: &str,
) -> Option<StartingLevelChoice> {
    let content = messages.iter().find(|message| message.message_id() == message_id)?.content();
    match (content.get("level_up_choice"), content.get("starting_level_text")) {
        (Some(choice), Some(Json::String(text))) if choice.is_object() => {
            Some(StartingLevelChoice { choice: choice.clone(), text: text.clone() })
        }
        _ => None,
    }
}

params! {
    pub(crate) struct SessionId { session_id: String }
}

/// Stop the session's live provider work through the loop; a DM session's open TURN is then
/// completed, settling any stopped attempt that follows a committed action on it.
pub(crate) async fn handle_stop_agent_session(ctx: &DispatchContext, p: SessionId) -> CodedResult<Json> {
    use sylvia_domain::authority::WriterRole;
    let session_id = p.session_id;
    let session = session_only(ctx, &session_id).await?;
    let stopped = ctx.campaign_loop.stop_agent_session(&session_id).await?;
    if session.role() == WriterRole::Dm {
        let Some(campaign_id) = session.campaign_id() else {
            return Err(protocol("DM sessions require campaign authority"));
        };
        let open_turn = sylvia_app::authority::turns::current_open_turn(&ctx.store, campaign_id)
            .await
            .map_err(store_error)?;
        if let Some(open_turn) = open_turn {
            sylvia_app::authority::turns::stop_turn(&ctx.store, campaign_id, &open_turn)
                .await
                .map_err(store_error)?;
        }
    }
    Ok(crate::owner_json::session_record_value(&stopped))
}

/// A manual retry's reply: `{input, canonical, replayed}`, the input's fields in order with its
/// action receipt.
fn manual_retry_value(result: &sylvia_domain::authority::ManualRetryResult) -> CodedResult<Json> {
    let input = &result.input;
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), input.campaign_id.clone().into());
    value.insert("interruption_id".into(), input.interruption_id.clone().into());
    value.insert("retry_id".into(), input.retry_id.clone().into());
    value.insert("failed_attempt_id".into(), input.failed_attempt_id.clone().into());
    value.insert("canonical_high_water".into(), input.canonical_high_water.into());
    value.insert("turn_id".into(), input.turn_id.clone().into());
    value.insert(
        "action_receipt".into(),
        match &input.action_receipt {
            Some(receipt) => crate::owner_json::receipt_value(
                &sylvia_domain::authority::MechanicsExecutionReceipt::Action(receipt.clone()),
            )?,
            None => Json::Null,
        },
    );
    let mut reply = JsonMap::new();
    reply.insert("input".into(), Json::Object(value));
    reply.insert(
        "canonical".into(),
        Json::Array(
            result
                .canonical
                .iter()
                .map(crate::owner_json::canonical_event_value)
                .collect::<CodedResult<_>>()?,
        ),
    );
    reply.insert("replayed".into(), result.replayed.into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct ManualRetrySession {
        session_id: String, interruption_id: Later<String>, retry_id: Later<String>,
    }
}

/// One explicit retry of an interrupted narration, through the loop. Like a submit, it takes a
/// next-reply choice a 0.4.1 profile left.
pub(crate) async fn handle_manual_retry_session(
    ctx: &DispatchContext,
    p: ManualRetrySession,
) -> crate::dispatch_types::DispatchResult {
    use sylvia_domain::authority::WriterRole;
    let session_id = p.session_id.clone();
    let context = ctx.store.session_context(&session_id).await.map_err(store_error)?;
    let next_reply = take_next_reply_leftover(ctx, context.session.fields(), true).await?;
    let fields = next_reply.fields;
    let effective = sylvia_domain::session::SessionRecord::new(fields.clone())
        .map_err(|error| sylvia_app::authority::actions::ActionError::Domain(error).into_coded())?;
    let selection_mode = if next_reply.model_applied { "once" } else { "session" };
    let resolved = ctx.providers.resolve(&effective).await?;
    let provider = session_provider_from(ctx, &effective, resolved, selection_mode)?;
    let control = Arc::new(sylvia_agent::session_loop::ProviderControl::new());
    let (mut plan_text, mut plan, mut knowledge) = (None, None, None);
    if fields.role == WriterRole::Dm {
        if let Some(campaign_id) = &fields.campaign_id {
            let (text, structured) = admitted_dm_campaign_plan(ctx, campaign_id, &session_id).await?;
            if let Some(structured) = &structured {
                let reads =
                    crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone());
                knowledge = Some(reads.campaign_knowledge_catalog_for_plan(campaign_id, structured).await?);
            }
            plan_text = Some(text);
            plan = structured;
        }
    }
    let reads = crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone());
    let adapter = Arc::new(
        crate::provider_adapter::provider_adapter(
            Arc::new(reads.clone()) as Arc<dyn sylvia_agent::owner_port::OpeningReads>,
            provider,
            &ctx.owner_id,
            plan_text,
            plan,
            knowledge,
            &sylvia_provider::config::env::Environment::current(),
        )?
        .with_record_warning(Arc::clone(&ctx.record_provider_warning))
        // The GM turn's owner (the loop's `OwnerReads`) and the opening preflight's ranker.
        .with_turn_owner(
            Arc::new(crate::owner_reads::OwnerReads::for_owner(ctx.store.clone(), ctx.owner_id.clone()))
                as Arc<dyn sylvia_agent::owner_port::TurnOwner>,
            Arc::new(crate::preflight::rank_references),
        ),
    );
    let catalog = match &fields.campaign_id {
        Some(campaign_id) => reads.catalog(campaign_id).await?,
        None => Vec::new(),
    };
    let input = sylvia_agent::session_loop::SessionProviderInput::new(
        effective,
        context,
        catalog,
        Arc::clone(&control),
    );
    let interruption_id = p.interruption_id.get()?;
    let retry_id = p.retry_id.get()?;
    let factory_adapter = Arc::clone(&adapter);
    let cancel_control = Arc::clone(&control);
    let request = sylvia_agent::session_loop::campaign::RetryRequest {
        retry_id,
        interruption_id: Some(interruption_id),
        narrator: adapter.for_retry(&fields.model_id, input, Arc::clone(&control)),
        provider_factory: Some(Arc::new(move |turn_id: &str| factory_adapter.for_turn(turn_id))),
        cancel: Arc::new(move || {
            let _ = cancel_control.cancel();
        }),
        control: Some(Arc::clone(&control)),
    };
    match ctx.campaign_loop.retry(&session_id, request).await {
        Ok(result) => Ok(manual_retry_value(&result)?),
        Err(failure) => session_run_reply(Err(failure)),
    }
}

/// Whether a request asks to redirect an interruption: its `redirect_interruption_id` holds
/// anything but null or empty text: `0`, `false`, `[]` and `{}` ask, and the redirect's own
/// checks refuse them.
fn redirect_requested(value: Option<&Json>) -> bool {
    match value {
        None | Some(Json::Null) => false,
        Some(Json::String(id)) => !id.is_empty(),
        Some(_) => true,
    }
}

/// A session run's result: `{canonical, receipts, interruption}`.
fn session_run_value(result: &sylvia_agent::session_loop::SessionRunResult) -> CodedResult<Json> {
    use crate::owner_json::{canonical_event_value, interruption_value, receipt_value};
    let mut value = JsonMap::new();
    value.insert(
        "canonical".into(),
        Json::Array(result.canonical.iter().map(canonical_event_value).collect::<CodedResult<_>>()?),
    );
    value.insert(
        "receipts".into(),
        Json::Array(result.receipts.iter().map(receipt_value).collect::<CodedResult<_>>()?),
    );
    value.insert("interruption".into(), result.interruption.as_ref().map_or(Json::Null, interruption_value));
    Ok(Json::Object(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_redirect_is_requested_by_anything_but_null_or_empty_text() {
        assert!(redirect_requested(Some(&json!("interruption-1"))));
        assert!(!redirect_requested(Some(&json!(""))));
        assert!(!redirect_requested(Some(&json!(null))));
        assert!(!redirect_requested(None));
        for value in [json!(0), json!(false), json!([]), json!({})] {
            assert!(redirect_requested(Some(&value)), "{value}");
        }
    }

    #[test]
    fn a_refused_starting_level_leaves_the_start_without_choices_and_says_why() {
        let choice = json!({"character": "wren", "level": 2});
        let request = "Level-up choices for Wren, character level 2:".to_owned();
        assert_eq!(
            checked_starting_level(choice.clone(), Ok(request.clone())),
            (Some(StartingLevelChoice { choice: choice.clone(), text: request }), None)
        );
        let stale = CodedError::new("command_rejected", "This level-up card is out of date");
        assert_eq!(
            checked_starting_level(choice.clone(), Err(stale)),
            (None, Some("This level-up card is out of date".to_owned()))
        );
        let broken = CodedError::new("internal_error", "database is locked");
        assert_eq!(
            checked_starting_level(choice, Err(broken)),
            (None, Some("The level-up choices could not be checked".to_owned()))
        );
    }

    #[test]
    fn a_saved_start_keeps_the_choices_it_was_saved_with() {
        use sylvia_domain::session::{SessionMessage, SessionMessageKind};
        let message = |content: Json| {
            SessionMessage::new(
                "gm",
                1,
                "message-campaign-start-x",
                SessionMessageKind::Evidence,
                &content,
                None,
            )
            .unwrap()
        };
        let saved = message(json!({"kind": "campaign_start", "level_up_choice": {"character": "wren"},
                                   "starting_level_text": "Level-up choices for Wren"}));
        let saved = saved_starting_level_choice(&[saved], "message-campaign-start-x").unwrap();
        assert_eq!(saved.choice, json!({"character": "wren"}));
        assert_eq!(saved.text, "Level-up choices for Wren");
        let plain = message(json!({"kind": "campaign_start"}));
        assert_eq!(saved_starting_level_choice(&[plain], "message-campaign-start-x"), None);
        assert_eq!(saved_starting_level_choice(&[], "message-campaign-start-x"), None);
    }
}
