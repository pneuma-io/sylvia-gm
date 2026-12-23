//! Who has a control: its `granted_when`, evaluated on a character.
//!
//! A campaign's own rules decide. Rules from before the declaration say nothing; for a control
//! they leave open, the newest version of the same Ruleset this copy of the app has, installed or
//! bundled, answers with its own declaration, on this campaign's character, when it is newer than
//! the campaign's. A bundled version is only read, never installed. It answers only who has the
//! control: whether it can be used now, and what it costs, stay with the campaign's rules. What no
//! version answers is not known, which is never taken as a no; nor is an answer that reads a field
//! the campaign's own rules don't declare and its character doesn't record.

use super::content_reads::{package_tool, CatalogTool};
use super::direct_actions::Failure;
use super::options::character_names;
use crate::bundled_packages::BundledPackages;
use crate::bundled_rules::version_order;
use crate::initial_character_state::expression_nodes;
use crate::package_mechanic::ControlNames;
use crate::ruleset_check::rules_controls::CHARACTER_ROOTS;
use std::collections::BTreeMap;
use std::sync::Arc;
use sylvia_base::Json;
use sylvia_domain::authority::{CampaignState, PackageLockEntry, PackageRole, Participant};
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parser::{parse_expression, Node};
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
        let own = store.exact_package_manifest_shared(
            &tool.package_id,
            &tool.package_version,
            &tool.package_sha256,
        )?;
        let declared = newer
            .manifest
            .ui_surfaces
            .iter()
            .find(|panel| *surface == panel.identity)
            .and_then(|panel| panel.actions.iter().find(|control| control.get("id") == Some(action)))
            .and_then(|control| control.get("granted_when"));
        Ok(declared.map_or(Grant::NotKnown, |declared| {
            let names = character_names(campaign, &newer.tool.package_id, Some(character));
            let has = |path: &Vec<String>| {
                recorded(path, &names) || declared_field(&own, campaign, character, path)
            };
            if fields_read(declared).iter().all(has) {
                evaluated(&newer.tool, declared, &names).unwrap_or(Grant::NotKnown)
            } else {
                Grant::NotKnown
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

/// Each field path an expression reads, as names up to its first index.
fn fields_read(granted_when: &Json) -> Vec<Vec<String>> {
    let Some(Ok(root)) = granted_when.as_str().map(parse_expression) else { return Vec::new() };
    let (mut pending, mut read) = (vec![&root], Vec::new());
    while let Some(node) = pending.pop() {
        pending.extend(expression_nodes(node));
        if let Node::Field(segments) = node {
            let named = segments.iter().take_while(|(_, index)| index.is_none()).count();
            read.push(segments.iter().take(named + 1).map(|(name, _)| name.clone()).collect());
        }
    }
    read
}

/// Whether the character records a path; a root that isn't the character's always counts.
fn recorded(path: &[String], names: &ControlNames) -> bool {
    let Some(root) = path.first().and_then(|root| names.get(root.as_str())) else { return true };
    path[1..].iter().try_fold(root, |at, name| at.get(name)).is_some()
}

/// Whether the campaign's own rules, `own`, declare a path of the character: a field of its record
/// or of its saved state.
fn declared_field(own: &PackageManifest, campaign: &CampaignState, character: &str, path: &[String]) -> bool {
    let of_character = |item: &&Participant| item.participant_id() == character;
    let Some(schema_id) =
        campaign.participants.iter().find(of_character).and_then(|item| item.fields().schema_id.as_ref())
    else {
        return false;
    };
    let Some(shape) = own.participant_artifacts.iter().find(|shape| shape.schema_id == *schema_id) else {
        return false;
    };
    let [record, entity] = CHARACTER_ROOTS;
    match path {
        [root, data, fields @ ..] if root == record && data == "data" => {
            declares(shape.schema.get("properties"), fields)
        }
        [root, fields @ ..] if root == entity => {
            declares(shape.entity_state_schema.as_ref().and_then(|state| state.get("properties")), fields)
        }
        _ => false,
    }
}

/// Whether declared properties hold a field; one of no declared shape may hold anything.
fn declares(properties: Option<&Json>, fields: &[String]) -> bool {
    let Some((first, rest)) = fields.split_first() else { return true };
    let Some(field) = properties.and_then(|properties| properties.get(first)) else { return false };
    let within = field.get("properties");
    within.is_none() || declares(within, rest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::collections::BTreeSet;

    #[test]
    fn every_field_an_expression_reads_is_found() {
        let read = |text: &str| -> BTreeSet<String> {
            fields_read(&json!(text)).iter().map(|path| path.join(".")).collect()
        };
        assert_eq!(
            read("lookup(actor.data.crafts, 'id', actor_state.craft, 'rank', 0) >= 2 or actor_state.kit[0].size != null"),
            ["actor.data.crafts", "actor_state.craft", "actor_state.kit"].map(str::to_owned).into()
        );
        assert!(read("true").is_empty());
    }

    #[test]
    fn a_declared_field_is_known_however_empty_and_an_undeclared_one_is_not() {
        let state = json!({"properties": {
            "craft": {"type": "string"},
            "guild": {"type": "object", "properties": {"seal": {"type": "string"}}},
            "marks": {"type": "object", "additionalProperties": {"type": "integer"}},
        }});
        let declared = |path: &str| {
            let fields: Vec<String> = path.split('.').map(str::to_owned).collect();
            declares(state.get("properties"), &fields)
        };
        for path in ["craft", "guild", "guild.seal", "marks.any"] {
            assert!(declared(path), "{path}");
        }
        for path in ["wings", "guild.wings"] {
            assert!(!declared(path), "{path}");
        }
        assert!(!declares(None, &["craft".to_owned()]), "rules that declare no shape declare no field");
    }
}
