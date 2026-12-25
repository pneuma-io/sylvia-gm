//! The supervisor's lease tracking. One narration lease per live GM narration attempt and one
//! provider-work lease per live Builder, compaction or other provider stream, each keyed by
//! `(campaign_id, attempt_id)`, with a renderer attachment timer and a disconnect-grace timer.
//!
//! The loop's lifecycle hooks track and release them ([`Leases::loop_hooks`]); the stream
//! commands heartbeat, disconnect and reconnect them; a desktop update reservation is refused
//! while any is held; shutdown cancels them.
//!
//! The leases live behind a plain mutex that is never held across an `await`, and a separate
//! async mutex (`narration_ops`) runs the narration operations one at a time. The hooks only
//! take the plain mutex, briefly; a lease a hook replaced while an operation awaited the owner
//! is noticed by its identity.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};
use std::time::{Duration, Instant};

use sylvia_app::authority::actions::ActionError;
use sylvia_app::authority::narration_attempts as narration;
use sylvia_base::{CodedError, CodedResult};
use sylvia_domain::authority::{CanonicalReplay, NarrationInterruption};
use sylvia_store::StoreHandle;
use tokio::task::JoinHandle;

/// How long a reply goes on without its page before it is interrupted. Nothing Sylvia does itself
/// counts against it: the page's signals are answered beside any other command
/// (`crate::run`), and no wait for a slow operation comes before them. So it only has to be longer
/// than a page takes to load again, on any computer, and short enough that a reply nobody will read
/// doesn't run on.
pub const DEFAULT_DISCONNECT_GRACE_SECONDS: f64 = 30.0;

/// How long a page may be silent before its reply counts as without a page. The renderer
/// heartbeats every two seconds, but a busy WebView can delay a beat by several; page unload still
/// disconnects at once. Taking a slow page for a gone one costs nothing: the reply goes on through
/// the grace, and the page's next beat reconnects.
pub const DEFAULT_ATTACHMENT_LEASE_SECONDS: f64 = 15.0;
/// The silence allowed before the first beat: a fresh local inference can take long over its
/// first token, so the renderer gets this long to win the first attachment.
pub const DEFAULT_INITIAL_ATTACHMENT_LEASE_SECONDS: f64 = 120.0;

/// A provider or stream cancellation handle (`cancel: Callable[[], None]`).
pub type Cancel = Arc<dyn Fn() + Send + Sync>;

/// `time.monotonic`, in seconds, shared by every lease and every owner call made with `now`.
pub type Clock = Arc<dyn Fn() -> f64 + Send + Sync>;

/// The owner's monotonic clock: seconds since the first reading in this process.
pub fn monotonic() -> Clock {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = *START.get_or_init(Instant::now);
    Arc::new(move || start.elapsed().as_secs_f64())
}

type Key = (String, String);

fn key(campaign_id: &str, attempt_id: &str) -> Key {
    (campaign_id.to_owned(), attempt_id.to_owned())
}

/// `NarrationLease` and `ProviderWorkLease` (the narration one also keeps its `turn_id`).
struct Lease {
    /// This lease's identity, so a timer or operation notices that its lease was replaced.
    id: u64,
    cancel: Cancel,
    deadline: Option<f64>,
    timer: Option<JoinHandle<()>>,
    attachment_deadline: Option<f64>,
    attachment_timer: Option<JoinHandle<()>>,
    attachment_generation: i64,
    attachment_claimed: bool,
}

impl Lease {
    fn stop_timers(&mut self) {
        if let Some(timer) = self.timer.take() {
            timer.abort();
        }
        if let Some(timer) = self.attachment_timer.take() {
            timer.abort();
        }
    }
}

/// The supervisor's lifecycle state, behind its own lock.
#[derive(Default)]
struct Lifecycle {
    /// The desktop update operation holding the update reservation, if any.
    update_operation: Option<String>,
}

struct Inner {
    store: StoreHandle,
    clock: Clock,
    disconnect_grace: f64,
    attachment_lease: f64,
    initial_attachment_lease: f64,
    lifecycle: Mutex<Lifecycle>,
    shutdown: AtomicBool,
    narration: Mutex<HashMap<Key, Lease>>,
    provider: Mutex<HashMap<Key, Lease>>,
    /// Provider streams whose disconnect grace ran out and cancelled them, so that once the loop
    /// has released the lease a late heartbeat or reconnect is still that failure, not
    /// an ended stream. A new lease for the same key forgets it.
    provider_expired: Mutex<HashSet<Key>>,
    narration_ops: tokio::sync::Mutex<()>,
    next_id: AtomicU64,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

use crate::commands::params::{refused, rejected};

/// `except CommandRejected`: an owner refusal, as opposed to an internal failure.
fn is_rejection(error: &ActionError) -> bool {
    match error {
        ActionError::Domain(error) => error.rejection().is_some(),
        ActionError::Store(error) => error.rejection().is_some(),
    }
}

/// What a stream heartbeat or reconnect found. The renderer's first heartbeat goes out
/// with the request that starts the attempt, and a beat already in flight when the attempt ends
/// arrives after it, so both edges of a stream are ordinary answers rather than refusals.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamAttachment<T> {
    /// The attachment was renewed or reattached.
    Attached(T),
    /// The attempt is not admitted yet, so there is nothing to renew; the renderer beats again.
    Pending,
    /// The attempt has ended: its lifecycle status (`completed`, `interrupted`, ...). The request
    /// that ran it reports the outcome; there is nothing to renew or reattach.
    Ended(String),
}

/// An attempt that ended while its renderer was attached: `narration_attempt_status`'s terminal
/// statuses, not reached in a disconnect grace (one that ran out is the reconnect's failure).
fn narration_ended((status, disconnected): &(String, bool)) -> bool {
    !disconnected && matches!(status.as_str(), "completed" | "interrupted")
}

/// The supervisor's narration and provider-work leases.
#[derive(Clone)]
pub struct Leases {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Leases {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Leases").finish_non_exhaustive()
    }
}

