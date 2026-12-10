//! The Builder run (T5b): `run_builder` drives a Builder chat's provider with provisional
//! prose, private records and its terminal, through its event sink ([`BuilderEvents`]).

use super::*;

/// `_run_builder_with_session_work`'s event loop, as the Builder provider's event sink.
struct BuilderEvents<'a> {
    run: &'a CampaignSessionLoop,
    request: &'a SessionRunRequest,
    active: &'a ActiveRun,
    provider_id: String,
    model_id: String,
    source_order: i64,
    appended: Vec<SessionMessage>,
    provisional_response_id: Option<String>,
    native_requirements: HashMap<String, JsonMap>,
}

impl BuilderEvents<'_> {
    /// `flush_provisional()`: each completed provisional segment saved, a TALK with its
    /// response and native requirements.
    async fn flush_provisional(&mut self) -> Result<(), SessionFailure> {
        for (message_id, kind, mut content) in self.active.take_completed_provisional().map_err(failure)? {
            if kind == SessionMessageKind::Talk {
                if let Some(response_id) = self.provisional_response_id.clone().filter(|id| !id.is_empty()) {
                    content.insert("provider_response_id".into(), json!(response_id));
                    if let Some(requirement) = self.native_requirements.get(&response_id) {
                        content.insert("native_continuation".into(), Json::Object(requirement.clone()));
                    }
                }
            }
            let message = self
                .run
                .owner
                .append_agent_message(&self.request.session_id, &message_id, kind, &content)
                .await
                .map_err(failure)?;
            self.appended.push(message);
        }
        Ok(())
    }

    /// `record_terminal(status, reason_code=...)`.
    async fn record_terminal(&self, status: &str, reason_code: Option<&str>) -> Result<(), SessionFailure> {
        let (owner, request) = (self.run.owner.as_ref(), self.request);
        owner
            .finish_private_provider_attempt(&request.session_id, &request.attempt_id, status == "completed")
            .await
            .map_err(owner_failure)?;
        let timing_status = if status == "interrupted" { "failed" } else { status };
        let timing =
            self.run.finish_activity(&request.session_id, &request.attempt_id, timing_status, None)?;
        let mut content = object(vec![
            ("kind", json!("builder_attempt_terminal")),
            ("attempt_id", json!(request.attempt_id)),
            ("status", json!(status)),
            ("activity_timing", Json::Object(timing)),
        ]);
        if let Some(reason) = reason_code.filter(|reason| !reason.is_empty()) {
            content.insert("reason_code".into(), json!(reason));
        }
        let message_id = format!("builder-terminal-{}", request.attempt_id);
        owner
            .append_agent_message(&request.session_id, &message_id, SessionMessageKind::Evidence, &content)
            .await
            .map_err(failure)?;
        Ok(())
    }

    async fn handle(&mut self, event: ProviderEvent, source_order: i64) -> Result<(), SessionFailure> {
        let (request, active) = (self.request, self.active);
        active.control.progress.observe();
        let private = matches!(
            event,
            ProviderEvent::PrivateReasoning { .. } | ProviderEvent::PrivateContinuation { .. }
        );
        if active.control.cancelled() && !private && !matches!(event, ProviderEvent::Evidence { .. }) {
            // Stop fences prose; completed tool receipts and their native continuation still
            // describe effects that already happened.
            return Ok(());
        }
        match event {
            ProviderEvent::PrivateReasoning { text, response_id } => {
                self.private_record(text, response_id, "thinking", source_order).await
            }
            ProviderEvent::PrivateContinuation { text, response_id } => {
                self.private_record(text.clone(), Some(response_id.clone()), "continuation", source_order)
                    .await?;
                if !text.is_empty() && !response_id.is_empty() {
                    let native = sylvia_base::json::loads(&text).map_err(|error| {
                        failure(
                            CodedError::new("internal_error", error.to_string())
                                .with_error_type("JSONDecodeError"),
                        )
                    })?;
                    let has = |key: &str| native.as_object().is_some_and(|native| native.contains_key(key));
                    let requirement = object(vec![
                        ("provider_id", json!(self.provider_id)),
                        ("model_id", json!(self.model_id)),
                        ("anthropic_required", json!(has("anthropic_content"))),
                        ("chat_completion_required", json!(has("chat_completion_metadata"))),
                        ("reasoning_required", json!(has("reasoning_content"))),
                    ]);
                    self.native_requirements.insert(response_id, requirement);
                }
                Ok(())
            }
            ProviderEvent::SafeThink { text } => {
                if !matches!(self.active.provisional_kind().as_deref(), None | Some("safe_think")) {
                    self.flush_provisional().await?;
                }
                active.emit_provisional(SessionMessageKind::SafeThink, &text).map_err(failure)
            }
            ProviderEvent::Talk { text, response_id, .. } => {
                if self.provisional_response_id != response_id {
                    self.flush_provisional().await?;
                }
                self.provisional_response_id = response_id;
                if !matches!(self.active.provisional_kind().as_deref(), None | Some("talk")) {
                    self.flush_provisional().await?;
                }
                active.emit_provisional(SessionMessageKind::Talk, &text).map_err(failure)
            }
            ProviderEvent::ProseComplete => self.flush_provisional().await,
            ProviderEvent::Evidence { message_id, payload } => {
                if !active.control.cancelled() {
                    self.flush_provisional().await?;
                }
                // `native_requirements.get(str(response_id))`.
                let response_id =
                    payload.get("provider_response_id").map_or_else(|| "None".to_owned(), python_text);
                let requirement = self.native_requirements.get(&response_id).cloned();
                let mut content = payload;
                if let Some(requirement) = requirement {
                    content.insert("native_continuation".into(), Json::Object(requirement));
                }
                let activity = object(vec![
                    ("attempt_id", json!(request.attempt_id)),
                    ("basis_message_id", json!(request.message_id)),
                    ("source_order", json!(source_order)),
                ]);
                content.insert("activity".into(), Json::Object(activity));
                let message = self
                    .run
                    .owner
                    .append_agent_message(
                        &request.session_id,
                        &message_id,
                        SessionMessageKind::Evidence,
                        &content,
                    )
                    .await
                    .map_err(failure)?;
                self.appended.push(message);
                Ok(())
            }
            ProviderEvent::Action { .. } => {
                Err(failure(rejected("Builder provider cannot emit gameplay session events")))
            }
        }
    }

    /// A private reasoning or continuation record.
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

