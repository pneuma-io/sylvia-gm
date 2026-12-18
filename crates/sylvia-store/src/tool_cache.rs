//! The owner's package tool caches, under one lock: one instance per owner, shared by
//! [`crate::StoreHandle::tool_cache`] and the store thread's [`crate::AuthorityStore::tool_cache`].
//!
//! Each materialized tool is kept, keyed by its exact package identity and tool name, for the
//! owner's lifetime (unbounded), with the verified runtime bytes of the last 16 package
//! identities read (the oldest dropped first). Package identities are immutable, so a cached tool
//! is the one a fresh
//! materialization would give. The tools are `sylvia-app`'s `CatalogTool`s, held here as
//! [`Arc<dyn Any + Send + Sync>`] because this crate cannot name them.
//!
//! The parsed tool declarations and manifests of the last 16 package identities read are kept
//! the same way: an identity's stored rows never change, so a kept read is the one a fresh read
//! would give. So are the player UI surfaces of the last 16 exact package locks: they are worked
//! out from the lock's packages and capabilities alone.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_base::JsonMap;
use sylvia_domain::authority::PackageLock;
use sylvia_domain::package_library::{PackageManifest, ToolDeclaration};

/// A tool's exact identity.
pub type ToolIdentity = (String, String, String, String);

/// A package's exact identity.
pub type PackageIdentity = (String, String, String);

/// How many packages' runtime bytes are kept (`len(self._runtime_payloads) >= 16`).
pub const RUNTIME_PAYLOADS_KEPT: usize = 16;

/// How many packages' parsed declarations, and how many parsed manifests, are kept.
pub const PACKAGE_READS_KEPT: usize = 16;

/// What the tool cache lock guards.
#[derive(Default)]
pub struct ToolCacheInner {
    pub tools: HashMap<ToolIdentity, Arc<dyn Any + Send + Sync>>,
    /// Verified runtime bytes by package identity, oldest first.
    pub runtime_payloads: VecDeque<(PackageIdentity, Arc<Vec<u8>>)>,
    /// Each package's tool declarations in their stored order, by package identity, oldest first.
    pub declarations: VecDeque<(PackageIdentity, Arc<Vec<Arc<ToolDeclaration>>>)>,
    /// Parsed manifests by package identity, oldest first.
    pub manifests: VecDeque<(PackageIdentity, Arc<PackageManifest>)>,
    /// Each exact package lock's player UI surfaces, oldest first.
    pub player_surfaces: VecDeque<(PackageLock, Arc<Vec<JsonMap>>)>,
}

/// The kept value for `identity`, if any.
fn kept<T>(list: &VecDeque<(PackageIdentity, Arc<T>)>, identity: &PackageIdentity) -> Option<Arc<T>> {
    list.iter().find(|(known, _)| known == identity).map(|(_, value)| Arc::clone(value))
}

/// Keep `value` for `identity`, dropping the oldest when `PACKAGE_READS_KEPT` are kept.
fn keep<T>(list: &mut VecDeque<(PackageIdentity, Arc<T>)>, identity: PackageIdentity, value: Arc<T>) {
    if list.iter().any(|(known, _)| *known == identity) {
        return;
    }
    if list.len() >= PACKAGE_READS_KEPT {
        list.pop_front();
    }
    list.push_back((identity, value));
}

impl std::fmt::Debug for ToolCacheInner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ToolCacheInner")
            .field("tools", &self.tools.len())
            .field("runtime_payloads", &self.runtime_payloads.len())
            .field("declarations", &self.declarations.len())
            .field("manifests", &self.manifests.len())
            .field("player_surfaces", &self.player_surfaces.len())
            .finish()
    }
}

impl ToolCacheInner {
    pub fn runtime_payload(&self, identity: &PackageIdentity) -> Option<Arc<Vec<u8>>> {
        self.runtime_payloads.iter().find(|(known, _)| known == identity).map(|(_, bytes)| Arc::clone(bytes))
    }

    /// Keep one package's verified runtime bytes, dropping the oldest when 16 are kept.
    pub fn keep_runtime_payload(&mut self, identity: PackageIdentity, bytes: Arc<Vec<u8>>) {
        if self.runtime_payloads.len() >= RUNTIME_PAYLOADS_KEPT {
            self.runtime_payloads.pop_front();
        }
        self.runtime_payloads.push_back((identity, bytes));
    }

    pub fn kept_declarations(&self, identity: &PackageIdentity) -> Option<Arc<Vec<Arc<ToolDeclaration>>>> {
        kept(&self.declarations, identity)
    }

    pub fn keep_declarations(
        &mut self,
        identity: PackageIdentity,
        declarations: Arc<Vec<Arc<ToolDeclaration>>>,
    ) {
        keep(&mut self.declarations, identity, declarations);
    }

    pub fn kept_manifest(&self, identity: &PackageIdentity) -> Option<Arc<PackageManifest>> {
        kept(&self.manifests, identity)
    }

    pub fn keep_manifest(&mut self, identity: PackageIdentity, manifest: Arc<PackageManifest>) {
        keep(&mut self.manifests, identity, manifest);
    }

    pub fn kept_player_surfaces(&self, lock: &PackageLock) -> Option<Arc<Vec<JsonMap>>> {
        self.player_surfaces.iter().find(|(known, _)| known == lock).map(|(_, surfaces)| Arc::clone(surfaces))
    }

    /// Keep one lock's player UI surfaces, dropping the oldest when `PACKAGE_READS_KEPT` are kept.
    pub fn keep_player_surfaces(&mut self, lock: PackageLock, surfaces: Arc<Vec<JsonMap>>) {
        if self.player_surfaces.iter().any(|(known, _)| *known == lock) {
            return;
        }
        if self.player_surfaces.len() >= PACKAGE_READS_KEPT {
            self.player_surfaces.pop_front();
        }
        self.player_surfaces.push_back((lock, surfaces));
    }
}

/// The owner's tool caches, under one lock.
#[derive(Debug, Default)]
pub struct ToolCache {
    inner: Mutex<ToolCacheInner>,
}

impl ToolCache {
    /// Run `f` under the lock, held through a whole materialization so a tool is built at most
    /// once.
    pub fn with<R>(&self, f: impl FnOnce(&mut ToolCacheInner) -> R) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        f(&mut inner)
    }
}