impl Leases {
    /// The supervisor over the owner's store, with its disconnect grace, attachment lease and
    /// initial attachment lease in seconds, and its clock. The durations are the owner's own
    /// constants, so these assertions are the only checks.
    pub fn new(
        store: StoreHandle,
        disconnect_grace: f64,
        attachment_lease: f64,
        initial_attachment_lease: f64,
        clock: Clock,
    ) -> Self {
        assert!(
            disconnect_grace.is_finite() && disconnect_grace > 0.0,
            "Disconnect grace must be positive and finite"
        );
        assert!(
            attachment_lease.is_finite() && attachment_lease > 0.0,
            "Attachment lease must be positive and finite"
        );
        assert!(
            initial_attachment_lease.is_finite() && initial_attachment_lease >= attachment_lease,
            "Initial attachment lease must be finite and at least the renewal lease"
        );
        Self {
            inner: Arc::new(Inner {
                store,
                clock,
                disconnect_grace,
                attachment_lease,
                initial_attachment_lease,
                lifecycle: Mutex::new(Lifecycle::default()),
                shutdown: AtomicBool::new(false),
                narration: Mutex::new(HashMap::new()),
                provider: Mutex::new(HashMap::new()),
                provider_expired: Mutex::new(HashSet::new()),
                narration_ops: tokio::sync::Mutex::new(()),
                next_id: AtomicU64::new(1),
            }),
        }
    }

    /// The owner's defaults: `DEFAULT_DISCONNECT_GRACE_SECONDS`, the two attachment leases and
    /// [`monotonic`].
    pub fn with_defaults(store: StoreHandle) -> Self {
        Self::new(
            store,
            DEFAULT_DISCONNECT_GRACE_SECONDS,
            DEFAULT_ATTACHMENT_LEASE_SECONDS,
            DEFAULT_INITIAL_ATTACHMENT_LEASE_SECONDS,
            monotonic(),
        )
    }

    fn now(&self) -> f64 {
        (self.inner.clock)()
    }

    fn new_lease(&self, cancel: Cancel) -> Lease {
        Lease {
            id: self.inner.next_id.fetch_add(1, Ordering::Relaxed),
            cancel,
            deadline: None,
            timer: None,
            attachment_deadline: None,
            attachment_timer: None,
            attachment_generation: 1,
            attachment_claimed: false,
        }
    }

    // ------------------------------------------------------------------
    // Narration
    // ------------------------------------------------------------------

    /// The loop's `on_narration_started`: tracks a narration attempt. A shutdown or an update
    /// reservation refuses it, after calling `cancel`.
    pub fn track_narration(&self, campaign_id: &str, attempt_id: &str, cancel: Cancel) -> CodedResult<()> {
        let blocked_for_update = {
            let lifecycle = locked(&self.inner.lifecycle);
            let blocked_for_update = lifecycle.update_operation.is_some();
            if !self.inner.shutdown.load(Ordering::SeqCst) && !blocked_for_update {
                let mut lease = self.new_lease(Arc::clone(&cancel));
                let mut leases = locked(&self.inner.narration);
                if let Some(mut previous) = leases.remove(&key(campaign_id, attempt_id)) {
                    previous.stop_timers();
                }
                self.arm_narration_attachment(campaign_id, attempt_id, &mut lease);
                leases.insert(key(campaign_id, attempt_id), lease);
                return Ok(());
            }
            blocked_for_update
        };
        // `except Exception: logger.warning(...)`: a Rust callback cannot raise.
        cancel();
        if blocked_for_update {
            return Err(refused("update_in_progress", "Update preparation blocks narration-work admission"));
        }
        Err(rejected("Owner shutdown blocks narration-work admission"))
    }

    /// `release_narration_attempt(campaign_id, attempt_id)`: the loop's `on_narration_finished`.
    pub fn release_narration(&self, campaign_id: &str, attempt_id: &str) {
        if let Some(mut lease) = locked(&self.inner.narration).remove(&key(campaign_id, attempt_id)) {
            lease.stop_timers();
        }
    }

    /// Arms or renews the renderer attachment deadline.
    fn arm_narration_attachment(&self, campaign_id: &str, attempt_id: &str, lease: &mut Lease) {
        if let Some(timer) = lease.attachment_timer.take() {
            timer.abort();
        }
        let duration = if lease.attachment_claimed {
            self.inner.attachment_lease
        } else {
            self.inner.initial_attachment_lease
        };
        let deadline = self.now() + duration;
        lease.attachment_deadline = Some(deadline);
        let (weak, key) = (Arc::downgrade(&self.inner), key(campaign_id, attempt_id));
        lease.attachment_timer = Some(after(duration, weak, move |leases| async move {
            leases.on_narration_attachment_expired(key, deadline).await;
        }));
    }

    /// A missed renderer heartbeat becomes the normal disconnect grace.
    async fn on_narration_attachment_expired(&self, key: Key, expected_deadline: f64) {
        let _ops = self.inner.narration_ops.lock().await;
        let id = {
            let mut leases = locked(&self.inner.narration);
            let Some(lease) = leases.get_mut(&key) else { return };
            if lease.attachment_deadline != Some(expected_deadline) {
                return;
            }
            lease.attachment_deadline = None;
            lease.attachment_timer = None;
            if lease.deadline.is_some() {
                return;
            }
            lease.id
        };
        let disconnected =
            narration::disconnect_narration(&self.inner.store, &key.0, &key.1, self.now()).await;
        let mut leases = locked(&self.inner.narration);
        match disconnected {
            Err(error) if is_rejection(&error) => {
                leases.remove(&key);
            }
            // Any other failure ends the timer, leaving the lease as it is.
            Err(_) => {}
            Ok(deadline) => {
                if let Some(lease) = leases.get_mut(&key).filter(|lease| lease.id == id) {
                    lease.deadline = Some(deadline);
                    self.arm_narration_grace(&key, lease);
                }
            }
        }
    }

    /// Arms the cancellation timer for one disconnected lease.
    fn arm_narration_grace(&self, key: &Key, lease: &mut Lease) {
        if let Some(timer) = lease.timer.take() {
            timer.abort();
        }
        let delay = (lease.deadline.unwrap_or(0.0) - self.now()).max(0.0);
        let (weak, key, id) = (Arc::downgrade(&self.inner), key.clone(), lease.id);
        lease.timer = Some(after(delay, weak, move |leases| async move {
            leases.on_narration_grace_expired(key, id).await;
        }));
    }

    /// Expires the lease's attempt through the owner, once.
    async fn on_narration_grace_expired(&self, key: Key, id: u64) {
        let _ops = self.inner.narration_ops.lock().await;
        {
            let mut leases = locked(&self.inner.narration);
            let Some(lease) = leases.get_mut(&key).filter(|lease| lease.id == id) else { return };
            if lease.deadline.is_none() {
                return;
            }
            lease.timer = None;
        }
        // `except Exception: logger.debug(...)`: the expiry is idempotent.
        let _ = narration::expire_narration(&self.inner.store, &key.0, &key.1, self.now()).await;
    }

