//! Campaign construction: confirming a new campaign, beginning, completing and finalizing its
//! construction.

use super::common::{campaign_plan_payload, campaign_plan_text};
use crate::chat_start::ChatChoice;
use crate::commands::params::{params, protocol, store_error, Later, Param};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// A key the owner assigns: a request must not send it.
pub(crate) struct OwnerAssigned;

impl Param for OwnerAssigned {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None => Ok(Self),
            Some(_) => Err(protocol(&format!("{key} is owner-assigned"))),
        }
    }
}

/// An installed candidate's id, or none.
pub(crate) struct CandidateId(Option<String>);

impl Param for CandidateId {
    fn read(value: Option<&Json>, key: &str) -> CodedResult<Self> {
        match value {
            None | Some(Json::Null) => Ok(Self(None)),
            Some(Json::String(id)) if !id.is_empty() => Ok(Self(Some(id.clone()))),
            Some(_) => Err(protocol(&format!("{key} must be a nonempty string or null"))),
        }
    }
}

params! {
    pub(crate) struct ConfirmNewCampaign {
        builder_session_id: OwnerAssigned, operation_id: String, candidate_id: CandidateId,
        provider_id: Later<String>, model_id: Later<String>, display_name: Later<String>,
        turn_id: Later<String>, builder_skill: Later<Option<String>>,
    }
}

