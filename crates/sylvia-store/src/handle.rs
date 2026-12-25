//! The store thread: one dedicated thread owns the [`AuthorityStore`] and every SQLite
//! connection it opens, and runs requests one at a time from a channel. That keeps the
//! single-writer behaviour the store relies on, while the rest of the owner stays on
//! tokio and awaits replies.

use crate::authority_store::AuthorityStore;
use crate::error::{StoreError, StoreResult};
use crate::lanes::OwnerLanes;
use std::sync::mpsc;
#[cfg(not(target_family = "wasm"))]
use std::thread::JoinHandle;

type Job = Box<dyn FnOnce(&mut AuthorityStore) + Send>;

/// Where jobs run. A browser page has no threads, so there each job runs as it is sent.
#[derive(Debug, Clone)]
struct Jobs {
    #[cfg(not(target_family = "wasm"))]
    sender: mpsc::Sender<Job>,
    #[cfg(target_family = "wasm")]
    store: std::sync::Arc<std::sync::Mutex<AuthorityStore>>,
}

impl Jobs {
    #[cfg(not(target_family = "wasm"))]
    fn send(&self, job: Job) -> StoreResult<()> {
        self.sender.send(job).map_err(|_| StoreError::Other(STORE_STOPPED.into()))
    }

    #[cfg(target_family = "wasm")]
    fn send(&self, job: Job) -> StoreResult<()> {
        let mut store = self.store.lock().map_err(|_| StoreError::Other(STORE_STOPPED.into()))?;
        job(&mut store);
        Ok(())
    }
}

/// The store thread is gone (it panicked or was shut down).
pub const STORE_STOPPED: &str = "SQLite authority store thread has stopped";

/// A cloneable handle to the store thread. The owner's dispatch context holds one. Its clones
/// share the owner's lanes ([`OwnerLanes`]).
#[derive(Debug, Clone)]
pub struct StoreHandle {
    jobs: Jobs,
    lanes: OwnerLanes,
    narration: std::sync::Arc<crate::narration::NarrationState>,
    tool_cache: std::sync::Arc<crate::tool_cache::ToolCache>,
    lifecycle: std::sync::Arc<crate::owner_lifecycle::OwnerLifecycle>,
    damage: std::sync::Arc<crate::set_aside::DamageWatch>,
}

/// Joins the store thread; returned once by [`StoreHandle::spawn`].
#[derive(Debug)]
pub struct StoreThread {
    #[cfg(not(target_family = "wasm"))]
    thread: Option<JoinHandle<()>>,
}

impl StoreHandle {
    /// Open the store with `open` in a browser page, which has no threads: requests run on the
    /// caller.
    #[cfg(target_family = "wasm")]
    pub fn spawn<F>(open: F) -> StoreResult<(Self, StoreThread)>
    where
        F: FnOnce() -> StoreResult<AuthorityStore> + Send + 'static,
    {
        let mut store = open()?;
        let tool_cache = std::sync::Arc::<crate::tool_cache::ToolCache>::default();
        store.share_tool_cache(std::sync::Arc::clone(&tool_cache));
        let damage = store.damage_watch();
        let handle = Self {
            jobs: Jobs { store: std::sync::Arc::new(std::sync::Mutex::new(store)) },
            lanes: OwnerLanes::default(),
            narration: std::sync::Arc::default(),
            tool_cache,
            lifecycle: std::sync::Arc::default(),
            damage,
        };
        Ok((handle, StoreThread {}))
    }

