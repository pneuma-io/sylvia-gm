//! `TurnOwner` for the owner's reads: the GM turn's owner calls, as delegation.
//!
//! Each method is the owner's whole operation (`sylvia_app::authority::turn_reads`, the other
//! authority modules, and the store's own operations).

use crate::commands::params::{rejected, store_error};
use crate::owner_reads::OwnerReads;
use std::sync::Arc;
use sylvia_agent::owner_port::{
    AttemptStarted, HeldWork, LoopRetryNarration, ManualRetryCall, NarrationAttemptStart, RetryRefusal,
    SavedReplies, TurnOwner, YieldingHeldWork,
};
use sylvia_agent::session_loop::campaign::NarrationStream;
use sylvia_agent::session_loop::SessionFailure;
use sylvia_agent::stateless_mcp::listing::CatalogEntry;
use sylvia_agent::stateless_mcp::AuthorityFailure;
use sylvia_app::action_sequences::{self, ComposeRequest, ExecuteRequest};
use sylvia_app::actor_decisions::ActorDecisionRequest;
use sylvia_app::authority::actions::{self, set_aside, ActionError, ActionExecution};
use sylvia_app::authority::actor_decisions as authority_actor_decisions;
use sylvia_app::authority::narration_attempts::{self as narration, NarrationStart};
use sylvia_app::authority::narration_attempts::{RetryNarration, RetryStream};
use sylvia_app::authority::sequence_owner::AuthoritySequences;
use sylvia_app::authority::{
    campaign_file, content_reads, knowledge, player_reads, turn_end, turn_reads, turns,
};
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_domain::authority::ModelDecisionBoundary;
use sylvia_domain::authority::{
    ActionCommand, ActionReceipt, CanonicalEvent, CanonicalReplay, ManualRetryResult, NarrationInterruption,
    PendingMechanicsAction, ProseChannel, RetryNarrationInput,
};
use sylvia_domain::package_library::PackageLockRecord;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::{
    SessionActivityBasis, SessionContext, SessionMessage, SessionMessageKind, SessionRecord,
};
use sylvia_provider::BoxFuture;

/// The loop's Retry narrator, as the application's `manual_retry` runs a narrator.
struct LoopNarration<'n> {
    inner: Box<dyn LoopRetryNarration + 'n>,
}

impl RetryNarration for LoopNarration<'_> {
    type Error = SessionFailure;

    fn narrate<'a>(
        &'a mut self,
        input: RetryNarrationInput,
        stream: &'a mut RetryStream<'_>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), SessionFailure>> + Send + 'a>> {
        Box::pin(async move {
            let mut bridge = RetryStreamBridge { stream };
            self.inner.narrate(input, &mut bridge).await
        })
    }
}

/// The loop's `NarrationStream` over the owner's `RetryStream`. A refused token stops the narrator.
/// The owner keeps its own error and returns it as the Retry's failure, so the message here is
/// only the stop signal.
struct RetryStreamBridge<'s, 't> {
    stream: &'s mut RetryStream<'t>,
}

impl NarrationStream for RetryStreamBridge<'_, '_> {
    fn emit<'a>(
        &'a mut self,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<Vec<JsonMap>>,
    ) -> BoxFuture<'a, CodedResult<()>> {
        Box::pin(async move {
            let blocks =
                response_blocks.map(|blocks| Json::Array(blocks.into_iter().map(Json::Object).collect()));
            self.stream
                .emit(channel, token, blocks.as_ref())
                .await
                .map_err(|refused| rejected(&refused.message))
        })
    }
}

/// A store operation's refusal, in its class.
fn store_failure(error: sylvia_store::StoreError) -> AuthorityFailure {
    AuthorityFailure::Coded(store_error(error))
}

/// An owner refusal in its class (`Domain` keeps a `MechanicsRejected`'s fields).
fn authority_failure(error: ActionError) -> AuthorityFailure {
    match error {
        ActionError::Domain(error) => AuthorityFailure::Domain(error),
        ActionError::Store(error) => AuthorityFailure::Coded(store_error(error)),
    }
}

