//! The owner's campaign work registry: work counts per campaign, reserved package transitions, and
//! the campaigns resolving a direct player action.
//!
//! Admission is atomic against a package transition being reserved: [`CampaignWork::begin`] holds
//! an async admission lock across its read of the campaign, and the reservation takes it too.
//! Counts themselves sit behind a plain lock, so a guard can finish its work on drop. The read is
//! the campaign's lifecycle ([`crate::authority_store::AuthorityStore::campaign_lifecycle`]), which
//! refuses a missing campaign.
//!
//! Work that gives way ([`CampaignWork::begin_yielding`]) is kept apart from the counts: Sylvia's own
//! work on the chat between two replies, which never turns the player's buttons off. A player's action
//! and a reserved transition stop it, and wait only for a save it has already begun.
//!
//! The player's reads show whether a campaign is busy (any work registered) or transitioning, so
//! each change to either tells the page to read again ([`crate::display_changes::bump_campaign`]).

use crate::error::{rejected, StoreResult};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use sylvia_domain::authority::{validate_authority_identity, LifecycleState};

/// How long a player's action waits for the one message that work giving way has already begun to save:
/// as long as the database itself is waited for, which the action's own save would be too. Past it the
/// action is refused as behind any other work, and its button stays on.
const YIELDING_SAVE_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Default)]
struct State {
    counts: HashMap<String, usize>,
    transitions: HashSet<String>,
    direct_actions: HashSet<String>,
    yielding: HashMap<String, Vec<Arc<Yielding>>>,
}

/// One piece of work that gives way: how it is told to stop, and whether it was.
struct Yielding {
    stopped: AtomicBool,
    stop: Arc<dyn Fn() + Send + Sync>,
    /// Held across each of its saves.
    saving: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for Yielding {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Yielding").field("stopped", &self.stopped).finish_non_exhaustive()
    }
}

/// Registered work that gives way, until it and its last save drop.
#[derive(Debug, Clone)]
pub struct YieldingWork {
    registered: Arc<Registered>,
}

#[derive(Debug)]
struct Registered {
    state: Arc<Mutex<State>>,
    campaign_id: String,
    work: Arc<Yielding>,
}

impl Drop for Registered {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(yielding) = state.yielding.get_mut(&self.campaign_id) {
            yielding.retain(|work| !Arc::ptr_eq(work, &self.work));
            if yielding.is_empty() {
                state.yielding.remove(&self.campaign_id);
            }
        }
    }
}

/// Leave to make one save, which whoever stops the work waits for. Drop it once the save has ended.
#[derive(Debug)]
pub struct SaveLeave {
    _saving: tokio::sync::OwnedMutexGuard<()>,
    _registered: Arc<Registered>,
}

impl YieldingWork {
    /// Leave to save, or `None` once the work was stopped: nothing is saved after that.
    pub async fn leave_to_save(&self) -> Option<SaveLeave> {
        let work = &self.registered.work;
        let saving = Arc::clone(&work.saving).lock_owned().await;
        if work.stopped.load(Ordering::SeqCst) {
            return None;
        }
        Some(SaveLeave { _saving: saving, _registered: Arc::clone(&self.registered) })
    }
}

/// The registry; clones share it.
#[derive(Debug, Clone, Default)]
pub struct CampaignWork {
    state: Arc<Mutex<State>>,
    admission: Arc<tokio::sync::Mutex<()>>,
}

/// One registered piece of campaign work, finished when it drops.
#[derive(Debug)]
pub struct CampaignWorkGuard {
    state: Arc<Mutex<State>>,
    campaign_id: String,
}

impl Drop for CampaignWorkGuard {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        match state.counts.get(&self.campaign_id).copied() {
            Some(count) if count > 1 => {
                state.counts.insert(self.campaign_id.clone(), count - 1);
            }
            _ => {
                state.counts.remove(&self.campaign_id);
                // The campaign is idle again.
                crate::display_changes::bump_campaign();
            }
        }
    }
}