    /// Start the store thread and open the store on it with `open`. Returns once opening has
    /// finished, with its error if it failed (the thread then exits).
    #[cfg(not(target_family = "wasm"))]
    pub fn spawn<F>(open: F) -> StoreResult<(Self, StoreThread)>
    where
        F: FnOnce() -> StoreResult<AuthorityStore> + Send + 'static,
    {
        let (jobs, receiver) = mpsc::channel::<Job>();
        let tool_cache = std::sync::Arc::<crate::tool_cache::ToolCache>::default();
        let shared = std::sync::Arc::clone(&tool_cache);
        let (opened, opened_receiver) =
            mpsc::sync_channel::<StoreResult<std::sync::Arc<crate::set_aside::DamageWatch>>>(1);
        let thread = std::thread::Builder::new()
            .name("sylvia-store".into())
            .spawn(move || {
                let mut store = match open() {
                    Ok(mut store) => {
                        store.share_tool_cache(shared);
                        let _ = opened.send(Ok(store.damage_watch()));
                        store
                    }
                    Err(error) => {
                        let _ = opened.send(Err(error));
                        return;
                    }
                };
                while let Ok(job) = receiver.recv() {
                    job(&mut store);
                }
                store.close();
            })
            .map_err(StoreError::from)?;
        match opened_receiver.recv() {
            Ok(Ok(damage)) => {
                let handle = Self {
                    jobs: Jobs { sender: jobs },
                    lanes: OwnerLanes::default(),
                    narration: std::sync::Arc::default(),
                    tool_cache,
                    lifecycle: std::sync::Arc::default(),
                    damage,
                };
                Ok((handle, StoreThread { thread: Some(thread) }))
            }
            Ok(Err(error)) => {
                let _ = thread.join();
                Err(error)
            }
            Err(_) => {
                let _ = thread.join();
                Err(StoreError::Other(STORE_STOPPED.into()))
            }
        }
    }

    /// The owner's live narration and admin audit state, shared by every clone.
    pub fn narration(&self) -> &crate::narration::NarrationState {
        &self.narration
    }

    /// The owner's package tool caches, the same
    /// ones the store thread's [`AuthorityStore::tool_cache`] holds.
    pub fn tool_cache(&self) -> &crate::tool_cache::ToolCache {
        &self.tool_cache
    }

    /// The owner's own lifecycle and active operations, shared by every clone.
    pub fn lifecycle(&self) -> &std::sync::Arc<crate::owner_lifecycle::OwnerLifecycle> {
        &self.lifecycle
    }

    /// The damaged campaigns put to one side, and whether store work has met damage since.
    pub fn damage(&self) -> &crate::set_aside::DamageWatch {
        &self.damage
    }

    /// The owner's lane registries: the owner's lanes and the session lanes.
    pub fn lanes(&self) -> &OwnerLanes {
        &self.lanes
    }

    /// Run `operation` on the store thread and await its result.
    pub async fn call<R, F>(&self, operation: F) -> StoreResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut AuthorityStore) -> StoreResult<R> + Send + 'static,
    {
        let (reply, receiver) = tokio::sync::oneshot::channel();
        self.jobs.send(Box::new(move |store| {
            let _ = reply.send(operation(store));
        }))?;
        let result = receiver.await.map_err(|_| StoreError::Other(STORE_STOPPED.into()))?;
        self.damage.meet(&result);
        result
    }

    /// Run `operation` on the store thread and block until it finishes. For callers outside
    /// the tokio runtime (startup, tests, tools).
    pub fn call_blocking<R, F>(&self, operation: F) -> StoreResult<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut AuthorityStore) -> StoreResult<R> + Send + 'static,
    {
        let (reply, receiver) = mpsc::sync_channel(1);
        self.jobs.send(Box::new(move |store| {
            let _ = reply.send(operation(store));
        }))?;
        let result = receiver.recv().map_err(|_| StoreError::Other(STORE_STOPPED.into()))?;
        self.damage.meet(&result);
        result
    }
}

impl StoreThread {
    /// Wait for the store thread to finish. It finishes once every [`StoreHandle`] clone has
    /// been dropped; the store is then closed and its owner lock released.
    #[cfg(not(target_family = "wasm"))]
    pub fn join(mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }

    /// Nothing to wait for: a browser page has no store thread.
    #[cfg(target_family = "wasm")]
    pub fn join(self) {}
}