    /// `heartbeat_narration(campaign_id, attempt_id, expected_generation=...)`: renew a tracked
    /// renderer attachment; `(attachment_deadline, attachment_generation)`. An attempt with no
    /// lease yet, or one that has ended, is answered as such, not refused.
    pub async fn heartbeat_narration(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        expected_generation: Option<i64>,
    ) -> CodedResult<StreamAttachment<(f64, i64)>> {
        let _ops = self.inner.narration_ops.lock().await;
        let key = key(campaign_id, attempt_id);
        let tracked = {
            let mut leases = locked(&self.inner.narration);
            match leases.get_mut(&key) {
                None => None,
                Some(lease) if lease.deadline.is_some() => {
                    return Err(rejected("Narration attachment is unavailable"))
                }
                Some(lease) => {
                    match expected_generation {
                        None if lease.attachment_claimed => {
                            return Err(rejected("Narration attachment generation is required"))
                        }
                        Some(generation) if generation != lease.attachment_generation => {
                            return Err(rejected("Narration attachment generation is stale"))
                        }
                        _ => lease.attachment_claimed = true,
                    }
                    Some((lease.id, lease.attachment_generation))
                }
            }
        };
        let lifecycle = narration::narration_attempt_lifecycle(&self.inner.store, campaign_id, attempt_id);
        let Some((id, generation)) = tracked else {
            return self
                .untracked_narration(
                    campaign_id,
                    lifecycle,
                    expected_generation,
                    "Narration attachment is unavailable",
                )
                .await;
        };
        let lifecycle = lifecycle.map_err(ActionError::into_coded)?;
        if narration_ended(&lifecycle) {
            return Ok(StreamAttachment::Ended(lifecycle.0));
        }
        if lifecycle.0 != "active" {
            return Err(rejected("Narration attempt is not actively attached"));
        }
        let mut leases = locked(&self.inner.narration);
        Ok(StreamAttachment::Attached(match leases.get_mut(&key).filter(|lease| lease.id == id) {
            Some(lease) => {
                self.arm_narration_attachment(campaign_id, attempt_id, lease);
                (lease.attachment_deadline.unwrap_or_default(), lease.attachment_generation)
            }
            // Replaced while the owner answered: the detached lease is renewed, and its timer
            // then finds another lease and does nothing.
            None => (self.now() + self.inner.attachment_lease, generation),
        }))
    }

    /// A heartbeat or reconnect for an attempt with no lease. The loop saves the attempt
    /// before it tracks the lease and ends it before it releases the lease, so a missing lease is
    /// either a stream's start or its end. An ended attempt says so. Before admission, while the
    /// renderer has not claimed an attachment yet (no generation), the attempt is pending if its
    /// campaign exists: the owner cannot tell an attempt still on its way in from one it never
    /// heard of. Everything else stays the refusal it was.
    async fn untracked_narration<T>(
        &self,
        campaign_id: &str,
        lifecycle: Result<(String, bool), ActionError>,
        expected_generation: Option<i64>,
        unavailable: &str,
    ) -> CodedResult<StreamAttachment<T>> {
        match lifecycle {
            Ok(lifecycle) if narration_ended(&lifecycle) => Ok(StreamAttachment::Ended(lifecycle.0)),
            Ok((status, _)) if status == "active" && expected_generation.is_none() => {
                Ok(StreamAttachment::Pending)
            }
            Err(error) if !is_rejection(&error) => Err(error.into_coded()),
            Err(_) if expected_generation.is_none() => {
                let _operation =
                    self.inner.store.operation().map_err(|error| ActionError::from(error).into_coded())?;
                let campaign = campaign_id.to_owned();
                self.inner
                    .store
                    .call(move |store| store.campaign_lifecycle(&campaign))
                    .await
                    .map_err(|error| ActionError::from(error).into_coded())?;
                Ok(StreamAttachment::Pending)
            }
            _ => Err(rejected(unavailable)),
        }
    }

    /// `signal_disconnect(campaign_id, attempt_id, expected_generation=...)`: a client stream
    /// dropped, so the grace window starts; its deadline.
    pub async fn signal_disconnect(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        expected_generation: Option<i64>,
    ) -> CodedResult<f64> {
        let _ops = self.inner.narration_ops.lock().await;
        let key = key(campaign_id, attempt_id);
        if let Some(generation) = expected_generation {
            let mut leases = locked(&self.inner.narration);
            match leases.get_mut(&key) {
                Some(lease) if lease.attachment_generation == generation => lease.attachment_claimed = true,
                _ => return Err(rejected("Narration attachment generation is stale")),
            }
        }
        let deadline =
            narration::disconnect_narration(&self.inner.store, campaign_id, attempt_id, self.now())
                .await
                .map_err(ActionError::into_coded)?;
        let mut leases = locked(&self.inner.narration);
        if !leases.contains_key(&key) {
            let noop: Cancel = Arc::new(|| {});
            leases.insert(key.clone(), self.new_lease(noop));
        }
        let lease = leases.get_mut(&key).expect("the lease was just ensured");
        lease.deadline = Some(deadline);
        lease.attachment_deadline = None;
        if let Some(timer) = lease.attachment_timer.take() {
            timer.abort();
        }
        self.arm_narration_grace(&key, lease);
        Ok(deadline)
    }

    /// `reconnect_narration(campaign_id, attempt_id, acknowledged_sequence=...,
    /// expected_generation=...)`: reattach within the grace window; the owner's replay and the
    /// next attachment generation. An attempt that has ended is answered as such.
    pub async fn reconnect_narration(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        acknowledged_sequence: i64,
        expected_generation: Option<i64>,
    ) -> CodedResult<StreamAttachment<(CanonicalReplay, i64)>> {
        let _ops = self.inner.narration_ops.lock().await;
        let key = key(campaign_id, attempt_id);
        let tracked = {
            let leases = locked(&self.inner.narration);
            match leases.get(&key) {
                None => None,
                Some(lease)
                    if expected_generation.is_some_and(|generation| {
                        !lease.attachment_claimed || generation != lease.attachment_generation
                    }) =>
                {
                    return Err(rejected("Narration attachment generation is stale"));
                }
                Some(lease) => Some((lease.id, lease.attachment_generation)),
            }
        };
        let lifecycle = narration::narration_attempt_lifecycle(&self.inner.store, campaign_id, attempt_id);
        let Some((id, generation)) = tracked else {
            return self
                .untracked_narration(
                    campaign_id,
                    lifecycle,
                    expected_generation,
                    "Narration attachment lease is unavailable",
                )
                .await;
        };
        // Checked before the replay, which refuses an ended attempt; a reconnect past its grace
        // (it ends the attempt itself) stays that refusal.
        if let Ok(lifecycle) = lifecycle {
            if narration_ended(&lifecycle) {
                return Ok(StreamAttachment::Ended(lifecycle.0));
            }
        }
        let replay = narration::reconnect_narration(
            &self.inner.store,
            campaign_id,
            attempt_id,
            self.now(),
            acknowledged_sequence,
        )
        .await
        .map_err(ActionError::into_coded)?;
        let mut leases = locked(&self.inner.narration);
        let generation = match leases.get_mut(&key).filter(|lease| lease.id == id) {
            Some(lease) => {
                lease.deadline = None;
                if let Some(timer) = lease.timer.take() {
                    timer.abort();
                }
                lease.attachment_generation += 1;
                lease.attachment_claimed = false;
                self.arm_narration_attachment(campaign_id, attempt_id, lease);
                lease.attachment_generation
            }
            // Replaced while the owner replayed: the detached lease advances.
            None => generation + 1,
        };
        Ok(StreamAttachment::Attached((replay, generation)))
    }

