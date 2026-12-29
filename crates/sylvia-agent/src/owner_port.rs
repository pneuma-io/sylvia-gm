//! The application owner as a GM turn sees it: the port `sylvia-owner` implements over the store.
//!
//! - [`OpeningReads`]: the reads the request assembly makes.
//! - [`TurnOwner`]: the owner calls a GM turn makes beyond those reads, with the types its
//!   signatures carry ([`ManualRetryCall`], [`HeldWork`], [`NarrationAttemptStart`], the Retry's
//!   [`LoopRetryNarration`] and [`NarrationStream`], the listing's [`CatalogEntry`]).
//! - [`AuthorityFailure`]: an owner operation's failure, in its error class, and the parts of it
//!   a rejected tool call reports ([`AuthorityRefusal`]).
//!
//! The session loop, the stateless MCP tools and the request assembly all depend on this module;
//! it depends only on the session loop's failure type.

use crate::session_loop::SessionFailure;
use std::collections::HashMap;
use std::sync::Arc;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::authority::{
    ActionReceipt, CampaignConstructionBasis, CampaignDisplaySnapshot, CampaignHead, CampaignSnapshot,
    CanonicalEvent, CanonicalEventType, CanonicalReplay, ManualRetryResult, ModelDecisionBoundary,
    ModelToolBehavior, NarrationInterruption, PendingMechanicsAction, ProseChannel,
};
use sylvia_domain::error::{DomainError, MechanicsDetails};
use sylvia_domain::package_library::PackageLockRecord;
use sylvia_domain::provider_records::ProviderPrivateRecord;
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind, SessionRecord};
use sylvia_provider::BoxFuture;

/// The private continuations a request's earlier exchanges refer to, by response, or why one can't be
/// read. A response without one is left out.
pub type SavedReplies = HashMap<String, CodedResult<Arc<Json>>>;

/// The reads the request assembly makes.
pub trait OpeningReads: Send + Sync {
    fn session_context<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionContext>>;

    /// The session without its messages. By default [`Self::session_context`]'s; an owner with a
    /// read of just the session overrides it, as a long campaign's chat is slow to load.
    fn session_record<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<SessionRecord>> {
        Box::pin(async move { Ok(self.session_context(session_id).await?.session) })
    }

