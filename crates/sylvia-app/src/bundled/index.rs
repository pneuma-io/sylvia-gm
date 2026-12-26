//! The bundled-asset index: where the bundled package sources are ([`BundledSources`]) and the
//! per-process state every bundled-asset module reads ([`BundledPackages`]), as a leaf of the
//! crate's import graph.
//!
//! The modules that read the bundled assets (`bundled_packages`, `bundled_campaign_plans`,
//! `bundled_starter_characters`, `plan_snapshot`, `portraits`, `reusable_plans`) implement their parts on
//! [`BundledPackages`] or take it as a parameter. Each module's caches live on it in a
//! `CacheSlot`, made on first use, so this index names none of their types.

use crate::package_materialization::MaterializedPackageArchive;
use std::any::Any;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::campaign_plan::PackageBinding;

/// Where the bundled package sources are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledSources {
    /// The SRD Lite Ruleset, `rulesets/srd-lite`.
    pub srd_root: PathBuf,
    /// The Severed Lands Setting, `campaign-settings/severed-lands`.
    pub setting_root: PathBuf,
    /// The Rift Awakening Plan, `campaign-plans/the-rift-awakening`.
    pub rift_plan_root: PathBuf,
    /// The Riichi Mahjong archive, `rulesets/riichi-mahjong/riichi-mahjong-0.1.1.sylvia-gm-package`.
    pub riichi_archive: PathBuf,
    /// `app-data/campaign/the-rift-awakening.json`, the shipped Rift party template.
    pub rift_party_template: PathBuf,
    /// `campaign-plans`, the bundled Campaign Plan collection.
    pub campaign_plans_root: PathBuf,
    /// `app-data/campaign/srd-starters.json`, the twelve authored SRD starter characters.
    pub srd_starters: PathBuf,
    /// `app-data/campaign/ready-campaigns.json`, the four prepared parties.
    pub ready_campaigns: PathBuf,
    /// `app-data/portraits`, the ready-made character portraits and their catalogue.
    pub portraits_root: PathBuf,
}

impl BundledSources {
    /// The layout of a source checkout rooted at `root`.
    pub fn from_repository_root(root: &Path) -> Self {
        Self {
            srd_root: root.join("rulesets").join("srd-lite"),
            setting_root: root.join("campaign-settings").join("severed-lands"),
            rift_plan_root: root.join("campaign-plans").join("the-rift-awakening"),
            riichi_archive: root
                .join("rulesets")
                .join("riichi-mahjong")
                .join("riichi-mahjong-0.1.1.sylvia-gm-package"),
            rift_party_template: root.join("app-data").join("campaign").join("the-rift-awakening.json"),
            campaign_plans_root: root.join("campaign-plans"),
            srd_starters: root.join("app-data").join("campaign").join("srd-starters.json"),
            ready_campaigns: root.join("app-data").join("campaign").join("ready-campaigns.json"),
            portraits_root: root.join("app-data").join("portraits"),
        }
    }
}

/// `BundledRiftAuthority`: exact package identities and Setting paths accepted by Rift Plans.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledRiftAuthority {
    pub ruleset: PackageBinding,
    pub setting: PackageBinding,
    pub closure_sha256: String,
    pub setting_paths: BTreeSet<String>,
    pub setting_knowledge_ids: BTreeSet<String>,
}

/// The bundled packages from one set of sources.
pub struct BundledPackages {
    pub(crate) sources: BundledSources,
    pub(crate) srd: OnceLock<MaterializedPackageArchive>,
    pub(crate) rift: OnceLock<MaterializedPackageArchive>,
    pub(crate) authority: OnceLock<BundledRiftAuthority>,
    /// The bundled campaign content catalog.
    pub(crate) content_catalog: OnceLock<Vec<JsonMap>>,
    /// The Rift party template.
    pub(crate) rift_template: OnceLock<Json>,
    /// `bundled_starter_characters`' caches (its `StarterCaches`).
    pub(crate) starter_caches: CacheSlot,
    /// `bundled_campaign_plans`' caches (its `PlanCaches`).
    pub(crate) plan_caches: CacheSlot,
    /// `portraits`' catalogue (its `PortraitCache`).
    pub(crate) portrait_cache: CacheSlot,
    /// `bundled_rules`' read Rulesets (its `RulesCache`).
    pub(crate) rules_cache: CacheSlot,
}

impl BundledPackages {
    /// The bundled packages at `sources`. Nothing is read until a function needs it.
    pub fn new(sources: BundledSources) -> Self {
        Self {
            sources,
            srd: OnceLock::new(),
            rift: OnceLock::new(),
            authority: OnceLock::new(),
            content_catalog: OnceLock::new(),
            rift_template: OnceLock::new(),
            starter_caches: Default::default(),
            plan_caches: Default::default(),
            portrait_cache: Default::default(),
            rules_cache: Default::default(),
        }
    }
}

/// One module's caches on [`BundledPackages`]: made empty (its `Default`) on first use, and read
/// back by the module that owns the cache type.
#[derive(Default)]
pub(crate) struct CacheSlot(OnceLock<Box<dyn Any + Send + Sync>>);

impl CacheSlot {
    /// The caches of type `T`. A slot holds one type: the module that owns it is its only reader.
    pub(crate) fn get<T: Any + Default + Send + Sync>(&self) -> &T {
        self.0
            .get_or_init(|| Box::new(T::default()))
            .downcast_ref()
            .expect("a cache slot is read as the one type its module keeps in it")
    }
}