    /// `interrupt_narration(campaign_id, attempt_id)`: Stop. The owner interrupts the attempt,
    /// then the lease and its timers are dropped.
    pub async fn interrupt_narration(
        &self,
        campaign_id: &str,
        attempt_id: &str,
    ) -> CodedResult<NarrationInterruption> {
        let interruption = narration::interrupt_narration(&self.inner.store, campaign_id, attempt_id)
            .await
            .map_err(ActionError::into_coded)?;
        self.release_narration(campaign_id, attempt_id);
        Ok(interruption)
    }

    // ------------------------------------------------------------------
    // Provider work
    // ------------------------------------------------------------------

    /// `track_provider_work(campaign_id, attempt_id, cancel)`: the loop's
    /// `on_provider_work_started`. A shutdown or an update reservation refuses it.
    pub fn track_provider_work(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        cancel: Cancel,
    ) -> CodedResult<()> {
        let lifecycle = locked(&self.inner.lifecycle);
        if self.inner.shutdown.load(Ordering::SeqCst) {
            return Err(rejected("Owner shutdown blocks provider-work admission"));
        }
        if lifecycle.update_operation.is_some() {
            return Err(refused("update_in_progress", "Update preparation blocks provider-work admission"));
        }
        let mut lease = self.new_lease(cancel);
        let mut leases = locked(&self.inner.provider);
        let key = key(campaign_id, attempt_id);
        locked(&self.inner.provider_expired).remove(&key);
        self.arm_provider_attachment(&key, &mut lease);
        // The earlier lease is replaced; its timers then find another lease and do nothing.
        if let Some(mut previous) = leases.insert(key, lease) {
            previous.stop_timers();
        }
        Ok(())
    }

    /// `release_provider_work(campaign_id, attempt_id)`: the loop's `on_provider_work_finished`.
    pub fn release_provider_work(&self, campaign_id: &str, attempt_id: &str) {
        if let Some(mut lease) = locked(&self.inner.provider).remove(&key(campaign_id, attempt_id)) {
            lease.stop_timers();
        }
    }

    /// Arms or renews a provider stream's attachment deadline.
    fn arm_provider_attachment(&self, key: &Key, lease: &mut Lease) {
        if let Some(timer) = lease.attachment_timer.take() {
            timer.abort();
        }
        let duration = if lease.attachment_claimed {
            self.inner.attachment_lease
        } else {
            self.inner.initial_attachment_lease
        };
        let deadline = self.now() + duration;
        lease.attachment_deadline = Some(deadline);
        let (weak, key) = (Arc::downgrade(&self.inner), key.clone());
        lease.attachment_timer = Some(after(duration, weak, move |leases| async move {
            leases.on_provider_attachment_expired(&key, deadline);
        }));
    }

    /// A missed heartbeat starts the disconnect grace.
    fn on_provider_attachment_expired(&self, key: &Key, expected_deadline: f64) {
        let mut leases = locked(&self.inner.provider);
        let Some(lease) = leases.get_mut(key) else { return };
        if lease.attachment_deadline != Some(expected_deadline) {
            return;
        }
        lease.attachment_deadline = None;
        lease.attachment_timer = None;
        if lease.deadline.is_some() {
            return;
        }
        lease.deadline = Some(self.now() + self.inner.disconnect_grace);
        self.arm_provider_grace(key, lease);
    }

    /// Arms the cancellation timer for one disconnected provider stream.
    fn arm_provider_grace(&self, key: &Key, lease: &mut Lease) {
        if let Some(timer) = lease.timer.take() {
            timer.abort();
        }
        let delay = (lease.deadline.unwrap_or(0.0) - self.now()).max(0.0);
        let (weak, key, id) = (Arc::downgrade(&self.inner), key.clone(), lease.id);
        lease.timer = Some(after(delay, weak, move |leases| async move {
            leases.on_provider_grace_expired(&key, id);
        }));
    }

    /// Cancels the stream once its grace has passed.
    fn on_provider_grace_expired(&self, key: &Key, id: u64) {
        let mut leases = locked(&self.inner.provider);
        let Some(lease) = leases.get_mut(key).filter(|lease| lease.id == id) else { return };
        if lease.deadline.is_none() {
            return;
        }
        lease.timer = None;
        locked(&self.inner.provider_expired).insert(key.clone());
        (lease.cancel)();
    }

    /// Whether this provider stream's disconnect grace ran out and cancelled it.
    pub fn provider_grace_expired(&self, campaign_id: &str, attempt_id: &str) -> bool {
        locked(&self.inner.provider_expired).contains(&key(campaign_id, attempt_id))
    }

    /// Refuses a stale attachment generation, or a missing one once the first attachment was
    /// claimed or replaced.
    fn require_provider_generation(lease: &Lease, expected_generation: Option<i64>) -> CodedResult<()> {
        match expected_generation {
            None if lease.attachment_generation != 1 || lease.attachment_claimed => {
                Err(rejected("Provider attachment generation is required"))
            }
            Some(generation) if generation != lease.attachment_generation => {
                Err(rejected("Provider attachment generation is stale"))
            }
            _ => Ok(()),
        }
    }