    /// [`Self::session_context`] now, given the same chat read `earlier`. By default it is read
    /// again; an owner that can read just the messages saved since overrides it.
    fn session_context_since<'a>(
        &'a self,
        earlier: SessionContext,
    ) -> BoxFuture<'a, CodedResult<SessionContext>> {
        Box::pin(async move { self.session_context(&earlier.session.fields().session_id).await })
    }

    /// The sequence of the session's last saved message, 0 before its first. Messages are only ever
    /// added, so a later read up to it finds the chat as it is now. `None`, the default, from an
    /// owner that would have to read the chat to say.
    fn last_message_sequence<'a>(&'a self, _session_id: &'a str) -> BoxFuture<'a, CodedResult<Option<i64>>> {
        Box::pin(async { Ok(None) })
    }

    /// The session's evidence messages whose content `kind` is one of `content_kinds`, in order.
    /// By default those of [`Self::session_context`]'s messages; an owner with a read of just
    /// those messages overrides it.
    fn session_evidence<'a>(
        &'a self,
        session_id: &'a str,
        content_kinds: &'a [&'a str],
    ) -> BoxFuture<'a, CodedResult<Vec<SessionMessage>>> {
        Box::pin(async move {
            let context = self.session_context(session_id).await?;
            Ok(context
                .messages
                .into_iter()
                .filter(|message| message.kind() == SessionMessageKind::Evidence)
                .filter(|message| {
                    message
                        .content()
                        .get("kind")
                        .and_then(Json::as_str)
                        .is_some_and(|kind| content_kinds.contains(&kind))
                })
                .collect())
        })
    }

    /// The GM context owner a package declares, if any.
    fn model_context_owner<'a>(&'a self, campaign_id: &'a str)
        -> BoxFuture<'a, CodedResult<Option<JsonMap>>>;

    fn player_action_context<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    fn player_action_response_context<'a>(
        &'a self,
        campaign_id: &'a str,
        response: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    fn action_sequence_response_results<'a>(
        &'a self,
        session_id: &'a str,
        basis_message_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<JsonMap>>>;

    fn canonical_replay<'a>(
        &'a self,
        campaign_id: &'a str,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, CodedResult<CanonicalReplay>>;

    fn ruleset_gm_operating_guide<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<String>>>;

    fn model_context_snapshot<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignDisplaySnapshot, Option<ModelDecisionBoundary>)>>;

    /// Read when the adapter was given no knowledge.
    fn campaign_knowledge_catalog<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    fn package_text_file<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
        path: &'a str,
        maximum_bytes: i64,
    ) -> BoxFuture<'a, CodedResult<String>>;

    fn snapshot<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignSnapshot>>;

    /// The snapshot without its history, for the reads that use only the campaign's current
    /// state, turns, continuity and last event sequence. By default the head of [`Self::snapshot`];
    /// an owner with a cheaper read of the same fields overrides it.
    fn campaign_head<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<CampaignHead>> {
        Box::pin(async move { self.snapshot(campaign_id).await.map(CampaignHead::from) })
    }

    /// The campaign head and one action's canonical events in sequence order, read together. By
    /// default from [`Self::snapshot`]; an owner with a read of just those events overrides it.
    fn campaign_action_events<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignHead, Vec<CanonicalEvent>)>> {
        Box::pin(async move {
            let mut snapshot = self.snapshot(campaign_id).await?;
            let events = std::mem::take(&mut snapshot.events);
            let last_event_sequence = events.last().map_or(0, |event| event.sequence);
            let mut head = CampaignHead::from(snapshot);
            head.last_event_sequence = last_event_sequence;
            let events =
                events.into_iter().filter(|event| event.action_id.as_deref() == Some(action_id)).collect();
            Ok((head, events))
        })
    }

    /// Every TALK event in sequence order: the words the player was shown. By default those of
    /// [`Self::canonical_replay`]. An owner overrides this and each read below of one part of the
    /// history: a long campaign's whole history must not be loaded for each step of a reply.
    fn campaign_talk<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        Box::pin(async move {
            let mut events = self.canonical_replay(campaign_id, 0).await?.canonical;
            events.retain(|event| event.event_type == CanonicalEventType::Talk);
            Ok(events)
        })
    }

    /// The campaign head and every TALK event, read together.
    fn campaign_head_and_talk<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<(CampaignHead, Vec<CanonicalEvent>)>> {
        Box::pin(async move {
            let snapshot = self.snapshot(campaign_id).await?;
            let talk = |event: &&CanonicalEvent| event.event_type == CanonicalEventType::Talk;
            let talk = snapshot.events.iter().filter(talk).cloned().collect();
            Ok((CampaignHead::from(snapshot), talk))
        })
    }

    /// The canonical events of these actions, in sequence order.
    fn events_of_actions<'a>(
        &'a self,
        campaign_id: &'a str,
        action_ids: &'a [&'a str],
    ) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        Box::pin(async move {
            let mut events = self.snapshot(campaign_id).await?.events;
            events.retain(|event| event.action_id.as_deref().is_some_and(|id| action_ids.contains(&id)));
            Ok(events)
        })
    }

    /// The tool results, in sequence order, of the actions committed after `sequence`.
    fn results_committed_after<'a>(
        &'a self,
        campaign_id: &'a str,
        sequence: i64,
    ) -> BoxFuture<'a, CodedResult<Vec<CanonicalEvent>>> {
        Box::pin(async move {
            let mut events = self.snapshot(campaign_id).await?.events;
            let committed: Vec<Option<String>> = events
                .iter()
                .filter(|event| event.event_type == CanonicalEventType::ActionCommitted)
                .filter(|event| event.sequence > sequence)
                .map(|event| event.action_id.clone())
                .collect();
            events.retain(|event| {
                event.event_type == CanonicalEventType::ToolResult && committed.contains(&event.action_id)
            });
            Ok(events)
        })
    }

    /// The id of every committed action, in the order they were committed.
    fn committed_action_ids<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<String>>> {
        Box::pin(async move {
            let events = self.snapshot(campaign_id).await?.events;
            Ok(events
                .into_iter()
                .filter(|event| event.event_type == CanonicalEventType::ActionCommitted)
                .filter_map(|event| event.action_id)
                .collect())
        })
    }

    fn campaign_construction_basis<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<CampaignConstructionBasis>>;
}

