//! Who has a control: its `granted_when`, evaluated on a character.
//!
//! A campaign's own rules decide. Rules from before the declaration say nothing; for a control
//! they leave open, the newest version of the same Ruleset this copy of the app has, installed or
//! bundled, answers with its own declaration, on this campaign's character, when it is newer than
//! the campaign's. A bundled version is only read, never installed. It answers only who has the
//! control: whether it can be used now, and what it costs, stay with the campaign's rules. What no
//! version answers is not known, which is never taken as a no; nor is a no that comes from a field
//! this campaign's character doesn't record, unless the declaration itself asks whether it does.

use super::content_reads::{package_tool, CatalogTool};
use super::direct_actions::Failure;
use super::options::character_names;
use crate::bundled_packages::BundledPackages;
use crate::bundled_rules::version_order;
use crate::initial_character_state::expression_nodes;
use crate::package_mechanic::ControlNames;
use std::collections::BTreeMap;
use std::sync::Arc;
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignState, PackageLockEntry, PackageRole};
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parser::{parse_expression, BinaryOp, Literal, Node, Segment};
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

/// The newest version of a Ruleset later than `version`: an installed one, or the bundled one when
/// that is later still.
fn newest_manifest(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    (package_id, version): (&str, &str),
) -> Result<Option<Arc<PackageManifest>>, Failure> {
    let Some(own) = version_order(version) else { return Ok(None) };
    let installed = store
        .published_versions(package_id)?
        .into_iter()
        .filter_map(|(version, sha256)| Some((version_order(&version)?, version, sha256)))
        .filter(|(order, _, _)| *order > own)
        .max_by(|(left, _, _), (right, _, _)| left.cmp(right));
    let newest = installed.as_ref().map_or(version, |(_, version, _)| version);
    if let Some(rules) = bundled.newer_rules(package_id, newest) {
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
    Ok(Some(store.exact_package_manifest_shared(package_id, &version, &sha256)?))
}

/// The newest version of the campaign's Ruleset later than its own that the campaign could update
/// to; the update card decides the update itself.
pub(super) fn newer_version(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    campaign: &CampaignState,
) -> Result<Option<String>, Failure> {
    let entries = campaign.package_lock.entries();
    let Some(own) = entries.iter().find(|entry| entry.role() == PackageRole::Primary) else {
        return Ok(None);
    };
    let Some(newest) = newest_manifest(store, bundled, (own.package_id(), own.version()))? else {
        return Ok(None);
    };
    let own = store.exact_package_manifest_shared(own.package_id(), own.version(), own.sha256())?;
    Ok((newest.format_version == own.format_version).then(|| newest.version.clone()))
}

fn newer_than(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    tool: &CatalogTool,
) -> Result<Option<Newer>, Failure> {
    let Some(manifest) = newest_manifest(store, bundled, (&tool.package_id, &tool.package_version))? else {
        return Ok(None);
    };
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
            let names = character_names(campaign, &newer.tool.package_id, Some(character));
            match evaluated(&newer.tool, declared, &names) {
                Some(Grant::No) if reads_unrecorded(declared, &names) => Grant::NotKnown,
                answer => answer.unwrap_or(Grant::NotKnown),
            }
        }))
    }
}

/// A `granted_when` over a character's names, by `tool`'s Ruleset; `None` when it doesn't evaluate.
pub(super) fn evaluated(tool: &CatalogTool, granted_when: &Json, names: &ControlNames) -> Option<Grant> {
    let value = match granted_when.as_str() {
        None => granted_when.clone(),
        Some(expression) => tool.check_player_action.as_ref()?.evaluate(expression, names)?,
    };
    value.as_bool().map(|granted| if granted { Grant::Yes } else { Grant::No })
}

/// Whether an expression reads a field the character doesn't record, which evaluates as null. A
/// field it compares with null is asked about, so its absence is an answer.
fn reads_unrecorded(granted_when: &Json, names: &ControlNames) -> bool {
    let Some(Ok(root)) = granted_when.as_str().map(parse_expression) else { return false };
    let (mut pending, mut read, mut asked) = (vec![&root], Vec::new(), Vec::new());
    while let Some(node) = pending.pop() {
        pending.extend(expression_nodes(node));
        match node {
            Node::Field(segments) => read.push(field_path(segments)),
            Node::Binary(BinaryOp::Eq | BinaryOp::Ne, left, right) => {
                if let (Node::Field(segments), Node::Literal(Literal::None))
                | (Node::Literal(Literal::None), Node::Field(segments)) = (&**left, &**right)
                {
                    asked.push(field_path(segments));
                }
            }
            _ => {}
        }
    }
    read.iter()
        .filter(|path| !asked.iter().any(|asked| path.starts_with(asked)))
        .any(|path| !recorded(path, names))
}

/// The names a field path reads, up to its first index.
fn field_path(segments: &[Segment]) -> Vec<&str> {
    let named = segments.iter().take_while(|(_, index)| index.is_none()).count();
    segments.iter().take(named + 1).map(|(name, _)| name.as_str()).collect()
}

/// Whether a path under one of `names` is there; any other root isn't the character's.
fn recorded(path: &[&str], names: &ControlNames) -> bool {
    let Some(root) = path.first().and_then(|root| names.get(root)) else { return true };
    path[1..].iter().try_fold(root, |at, name| at.get(name)).is_some()
}
