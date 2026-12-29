//! A small, private-content-free snapshot of one admitted response attempt.

use crate::refusals::value_error;
use std::sync::{Arc, Mutex};
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_provider::retry::RetryWait;

/// The tool-name prefix `operation_category` strips: `^tool_[a-f0-9]{12}_`.
fn strip_tool_prefix(name: &str) -> &str {
    let Some(rest) = name.strip_prefix("tool_") else { return name };
    let bytes = rest.as_bytes();
    if bytes.len() > 12
        && bytes[..12].iter().all(|byte| matches!(byte, b'a'..=b'f' | b'0'..=b'9'))
        && bytes[12] == b'_'
    {
        &rest[13..]
    } else {
        name
    }
}

/// A tool name reduced to the fixed vocabulary live activity shows.
pub fn operation_category(name: Option<&str>) -> &'static str {
    let name = strip_tool_prefix(name.unwrap_or(""));
    match name {
        "read_file"
        | "read_reference"
        | "read_campaign_file"
        | "read_campaign_reference"
        | "get_content_definition"
        | "inspect_builder_references"
        | "read_session_history"
        | "list_files"
        | "list_directory"
        | "search_files"
        | "search_knowledge"
        | "search_campaign_knowledge"
        | "search_library"
        | "discover_library"
        | "get_library_item" => "read",
        "write_file" | "edit_file" | "create_file" | "copy_builder_reference" => "write",
        "check_participant_draft"
        | "check_participant_draft_file"
        | "check_character_profile_draft"
        | "test_ruleset_draft"
        | "check_campaign_plan"
        | "check_campaign_setting" => "validate",
        "publish_participant_artifact"
        | "publish_participant_artifact_file"
        | "publish_character_profile"
        | "publish_campaign_plan"
        | "publish_campaign_setting"
        | "publish_ruleset_candidate" => "save",
        "ask_question" => "question",
        _ => "action",
    }
}

/// A monotonic clock in seconds (`time.monotonic`).
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// Seconds since this clock was made, never going backwards.
pub fn monotonic() -> Clock {
    let start = std::time::Instant::now();
    Arc::new(move || start.elapsed().as_secs_f64())
}

#[derive(Debug)]
struct Progress {
    started: f64,
    last: f64,
    ended: Option<f64>,
    phase: String,
    operation: Option<String>,
    last_operation: Option<String>,
    correction: bool,
    revision: i64,
    /// The phase a retry wait interrupted, restored when the request goes on.
    before_retry: Option<String>,
    /// When a waiting request is tried again, in seconds since the Unix epoch, when the player is told.
    again_at: Option<i64>,
    /// Whose turn the GM is playing, while a creature's or companion's decision runs: its
    /// name as the player has been shown it, or empty when the player can't see it yet.
    actor: Option<String>,
    /// Whether the round being played is the response's closing one: the GM's decisions are
    /// done and it is writing the scene and its Campaign File update.
    closing: bool,
}

/// `AttemptProgress`: observed transitions; polling never changes the last-activity clock.
pub struct AttemptProgress {
    clock: Clock,
    state: Mutex<Progress>,
}

impl std::fmt::Debug for AttemptProgress {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AttemptProgress").field("state", &self.state).finish_non_exhaustive()
    }
}

