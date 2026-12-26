//! Retry (T6a): `retry` runs the owner's `manual_retry` with the loop's narrator
//! ([`LoopRetry`], its event sink [`RetryEvents`]); a failed Retry records its own terminal.

use super::*;
use sylvia_domain::session::LabelledEntryContent;

/// What `retry`'s failure path reads of the attempt it got to.
#[derive(Default)]
struct RetryProgress {
    campaign_id: Option<String>,
    basis: Option<SessionMessage>,
    initial_high_water: i64,
    narration_started: bool,
}

/// The one persisted terminal phase, if exactly one terminal names the attempt.
fn terminal_recovery_kind(context: &SessionContext, failed_attempt_id: &str) -> Option<String> {
    let terminals: Vec<&SessionMessage> = context
        .messages
        .iter()
        .filter(|message| {
            message.kind() == SessionMessageKind::Evidence
                && content_is(message, "kind", "session_attempt_terminal")
                && content_is(message, "attempt_id", failed_attempt_id)
        })
        .collect();
    if terminals.len() != 1 {
        return None;
    }
    terminals[0]
        .content()
        .get("recovery_kind")
        .and_then(Json::as_str)
        .filter(|kind| !kind.is_empty())
        .map(str::to_owned)
}

/// `retry`'s `run_retry` and `observe_retry_failure`: the narrator the owner's `manual_retry`
/// runs. A narration-only Retry goes to `for_retry`'s narrator; one that still needs tools runs
/// the tool-capable provider from the basis.
struct LoopRetry<'a> {
    run: &'a CampaignSessionLoop,
    session_id: &'a str,
    campaign_id: &'a str,
    retry_id: &'a str,
    context: &'a SessionContext,
    basis: &'a SessionMessage,
    provider_factory: Option<ProviderFactory>,
    narrator: Arc<dyn RetryNarrator>,
    control: Arc<ProviderControl>,
    /// `retry_failure_cancelled`: whether cancellation caused the narrator's failure.
    failure_cancelled: &'a Mutex<Option<bool>>,
}

impl crate::owner_port::LoopRetryNarration for LoopRetry<'_> {
    fn narrate<'a>(
        &'a mut self,
        input: RetryNarrationInput,
        stream: &'a mut dyn NarrationStream,
    ) -> BoxFuture<'a, Result<(), SessionFailure>> {
        Box::pin(async move {
            let outcome = self.run_retry(input, stream).await;
            if outcome.is_err() {
                *self.failure_cancelled.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(self.control.cancelled());
            }
            outcome
        })
    }
}

