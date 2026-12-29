//! The owner's live narration state, under one lock: the narration attempts and pending tools the
//! provisional projection shows during canonical replay, the admin full audit state (whether it is
//! on, the inspector trace and the usage not yet credited), and the bounded safe metadata a turn
//! keeps for each mechanics rejection. One instance per owner, shared by
//! [`crate::StoreHandle::narration`].
//!
//! The narration attempt lifecycle (`sylvia_app::authority::narration_attempts`) writes each
//! attempt into [`NarrationInner::attempts`]. [`NarrationState::region`] is an async lock held
//! across the store calls an attempt makes, while [`NarrationState::with`] guards the data itself
//! for each short read or write, so the provisional projection sees each change whole. Nothing
//! writes pending tools yet, so the projection's pending tools stay empty; `sylvia-app`'s
//! `tests/player_reads.rs` proves the projection from a state that holds both.

use crate::error::{StoreError, StoreResult};
use crate::work::CampaignWorkGuard;
use std::sync::Mutex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{PlayerProjection, PlayerProjectionKind, ProseChannel};

/// An attempt's `cancel` handle: called once, when the attempt is interrupted or expires.
pub type CancelHandle = Box<dyn FnMut() + Send>;

/// What the player has been shown of a live attempt (its presentation point): the canonical
/// sequence and campaign revision shown, and the campaign's panels captured at that revision with
/// the shot effects since the attempt began (`start_revision`). `panels` is `None` when the
/// capture failed, and the player then reads the panels as they are. Each capture is its own
/// allocation, so the player's page sees a new one as a change without comparing the panels.
#[derive(Debug, Clone, PartialEq)]
pub struct Presentation {
    pub sequence: i64,
    pub revision: i64,
    pub start_revision: i64,
    pub panels: Option<std::sync::Arc<Json>>,
}

/// One live or terminal narration attempt.
pub struct NarrationAttempt {
    pub campaign_id: String,
    pub attempt_id: String,
    pub turn_id: String,
    pub cancel: CancelHandle,
    pub last_action_id: Option<String>,
    pub channel: Option<ProseChannel>,
    pub buffer: String,
    /// The TALK's admitted response blocks, once streamed.
    pub response_blocks: Option<Vec<JsonMap>>,
    pub ordinal: i64,
    pub disconnect_deadline: Option<f64>,
    pub terminal: bool,
    pub cancelled: bool,
    pub interruption_id: Option<String>,
    pub retry_basis_id: Option<String>,
    /// The point the player's screen has reached, from the attempt's first presentation while it is
    /// live. `None` for an attempt that is shown as it is played (a Retry, the Builder), and for
    /// one that has ended ([`Self::end`]).
    pub presented: Option<Presentation>,
    /// The campaign work the attempt holds until it ends (its guard finishes the work when it
    /// drops).
    pub work: Option<CampaignWorkGuard>,
}

impl NarrationAttempt {
    /// A new live attempt with no prose, at ordinal 0.
    pub fn new(
        campaign_id: impl Into<String>,
        attempt_id: impl Into<String>,
        turn_id: impl Into<String>,
        cancel: CancelHandle,
        last_action_id: Option<String>,
    ) -> Self {
        Self {
            campaign_id: campaign_id.into(),
            attempt_id: attempt_id.into(),
            turn_id: turn_id.into(),
            cancel,
            last_action_id,
            channel: None,
            buffer: String::new(),
            response_blocks: None,
            ordinal: 0,
            disconnect_deadline: None,
            terminal: false,
            cancelled: false,
            interruption_id: None,
            retry_basis_id: None,
            presented: None,
            work: None,
        }
    }

    /// End the attempt. Its presentation point goes with it: the panels are a whole copy of the
    /// campaign's, only a live attempt is shown from one, and the attempt itself stays listed until
    /// the owner closes. The caller drops what is returned after it has let go of the lock: the
    /// campaign work, which finishes then, and the point.
    pub fn end(&mut self) -> (Option<CampaignWorkGuard>, Option<Presentation>) {
        self.terminal = true;
        (self.work.take(), self.presented.take())
    }
}

