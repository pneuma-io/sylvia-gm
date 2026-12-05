//! `/compact` (T5b): `run_compaction` admits only working-context checkpoints
//! ([`CompactionEvents`]).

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
    /// `run_compaction(session_id, attempt_id, provider)`: manual context maintenance under the
    /// ordinary session lock, without a game action.
    pub async fn run_compaction(
        &self,
        session_id: &str,
        attempt_id: &str,
        provider: Arc<dyn SessionProvider>,
    ) -> Result<(), SessionFailure> {
        {
            let mut state = self.state();
            if state.active.contains_key(session_id) || state.pending.contains(session_id) {
                return Err(failure(rejected("Agent session already has active provider work")));
            }
            state.pending.insert(session_id.to_owned());
        }
        let owner = self.owner.as_ref();
        let mut started = false;
        // The role is read inside the released block, so a failed read frees the reservation
        // (#496; Python read it first and kept the session busy until restart).
        let outcome = async {
            let role = owner.session_context(session_id).await.map_err(failure)?.session.role();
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
}