/// A new campaign with its owner-assigned Builder session (the Builder chat's effort and speed
/// settled first, saved only when this is not a replay), from no packages or one installed
/// candidate's exact lock.
pub(crate) async fn handle_confirm_new_campaign(
    ctx: &DispatchContext,
    p: ConfirmNewCampaign,
    choice: ChatChoice,
) -> CodedResult<Json> {
    // Checked absent when parsed: the owner assigns the Builder session.
    let OwnerAssigned = p.builder_session_id;
    let operation_id = p.operation_id;
    let builder_session_id =
        format!("session-builder-{}", &sylvia_base::hash::sha256_hex(operation_id.as_bytes())[..24]);
    let candidate_id = p.candidate_id.0;
    let package_lock = match &candidate_id {
        None => sylvia_domain::authority::PackageLock::new(Vec::new())
            .map_err(|error| sylvia_base::CodedError::new("internal_error", error.to_string()))?,
        Some(id) => {
            let owned = id.clone();
            let _operation = crate::commands::operation(ctx)?;
            let candidate =
                ctx.store.call(move |store| store.package_candidate(&owned)).await.map_err(store_error)?;
            candidate.package_lock().clone()
        }
    };
    let provider_id = p.provider_id.get()?;
    let model_id = p.model_id.get()?;
    let start = crate::chat_start::chat_start_for(ctx, "builder", &provider_id, &model_id, &choice).await?;
    let replayed = crate::chat_start::session_exists(ctx, &builder_session_id).await?;
    let display_name = p.display_name.get()?;
    let turn_id = p.turn_id.get()?;
    let skill = p.builder_skill.get()?.unwrap_or_else(|| "BUILD CAMPAIGN PLAN".to_owned());
    let request = sylvia_app::authority::campaign_creation::ConfirmRequest {
        operation_id: &operation_id,
        display_name: &display_name,
        package_lock: &package_lock,
        turn_id: &turn_id,
        package_candidate_id: candidate_id.as_deref(),
        builder_session_id: Some(&builder_session_id),
        builder_provider_id: Some(&provider_id),
        builder_model_id: Some(&model_id),
        builder_selected_skill: &skill,
        participants: &[],
        initial_state: &[],
    };
    let confirmation =
        sylvia_app::authority::campaign_creation::confirm_new_campaign(&ctx.store, &request, None)
            .await
            .map_err(store_error)?;
    if !replayed {
        crate::chat_start::apply_chat_start(ctx, &builder_session_id, &start).await?;
    }
    let mut reply = JsonMap::new();
    reply.insert("campaign_id".into(), confirmation.campaign_id.into());
    reply.insert("resulting_revision".into(), confirmation.resulting_revision.into());
    reply.insert("builder_session_id".into(), builder_session_id.into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct CompleteCampaignConstruction {
        canonical_plan: JsonMap, operation_id: String, campaign_id: String, expected_revision: i64,
    }
}

/// Complete a construction lane with its canonical plan.
pub(crate) async fn handle_complete_campaign_construction(
    ctx: &DispatchContext,
    p: CompleteCampaignConstruction,
) -> CodedResult<Json> {
    let completed = sylvia_app::authority::campaign_creation::complete_campaign_construction(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        p.expected_revision,
        &Json::Object(p.canonical_plan),
    )
    .await
    .map_err(store_error)?;
    let mut reply = JsonMap::new();
    reply.insert("campaign_id".into(), completed.campaign_id.into());
    reply.insert("lane".into(), completed.lane.into());
    reply.insert("canonical_representation_sha256".into(), completed.canonical_representation_sha256.into());
    reply.insert("resulting_revision".into(), completed.resulting_revision.into());
    Ok(Json::Object(reply))
}

/// A campaign or Builder session missing from the index just written: an internal error.
fn stop_iteration() -> sylvia_base::CodedError {
    sylvia_base::CodedError::new("internal_error", "").with_error_type("StopIteration")
}

params! {
    pub(crate) struct BeginCampaignConstruction {
        canonical_input: JsonMap, operation_id: String, campaign_id: String, lane: String,
        expected_revision: i64,
    }
}

/// Begin a lane's construction, then record its brief (`{kind: campaign_construction_brief,
/// lane, input}`) as evidence in the campaign's Builder session, under a message id from the
/// operation.
pub(crate) async fn handle_begin_campaign_construction(
    ctx: &DispatchContext,
    p: BeginCampaignConstruction,
) -> CodedResult<Json> {
    let BeginCampaignConstruction {
        canonical_input: construction_input,
        operation_id,
        campaign_id,
        lane,
        expected_revision,
    } = p;
    let begun = sylvia_app::authority::guided::begin_campaign_construction(
        &ctx.store,
        &operation_id,
        &campaign_id,
        &lane,
        expected_revision,
        &Json::Object(construction_input.clone()),
    )
    .await
    .map_err(store_error)?;
    let operation = crate::commands::operation(ctx)?;
    let entries = ctx.store.call(|store| store.campaign_index_entries()).await.map_err(store_error)?;
    drop(operation);
    let campaign =
        entries.iter().find(|entry| entry.campaign_id == campaign_id).ok_or_else(stop_iteration)?;
    let builder_session =
        campaign.sessions.iter().find(|session| session.role == "builder").ok_or_else(stop_iteration)?;
    let mut content = JsonMap::new();
    content.insert("kind".into(), "campaign_construction_brief".into());
    content.insert("lane".into(), lane.clone().into());
    content.insert("input".into(), Json::Object(construction_input.clone()));
    ctx.store
        .append_agent_message(
            &builder_session.session_id,
            &format!("construction-brief-{}", &sylvia_base::hash::sha256_hex(operation_id.as_bytes())[..24]),
            sylvia_domain::session::SessionMessageKind::Evidence,
            &content,
        )
        .await
        .map_err(store_error)?;
    let mut reply = JsonMap::new();
    reply.insert("campaign_id".into(), begun.campaign_id.into());
    reply.insert("lane".into(), begun.lane.into());
    reply.insert("resulting_revision".into(), begun.resulting_revision.into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct FinalizeCampaignConstruction {
        campaign_id: String, dm_provider_id: String, dm_model_id: String,
    }
}

/// The guided Interview's Campaign Plan finalized and handed to the Game Master, after the Game
/// Master's effort and speed are settled and the mandatory opening request is measured, then the
/// DM TURN opened. It answers the owner's [`Failure`](crate::dispatch_types::Failure), so a
/// provider error keeps the provider-error reply.
pub(crate) async fn handle_finalize_campaign_construction(
    ctx: &DispatchContext,
    p: FinalizeCampaignConstruction,
    choice: ChatChoice,
) -> crate::dispatch_types::DispatchResult {
    let FinalizeCampaignConstruction { campaign_id, dm_provider_id, dm_model_id } = p;
    let plan_text = campaign_plan_text(&ctx.storage_root, &campaign_id)?;
    let structured_plan = campaign_plan_payload(&ctx.storage_root, &campaign_id)?;
    // A No Ruleset Plan's world file beside it, seeded with the Plan's world.
    let world = super::one_prompt::workspace_world(&ctx.storage_root, &campaign_id)?;
    // Settle the Game Master effort and speed before the handoff commits, so an unsupported
    // choice is refused while the Interview is still the active chat.
    let start = crate::chat_start::chat_start_for(ctx, "dm", &dm_provider_id, &dm_model_id, &choice).await?;
    // The product always sets a provider resolver.
    let resolver = ctx.providers.as_deref().ok_or_else(|| {
        sylvia_base::CodedError::new("internal_error", "provider resolver is unavailable")
            .with_error_type("AttributeError")
    })?;
    let reads: std::sync::Arc<dyn crate::preflight::PreflightReads> =
        std::sync::Arc::new(crate::owner_reads::OwnerReads::new(ctx.store.clone()));
    crate::preflight::preflight_guided_start(
        reads,
        resolver,
        crate::preflight::GuidedStartPreflight {
            owner_id: &ctx.owner_id,
            campaign_id: &campaign_id,
            provider_id: &dm_provider_id,
            model_id: &dm_model_id,
            plan_text: &plan_text,
            structured_plan: structured_plan.as_ref(),
            gm_system_prompt: ctx.gm_system_prompt.as_deref(),
            reasoning_effort: start.reasoning_effort.as_deref(),
        },
        &crate::preflight::rank_references,
        &sylvia_provider::config::env::Environment::current(),
    )
    .await?;
    let (construction, plan, handoff) = sylvia_app::authority::guided::finalize_campaign_construction(
        &ctx.store,
        &sylvia_app::authority::guided::FinalizeConstruction {
            campaign_id: &campaign_id,
            dm_provider_id: &dm_provider_id,
            dm_model_id: &dm_model_id,
            plan_artifact_text: &plan_text,
            structured_plan: structured_plan.as_ref(),
            world: world.as_ref(),
        },
    )
    .await
    .map_err(store_error)?;
    // Saved before this command returns, so the opening call that follows uses it.
    crate::chat_start::apply_chat_start(ctx, &handoff.fields().dm_session_id, &start).await?;
    let digest = sylvia_base::hash::sha256_hex(campaign_id.as_bytes())[..24].to_owned();
    let open = sylvia_app::authority::turns::current_open_turn(&ctx.store, &campaign_id)
        .await
        .map_err(store_error)?;
    let dm_turn_id = match open {
        Some(turn_id) => turn_id,
        None => {
            let turn_id = format!("turn-dm-{digest}");
            sylvia_app::authority::turns::open_turn(&ctx.store, &campaign_id, &turn_id)
                .await
                .map_err(store_error)?;
            turn_id
        }
    };
    let mut reply = JsonMap::new();
    reply.insert("construction".into(), construction_json(&construction));
    reply.insert("plan".into(), plan_json(&plan));
    reply.insert("handoff".into(), handoff_json(&handoff));
    reply.insert("chat_start".into(), crate::chat_start::chat_start_projection(&start));
    reply.insert("dm_turn_id".into(), dm_turn_id.into());
    reply.insert("dm_attempt_id".into(), format!("attempt-campaign-start-{digest}").into());
    Ok(Json::Object(reply))
}

/// A completed construction's reply: its fields in order.
fn construction_json(construction: &sylvia_domain::authority::CampaignConstructionCompleted) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), construction.campaign_id.as_str().into());
    value.insert("lane".into(), construction.lane.as_str().into());
    value.insert(
        "canonical_representation_sha256".into(),
        construction.canonical_representation_sha256.as_str().into(),
    );
    value.insert("resulting_revision".into(), construction.resulting_revision.into());
    Json::Object(value)
}