impl AttemptProgress {
    pub fn new(clock: Clock) -> Self {
        let now = clock();
        Self {
            clock,
            state: Mutex::new(Progress {
                started: now,
                last: now,
                ended: None,
                phase: "queued".into(),
                operation: None,
                last_operation: None,
                correction: false,
                revision: 0,
                before_retry: None,
                again_at: None,
                actor: None,
                closing: false,
            }),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Progress> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn update(&self, phase: &str, tool: Option<&str>) -> CodedResult<()> {
        if !matches!(
            phase,
            "queued" | "working" | "provider" | "tool" | "retrying" | "compacting" | "stopping"
        ) {
            return Err(value_error("Unsupported activity phase"));
        }
        let mut state = self.lock();
        if state.ended.is_some() || state.phase == "stopping" {
            return Ok(());
        }
        state.last = (self.clock)();
        state.revision += 1;
        if phase == "retrying" {
            state.correction = true;
        }
        let mut phase = phase;
        if phase == "provider" && state.correction {
            phase = "retrying";
        } else if phase == "working" {
            state.correction = false;
        }
        state.phase = phase.to_owned();
        state.operation = (phase == "tool").then(|| operation_category(tool).to_owned());
        if let Some(operation) = state.operation.clone() {
            state.last_operation = Some(operation);
        }
        Ok(())
    }

    /// A request waiting to be tried again, shown as the phase `waiting_to_retry` with the reason
    /// (`unreachable`, `rate_limited` or `failed`) as its operation, and `again_at` when the player is
    /// told until when; `None` once it goes on or gives up, which restores the phase the wait
    /// interrupted.
    pub fn waiting_to_retry(&self, wait: Option<RetryWait>) {
        let mut state = self.lock();
        if state.ended.is_some() || state.phase == "stopping" {
            return;
        }
        state.again_at = wait.and_then(|wait| wait.again_at);
        match wait {
            Some(wait) => {
                if state.phase != "waiting_to_retry" {
                    state.before_retry = Some(state.phase.clone());
                }
                state.phase = "waiting_to_retry".into();
                state.operation = Some(wait.reason.as_str().to_owned());
            }
            None => {
                let Some(phase) = state.before_retry.take() else { return };
                if state.phase == "waiting_to_retry" {
                    state.phase = phase;
                    state.operation = None;
                }
            }
        }
        state.last = (self.clock)();
        state.revision += 1;
    }

    /// Record receipt without exposing provider text or restarting the phase.
    pub fn observe(&self) {
        let mut state = self.lock();
        if state.ended.is_some() || state.phase == "stopping" {
            return;
        }
        state.last = (self.clock)();
        if matches!(state.phase.as_str(), "provider" | "retrying" | "queued") {
            state.phase = "working".into();
            state.correction = false;
            state.revision += 1;
        }
    }

    /// Retrying starts only when another request is admitted.
    pub fn expect_correction(&self) {
        let mut state = self.lock();
        if state.ended.is_none() {
            state.correction = true;
        }
    }

    pub fn finish(&self, status: &str) -> CodedResult<JsonMap> {
        if !matches!(status, "completed" | "stopped" | "failed" | "interrupted") {
            return Err(value_error("Unsupported terminal activity status"));
        }
        let mut state = self.lock();
        if state.ended.is_none() {
            state.ended = Some((self.clock)());
            state.phase = status.to_owned();
            state.operation = None;
            state.revision += 1;
        }
        let ended = state.ended.unwrap_or_default();
        Ok(snapshot(&state, ended))
    }

    /// Name the actor whose turn is being played, or clear it.
    pub fn set_actor(&self, actor: Option<&str>) {
        let mut state = self.lock();
        if state.ended.is_some() || state.actor.as_deref() == actor {
            return;
        }
        state.actor = actor.map(str::to_owned);
        state.last = (self.clock)();
        state.revision += 1;
    }

    /// Mark the round being played as the response's closing one, or clear the mark.
    pub fn set_closing(&self, closing: bool) {
        let mut state = self.lock();
        if state.ended.is_some() || state.closing == closing {
            return;
        }
        state.closing = closing;
        state.last = (self.clock)();
        state.revision += 1;
    }

    pub fn snapshot(&self) -> JsonMap {
        let state = self.lock();
        let now = state.ended.unwrap_or_else(|| (self.clock)());
        snapshot(&state, now)
    }
}

/// Whole milliseconds, truncated toward zero, never negative.
fn milliseconds(seconds: f64) -> i64 {
    ((seconds * 1000.0).trunc() as i64).max(0)
}

fn snapshot(state: &Progress, now: f64) -> JsonMap {
    let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
    let mut map = JsonMap::new();
    map.insert("phase".into(), Json::from(state.phase.as_str()));
    map.insert("operation".into(), text(&state.operation));
    map.insert("last_operation".into(), text(&state.last_operation));
    map.insert("elapsed_ms".into(), Json::from(milliseconds(now - state.started)));
    map.insert("quiet_ms".into(), Json::from(milliseconds(now - state.last)));
    map.insert("revision".into(), Json::from(state.revision));
    if let Some(again_at) = state.again_at.filter(|_| state.phase == "waiting_to_retry") {
        map.insert("again_at".into(), Json::from(again_at));
    }
    if let Some(actor) = &state.actor {
        map.insert("actor".into(), Json::from(actor.as_str()));
    }
    if state.closing {
        map.insert("closing".into(), Json::from(true));
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use sylvia_provider::retry::RetryReason;

    #[test]
    fn a_wait_says_until_when_only_while_it_lasts() {
        let progress = AttemptProgress::new(monotonic());
        progress.update("provider", None).unwrap();
        for (seconds, told) in [(59.0, false), (3_660.0, true)] {
            progress.waiting_to_retry(Some(RetryWait::new(RetryReason::RateLimited, seconds)));
            let waiting = progress.snapshot();
            assert_eq!(
                (&waiting["phase"], &waiting["operation"]),
                (&"waiting_to_retry".into(), &"rate_limited".into())
            );
            assert_eq!(waiting.contains_key("again_at"), told, "{seconds}");
        }
        progress.waiting_to_retry(None);
        let gone_on = progress.snapshot();
        assert_eq!(gone_on["phase"], "provider");
        assert!(!gone_on.contains_key("again_at"));
    }
}