impl std::fmt::Debug for NarrationAttempt {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NarrationAttempt")
            .field("campaign_id", &self.campaign_id)
            .field("attempt_id", &self.attempt_id)
            .field("turn_id", &self.turn_id)
            .field("last_action_id", &self.last_action_id)
            .field("channel", &self.channel)
            .field("buffer", &self.buffer)
            .field("ordinal", &self.ordinal)
            .field("disconnect_deadline", &self.disconnect_deadline)
            .field("terminal", &self.terminal)
            .field("cancelled", &self.cancelled)
            .field("interruption_id", &self.interruption_id)
            .field("retry_basis_id", &self.retry_basis_id)
            .field("presented", &self.presented.as_ref().map(|point| (point.sequence, point.revision)))
            .field("work_registered", &self.work.is_some())
            .finish_non_exhaustive()
    }
}

/// What the narration lock guards, each in insertion order.
#[derive(Debug, Default)]
pub struct NarrationInner {
    /// Keyed by `(campaign_id, attempt_id)`.
    pub attempts: Vec<((String, String), NarrationAttempt)>,
    /// Keyed by `(campaign_id, action_id)`.
    pub pending_tools: Vec<((String, String), PlayerProjection)>,
    pub admin_full_audit_enabled: bool,
    pub inspector_trace: Vec<Json>,
    /// Audit usage not yet credited, by exchange identity, in insertion order.
    pub pending_audit_usage: Vec<(String, Json)>,
    /// The last [`MECHANICS_DIAGNOSTICS_KEPT`], oldest first.
    pub mechanics_diagnostics: Vec<Json>,
}

/// How many safe mechanics diagnostics the owner keeps (`del ...[:-200]`).
pub const MECHANICS_DIAGNOSTICS_KEPT: usize = 200;

/// The owner's narration state, one per owner.
#[derive(Debug, Default)]
pub struct NarrationState {
    inner: Mutex<NarrationInner>,
    /// Held across an attempt's store calls.
    region: tokio::sync::Mutex<()>,
    /// Injected when the owner opens.
    disconnect_grace_seconds: Mutex<Option<f64>>,
}

impl NarrationState {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hold the narration lock across awaits, for an attempt's operation that calls the store.
    pub async fn region(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.region.lock().await
    }

    /// How long a disconnected attempt waits for its client, which must be positive and finite.
    pub fn set_disconnect_grace(&self, seconds: f64) -> StoreResult<()> {
        if !seconds.is_finite() || seconds <= 0.0 {
            return Err(crate::error::value_error("Disconnect grace must be positive and finite"));
        }
        *self.disconnect_grace_seconds.lock().unwrap_or_else(std::sync::PoisonError::into_inner) =
            Some(seconds);
        Ok(())
    }

    /// `None` until injected.
    pub fn disconnect_grace(&self) -> Option<f64> {
        *self.disconnect_grace_seconds.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Run `f` under the narration lock. A change to what the player's reads show of this state
    /// tells the page to read again ([`crate::display_changes::bump_campaign`]).
    pub fn with<R>(&self, f: impl FnOnce(&mut NarrationInner) -> R) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let before = shown(&inner);
        let result = f(&mut inner);
        if shown(&inner) != before {
            crate::display_changes::bump_campaign();
        }
        result
    }

    /// The presentation point of the campaign's live attempt, if one holds what the player sees.
    pub fn presentation(&self, campaign_id: &str) -> Option<Presentation> {
        self.with(|inner| {
            inner
                .attempts
                .iter()
                .map(|(_, attempt)| attempt)
                .find(|attempt| attempt.campaign_id == campaign_id && !attempt.terminal)
                .and_then(|attempt| attempt.presented.clone())
        })
    }