impl SessionEvents for BuilderEvents<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>> {
        Box::pin(async move {
            let source_order = self.source_order;
            self.source_order += 1;
            self.handle(event, source_order)
                .await
                .map_err(|error| SessionProviderError { error, loop_reason: None })
        })
    }
}

impl CampaignSessionLoop {
    /// `run_builder(request, provider, persist)`: one Builder turn under Stop and shutdown,
    /// without gameplay authority; the messages it appended.
    pub async fn run_builder(
        &self,
        request: SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
        persist: BuilderPersist,
    ) -> Result<Vec<SessionMessage>, SessionFailure> {
        {
            let mut state = self.state();
            if state.active.contains_key(&request.session_id) || state.pending.contains(&request.session_id) {
                return Err(failure(rejected("Agent session already has active provider work")));
            }
            state.pending.insert(request.session_id.clone());
        }
        let _reservation = Reservation { state: &self.state, session_id: request.session_id.clone() };
        let held = self.owner.builder_session_work(&request.session_id).await.map_err(owner_failure)?;
        let context = held.context.clone();
        let outcome = self.run_builder_with_session_work(request, provider, persist, context).await;
        drop(held);
        outcome
    }

    /// `_run_builder_with_session_work(request, provider, persist, context)`.
    async fn run_builder_with_session_work(
        &self,
        request: SessionRunRequest,
        provider: Arc<dyn SessionProvider>,
        persist: BuilderPersist,
        context: SessionContext,
    ) -> Result<Vec<SessionMessage>, SessionFailure> {
        let owner = self.owner.as_ref();
        let (input_kind, input_content) = match request.input_kind {
            SessionInputKind::BuilderStart => {
                let launched = context.messages.iter().any(|message| {
                    message.kind() == SessionMessageKind::Evidence
                        && matches!(
                            message.content().get("kind").and_then(Json::as_str),
                            Some("builder_launch_context" | "import_repair_context")
                        )
                });
                if !request.user_text.is_empty() || !launched {
                    return Err(failure(rejected("Builder start requires its saved launch context")));
                }
                // A one-prompt Plan chat's launch wrote the player's prompt as its first message
                // (#722): the start answers it.
                if context.messages.iter().any(|message| {
                    (message.kind() == SessionMessageKind::User
                        && !content_is(
                            message,
                            "kind",
                            sylvia_store::interview_navigation::ONE_PROMPT_MESSAGE_KIND,
                        ))
                        || content_is(message, "kind", "builder_start")
                }) {
                    return Err(failure(rejected(
                        "Builder chat has already started; send a message to continue",
                    )));
                }
                let content =
                    object(vec![("kind", json!("builder_start")), ("attempt_id", json!(request.attempt_id))]);
                (SessionMessageKind::Evidence, content)
            }
            SessionInputKind::User => {
                let mut content = object(vec![
                    ("text", json!(request.user_text)),
                    ("attempt_id", json!(request.attempt_id)),
                ]);
                if let Some(answers) = &request.builder_question_answers {
                    let answers = Json::Array(answers.iter().cloned().map(Json::Object).collect());
                    content = crate::builder::question_answers::builder_question_answer_content(
                        &context,
                        &answers,
                        &request.user_text,
                    )
                    .map_err(failure)?;
                    content.insert("attempt_id".into(), json!(request.attempt_id));
                }
                (SessionMessageKind::User, content)
            }
            _ => return Err(failure(rejected("Builder input kind is unsupported"))),
        };
        owner
            .append_agent_message(&request.session_id, &request.message_id, input_kind, &input_content)
            .await
            .map_err(failure)?;
        let history = owner.session_context(&request.session_id).await.map_err(failure)?;
        let provider_input = SessionProviderInput::new(
            context.session.clone(),
            history,
            Vec::new(),
            Arc::new(ProviderControl::new()),
        );
        // Builder provider work is attached to the durable session, even when that session
        // belongs to a campaign: the frontend streams, stops and reconnects by session id.
        let active = Arc::new(ActiveRun {
            campaign_id: context.session.session_id().to_owned(),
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
        let mut work_started = false;
        let mut events = BuilderEvents {
            run: self,
            request: &request,
            active: &active,
            provider_id: provider_input.session.fields().provider_id.clone(),
            model_id: provider_input.session.fields().model_id.clone(),
            source_order: 0,
            appended: Vec::new(),
            provisional_response_id: None,
            native_requirements: HashMap::new(),
        };
        let outcome = async {
            let control = Arc::clone(&active.control);
            let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                let _ = control.cancel();
            });
            if let Some(started) = &self.hooks.on_provider_work_started {
                started(&active.campaign_id, &active.attempt_id, cancel).map_err(provider_failure)?;
            }
            work_started = true;
            active.control.admit(|| ()).map_err(provider_failure)?;
            provider.run(provider_input, &mut events).await?;
            if active.control.cancelled() {
                return Err(provider_failure(rejected("Agent session provider work was cancelled")));
            }
            let persisted = async {
                events.flush_provisional().await?;
                persist().await.map_err(failure)
            }
            .await;
            match persisted {
                Ok(Some(messages)) => events.appended.extend(messages),
                Ok(None) => {}
                Err(SessionFailure::Turn(TurnFailure::Coded(error)))
                    if active.control.cancelled() && owner_closed(&error) =>
                {
                    return Err(SessionProviderError {
                        error: cancelled_during_shutdown(),
                        loop_reason: None,
                    });
                }
                Err(error) => return Err(SessionProviderError { error, loop_reason: None }),
            }
            events
                .record_terminal("completed", None)
                .await
                .map_err(|error| SessionProviderError { error, loop_reason: None })?;
            Ok(std::mem::take(&mut events.appended))
        }
        .await;
        let outcome = match outcome {
            Ok(appended) => Ok(appended),
            Err(SessionProviderError { error, loop_reason }) => {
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
                // Shutdown may already have closed storage: the saved input without a terminal
                // still identifies the interrupted work after a restart.
                let cancelled = active.control.cancelled();
                let reason_code = if cancelled { None } else { interrupted_reason(&error, loop_reason) };
                let status = if cancelled { "stopped" } else { "interrupted" };
                let _ = events.record_terminal(status, reason_code.as_deref()).await;
                Err(error)
            }
        };
        if work_started {
            if let Some(finished) = &self.hooks.on_provider_work_finished {
                finished(&active.campaign_id, &active.attempt_id);
            }
        }
        self.state().active.remove(&request.session_id);
        outcome
    }
}

