//! How large a campaign's first Game Master request is, worked out without sending it.
//!
//! The request is the one the opening would send: the canonical messages, the campaign's
//! starting choices, and the tool list and journal the context ledger builds for this model.

use super::context::{ProviderSessionAdapter, SessionProviderInput};
use super::control_texts::campaign_preparation_message;
use super::tagged::Tagged;
use super::tools::provider_tools;
use crate::stateless_mcp::listing;
use crate::working_context::CheckpointBridge;
use serde_json::{json, Value as Json};
use std::sync::{Arc, PoisonError};
use sylvia_base::json::{self, Dump};
use sylvia_base::{CodedError, CodedResult, JsonMap};
use sylvia_provider::catalog::output_allowance;
use sylvia_provider::ollama_native::speaks_native;
use sylvia_provider::token_estimate::token_estimator;

/// A campaign's first request beside the window of the model that would answer it, in tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningSize {
    /// The most the model holds at once.
    pub window: i64,
    /// The request and the room kept for the reply.
    pub needed: i64,
}

impl OpeningSize {
    /// Whether the opening is expected not to fit.
    pub fn too_large(self) -> bool {
        self.needed > self.window
    }
}

impl ProviderSessionAdapter {
    /// The opening's size for this model, or `None` when nobody has declared its window or its
    /// runtime manages its own. `input` is the campaign's own Game Master chat, with its start
    /// event among the messages.
    pub async fn opening_size(
        self: &Arc<Self>,
        input: &SessionProviderInput,
    ) -> CodedResult<Option<OpeningSize>> {
        let Some(model) = self.provider.model_info() else { return Ok(None) };
        let Some(reserve) = output_allowance(model, false) else { return Ok(None) };
        // Ollama loads the window Sylvia asks for, up to the model's own or the player's limit.
        let window = if speaks_native(model) {
            let most = model.context_figures().requested_context_max.or(model.declared_context_window);
            match model.configured_context_window.filter(|&window| window > 0) {
                Some(configured) => Some(most.map_or(configured, |most| configured.min(most))),
                None => most,
            }
        } else {
            model.context_window()
        };
        let Some(window) = window.filter(|&window| window > 0) else { return Ok(None) };
        let request = self.opening_request(input).await?;
        let bytes = json::dump_bytes(&request, Dump::CANONICAL).len();
        let tokens = token_estimator(self.provider.as_ref()).hook().expected_size(bytes, model);
        Ok(Some(OpeningSize { window, needed: tokens.saturating_add(reserve) }))
    }

    /// The opening's messages and tools as the ledger would send them. The ledger is the
    /// session's own for the call and is dropped after it, so the opening itself starts one.
    async fn opening_request(self: &Arc<Self>, input: &SessionProviderInput) -> CodedResult<Json> {
        let owner = self.turn_owner()?;
        let session_id = input.session.session_id();
        let campaign_id = input
            .session
            .campaign_id()
            .ok_or_else(|| CodedError::new("internal_error", "").with_error_type("AssertionError"))?;
        let mut messages = self.messages(input, self.ranker()?).await?;
        if let Some(boundary) = owner.campaign_preparation_boundary(campaign_id).await? {
            if boundary.preparation.is_some() {
                messages.push(Tagged::plain(campaign_preparation_message(&boundary)));
            }
        }
        let catalog = listing::list_tools(
            owner,
            campaign_id,
            "opening_size",
            None,
            Some(session_id),
            false,
            &*self.ledger_id_source(),
        )
        .await?;
        let (tools, _) = provider_tools(&catalog)?;
        let offered: Vec<JsonMap> = tools.iter().filter_map(Json::as_object).cloned().collect();
        let started = self.session_ledger(session_id).is_some();
        self.ledger_hooks(
            input,
            Arc::new(CheckpointBridge::new()),
            messages.clone(),
            Arc::default(),
            Arc::default(),
        )
        .await?;
        let context_id = self.gm_request_context_id(input).await?;
        let shared = self.session_ledger(session_id).ok_or_else(|| {
            CodedError::new("internal_error", "The opening has no context ledger")
                .with_error_type("RuntimeError")
        })?;
        let mut shared = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let planned = shared.ledger.plan(&messages, &context_id, &Vec::new, Some(&offered), false, false);
        let sent = shared.ledger.sent_tools(Some(&offered), &Vec::new);
        drop(shared);
        if !started {
            self.ledger_store().lock().unwrap_or_else(PoisonError::into_inner).remove(session_id);
        }
        let frame = planned.map_err(|error| {
            CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
        })?;
        Ok(json!({
            "messages": crate::request_data::strip_data_markers(&frame.wire),
            "tools": sent.unwrap_or_default(),
        }))
    }
}
