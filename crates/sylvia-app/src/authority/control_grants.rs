//! Who has a control: its `granted_when`, evaluated on a character.
//!
//! A campaign's own rules decide. Rules from before the declaration say nothing; for a control
//! they leave open, the newest version of the same Ruleset this copy of the app has, installed or
//! bundled, answers with its own declaration, on this campaign's character, when it is newer than
//! the campaign's. A bundled version is only read, never installed. It answers only who has the
//! control: whether it can be used now, and what it costs, stay with the campaign's rules. What no
//! version answers is not known, which is never taken as a no.

use super::content_reads::{package_tool, CatalogTool};
use super::direct_actions::Failure;
use super::options::character_names;
use crate::bundled_packages::BundledPackages;
use crate::bundled_rules::version_order;
use std::collections::BTreeMap;
use std::sync::Arc;
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignState, PackageLockEntry, PackageRole};
use sylvia_domain::package_library::PackageManifest;
use sylvia_store::AuthorityStore;

/// Whether a character has a control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Grant {
    Yes,
    No,
    NotKnown,
}

/// A newer version of a campaign's Ruleset: its panels, and a tool whose Ruleset evaluates.
struct Newer {
    manifest: Arc<PackageManifest>,
    tool: CatalogTool,
}

/// The newer versions one read needed, by Ruleset; the store keeps the prepared rules themselves.
pub(super) struct NewerRules<'a> {
    bundled: &'a BundledPackages,
    read: BTreeMap<String, Option<Newer>>,
}

/// The newest version later than `tool`'s: an installed one, or the bundled one when that is later
/// still.
fn newest_manifest(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    tool: &CatalogTool,
) -> Result<Option<Arc<PackageManifest>>, Failure> {
    let Some(own) = version_order(&tool.package_version) else { return Ok(None) };
    let installed = store
        .published_versions(&tool.package_id)?
        .into_iter()
        .filter_map(|(version, sha256)| Some((version_order(&version)?, version, sha256)))
        .filter(|(order, _, _)| *order > own)
        .max_by(|(left, _, _), (right, _, _)| left.cmp(right));
    let newest = installed.as_ref().map_or(&tool.package_version, |(_, version, _)| version);
    if let Some(rules) = bundled.newer_rules(&tool.package_id, newest) {
        // The tools below find the runtime among the kept ones, as if it had been read before.
        let (id, version, sha256) = rules.manifest.identity();
        let identity = (id.to_owned(), version.to_owned(), sha256.to_owned());
        store.tool_cache().with(|cache| {
            if cache.runtime_payload(&identity).is_none() {
                cache.keep_runtime_payload(identity, Arc::clone(&rules.runtime));
            }
        });
        return Ok(Some(Arc::clone(&rules.manifest)));
    }
    let Some((_, version, sha256)) = installed else { return Ok(None) };
    Ok(Some(store.exact_package_manifest_shared(&tool.package_id, &version, &sha256)?))
}

fn newer_than(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    tool: &CatalogTool,
) -> Result<Option<Newer>, Failure> {
    let Some(manifest) = newest_manifest(store, bundled, tool)? else { return Ok(None) };
    let (id, version, sha256) = manifest.identity();
    let entry = PackageLockEntry::new(id, version, sha256, PackageRole::Primary, 0, Vec::new(), Vec::new())?;
    for declaration in &manifest.tools {
        if let Some(tool) = package_tool(store, &entry, declaration)? {
            return Ok(Some(Newer { manifest, tool }));
        }
    }
    Ok(None)
}

impl<'a> NewerRules<'a> {
    pub(super) fn new(bundled: &'a BundledPackages) -> Self {
        Self { bundled, read: BTreeMap::new() }
    }

    /// Whether `character` has the control `action` of `surface`, as the newest version newer than
    /// `tool`'s Ruleset declares it.
    pub(super) fn grant(
        &mut self,
        store: &AuthorityStore,
        campaign: &CampaignState,
        tool: &CatalogTool,
        (surface, action): (&Json, &Json),
        character: &str,
    ) -> Result<Grant, Failure> {
        if !self.read.contains_key(&tool.package_id) {
            self.read.insert(tool.package_id.clone(), newer_than(store, self.bundled, tool)?);
        }
        let Some(Some(newer)) = self.read.get(&tool.package_id) else { return Ok(Grant::NotKnown) };
        let declared = newer
            .manifest
            .ui_surfaces
            .iter()
            .find(|panel| *surface == panel.identity)
            .and_then(|panel| panel.actions.iter().find(|control| control.get("id") == Some(action)))
            .and_then(|control| control.get("granted_when"));
        Ok(declared.map_or(Grant::NotKnown, |declared| {
            evaluated(&newer.tool, declared, campaign, character).unwrap_or(Grant::NotKnown)
        }))
    }
}

/// A `granted_when` on a character, by `tool`'s Ruleset; `None` when it doesn't evaluate.
pub(super) fn evaluated(
    tool: &CatalogTool,
    granted_when: &Json,
    campaign: &CampaignState,
    character: &str,
) -> Option<Grant> {
    let value = match granted_when.as_str() {
        None => granted_when.clone(),
        Some(expression) => {
            let names = character_names(campaign, &tool.package_id, Some(character));
            tool.check_player_action.as_ref()?.evaluate(expression, &names)?
        }
    };
    value.as_bool().map(|granted| if granted { Grant::Yes } else { Grant::No })
}