/// The owner calls a GM turn makes beyond the request assembly's reads: each is the owner's whole
/// operation, locks included.
pub trait TurnOwner: OpeningReads {
    /// An object alive exactly as long as the application owner, under which state shared by
    /// every adapter the owner runs is kept (the context ledgers). `None`: each adapter keeps its
    /// own.
    fn owner_token(&self) -> Option<std::sync::Arc<dyn std::any::Any + Send + Sync>> {
        None
    }

    /// The current actor or side decision scope.
    fn model_decision_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>>;

    /// The required starting choices, if any.
    fn campaign_preparation_boundary<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<ModelDecisionBoundary>>>;

    fn current_package_lock<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<PackageLockRecord>>;

    /// Kept only while Admin Full Audit is on.
    fn record_admin_full_audit(&self, payload: JsonMap) -> CodedResult<()>;

    /// Bounded metadata-only mechanics evidence: `kind`, `privacy`, then the session, turn,
    /// action, tool, rejection code, validation field paths and whether state changed, in that
    /// key order.
    fn record_mechanics_diagnostic(&self, diagnostic: JsonMap) -> CodedResult<()>;

    /// The campaign's current panels and player controls.
    fn campaign_panels<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// The latest saved action sequence (of that identity, when one is given), as read; `None`
    /// when there is none. `sequence_id` is compared as a JSON value.
    fn action_sequence<'a>(
        &'a self,
        session_id: &'a str,
        sequence_id: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<Option<JsonMap>, AuthorityFailure>>;

    fn compose_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ComposeRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    fn execute_action_sequence_from_agent<'a>(
        &'a self,
        request: &'a sylvia_app::action_sequences::ExecuteRequest,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// One selected provider exchange's private continuation, as stored.
    fn provider_continuation<'a>(
        &'a self,
        session_id: &'a str,
        response_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<Json>>>;

    /// The private continuations of the given responses, as [`Self::provider_continuation`] reads
    /// each, in one read. By default `None`: they are read one at a time.
    fn provider_continuations<'a>(
        &'a self,
        _session_id: &'a str,
        _response_ids: &'a [String],
        _provider_id: &'a str,
        _model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<SavedReplies>>> {
        Box::pin(async { Ok(None) })
    }