impl LoopRetry<'_> {
    async fn run_retry(
        &self,
        input: RetryNarrationInput,
        stream: &mut dyn NarrationStream,
    ) -> Result<(), SessionFailure> {
        let owner = self.run.owner.as_ref();
        let basis = self.basis;
        if basis.kind() == SessionMessageKind::Evidence && content_is(basis, "kind", "player_action_response")
        {
            let content = object(vec![
                ("kind", json!("player_action_response_retry")),
                ("basis_message_id", json!(basis.message_id())),
                ("attempt_id", json!(self.retry_id)),
            ]);
            owner
                .append_agent_message(
                    self.session_id,
                    &format!("player-response-retry-{}", self.retry_id),
                    SessionMessageKind::Evidence,
                    &content,
                )
                .await
                .map_err(failure)?;
        }
        let recovery_kind = terminal_recovery_kind(self.context, &input.failed_attempt_id);
        let checkpoint = recovery_kind.as_deref() == Some("campaign_file_checkpoint");
        let uncommitted = input.action_receipt.is_none() && basis.kind() == SessionMessageKind::User;
        let post_mechanics =
            recovery_kind.as_deref() == Some("post_mechanics_narration") && input.action_receipt.is_some();
        if !uncommitted && !checkpoint && !post_mechanics {
            return self.narrator.narrate(input, stream).await;
        }
        let Some(factory) = self.provider_factory.clone() else {
            if checkpoint {
                return Err(failure(rejected(
                    "Campaign File checkpoint Retry requires the tool-capable provider",
                )));
            }
            return self.narrator.narrate(input, stream).await;
        };
        let messages = &self.context.messages;
        let retry_messages: Vec<SessionMessage> = if checkpoint {
            messages.clone()
        } else {
            // `context.messages.index(basis_message)`: the first equal message.
            let index = messages.iter().position(|message| message == basis).ok_or_else(|| {
                failure(
                    CodedError::new("internal_error", "SessionMessage is not in list")
                        .with_error_type("ValueError"),
                )
            })?;
            let mut kept: Vec<SessionMessage> = messages[..=index].to_vec();
            kept.extend(
                messages[index + 1..]
                    .iter()
                    .filter(|message| {
                        // What was changed outside play since the failed turn (a repair) stays: the
                        // retried reply follows from it.
                        message.kind() == SessionMessageKind::Evidence
                            && (content_is(message, "kind", "gm_system_contract")
                                || LabelledEntryContent::read(message).is_some()
                                || (matches!(
                                    message.content().get("kind").and_then(Json::as_str),
                                    Some("provider_tool_calls" | "provider_tool_results")
                                ) && content_is(message, "basis_message_id", basis.message_id())))
                    })
                    .cloned(),
            );
            kept
        };
        let retry_context =
            SessionContext { session: self.context.session.clone(), messages: retry_messages };
        let mut provider_input = SessionProviderInput::new(
            self.context.session.clone(),
            retry_context,
            Vec::new(),
            Arc::clone(&self.control),
        );
        provider_input.basis_message_id = Some(basis.message_id().to_owned());
        provider_input.recovery_kind = recovery_kind;
        provider_input.retry_action_receipt = input.action_receipt.clone();
        provider_input.whole_session = Some(Arc::new(self.context.clone()));
        let ids = AttemptIds {
            session_id: self.session_id,
            attempt_id: self.retry_id,
            basis_message_id: basis.message_id(),
            turn_id: &input.turn_id,
        };
        self.run.install_callbacks(&mut provider_input, self.campaign_id, ids);
        let provider = factory(&input.turn_id);
        self.control.admit(|| ()).map_err(failure)?;
        let fields = provider_input.session.fields();
        let mut events = RetryEvents {
            run: self.run,
            ids,
            campaign_id: self.campaign_id,
            control: &self.control,
            stream,
            provider_id: fields.provider_id.clone(),
            model_id: fields.model_id.clone(),
            source_order: 0,
            ended: false,
        };
        let ran = provider.run(provider_input, &mut events).await;
        if events.ended {
            // An awaited choice ends the Retry: the provider was stopped there.
            return Ok(());
        }
        ran.map_err(|error| error.error)
    }
}

/// `run_retry`'s provider event loop: prose goes to the Retry's stream, mechanics and evidence
/// to the owner, as the DM run takes them.
struct RetryEvents<'a> {
    run: &'a CampaignSessionLoop,
    ids: AttemptIds<'a>,
    campaign_id: &'a str,
    control: &'a ProviderControl,
    stream: &'a mut dyn NarrationStream,
    provider_id: String,
    model_id: String,
    source_order: i64,
    /// A mechanic awaiting a choice ended the Retry with its prompt.
    ended: bool,
}