    /// `heartbeat_provider_work(...)`: `(attachment_deadline, attachment_generation)`, or `None`
    /// when no lease is tracked: the caller tells a stream's start or end from its saved
    /// activity.
    pub fn heartbeat_provider_work(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        expected_generation: Option<i64>,
    ) -> CodedResult<Option<(f64, i64)>> {
        let mut leases = locked(&self.inner.provider);
        let key = key(campaign_id, attempt_id);
        let Some(lease) = leases.get_mut(&key) else { return Ok(None) };
        if lease.deadline.is_some() {
            return Err(rejected("Provider stream is disconnected"));
        }
        Self::require_provider_generation(lease, expected_generation)?;
        lease.attachment_claimed = true;
        self.arm_provider_attachment(&key, lease);
        Ok(Some((lease.attachment_deadline.unwrap_or_default(), lease.attachment_generation)))
    }

    /// `disconnect_provider_work(...)`: the grace deadline.
    pub fn disconnect_provider_work(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        expected_generation: Option<i64>,
    ) -> CodedResult<f64> {
        let mut leases = locked(&self.inner.provider);
        let key = key(campaign_id, attempt_id);
        let lease =
            leases.get_mut(&key).ok_or_else(|| rejected("Provider stream attachment is unavailable"))?;
        Self::require_provider_generation(lease, expected_generation)?;
        let deadline = self.now() + self.inner.disconnect_grace;
        lease.deadline = Some(deadline);
        lease.attachment_deadline = None;
        if let Some(timer) = lease.attachment_timer.take() {
            timer.abort();
        }
        self.arm_provider_grace(&key, lease);
        Ok(deadline)
    }

    /// `reconnect_provider_work(...)`: the next attachment generation, or `None` when no lease is
    /// tracked (as [`Self::heartbeat_provider_work`]).
    pub fn reconnect_provider_work(
        &self,
        campaign_id: &str,
        attempt_id: &str,
        expected_generation: Option<i64>,
    ) -> CodedResult<Option<i64>> {
        let mut leases = locked(&self.inner.provider);
        let key = key(campaign_id, attempt_id);
        let Some(lease) = leases.get_mut(&key) else { return Ok(None) };
        Self::require_provider_generation(lease, expected_generation)?;
        match lease.deadline {
            Some(deadline) if self.now() <= deadline => {}
            _ => return Err(rejected("Provider stream reconnect grace has elapsed")),
        }
        lease.deadline = None;
        if let Some(timer) = lease.timer.take() {
            timer.abort();
        }
        lease.attachment_generation += 1;
        lease.attachment_claimed = false;
        self.arm_provider_attachment(&key, lease);
        Ok(Some(lease.attachment_generation))
    }

    /// `provider_work_status(...)`: `completed` without a lease, else `disconnected` or `active`.
    pub fn provider_work_status(&self, campaign_id: &str, attempt_id: &str) -> &'static str {
        match locked(&self.inner.provider).get(&key(campaign_id, attempt_id)) {
            None => "completed",
            Some(lease) if lease.deadline.is_some() => "disconnected",
            Some(_) => "active",
        }
    }

    /// `interrupt_provider_work(...)`: cancel the live stream, keeping its lease until the loop
    /// releases it.
    pub fn interrupt_provider_work(&self, campaign_id: &str, attempt_id: &str) -> CodedResult<()> {
        let leases = locked(&self.inner.provider);
        let lease = leases
            .get(&key(campaign_id, attempt_id))
            .ok_or_else(|| rejected("Provider stream attachment is unavailable"))?;
        (lease.cancel)();
        Ok(())
    }

    // ------------------------------------------------------------------
    // Update reservation and shutdown
    // ------------------------------------------------------------------

    /// `begin_desktop_update(operation_id)` after its identity check: reserve an idle owner.
    pub fn begin_desktop_update(&self, identity: &str) -> CodedResult<()> {
        let mut lifecycle = locked(&self.inner.lifecycle);
        match lifecycle.update_operation.as_deref() {
            Some(existing) if existing == identity => return Ok(()),
            Some(_) => return Err(CodedError::new("update_in_progress", "Another update is preparing")),
            None => {}
        }
        let busy = !locked(&self.inner.narration).is_empty() || !locked(&self.inner.provider).is_empty();
        if busy {
            return Err(CodedError::new(
                "update_busy",
                "Finish or explicitly stop active GM and Builder work before updating",
            ));
        }
        lifecycle.update_operation = Some(identity.to_owned());
        Ok(())
    }

    /// The desktop update operation holding the update reservation, if any.
    pub fn desktop_update_operation(&self) -> Option<String> {
        locked(&self.inner.lifecycle).update_operation.clone()
    }

    /// `abort_desktop_update(operation_id)`: release only the selected reservation.
    pub fn abort_desktop_update(&self, identity: &str) -> CodedResult<()> {
        let mut lifecycle = locked(&self.inner.lifecycle);
        if lifecycle.update_operation.as_deref() != Some(identity) {
            return Err(CodedError::new("stale_update_operation", "This update reservation is stale"));
        }
        lifecycle.update_operation = None;
        Ok(())
    }

    /// `shutdown()`'s lease half, before `owner.close()`: refuse new work, stop every timer,
    /// cancel each provider stream, then interrupt each narration through the owner.
    pub async fn shutdown(&self) {
        {
            let _lifecycle = locked(&self.inner.lifecycle);
            if self.inner.shutdown.swap(true, Ordering::SeqCst) {
                return;
            }
        }
        let narrations: Vec<(Key, Lease)> = locked(&self.inner.narration).drain().collect();
        let provider_work: Vec<(Key, Lease)> = locked(&self.inner.provider).drain().collect();
        let mut narration_keys = Vec::with_capacity(narrations.len());
        for (key, mut lease) in narrations {
            lease.stop_timers();
            narration_keys.push(key);
        }
        for (_, mut lease) in provider_work {
            lease.stop_timers();
            (lease.cancel)();
        }
        for (campaign_id, attempt_id) in narration_keys {
            // A completion that won after the snapshot needs no cancellation; any other failure
            // is logged and the close continues.
            let _ = narration::interrupt_narration(&self.inner.store, &campaign_id, &attempt_id).await;
        }
    }

    /// The loop's lifecycle hooks: `on_narration_started=supervisor.track_narration_attempt`,
    /// `on_narration_finished=supervisor.release_narration_attempt`, and the provider-work pair.
    pub fn loop_hooks(&self) -> sylvia_agent::session_loop::campaign::LoopHooks {
        let (started, finished, work_started, work_finished) =
            (self.clone(), self.clone(), self.clone(), self.clone());
        sylvia_agent::session_loop::campaign::LoopHooks {
            on_narration_started: Some(Arc::new(
                move |campaign_id: &str, attempt_id: &str, cancel: Cancel| {
                    started.track_narration(campaign_id, attempt_id, cancel)
                },
            )),
            on_narration_finished: Some(Arc::new(move |campaign_id: &str, attempt_id: &str| {
                finished.release_narration(campaign_id, attempt_id);
            })),
            on_provider_work_started: Some(Arc::new(
                move |campaign_id: &str, attempt_id: &str, cancel: Cancel| {
                    work_started.track_provider_work(campaign_id, attempt_id, cancel)
                },
            )),
            on_provider_work_finished: Some(Arc::new(move |campaign_id: &str, attempt_id: &str| {
                work_finished.release_provider_work(campaign_id, attempt_id);
            })),
        }
    }
}

