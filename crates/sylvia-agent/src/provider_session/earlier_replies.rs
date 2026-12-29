//! What one request needs from the owner for its earlier exchanges: each one's saved native reply,
//! and which model context the chat belongs to.
//!
//! A long chat's request goes over hundreds of earlier exchanges, so the replies it refers to come
//! in one read, and the context is read once. Neither is kept for the next request.

use super::context::{ProviderSessionAdapter, SessionProviderInput};
use crate::owner_port::SavedReplies;
use std::sync::Arc;
use sylvia_base::{CodedResult, Json};

/// The owner's answers for one request, read when the first exchange needs them.
pub(crate) struct EarlierReplies<'r> {
    adapter: &'r ProviderSessionAdapter,
    input: &'r SessionProviderInput,
    /// The responses the request's exchanges refer to.
    wanted: Vec<String>,
    /// `Some(None)` for an owner that reads them one at a time.
    saved: Option<Option<SavedReplies>>,
    context_owner: Option<Option<Json>>,
}

impl<'r> EarlierReplies<'r> {
    pub(crate) fn new(
        adapter: &'r ProviderSessionAdapter,
        input: &'r SessionProviderInput,
        wanted: Vec<String>,
    ) -> Self {
        Self { adapter, input, wanted, saved: None, context_owner: None }
    }

    /// One of the wanted responses' saved reply, when there is one.
    pub(crate) async fn reply(&mut self, response_id: &str) -> CodedResult<Option<Arc<Json>>> {
        let owner = self.adapter.turn_owner()?;
        let session = self.input.session.fields();
        let (id, provider, model) =
            (self.input.session.session_id(), &session.provider_id, &session.model_id);
        if self.saved.is_none() {
            self.saved = Some(owner.provider_continuations(id, &self.wanted, provider, model).await?);
        }
        match &self.saved {
            Some(Some(saved)) => saved.get(response_id).cloned().transpose(),
            _ => Ok(owner.provider_continuation(id, response_id, provider, model).await?.map(Arc::new)),
        }
    }

    /// Whether a saved reply belongs to another model context than this chat's.
    pub(crate) async fn is_foreign(&mut self, native: Option<&Json>) -> CodedResult<bool> {
        let at_once = matches!(self.saved, Some(Some(_)));
        if at_once && native.is_none() {
            return Ok(false);
        }
        if !(at_once && self.context_owner.is_some()) {
            let owner = self.adapter.gm_context_owner(self.input).await?;
            self.context_owner = Some(owner.map(Json::Object));
        }
        Ok(match (native, &self.context_owner) {
            (Some(native), Some(Some(owner))) => native.get("context_owner") != Some(owner),
            _ => false,
        })
    }
}