/// One player action's direct work: when it drops, the campaign stops resolving a player action,
/// then its campaign work finishes.
#[derive(Debug)]
pub struct DirectActionGuard {
    _work: CampaignWorkGuard,
    state: Arc<Mutex<State>>,
    campaign_id: String,
}

impl Drop for DirectActionGuard {
    fn drop(&mut self) {
        // The work guard drops after this, finishing the campaign work.
        self.state.lock().unwrap_or_else(PoisonError::into_inner).direct_actions.remove(&self.campaign_id);
    }
}

/// One reserved campaign transition, released when it drops.
#[derive(Debug)]
pub struct TransitionGuard {
    state: Arc<Mutex<State>>,
    campaign_id: String,
}

impl Drop for TransitionGuard {
    fn drop(&mut self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.transitions.remove(&self.campaign_id);
        crate::display_changes::bump_campaign();
    }
}

impl CampaignWork {
    /// Refused while a player action resolves, while a package transition is reserved or when the
    /// campaign is not active; `lifecycle` reads the campaign's lifecycle.
    pub async fn begin<F, Fut>(&self, campaign_id: &str, lifecycle: F) -> StoreResult<CampaignWorkGuard>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = StoreResult<LifecycleState>>,
    {
        let _admission = self.admission.lock().await;
        self.begin_admitted(campaign_id, lifecycle).await
    }

    /// Begin campaign work with the admission lock already held.
    async fn begin_admitted<F, Fut>(&self, campaign_id: &str, lifecycle: F) -> StoreResult<CampaignWorkGuard>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = StoreResult<LifecycleState>>,
    {
        if validate_authority_identity(campaign_id, "Campaign identity", false).is_err() {
            return Err(rejected("Campaign authority identity is invalid", "invalid_authority_identity"));
        }
        {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.direct_actions.contains(campaign_id) {
                return Err(rejected("A player action is still resolving", "direct_action_in_progress"));
            }
            if state.transitions.contains(campaign_id) {
                return Err(rejected(
                    "Campaign package transition blocks new work",
                    "package_transition_in_progress",
                ));
            }
        }
        if lifecycle().await? != LifecycleState::Active {
            return Err(rejected("Campaign lifecycle blocks new work", "lifecycle_inactive"));
        }
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let count = state.counts.entry(campaign_id.to_owned()).or_insert(0);
        *count += 1;
        if *count == 1 {
            // The campaign is busy.
            crate::display_changes::bump_campaign();
        }
        Ok(CampaignWorkGuard { state: Arc::clone(&self.state), campaign_id: campaign_id.to_owned() })
    }

    /// Register work that gives way: it counts as no work, and a player's action or a transition calls
    /// `stop`. `None` while one of those is under way, or when the campaign is not active.
    pub async fn begin_yielding<F, Fut>(
        &self,
        campaign_id: &str,
        lifecycle: F,
        stop: Arc<dyn Fn() + Send + Sync>,
    ) -> StoreResult<Option<YieldingWork>>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = StoreResult<LifecycleState>>,
    {
        // Held to the end, so no action or transition is admitted without seeing this work.
        let _admission = self.admission.lock().await;
        {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            if state.direct_actions.contains(campaign_id) || state.transitions.contains(campaign_id) {
                return Ok(None);
            }
        }
        if lifecycle().await? != LifecycleState::Active {
            return Ok(None);
        }
        let work = Arc::new(Yielding { stopped: AtomicBool::new(false), stop, saving: Arc::default() });
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .yielding
            .entry(campaign_id.to_owned())
            .or_default()
            .push(Arc::clone(&work));
        Ok(Some(YieldingWork {
            registered: Arc::new(Registered {
                state: Arc::clone(&self.state),
                campaign_id: campaign_id.to_owned(),
                work,
            }),
        }))
    }

