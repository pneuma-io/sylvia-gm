//! The rules this copy of the app ships, read as they are: the manifest and runtime of a bundled
//! Ruleset, without installing it into the player's data.

use crate::bundled_packages::{BundledPackages, SRD_PACKAGE_ID};
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use sylvia_domain::authority::PackageRole;
use sylvia_domain::error::DomainResult;
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_library::PackageManifest;

/// One bundled Ruleset.
#[derive(Debug)]
pub struct BundledRules {
    pub manifest: Arc<PackageManifest>,
    pub runtime: Arc<Vec<u8>>,
}

/// What was read, by package id. A Ruleset that couldn't be read stays unread until a restart:
/// the files are the app's own, and don't change while it runs.
#[derive(Debug, Default)]
pub(crate) struct RulesCache {
    srd_version: OnceLock<Option<String>>,
    rules: Mutex<HashMap<String, Option<Arc<BundledRules>>>>,
}

/// `1.2.10` as numbers; `None` for a version that isn't dotted numbers, which has no order here.
pub(crate) fn version_order(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

impl BundledPackages {
    /// The bundled Ruleset `package_id` when it is a later version than `version`; `None` too when
    /// there is none or it can't be read.
    pub fn newer_rules(&self, package_id: &str, version: &str) -> Option<Arc<BundledRules>> {
        let own = version_order(version)?;
        // SRD Lite's version is read on its own, so a campaign that has it never waits for the rest.
        if package_id == SRD_PACKAGE_ID {
            let cache: &RulesCache = self.rules_cache.get();
            let bundled = cache.srd_version.get_or_init(|| self.bundled_srd_version().ok()).as_deref()?;
            if version_order(bundled)? <= own {
                return None;
            }
        }
        let rules = self.bundled_rules(package_id)?;
        (version_order(&rules.manifest.version)? > own).then_some(rules)
    }

    fn bundled_rules(&self, package_id: &str) -> Option<Arc<BundledRules>> {
        let cache: &RulesCache = self.rules_cache.get();
        let mut rules = cache.rules.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(read) = rules.get(package_id) {
            return read.clone();
        }
        let read = self.read_rules(package_id).ok().flatten().map(Arc::new);
        rules.insert(package_id.to_owned(), read.clone());
        read
    }

    fn read_rules(&self, package_id: &str) -> DomainResult<Option<BundledRules>> {
        let Some(raw) = self.bundled_ruleset_update_archive(package_id)? else { return Ok(None) };
        let archive = admit_package_archive(&raw)?;
        let primary = archive
            .manifests
            .iter()
            .position(|manifest| manifest.role == PackageRole::Primary && manifest.package_id == package_id);
        let runtime = archive
            .files
            .iter()
            .find(|file| Some(file.manifest) == primary && file.file.path() == PACKAGE_RUNTIME_PATH);
        let (Some(primary), Some(runtime)) = (primary, runtime) else { return Ok(None) };
        Ok(Some(BundledRules {
            manifest: Arc::new(archive.manifests[primary].clone()),
            runtime: Arc::new(archive.read_file(runtime)?),
        }))
    }
}
