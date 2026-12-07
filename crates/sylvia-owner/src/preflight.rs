//! `owner_process._preflight_guided_start`: prove the mandatory opening request fits the
//! selected model before a guided handoff commits.
//!
//! Lane 3's `finalize_campaign_construction` handler calls [`preflight_guided_start`] where
//! Python's calls `_preflight_guided_start`. The opening is assembled as the GM's first request
//! would be (P3's `ProviderSessionAdapter::messages` and the tool projection) for an unsaved
//! preflight session, and measured by the context-fitting wrapper without being sent.
//!
//! The opening is measured with the tools it will send (#382): before the handoff the
//! campaign's catalog is empty, so the reads list the tools as the opening turn will (see
//! [`PreflightReads::opening_tools`]). On a ledger route with a fixed or deferred list the ledger
//! plans the request as it will plan the opening's, so the loader's few declared tools and its
//! definitions record are measured instead of the whole catalog.

use crate::dispatch_types::Failure;
use crate::owner_reads::OwnerReads;
use crate::services::ProviderResolver;
use futures_util::future::BoxFuture;
use serde_json::{json, Value as Json};
use std::sync::Arc;
use sylvia_agent::campaign_memory::{KnowledgeReference, RankReferences};
use sylvia_agent::owner_port::OpeningReads;
use sylvia_agent::provider_session::context::SessionProviderInput;
use sylvia_agent::provider_session::tools::provider_tools;
use sylvia_agent::session_loop::ProviderControl;
use sylvia_agent::stateless_mcp::ModelMechanicsTool;
use sylvia_app::knowledge_search;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_domain::authority::{CampaignIndexEntry, WriterRole};
use sylvia_domain::session::{
    SessionContext, SessionMessage, SessionMessageKind, SessionRecord, SessionRecordFields, SessionStatus,
};
use sylvia_provider::admin_audit::{AdminAuditedProvider, AuditSink};
use sylvia_provider::catalog::output_allowance;
use sylvia_provider::config::env::Environment;
use sylvia_provider::context_fit::{context_fitted_provider, larger_window_advice, window_source};
use sylvia_provider::error::{ErrorKind, ProviderError};
use sylvia_provider::reasoning::bind_session_reasoning;
use sylvia_provider::Provider;

/// The owner and bus reads the preflight adds to the request assembly's.
pub trait PreflightReads: OpeningReads {
    /// `campaign_index()`.
    fn campaign_index(&self) -> BoxFuture<'_, CodedResult<Vec<CampaignIndexEntry>>>;

    /// `admin_full_audit_enabled()`.
    fn admin_full_audit_enabled(&self) -> BoxFuture<'_, CodedResult<bool>>;

    /// `record_admin_full_audit`, the owner's synchronous in-memory sink.
    fn admin_full_audit_sink(&self) -> AuditSink;

    /// `campaign_knowledge_catalog_for_plan(campaign_id, structured_plan)`.
    fn campaign_knowledge_catalog_for_plan<'a>(
        &'a self,
        campaign_id: &'a str,
        plan: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// The tools the opening turn will list for the Game Master session `session_id`, read before
    /// the handoff accepts `plan` (the Campaign Plan and its Markdown text) and makes the
    /// campaign active: the whole fixed catalog with `fixed`, else the round's.
    fn opening_tools<'a>(
        &'a self,
        campaign_id: &'a str,
        session_id: &'a str,
        plan: &'a OpeningPlan,
        fixed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<ModelMechanicsTool>>>;
}

/// The Campaign Plan a guided start is about to accept.
#[derive(Debug, Clone)]
pub struct OpeningPlan {
    pub text: String,
    pub structured: Option<JsonMap>,
}

/// `_preflight_guided_start`'s keyword arguments.
pub struct GuidedStartPreflight<'a> {
    pub owner_id: &'a str,
    pub campaign_id: &'a str,
    pub provider_id: &'a str,
    pub model_id: &'a str,
    pub plan_text: &'a str,
    pub structured_plan: Option<&'a JsonMap>,
    pub gm_system_prompt: Option<&'a str>,
    pub reasoning_effort: Option<&'a str>,
}

/// Python's bare `next(...)` on an exhausted generator.
fn stop_iteration() -> CodedError {
    CodedError::new("internal_error", "").with_error_type("StopIteration")
}

fn rejected(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("CommandRejected")
}

/// A domain check's failure as the owner treats it: a `ValueError` is a rejection, any other
/// exception an internal fault.
fn domain(error: sylvia_domain::error::DomainError) -> CodedError {
    let class = error.python_class();
    let code = if class == "ValueError" { "command_rejected" } else { "internal_error" };
    CodedError::new(code, error.message()).with_error_type(class)
}