    /// The admission lock, with every work that gives way stopped and none of its saves under way. A save
    /// takes the admission lock itself, so it is waited for before the lock is taken. `refusal` answers
    /// when a save outlasts [`YIELDING_SAVE_TIMEOUT`].
    async fn admission_over_yielding(
        &self,
        campaign_id: &str,
        refusal: &str,
    ) -> StoreResult<tokio::sync::MutexGuard<'_, ()>> {
        let yielding = || {
            let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.yielding.get(campaign_id).cloned().unwrap_or_default()
        };
        let deadline = tokio::time::Instant::now() + YIELDING_SAVE_TIMEOUT;
        loop {
            let running = yielding();
            for work in &running {
                if !work.stopped.swap(true, Ordering::SeqCst) {
                    (work.stop)();
                }
            }
            for work in &running {
                if tokio::time::timeout_at(deadline, work.saving.lock()).await.is_err() {
                    return Err(rejected(refusal, "campaign_work_in_progress"));
                }
            }
            let admission = self.admission.lock().await;
            // Work registered while the saves were waited for is stopped in the next round.
            if yielding().iter().all(|work| work.stopped.load(Ordering::SeqCst)) {
                return Ok(admission);
            }
        }
    }

    /// A player click is admitted only while the campaign is idle (no queueing behind GM work and
    /// no interrupting it; work that gives way is stopped), as campaign work that also marks the campaign as resolving a player
    /// action, so new campaign work is refused until it ends.
    pub async fn begin_direct_action<F, Fut>(
        &self,
        campaign_id: &str,
        lifecycle: F,
    ) -> StoreResult<DirectActionGuard>
    where
        F: FnOnce() -> Fut,
        Fut: std::future::Future<Output = StoreResult<LifecycleState>>,
    {
        const BUSY: &str = "Player actions are unavailable while campaign work is running";
        // Held across the idle check and the admission.
        let _admission = self.admission_over_yielding(campaign_id, BUSY).await?;
        if self.count(campaign_id) != 0 {
            return Err(rejected(BUSY, "campaign_work_in_progress"));
        }
        let work = self.begin_admitted(campaign_id, lifecycle).await?;
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .direct_actions
            .insert(campaign_id.to_owned());
        Ok(DirectActionGuard {
            _work: work,
            state: Arc::clone(&self.state),
            campaign_id: campaign_id.to_owned(),
        })
    }

    /// Refused while another transition is reserved or while any work is registered on the
    /// campaign; it is never queued. Work that gives way is stopped. It takes the admission lock, as [`Self::begin`] does, so work
    /// cannot be admitted halfway through.
    pub async fn reserve_transition(&self, campaign_id: &str) -> StoreResult<TransitionGuard> {
        const BUSY: &str = "Campaign has active work; activation is not queued";
        let _admission = self.admission_over_yielding(campaign_id, BUSY).await?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if state.transitions.contains(campaign_id) {
            return Err(rejected("Campaign package transition is already in progress", "command_rejected"));
        }
        if state.counts.get(campaign_id).copied().unwrap_or(0) != 0 {
            return Err(rejected(BUSY, "campaign_work_in_progress"));
        }
        state.transitions.insert(campaign_id.to_owned());
        crate::display_changes::bump_campaign();
        Ok(TransitionGuard { state: Arc::clone(&self.state), campaign_id: campaign_id.to_owned() })
    }

    /// Refused while a package transition is reserved for the campaign.
    pub fn ensure_not_transitioning(&self, campaign_id: &str) -> StoreResult<()> {
        if self.state.lock().unwrap_or_else(PoisonError::into_inner).transitions.contains(campaign_id) {
            return Err(rejected(
                "Campaign package transition blocks admission",
                "package_transition_in_progress",
            ));
        }
        Ok(())
    }

    /// How much work is registered on a campaign.
    pub fn count(&self, campaign_id: &str) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .counts
            .get(campaign_id)
            .copied()
            .unwrap_or(0)
    }

    /// Whether anything holds a campaign's work, which turns the player's buttons off: work
    /// registered on it, or a reserved transition.
    pub fn busy(&self, campaign_id: &str) -> bool {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.counts.contains_key(campaign_id) || state.transitions.contains(campaign_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    async fn active() -> StoreResult<LifecycleState> {
        Ok(LifecycleState::Active)
    }

    /// Work that gives way, and how often it was told to stop.
    async fn yielding(work: &CampaignWork) -> (YieldingWork, Arc<AtomicUsize>) {
        let stops = Arc::new(AtomicUsize::new(0));
        let told = Arc::clone(&stops);
        let stop: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            told.fetch_add(1, Ordering::SeqCst);
        });
        (work.begin_yielding("campaign", active, stop).await.unwrap().expect("it begins"), stops)
    }

    #[tokio::test]
    async fn a_player_action_stops_work_that_gives_way() {
        let work = CampaignWork::default();
        let (first, stops) = yielding(&work).await;
        assert!(!work.busy("campaign"), "the player's buttons stay on");
        assert_eq!(work.count("campaign"), 0);
        let action = work.begin_direct_action("campaign", active).await.expect("the press goes through");
        assert_eq!(stops.load(Ordering::SeqCst), 1);
        assert!(first.leave_to_save().await.is_none(), "stopped work saves nothing");
        let none = work.begin_yielding("campaign", active, Arc::new(|| {})).await.unwrap();
        assert!(none.is_none(), "it does not begin during the action");
        drop(action);
        drop(first);
        assert!(work.state.lock().unwrap().yielding.is_empty(), "nothing stays registered");
        let (_second, _) = yielding(&work).await;
    }

    #[tokio::test]
    async fn a_transition_stops_work_that_gives_way_and_another_campaign_does_not() {
        let work = CampaignWork::default();
        let (_yielding, stops) = yielding(&work).await;
        drop(work.begin_direct_action("another", active).await.unwrap());
        assert_eq!(stops.load(Ordering::SeqCst), 0);
        let _transition = work.reserve_transition("campaign").await.expect("the change goes through");
        assert_eq!(stops.load(Ordering::SeqCst), 1);
        let none = work.begin_yielding("campaign", active, Arc::new(|| {})).await.unwrap();
        assert!(none.is_none(), "it does not begin during the change");
    }

    /// The save takes the campaign's work itself, as a message does, so a press that waited for it with
    /// the admission lock held would never end.
    #[tokio::test]
    async fn a_player_action_waits_for_a_save_under_way() {
        let work = CampaignWork::default();
        let (giving_way, _) = yielding(&work).await;
        let leave = giving_way.leave_to_save().await.expect("nothing stopped it");
        let pressed = work.clone();
        let press = tokio::spawn(async move { pressed.begin_direct_action("campaign", active).await });
        while !giving_way.registered.work.stopped.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        let saving = work.begin("campaign", active).await.expect("the save goes on");
        assert!(!press.is_finished(), "the press waits");
        drop(saving);
        drop(leave);
        press.await.unwrap().expect("then it goes through");
    }

    #[tokio::test(start_paused = true)]
    async fn a_save_that_never_ends_is_waited_for_only_so_long() {
        let work = CampaignWork::default();
        let (giving_way, _) = yielding(&work).await;
        let _leave = giving_way.leave_to_save().await;
        let before = tokio::time::Instant::now();
        let refused = work.begin_direct_action("campaign", active).await.expect_err("it is refused");
        assert_eq!(refused.rejection().unwrap().code, "campaign_work_in_progress");
        assert_eq!(before.elapsed().as_secs(), YIELDING_SAVE_TIMEOUT.as_secs());
        assert!(!work.busy("campaign"), "and the button stays on");
    }
}