    /// The campaign's pending tools, then the prose of its live attempts that have a channel and a
    /// buffer. While a live attempt holds the campaign's presentation point its mechanics are not
    /// shown yet, so neither are their pending tools.
    pub fn provisional_projection(&self, campaign_id: &str) -> Vec<PlayerProjection> {
        self.with(|inner| {
            let held = holds_point(inner, campaign_id);
            let pending = inner
                .pending_tools
                .iter()
                .filter(|((item_campaign_id, _), _)| item_campaign_id == campaign_id && !held)
                .map(|(_, item)| item.clone());
            let prose = inner
                .attempts
                .iter()
                .map(|(_, attempt)| attempt)
                .filter(|attempt| {
                    attempt.campaign_id == campaign_id
                        && !attempt.terminal
                        && !attempt.buffer.is_empty()
                        && attempt.channel.is_some()
                })
                .map(|attempt| {
                    let think = attempt.channel == Some(ProseChannel::SafeThink);
                    let mut payload = sylvia_base::JsonMap::new();
                    payload.insert("text".into(), attempt.buffer.as_str().into());
                    PlayerProjection {
                        kind: if think { PlayerProjectionKind::Think } else { PlayerProjectionKind::Talk },
                        sequence: None,
                        text: Some(attempt.buffer.clone()),
                        safe_payload: payload,
                        collapsed_by_default: think,
                        provisional: true,
                        action_id: None,
                        attempt_id: Some(attempt.attempt_id.clone()),
                    }
                });
            pending.chain(prose).collect()
        })
    }

    pub fn admin_full_audit_enabled(&self) -> bool {
        self.with(|inner| inner.admin_full_audit_enabled)
    }

    /// A change clears what was captured.
    pub fn set_admin_full_audit(&self, enabled: bool) -> JsonMap {
        self.with(|inner| {
            if inner.admin_full_audit_enabled != enabled {
                inner.inspector_trace.clear();
                inner.pending_audit_usage.clear();
            }
            inner.admin_full_audit_enabled = enabled;
            let mut reply = JsonMap::new();
            reply.insert("enabled".into(), enabled.into());
            reply.insert("trace_count".into(), inner.inspector_trace.len().into());
            reply
        })
    }

    /// Capture a private exchange or defect only while explicit admin mode is on. Late usage is
    /// credited to its saved response, or held until the response is saved; a response takes held
    /// usage with it.
    pub fn record_admin_full_audit(&self, payload: Json) -> StoreResult<()> {
        self.with(|inner| {
            if !inner.admin_full_audit_enabled {
                return Ok(());
            }
            let mut payload = payload;
            if let Json::Object(map) = &payload {
                if let Some(Json::String(exchange_id)) = map.get("exchange_id") {
                    let exchange_id = exchange_id.clone();
                    match map.get("kind").and_then(Json::as_str) {
                        Some("provider_late_usage") => {
                            let usage = map
                                .get("usage")
                                .cloned()
                                .ok_or_else(|| StoreError::Other("KeyError: 'usage'".into()))?;
                            credit_audit_usage(inner, &exchange_id, usage);
                            return Ok(());
                        }
                        Some("provider_response" | "provider_stream_response") => {
                            if let Some(index) =
                                inner.pending_audit_usage.iter().position(|(id, _)| *id == exchange_id)
                            {
                                let (_, usage) = inner.pending_audit_usage.remove(index);
                                // `{**payload, "usage": usage}`: an existing key keeps its place.
                                let mut merged = map.clone();
                                merged.insert("usage".into(), usage);
                                payload = Json::Object(merged);
                            }
                        }
                        _ => {}
                    }
                }
            }
            inner.inspector_trace.push(payload);
            Ok(())
        })
    }

