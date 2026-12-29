//! An exact published manifest's parse, reused by its exact canonical text.
//!
//! A manifest is immutable for its text, so an earlier parse is the value a fresh parse would
//! give; callers still read the current database rows (status, identity) first. At most
//! [`MAXIMUM_MANIFESTS`] are kept, with [`MAXIMUM_MANIFEST_BYTES`] of text together, the least
//! recently used is evicted first, the newest always stays, and a parse that fails is never kept. There is one cache per process. It changes only how long a read takes,
//! never what it answers: without it every snapshot parsed SRD Lite's whole manifest (about
//! 700 KB) once per lock entry.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use sylvia_domain::package_library::PackageManifest;

pub const MAXIMUM_MANIFESTS: usize = 64;

/// How much text the kept manifests have together at most. A parsed manifest takes about eight times
/// its text. The campaign list doesn't depend on it (`campaigns::lock_parts`).
pub const MAXIMUM_MANIFEST_BYTES: usize = 32 * 1024 * 1024;

/// Parses kept by their exact text, in least recently used order.
pub struct ManifestReuse<T> {
    maximum: usize,
    maximum_bytes: usize,
    state: Mutex<State<T>>,
}

struct State<T> {
    values: HashMap<Arc<str>, (Arc<T>, u64)>,
    /// Last use to text: the first entry is the least recently used.
    order: BTreeMap<u64, Arc<str>>,
    clock: u64,
    /// The length of every kept text together.
    bytes: usize,
}

impl<T> Default for State<T> {
    fn default() -> Self {
        Self { values: HashMap::new(), order: BTreeMap::new(), clock: 0, bytes: 0 }
    }
}

impl<T> ManifestReuse<T> {
    pub fn new(maximum: usize, maximum_bytes: usize) -> Self {
        Self { maximum, maximum_bytes, state: Mutex::new(State::default()) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State<T>> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The kept parse of this exact text, moved to most recently used, or `parse` run on it and
    /// the result kept when it succeeds.
    pub fn get_or_parse<E>(&self, text: &str, parse: impl FnOnce(&str) -> Result<T, E>) -> Result<Arc<T>, E> {
        {
            let mut state = self.lock();
            state.clock += 1;
            let now = state.clock;
            if let Some((value, used)) = state.values.get_mut(text) {
                let (previous, value) = (*used, Arc::clone(value));
                *used = now;
                if let Some(text) = state.order.remove(&previous) {
                    state.order.insert(now, text);
                }
                return Ok(value);
            }
        }
        let parsed = Arc::new(parse(text)?);
        let mut state = self.lock();
        if !state.values.contains_key(text) && self.maximum > 0 {
            state.clock += 1;
            let now = state.clock;
            let text: Arc<str> = text.into();
            state.bytes += text.len();
            state.values.insert(Arc::clone(&text), (Arc::clone(&parsed), now));
            state.order.insert(now, text);
            while state.values.len() > self.maximum
                || (state.values.len() > 1 && state.bytes > self.maximum_bytes)
            {
                let Some((_, evicted)) = state.order.pop_first() else { break };
                state.values.remove(&evicted);
                state.bytes -= evicted.len();
            }
        }
        Ok(parsed)
    }

    /// How many parses are kept (for tests).
    pub fn len(&self) -> usize {
        self.lock().values.len()
    }

    /// Whether nothing is kept.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The process's one cache.
pub fn manifests() -> &'static ManifestReuse<PackageManifest> {
    static CACHE: OnceLock<ManifestReuse<PackageManifest>> = OnceLock::new();
    CACHE.get_or_init(|| ManifestReuse::new(MAXIMUM_MANIFESTS, MAXIMUM_MANIFEST_BYTES))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Result<String, String> {
        Ok(text.to_uppercase())
    }

    fn refuse(_: &str) -> Result<String, String> {
        Err("parsed again".into())
    }

    #[test]
    fn a_hit_returns_the_kept_parse_without_parsing() {
        let cache = ManifestReuse::new(4, 100);
        let first = cache.get_or_parse("one", parse).unwrap();
        let again = cache.get_or_parse("one", refuse).unwrap();
        assert!(Arc::ptr_eq(&first, &again));
        assert_eq!(*again, "ONE");
    }

    #[test]
    fn failures_are_never_kept() {
        let cache = ManifestReuse::<String>::new(4, 100);
        assert!(cache.get_or_parse("one", refuse).is_err());
        assert!(cache.is_empty());
        assert!(cache.get_or_parse("one", parse).is_ok());
    }

    #[test]
    fn the_least_recently_used_parse_is_evicted_past_the_bound() {
        let cache = ManifestReuse::new(2, 100);
        cache.get_or_parse("one", parse).unwrap();
        cache.get_or_parse("two", parse).unwrap();
        cache.get_or_parse("one", refuse).unwrap(); // "two" is now the least recently used
        cache.get_or_parse("three", parse).unwrap();
        assert_eq!(cache.len(), 2);
        assert!(cache.get_or_parse("two", refuse).is_err());
        assert!(cache.get_or_parse("one", refuse).is_ok());
    }
    #[test]
    fn large_texts_are_kept_by_size_and_the_newest_always_stays() {
        let cache = ManifestReuse::new(4, 8);
        cache.get_or_parse("one", parse).unwrap();
        cache.get_or_parse("two", parse).unwrap();
        cache.get_or_parse("one", refuse).unwrap(); // "two" is now the least recently used
        cache.get_or_parse("six", parse).unwrap();
        assert_eq!(cache.len(), 2);
        assert!(cache.get_or_parse("two", refuse).is_err());
        cache.get_or_parse("longer than all of it", parse).unwrap();
        assert_eq!(cache.len(), 1);
        assert!(cache.get_or_parse("longer than all of it", refuse).is_ok());
        cache.get_or_parse("one", parse).unwrap();
        cache.get_or_parse("two", parse).unwrap();
        assert_eq!(cache.len(), 2);
    }
}
