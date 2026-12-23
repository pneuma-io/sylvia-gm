//! Who has a control: its `granted_when`, evaluated on a character.
//!
//! A campaign's own rules decide. Rules from before the declaration say nothing; for a control
//! they leave open, the newest installed version of the same Ruleset that is newer than the
//! campaign's answers with its own declaration, on this campaign's character. It answers only who
//! has the control: whether it can be used now, and what it costs, stay with the campaign's rules.
//! What no version answers is not known, which is never taken as a no.

use super::content_reads::{package_tool, CatalogTool};
use super::direct_actions::Failure;
use super::options::character_names;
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
#[derive(Default)]
pub(super) struct NewerRules(BTreeMap<String, Option<Newer>>);

/// `1.2.10` as numbers; `None` for a version that isn't dotted numbers, which has no order here.
fn numbers(version: &str) -> Option<Vec<u64>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

fn newer_than(store: &AuthorityStore, tool: &CatalogTool) -> Result<Option<Newer>, Failure> {
    let Some(own) = numbers(&tool.package_version) else { return Ok(None) };
    let newest = store
        .published_versions(&tool.package_id)?
        .into_iter()
        .filter_map(|(version, sha256)| Some((numbers(&version)?, version, sha256)))
        .filter(|(order, _, _)| *order > own)
        .max_by(|(left, _, _), (right, _, _)| left.cmp(right));
    let Some((_, version, sha256)) = newest else { return Ok(None) };
    let manifest = store.exact_package_manifest_shared(&tool.package_id, &version, &sha256)?;
    let entry = PackageLockEntry::new(
        &tool.package_id,
        &version,
        &sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )?;
    for declaration in &manifest.tools {
        if let Some(tool) = package_tool(store, &entry, declaration)? {
            return Ok(Some(Newer { manifest, tool }));
        }
    }
    Ok(None)
}

impl NewerRules {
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
        if !self.0.contains_key(&tool.package_id) {
            self.0.insert(tool.package_id.clone(), newer_than(store, tool)?);
        }
        let Some(Some(newer)) = self.0.get(&tool.package_id) else { return Ok(Grant::NotKnown) };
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