    /// `record_mechanics_diagnostic(...)`, after its caller built the payload: keep it, and only
    /// the last [`MECHANICS_DIAGNOSTICS_KEPT`]. Kept whether or not Full Audit is on, and a Full
    /// Audit change leaves them.
    pub fn record_mechanics_diagnostic(&self, diagnostic: JsonMap) {
        self.with(|inner| {
            inner.mechanics_diagnostics.push(Json::Object(diagnostic));
            let kept = inner.mechanics_diagnostics.len();
            if kept > MECHANICS_DIAGNOSTICS_KEPT {
                inner.mechanics_diagnostics.drain(..kept - MECHANICS_DIAGNOSTICS_KEPT);
            }
        })
    }

    /// The kept diagnostics, oldest first.
    pub fn mechanics_diagnostics(&self) -> Vec<Json> {
        self.with(|inner| inner.mechanics_diagnostics.clone())
    }

    /// Whether Full Audit is on, how many traces it holds, and the kept diagnostics, read under one
    /// lock.
    pub fn admin_full_audit_status(&self) -> JsonMap {
        self.with(|inner| {
            let mut status = JsonMap::new();
            status.insert("enabled".into(), inner.admin_full_audit_enabled.into());
            status.insert("trace_count".into(), inner.inspector_trace.len().into());
            status.insert(
                "safe_mechanics_diagnostics".into(),
                Json::Array(inner.mechanics_diagnostics.clone()),
            );
            status
        })
    }

    /// The captured traces, oldest first.
    pub fn inspector_traces(&self) -> Vec<Json> {
        self.with(|inner| inner.inspector_trace.clone())
    }
}

/// Whether a live attempt holds the campaign's presentation point.
fn holds_point(inner: &NarrationInner, campaign_id: &str) -> bool {
    inner.attempts.iter().any(|(_, attempt)| {
        attempt.campaign_id == campaign_id && !attempt.terminal && attempt.presented.is_some()
    })
}

/// A digest of everything the player's reads take from the narration state: each pending tool a
/// held point does not hide, and each attempt's identity, whether it has ended, its prose channel
/// and buffer, and its presentation point (a new panels capture by its allocation). See `player_projection::live` and
/// `campaign_panels::presented_campaign_panels` in `sylvia-app`.
fn shown(inner: &NarrationInner) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut digest = std::hash::DefaultHasher::new();
    for (key, item) in &inner.pending_tools {
        if !holds_point(inner, &key.0) {
            (key, format!("{item:?}")).hash(&mut digest);
        }
    }
    for (key, attempt) in &inner.attempts {
        (key, &attempt.campaign_id, &attempt.attempt_id, attempt.terminal).hash(&mut digest);
        (format!("{:?}", attempt.channel), &attempt.buffer).hash(&mut digest);
        attempt
            .presented
            .as_ref()
            .map(|point| {
                let panels = point.panels.as_ref().map(|panels| std::sync::Arc::as_ptr(panels) as usize);
                (point.sequence, point.revision, point.start_revision, panels)
            })
            .hash(&mut digest);
    }
    digest.finish()
}

/// Replace only the usage of the exchange's latest saved response, keeping its place; with only its
/// request saved, hold the usage instead.
fn credit_audit_usage(inner: &mut NarrationInner, exchange_id: &str, usage: Json) {
    for index in (0..inner.inspector_trace.len()).rev() {
        let Json::Object(trace) = &inner.inspector_trace[index] else { continue };
        if trace.get("exchange_id") != Some(&Json::from(exchange_id)) {
            continue;
        }
        match trace.get("kind").and_then(Json::as_str) {
            Some("provider_response" | "provider_stream_response") => {
                let mut credited = trace.clone();
                credited.insert("usage".into(), usage);
                inner.inspector_trace[index] = Json::Object(credited);
                return;
            }
            Some("provider_request") => {
                // A background close can report before the stream wrapper saves its response.
                match inner.pending_audit_usage.iter_mut().find(|(id, _)| id == exchange_id) {
                    Some(entry) => entry.1 = usage,
                    None => inner.pending_audit_usage.push((exchange_id.to_owned(), usage)),
                }
                return;
            }
            _ => {}
        }
    }
}
