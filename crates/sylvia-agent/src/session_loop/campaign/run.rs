//! The DM run: `run` admits one DM input (or a campaign's opening) and drives its provider, with
//! its event sink ([`DmEvents`]), the attempt's unwinding and its activity records.

use super::*;

/// What the provider loop's events ended with, beside the provider's own outcome.
#[derive(Default)]
struct Outcome {
    receipts: Vec<MechanicsExecutionReceipt>,
    /// A mechanic awaiting a choice ends the run there, with this result.
    early: Option<SessionRunResult>,
}

/// The DM provider's event sink: each event, in order.
struct DmEvents<'a> {
    run: &'a CampaignSessionLoop,
    request: &'a SessionRunRequest,
    active: &'a ActiveRun,
    provider_id: String,
    model_id: String,
    initial_high_water: i64,
    source_order: i64,
    outcome: Outcome,
}

impl DmEvents<'_> {
    async fn handle(&mut self, event: ProviderEvent, source_order: i64) -> Result<(), SessionFailure> {
        let owner = self.run.owner.as_ref();
        let (request, active) = (self.request, self.active);
        active.control.progress.observe();
        if active.control.cancelled() {
            return Err(failure(rejected("Agent session provider work was cancelled")));
        }
        match event {
            ProviderEvent::PrivateReasoning { text, response_id } => {
                self.private_record(text, response_id, "thinking", source_order).await
            }
            ProviderEvent::PrivateContinuation { text, response_id } => {
                self.private_record(text, Some(response_id), "continuation", source_order).await
            }
            ProviderEvent::SafeThink { text } => owner
                .emit_narration_token(
                    &active.campaign_id,
                    &active.attempt_id,
                    ProseChannel::SafeThink,
                    &text,
                    None,
                )
                .await
                .map_err(owner_failure),
            ProviderEvent::Talk { text, response_blocks, .. } => {
                let blocks =
                    response_blocks.map(|blocks| Json::Array(blocks.into_iter().map(Json::Object).collect()));
                owner
                    .emit_narration_token(
                        &active.campaign_id,
                        &active.attempt_id,
                        ProseChannel::Talk,
                        &text,
                        blocks.as_ref(),
                    )
                    .await
                    .map_err(owner_failure)
            }
            ProviderEvent::Action { command, feedback } => {
                owner
                    .flush_narration(&active.campaign_id, &active.attempt_id)
                    .await
                    .map_err(owner_failure)?;
                let receipt = match stateless_mcp::execute::execute_action(
                    owner,
                    &command,
                    self.run.ids.as_ref(),
                )
                .await
                {
                    Ok(receipt) => receipt,
                    Err(AuthorityFailure::Domain(error)) if error.mechanics().is_some() => {
                        let Some(feedback) = feedback else {
                            return Err(owner_failure(AuthorityFailure::Domain(error)));
                        };
                        let details = error.mechanics().expect("checked above");
                        let rejection = crate::session_loop::mechanics_rejection_feedback(
                            error.code().unwrap_or_default(),
                            error.message(),
                            details,
                        );
                        feedback.set_rejection(Some(rejection));
                        return Ok(());
                    }
                    Err(error) => return Err(owner_failure(error)),
                };
                match receipt {
                    ActionExecution::AwaitingChoice(receipt) => {
                        self.outcome.receipts.push(MechanicsExecutionReceipt::AwaitingChoice(receipt));
                        owner
                            .complete_narration_attempt(&active.campaign_id, &active.attempt_id)
                            .await
                            .map_err(owner_failure)?;
                        self.run
                            .record_gm_turn_activity(
                                request.ids(),
                                request.input_kind == SessionInputKind::CampaignStart,
                            )
                            .await?;
                        let canonical =
                            self.run.canonical_since(&active.campaign_id, self.initial_high_water).await?;
                        owner
                            .append_session_canonical_references(&request.session_id, &canonical)
                            .await
                            .map_err(owner_failure)?;
                        self.outcome.early = Some(SessionRunResult {
                            canonical,
                            receipts: std::mem::take(&mut self.outcome.receipts),
                            interruption: None,
                            chat: None,
                        });
                        Ok(())
                    }
                    ActionExecution::Receipt(receipt) => {
                        let action_id = receipt.action_id.clone();
                        self.outcome.receipts.push(MechanicsExecutionReceipt::Action(receipt));
                        owner
                            .bind_narration_action(&active.campaign_id, &active.attempt_id, &action_id)
                            .await
                            .map_err(owner_failure)?;
                        self.run.record_mechanics_activity(request.ids(), source_order, &action_id).await
                    }
                }
            }
            ProviderEvent::Evidence { message_id, payload } => {
                let mut content = payload;
                let activity = object(vec![
                    ("attempt_id", json!(request.attempt_id)),
                    ("basis_message_id", json!(request.message_id)),
                    ("source_order", json!(source_order)),
                ]);
                content.insert("activity".into(), Json::Object(activity));
                owner
                    .append_agent_message(
                        &request.session_id,
                        &message_id,
                        SessionMessageKind::Evidence,
                        &content,
                    )
                    .await
                    .map_err(failure)?;
                Ok(())
            }
            ProviderEvent::Present => {
                // The owner gives the session its references, words first, before it moves the
                // presentation point, so the story is never behind the panels.
                owner
                    .present_narration(&active.campaign_id, &active.attempt_id, &request.session_id)
                    .await
                    .map_err(owner_failure)?;
                Ok(())
            }
            ProviderEvent::ProseComplete => Err(failure(type_error("Unknown provider event"))),
        }
    }

    /// A private reasoning or continuation record, kept apart from the session's messages.
    async fn private_record(
        &self,
        text: String,
        response_id: Option<String>,
        kind: &str,
        source_order: i64,
    ) -> Result<(), SessionFailure> {
        if text.is_empty() {
            return Ok(());
        }
        let request = self.request;
        let record = ProviderPrivateRecord {
            session_id: request.session_id.clone(),
            attempt_id: request.attempt_id.clone(),
            response_id: response_id
                .filter(|id| !id.is_empty())
                .unwrap_or_else(|| request.attempt_id.clone()),
            turn_id: request.turn_id.clone(),
            basis_message_id: request.message_id.clone(),
            source_order,
            provider_id: self.provider_id.clone(),
            model_id: self.model_id.clone(),
            kind: kind.to_owned(),
            payload: text,
        };
        self.run.owner.append_private_provider_record(&record).await.map_err(owner_failure)
    }
}