impl TurnOwner for OwnerReads {
    // The store's lifecycle lives as long as the owner; every command's reads share it.
    fn owner_token(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        Some(std::sync::Arc::clone(self.store().lifecycle())
            as std::sync::Arc<dyn std::any::Any + Send + Sync>)
    }

    fn model_decision_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>> {
        Box::pin(async move {
            turn_reads::model_decision_boundary(self.store(), campaign_id).await.map_err(store_error)
        })
    }

    fn campaign_preparation_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>> {
        Box::pin(async move {
            turn_reads::campaign_preparation_boundary(self.store(), campaign_id).await.map_err(store_error)
        })
    }

    fn current_package_lock<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<PackageLockRecord>> {
        Box::pin(async move {
            turn_reads::current_package_lock(self.store(), campaign_id).await.map_err(store_error)
        })
    }

    fn record_admin_full_audit(&self, payload: JsonMap) -> CodedResult<()> {
        OwnerReads::record_admin_full_audit(self, Json::Object(payload))
    }

    fn campaign_panels<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        // The campaign's panels, with the default `after_revision`.
        Box::pin(async move {
            sylvia_app::authority::campaign_panels::campaign_panels(self.store(), campaign_id, None)
                .await
                .map_err(|error| authority_failure(error).into_coded())
        })
    }

    // The application's `action_sequences` over `AuthoritySequences`, one per call.
    fn action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<Option<JsonMap>, AuthorityFailure>> {
        Box::pin(async move {
            let owner = AuthoritySequences::new(self.store(), self.owner_id());
            // `content.get("sequence_id") == sequence_id`: a saved identity is validated text, so
            // a value that is not text (one the model sent with a call that was refused) finds
            // none. The empty identity stands for it: no saved identity is ever empty.
            let wanted = match sequence_id {
                None | Some(Json::Null) => None,
                Some(Json::String(identity)) => Some(identity.as_str()),
                Some(_) => Some(""),
            };
            action_sequences::action_sequence(&owner, session_id, wanted).await.map_err(authority_failure)
        })
    }

    fn compose_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a ComposeRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        Box::pin(async move {
            let owner = AuthoritySequences::new(self.store(), self.owner_id());
            action_sequences::compose_action_sequence(&owner, request, true).await.map_err(authority_failure)
        })
    }

    fn execute_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a ExecuteRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        Box::pin(async move {
            let owner = AuthoritySequences::new(self.store(), self.owner_id());
            action_sequences::execute_action_sequence(&owner, request, true).await.map_err(authority_failure)
        })
    }

    fn record_mechanics_diagnostic(&self, diagnostic: JsonMap) -> CodedResult<()> {
        // `with self._operation():`, refused once the owner is closing.
        let _operation = self.store().operation().map_err(store_error)?;
        // Kept beside the Full Audit trace in the store's `NarrationState`.
        self.store().narration().record_mechanics_diagnostic(diagnostic);
        Ok(())
    }

    fn provider_continuation<'a>(
        &'a self,
        session_id: &'a str,
        response_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<Json>>> {
        Box::pin(async move {
            turn_reads::provider_continuation(self.store(), session_id, response_id, provider_id, model_id)
                .await
                .map_err(store_error)
        })
    }

    fn provider_continuations<'a>(
        &'a self,
        session_id: &'a str,
        response_ids: &'a [String],
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<SavedReplies>>> {
        Box::pin(async move {
            let store = self.store();
            let read =
                turn_reads::provider_continuations(store, session_id, response_ids, provider_id, model_id);
            let saved = read.await.map_err(store_error)?;
            let coded = |reply: Result<Json, _>| reply.map(std::sync::Arc::new).map_err(store_error);
            Ok(Some(saved.into_iter().map(|(id, reply)| (id, coded(reply))).collect()))
        })
    }

    fn package_record<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
    ) -> BoxFuture<'a, CodedResult<JsonMap>> {
        Box::pin(async move {
            self.store().package_record(package_id, version, sha256).await.map_err(store_error)
        })
    }

    fn package_lock_lineage<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<PackageLockRecord>>> {
        Box::pin(async move {
            let _operation = self.store().operation().map_err(store_error)?;
            let campaign_id = campaign_id.to_owned();
            self.store()
                .call(move |store| store.package_lock_lineage(&campaign_id))
                .await
                .map_err(store_error)
        })
    }

    fn append_agent_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>> {
        Box::pin(async move {
            self.store()
                .append_agent_message(session_id, message_id, kind, content)
                .await
                .map_err(store_error)
        })
    }

    fn append_yielding_message<'a>(
        &'a self,
        leave: sylvia_store::work::SaveLeave,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>> {
        Box::pin(async move {
            let saved = self.store().append_yielding_message(leave, session_id, message_id, content).await;
            saved.map_err(store_error)
        })
    }

    fn catalog<'a>(
        &'a self,
        campaign_id: &'a str,
        include_unexposed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<CatalogEntry>>> {
        Box::pin(async move {
            let _operation = self.store().operation().map_err(store_error)?;
            let tools = content_reads::catalog(self.store(), campaign_id, include_unexposed)
                .await
                .map_err(store_error)?;
            Ok(tools
                .into_iter()
                .map(|tool| CatalogEntry {
                    package_id: tool.package_id,
                    package_version: tool.package_version,
                    package_sha256: tool.package_sha256,
                    name: tool.name,
                    capability: tool.capability,
                    input_schema: tool.input_schema,
                    description: tool.description,
                    model_behavior: tool.model_behavior,
                })
                .collect())
        })
    }

    fn accepted_campaign_plan<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        Box::pin(async move {
            let _operation = self.store().operation().map_err(store_error)?;
            let id = campaign_id.to_owned();
            let plan = self
                .store()
                .call(move |store| store.accepted_campaign_plan(&id))
                .await
                .map_err(store_error)?;
            match plan {
                Some(plan) => Ok(plan.content().clone()),
                None => Err(rejected("Accepted Campaign Plan is unavailable")),
            }
        })
    }

    fn execute_action<'a>(
        &'a self,
        command: &'a ActionCommand,
    ) -> BoxFuture<'a, Result<ActionExecution, AuthorityFailure>> {
        Box::pin(async move {
            let owner_id = self.owner_id();
            actions::execute_action(self.store(), owner_id, command).await.map_err(|error| match error {
                ActionError::Domain(error) => AuthorityFailure::Domain(error),
                ActionError::Store(error) => AuthorityFailure::Coded(store_error(error)),
            })
        })
    }

    fn gm_actor_turn_end<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<turn_end::GmActorTurnEnd>>> {
        Box::pin(
            async move { turn_end::gm_actor_turn_end(self.store(), campaign_id).await.map_err(store_error) },
        )
    }

    fn turn_ends<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<String>>> {
        Box::pin(async move { turn_end::turn_ends(self.store(), campaign_id).await.map_err(store_error) })
    }

    fn gm_turn_up<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<turn_end::TurnUp>>> {
        Box::pin(async move { turn_end::gm_turn_up(self.store(), campaign_id).await.map_err(store_error) })
    }

    fn open_turn<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<turn_end::OpenTurn>>> {
        Box::pin(async move { turn_end::open_turn(self.store(), campaign_id).await.map_err(store_error) })
    }

    fn campaign_narrative_options<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>> {
        Box::pin(async move {
            turn_reads::campaign_narrative_options(self.store(), session_id).await.map_err(store_error)
        })
    }

    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>> {
        Box::pin(
            async move { turns::current_open_turn(self.store(), campaign_id).await.map_err(store_error) },
        )
    }

    fn update_campaign_file<'a>(
        &'a self,
        session_id: &'a str,
        update_id: &'a str,
        updates: Vec<JsonMap>,
        basis_message_ids: Vec<String>,
        turn_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        Box::pin(async move {
            let owner_id = self.owner_id();
            let update = campaign_file::CampaignFileUpdate {
                session_id: session_id.to_owned(),
                update_id: update_id.to_owned(),
                updates,
                basis_message_ids,
                turn_id: turn_id.map(str::to_owned),
            };
            campaign_file::update_campaign_file(self.store(), owner_id, &update)
                .await
                .map_err(authority_failure)
        })
    }

    fn open_question<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<PendingMechanicsAction>>> {
        Box::pin(async move {
            let campaign_id = campaign_id.to_owned();
            self.store()
                .call(move |store| store.pending_mechanics_action(&campaign_id))
                .await
                .map_err(store_error)
        })
    }

    fn set_question_aside<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        question: &'a PendingMechanicsAction,
    ) -> BoxFuture<'a, Result<ActionExecution, AuthorityFailure>> {
        Box::pin(async move {
            set_aside::set_open_question_aside(
                self.store(),
                self.owner_id(),
                session_id,
                request_id,
                question,
            )
            .await
            .map_err(authority_failure)
        })
    }

    fn dropped_last<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>> {
        Box::pin(async move { set_aside::dropped_last(self.store(), campaign_id).await.map_err(store_error) })
    }

    fn search_campaign_knowledge<'a>(
        &'a self,
        campaign_id: &'a str,
        query: &'a Json,
        sources: Option<&'a Json>,
        limit: &'a Json,
        offset: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        Box::pin(async move {
            let request = knowledge::KnowledgeSearch {
                query: query.clone(),
                sources: sources.cloned(),
                limit: limit.clone(),
                offset: offset.clone(),
            };
            knowledge::search_campaign_knowledge(self.store(), campaign_id, &request)
                .await
                .map_err(authority_failure)
        })
    }

    fn read_campaign_reference<'a>(
        &'a self,
        campaign_id: &'a str,
        source: &'a Json,
        path: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        // The MCP server's read passes no `maximum_bytes`: the owner's default.
        Box::pin(async move {
            knowledge::read_campaign_reference(self.store(), campaign_id, source, path, None)
                .await
                .map_err(authority_failure)
        })
    }

    fn actor_decision_request<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ActorDecisionRequest>>> {
        Box::pin(async move {
            authority_actor_decisions::actor_decision_request(self.store(), campaign_id, turn_id)
                .await
                .map_err(|error| authority_failure(error).into_coded())
        })
    }

    fn actor_context<'a>(
        &'a self,
        session_id: &'a str,
        context_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>> {
        Box::pin(async move {
            turn_reads::actor_context(self.store(), session_id, context_id, provider_id, model_id)
                .await
                .map_err(store_error)
        })
    }

    fn actor_decision_command<'a>(
        &'a self,
        request: &'a ActorDecisionRequest,
        choice_id: &'a str,
        session_id: &'a str,
        owner_id: &'a str,
        provider_id: Option<&'a str>,
        model_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<ActionCommand, AuthorityFailure>> {
        Box::pin(async move {
            authority_actor_decisions::actor_decision_command(
                self.store(),
                request,
                choice_id,
                session_id,
                owner_id,
                provider_id,
                model_id,
            )
            .await
            .map_err(authority_failure)
        })
    }

    fn agent_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>> {
        Box::pin(async move {
            let held = self.store().agent_session_work(session_id).await.map_err(store_failure)?;
            let (context, work) = held.split();
            Ok(HeldWork { context, work: Box::new(work) })
        })
    }

    fn agent_session_yielding_work<'a>(
        &'a self,
        session_id: &'a str,
        earlier: Option<SessionContext>,
        stop: Arc<dyn Fn() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Option<YieldingHeldWork>, AuthorityFailure>> {
        Box::pin(async move {
            let held = self.store().agent_session_yielding_work(session_id, earlier, stop).await;
            let held = held.map_err(store_failure)?;
            Ok(held.map(|held| YieldingHeldWork {
                context: held.context,
                work: held.work,
                operation: Box::new(held.operation),
            }))
        })
    }

    fn builder_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>> {
        Box::pin(async move {
            let held = self.store().builder_session_work(session_id).await.map_err(store_failure)?;
            let context = held.context.clone();
            Ok(HeldWork { context, work: Box::new(held) })
        })
    }

    fn campaign_ending_choice_text<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        choice: &'a JsonMap,
    ) -> BoxFuture<'a, Result<String, AuthorityFailure>> {
        Box::pin(async move {
            narration::campaign_ending_choice_text(self.store(), session_id, message_id, choice)
                .await
                .map_err(authority_failure)
        })
    }

    fn player_action_response_basis<'a>(
        &'a self,
        session_id: &'a str,
        action_id: &'a str,
        automatic: bool,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>> {
        Box::pin(async move {
            player_reads::player_action_response_basis(self.store(), session_id, action_id, automatic)
                .await
                .map_err(store_failure)
        })
    }

    fn unresolved_session_interruption<'a>(
        &'a self,
        context: &'a SessionContext,
    ) -> BoxFuture<'a, Result<Option<(NarrationInterruption, bool)>, AuthorityFailure>> {
        Box::pin(async move {
            narration::unresolved_session_interruption(self.store(), context).await.map_err(authority_failure)
        })
    }

    fn narration_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        Box::pin(async move {
            narration::narration_interruption(self.store(), campaign_id, interruption_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn redirect_narration<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        Box::pin(async move {
            narration::redirect_narration(self.store(), session_id, message_id, content, interruption_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn saved_action_receipt<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<ActionReceipt, AuthorityFailure>> {
        Box::pin(async move {
            narration::saved_action_receipt(self.store(), campaign_id, action_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn start_narration_attempt(
        &self,
        start: NarrationAttemptStart,
    ) -> BoxFuture<'_, Result<(), AuthorityFailure>> {
        Box::pin(async move {
            let cancel = start.cancel;
            let start = NarrationStart {
                campaign_id: start.campaign_id,
                attempt_id: start.attempt_id,
                turn_id: start.turn_id,
                cancel: Box::new(move || cancel()),
                last_action_id: start.last_action_id,
                interruption_id: start.interruption_id,
            };
            narration::start_narration_attempt(self.store(), start).await.map_err(authority_failure)
        })
    }

    fn emit_narration_token<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        Box::pin(async move {
            narration::emit_narration_token(
                self.store(),
                campaign_id,
                attempt_id,
                channel,
                token,
                response_blocks,
            )
            .await
            .map_err(authority_failure)
        })
    }

    fn flush_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        Box::pin(async move {
            narration::flush_narration(self.store(), campaign_id, attempt_id).await.map_err(authority_failure)
        })
    }

    fn present_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>> {
        Box::pin(async move {
            narration::present_narration_to_session(self.store(), campaign_id, attempt_id, session_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        Box::pin(async move {
            narration::bind_narration_action(self.store(), campaign_id, attempt_id, action_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn complete_narration_attempt<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>> {
        Box::pin(async move {
            narration::complete_narration_attempt(self.store(), campaign_id, attempt_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn interrupt_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        Box::pin(async move {
            narration::interrupt_narration(self.store(), campaign_id, attempt_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn disconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<f64, AuthorityFailure>> {
        Box::pin(async move {
            narration::disconnect_narration(self.store(), campaign_id, attempt_id, now)
                .await
                .map_err(authority_failure)
        })
    }

    fn reconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, Result<CanonicalReplay, AuthorityFailure>> {
        Box::pin(async move {
            narration::reconnect_narration(self.store(), campaign_id, attempt_id, now, acknowledged_sequence)
                .await
                .map_err(authority_failure)
        })
    }

    fn expire_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>> {
        Box::pin(async move {
            narration::expire_narration(self.store(), campaign_id, attempt_id, now)
                .await
                .map_err(authority_failure)
        })
    }

    fn append_private_provider_record<'a>(
        &'a self,
        record: &'a ProviderPrivateRecord,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        Box::pin(
            async move { self.store().append_private_provider_record(record).await.map_err(store_failure) },
        )
    }

    fn finish_private_provider_attempt<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: &'a str,
        completed: bool,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>> {
        Box::pin(async move {
            self.store()
                .finish_private_provider_attempt(session_id, attempt_id, completed)
                .await
                .map_err(store_failure)
        })
    }

    fn append_session_canonical_references<'a>(
        &'a self,
        session_id: &'a str,
        events: &'a [CanonicalEvent],
    ) -> BoxFuture<'a, Result<Vec<SessionMessage>, AuthorityFailure>> {
        Box::pin(async move {
            self.store().append_session_canonical_references(session_id, events).await.map_err(store_failure)
        })
    }

    fn append_live_steering_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, Result<SessionMessage, AuthorityFailure>> {
        Box::pin(async move {
            self.store()
                .append_live_steering_message(session_id, message_id, kind, content)
                .await
                .map_err(store_failure)
        })
    }

    fn manual_retry<'a>(
        &'a self,
        call: ManualRetryCall,
        on_attempt_started: AttemptStarted<'a>,
        narrator: Box<dyn LoopRetryNarration + 'a>,
    ) -> BoxFuture<'a, Result<ManualRetryResult, RetryRefusal>> {
        Box::pin(async move {
            let cancel = call.cancel;
            let request = narration::ManualRetry {
                campaign_id: call.campaign_id,
                interruption_id: call.interruption_id,
                retry_id: call.retry_id,
                cancel: Box::new(move || cancel()),
            };
            match narration::manual_retry(
                self.store(),
                request,
                on_attempt_started,
                LoopNarration { inner: narrator },
            )
            .await
            {
                Ok(result) => Ok(result),
                Err(narration::RetryFailure::Owner(error)) => {
                    Err(RetryRefusal::Owner(authority_failure(error)))
                }
                Err(narration::RetryFailure::Narrator(error)) => Err(RetryRefusal::Narrator(error)),
            }
        })
    }

    fn retryable_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        failed_attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<NarrationInterruption>, AuthorityFailure>> {
        Box::pin(async move {
            narration::retryable_interruption(self.store(), campaign_id, failed_attempt_id)
                .await
                .map_err(authority_failure)
        })
    }

    fn stop_agent_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<SessionRecord, AuthorityFailure>> {
        Box::pin(async move { self.store().stop_agent_session(session_id).await.map_err(store_failure) })
    }

    fn session_activity_basis<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: Option<&'a str>,
    ) -> BoxFuture<'a, CodedResult<SessionActivityBasis>> {
        Box::pin(async move {
            let _operation = self.store().operation().map_err(store_error)?;
            let (session_id, attempt_id) = (session_id.to_owned(), attempt_id.map(str::to_owned));
            self.store()
                .call(move |store| store.session_activity_basis(&session_id, attempt_id.as_deref()))
                .await
                .map_err(store_error)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::dispatch_types::Failure;
    use sylvia_agent::stateless_mcp::listing::listing_refusal;
    use sylvia_base::CodedError;

    /// A listing the MCP server refuses is not an authority refusal: the fixed
    /// `internal_error` reply, with `ExceptionGroup` in local diagnostics.
    #[test]
    fn a_refused_listing_is_an_internal_fault() {
        let refused =
            CodedError::new("probe_code", "Campaign is transitioning").with_error_type("CommandRejected");
        assert_eq!(
            Failure::from(listing_refusal(refused)),
            Failure::Internal { error_type: "ExceptionGroup" }
        );
    }
}