    fn package_record<'a>(
        &'a self,
        package_id: &'a str,
        version: &'a str,
        sha256: &'a str,
    ) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// Every lock the campaign has had, oldest first.
    fn package_lock_lineage<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Vec<PackageLockRecord>>>;

    fn append_agent_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>>;

    /// The campaign's admitted tools, as the MCP listing reads them.
    fn catalog<'a>(
        &'a self,
        campaign_id: &'a str,
        include_unexposed: bool,
    ) -> BoxFuture<'a, CodedResult<Vec<CatalogEntry>>>;

    /// `accepted_campaign_plan(campaign_id).content`: refused with `CommandRejected("Accepted
    /// Campaign Plan is unavailable")` when there is none.
    fn accepted_campaign_plan<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// The Campaign File note types one DM session may write, and their choices.
    fn campaign_narrative_options<'a>(&'a self, session_id: &'a str) -> BoxFuture<'a, CodedResult<JsonMap>>;

    /// One mechanic executed by the owner, refused in its error class.
    fn execute_action<'a>(
        &'a self,
        command: &'a sylvia_domain::authority::ActionCommand,
    ) -> BoxFuture<'a, Result<sylvia_app::authority::actions::ActionExecution, AuthorityFailure>>;

    /// The turn end a GM-controlled actor's turn takes when the player leaves it
    /// (`sylvia_app::authority::turn_end`). An owner without one offers none.
    fn gm_actor_turn_end<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::authority::turn_end::GmActorTurnEnd>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(None) })
    }

    /// The question from the rules the campaign is waiting on, if any. An owner without one never
    /// lists the operation that sets it aside.
    fn open_question<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<PendingMechanicsAction>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(None) })
    }

    /// `question` set aside because the player asked for it in words
    /// (`sylvia_app::authority::actions::set_aside::set_open_question_aside`).
    fn set_question_aside<'a>(
        &'a self,
        session_id: &'a str,
        request_id: &'a str,
        question: &'a PendingMechanicsAction,
    ) -> BoxFuture<'a, Result<sylvia_app::authority::actions::ActionExecution, AuthorityFailure>> {
        let _ = (session_id, request_id, question);
        Box::pin(async {
            Err(AuthorityFailure::Domain(DomainError::command_rejected_with(
                "Questions from the rules can't be set aside here",
                "mechanics_choice_unavailable",
                Vec::new(),
            )))
        })
    }

    /// The operation whose question was set aside, while that is the last thing the rules did
    /// (`sylvia_app::authority::actions::set_aside::dropped_last`).
    fn dropped_last<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(None) })
    }

    /// The turn ends the campaign's Ruleset declares (`sylvia_app::authority::turn_end`).
    fn turn_ends<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Vec<String>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(Vec::new()) })
    }

    /// The GM-controlled actor whose turn is up, in play that goes by turns
    /// (`sylvia_app::authority::turn_end`).
    fn gm_turn_up<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::authority::turn_end::TurnUp>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(None) })
    }

    /// The turn that is open now (`sylvia_app::authority::turn_end`). An owner without a declared
    /// turn end has none.
    fn open_turn<'a>(
        &'a self,
        campaign_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::authority::turn_end::OpenTurn>>> {
        let _ = campaign_id;
        Box::pin(async { Ok(None) })
    }

    /// The saved attempt facts the activity indicator reads, without the conversation.
    fn session_activity_basis<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: Option<&'a str>,
    ) -> BoxFuture<'a, CodedResult<sylvia_domain::session::SessionActivityBasis>>;

    /// The campaign's open TURN, if any.
    fn current_open_turn<'a>(&'a self, campaign_id: &'a str) -> BoxFuture<'a, CodedResult<Option<String>>>;

    /// One validated Campaign File batch committed, refused in its error class.
    fn update_campaign_file<'a>(
        &'a self,
        session_id: &'a str,
        update_id: &'a str,
        updates: Vec<JsonMap>,
        basis_message_ids: Vec<String>,
        turn_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// The arguments as the MCP request gave them (the owner checks their types itself).
    fn search_campaign_knowledge<'a>(
        &'a self,
        campaign_id: &'a str,
        query: &'a Json,
        sources: Option<&'a Json>,
        limit: &'a Json,
        offset: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// One opted-in actor's observation and offered operations, or `None` when the campaign's
    /// package does not isolate participants.
    fn actor_decision_request<'a>(
        &'a self,
        campaign_id: &'a str,
        turn_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<sylvia_app::actor_decisions::ActorDecisionRequest>>>;

    /// Only the selected participant's private provider-compatible history, `None` when it has
    /// none.
    fn actor_context<'a>(
        &'a self,
        session_id: &'a str,
        context_id: &'a str,
        provider_id: &'a str,
        model_id: &'a str,
    ) -> BoxFuture<'a, CodedResult<Option<JsonMap>>>;

    /// The engine command for one offered choice, bound to the request's authoritative actor and
    /// revision.
    fn actor_decision_command<'a>(
        &'a self,
        request: &'a sylvia_app::actor_decisions::ActorDecisionRequest,
        choice_id: &'a str,
        session_id: &'a str,
        owner_id: &'a str,
        provider_id: Option<&'a str>,
        model_id: Option<&'a str>,
    ) -> BoxFuture<'a, Result<sylvia_domain::authority::ActionCommand, AuthorityFailure>>;

    fn read_campaign_reference<'a>(
        &'a self,
        campaign_id: &'a str,
        source: &'a Json,
        path: &'a Json,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    // The session loop's DM run. Each answer keeps its error class (`AuthorityFailure`), since
    // the loop catches `CommandRejected` and reports its code.

    /// The session's context, read once its campaign's work is held; the work is released when
    /// the returned guard drops.
    fn agent_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>>;

    /// The same for work that gives way to the player ([`sylvia_store::work`]): a player's action, or a
    /// change of the campaign's rules or lifecycle, calls `stop`. `None` while one of those is under way.
    /// Given the chat read `earlier`, only the messages saved since need to be read.
    fn agent_session_yielding_work<'a>(
        &'a self,
        session_id: &'a str,
        earlier: Option<SessionContext>,
        stop: Arc<dyn Fn() + Send + Sync>,
    ) -> BoxFuture<'a, Result<Option<YieldingHeldWork>, AuthorityFailure>>;

    /// Append one evidence message of that work by the `leave` it was given, which ends once it is saved.
    fn append_yielding_message<'a>(
        &'a self,
        leave: sylvia_store::work::SaveLeave,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, CodedResult<SessionMessage>>;

    /// A Builder session's context under its held work.
    fn builder_session_work<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<HeldWork, AuthorityFailure>>;

    fn campaign_ending_choice_text<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        choice: &'a JsonMap,
    ) -> BoxFuture<'a, Result<String, AuthorityFailure>>;

    fn player_action_response_basis<'a>(
        &'a self,
        session_id: &'a str,
        action_id: &'a str,
        automatic: bool,
    ) -> BoxFuture<'a, Result<JsonMap, AuthorityFailure>>;

    /// The interruption plain input would leave behind, and whether it can be redirected.
    fn unresolved_session_interruption<'a>(
        &'a self,
        context: &'a SessionContext,
    ) -> BoxFuture<'a, Result<Option<(NarrationInterruption, bool)>, AuthorityFailure>>;

    fn narration_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    fn redirect_narration<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        content: &'a JsonMap,
        interruption_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    fn saved_action_receipt<'a>(
        &'a self,
        campaign_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<ActionReceipt, AuthorityFailure>>;

    fn start_narration_attempt(
        &self,
        start: NarrationAttemptStart,
    ) -> BoxFuture<'_, Result<(), AuthorityFailure>>;

    fn emit_narration_token<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<&'a Json>,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    fn flush_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    /// Show the player the live response so far: commit its buffered TALK, give the session its
    /// references to what the move presents (a beat's words before its result cards), then move
    /// the presentation point to the latest canonical event, so the story is never behind the
    /// panels. Returns the presented events in that story order.
    fn present_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>>;

    fn bind_narration_action<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        action_id: &'a str,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    fn complete_narration_attempt<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Vec<CanonicalEvent>, AuthorityFailure>>;

    fn interrupt_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    fn disconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<f64, AuthorityFailure>>;

    fn reconnect_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
        acknowledged_sequence: i64,
    ) -> BoxFuture<'a, Result<CanonicalReplay, AuthorityFailure>>;

    fn expire_narration<'a>(
        &'a self,
        campaign_id: &'a str,
        attempt_id: &'a str,
        now: f64,
    ) -> BoxFuture<'a, Result<NarrationInterruption, AuthorityFailure>>;

    fn append_private_provider_record<'a>(
        &'a self,
        record: &'a ProviderPrivateRecord,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    fn finish_private_provider_attempt<'a>(
        &'a self,
        session_id: &'a str,
        attempt_id: &'a str,
        completed: bool,
    ) -> BoxFuture<'a, Result<(), AuthorityFailure>>;

    fn append_session_canonical_references<'a>(
        &'a self,
        session_id: &'a str,
        events: &'a [CanonicalEvent],
    ) -> BoxFuture<'a, Result<Vec<SessionMessage>, AuthorityFailure>>;

    fn append_live_steering_message<'a>(
        &'a self,
        session_id: &'a str,
        message_id: &'a str,
        kind: SessionMessageKind,
        content: &'a JsonMap,
    ) -> BoxFuture<'a, Result<SessionMessage, AuthorityFailure>>;

    /// One manual Retry under the campaign's work. A failure after the Retry's attempt started
    /// interrupts the still-live attempt before it is returned.
    fn manual_retry<'a>(
        &'a self,
        call: ManualRetryCall,
        on_attempt_started: AttemptStarted<'a>,
        narrator: Box<dyn LoopRetryNarration + 'a>,
    ) -> BoxFuture<'a, Result<ManualRetryResult, RetryRefusal>>;

    fn retryable_interruption<'a>(
        &'a self,
        campaign_id: &'a str,
        failed_attempt_id: &'a str,
    ) -> BoxFuture<'a, Result<Option<NarrationInterruption>, AuthorityFailure>>;

    /// The owner's Stop Session.
    fn stop_agent_session<'a>(
        &'a self,
        session_id: &'a str,
    ) -> BoxFuture<'a, Result<SessionRecord, AuthorityFailure>>;
}