impl SessionEvents for DmEvents<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>> {
        Box::pin(async move {
            let source_order = self.source_order;
            self.source_order += 1;
            match self.handle(event, source_order).await {
                // A run that ended at an awaited choice stops its provider there.
                Ok(()) if self.outcome.early.is_some() => Err(SessionProviderError {
                    error: failure(rejected("The run ended at a choice")),
                    loop_reason: None,
                }),
                Ok(()) => Ok(()),
                Err(error) => Err(SessionProviderError { error, loop_reason: None }),
            }
        })
    }

    /// A DM response is shown as it is played.
    fn shows_beats(&self) -> bool {
        true
    }
}

impl CampaignSessionLoop {
    /// One DM turn (or a campaign's opening) to its end.
    pub async fn run(
        &self,
        request: SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
    ) -> Result<SessionRunResult, SessionFailure> {
        self.reserve_session(&request.session_id).await?;
        let _reservation = Reservation { state: &self.state, session_id: request.session_id.clone() };
        let held = self.owner.agent_session_work(&request.session_id).await.map_err(owner_failure)?;
        let HeldWork { context, work } = held;
        let outcome = self.run_with_session_work(request, provider, context).await;
        drop(work);
        outcome
    }

    async fn run_with_session_work(
        &self,
        mut request: SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
        context: SessionContext,
    ) -> Result<SessionRunResult, SessionFailure> {
        let owner = self.owner.as_ref();
        let Some(campaign_id) = context.session.campaign_id().map(str::to_owned) else {
            return Err(failure(rejected("DM sessions require campaign authority")));
        };
        if let Some(choice) = request.campaign_ending_choice.clone() {
            let redirecting = request.redirect_interruption_id.as_deref().is_some_and(|id| !id.is_empty());
            if request.input_kind != SessionInputKind::User || redirecting {
                return Err(failure(rejected("Ending choices require ordinary idle player input")));
            }
            let text = owner
                .campaign_ending_choice_text(&request.session_id, &request.message_id, &choice)
                .await
                .map_err(owner_failure)?;
            request.ooc_text = Some(text);
        }
        if let Some(choice) = request.level_up_choice.clone() {
            let redirecting = request.redirect_interruption_id.as_deref().is_some_and(|id| !id.is_empty());
            if request.input_kind != SessionInputKind::User
                || redirecting
                || request.campaign_ending_choice.is_some()
            {
                return Err(failure(rejected("Level-up choices require ordinary idle player input")));
            }
            let text = owner
                .level_up_choice_text(&request.session_id, &request.message_id, &choice)
                .await
                .map_err(owner_failure)?;
            request.ooc_text = Some(text);
        }
        let terminal = context.messages.iter().any(|message| {
            content_is(message, "attempt_id", &request.attempt_id)
                && ((content_is(message, "kind", "gm_turn_activity")
                    && content_is(message, "activity", "turn_completed"))
                    || (content_is(message, "kind", "session_attempt_terminal")
                        && content_is(message, "status", "interrupted")))
        });
        if terminal {
            let error =
                CodedError::new("idempotency_conflict", "Agent session attempt identity is already terminal")
                    .with_error_type("IdempotencyConflict");
            return Err(failure(error));
        }
        let initial_high_water =
            owner.campaign_head(&campaign_id).await.map_err(failure)?.last_event_sequence;
        let application_event = matches!(
            request.input_kind,
            SessionInputKind::CampaignStart | SessionInputKind::PlayerActionResponse
        );
        let ooc_given = request.ooc_text.as_deref().is_some_and(|text| !text.is_empty());
        if application_event && (!request.user_text.is_empty() || ooc_given) {
            return Err(failure(rejected("Application response requests do not contain player speech")));
        }
        if request.starting_level_choice.is_some() && request.input_kind != SessionInputKind::CampaignStart {
            return Err(failure(rejected("Starting level choices belong to the campaign start")));
        }
        if request.input_kind == SessionInputKind::PlayerActionResponse {
            let Some(action_id) = request.player_action_id.clone().filter(|id| !id.is_empty()) else {
                return Err(failure(rejected("A response request needs its saved player action")));
            };
            let basis = owner
                .player_action_response_basis(&request.session_id, &action_id, request.automatic_response)
                .await
                .map_err(owner_failure)?;
            let turn_id = basis.get("turn_id").ok_or_else(|| failure(missing_key("turn_id")))?;
            if turn_id != &json!(request.turn_id) {
                return Err(failure(rejected("The saved player action belongs to another turn")));
            }
        } else if request.player_action_id.is_some() || request.automatic_response {
            return Err(failure(rejected("Player action response context requires its application event")));
        }
        let pressed_action = request.input_kind == SessionInputKind::PlayerActionResponse;
        if request.redirect_interruption_id.is_none()
            && (!application_event || pressed_action)
            && request.campaign_ending_choice.is_none()
        {
            // New input never leaves an interrupted turn behind it (architecture contract 8.3).
            if let Some((interruption, redirectable)) =
                owner.unresolved_session_interruption(&context).await.map_err(owner_failure)?
            {
                if pressed_action {
                    // The action is already saved, so there is nothing left to ask the player: its
                    // response goes on from the unfinished turn, when it is the action's own.
                    if interruption.turn_id == request.turn_id {
                        request.redirect_interruption_id = Some(interruption.interruption_id);
                    }
                } else if !redirectable && !request.discard_interruption {
                    return Err(failure(rejected("Retry or resolve the interrupted turn first")));
                } else {
                    request.redirect_interruption_id = Some(interruption.interruption_id);
                }
            }
        }
        let mut content = self.dm_input_content(&request, application_event, initial_high_water).await?;
        let mut redirection = None;
        if let Some(interruption_id) = request.redirect_interruption_id.clone() {
            if application_event && !pressed_action {
                return Err(failure(rejected("Only player input can redirect stopped narration")));
            }
            let interrupted =
                owner.narration_interruption(&campaign_id, &interruption_id).await.map_err(owner_failure)?;
            let previous_input = resolve_interruption_basis(&context, &interrupted).map_err(failure)?;
            if let Some(start) = previous_input.content().get("canonical_start_sequence") {
                content.insert("canonical_start_sequence".into(), start.clone());
            }
            content.insert("redirect_interruption_id".into(), json!(interruption_id));
            content.insert("redirected_from_message_id".into(), json!(previous_input.message_id()));
            if pressed_action || request.discard_interruption {
                content.insert("discarded_interruption".into(), json!(true));
            }
            let redirected = owner
                .redirect_narration(&request.session_id, &request.message_id, &content, &interruption_id)
                .await
                .map_err(owner_failure)?;
            redirection = Some(redirected);
        } else {
            let kind =
                if application_event { SessionMessageKind::Evidence } else { SessionMessageKind::User };
            owner
                .append_agent_message(&request.session_id, &request.message_id, kind, &content)
                .await
                .map_err(failure)?;
        }
        let session = context.session.clone();
        // The chat as it was when this reply took the campaign's work, and what was saved since.
        let history = owner.session_context_since(context).await.map_err(failure)?;
        let mut provider_input =
            SessionProviderInput::new(session, history, Vec::new(), Arc::new(ProviderControl::new()));
        provider_input.basis_message_id = Some(request.message_id.clone());
        // Leaving a failed turn behind the message also ends a GM-controlled actor's turn there. A
        // pressed action leaves the fight where the action put it: after End turn, the turn now
        // belongs to an actor the GM has yet to play.
        provider_input.leave_gm_actor_turn =
            redirection.is_some() && request.discard_interruption && !pressed_action;
        // The response to a pressed action answers that action, not the unfinished turn's last one.
        let last_action_id = redirection
            .as_ref()
            .filter(|_| !pressed_action)
            .and_then(|redirected| redirected.last_action_id.clone());
        if let Some(action_id) = &last_action_id {
            provider_input.recovery_kind = Some("post_mechanics_narration".into());
            let receipt = owner.saved_action_receipt(&campaign_id, action_id).await.map_err(owner_failure)?;
            provider_input.retry_action_receipt = Some(receipt);
        }
        self.install_callbacks(&mut provider_input, &campaign_id, request.ids());
        self.run_dm_provider(&request, provider, provider_input, initial_high_water, redirection.as_ref())
            .await
    }