/// `_preflight_guided_start(...)`: assemble and measure the mandatory opening request.
///
/// `rank` is [`rank_references`] (lane 3's ranker) and `environment` the process environment
/// the context mode is read from.
pub async fn preflight_guided_start(
    reads: Arc<dyn PreflightReads>,
    resolver: &dyn ProviderResolver,
    request: GuidedStartPreflight<'_>,
    rank: &RankReferences,
    environment: &Environment,
) -> Result<(), Failure> {
    let campaign_id = request.campaign_id;
    let index = reads.campaign_index().await?;
    let campaign = index.iter().find(|entry| entry.campaign_id == campaign_id).ok_or_else(stop_iteration)?;
    let builder_session =
        campaign.sessions.iter().find(|session| session.role == "builder").ok_or_else(stop_iteration)?;
    let builder_context = reads.session_context(&builder_session.session_id).await?;
    let interviewed = builder_context.messages.iter().any(|message| {
        message.kind() == SessionMessageKind::Evidence
            && message.content().get("kind").and_then(Json::as_str) == Some("campaign_interview_state")
    });
    if !interviewed {
        return Ok(());
    }
    let ready = builder_context
        .messages
        .iter()
        .rev()
        .find(|message| {
            message.kind() == SessionMessageKind::User
                && message.content().get("interview_step").and_then(Json::as_str) == Some("ready")
                && message.content().get("text").and_then(Json::as_str) == Some("Ready to Begin")
        })
        .ok_or_else(|| rejected("Ready to Begin input is unavailable"))?;
    let session_id = format!("session-preflight-{}", &sha256_hex(campaign_id.as_bytes())[..24]);
    let preflight_session = SessionRecord::new(SessionRecordFields {
        session_id: session_id.clone(),
        campaign_id: Some(campaign_id.to_owned()),
        role: WriterRole::Dm,
        provider_id: request.provider_id.to_owned(),
        model_id: request.model_id.to_owned(),
        status: SessionStatus::Active,
        reasoning_effort: request.reasoning_effort.map(str::to_owned),
        ..SessionRecordFields::default()
    })
    .map_err(domain)?;
    let message = |sequence: i64, message_id: &str, content: Json| {
        SessionMessage::new(&session_id, sequence, message_id, SessionMessageKind::Evidence, &content, None)
            .map_err(domain)
    };
    let history = SessionContext {
        session: preflight_session.clone(),
        messages: vec![
            message(
                1,
                "preflight-ready-reference",
                json!({
                    "kind": "ready_to_begin_reference",
                    "source_session_id": builder_session.session_id,
                    "source_message_id": ready.message_id(),
                }),
            )?,
            message(
                2,
                "preflight-campaign-start",
                json!({"kind": "campaign_start", "event": "campaign_start"}),
            )?,
        ],
    };
    let mut base: Arc<dyn Provider> = resolver.resolve(&preflight_session).await?;
    if reads.admin_full_audit_enabled().await? {
        base = Arc::new(AdminAuditedProvider::new(
            base,
            reads.admin_full_audit_sink(),
            session_id.clone(),
            WriterRole::Dm.as_str(),
            request.provider_id,
            request.model_id,
            "start_preflight",
        ));
    }
    let bound = bind_session_reasoning(
        base,
        WriterRole::Dm.as_str(),
        preflight_session.fields().reasoning_effort.as_deref(),
        None,
        None,
    )?;
    let preflight_provider = Arc::new(context_fitted_provider(Arc::new(bound), true));
    let knowledge = match request.structured_plan {
        Some(plan) => Some(reads.campaign_knowledge_catalog_for_plan(campaign_id, plan).await?),
        None => None,
    };
    let adapter = crate::provider_adapter::provider_adapter(
        Arc::clone(&reads) as Arc<dyn OpeningReads>,
        Arc::clone(&preflight_provider) as Arc<dyn Provider>,
        request.owner_id,
        request.gm_system_prompt.map(str::to_owned),
        120.0,
        Some(request.plan_text.to_owned()),
        request.structured_plan.cloned(),
        knowledge,
        environment,
    )?;
    let plan =
        OpeningPlan { text: request.plan_text.to_owned(), structured: request.structured_plan.cloned() };
    let catalog = reads.opening_tools(campaign_id, &session_id, &plan, false).await?;
    let input = SessionProviderInput::new(
        preflight_session,
        history,
        catalog.clone(),
        Arc::new(ProviderControl::new()),
    );
    let canonical = adapter.messages(&input, rank).await?;
    let (offered, _) = provider_tools(&catalog)?;
    let (messages, tools) = if adapter.ledger_active(&input) && adapter.fixed_tool_list() {
        let fixed = reads.opening_tools(campaign_id, &session_id, &plan, true).await?;
        let (messages, tools) = sylvia_agent::provider_session::ledger_route::opening_ledger_request(
            &adapter,
            &session_id,
            &canonical,
            &fixed,
            &offered,
        )?;
        (messages, tools.unwrap_or_default())
    } else {
        (canonical.into_iter().map(|tagged| Json::Object(tagged.message)).collect(), offered)
    };
    // The reply allowance the opening round asks for (`round_request`).
    let max_tokens = match preflight_provider.model_info() {
        Some(model) => output_allowance(model, false).map_or(Json::Null, Json::from),
        None => Json::from(4096),
    };
    let mut options = JsonMap::new();
    options.insert("max_tokens".into(), max_tokens);
    // A refusal here (no loaded window, no tool calls) is the owner's provider-error reply.
    let measured = preflight_provider.measure_request(&messages, Some(&tools), &options)?;
    if let (Some(model), Some(window), Some(input)) =
        (preflight_provider.model_info(), measured.effective_context_capacity, measured.input_token_bound)
    {
        // Play needs the planner's headroom beyond the opening: compaction refuses once the
        // fixed instructions and tools reach this budget (`WorkingContextProvider::budgets`).
        let reserve = measured.output_token_reserve;
        let budget = 256.max(window - reserve - 1024.max(window / 10));
        if measured.output_budget_mode == "enforced" && input > budget {
            let name = if model.name.is_empty() { model.id.as_str() } else { model.name.as_str() };
            return Err(ProviderError::new(
                ErrorKind::TokenLimit,
                format!(
                    "This campaign's opening needs about {} tokens, plus {} for the Game Master's reply and \
                     room to keep playing. '{name}' has {} tokens{}, which leaves {} for the opening. {} Then \
                     start the campaign again; the Interview is kept.",
                    grouped(input),
                    grouped(reserve),
                    grouped(window),
                    window_source(&measured.capacity_source),
                    grouped(budget),
                    larger_window_advice(model),
                ),
            )
            .into());
        }
    }
    Ok(())
}