/// `manual_retry`'s keyword arguments, beside its callbacks.
pub struct ManualRetryCall {
    pub campaign_id: String,
    pub interruption_id: String,
    pub retry_id: String,
    /// `cancel`: the Retry's cancel callback.
    pub cancel: Arc<dyn Fn() + Send + Sync>,
}

/// Run once the Retry's attempt started, before its narrator. A failure is the narrator's
/// failure.
pub type AttemptStarted<'a> = Box<dyn FnOnce() -> BoxFuture<'a, Result<(), SessionFailure>> + Send + 'a>;

/// The loop's Retry, emitting into the Retry's attempt.
pub trait LoopRetryNarration: Send {
    fn narrate<'a>(
        &'a mut self,
        input: sylvia_domain::authority::RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>>;
}

/// How `manual_retry` fails: the owner's own refusal (one a token's emit raised included), or
/// the narrator's error.
#[derive(Debug)]
pub enum RetryRefusal {
    Owner(AuthorityFailure),
    Narrator(SessionFailure),
}

/// `agent_session_work`'s answer: the session's context, with the held work. The work is
/// released when this drops.
pub struct HeldWork {
    pub context: SessionContext,
    pub work: Box<dyn Send>,
}

/// `agent_session_yielding_work`'s answer: the session's context, with the work each of its saves asks
/// leave of. Both end when this drops.
pub struct YieldingHeldWork {
    pub context: SessionContext,
    pub work: sylvia_store::work::YieldingWork,
    pub operation: Box<dyn Send>,
}

