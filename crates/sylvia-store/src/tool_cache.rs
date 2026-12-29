//! The owner's package tool caches, under one lock: one instance per owner, shared by
//! [`crate::StoreHandle::tool_cache`] and the store thread's [`crate::AuthorityStore::tool_cache`].
//!
//! Each materialized tool is kept with its package's verified runtime bytes, by exact package
//! identity and tool name, for the packages used last ([`let_go_of_oldest`] says how many). A tool
//! holds its package's whole parsed rules, many times the size of their source, so a package goes
//! with everything kept of it. Package identities are immutable, so a cached tool is the one a
//! fresh materialization would give. The tools are `sylvia-app`'s `CatalogTool`s, held here as
//! [`Arc<dyn Any + Send + Sync>`] because this crate cannot name them.
//!
//! The parsed tool declarations and manifests of the last 16 package identities read are kept too,
//! until their package's rules are let go: an identity's stored rows never change, so a kept read is
//! the one a fresh read would give.

use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_base::JsonMap;
use sylvia_domain::package_library::{PackageManifest, ToolDeclaration};

/// A package's exact identity.
pub type PackageIdentity = (String, String, String);

/// Where a package's rules say a character's state is, as they write it; `None` when they don't say.
pub type StateReference = Option<JsonMap>;

/// How many packages' rules are kept at most, however small they are.
pub const KEPT_RULES_LIMIT: usize = 16;

/// How many bytes of source the kept rules have together at most. Parsed and prepared, rules take
/// about twenty times the memory of their source. It has room for two of the largest runtimes Sylvia
/// accepts (`sylvia-app` checks that): an update's preview, and a campaign beside the newest rules,
/// use two versions at once.
pub const KEPT_RULES_BYTE_BUDGET: usize = 64 * 1024 * 1024;

/// Take the least recently used (the first) out of `kept` until it is within [`KEPT_RULES_LIMIT`]
/// and [`KEPT_RULES_BYTE_BUDGET`], where `source` gives an entry's bytes of source. The newest
/// always stays, whatever its size. Returns what was taken out, so that its memory can be freed
/// after a lock is let go; whoever is still using one keeps it alive.
pub fn let_go_of_oldest<T>(kept: &mut Vec<T>, source: impl Fn(&T) -> usize) -> Vec<T> {
    let mut bytes: usize = kept.iter().map(&source).sum();
    let mut gone = 0;
    while kept.len() - gone > 1 && (kept.len() - gone > KEPT_RULES_LIMIT || bytes > KEPT_RULES_BYTE_BUDGET) {
        bytes -= source(&kept[gone]);
        gone += 1;
    }
    kept.drain(..gone).collect()
}

/// How many packages' parsed declarations, and how many parsed manifests, are kept.
pub const PACKAGE_READS_KEPT: usize = 16;

/// What the tool cache lock guards.
#[derive(Default)]
pub struct ToolCacheInner {
    /// The packages whose rules are kept, least recently used first.
    packages: Vec<KeptPackage>,
    /// Packages just let go, which [`ToolCache::with`] frees once it has let go of the lock.
    gone: Vec<KeptPackage>,
    /// Where each package's rules say a character's state is, by package identity: a few words, kept
    /// so that a list of characters on many versions doesn't read every version's rules each time.
    state_references: HashMap<PackageIdentity, StateReference>,
    /// Each package's tool declarations in their stored order, by package identity, oldest first.
    pub declarations: VecDeque<(PackageIdentity, Arc<Vec<Arc<ToolDeclaration>>>)>,
    /// Parsed manifests by package identity, oldest first.
    pub manifests: VecDeque<(PackageIdentity, Arc<PackageManifest>)>,
}

/// One package's verified runtime bytes, and its tools materialized so far by name.
struct KeptPackage {
    identity: PackageIdentity,
    runtime: Arc<Vec<u8>>,
    tools: HashMap<String, Arc<dyn Any + Send + Sync>>,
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
            .field("tools", &self.kept_tools())
            .field("packages", &self.kept_packages())
            .field("state_references", &self.state_references.len())
            .field("declarations", &self.declarations.len())
            .field("manifests", &self.manifests.len())
            .finish()
    }
}

impl ToolCacheInner {
    /// The kept package, moved to most recently used.
    fn package(&mut self, identity: &PackageIdentity) -> Option<&mut KeptPackage> {
        let index = self.packages.iter().position(|kept| kept.identity == *identity)?;
        self.packages[index..].rotate_left(1);
        self.packages.last_mut()
    }

    pub fn runtime_payload(&mut self, identity: &PackageIdentity) -> Option<Arc<Vec<u8>>> {
        self.package(identity).map(|kept| Arc::clone(&kept.runtime))
    }

    /// Keep one package's verified runtime bytes, letting go of what [`let_go_of_oldest`] says: all
    /// that is kept of those packages goes with them.
    pub fn keep_runtime_payload(&mut self, identity: PackageIdentity, runtime: Arc<Vec<u8>>) {
        if self.package(&identity).is_some() {
            return;
        }
        self.packages.push(KeptPackage { identity, runtime, tools: HashMap::new() });
        for gone in let_go_of_oldest(&mut self.packages, |kept| kept.runtime.len()) {
            self.declarations.retain(|(known, _)| *known != gone.identity);
            self.manifests.retain(|(known, _)| *known != gone.identity);
            self.gone.push(gone);
        }
    }

    /// The package's kept tool called `name`.
    pub fn tool(&mut self, package: &PackageIdentity, name: &str) -> Option<Arc<dyn Any + Send + Sync>> {
        self.package(package)?.tools.get(name).cloned()
    }