/// `12,345`.
fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            out.push(',');
        }
        out.push(digit);
    }
    if value < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// The owner's reads, as the preflight takes them: lane 3's [`OwnerReads`] already answers
/// `OpeningReads`, and its preflight reads are plain methods, so this is delegation only.
impl PreflightReads for OwnerReads {
    fn campaign_index(&self) -> BoxFuture<'_, CodedResult<Vec<CampaignIndexEntry>>> {
        Box::pin(OwnerReads::campaign_index(self))
    }

    fn admin_full_audit_enabled(&self) -> BoxFuture<'_, CodedResult<bool>> {
        let enabled = OwnerReads::admin_full_audit_enabled(self);
        Box::pin(async move { enabled })
    }

    /// The owner's `record_admin_full_audit`. Its only failure is a malformed payload, which
    /// the audit wrapper never builds, so a failure is dropped like an absent record.
    fn admin_full_audit_sink(&self) -> AuditSink {
        let reads = self.clone();
        Arc::new(move |payload| {
            let _ = reads.record_admin_full_audit(payload);
        })
    }

    fn campaign_knowledge_catalog_for_plan<'a>(
        &'a self,
        campaign_id: &'a str,
        plan: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<JsonMap>> {
        Box::pin(OwnerReads::campaign_knowledge_catalog_for_plan(self, campaign_id, plan))
    }

    fn opening_tools<'a>(
        &'a self,
        campaign_id: &'a str,
        session_id: &'a str,
        plan: &'a OpeningPlan,
        fixed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<ModelMechanicsTool>>> {
        Box::pin(OwnerReads::opening_tools(self, campaign_id, session_id, plan, fixed))
    }
}

/// `application/knowledge_search.rank_references` for the request assembly's memory selection:
/// lane 3's ranker over the same references. Its `KeyError` for a reference missing a field is
/// Python's internal fault.
pub fn rank_references(query: &str, references: &[KnowledgeReference]) -> CodedResult<Vec<JsonMap>> {
    let candidates: Vec<knowledge_search::KnowledgeReference> = references
        .iter()
        .map(|reference| knowledge_search::KnowledgeReference {
            result: reference.result.clone(),
            identity: reference.identity.clone(),
            body: reference.body.clone(),
        })
        .collect();
    knowledge_search::rank_references(query, &candidates).map_err(domain)
}