    /// The provider input's catalog supplier, knowledge searcher, reference reader and
    /// narrative writer, over the stateless MCP client.
    pub(super) fn install_callbacks(
        &self,
        input: &mut SessionProviderInput,
        campaign_id: &str,
        ids: AttemptIds<'_>,
    ) {
        let (owner, campaign, session) =
            (Arc::clone(&self.owner), campaign_id.to_owned(), ids.session_id.to_owned());
        input.catalog_supplier = Some(Arc::new(move |catalog_request_id: String| {
            let (owner, campaign, session) = (Arc::clone(&owner), campaign.clone(), session.clone());
            Box::pin(async move {
                stateless_mcp::listing::list_tools_with_discovery(
                    owner.as_ref(),
                    &campaign,
                    "provider_inference",
                    &catalog_request_id,
                    Some(&session),
                    false,
                )
                .await
            })
        }));
        let (owner, campaign, session) =
            (Arc::clone(&self.owner), campaign_id.to_owned(), ids.session_id.to_owned());
        input.knowledge_searcher =
            Some(Arc::new(move |query: String, sources: Option<Vec<String>>, limit, offset| {
                let (owner, campaign, session) = (Arc::clone(&owner), campaign.clone(), session.clone());
                Box::pin(async move {
                    stateless_mcp::campaign_file::search_knowledge(
                        owner.as_ref(),
                        &campaign,
                        &query,
                        sources.as_deref(),
                        limit,
                        offset,
                        Some(&session),
                    )
                    .await
                    .map_err(AuthorityFailure::into_coded)
                })
            }));
        let (owner, campaign, session) =
            (Arc::clone(&self.owner), campaign_id.to_owned(), ids.session_id.to_owned());
        input.reference_reader = Some(Arc::new(move |source: String, path: String| {
            let (owner, campaign, session) = (Arc::clone(&owner), campaign.clone(), session.clone());
            Box::pin(async move {
                stateless_mcp::campaign_file::read_reference(
                    owner.as_ref(),
                    &campaign,
                    &source,
                    &path,
                    Some(&session),
                )
                .await
                .map_err(AuthorityFailure::into_coded)
            })
        }));
        let (owner, campaign, session) =
            (Arc::clone(&self.owner), campaign_id.to_owned(), ids.session_id.to_owned());
        let (basis, turn_id) = (ids.basis_message_id.to_owned(), ids.turn_id.to_owned());
        input.narrative_writer = Some(Arc::new(move |parameters: JsonMap| {
            let (owner, campaign, session) = (Arc::clone(&owner), campaign.clone(), session.clone());
            let (basis, turn_id) = (basis.clone(), turn_id.clone());
            Box::pin(async move {
                stateless_mcp::campaign_file::commit_campaign_file(
                    owner.as_ref(),
                    &campaign,
                    &session,
                    &basis,
                    &parameters,
                    Some(&turn_id),
                )
                .await
            })
        }));
    }