/// `start_narration_attempt`'s keyword arguments.
pub struct NarrationAttemptStart {
    pub campaign_id: String,
    pub attempt_id: String,
    pub turn_id: String,
    /// `cancel`: the run's `control.cancel`.
    pub cancel: Arc<dyn Fn() + Send + Sync>,
    pub last_action_id: Option<String>,
    pub interruption_id: Option<String>,
}

/// `NarrationStream`: where a retry's narrator emits its tokens.
pub trait NarrationStream: Send {
    fn emit<'a>(
        &'a mut self,
        channel: ProseChannel,
        token: &'a str,
        response_blocks: Option<Vec<JsonMap>>,
    ) -> BoxFuture<'a, CodedResult<()>>;
}

/// One tool of [`TurnOwner::catalog`]: the fields the listing reads.
#[derive(Debug, Clone, PartialEq)]
pub struct CatalogEntry {
    pub package_id: String,
    pub package_version: String,
    pub package_sha256: String,
    pub name: String,
    pub capability: String,
    pub input_schema: JsonMap,
    pub description: String,
    pub model_behavior: ModelToolBehavior,
}

/// The parts of an `AuthorityError` that [`safe_error`] reads.
#[derive(Debug, Clone, Copy)]
pub struct AuthorityRefusal<'a> {
    /// The error's class name.
    pub error_type: &'a str,
    pub code: &'a str,
    /// The error's message; for a `RulesetPreconditionRejected`, its safe reason.
    pub message: &'a str,
    /// The fields of a `MechanicsRejected` (or `RulesetPreconditionRejected`).
    pub mechanics: Option<&'a MechanicsDetails>,
}