impl RetryEvents<'_> {
    async fn handle(&mut self, event: ProviderEvent, source_order: i64) -> Result<(), SessionFailure> {
        let owner = self.run.owner.as_ref();
        let ids = self.ids;
        self.control.progress.observe();
        if self.control.cancelled() {
            return Err(failure(rejected("Agent session provider work was cancelled")));
        }
        match event {
            ProviderEvent::PrivateReasoning { text, response_id } => {
                self.private_record(text, response_id, "thinking", source_order).await
            }
            ProviderEvent::PrivateContinuation { text, response_id } => {
                self.private_record(text, Some(response_id), "continuation", source_order).await
            }
            ProviderEvent::SafeThink { text } => {
                self.stream.emit(ProseChannel::SafeThink, &text, None).await.map_err(failure)
            }
            ProviderEvent::Talk { text, response_blocks, .. } => {
                self.stream.emit(ProseChannel::Talk, &text, response_blocks).await.map_err(failure)
            }
            ProviderEvent::Action { command, feedback } => {
                owner.flush_narration(self.campaign_id, ids.attempt_id).await.map_err(owner_failure)?;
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
                    // A Retry can succeed by presenting an uncommitted player choice.
                    ActionExecution::AwaitingChoice(receipt) => {
                        self.stream
                            .emit(ProseChannel::Talk, &receipt.choice.prompt, None)
                            .await
                            .map_err(failure)?;
                        self.ended = true;
                        Ok(())
                    }
                    ActionExecution::Receipt(receipt) => {
                        owner
                            .bind_narration_action(self.campaign_id, ids.attempt_id, &receipt.action_id)
                            .await
                            .map_err(owner_failure)?;
                        self.run.record_mechanics_activity(ids, source_order, &receipt.action_id).await
                    }
                }
            }
            ProviderEvent::Evidence { message_id, payload } => {
                let mut content = payload;
                let activity = object(vec![
                    ("attempt_id", json!(ids.attempt_id)),
                    ("basis_message_id", json!(ids.basis_message_id)),
                    ("source_order", json!(source_order)),
                ]);
                content.insert("activity".into(), Json::Object(activity));
                owner
                    .append_agent_message(ids.session_id, &message_id, SessionMessageKind::Evidence, &content)
                    .await
                    .map_err(failure)?;
                Ok(())
            }
            // A Retry is released whole, so it is never sent a beat.
            ProviderEvent::ProseComplete | ProviderEvent::Present => {
                Err(failure(type_error("Unknown provider event")))
            }
        }
    }

    async fn private_record(
        &mut self,
        text: String,
        response_id: Option<String>,
        kind: &str,
        source_order: i64,
    ) -> Result<(), SessionFailure> {
        if text.is_empty() {
            return Ok(());
        }
        let ids = self.ids;
        let record = ProviderPrivateRecord {
            session_id: ids.session_id.to_owned(),
            attempt_id: ids.attempt_id.to_owned(),
            response_id: response_id.filter(|id| !id.is_empty()).unwrap_or_else(|| ids.attempt_id.to_owned()),
            turn_id: ids.turn_id.to_owned(),
            basis_message_id: ids.basis_message_id.to_owned(),
            source_order,
            provider_id: self.provider_id.clone(),
            model_id: self.model_id.clone(),
            kind: kind.to_owned(),
            payload: text,
        };
        self.run.owner.append_private_provider_record(&record).await.map_err(owner_failure)
    }
}

impl SessionEvents for RetryEvents<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>> {
        Box::pin(async move {
            let source_order = self.source_order;
            self.source_order += 1;
            match self.handle(event, source_order).await {
                Ok(()) if self.ended => Err(SessionProviderError {
                    error: failure(rejected("The Retry ended at a choice")),
                    loop_reason: None,
                }),
                Ok(()) => Ok(()),
                Err(error) => Err(SessionProviderError { error, loop_reason: None }),
            }
        })
    }
}

impl CampaignSessionLoop {
    /// One manual Retry of an interrupted turn, through the owner's `manual_retry`.
    pub async fn retry(
        &self,
        session_id: &str,
        request: RetryRequest,
    ) -> Result<ManualRetryResult, SessionFailure> {
        self.reserve_session(session_id).await?;
        let retry_id = request.retry_id.clone();
        let active_control = request.control.clone().unwrap_or_else(|| Arc::new(ProviderControl::new()));
        let failure_cancelled: Mutex<Option<bool>> = Mutex::new(None);
        let mut progress = RetryProgress::default();
        let outcome = self
            .retry_with_session_work(session_id, &request, &active_control, &failure_cancelled, &mut progress)
            .await;
        let outcome = match outcome {
            Ok(result) => Ok(result),
            Err(error) => {
                let cancelled = *failure_cancelled.lock().unwrap_or_else(PoisonError::into_inner);
                Err(self
                    .retry_failed(session_id, &retry_id, error, cancelled, &active_control, &progress)
                    .await)
            }
        };
        // `finally`.
        if progress.narration_started {
            if let (Some(finished), Some(campaign_id)) =
                (&self.hooks.on_narration_finished, &progress.campaign_id)
            {
                finished(campaign_id, &retry_id);
            }
        }
        {
            let mut state = self.state();
            state.active.remove(session_id);
            state.pending.remove(session_id);
            state.stop_requested.remove(session_id);
        }
        outcome
    }