    /// What is saved of the exact ordinary player input or application response request.
    async fn dm_input_content(
        &self,
        request: &SessionRunRequest,
        application_event: bool,
        initial_high_water: i64,
    ) -> Result<JsonMap, SessionFailure> {
        let owner = self.owner.as_ref();
        let kind = request.input_kind.as_str();
        let mut content = JsonMap::new();
        if application_event {
            content.insert("kind".into(), json!(kind));
            content.insert("event".into(), json!(kind));
            if request.input_kind == SessionInputKind::PlayerActionResponse {
                let session = owner.session_record(&request.session_id).await.map_err(failure)?;
                let campaign_id = session.campaign_id().unwrap_or_default();
                let records = owner.player_action_context(campaign_id).await.map_err(failure)?;
                let mut ids = Vec::new();
                for record in records {
                    ids.push(
                        record.get("action_id").cloned().ok_or_else(|| failure(missing_key("action_id")))?,
                    );
                }
                content.insert("player_action_id".into(), json!(request.player_action_id));
                content.insert("player_action_ids".into(), Json::Array(ids));
                content.insert("automatic_response".into(), json!(request.automatic_response));
            }
            if let Some(starting) = &request.starting_level_choice {
                content.insert("level_up_choice".into(), starting.choice.clone());
                content.insert("starting_level_text".into(), json!(starting.text));
            }
        } else {
            content.insert("text".into(), json!(request.user_text));
            if let Some(ooc) = &request.ooc_text {
                content.insert("ooc_text".into(), json!(ooc));
            }
            if let Some(choice) = &request.campaign_ending_choice {
                content.insert("campaign_ending_choice".into(), Json::Object(choice.clone()));
            }
            if let Some(choice) = &request.level_up_choice {
                content.insert("level_up_choice".into(), Json::Object(choice.clone()));
            }
        }
        for (key, value) in [
            ("canonical_start_sequence", json!(initial_high_water)),
            ("input_id", json!(request.attempt_id)),
            ("attempt_id", json!(request.attempt_id)),
            ("turn_id", json!(request.turn_id)),
            ("input_kind", json!(kind)),
        ] {
            content.insert(key.into(), value);
        }
        Ok(content)
    }

