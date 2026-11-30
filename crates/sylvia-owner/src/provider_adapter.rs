//! The GM provider session adapter, built in one place for every owner path that needs one
//! (a session input, a DM session's start, a manual retry and the campaign preflight).

use std::sync::Arc;
use sylvia_agent::provider_session::context::ProviderSessionAdapter;
use sylvia_agent::provider_session::reads::OpeningReads;
use sylvia_base::{CodedResult, JsonMap};
use sylvia_provider::config::env::Environment;
use sylvia_provider::Provider;

/// `ProviderSessionAdapter(...)`, as each owner path builds it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn provider_adapter(
    reads: Arc<dyn OpeningReads>,
    provider: Arc<dyn Provider>,
    owner_id: &str,
    gm_system_prompt: Option<String>,
    timeout: f64,
    campaign_plan_text: Option<String>,
    campaign_plan: Option<JsonMap>,
    campaign_knowledge: Option<JsonMap>,
    environment: &Environment,
) -> CodedResult<ProviderSessionAdapter> {
    ProviderSessionAdapter::new(
        reads,
        provider,
        owner_id,
        gm_system_prompt,
        timeout,
        campaign_plan_text,
        campaign_plan,
        campaign_knowledge,
        environment,
    )
}