impl<'a> AuthorityRefusal<'a> {
    /// An `AuthorityError` the domain raised; `None` for any other exception.
    pub fn of_domain(error: &'a DomainError) -> Option<Self> {
        match error {
            DomainError::Rejected { error_type, code, message, mechanics, .. } => {
                Some(Self { error_type, code, message, mechanics: mechanics.as_deref() })
            }
            _ => None,
        }
    }

    /// An `AuthorityError` reported as a coded error (its class kept in `error_type`).
    pub fn of_coded(error: &'a CodedError) -> Self {
        Self {
            error_type: error.error_type.unwrap_or("CommandRejected"),
            code: &error.code,
            message: &error.message,
            mechanics: None,
        }
    }

    pub(crate) fn is_mechanics(&self) -> bool {
        matches!(self.error_type, "MechanicsRejected" | "RulesetPreconditionRejected")
    }
}

/// An owner operation's failure, in its error class. A domain error keeps a `MechanicsRejected`'s
/// fields, which a coded error cannot carry.
#[derive(Debug, Clone)]
pub enum AuthorityFailure {
    Domain(DomainError),
    Coded(CodedError),
}

impl AuthorityFailure {
    /// The parts [`crate::stateless_mcp::safe_error`] reads, when the failure is an authority
    /// refusal.
    pub fn refusal(&self) -> Option<AuthorityRefusal<'_>> {
        match self {
            Self::Domain(error) => AuthorityRefusal::of_domain(error),
            Self::Coded(error) => is_authority_error(error).then(|| AuthorityRefusal::of_coded(error)),
        }
    }

    /// Whether it is a `CommandRejected` or one of its subclasses.
    pub fn is_command_rejected(&self) -> bool {
        self.refusal().is_some_and(|refusal| {
            matches!(
                refusal.error_type,
                "CommandRejected" | "MechanicsRejected" | "RulesetPreconditionRejected"
            )
        })
    }

    /// The error as a caller that does not catch it sees it.
    pub fn into_coded(self) -> CodedError {
        match self {
            Self::Domain(error) => domain_error(error),
            Self::Coded(error) => error,
        }
    }
}

impl From<CodedError> for AuthorityFailure {
    fn from(error: CodedError) -> Self {
        Self::Coded(error)
    }
}

impl From<DomainError> for AuthorityFailure {
    fn from(error: DomainError) -> Self {
        Self::Domain(error)
    }
}

/// Whether a coded error is an authority refusal, which the turn catches.
pub fn is_authority_error(error: &CodedError) -> bool {
    matches!(
        error.error_type,
        None | Some(
            "AuthorityError"
                | "CommandRejected"
                | "MechanicsRejected"
                | "RulesetPreconditionRejected"
                | "StaleRevision"
                | "WrongOwner"
                | "WrongWriter"
                | "IdempotencyConflict"
                | "OwnerConflict"
                | "SchemaIdentityError"
                | "PortableRecoveryFailure"
        )
    )
}

/// A domain exception as the caller sees it: a refusal in its class, anything else unexpected.
fn domain_error(error: DomainError) -> CodedError {
    error.rejection().unwrap_or_else(|| {
        CodedError::new("internal_error", error.message()).with_error_type(error.python_class())
    })
}