/// A Campaign Plan's reply: its fields in order, each enum as its value.
fn plan_json(plan: &sylvia_domain::session::CampaignPlan) -> Json {
    let fields = plan.fields();
    let mut value = JsonMap::new();
    value.insert("plan_id".into(), fields.plan_id.as_str().into());
    value.insert("campaign_id".into(), fields.campaign_id.as_str().into());
    value.insert("package_lock_id".into(), fields.package_lock_id.as_str().into());
    value.insert("source_session_id".into(), fields.source_session_id.as_str().into());
    value.insert("content_sha256".into(), fields.content_sha256.as_str().into());
    value.insert("content".into(), Json::Object(plan.content().clone()));
    value.insert(
        "provenance_evidence_ids".into(),
        Json::Array(fields.provenance_evidence_ids.iter().map(|id| id.as_str().into()).collect()),
    );
    value.insert("validation_outcome".into(), fields.validation_outcome.as_str().into());
    value.insert("acceptance_status".into(), fields.acceptance_status.as_str().into());
    value.insert("plan_revision".into(), fields.plan_revision.into());
    value.insert("resulting_campaign_revision".into(), fields.resulting_campaign_revision.into());
    value.insert("payload_sha256".into(), fields.payload_sha256.as_str().into());
    Json::Object(value)
}