    /// Keep a tool beside the runtime bytes it was materialized from, while those are kept.
    pub fn keep_tool(&mut self, package: &PackageIdentity, name: &str, tool: Arc<dyn Any + Send + Sync>) {
        if let Some(kept) = self.package(package) {
            kept.tools.insert(name.to_owned(), tool);
        }
    }

    /// How many tools are kept (for tests).
    pub fn kept_tools(&self) -> usize {
        self.packages.iter().map(|kept| kept.tools.len()).sum()
    }

    /// How many packages' rules are kept (for tests).
    pub fn kept_packages(&self) -> usize {
        self.packages.len()
    }

    /// Where the package's rules say a character's state is, when that was read before.
    pub fn state_reference(&self, package: &PackageIdentity) -> Option<StateReference> {
        self.state_references.get(package).cloned()
    }

    pub fn keep_state_reference(&mut self, package: PackageIdentity, reference: StateReference) {
        self.state_references.insert(package, reference);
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
}

/// The owner's tool caches, under one lock.
#[derive(Debug, Default)]
pub struct ToolCache {
    inner: Mutex<ToolCacheInner>,
}

impl ToolCache {
    /// Run `f` under the lock, held through a whole materialization so a tool is built at most
    /// once. What `f` lets go of is freed after the lock: a package's parsed rules take a moment.
    pub fn with<R>(&self, f: impl FnOnce(&mut ToolCacheInner) -> R) -> R {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let result = f(&mut inner);
        let gone = std::mem::take(&mut inner.gone);
        drop(inner);
        drop(gone);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LARGE: usize = 16 * 1024 * 1024;

    fn package(version: usize) -> PackageIdentity {
        ("test.rules".into(), version.to_string(), "0".repeat(64))
    }

    #[test]
    fn the_newest_stays_whatever_its_size() {
        let mut kept = vec![1, KEPT_RULES_BYTE_BUDGET + 1];
        assert_eq!(let_go_of_oldest(&mut kept, |bytes| *bytes), [1]);
        assert_eq!(kept, [KEPT_RULES_BYTE_BUDGET + 1]);
        assert!(let_go_of_oldest(&mut kept, |bytes| *bytes).is_empty());
        assert!(let_go_of_oldest(&mut Vec::<usize>::new(), |bytes| *bytes).is_empty());
    }

    #[test]
    fn small_rules_are_kept_by_number_and_large_ones_by_size() {
        let mut small = vec![1_usize; KEPT_RULES_LIMIT + 3];
        assert_eq!(let_go_of_oldest(&mut small, |bytes| *bytes).len(), 3);
        let mut large = vec![LARGE; 6];
        assert_eq!(let_go_of_oldest(&mut large, |bytes| *bytes).len(), 2);
    }

    #[test]
    fn a_package_goes_with_everything_kept_of_it() {
        let shared = ToolCache::default();
        let runtime = Arc::new(vec![0_u8; LARGE]);
        let tool: Arc<dyn Any + Send + Sync> = Arc::new("a tool holding its rules");
        for version in 0..4 {
            shared.with(|cache| {
                cache.keep_runtime_payload(package(version), Arc::clone(&runtime));
                cache.keep_declarations(package(version), Arc::default());
                cache.keep_tool(&package(version), "strike", Arc::clone(&tool));
            });
        }
        shared.with(|cache| {
            // Using the first again makes the second the one used longest ago.
            assert!(cache.tool(&package(0), "strike").is_some());
            cache.keep_runtime_payload(package(4), Arc::clone(&runtime));
            assert_eq!((cache.kept_packages(), cache.kept_tools()), (4, 3));
            assert!(cache.runtime_payload(&package(1)).is_none());
            assert!(
                cache.tool(&package(1), "strike").is_none() && cache.kept_declarations(&package(1)).is_none()
            );
            assert!(
                cache.tool(&package(0), "strike").is_some() && cache.kept_declarations(&package(0)).is_some()
            );
            // A tool is never kept without its package.
            cache.keep_tool(&package(1), "strike", Arc::clone(&tool));
            assert_eq!(cache.kept_tools(), 3);
        });
        assert_eq!(Arc::strong_count(&tool), 4, "nothing else holds the one let go");
    }

    /// A tool that notes, as it is freed, whether the cache could be read then.
    struct Freed {
        cache: std::sync::Weak<ToolCache>,
        readable: Arc<Mutex<Vec<bool>>>,
    }

    impl Drop for Freed {
        fn drop(&mut self) {
            if let Some(cache) = self.cache.upgrade() {
                self.readable.lock().unwrap().push(cache.inner.try_lock().is_ok());
            }
        }
    }

    #[test]
    fn a_package_is_freed_while_others_can_read() {
        let cache = Arc::new(ToolCache::default());
        let readable = Arc::new(Mutex::new(Vec::new()));
        let runtime = Arc::new(vec![0_u8; KEPT_RULES_BYTE_BUDGET]);
        let tool = Freed { cache: Arc::downgrade(&cache), readable: Arc::clone(&readable) };
        cache.with(|cache| {
            cache.keep_runtime_payload(package(0), Arc::clone(&runtime));
            cache.keep_tool(&package(0), "strike", Arc::new(tool));
        });
        assert!(readable.lock().unwrap().is_empty());
        cache.with(|cache| cache.keep_runtime_payload(package(1), runtime));
        assert_eq!(*readable.lock().unwrap(), [true]);
    }
}
