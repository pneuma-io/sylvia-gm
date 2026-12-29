//! Warm the package runtimes a player is likely to open first, so the first campaign read after
//! start-up doesn't wait for a cold parse.
//!
//! The first `campaign_panels` or `player_projection_page` of a campaign builds its Ruleset's
//! tools, and the first tool parses the package runtime: for SRD Lite, about 7.7 s, nearly all of
//! the first open. The parse is kept process-wide (`package_runtime`'s cache), so parsing the
//! same bytes earlier, on another thread, leaves the open only the rest of its work.
//!
//! [`runtimes_to_warm`] and [`read_runtime`] run on the store thread and only read; [`warm`]
//! runs off it, one parse at a time. None of it changes a reply: the cache never changes a
//! result, and a runtime that fails to parse fails again, the same way, for the read that needs
//! it.

use crate::bundled_packages::{BundledPackages, SRD_PACKAGE_ID};
use crate::package_runtime::{
    warm_execution_parse, WarmupPriority, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH,
};
use std::sync::Arc;
use sylvia_domain::authority::{LifecycleState, PackageRole};
use sylvia_store::tool_cache::{PackageIdentity, KEPT_RULES_BYTE_BUDGET};
use sylvia_store::{AuthorityStore, StoreResult};

/// At most this many runtimes are warmed: the few a player opens first. Every one is parsed in
/// turn, and each stays in the cache until newer parses push it out ([`that_fit`]).
pub const WARMED_RUNTIMES: usize = 3;

/// The packages whose runtimes to warm: the primary packages of the active campaigns, most
/// recently played first, then the bundled SRD Lite, which a new campaign uses. Each package
/// once, at most [`WARMED_RUNTIMES`].
pub fn runtimes_to_warm(
    store: &AuthorityStore,
    bundled: &BundledPackages,
) -> StoreResult<Vec<PackageIdentity>> {
    let mut campaigns = store.campaign_index()?;
    campaigns.retain(|record| record.campaign.lifecycle == LifecycleState::Active);
    campaigns.sort_by_key(|record| std::cmp::Reverse(record.session_activity_ordinal));
    let mut packages: Vec<PackageIdentity> = Vec::new();
    let primaries = campaigns.iter().filter_map(|record| {
        let lock = record.package_lock.as_ref()?;
        lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary)
    });
    for entry in primaries {
        let identity = (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
        if !packages.contains(&identity) {
            packages.push(identity);
        }
    }
    packages.truncate(WARMED_RUNTIMES);
    if packages.len() < WARMED_RUNTIMES {
        let version = bundled.bundled_srd_version()?;
        let installed = store.package_candidates()?.into_iter().find_map(|candidate| {
            candidate
                .package_lock()
                .entries()
                .iter()
                .find(|entry| entry.package_id() == SRD_PACKAGE_ID && entry.version() == version)
                .map(|entry| {
                    (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned())
                })
        });
        if let Some(identity) = installed.filter(|identity| !packages.contains(identity)) {
            packages.push(identity);
        }
    }
    Ok(packages)
}

/// One package's runtime bytes, kept in the owner's runtime slot as the first tool read keeps
/// them, so that read finds these bytes (and their parse) by identity. `None` for a package
/// without a runtime.
pub fn read_runtime(store: &AuthorityStore, package: &PackageIdentity) -> StoreResult<Option<Arc<Vec<u8>>>> {
    if let Some(bytes) = store.tool_cache().with(|cache| cache.runtime_payload(package)) {
        return Ok(Some(bytes));
    }
    let Some(bytes) = store.package_file_bytes(
        &package.0,
        &package.1,
        &package.2,
        PACKAGE_RUNTIME_PATH,
        PACKAGE_RUNTIME_BYTE_LIMIT as i64,
    )?
    else {
        return Ok(None);
    };
    let bytes = Arc::new(bytes);
    Ok(Some(store.tool_cache().with(|cache| match cache.runtime_payload(package) {
        Some(kept) => kept,
        None => {
            cache.keep_runtime_payload(package.clone(), Arc::clone(&bytes));
            bytes
        }
    })))
}

/// The bundled Rulesets later than those in `runtimes`: what an older campaign's options ask who
/// has a control. Read from the app's own files, so it needs no store.
pub fn newer_bundled(
    runtimes: &[(PackageIdentity, Arc<Vec<u8>>)],
    bundled: &BundledPackages,
) -> Vec<(PackageIdentity, Arc<Vec<u8>>)> {
    let mut newer: Vec<(PackageIdentity, Arc<Vec<u8>>)> = Vec::new();
    for ((package_id, version, _), _) in runtimes {
        let Some(rules) = bundled.newer_rules(package_id, version) else { continue };
        let (id, version, sha256) = rules.manifest.identity();
        let identity = (id.to_owned(), version.to_owned(), sha256.to_owned());
        if !runtimes.iter().chain(&newer).any(|(held, _)| *held == identity) {
            newer.push((identity, Arc::clone(&rules.runtime)));
        }
    }
    newer
}

/// The first of `more` that can be kept beside `held`: warming one more would push out one that was
/// just warmed, the one likeliest to be opened first of all.
pub fn that_fit(
    held: &[(PackageIdentity, Arc<Vec<u8>>)],
    mut more: Vec<(PackageIdentity, Arc<Vec<u8>>)>,
) -> Vec<(PackageIdentity, Arc<Vec<u8>>)> {
    let mut bytes: usize = held.iter().map(|(_, runtime)| runtime.len()).sum();
    let fits = |(_, runtime): &(PackageIdentity, Arc<Vec<u8>>)| {
        bytes += runtime.len();
        bytes <= KEPT_RULES_BYTE_BUDGET
    };
    let count = more.iter().map(fits).take_while(|fits| *fits).count();
    more.truncate(count);
    more
}

/// Parse each runtime into the process-wide cache, one after another. Off the store thread, on a
/// thread at idle priority when `priority` is given: a read that needs a runtime while it is
/// being warmed raises the thread through it and waits, and each runtime starts at idle priority
/// again.
pub fn warm(runtimes: &[(PackageIdentity, Arc<Vec<u8>>)], priority: Option<&Arc<dyn WarmupPriority>>) {
    for ((package_id, _, _), bytes) in runtimes {
        if let Some(priority) = priority {
            priority.lower();
        }
        warm_execution_parse(package_id, bytes, priority);
    }
}