/// A Builder to Game Master handoff's reply: its fields in order, with its model guidance
/// decision.
fn handoff_json(handoff: &sylvia_domain::session::BuilderDMHandoff) -> Json {
    let fields = handoff.fields();
    let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
    let guidance = fields.model_guidance.fields();
    let mut decision = JsonMap::new();
    decision.insert("registry_version".into(), guidance.registry_version.as_str().into());
    decision.insert("model_id".into(), guidance.model_id.as_str().into());
    decision.insert("minimum_tier_id".into(), text(&guidance.minimum_tier_id));
    decision.insert("placement_tier_id".into(), text(&guidance.placement_tier_id));
    decision.insert("placement_evidence_sha256".into(), text(&guidance.placement_evidence_sha256));
    decision.insert("status".into(), guidance.status.as_str().into());
    decision.insert("warning_code".into(), text(&guidance.warning_code));
    decision.insert("override_accepted".into(), guidance.override_accepted.into());
    let mut value = JsonMap::new();
    value.insert("handoff_id".into(), fields.handoff_id.as_str().into());
    value.insert("campaign_id".into(), fields.campaign_id.as_str().into());
    value.insert("builder_session_id".into(), fields.builder_session_id.as_str().into());
    value.insert("dm_session_id".into(), fields.dm_session_id.as_str().into());
    value.insert("package_lock_id".into(), fields.package_lock_id.as_str().into());
    value.insert("package_candidate_id".into(), text(&fields.package_candidate_id));
    value.insert("plan_id".into(), fields.plan_id.as_str().into());
    value.insert("plan_revision".into(), fields.plan_revision.into());
    value.insert("plan_content_sha256".into(), fields.plan_content_sha256.as_str().into());
    value.insert("expected_revision".into(), fields.expected_revision.into());
    value.insert("resulting_campaign_revision".into(), fields.resulting_campaign_revision.into());
    value.insert("chronology_ordinal".into(), fields.chronology_ordinal.into());
    value.insert("completed_turn_id".into(), fields.completed_turn_id.as_str().into());
    value.insert("model_guidance".into(), Json::Object(decision));
    value.insert("payload_sha256".into(), fields.payload_sha256.as_str().into());
    Json::Object(value)
}
