//! Lanes: the owner's in-process per-key work locks.
//!
//! There are two registries, created on first use and never pruned: the owner's, keyed by campaign
//! id and by `builder-chat:<session id>`, and the sessions', keyed by session id ([`OwnerLanes`]).
//!
//! A lane is a `tokio::sync::Mutex`, so its [`LaneGuard`] is owned, `Send` and can be held across
//! `.await`. Acquisition is async ([`LaneRegistry::acquire`]), non-blocking
//! ([`LaneRegistry::try_acquire`]) or thread-blocking for callers outside the runtime
//! ([`LaneRegistry::acquire_blocking`]).
//!
//! **Re-entrancy.** A holder that takes its own lane again must not wait. A tokio mutex has no
//! owning thread, so re-acquiring would deadlock. A holder re-enters one of three ways, each only
//! at the nested acquisitions listed below:
//! - the caller passes the guard it holds down as proof ([`LaneRegistry::acquire_unless_held`],
//!   [`LaneGuard::is_for`]);
//! - the caller runs its body under a task-local mark ([`crate::reentry`]), for the action
//!   sequences' closures;
//! - the lane remembers who holds it, the tokio task or, for code outside any task (a `block_on`
//!   body or a plain thread), the thread, and [`LaneRegistry::acquire_reentrant`] reuses it for
//!   that holder, as a reentrant lock reuses its owning thread. This serves a lane held as a value
//!   across the holder's own code (`builder_session_work`'s `HeldSession`), where no body can be
//!   wrapped. A nested call must run on the holder's task: a spawned task or `spawn_blocking` is
//!   another task and waits, and a guard moved to another task keeps the task that took it as its
//!   holder.
//!
//! These are the nested acquisitions, found by following calls from every lane holder:
//!
//! 1. An action sequence's compose step holds the campaign lane and runs the sequence, which takes
//!    it again.
//! 2. Running a sequence holds the campaign lane and may read the queue (the recovery path), which
//!    takes the queue's campaign lane. That key is checked against the held campaign only after the
//!    read, so it may differ: `acquire_unless_held` reuses the guard only when the key matches, and
//!    otherwise takes the other lane.
//! 3. Running a sequence executes a player action in owned work, which takes the command's campaign
//!    lane again.
//! 4. Builder session work holds `builder-chat:<id>` for a campaign-less Builder chat while its
//!    holder runs. Its holders (the Builder turn and its persist callback, a Builder session's
//!    compaction, and source ingestion) append messages through session campaign work, which takes
//!    the same lane again. Both take that lane with [`LaneRegistry::acquire_reentrant`], so every
//!    user of session campaign work (message appends, reasoning updates, canonical references and
//!    the rest) re-enters on the holding task, with no held guard passed.
//!
//! The session registry has no nested acquisition: session operations take their lane and call
//! only the store, and nothing else takes session lanes. Deleting or
//! archiving a Builder chat takes `builder-chat:<id>` non-blocking; nothing calls either while
//! holding that lane, so [`LaneRegistry::try_acquire`] does not re-enter. Cases 1 to 3 (the
//! action-sequence family) re-enter through [`crate::reentry`]; case 4 through
//! [`LaneRegistry::acquire_reentrant`].

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::{Mutex as LaneLock, OwnedMutexGuard};

#[derive(Default)]
struct Lanes {
    lanes: Mutex<HashMap<String, Arc<LaneLock<()>>>>,
    /// Who holds each lane while a guard holds it (an `RLock`'s owner); a free lane has no entry.
    holders: Mutex<HashMap<String, Holder>>,
}

/// An `RLock` owner: the current tokio task, or the current thread outside any task.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Holder {
    Task(tokio::task::Id),
    Thread(std::thread::ThreadId),
}

impl Holder {
    fn current() -> Self {
        match tokio::task::try_id() {
            Some(task) => Self::Task(task),
            None => Self::Thread(std::thread::current().id()),
        }
    }
}

/// A registry of per-key lanes. Clones are cheap and share the same lanes.
#[derive(Clone, Default)]
pub struct LaneRegistry {
    lanes: Arc<Lanes>,
}

impl std::fmt::Debug for LaneRegistry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let count = self.lanes.lanes.lock().unwrap_or_else(PoisonError::into_inner).len();
        formatter.debug_struct("LaneRegistry").field("lanes", &count).finish()
    }
}

/// A held lane. Dropping it releases the lane, unless it re-entered a lane its task already held
/// ([`LaneRegistry::acquire_reentrant`]): that one releases nothing.
pub struct LaneGuard {
    lanes: Arc<Lanes>,
    key: String,
    /// The lock and who was recorded as its holder; `None` for a re-entered lane.
    held: Option<(OwnedMutexGuard<()>, Holder)>,
}