    /// The campaign's canonical events after `initial_high_water`.
    pub(super) async fn canonical_since(
        &self,
        campaign_id: &str,
        initial_high_water: i64,
    ) -> Result<Vec<CanonicalEvent>, SessionFailure> {
        Ok(self.owner.canonical_replay(campaign_id, initial_high_water).await.map_err(failure)?.canonical)
    }

    async fn run_dm_provider(
        &self,
        request: &SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
        provider_input: SessionProviderInput,
        initial_high_water: i64,
        redirection: Option<&NarrationInterruption>,
    ) -> Result<SessionRunResult, SessionFailure> {
        // `assert campaign_id is not None`: a bare `AssertionError`, an internal fault.
        let Some(campaign_id) = provider_input.session.campaign_id().map(str::to_owned) else {
            return Err(failure(CodedError::new("internal_error", "").with_error_type("AssertionError")));
        };
        let active = Arc::new(ActiveRun {
            campaign_id,
            attempt_id: request.attempt_id.clone(),
            control: Arc::clone(&provider_input.control),
            basis_message_id: Some(request.message_id.clone()),
            provisional: Mutex::default(),
        });
        {
            let mut state = self.state();
            if state.stop_requested.contains(&request.session_id) {
                return Err(failure(rejected("Agent session was stopped before provider admission")));
            }
            state.active.insert(request.session_id.clone(), Arc::clone(&active));
            state.pending.remove(&request.session_id);
        }
        let mut narration_started = false;
        let mut receipts = Vec::new();
        let outcome = self
            .provider_attempt(
                request,
                provider,
                provider_input,
                initial_high_water,
                redirection,
                &active,
                &mut narration_started,
                &mut receipts,
            )
            .await;
        let outcome = match outcome {
            Ok(result) => Ok(result),
            Err(error) => {
                self.unwind(request, error, &active, narration_started, initial_high_water, receipts).await
            }
        };
        // `finally`: the provider's events ended with its run.
        if narration_started {
            if let Some(finished) = &self.hooks.on_narration_finished {
                finished(&active.campaign_id, &active.attempt_id);
            }
        }
        self.state().active.remove(&request.session_id);
        outcome
    }

