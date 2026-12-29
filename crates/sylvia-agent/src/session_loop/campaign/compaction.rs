//! `/compact`: `run_compaction` admits only working-context checkpoints ([`CompactionEvents`]).
//! `run_maintenance` runs the same compaction between turns, out of the player's way.

use super::*;

/// `run_compaction`'s event loop: only working-context checkpoints are admitted.
struct CompactionEvents<'a> {
    owner: &'a dyn TurnOwner,
    session_id: &'a str,
    control: &'a ProviderControl,
}

impl SessionEvents for CompactionEvents<'_> {
    fn emit(&mut self, event: ProviderEvent) -> BoxFuture<'_, Result<(), SessionProviderError>> {
        Box::pin(async move {
            if self.control.cancelled() {
                return Err(provider_failure(rejected("Context compaction was cancelled")));
            }
            let ProviderEvent::Evidence { message_id, payload } = event else {
                return Err(provider_failure(rejected("Compaction cannot perform gameplay or narrate")));
            };
            if payload.get("kind").and_then(Json::as_str) != Some("working_context_checkpoint") {
                return Err(provider_failure(rejected("Compaction cannot perform gameplay or narrate")));
            }
            self.owner
                .append_agent_message(self.session_id, &message_id, SessionMessageKind::Evidence, &payload)
                .await
                .map_err(provider_failure)?;
            Ok(())
        })
    }
}

impl CampaignSessionLoop {
    /// Manual context maintenance under the ordinary session lock, without a game action.
    pub async fn run_compaction(
        &self,
        session_id: &str,
        attempt_id: &str,
        provider: Arc<dyn SessionProvider>,
    ) -> Result<(), SessionFailure> {
        self.reserve_session(session_id).await?;
        let owner = self.owner.as_ref();
        let mut started = false;
        // The role is read inside the released block, so a failed read frees the reservation.
        let outcome = async {
            let role = owner.session_record(session_id).await.map_err(failure)?.role();
            let held = if role == WriterRole::Builder {
                owner.builder_session_work(session_id).await
            } else {
                owner.agent_session_work(session_id).await
            }
            .map_err(owner_failure)?;
            let control = Arc::new(ProviderControl::new());
            let active = Arc::new(ActiveRun {
                campaign_id: session_id.to_owned(),
                attempt_id: attempt_id.to_owned(),
                control: Arc::clone(&control),
                basis_message_id: None,
                provisional: Mutex::default(),
            });
            {
                let mut state = self.state();
                if state.stop_requested.contains(session_id) {
                    return Err(failure(rejected("Session was stopped before compaction")));
                }
                state.active.insert(session_id.to_owned(), Arc::clone(&active));
                state.pending.remove(session_id);
            }
            let request = object(vec![
                ("kind", json!("context_compaction_requested")),
                ("attempt_id", json!(attempt_id)),
            ]);
            owner
                .append_agent_message(
                    session_id,
                    &format!("compact-request-{attempt_id}"),
                    SessionMessageKind::Evidence,
                    &request,
                )
                .await
                .map_err(failure)?;
            let mut status = "interrupted";
            let ran = async {
                let cancel_control = Arc::clone(&control);
                let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                    let _ = cancel_control.cancel();
                });
                if let Some(started_hook) = &self.hooks.on_provider_work_started {
                    started_hook(session_id, attempt_id, cancel).map_err(failure)?;
                }
                started = true;
                let input = SessionProviderInput::new(
                    held.context.session.clone(),
                    held.context.clone(),
                    Vec::new(),
                    Arc::clone(&control),
                );
                let mut events = CompactionEvents { owner, session_id, control: &control };
                provider.run(input, &mut events).await.map_err(|error| error.error)
            }
            .await;
            if ran.is_ok() {
                status = "completed";
            }
            // `finally`: the terminal is saved however the provider ended; its own failure wins.
            let terminal = object(vec![
                ("kind", json!("context_compaction_terminal")),
                ("attempt_id", json!(attempt_id)),
                ("status", json!(status)),
            ]);
            owner
                .append_agent_message(
                    session_id,
                    &format!("compact-terminal-{attempt_id}"),
                    SessionMessageKind::Evidence,
                    &terminal,
                )
                .await
                .map_err(failure)?;
            drop(held);
            ran
        }
        .await;
        if started {
            if let Some(finished) = &self.hooks.on_provider_work_finished {
                finished(session_id, attempt_id);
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

    /// Compaction between turns, ahead of need. It saves nothing but a complete checkpoint,
    /// shows nothing to the player, and gives way at once to any new work for the session:
    /// [`Self::reserve_session`] cancels it, and the provider's request is dropped mid-flight.
    /// `Ok(true)` when it ran to its end; `Ok(false)` when the session was busy, the supervisor
    /// refused new work, or it was cancelled. `chat` is the one the turn before it was built from
    /// ([`SessionRunResult::chat`]), so a long one isn't loaded again.
    pub async fn run_maintenance(
        &self,
        session_id: &str,
        attempt_id: &str,
        provider: Arc<dyn SessionProvider>,
        chat: Option<Arc<SessionContext>>,
    ) -> Result<bool, SessionFailure> {
        let control = Arc::new(ProviderControl::new());
        let (finished, receiver) = tokio::sync::watch::channel(false);
        {
            let mut state = self.state();
            if state.active.contains_key(session_id)
                || state.pending.contains(session_id)
                || state.preparing.contains(session_id)
                || state.maintenance.contains_key(session_id)
            {
                return Ok(false);
            }
            state.maintenance.insert(
                session_id.to_owned(),
                Maintenance { control: Arc::clone(&control), finished: receiver },
            );
        }
        // Declared before the session work, so the session is let go before new work is told.
        let _guard = MaintenanceGuard { state: &self.state, session_id: session_id.to_owned(), finished };
        let owner = self.owner.as_ref();
        let chat = chat.map(Arc::unwrap_or_clone);
        let held = tokio::select! {
            biased;
            _ = control.wait_cancelled(None) => return Ok(false),
            held = owner.agent_session_work_since(session_id, chat) => held.map_err(owner_failure)?,
        };
        let cancel_control = Arc::clone(&control);
        let cancel: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = cancel_control.cancel();
        });
        if let Some(started) = &self.hooks.on_provider_work_started {
            if started(session_id, attempt_id, cancel).is_err() {
                return Ok(false);
            }
        }
        let HeldWork { context, work } = held;
        let input =
            SessionProviderInput::new(context.session.clone(), context, Vec::new(), Arc::clone(&control));
        let mut events = CompactionEvents { owner, session_id, control: &control };
        let ran = tokio::select! {
            biased;
            _ = control.wait_cancelled(None) => None,
            outcome = provider.run(input, &mut events) => Some(outcome),
        };
        if let Some(finished) = &self.hooks.on_provider_work_finished {
            finished(session_id, attempt_id);
        }
        drop(work);
        match ran {
            None => Ok(false),
            Some(Ok(())) => Ok(true),
            Some(Err(_)) if control.cancelled() => Ok(false),
            Some(Err(error)) => Err(error.error),
        }
    }
}