impl Drop for LaneGuard {
    fn drop(&mut self) {
        // The holder entry goes before the lock is released (the field drops after this).
        if let Some((_, holder)) = &self.held {
            let mut holders = self.lanes.holders.lock().unwrap_or_else(PoisonError::into_inner);
            if holders.get(&self.key) == Some(holder) {
                holders.remove(&self.key);
            }
        }
    }
}

impl std::fmt::Debug for LaneGuard {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("LaneGuard").field("key", &self.key).finish()
    }
}

impl LaneGuard {
    /// The key of the held lane.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Whether this guard holds `key` in `registry`: the proof a caller re-entering a lane
    /// passes down in place of re-acquiring it.
    pub fn is_for(&self, registry: &LaneRegistry, key: &str) -> bool {
        Arc::ptr_eq(&self.lanes, &registry.lanes) && self.key == key
    }
}

/// A lane a caller holds for one piece of work: either the guard its caller already held (a
/// re-entry), or one it took itself.
#[derive(Debug)]
pub enum LaneHold<'held> {
    /// The caller's guard, reused.
    Reused(&'held LaneGuard),
    /// Taken here; released when this is dropped.
    Acquired(LaneGuard),
}

impl LaneHold<'_> {
    /// The guard either way.
    pub fn guard(&self) -> &LaneGuard {
        match self {
            Self::Reused(guard) => guard,
            Self::Acquired(guard) => guard,
        }
    }
}

impl LaneRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// The key's lane, created on first use and kept.
    fn lane(&self, key: &str) -> Arc<LaneLock<()>> {
        let mut lanes = self.lanes.lanes.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(lanes.entry(key.to_owned()).or_default())
    }

    fn guard(&self, key: &str, held: OwnedMutexGuard<()>) -> LaneGuard {
        let holder = Holder::current();
        self.lanes.holders.lock().unwrap_or_else(PoisonError::into_inner).insert(key.to_owned(), holder);
        LaneGuard { lanes: Arc::clone(&self.lanes), key: key.to_owned(), held: Some((held, holder)) }
    }

    /// Whether the current tokio task (or, outside any task, the current thread) holds `key`,
    /// however it took it.
    pub fn held_by_current_task(&self, key: &str) -> bool {
        self.lanes.holders.lock().unwrap_or_else(PoisonError::into_inner).get(key) == Some(&Holder::current())
    }

    /// When the current tokio task (or, outside any task, the current thread) already holds the
    /// lane, a guard that releases nothing; otherwise [`LaneRegistry::acquire`].
    pub async fn acquire_reentrant(&self, key: &str) -> LaneGuard {
        if self.held_by_current_task(key) {
            return LaneGuard { lanes: Arc::clone(&self.lanes), key: key.to_owned(), held: None };
        }
        self.acquire(key).await
    }

    /// `with _lane(key):`, waiting for the lane.
    pub async fn acquire(&self, key: &str) -> LaneGuard {
        let held = self.lane(key).lock_owned().await;
        self.guard(key, held)
    }

    /// The lane if it is free now, else `None`.
    pub fn try_acquire(&self, key: &str) -> Option<LaneGuard> {
        let held = self.lane(key).try_lock_owned().ok()?;
        Some(self.guard(key, held))
    }

    /// `with _lane(key):` for a caller on a plain thread, blocking it until the lane is free.
    /// It panics if called from within an async runtime, like `blocking_lock`.
    pub fn acquire_blocking(&self, key: &str) -> LaneGuard {
        let held = self.lane(key).blocking_lock_owned();
        self.guard(key, held)
    }

    /// Reuse `held` when it is this registry's lane for `key`, else wait for the lane.
    pub async fn acquire_unless_held<'held>(
        &self,
        held: Option<&'held LaneGuard>,
        key: &str,
    ) -> LaneHold<'held> {
        match held {
            Some(guard) if guard.is_for(self, key) => LaneHold::Reused(guard),
            _ => LaneHold::Acquired(self.acquire(key).await),
        }
    }
}

/// The owner's two lane registries and its campaign work registry, which every clone of the
/// store handle shares.
#[derive(Debug, Clone, Default)]
pub struct OwnerLanes {
    /// Campaign ids and `builder-chat:<session id>`.
    pub owner: LaneRegistry,
    /// Session ids.
    pub sessions: LaneRegistry,
    /// Campaign work counts and reservations ([`crate::work`]).
    pub work: crate::work::CampaignWork,
    pub ready_campaigns: ReadyCampaignFence,
}

/// Prepared-start identities refused without creating a campaign, under their own lock. Never
/// evicted while the owner lives.
#[derive(Debug, Clone, Default)]
pub struct ReadyCampaignFence {
    pub(crate) rejected: Arc<LaneLock<BTreeSet<String>>>,
}

/// The owner lane of a standalone Builder chat.
pub fn builder_chat_lane(session_id: &str) -> String {
    format!("builder-chat:{session_id}")
}