    /// The attempt, the provider's events, and the completion.
    #[expect(
        clippy::too_many_arguments,
        reason = "takes each input separately; not yet grouped into a parameter struct"
    )]
    async fn provider_attempt(
        &self,
        request: &SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
        provider_input: SessionProviderInput,
        initial_high_water: i64,
        redirection: Option<&NarrationInterruption>,
        active: &ActiveRun,
        narration_started: &mut bool,
        receipts: &mut Vec<MechanicsExecutionReceipt>,
    ) -> Result<SessionRunResult, SessionFailure> {
        let owner = self.owner.as_ref();
        let control = Arc::clone(&active.control);
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            // `ProviderControl.cancel`: its progress update cannot fail on a live run.
            let _ = control.cancel();
        });
        let last_action_id = match redirection {
            Some(redirected) if request.player_action_id.is_none() => redirected.last_action_id.clone(),
            _ => request.player_action_id.clone(),
        };
        owner
            .start_narration_attempt(NarrationAttemptStart {
                campaign_id: active.campaign_id.clone(),
                attempt_id: active.attempt_id.clone(),
                turn_id: request.turn_id.clone(),
                cancel: Arc::clone(&cancel),
                last_action_id,
                interruption_id: request.redirect_interruption_id.clone(),
            })
            .await
            .map_err(owner_failure)?;
        *narration_started = true;
        if let Some(started) = &self.hooks.on_narration_started {
            started(&active.campaign_id, &active.attempt_id, Arc::clone(&cancel)).map_err(failure)?;
        }
        let stopped_before_provider = self.state().stop_requested.contains(&request.session_id);
        if stopped_before_provider || active.control.cancelled() {
            return Err(failure(rejected("Agent session was stopped before provider admission")));
        }
        active.control.admit(|| ()).map_err(failure)?;
        let fields = provider_input.session.fields();
        let mut events = DmEvents {
            run: self,
            request,
            active,
            provider_id: fields.provider_id.clone(),
            model_id: fields.model_id.clone(),
            initial_high_water,
            source_order: 0,
            outcome: Outcome::default(),
        };
        let chat = Arc::clone(&provider_input.history);
        let ran = provider.run(provider_input, &mut events).await;
        let outcome = std::mem::take(&mut events.outcome);
        receipts.extend(outcome.receipts);
        if let Some(early) = outcome.early {
            // The provider was stopped at the choice: its own error is that stop.
            receipts.clear();
            return Ok(early);
        }
        ran.map_err(|error| error.error)?;
        if active.control.cancelled() {
            return Err(failure(rejected("Agent session provider work was cancelled")));
        }
        owner
            .complete_narration_attempt(&active.campaign_id, &active.attempt_id)
            .await
            .map_err(ending_failure)?;
        self.record_gm_turn_activity(request.ids(), request.input_kind == SessionInputKind::CampaignStart)
            .await?;
        let canonical = self.canonical_since(&active.campaign_id, initial_high_water).await?;
        owner
            .append_session_canonical_references(&request.session_id, &canonical)
            .await
            .map_err(owner_failure)?;
        Ok(SessionRunResult {
            canonical,
            receipts: std::mem::take(receipts),
            interruption: None,
            chat: Some(chat),
        })
    }

    /// A failed or cancelled attempt: interrupt it, record its terminal and committed results,
    /// then answer a cancelled run or return the failure.
    async fn unwind(
        &self,
        request: &SessionRunRequest,
        error: SessionFailure,
        active: &ActiveRun,
        narration_started: bool,
        initial_high_water: i64,
        receipts: Vec<MechanicsExecutionReceipt>,
    ) -> Result<SessionRunResult, SessionFailure> {
        let error = match error {
            SessionFailure::Turn(TurnFailure::Provider(provider_error))
                if request.input_kind == SessionInputKind::User =>
            {
                SessionFailure::Turn(TurnFailure::Provider(
                    provider_error.with_accepted_message_id(&request.message_id),
                ))
            }
            other => other,
        };
        let error = told_for(error, request.input_kind == SessionInputKind::CampaignStart);
        if !narration_started {
            return Err(error);
        }
        let was_cancelled = active.control.cancelled();
        let interruption = match self.owner.interrupt_narration(&active.campaign_id, &active.attempt_id).await
        {
            Ok(interruption) => interruption,
            Err(owner_error) => {
                let owner_error = owner_error.into_coded();
                if was_cancelled && owner_closed(&owner_error) {
                    return Err(cancelled_during_shutdown());
                }
                return Err(failure(owner_error));
            }
        };
        self.state().last_interruption.insert(request.session_id.clone(), interruption.clone());
        let category = failure_category(&error, was_cancelled);
        let detail = if was_cancelled { None } else { terminal_detail(&error) };
        self.record_interrupted_terminal(&request.session_id, &interruption, &category, detail, Some(active))
            .await?;
        // Committed results belong in chat history even when only narration failed.
        let canonical = match self.canonical_since(&active.campaign_id, initial_high_water).await {
            Ok(canonical) => canonical,
            Err(SessionFailure::Turn(TurnFailure::Coded(owner_error)))
                if was_cancelled && owner_closed(&owner_error) =>
            {
                return Err(cancelled_during_shutdown());
            }
            Err(other) => return Err(other),
        };
        if let Err(owner_error) =
            self.owner.append_session_canonical_references(&request.session_id, &canonical).await
        {
            let owner_error = owner_error.into_coded();
            if was_cancelled && owner_closed(&owner_error) {
                return Err(cancelled_during_shutdown());
            }
            return Err(failure(owner_error));
        }
        if was_cancelled {
            return Ok(SessionRunResult {
                canonical,
                receipts,
                interruption: Some(interruption),
                chat: None,
            });
        }
        Err(error)
    }

    /// The recoverable terminal, saved once whichever of Stop and the run's unwind comes first.
    pub(super) async fn record_interrupted_terminal(
        &self,
        session_id: &str,
        interruption: &NarrationInterruption,
        category: &str,
        detail: Option<(&str, Json)>,
        active: Option<&ActiveRun>,
    ) -> Result<(), SessionFailure> {
        let owner = self.owner.as_ref();
        owner
            .finish_private_provider_attempt(session_id, &interruption.failed_attempt_id, false)
            .await
            .map_err(owner_failure)?;
        let context = owner.session_context(session_id).await.map_err(failure)?;
        let basis = context
            .messages
            .iter()
            .find(|message| {
                content_is(message, "attempt_id", &interruption.failed_attempt_id)
                    && matches!(message.kind(), SessionMessageKind::User | SessionMessageKind::Evidence)
                    && !content_is(message, "kind", "session_attempt_terminal")
            })
            .cloned()
            .ok_or_else(|| failure(rejected("Interrupted session input identity is unavailable")))?;
        let terminal_id = format!("terminal-{}", interruption.failed_attempt_id);
        if context.messages.iter().any(|message| message.message_id() == terminal_id) {
            return Ok(());
        }
        let recovery = recovery_kind(&context, &basis, interruption);
        let status = if category == "user_cancelled" { "stopped" } else { "failed" };
        let timing = self.finish_activity(session_id, &interruption.failed_attempt_id, status, active)?;
        let input_id =
            basis.content().get("input_id").cloned().unwrap_or_else(|| json!(interruption.failed_attempt_id));
        let mut content = object(vec![
            ("kind", json!("session_attempt_terminal")),
            ("input_id", input_id),
            ("attempt_id", json!(interruption.failed_attempt_id)),
            ("message_id", json!(basis.message_id())),
            ("turn_id", json!(interruption.turn_id)),
            ("status", json!("interrupted")),
            ("failure_category", json!(category)),
            ("activity_timing", Json::Object(timing)),
            ("recovery_kind", json!(recovery)),
            ("committed_action_id", json!(interruption.last_action_id)),
            ("retryable", json!(interruption.retryable)),
        ]);
        if let Some((name, value)) = detail {
            content.insert(name.into(), value);
        }
        owner
            .append_agent_message(session_id, &terminal_id, SessionMessageKind::Evidence, &content)
            .await
            .map_err(failure)?;
        Ok(())
    }

    /// The timing frozen once.
    pub(super) fn finish_activity(
        &self,
        session_id: &str,
        attempt_id: &str,
        status: &str,
        active: Option<&ActiveRun>,
    ) -> Result<JsonMap, SessionFailure> {
        let registered;
        let active = match active {
            Some(active) => Some(active),
            None => {
                registered = self.active(session_id);
                registered.as_deref()
            }
        };
        match active {
            Some(active) if active.attempt_id == attempt_id => {
                active.control.progress.finish(status).map_err(failure)
            }
            _ => Ok(JsonMap::new()),
        }
    }

    /// One spoiler-safe card for a completed GM turn.
    pub(super) async fn record_gm_turn_activity(
        &self,
        ids: AttemptIds<'_>,
        opening: bool,
    ) -> Result<(), SessionFailure> {
        let owner = self.owner.as_ref();
        owner
            .finish_private_provider_attempt(ids.session_id, ids.attempt_id, true)
            .await
            .map_err(owner_failure)?;
        let session = owner.session_record(ids.session_id).await.map_err(failure)?;
        if session.role() != WriterRole::Dm {
            return Ok(());
        }
        let timing = self.finish_activity(ids.session_id, ids.attempt_id, "completed", None)?;
        let content = object(vec![
            ("kind", json!("gm_turn_activity")),
            ("activity", json!(if opening { "campaign_opened" } else { "turn_completed" })),
            ("activity_timing", Json::Object(timing)),
            ("attempt_id", json!(ids.attempt_id)),
            ("basis_message_id", json!(ids.basis_message_id)),
            ("turn_id", json!(ids.turn_id)),
        ]);
        let message_id = format!("gm-activity-{}", ids.attempt_id);
        owner
            .append_agent_message(ids.session_id, &message_id, SessionMessageKind::Evidence, &content)
            .await
            .map_err(failure)?;
        Ok(())
    }

    /// Execution-time correlation beside canonical mechanics.
    pub(super) async fn record_mechanics_activity(
        &self,
        ids: AttemptIds<'_>,
        source_order: i64,
        action_id: &str,
    ) -> Result<(), SessionFailure> {
        let activity = object(vec![
            ("attempt_id", json!(ids.attempt_id)),
            ("basis_message_id", json!(ids.basis_message_id)),
            ("source_order", json!(source_order)),
        ]);
        let content = object(vec![
            ("kind", json!("mechanics_activity")),
            ("action_id", json!(action_id)),
            ("activity", Json::Object(activity)),
        ]);
        let message_id = format!("mechanics-activity-{}-{action_id}", ids.attempt_id);
        self.owner
            .append_agent_message(ids.session_id, &message_id, SessionMessageKind::Evidence, &content)
            .await
            .map_err(failure)?;
        Ok(())
    }
}