    /// `retry`'s `with self._owner.agent_session_work(session_id) as context:` body.
    async fn retry_with_session_work(
        &self,
        session_id: &str,
        request: &RetryRequest,
        active_control: &Arc<ProviderControl>,
        failure_cancelled: &Mutex<Option<bool>>,
        progress: &mut RetryProgress,
    ) -> Result<ManualRetryResult, SessionFailure> {
        let owner = self.owner.as_ref();
        let retry_id = request.retry_id.as_str();
        let held = owner.agent_session_work(session_id).await.map_err(owner_failure)?;
        let context = held.context.clone();
        let interruption_id = match &request.interruption_id {
            Some(id) => id.clone(),
            None => match self.state().last_interruption.get(session_id) {
                Some(interruption) => interruption.interruption_id.clone(),
                None => return Err(failure(rejected("Agent session has no retryable interruption"))),
            },
        };
        let Some(campaign_id) = context.session.campaign_id().map(str::to_owned) else {
            return Err(failure(rejected("DM sessions require campaign authority")));
        };
        progress.campaign_id = Some(campaign_id.clone());
        progress.initial_high_water =
            owner.campaign_head(&campaign_id).await.map_err(failure)?.last_event_sequence;
        let interruption =
            owner.narration_interruption(&campaign_id, &interruption_id).await.map_err(owner_failure)?;
        let basis = resolve_interruption_basis(&context, &interruption).map_err(failure)?;
        progress.basis = Some(basis.clone());
        let active = Arc::new(ActiveRun {
            campaign_id: campaign_id.clone(),
            attempt_id: retry_id.to_owned(),
            control: Arc::clone(active_control),
            basis_message_id: Some(basis.message_id().to_owned()),
            provisional: Mutex::default(),
        });
        let narration_started = Mutex::new(false);
        let admit = {
            let (active, cancel, campaign) =
                (Arc::clone(&active), Arc::clone(&request.cancel), campaign_id.clone());
            let narration_started = &narration_started;
            let session = session_id.to_owned();
            let retry = retry_id.to_owned();
            Box::new(move || -> BoxFuture<'_, Result<(), SessionFailure>> {
                Box::pin(async move {
                    // `admit_attempt()`.
                    let stopped = {
                        let mut state = self.state();
                        if state.stop_requested.contains(&session) {
                            true
                        } else {
                            state.active.insert(session.clone(), Arc::clone(&active));
                            state.pending.remove(&session);
                            if let Some(started) = &self.hooks.on_narration_started {
                                started(&campaign, &retry, Arc::clone(&cancel)).map_err(failure)?;
                            }
                            *narration_started.lock().unwrap_or_else(PoisonError::into_inner) = true;
                            false
                        }
                    };
                    if stopped {
                        let interruption =
                            self.owner.interrupt_narration(&campaign, &retry).await.map_err(owner_failure)?;
                        self.state().last_interruption.insert(session.clone(), interruption);
                        return Err(failure(rejected(
                            "Agent session was stopped before Retry provider admission",
                        )));
                    }
                    Ok(())
                })
            }) as crate::owner_port::AttemptStarted<'_>
        };
        let narrator = Box::new(LoopRetry {
            run: self,
            session_id,
            campaign_id: &campaign_id,
            retry_id,
            context: &context,
            basis: &basis,
            provider_factory: request.provider_factory.clone(),
            narrator: Arc::clone(&request.narrator),
            control: Arc::clone(active_control),
            failure_cancelled,
        });
        let call = ManualRetryCall {
            campaign_id: campaign_id.clone(),
            interruption_id: interruption_id.clone(),
            retry_id: retry_id.to_owned(),
            cancel: Arc::clone(&request.cancel),
        };
        let outcome = owner.manual_retry(call, admit, narrator).await;
        progress.narration_started = *narration_started.lock().unwrap_or_else(PoisonError::into_inner);
        let result = match outcome {
            Ok(result) => result,
            Err(RetryRefusal::Owner(error)) => return Err(owner_failure(error)),
            Err(RetryRefusal::Narrator(error)) => return Err(error),
        };
        if !result.replayed {
            let ids = AttemptIds {
                session_id,
                attempt_id: retry_id,
                basis_message_id: basis.message_id(),
                turn_id: &interruption.turn_id,
            };
            self.record_gm_turn_activity(ids, content_is(&basis, "kind", "campaign_start")).await?;
        }
        // A Retry can commit a first mechanic as well as narration: keep the whole new interval.
        let canonical = if result.replayed {
            result.canonical.clone()
        } else {
            self.canonical_since(&campaign_id, progress.initial_high_water).await?
        };
        owner.append_session_canonical_references(session_id, &canonical).await.map_err(owner_failure)?;
        drop(held);
        Ok(result)
    }

    /// `retry`'s `except BaseException` branch: the failed Retry's terminal and its committed
    /// results, then the error raised again (or the error its own cleanup raised).
    async fn retry_failed(
        &self,
        session_id: &str,
        retry_id: &str,
        error: SessionFailure,
        failure_cancelled: Option<bool>,
        active_control: &ProviderControl,
        progress: &RetryProgress,
    ) -> SessionFailure {
        let owner = self.owner.as_ref();
        let opening =
            progress.basis.as_ref().is_some_and(|basis| content_is(basis, "kind", "campaign_start"));
        let error = told_for(error, opening);
        let stop_was_requested = self.state().stop_requested.contains(session_id);
        let was_cancelled = failure_cancelled.unwrap_or(stop_was_requested);
        let category = failure_category(&error, was_cancelled);
        let detail = if was_cancelled { None } else { terminal_detail(&error) };
        let terminal_status = if category == "user_cancelled" { "stopped" } else { "failed" };
        let mut timing = match self.finish_activity(session_id, retry_id, terminal_status, None) {
            Ok(timing) => timing,
            Err(error) => return error,
        };
        if timing.is_empty() {
            // Stop can win before this Retry is registered as the active run.
            timing = match active_control.progress.finish(terminal_status) {
                Ok(timing) => timing,
                Err(error) => return failure(error),
            };
        }
        let Some(campaign_id) = &progress.campaign_id else { return error };
        let _ = owner.finish_private_provider_attempt(session_id, retry_id, false).await;
        let interruption = match owner.retryable_interruption(campaign_id, retry_id).await {
            Ok(interruption) => interruption,
            Err(owner_error) => return owner_failure(owner_error),
        };
        let Some(interruption) = interruption else { return error };
        self.state().last_interruption.insert(session_id.to_owned(), interruption.clone());
        let terminal_id = format!("terminal-{retry_id}");
        if let Some(basis) = &progress.basis {
            let context = match owner.session_context(session_id).await {
                Ok(context) => context,
                Err(owner_error) => return failure(owner_error),
            };
            // A repeat of a failed Retry keeps the first run's terminal, as an interrupted turn does.
            if context.messages.iter().any(|message| message.message_id() == terminal_id) {
                return self.failure_results(session_id, campaign_id, progress, error).await;
            }
            let mut content = object(vec![
                ("kind", json!("session_attempt_terminal")),
                ("input_id", basis.content().get("input_id").cloned().unwrap_or(Json::Null)),
                ("attempt_id", json!(retry_id)),
                ("message_id", json!(basis.message_id())),
                ("turn_id", json!(interruption.turn_id)),
                ("status", json!("interrupted")),
                ("failure_category", json!(category)),
                ("activity_timing", Json::Object(timing)),
                ("recovery_kind", json!(recovery_kind(&context, basis, &interruption))),
                ("committed_action_id", json!(interruption.last_action_id)),
                ("retryable", json!(interruption.retryable)),
            ]);
            if let Some((name, value)) = detail {
                content.insert(name.into(), value);
            }
            if let Err(owner_error) = owner
                .append_agent_message(session_id, &terminal_id, SessionMessageKind::Evidence, &content)
                .await
            {
                return failure(owner_error);
            }
        }
        self.failure_results(session_id, campaign_id, progress, error).await
    }

    /// `retry_failed`'s committed results, then its error.
    async fn failure_results(
        &self,
        session_id: &str,
        campaign_id: &str,
        progress: &RetryProgress,
        error: SessionFailure,
    ) -> SessionFailure {
        let canonical = match self.canonical_since(campaign_id, progress.initial_high_water).await {
            Ok(canonical) => canonical,
            Err(owner_error) => return owner_error,
        };
        if let Err(owner_error) = self.owner.append_session_canonical_references(session_id, &canonical).await
        {
            return owner_failure(owner_error);
        }
        error
    }
}