/// After `delay` seconds, runs `callback` on a task of its own, so aborting the timer only ever
/// stops the wait, never a callback that has started. A dropped supervisor ends it.
fn after<F, Fut>(delay: f64, inner: Weak<Inner>, callback: F) -> JoinHandle<()>
where
    F: FnOnce(Leases) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs_f64(delay.max(0.0))).await;
        if let Some(inner) = inner.upgrade() {
            tokio::spawn(callback(Leases { inner }));
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    /// A fresh owner store in a temporary folder, and its thread.
    fn store(name: &str) -> (StoreHandle, sylvia_store::StoreThread, std::path::PathBuf) {
        let folder = std::env::temp_dir().join(format!("sylvia-owner-leases-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("authority.sqlite3");
        let (store, thread) =
            StoreHandle::spawn(move || sylvia_store::AuthorityStore::open_for_application_owner(&path, None))
                .unwrap();
        (store, thread, folder)
    }

    /// Leases on tokio's clock, so a paused runtime's time drives the timers and deadlines.
    fn leases(store: StoreHandle) -> Leases {
        let start = tokio::time::Instant::now();
        Leases::new(store, 30.0, 15.0, 120.0, Arc::new(move || start.elapsed().as_secs_f64()))
    }

    fn counter() -> (Arc<AtomicUsize>, Cancel) {
        let count = Arc::new(AtomicUsize::new(0));
        let cancel_count = Arc::clone(&count);
        (
            count,
            Arc::new(move || {
                cancel_count.fetch_add(1, Ordering::SeqCst);
            }),
        )
    }

    fn message<T: std::fmt::Debug>(result: CodedResult<T>) -> String {
        result.expect_err("a refusal").message
    }

    #[tokio::test(start_paused = true)]
    async fn provider_work_is_heartbeated_disconnected_and_reconnected_as_python_does() {
        let (store, thread, folder) = store("provider");
        let leases = leases(store);
        assert_eq!(leases.provider_work_status("s", "a"), "completed");
        // No lease: the handler answers from the saved activity.
        assert_eq!(leases.heartbeat_provider_work("s", "a", None).unwrap(), None);
        assert_eq!(leases.reconnect_provider_work("s", "a", None).unwrap(), None);
        let (cancelled, cancel) = counter();
        leases.track_provider_work("s", "a", cancel).unwrap();
        assert_eq!(leases.provider_work_status("s", "a"), "active");
        // The first heartbeat claims generation 1 and the renewal lease replaces the initial one.
        assert_eq!(leases.heartbeat_provider_work("s", "a", None).unwrap(), Some((15.0, 1)));
        assert_eq!(
            message(leases.heartbeat_provider_work("s", "a", None)),
            "Provider attachment generation is required"
        );
        assert_eq!(
            message(leases.heartbeat_provider_work("s", "a", Some(2))),
            "Provider attachment generation is stale"
        );
        assert_eq!(leases.heartbeat_provider_work("s", "a", Some(1)).unwrap(), Some((15.0, 1)));
        assert!((leases.disconnect_provider_work("s", "a", Some(1)).unwrap() - 30.0).abs() < f64::EPSILON);
        assert_eq!(leases.provider_work_status("s", "a"), "disconnected");
        assert_eq!(
            message(leases.heartbeat_provider_work("s", "a", Some(1))),
            "Provider stream is disconnected"
        );
        assert_eq!(leases.reconnect_provider_work("s", "a", Some(1)).unwrap(), Some(2));
        assert_eq!(leases.provider_work_status("s", "a"), "active");
        assert_eq!(
            message(leases.reconnect_provider_work("s", "a", Some(2))),
            "Provider stream reconnect grace has elapsed"
        );
        leases.interrupt_provider_work("s", "a").unwrap();
        assert_eq!(cancelled.load(Ordering::SeqCst), 1);
        assert_eq!(
            leases.provider_work_status("s", "a"),
            "active",
            "Stop keeps the lease until the loop releases it"
        );
        leases.release_provider_work("s", "a");
        assert_eq!(leases.provider_work_status("s", "a"), "completed");
        assert_eq!(
            message(leases.interrupt_provider_work("s", "a")),
            "Provider stream attachment is unavailable"
        );
        drop(leases);
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test(start_paused = true)]
    async fn a_missed_provider_heartbeat_starts_the_grace_and_the_grace_cancels() {
        let (store, thread, folder) = store("provider-timers");
        let leases = leases(store);
        let (cancelled, cancel) = counter();
        leases.track_provider_work("s", "a", cancel).unwrap();
        // The initial attachment lease is 120 s.
        tokio::time::sleep(Duration::from_secs_f64(119.5)).await;
        assert_eq!(leases.provider_work_status("s", "a"), "active");
        tokio::time::sleep(Duration::from_secs(1)).await;
        assert_eq!(leases.provider_work_status("s", "a"), "disconnected");
        // A reconnect within the grace clears it; the claimed lease is then 15 s.
        assert_eq!(leases.reconnect_provider_work("s", "a", Some(1)).unwrap(), Some(2));
        leases.heartbeat_provider_work("s", "a", Some(2)).unwrap();
        tokio::time::sleep(Duration::from_secs_f64(15.5)).await;
        assert_eq!(leases.provider_work_status("s", "a"), "disconnected");
        assert_eq!(cancelled.load(Ordering::SeqCst), 0);
        assert!(!leases.provider_grace_expired("s", "a"));
        tokio::time::sleep(Duration::from_secs(30)).await;
        assert_eq!(cancelled.load(Ordering::SeqCst), 1, "the grace cancelled the stream once");
        // Remembered after the loop releases the lease, so a late reconnect stays refused
        //; a new lease for the key forgets it.
        leases.release_provider_work("s", "a");
        assert!(leases.provider_grace_expired("s", "a"));
        let (_, cancel) = counter();
        leases.track_provider_work("s", "a", cancel).unwrap();
        assert!(!leases.provider_grace_expired("s", "a"));
        leases.release_provider_work("s", "a");
        // A release stops the timers of a fresh lease.
        let (again, cancel) = counter();
        leases.track_provider_work("s", "b", cancel).unwrap();
        leases.release_provider_work("s", "b");
        tokio::time::sleep(Duration::from_secs(200)).await;
        assert_eq!(again.load(Ordering::SeqCst), 0);
        drop(leases);
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }

    /// The narration attempt vectors' database (campaign `campaign`, TURN `turn`).
    fn narration_store(name: &str) -> (StoreHandle, sylvia_store::StoreThread, std::path::PathBuf) {
        use std::io::Read;
        let vectors = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../sylvia-app/tests/vectors/narration_attempt/base.sqlite3.gz");
        let folder = std::env::temp_dir().join(format!("sylvia-owner-leases-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("authority.sqlite3");
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(std::fs::File::open(vectors).unwrap()).read_to_end(&mut bytes).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let (store, thread) =
            StoreHandle::spawn(move || sylvia_store::AuthorityStore::open_for_application_owner(&path, None))
                .unwrap();
        store.narration().set_disconnect_grace(30.0).unwrap();
        (store, thread, folder)
    }

    /// [`narration_store`] with leases on a clock the test sets, so no attachment or grace timer
    /// fires while it runs.
    fn narration_leases(
        name: &str,
    ) -> (Leases, Arc<Mutex<f64>>, sylvia_store::StoreThread, std::path::PathBuf) {
        let (store, thread, folder) = narration_store(name);
        let now = Arc::new(Mutex::new(1000.0));
        let clock = Arc::clone(&now);
        let leases = Leases::new(store, 30.0, 15.0, 120.0, Arc::new(move || *locked(&clock)));
        (leases, now, thread, folder)
    }

    fn start(attempt: &str) -> narration::NarrationStart {
        narration::NarrationStart {
            campaign_id: "campaign".into(),
            attempt_id: attempt.into(),
            turn_id: "turn".into(),
            cancel: Box::new(|| {}),
            last_action_id: None,
            interruption_id: None,
        }
    }

    fn ended<T>(outcome: &str) -> StreamAttachment<T> {
        StreamAttachment::Ended(outcome.to_owned())
    }

    fn refusal<T>(result: CodedResult<StreamAttachment<T>>) -> String {
        match result {
            Err(error) => error.message,
            Ok(_) => panic!("expected a refusal"),
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn narration_heartbeats_and_reconnects_at_a_streams_edges_are_answered_not_refused() {
        let (leases, now, thread, folder) = narration_leases("narration-edges");
        let store = leases.inner.store.clone();
        let noop = || -> Cancel { Arc::new(|| {}) };

        // Start: the renderer's first beat goes out with the request, before the loop saves the
        // attempt and before it tracks the lease. Both are pending.
        assert_eq!(
            leases.heartbeat_narration("campaign", "a1", None).await.unwrap(),
            StreamAttachment::Pending
        );
        narration::start_narration_attempt(&store, start("a1")).await.unwrap();
        assert_eq!(
            leases.heartbeat_narration("campaign", "a1", None).await.unwrap(),
            StreamAttachment::Pending
        );
        leases.track_narration("campaign", "a1", noop()).unwrap();
        assert_eq!(
            leases.heartbeat_narration("campaign", "a1", None).await.unwrap(),
            StreamAttachment::Attached((1015.0, 1))
        );

        // End: the loop ends the attempt, then releases the lease. A beat or reconnect in either
        // gap is told the attempt ended.
        narration::complete_narration_attempt(&store, "campaign", "a1").await.unwrap();
        assert_eq!(leases.heartbeat_narration("campaign", "a1", Some(1)).await.unwrap(), ended("completed"));
        assert_eq!(
            leases.reconnect_narration("campaign", "a1", 0, Some(1)).await.unwrap(),
            ended("completed")
        );
        leases.release_narration("campaign", "a1");
        assert_eq!(leases.heartbeat_narration("campaign", "a1", Some(1)).await.unwrap(), ended("completed"));
        assert_eq!(
            leases.reconnect_narration("campaign", "a1", 0, Some(1)).await.unwrap(),
            ended("completed")
        );

        // Stop ends an attached attempt as interrupted: also an ordinary end.
        narration::start_narration_attempt(&store, start("a2")).await.unwrap();
        leases.track_narration("campaign", "a2", noop()).unwrap();
        leases.heartbeat_narration("campaign", "a2", None).await.unwrap();
        leases.interrupt_narration("campaign", "a2").await.unwrap();
        assert_eq!(
            leases.heartbeat_narration("campaign", "a2", Some(1)).await.unwrap(),
            ended("interrupted")
        );
        assert_eq!(
            leases.reconnect_narration("campaign", "a2", 0, Some(1)).await.unwrap(),
            ended("interrupted")
        );

        // Real failures stay refusals: an unknown campaign, an attempt the owner never had once
        // the renderer claims an attachment, a stale generation, and a reconnect after the
        // disconnect grace ran out, before or after the loop releases the lease.
        assert_eq!(
            refusal(leases.heartbeat_narration("missing", "a9", None).await),
            "Campaign is unavailable: missing or purged"
        );
        assert_eq!(
            refusal(leases.heartbeat_narration("campaign", "a9", Some(1)).await),
            "Narration attachment is unavailable"
        );
        assert_eq!(
            refusal(leases.reconnect_narration("campaign", "a9", 0, Some(1)).await),
            "Narration attachment lease is unavailable"
        );
        narration::start_narration_attempt(&store, start("a3")).await.unwrap();
        leases.track_narration("campaign", "a3", noop()).unwrap();
        leases.heartbeat_narration("campaign", "a3", None).await.unwrap();
        assert_eq!(
            refusal(leases.heartbeat_narration("campaign", "a3", Some(2)).await),
            "Narration attachment generation is stale"
        );
        leases.signal_disconnect("campaign", "a3", Some(1)).await.unwrap();
        *locked(&now) += 31.0;
        assert_eq!(
            refusal(leases.reconnect_narration("campaign", "a3", 0, Some(1)).await),
            "Narration reconnect deadline elapsed"
        );
        assert_eq!(
            refusal(leases.reconnect_narration("campaign", "a3", 0, Some(1)).await),
            "Narration attempt is terminal"
        );
        assert_eq!(
            refusal(leases.heartbeat_narration("campaign", "a3", Some(1)).await),
            "Narration attachment is unavailable"
        );
        leases.release_narration("campaign", "a3");
        assert_eq!(
            refusal(leases.reconnect_narration("campaign", "a3", 0, Some(1)).await),
            "Narration attachment lease is unavailable"
        );
        assert_eq!(
            refusal(leases.heartbeat_narration("campaign", "a3", None).await),
            "Narration attachment is unavailable"
        );
        drop((leases, store));
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }

    async fn say(store: &StoreHandle, attempt: &str, words: &str) {
        use sylvia_domain::authority::ProseChannel;
        narration::emit_narration_token(store, "campaign", attempt, ProseChannel::Talk, words, None)
            .await
            .unwrap();
    }

    fn told(events: &[sylvia_domain::authority::CanonicalEvent]) -> Vec<Option<&str>> {
        events
            .iter()
            .map(|event| event.safe_payload.get("text").and_then(sylvia_base::Json::as_str))
            .collect()
    }

    /// The page goes away while a reply is being told and the reply ends before it is back: every
    /// word is saved, the reply is completed, and the returning page is told it ended.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_reply_goes_on_while_its_page_is_away() {
        let (leases, _, thread, folder) = narration_leases("narration-away");
        let store = leases.inner.store.clone();
        narration::start_narration_attempt(&store, start("a1")).await.unwrap();
        leases.track_narration("campaign", "a1", Arc::new(|| {})).unwrap();
        leases.heartbeat_narration("campaign", "a1", None).await.unwrap();
        narration::present_narration(&store, "campaign", "a1").await.unwrap();
        say(&store, "a1", "The door opens").await;
        leases.signal_disconnect("campaign", "a1", Some(1)).await.unwrap();
        say(&store, "a1", " slowly.").await;
        narration::flush_narration(&store, "campaign", "a1").await.unwrap();
        say(&store, "a1", "Nobody is there.").await;
        let shown = narration::present_narration(&store, "campaign", "a1").await.unwrap();
        assert_eq!(told(&shown), [Some("The door opens slowly."), Some("Nobody is there.")]);
        say(&store, "a1", "You step inside.").await;
        let saved = narration::complete_narration_attempt(&store, "campaign", "a1").await.unwrap();
        assert_eq!(
            told(&saved),
            [Some("The door opens slowly."), Some("Nobody is there."), Some("You step inside.")]
        );
        leases.release_narration("campaign", "a1");
        assert_eq!(leases.heartbeat_narration("campaign", "a1", Some(1)).await.unwrap(), ended("completed"));
        assert_eq!(
            leases.reconnect_narration("campaign", "a1", 0, Some(1)).await.unwrap(),
            ended("completed")
        );
        drop((leases, store));
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }

    /// A call of the application's own holds the narration for ten minutes. The page's beats are
    /// answered meanwhile, and so are a page that goes and one that comes back, so the reply is
    /// still the page's when the call is done. Only a page that stays away for the grace loses it.
    #[tokio::test(start_paused = true)]
    async fn a_page_is_heard_while_a_slow_call_holds_the_narration() {
        let (store, thread, folder) = narration_store("narration-held");
        narration::start_narration_attempt(&store, start("a1")).await.unwrap();
        let leases = leases(store.clone());
        leases.track_narration("campaign", "a1", Arc::new(|| {})).unwrap();
        let region = store.narration().region().await;
        leases.heartbeat_narration("campaign", "a1", None).await.unwrap();
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let beat = leases.heartbeat_narration("campaign", "a1", Some(1)).await.unwrap();
            assert!(matches!(beat, StreamAttachment::Attached((_, 1))), "{beat:?}");
        }
        let status = || narration::narration_attempt_lifecycle(&store, "campaign", "a1").unwrap().0;
        leases.signal_disconnect("campaign", "a1", Some(1)).await.unwrap();
        assert_eq!(status(), "disconnected");
        tokio::time::sleep(Duration::from_secs(29)).await;
        assert_eq!(status(), "disconnected");
        tokio::time::sleep(Duration::from_secs(2)).await;
        drop(region);
        // The reply is cut off when the narration is free, and its interruption saved.
        tokio::time::resume();
        while status() != "interrupted" {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(
            narration::narration_attempt_status(&store, "campaign", "a1").await.unwrap(),
            "interrupted"
        );
        drop((leases, store));
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }

    #[tokio::test(start_paused = true)]
    async fn an_update_reservation_and_shutdown_refuse_new_work() {
        let (store, thread, folder) = store("lifecycle");
        let leases = leases(store);
        let identity = "0123456789abcdef0123456789abcdef";
        let other = "f".repeat(32);
        let (_, cancel) = counter();
        leases.track_provider_work("s", "a", cancel).unwrap();
        let busy = leases.begin_desktop_update(identity).unwrap_err();
        assert_eq!(
            (busy.code.as_str(), busy.message.as_str()),
            ("update_busy", "Finish or explicitly stop active GM and Builder work before updating")
        );
        leases.release_provider_work("s", "a");
        leases.begin_desktop_update(identity).unwrap();
        leases.begin_desktop_update(identity).unwrap();
        assert_eq!(leases.begin_desktop_update(&other).unwrap_err().code, "update_in_progress");
        let (narration_cancelled, cancel) = counter();
        let refused = leases.track_narration("c", "n", cancel).unwrap_err();
        assert_eq!(
            (refused.code.as_str(), refused.message.as_str()),
            ("update_in_progress", "Update preparation blocks narration-work admission")
        );
        assert_eq!(narration_cancelled.load(Ordering::SeqCst), 1, "a refused narration is cancelled");
        let (_, cancel) = counter();
        assert_eq!(leases.track_provider_work("s", "a", cancel).unwrap_err().code, "update_in_progress");
        assert_eq!(leases.abort_desktop_update(&other).unwrap_err().code, "stale_update_operation");
        leases.abort_desktop_update(identity).unwrap();
        assert_eq!(leases.desktop_update_operation(), None);
        // Shutdown cancels the live provider stream and refuses anything new.
        let (live, cancel) = counter();
        leases.track_provider_work("s", "live", cancel).unwrap();
        leases.shutdown().await;
        assert_eq!(live.load(Ordering::SeqCst), 1);
        assert_eq!(leases.provider_work_status("s", "live"), "completed");
        let (_, cancel) = counter();
        assert_eq!(
            message(leases.track_provider_work("s", "a", cancel)),
            "Owner shutdown blocks provider-work admission"
        );
        let (shut, cancel) = counter();
        assert_eq!(
            message(leases.track_narration("c", "n", cancel)),
            "Owner shutdown blocks narration-work admission"
        );
        assert_eq!(shut.load(Ordering::SeqCst), 1);
        drop(leases);
        thread.join();
        let _ = std::fs::remove_dir_all(folder);
    }
}