/// The interrupted terminal's `reason_code`: the loop guard's reason, or a provider limit the
/// page asks the player about.
fn interrupted_reason(error: &SessionFailure, loop_reason: Option<String>) -> Option<String> {
    use sylvia_provider::error::ErrorKind;
    if loop_reason.is_some() {
        return loop_reason;
    }
    let SessionFailure::Turn(TurnFailure::Provider(error)) = error else { return None };
    if error.kind.is_a(ErrorKind::OutputLimit) {
        Some("output_limit".to_owned())
    } else if error.kind.is_a(ErrorKind::Paused) {
        Some("provider_paused".to_owned())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sylvia_provider::error::{ErrorKind, ProviderError};

    fn provider(kind: ErrorKind) -> SessionFailure {
        SessionFailure::Turn(TurnFailure::Provider(ProviderError::new(kind, "stopped")))
    }

    #[test]
    fn each_builder_stop_the_page_asks_about_has_its_reason() {
        assert_eq!(
            interrupted_reason(&provider(ErrorKind::Paused), None).as_deref(),
            Some("provider_paused")
        );
        assert_eq!(
            interrupted_reason(&provider(ErrorKind::OutputLimit), None).as_deref(),
            Some("output_limit")
        );
        assert_eq!(
            interrupted_reason(&provider(ErrorKind::Connection), Some("repeated_step".into())).as_deref(),
            Some("repeated_step")
        );
        assert_eq!(interrupted_reason(&provider(ErrorKind::Connection), None), None);
    }
}
