//! Explicit, value-preserving adoption of an installed campaign snapshot: the options, the
//! preview and the adoption.
//!
//! This path resolves no conflicts and transforms no saved values but the ones the new version
//! corrects on shipped characters (`character_corrections`): adoption re-runs the preview inside the
//! activation (its migration), refuses on any conflict or a changed preview, and otherwise hands the
//! state and those corrections to `activate_package_reviewed`.
//!
//! JSON is compared with `py_eq` (`1 == 1.0 == true`) where the module compares JSON (schemas,
//! panel sources and actions); declarations without JSON compare by their own fields.

use super::actions::ActionError;
use super::activation::Reviewed;
use super::after_update::{settle_party, Settled};
use super::character_corrections::{correct_party, corrections_due, keeps_corrections, Corrected, Fits};
use crate::bundled_packages::BundledPackages;
use crate::common::rejected_with;
use crate::interview_content::ARCHIVED_RULESET_IDS;
use crate::package_runtime::{
    load_bounded_runtime_yaml, package_tool_model_behavior, package_tool_permanently_refused,
    PackageRuntimeFailure, PACKAGE_RUNTIME_BYTE_LIMIT, PACKAGE_RUNTIME_PATH,
};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use sylvia_base::hash::sha256_hex;
use sylvia_base::yaml::{data_key_eq, Data};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    owned_payload, CampaignState, LifecycleState, MechanicOutcome, ModelToolBehavior, PackageLock,
    PackageRole, Participant, ParticipantMutation, TurnStatus, WriterRole,
};
use sylvia_domain::character_corrections::CHARACTER_CORRECTIONS_PATH;
use sylvia_domain::corrections::ValueCorrection;
use sylvia_domain::json_read::{same_optional_object, same_value};
use sylvia_domain::package_library::Renderer;
use sylvia_domain::package_library::{
    campaign_setting_entries, canonical_json_bytes, ActivationCommand, ActivationResult, PackageManifest,
    StatePredicate, SurfaceDeclaration, ToolDeclaration,
};
use sylvia_domain::package_library::{
    parse_campaign_setting_knowledge_bytes, parse_content_declarations_bytes, parse_gameplay_support_bytes,
    ContentSourceAuthority, CAMPAIGN_SETTING_KNOWLEDGE_BYTE_LIMIT, CAMPAIGN_SETTING_KNOWLEDGE_PATH,
    CONTENT_DECLARATION_BYTE_LIMIT, GAMEPLAY_SUPPORT_PATH,
};
use sylvia_domain::player_changes::{
    changes_since, parse_player_changes, VersionChanges, PLAYER_CHANGES_BYTE_LIMIT, PLAYER_CHANGES_PATH,
};
use sylvia_domain::session::ContentKind;
use sylvia_domain::session::SessionMessageKind;
use sylvia_domain::DomainError;
use sylvia_engine::ruleset::state_kinds::STATE_KINDS;
use sylvia_store::mechanics_choices::question_first;
use sylvia_store::{AuthorityStore, StoreHandle};

type Outcome<T> = Result<T, ActionError>;

/// The rules a preview reports (`path`, `message`), at most 32 of them.
#[derive(Default)]
struct Conflicts(Vec<JsonMap>);

impl Conflicts {
    fn report(&mut self, path: &str, message: &str) {
        if self.0.len() < 32 {
            let mut conflict = JsonMap::new();
            conflict.insert("path".into(), path.into());
            conflict.insert("message".into(), message.into());
            self.0.push(conflict);
        }
    }
}

fn runtime_failure(error: PackageRuntimeFailure) -> ActionError {
    match error {
        PackageRuntimeFailure::Rejected(error) => {
            DomainError::uncaught("PackageRuntimeError", error.message).into()
        }
        PackageRuntimeFailure::Uncaught { class, message } => DomainError::uncaught(class, message).into(),
    }
}

/// The primary package and the sorted Campaign Setting packages.
fn ownership(lock: &PackageLock) -> (Option<String>, Vec<String>) {
    let primary = lock
        .entries()
        .iter()
        .find(|entry| entry.role() == PackageRole::Primary)
        .map(|e| e.package_id().to_owned());
    let mut settings: Vec<String> =
        campaign_setting_entries(lock).iter().map(|e| e.package_id().to_owned()).collect();
    settings.sort();
    (primary, settings)
}

/// Each locked package's exact manifest, in lock order.
fn manifests(store: &AuthorityStore, lock: &PackageLock) -> Outcome<Vec<(String, PackageManifest)>> {
    lock.entries()
        .iter()
        .map(|entry| {
            let manifest =
                store.exact_package_manifest(entry.package_id(), entry.version(), entry.sha256())?;
            Ok((entry.package_id().to_owned(), manifest))
        })
        .collect()
}

fn find<'a>(manifests: &'a [(String, PackageManifest)], package_id: &str) -> Option<&'a PackageManifest> {
    manifests.iter().find(|(id, _)| id == package_id).map(|(_, manifest)| manifest)
}

/// The primary and every Ruleset snapshot, `label version`, joined by " / ".
fn label(manifests: &[(String, PackageManifest)]) -> String {
    manifests
        .iter()
        .map(|(_, manifest)| manifest)
        .filter(|manifest| {
            manifest.role == PackageRole::Primary
                || manifest.dependencies.iter().any(|e| e.kind() == "ruleset_snapshot")
        })
        .map(|manifest| {
            let name = match manifest.metadata.get("label") {
                Some(label) => sylvia_domain::json_read::python_text(label),
                None => manifest.package_id.clone(),
            };
            format!("{name} {}", manifest.version)
        })
        .collect::<Vec<_>>()
        .join(" / ")
}

/// The `manifest.json` package records of a shipped archive.
fn archive_records(raw: &[u8]) -> Outcome<Vec<JsonMap>> {
    use sylvia_domain::package_archive::zipfile::ZipArchive;
    let archive = ZipArchive::open(raw).map_err(crate::plan_bundle::zip_error)?;
    let info = archive.infos().iter().find(|info| info.filename == "manifest.json").ok_or_else(|| {
        DomainError::uncaught("KeyError", "There is no item named 'manifest.json' in the archive")
    })?;
    let mut bytes = Vec::new();
    archive
        .read_chunks(info, 64 * 1024, |chunk| -> Result<(), ()> {
            bytes.extend_from_slice(chunk);
            Ok(())
        })
        .map_err(|error| match error {
            sylvia_domain::package_archive::zipfile::ReadError::Zip(error) => {
                crate::plan_bundle::zip_error(error)
            }
            sylvia_domain::package_archive::zipfile::ReadError::Caller(()) => {
                unreachable!("the sink never fails")
            }
        })?;
    let manifest: Json = serde_json::from_slice(&bytes)
        .map_err(|error| DomainError::uncaught("JSONDecodeError", error.to_string()))?;
    Ok(manifest["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|record| record.as_object().cloned())
        .collect())
}

fn record_identity(record: &JsonMap) -> (String, String, String) {
    let text = |key: &str| record.get(key).map(sylvia_domain::json_read::python_text).unwrap_or_default();
    (text("id"), text("version"), text("content_sha256"))
}

/// Offer shipped rules with the campaign's own exact Setting files, without activating.
fn offer_bundled_update(store: &AuthorityStore, bundled: &BundledPackages, campaign_id: &str) -> Outcome<()> {
    use crate::builder_references::ReferenceOwner;
    let current = store.current_package_lock(campaign_id)?;
    let (primary, settings) = ownership(&current.package_lock);
    let Some(primary) = primary else { return Ok(()) };
    let Some(raw) = bundled.bundled_ruleset_update_archive(&primary)? else { return Ok(()) };
    let old = manifests(store, &current.package_lock)?;
    let records = archive_records(&raw)?;
    let incoming = records
        .iter()
        .find(|record| record.get("role") == Some(&Json::from("primary")))
        .ok_or_else(|| DomainError::uncaught("StopIteration", ""))?;
    let old_primary = find(&old, &primary).expect("the primary is locked");
    let old_identity = old_primary.identity();
    if record_identity(incoming)
        == (old_identity.0.to_owned(), old_identity.1.to_owned(), old_identity.2.to_owned())
    {
        return Ok(());
    }
    let candidates = store.package_candidates()?;
    let identities: BTreeSet<(String, String, String)> = records.iter().map(record_identity).collect();
    let found = candidates.iter().find(|candidate| {
        candidate
            .package_lock()
            .entries()
            .iter()
            .map(|e| (e.package_id().to_owned(), e.version().to_owned(), e.sha256().to_owned()))
            .collect::<BTreeSet<_>>()
            == identities
    });
    let bundled_candidate = match found {
        Some(candidate) => candidate.clone(),
        None => ReferenceOwner::install_package_archive(
            store,
            &raw,
            &format!("bundled-update-{}", sha256_hex(&raw)),
        )?,
    };
    if settings.is_empty() {
        return Ok(());
    }
    let install_id = format!(
        "rules-update-{}",
        sha256_hex(format!("{}:{}", current.closure_sha256, bundled_candidate.closure_sha256()).as_bytes())
    );
    if candidates.iter().any(|candidate| candidate.install_id() == install_id) {
        return Ok(());
    }
    let Some(source) =
        candidates.iter().find(|candidate| candidate.closure_sha256() == current.closure_sha256)
    else {
        return Err(rejected_with(
            "The campaign's retained package source is unavailable",
            "command_rejected",
        ));
    };
    let original = crate::package_snapshots::retained_package_drafts(store, source.candidate_id(), true)?;
    let rules =
        crate::package_snapshots::retained_package_drafts(store, bundled_candidate.candidate_id(), false)?;
    let drafts = crate::package_snapshots::rebind_ruleset_snapshot(&original, rules)?;
    let result = crate::package_materialization::materialize_package_archive(&drafts)?;
    for identity in &settings {
        let retained = find(&old, identity).expect("a Setting is locked");
        let replacement = result
            .manifests
            .iter()
            .find(|manifest| &manifest.package_id == identity)
            .ok_or_else(|| DomainError::uncaught("StopIteration", ""))?;
        let files = |manifest: &PackageManifest| -> BTreeMap<String, String> {
            manifest.files.iter().map(|file| (file.path().to_owned(), file.sha256().to_owned())).collect()
        };
        if files(retained) != files(replacement) {
            return Err(rejected_with(
                "The update must preserve every owned Setting file",
                "command_rejected",
            ));
        }
    }
    ReferenceOwner::install_package_archive(store, &result.archive, &install_id)?;
    Ok(())
}

/// The options under the campaign's lane: installed exact closures with the same Ruleset and
/// Setting ownership.
fn options_on(store: &AuthorityStore, campaign_id: &str) -> Outcome<JsonMap> {
    let current = store.current_package_lock(campaign_id)?;
    let current_manifests = manifests(store, &current.package_lock)?;
    let identity = ownership(&current.package_lock);
    let mut candidates = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::from([current.closure_sha256.clone()]);
    for candidate in store.package_candidates()? {
        let refused = match &identity.0 {
            None => true,
            Some(primary) => ARCHIVED_RULESET_IDS.contains(&primary.as_str()),
        };
        if refused
            || ownership(candidate.package_lock()) != identity
            || seen.contains(candidate.closure_sha256())
        {
            continue;
        }
        seen.insert(candidate.closure_sha256().to_owned());
        let candidate_manifests = manifests(store, candidate.package_lock())?;
        let changed_format = current_manifests.iter().any(|(package_id, manifest)| {
            find(&candidate_manifests, package_id).is_some_and(|other| {
                (manifest.role, manifest.format_version) != (other.role, other.format_version)
            })
        });
        if changed_format {
            continue;
        }
        let mut item = JsonMap::new();
        item.insert("candidate_id".into(), candidate.candidate_id().into());
        item.insert("label".into(), label(&candidate_manifests).into());
        item.insert("closure_sha256".into(), candidate.closure_sha256().into());
        candidates.push(Json::Object(item));
    }
    let mut result = JsonMap::new();
    result.insert("campaign_id".into(), campaign_id.into());
    result.insert("candidates".into(), Json::Array(candidates));
    result.insert("current_label".into(), label(&current_manifests).into());
    result.insert("current_closure_sha256".into(), current.closure_sha256.clone().into());
    result.insert("retained_versions".into(), store.package_lock_lineage(campaign_id)?.len().into());
    Ok(owned_payload(&Json::Object(result))?)
}

pub async fn campaign_rules_update_options(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    campaign_id: &str,
) -> Outcome<JsonMap> {
    {
        let _operation = store.operation()?;
        let (bundled, id) = (Arc::clone(bundled), campaign_id.to_owned());
        store.call(move |store| Ok(offer_bundled_update(store, &bundled, &id))).await??;
    }
    let _operation = store.operation()?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    let id = campaign_id.to_owned();
    store.call(move |store| Ok(options_on(store, &id))).await?
}

// ---- Removed keys, over loaded YAML (`Data`); structured content converts its JSON. ----

fn data_from_json(value: &Json) -> Data {
    match value {
        Json::Null => Data::None,
        Json::Bool(flag) => Data::Bool(*flag),
        Json::Number(number) => match number.as_i64() {
            Some(integer) => Data::Int(integer),
            None => Data::Float(number.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(text) => Data::Str(text.clone()),
        Json::Array(items) => Data::List(items.iter().map(data_from_json).collect()),
        Json::Object(map) => {
            Data::Dict(map.iter().map(|(key, item)| (Data::Str(key.clone()), data_from_json(item))).collect())
        }
    }
}

/// A dict key as text.
fn key_text(key: &Data) -> String {
    match key {
        Data::None => "None".into(),
        Data::Bool(flag) => if *flag { "True" } else { "False" }.into(),
        Data::Int(number) => number.to_string(),
        Data::Float(number) => sylvia_base::json::float_repr(*number),
        Data::Str(text) => text.clone(),
        other => format!("{other:?}"),
    }
}

fn sequence(data: &Data) -> Option<&[Data]> {
    match data {
        Data::List(items) | Data::Tuple(items) => Some(items),
        _ => None,
    }
}

/// A type error for an unhashable item.
fn hashable_set(items: &[Data]) -> Outcome<Vec<&Data>> {
    if let Some(item) = items.iter().find(|item| !item.hashable()) {
        let name = match item {
            Data::List(_) => "list",
            Data::Dict(_) => "dict",
            Data::Set(_) => "set",
            _ => "tuple",
        };
        return Err(DomainError::type_error(format!("unhashable type: '{name}'")).into());
    }
    Ok(items.iter().collect())
}

/// The runtime sections that hold no saved campaign's data and no name one can hold: declarations
/// shared between tools, and what each kind of state may hold.
const UNSAVED_SECTIONS: [&str; 2] = ["parameter_declarations", STATE_KINDS];

/// The runtime records and fields the incoming runtime removes that a saved campaign can hold or
/// name.
///
/// A tool's own rules are what a rules update changes, so nothing inside a tool is compared here:
/// a campaign saves what a tool did, never its steps, conditions, costs or presentation. A saved
/// campaign names a tool only as an action the package declares (a story card's button, a queued
/// step, a pending decision), so a tool `declared` doesn't name goes unreported, and [`compare`]
/// reviews a declared one's inputs. Every other section's records and fields are compared in full.
fn runtime_removals(
    mut previous: Data,
    incoming: &Data,
    path: &str,
    declared: &BTreeSet<&str>,
    retired: &BTreeSet<String>,
    report: &mut Conflicts,
) -> Outcome<()> {
    if let Data::Dict(sections) = &mut previous {
        sections.retain(|(name, _)| name.as_str().is_none_or(|name| !UNSAVED_SECTIONS.contains(&name)));
        for (name, section) in sections.iter_mut() {
            if let (Some("tools"), Data::Dict(tools)) = (name.as_str(), section) {
                tools.retain(|(name, _)| {
                    name.as_str().is_none_or(|name| declared.contains(name) && !retired.contains(name))
                });
                for (_, tool) in tools.iter_mut() {
                    *tool = Data::None;
                }
            }
        }
    }
    let empty = BTreeSet::new();
    removed_keys(
        &previous,
        incoming,
        path,
        report,
        Removal { retain_references: false, retired_tools: &empty },
    )
}

#[derive(Clone, Copy)]
struct Removal<'a> {
    retain_references: bool,
    retired_tools: &'a BTreeSet<String>,
}

/// Conservatively flag removed runtime records and fields, without exposing their values.
fn removed_keys(
    old: &Data,
    new: &Data,
    path: &str,
    report: &mut Conflicts,
    options: Removal<'_>,
) -> Outcome<()> {
    if let Some(items) = sequence(old) {
        for field in ["id", "identity"] {
            let keyed = !items.is_empty()
                && items.iter().all(|item| {
                    matches!(item, Data::Dict(_)) && matches!(item.get_str(field), Some(Data::Str(_)))
                });
            if keyed {
                let incoming: Vec<(Data, Data)> = match sequence(new) {
                    Some(new_items) => {
                        let mut map: Vec<(Data, Data)> = Vec::new();
                        for item in new_items {
                            if let (Data::Dict(_), Some(key @ Data::Str(_))) = (item, item.get_str(field)) {
                                match map.iter_mut().find(|(existing, _)| data_key_eq(existing, key)) {
                                    Some(slot) => slot.1 = item.clone(),
                                    None => map.push((key.clone(), item.clone())),
                                }
                            }
                        }
                        map
                    }
                    None => Vec::new(),
                };
                let mut prior: Vec<(Data, Data)> = Vec::new();
                for item in items {
                    let key = item.get_str(field).expect("checked").clone();
                    match prior.iter_mut().find(|(existing, _)| data_key_eq(existing, &key)) {
                        Some(slot) => slot.1 = item.clone(),
                        None => prior.push((key, item.clone())),
                    }
                }
                return removed_keys(&Data::Dict(prior), &Data::Dict(incoming), path, report, options);
            }
        }
        let all_strings = items.iter().all(|item| matches!(item, Data::Str(_)));
        let mut references: Vec<&str> =
            if all_strings { items.iter().filter_map(Data::as_str).collect() } else { Vec::new() };
        references.sort_unstable();
        references.dedup();
        if path.ends_with(".links.tools") {
            references.retain(|reference| !options.retired_tools.contains(*reference));
        }
        if path.ends_with(".links.artifacts") {
            references.retain(|reference| *reference != PLAYER_CHANGES_PATH);
        }
        if options.retain_references && all_strings && !references.is_empty() {
            // A string is a sequence too, of its characters.
            let characters: Vec<Data>;
            let new_items = match new {
                Data::Str(text) => {
                    characters = text.chars().map(|c| Data::Str(c.to_string())).collect();
                    Some(characters.as_slice())
                }
                other => sequence(other),
            };
            let kept = match new_items {
                None => false,
                Some(new_items) => {
                    let incoming = hashable_set(new_items)?;
                    references.iter().all(|reference| {
                        incoming.iter().any(|item| data_key_eq(item, &Data::Str((*reference).to_owned())))
                    })
                }
            };
            if !kept {
                report.report(path, "An existing structured content reference is removed.");
            }
        }
        return Ok(());
    }
    let Data::Dict(old_items) = old else { return Ok(()) };
    if !matches!(new, Data::Dict(_)) {
        report.report(path, "An existing runtime collection changes representation.");
        return Ok(());
    }
    for (key, value) in old_items {
        let child = format!("{path}.{}", key_text(key));
        match new.get(key) {
            None => report.report(&child, "An existing content record or field is removed."),
            Some(other) if matches!(value, Data::Dict(_) | Data::List(_)) => {
                removed_keys(value, other, &child, report, options)?;
            }
            Some(_) => {}
        }
    }
    Ok(())
}

/// Whether an error is a value or type error.
fn value_or_type_error(error: &ActionError) -> Option<String> {
    let class = match error {
        ActionError::Domain(error) => error.python_class().to_owned(),
        ActionError::Store(sylvia_store::StoreError::Coded(coded)) => {
            coded.error_type.unwrap_or("CommandRejected").to_owned()
        }
        ActionError::Store(_) => return None,
    };
    matches!(
        class.as_str(),
        "ValueError" | "TypeError" | "JSONDecodeError" | "UnicodeDecodeError" | "ContentShapeError"
    )
    .then_some(class)
}

/// Retain declared content identities, knowledge audiences and reference edges.
fn compare_structured(
    store: &AuthorityStore,
    old: &PackageManifest,
    new: &PackageManifest,
    report: &mut Conflicts,
    retired: &BTreeSet<String>,
) -> Outcome<()> {
    if old.content_declarations_path != new.content_declarations_path {
        report.report(&old.package_id, "The existing content declaration binding changes.");
    }
    #[derive(Clone, Copy)]
    enum Contract {
        Knowledge,
        Declarations,
        Support,
    }
    let contracts = [
        (
            Some(CAMPAIGN_SETTING_KNOWLEDGE_PATH.to_owned()),
            CAMPAIGN_SETTING_KNOWLEDGE_BYTE_LIMIT,
            Contract::Knowledge,
        ),
        (old.content_declarations_path.clone(), CONTENT_DECLARATION_BYTE_LIMIT, Contract::Declarations),
        (Some(GAMEPLAY_SUPPORT_PATH.to_owned()), CONTENT_DECLARATION_BYTE_LIMIT, Contract::Support),
    ];
    let old_files: BTreeMap<&str, &str> = old.files.iter().map(|f| (f.path(), f.sha256())).collect();
    let new_files: BTreeMap<&str, &str> = new.files.iter().map(|f| (f.path(), f.sha256())).collect();
    for (path, bound, contract) in contracts {
        let Some(path) = path else { continue };
        let Some(old_sha) = old_files.get(path.as_str()) else { continue };
        if Some(old_sha) == new_files.get(path.as_str()) {
            continue;
        }
        if !new_files.contains_key(path.as_str()) {
            continue; // The ordinary manifest comparison already reports this removal.
        }
        let label = format!("{}.{path}", old.package_id);
        let compared = (|| -> Outcome<()> {
            let (a, b, c) = old.identity();
            let before = store.package_file_bytes(a, b, c, &path, bound as i64)?;
            let (a, b, c) = new.identity();
            let after = store.package_file_bytes(a, b, c, &path, bound as i64)?;
            let (Some(before), Some(after)) = (before, after) else {
                return Err(DomainError::value("Declared structured content is unavailable").into());
            };
            let removal = Removal { retain_references: true, retired_tools: retired };
            let canonical = |text: &str| -> Outcome<Data> {
                let value: Json =
                    serde_json::from_str(text).map_err(|e| DomainError::value(e.to_string()))?;
                Ok(data_from_json(&value))
            };
            match contract {
                Contract::Knowledge => {
                    let (prior, incoming) = (
                        parse_campaign_setting_knowledge_bytes(&before)?,
                        parse_campaign_setting_knowledge_bytes(&after)?,
                    );
                    removed_keys(
                        &canonical(&prior.canonical_json)?,
                        &canonical(&incoming.canonical_json)?,
                        &label,
                        report,
                        removal,
                    )?;
                    for fact in &prior.facts {
                        if let Some(other) = incoming.facts.iter().find(|item| item.identity == fact.identity)
                        {
                            if (&fact.known_by, &fact.source_path) != (&other.known_by, &other.source_path) {
                                report.report(
                                    &format!("{label}.{}", fact.identity),
                                    "An existing fact changes audience or source binding.",
                                );
                            }
                        }
                    }
                    let added =
                        incoming.private_references.iter().filter(|r| !prior.private_references.contains(r));
                    if added.clone().any(|reference| old_files.contains_key(reference.as_str())) {
                        report.report(&label, "An existing reference changes knowledge visibility.");
                    }
                }
                Contract::Declarations => {
                    let (prior, incoming) = (
                        parse_content_declarations_bytes(&before)?,
                        parse_content_declarations_bytes(&after)?,
                    );
                    removed_keys(
                        &canonical(&prior.canonical_json)?,
                        &canonical(&incoming.canonical_json)?,
                        &label,
                        report,
                        removal,
                    )?;
                    if (&prior.scope_id, &prior.scope_kind) != (&incoming.scope_id, &incoming.scope_kind) {
                        report.report(&label, "Existing content scope changes identity.");
                    }
                    fn subset<T: PartialEq>(a: &[T], b: &[T]) -> bool {
                        a.iter().all(|item| b.contains(item))
                    }
                    if !keeps_source_documents(&prior.source_authorities, &incoming.source_authorities)
                        || !subset(&prior.source_boundary_refs, &incoming.source_boundary_refs)
                    {
                        report.report(
                            &label,
                            "An existing content source authority or boundary reference changes.",
                        );
                    }
                    for item in &prior.inclusions {
                        if let Some(other) = incoming.inclusions.iter().find(|x| x.identity == item.identity)
                        {
                            if (&item.kind, &item.family, &item.disposition)
                                != (&other.kind, &other.family, &other.disposition)
                                || !item.sources.iter().all(|source| other.sources.contains(source))
                            {
                                report.report(
                                    &format!("{label}.{}", item.identity),
                                    "An existing content identity or source reference changes.",
                                );
                            }
                        }
                    }
                }
                Contract::Support => {
                    let (prior, incoming) =
                        (parse_gameplay_support_bytes(&before)?, parse_gameplay_support_bytes(&after)?);
                    removed_keys(
                        &canonical(&prior.canonical_json)?,
                        &canonical(&incoming.canonical_json)?,
                        &label,
                        report,
                        removal,
                    )?;
                }
            }
            Ok(())
        })();
        if let Err(error) = compared {
            match value_or_type_error(&error) {
                Some(class) => {
                    report.report(&label, &format!("Structured content cannot be compared safely: {class}."));
                }
                None => return Err(error),
            }
        }
    }
    Ok(())
}

/// A tool's runtime model behavior in the campaign's package and in the selected one, when both
/// runtimes declare it.
type ToolBehaviors = Option<[ModelToolBehavior; 2]>;

/// The reviewed change to a tool's state predicates, compared as whole predicates with the prior
/// declaration's: `Some(None)` when they are the same, `None` when the change is not reviewed. A
/// tool the model may call, before and after, may only lose some (`relaxed_state_predicates`):
/// it is offered in more states, and each call is still checked by the tool's own preconditions.
/// A required engine transition, before and after, with no required inputs may change them
/// (`engine_transition_predicates`): the engine runs it in other states, the model never supplies
/// its inputs, and each run is still checked by the tool's own preconditions. Any other change, or
/// a tool whose runtimes do not both say how it runs, is not reviewed.
fn state_predicate_change(
    prior: &ToolDeclaration,
    incoming: &ToolDeclaration,
    behaviors: ToolBehaviors,
) -> Option<Option<&'static str>> {
    let (old, new) = (&prior.state_predicates, &incoming.state_predicates);
    if old == new {
        return Some(None);
    }
    let within = |some: &[StatePredicate], all: &[StatePredicate]| some.iter().all(|item| all.contains(item));
    let transition = ModelToolBehavior::RequiredEngineTransition;
    let no_required = |tool: &ToolDeclaration| {
        tool.input_schema.get("required").is_none_or(|names| names.as_array().is_some_and(Vec::is_empty))
    };
    match behaviors? {
        [before, after] if before != transition && after != transition => {
            (within(new, old) && !within(old, new)).then_some(Some("relaxed_state_predicates"))
        }
        [before, after] if before == transition && after == transition => {
            (no_required(prior) && no_required(incoming)).then_some(Some("engine_transition_predicates"))
        }
        _ => None,
    }
}

/// The reviewed changes to a tool's inputs, or `None` when anything else changed. Reviewed: model
/// guidance (descriptions and Sylvia's annotations, `x-sylvia-gm-fact` and `x-sylvia-gm-role` among
/// them, and an optional or defaulted input hidden from the model, `x-sylvia-gm-model-hidden`),
/// what `ease_inside` takes out. Every call that was valid before is still valid, with two
/// exceptions: a dropped optional input, and a value typed for the first time. Also reviewed, each
/// checked against the prior declaration: the state predicate changes `state_predicate_change`
/// accepts; an input the host derived (`x-sylvia-gm-derived`) that is dropped
/// (`dropped_host_input`), since the model never supplied it; an optional input that is dropped
/// (`dropped_optional_inputs`); and a participant reference widened to an entity reference
/// (`widened_actor_reference`), since every participant's ID is its entity's ID, together with an
/// entity reference input the host now copies from it. No saved data holds such a call: the preview
/// already requires a completed turn, no pending rules decision and no unfinished action sequence,
/// so no saved tool arguments are checked or replayed against the new schema.
fn tool_input_change(
    prior: &ToolDeclaration,
    incoming: &ToolDeclaration,
    behaviors: ToolBehaviors,
) -> Option<Vec<&'static str>> {
    if (&incoming.name, &incoming.capability, &incoming.turn_statuses, &incoming.writers)
        != (&prior.name, &prior.capability, &prior.turn_statuses, &prior.writers)
    {
        return None;
    }
    let mut classes: Vec<&'static str> = Vec::new();
    classes.extend(state_predicate_change(prior, incoming, behaviors)?);
    let (mut before, mut after) = (prior.input_schema.clone(), incoming.input_schema.clone());
    const METADATA: [&str; 3] =
        ["x-sylvia-gm-model-required", "x-sylvia-gm-castable-spells", "x-sylvia-gm-value-aliases"];
    const REFERENCE: &str = "x-sylvia-gm-reference";
    const DERIVED: &str = "x-sylvia-gm-derived";
    let derived = |child: &Json| child.get(DERIVED).is_some_and(|value| !value.is_null());
    // `ease_inputs` keeps every old input; a tool's own optional input is the one exception. An
    // input the host derived may be dropped, since the model never supplied it, and so may an
    // optional one: a call the rules finish from saved state names each input it passes, and one
    // its tool doesn't declare is ignored (`tests/nested_call_inputs.rs`). A dropped required input
    // still stops the update: the tool did its work from that input, so without it the same name
    // does something else. A removed choice has no such exception (`ease_choices`): the engine
    // ignores a dropped input and refuses a removed choice.
    let (Some(old), Some(new)) = (
        before.get("properties").and_then(Json::as_object),
        after.get("properties").and_then(Json::as_object),
    ) else {
        return None;
    };
    let dropped: Vec<String> = old.keys().filter(|name| !new.contains_key(*name)).cloned().collect();
    if !dropped.is_empty() {
        let needed = |name: &String| match before.get("required") {
            None => false,
            Some(Json::Array(names)) => names.iter().any(|other| other.as_str() == Some(name)),
            Some(_) => true,
        };
        let (host, model): (Vec<&String>, Vec<&String>) =
            dropped.iter().partition(|name| derived(&before["properties"][*name]));
        if model.iter().any(|name| needed(name)) {
            return None;
        }
        if !host.is_empty() {
            classes.push("dropped_host_input");
        }
        if !model.is_empty() {
            classes.push("dropped_optional_inputs");
        }
        if let Some(properties) = before.get_mut("properties").and_then(Json::as_object_mut) {
            properties.retain(|name, _| !dropped.contains(name));
        }
        if let Some(names) = before.get_mut("required").and_then(Json::as_array_mut) {
            names.retain(|name| !dropped.iter().any(|gone| name.as_str() == Some(gone)));
        }
    }
    // A tool never takes an input it doesn't declare, whatever its schema says.
    let now_required = ease_inputs(&mut before, &mut after, true, &mut classes)?;
    let names: Vec<String> = before.get("properties")?.as_object()?.keys().cloned().collect();
    // A participant reference may widen to an entity reference, and an entity reference input
    // the model gave may instead be copied by the host from a widened one.
    let reference = |properties: &Json, name: &str| {
        properties.get(name).and_then(|child| child.get(REFERENCE)).and_then(Json::as_str).map(str::to_owned)
    };
    let widened: Vec<String> = names
        .iter()
        .filter(|name| {
            reference(&before["properties"], name).as_deref() == Some("participant")
                && reference(&after["properties"], name).as_deref() == Some("entity")
        })
        .cloned()
        .collect();
    if !widened.is_empty() {
        classes.push("widened_actor_reference");
    }
    for name in &names {
        let (Some(Json::Object(mut left)), Some(Json::Object(mut right))) =
            (before["properties"].get(name).cloned(), after["properties"].get(name).cloned())
        else {
            return None;
        };
        if widened.contains(name) {
            right.insert(REFERENCE.into(), "participant".into());
        }
        let entity = Some(&Json::from("entity"));
        let copies_widened = |value: &Json| {
            widened
                .iter()
                .any(|source| same_value(value, &serde_json::json!({"kind": "copy", "source": source})))
        };
        if right.get(DERIVED).is_some_and(copies_widened)
            && !left.contains_key(DERIVED)
            && left.get(REFERENCE) == entity
            && right.get(REFERENCE) == entity
        {
            right.shift_remove(DERIVED);
        }
        // An input now hidden from the model is guidance, as long as an earlier call that left it
        // out is still complete: it is optional, or it has a default the host fills.
        let hidden = |child: &JsonMap| child.get("x-sylvia-gm-model-hidden") == Some(&Json::Bool(true));
        if hidden(&right) && !hidden(&left) && now_required.contains(name) && !right.contains_key("default") {
            return None;
        }
        for child in [&mut left, &mut right] {
            if let Some(flag) =
                child.shift_remove("x-sylvia-gm-model-hidden").filter(|value| !value.is_null())
            {
                if !flag.is_boolean() {
                    return None;
                }
            }
            if let Some(fact) = child.shift_remove("x-sylvia-gm-fact").filter(|value| !value.is_null()) {
                if !fact.is_object() {
                    return None;
                }
            }
            if let Some(role) = child.shift_remove("x-sylvia-gm-role").filter(|value| !value.is_null()) {
                if !role.is_string() {
                    return None;
                }
            }
            for key in METADATA {
                let value = child.shift_remove(key);
                if let Some(value) = value.filter(|value| !value.is_null()) {
                    let valid = if key.ends_with("value-aliases") {
                        value.as_object().is_some_and(|aliases| aliases.values().all(Json::is_string))
                    } else {
                        value.is_boolean()
                    };
                    if !valid {
                        return None;
                    }
                }
            }
            if let Some(scope) =
                child.shift_remove("x-sylvia-gm-spell-scope").filter(|scope| !scope.is_null())
            {
                if !scope.as_array().is_some_and(|items| items.iter().all(Json::is_string)) {
                    return None;
                }
            }
        }
        ease_inside(&mut left, &mut right, &mut classes)?;
        let write = |schema: &mut JsonMap, value: JsonMap| {
            if let Some(Json::Object(properties)) = schema.get_mut("properties") {
                properties.insert(name.clone(), Json::Object(value));
            }
        };
        write(&mut before, left);
        write(&mut after, right);
    }
    for schema in [&mut before, &mut after] {
        if let Some(exposure) = schema.shift_remove("x-sylvia-gm-exposure").filter(|value| !value.is_null()) {
            if !exposure.is_object() {
                return None;
            }
        }
        if let Some(contract) =
            schema.shift_remove("x-sylvia-gm-argument-contracts").filter(|value| !value.is_null())
        {
            if !contract.is_object() {
                return None;
            }
        }
    }
    if !same_value(&Json::Object(before), &Json::Object(after)) {
        return None;
    }
    if classes.is_empty() {
        classes.push("changed_model_guidance");
    }
    Some(classes)
}

/// The one question the review asks of a set of inputs, a tool's own or the fields of an object
/// inside one: is every call that was valid before still valid? Every old input is still there, no
/// input becomes required, and a new one is optional. `None` when that fails. Otherwise what
/// changed is taken out of both schemas and named in `classes`, so the rest can be compared whole,
/// and the names still required are returned. `closed` says an undeclared input was refused
/// before: where one was let through, an earlier call may hold anything under a new input's name.
fn ease_inputs(
    before: &mut JsonMap,
    after: &mut JsonMap,
    closed: bool,
    classes: &mut Vec<&'static str>,
) -> Option<BTreeSet<String>> {
    let mut note = |class| {
        if !classes.contains(&class) {
            classes.push(class);
        }
    };
    let required = |schema: &mut JsonMap| -> Option<BTreeSet<String>> {
        match schema.shift_remove("required") {
            None => Some(BTreeSet::new()),
            Some(Json::Array(names)) => names.iter().map(|name| name.as_str().map(str::to_owned)).collect(),
            Some(_) => None,
        }
    };
    let (was_required, now_required) = (required(before)?, required(after)?);
    if !now_required.is_subset(&was_required) {
        return None;
    }
    if now_required != was_required {
        note("relaxed_required_inputs");
    }
    let old = before.get("properties")?.as_object()?;
    let new = after.get_mut("properties")?.as_object_mut()?;
    // A field dropped inside an input stops the update: the rules pass a saved object on whole, so
    // the field still reaches the tool, where a dropped input stays behind
    // (`tests/nested_call_inputs.rs`).
    if !old.keys().all(|name| new.contains_key(name)) {
        return None;
    }
    if new.len() > old.len() {
        if !closed || new.keys().any(|name| !old.contains_key(name) && now_required.contains(name)) {
            return None;
        }
        note("added_optional_inputs");
        new.retain(|name, _| old.contains_key(name));
    }
    Some(now_required)
}

/// The second exception to "every call that was valid before is still valid": a value typed for the
/// first time, here a bare object given its shape and in `ease_choices` any text given a list. The
/// old rules never said what they took and the new ones write it down. The risk is a value a save
/// still holds that the new type leaves out: a call the rules finish with it is refused
/// (`tests/nested_call_inputs.rs`).
fn ease_first_type(before: &JsonMap, after: &mut JsonMap, classes: &mut Vec<&'static str>) {
    let object = Some(&Json::from("object"));
    if before.get("type") == object && after.get("type") == object && before.len() == 1 && after.len() > 1 {
        *after = before.clone();
        if !classes.contains(&"typed_object_inputs") {
            classes.push("typed_object_inputs");
        }
    }
}

/// The same question for the text an input or a field takes: it may gain choices, take any text
/// where it took a list, or get its first list (`ease_first_type`). A dropped input is ignored by
/// the engine; a removed choice is refused by it, so losing one stops the update: the rules may
/// still pass on a choice a save holds. Inside an input the engine doesn't check a choice, and the
/// tool would run with one it doesn't know.
fn ease_choices(before: &mut JsonMap, after: &mut JsonMap, classes: &mut Vec<&'static str>) -> Option<()> {
    let choices = |schema: &JsonMap| match schema.get("enum") {
        None | Some(Json::Null) => Some(None),
        Some(Json::Array(values)) if !values.is_empty() => values
            .iter()
            .map(|value| value.as_str().map(str::to_owned))
            .collect::<Option<BTreeSet<String>>>()
            .map(Some),
        Some(_) => None,
    };
    let string = Some(&Json::from("string"));
    if before.get("type") != string || after.get("type") != string || before.get("enum") == after.get("enum")
    {
        return Some(());
    }
    let (old, new) = (choices(before)?, choices(after)?);
    if old.zip(new).is_some_and(|(old, new)| !old.is_subset(&new)) {
        return None;
    }
    if !classes.contains(&"changed_input_choices") {
        classes.push("changed_input_choices");
    }
    before.shift_remove("enum");
    after.shift_remove("enum");
    Some(())
}

/// The same question for a number: one that took whole numbers may take any number. Its limits are
/// compared whole. The other way round stops the update, since an earlier call may hold a fraction.
fn ease_number(before: &JsonMap, after: &mut JsonMap, classes: &mut Vec<&'static str>) {
    let is = |schema: &JsonMap, kind: &str| schema.get("type").and_then(Json::as_str) == Some(kind);
    if is(before, "integer") && is(after, "number") {
        after.insert("type".into(), "integer".into());
        if !classes.contains(&"widened_number_inputs") {
            classes.push("widened_number_inputs");
        }
    }
}

/// Whether every source document stays: its id, its document, its media type and its licence. Its
/// version and hash say which text of the document a version was made from, and a Ruleset compiled
/// from `ruleset-source.yaml` names that file here and a Setting names its own files, so both change
/// with every revision. No campaign saves them.
fn keeps_source_documents(before: &[ContentSourceAuthority], after: &[ContentSourceAuthority]) -> bool {
    fn document(source: &ContentSourceAuthority) -> [&str; 4] {
        [&source.identity, &source.document_id, &source.media_type, &source.license_id]
    }
    before.iter().all(|source| after.iter().any(|other| document(other) == document(source)))
}

/// Takes out of an input what the review accepts, at every depth: its description, which tells the
/// model what to pass and never decides whether a call is valid, its first type, its choices, a whole
/// number that became any number, and `ease_inputs` for every object inside it. It goes through an object's `properties` and an
/// array's `items`, and nowhere else. Whatever it leaves is compared whole.
fn ease_inside(before: &mut JsonMap, after: &mut JsonMap, classes: &mut Vec<&'static str>) -> Option<()> {
    for schema in [&mut *before, &mut *after] {
        if schema.get("description").is_some_and(Json::is_string) {
            schema.shift_remove("description");
        }
    }
    ease_first_type(before, after, classes);
    ease_choices(before, after, classes)?;
    ease_number(before, after, classes);
    if [&*before, &*after].iter().all(|schema| schema.get("properties").and_then(Json::as_object).is_some()) {
        let closed = before.get("additionalProperties") == Some(&Json::Bool(false))
            && !before.contains_key("patternProperties");
        ease_inputs(before, after, closed, classes)?;
        let (old, new) =
            (before.get_mut("properties")?.as_object_mut()?, after.get_mut("properties")?.as_object_mut()?);
        for (name, field) in old.iter_mut() {
            if let (Some(field), Some(other)) =
                (field.as_object_mut(), new.get_mut(name).and_then(Json::as_object_mut))
            {
                ease_inside(field, other, classes)?;
            }
        }
    }
    let items = before.get_mut("items").and_then(Json::as_object_mut);
    if let (Some(items), Some(other)) = (items, after.get_mut("items").and_then(Json::as_object_mut)) {
        ease_inside(items, other, classes)?;
    }
    Some(())
}

/// An object source that keeps every earlier field and only adds fields. A fixed (`literal`) field
/// may change its value: it is display text the panel shows, never a saved view or binding.
fn panel_source_adds_fields(prior: &Option<JsonMap>, incoming: &Option<JsonMap>) -> bool {
    let (Some(before), Some(after)) = (prior, incoming) else { return false };
    let without = |map: &JsonMap| -> Json {
        Json::Object(
            map.iter().filter(|(key, _)| *key != "fields").map(|(k, v)| (k.clone(), v.clone())).collect(),
        )
    };
    if !same_value(&without(before), &without(after)) {
        return false;
    }
    match (before.get("fields"), after.get("fields")) {
        (Some(Json::Object(old)), Some(Json::Object(new))) => {
            let literal = |field: &Json| field.get("kind").and_then(Json::as_str) == Some("literal");
            old.iter().all(|(name, value)| {
                new.get(name)
                    .is_some_and(|other| same_value(other, value) || (literal(value) && literal(other)))
            })
        }
        _ => false,
    }
}

/// Compare saved actions against the single-recipient template as before. Sibling cast
/// modes with fresh IDs cannot be referenced by an old pin or queue. A sibling keeps every
/// fixed input of the single-recipient action and may fix more of its own. Never filter an
/// existing ID, a different tool, or an action that drops or changes one of those fixed inputs.
fn without_added_cast_modes(
    old: &SurfaceDeclaration,
    new: &SurfaceDeclaration,
) -> Option<SurfaceDeclaration> {
    if new.renderer.as_deref() != Some("coordinate_map") {
        return None;
    }
    let anchor = new.actions.iter().find(|action| {
        action.get("bindings").and_then(Json::as_object).is_some_and(|bindings| {
            ["actor", "spell", "slot", "target"]
                .iter()
                .all(|key| bindings.values().any(|v| v.as_str() == Some(*key)))
        })
    })?;
    let original = anchor.get("bindings")?.as_object()?;
    let mut comparable = new.clone();
    comparable.actions.retain(|action| {
        if old.actions.iter().any(|saved| saved.get("id") == action.get("id"))
            || ["intent", "actor_reference"].iter().any(|field| action.get(*field) != anchor.get(*field))
            || !keeps_fixed_inputs(anchor.get("params"), action.get("params"))
        {
            return true;
        }
        let Some(bindings) = action.get("bindings").and_then(Json::as_object) else { return true };
        let mut aim = 0;
        for (param, source) in bindings {
            match source.as_str() {
                Some("actor" | "spell" | "slot") if original.get(param) == Some(source) => (),
                Some("targets" | "aim_point" | "orientation") => aim += 1,
                _ => return true,
            }
        }
        aim > 1
            || original
                .iter()
                .any(|(param, source)| source != "target" && bindings.get(param) != Some(source))
    });
    (comparable.actions.len() < new.actions.len()).then_some(comparable)
}

/// Every fixed input of `anchor` appears in `action` with the same value; `action` may add more.
fn keeps_fixed_inputs(anchor: Option<&Json>, action: Option<&Json>) -> bool {
    let Some(anchor) = anchor else {
        return true;
    };
    match (anchor.as_object(), action.map(Json::as_object)) {
        (Some(fixed), Some(Some(action))) => {
            fixed.iter().all(|(name, value)| action.get(name) == Some(value))
        }
        (Some(fixed), None) => fixed.is_empty(),
        _ => Some(anchor) == action,
    }
}

/// The old panel with its fixed casts replaced by the new panel's cast template, when that is the
/// change: every action that cast a fixed spell (`params.spell`) is gone, and the new panel has
/// exactly one action with the same intent that binds the spell and slot from the player's choice
/// and may take each of those spells. The template stands wherever the new panel puts it, so an
/// action added before it changes nothing. The other actions are then compared as before (equal,
/// leaving out measured inputs, or with actions added). A saved
/// button, pin or queued step that named a fixed cast finds no such action and is dropped as the
/// panel's own missing actions are; the preview already requires a finished action sequence.
fn casts_become_template(
    a: &SurfaceDeclaration,
    b: &SurfaceDeclaration,
    tools: &[ToolDeclaration],
) -> Option<SurfaceDeclaration> {
    let fixed_spell = |params: Option<&Json>| params.and_then(|params| params.get("spell")).cloned();
    let (casts, others): (Vec<_>, Vec<_>) =
        a.actions.iter().cloned().partition(|action| fixed_spell(action.get("params")).is_some());
    let intent = casts.first()?.get("intent");
    if casts.iter().any(|cast| cast.get("intent") != intent) {
        return None;
    }
    let mut templates = b.actions.iter().enumerate().filter(|(_, action)| {
        let binds = |source: &str| {
            action
                .get("bindings")
                .and_then(Json::as_object)
                .is_some_and(|bindings| bindings.values().any(|value| value.as_str() == Some(source)))
        };
        action.get("intent") == intent
            && fixed_spell(action.get("params")).is_none()
            && binds("spell")
            && binds("slot")
    });
    let (Some((place, template)), None) = (templates.next(), templates.next()) else { return None };
    // A tool that lists its spells must still list each one the old panel cast.
    let listed = tools
        .iter()
        .find(|tool| intent.and_then(Json::as_str) == Some(tool.name.as_str()))
        .and_then(|tool| tool.input_schema.get("properties")?.get("spell")?.get("enum")?.as_array());
    if listed.is_some_and(|listed| {
        casts.iter().filter_map(|cast| fixed_spell(cast.get("params"))).any(|spell| !listed.contains(&spell))
    }) {
        return None;
    }
    let before = others
        .iter()
        .filter(|old| b.actions[..place].iter().any(|action| action.get("id") == old.get("id")))
        .count();
    let mut replaced = a.clone();
    replaced.actions = others;
    replaced.actions.insert(before, template.clone());
    Some(replaced)
}

fn tool_equal(a: &ToolDeclaration, b: &ToolDeclaration) -> bool {
    (&a.name, &a.capability, &a.state_predicates, &a.turn_statuses, &a.writers)
        == (&b.name, &b.capability, &b.state_predicates, &b.turn_statuses, &b.writers)
        && same_value(&Json::Object(a.input_schema.clone()), &Json::Object(b.input_schema.clone()))
}

/// A surface's actions as saved buttons, pins and queued steps depend on them: each without what the
/// panels read anew whenever they ask about it. That is its declared cost, which only words the reason
/// it can't be taken, who has it (`granted_when`), and what it asks the player to pick (`choices`).
fn action_contracts(surface: &SurfaceDeclaration) -> Vec<Json> {
    surface
        .actions
        .iter()
        .map(|action| {
            let mut contract = action.clone();
            for read_anew in ["cost", "granted_when", "choices"] {
                contract.shift_remove(read_anew);
            }
            Json::from(contract)
        })
        .collect()
}

fn surface_presentation_equal(a: &SurfaceDeclaration, b: &SurfaceDeclaration) -> bool {
    (&a.title, &a.renderer, &a.capability) == (&b.title, &b.renderer, &b.capability)
        && same_value(&Json::Array(action_contracts(a)), &Json::Array(action_contracts(b)))
}

/// The same panel, its old actions kept: each still there in the same order, unchanged but for
/// its cost or for fixed inputs its tool now measures, with any new actions between or after
/// them. Returns whether an action leaves out a measured input and whether actions were added, or
/// `None` when an old action is gone, moved or changed otherwise. A saved button, pin or queued
/// step names an old action and re-resolves its inputs from the current panel, so each still
/// finds the same one, and a measured value replaces any fixed one it gave.
fn actions_kept(
    a: &SurfaceDeclaration,
    b: &SurfaceDeclaration,
    tools: &[ToolDeclaration],
) -> Option<(bool, bool)> {
    if (&a.title, &a.renderer, &a.capability) != (&b.title, &b.renderer, &b.capability) {
        return None;
    }
    let mut kept = action_contracts(b).into_iter();
    let mut measured = false;
    for old in action_contracts(a) {
        loop {
            let new = kept.next()?;
            if same_value(&old, &new) {
                break;
            }
            if leaves_out_measured_inputs(&old, &new, tools) {
                measured = true;
                break;
            }
        }
    }
    Some((measured, b.actions.len() > a.actions.len()))
}

/// The same action but for its `params`, which keep every value they still give, and every input
/// left out is a measured fact (`x-sylvia-gm-fact`) of the action's tool in the new package.
fn leaves_out_measured_inputs(old: &Json, new: &Json, tools: &[ToolDeclaration]) -> bool {
    let rest = |action: &Json| {
        let mut rest = action.clone();
        if let Some(fields) = rest.as_object_mut() {
            fields.shift_remove("params");
        }
        rest
    };
    if !same_value(&rest(old), &rest(new)) {
        return false;
    }
    let (Some(before), Some(after)) =
        (old.get("params").and_then(Json::as_object), new.get("params").and_then(Json::as_object))
    else {
        return false;
    };
    let intent = old.get("intent").and_then(Json::as_str).unwrap_or_default();
    let measured = |input: &str| {
        tools.iter().any(|tool| {
            tool.name == intent
                && tool
                    .input_schema
                    .get("properties")
                    .and_then(|properties| properties.get(input))
                    .is_some_and(|property| property.get("x-sylvia-gm-fact").is_some_and(Json::is_object))
        })
    };
    after.iter().all(|(key, value)| before.get(key).is_some_and(|old| same_value(old, value)))
        && before.keys().filter(|key| !after.contains_key(*key)).all(|key| measured(key))
}

/// An added character field in plain words: its name with spaces, capitalised.
fn state_field_label(name: &str) -> String {
    let words = name.replace('_', " ");
    let mut chars = words.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// The preview's line for character fields an update adds, or nothing when it adds none.
fn added_fields_notice(labels: &[String]) -> String {
    if labels.is_empty() {
        return String::new();
    }
    format!("Characters can now record {}. ", plain_list(labels))
}

/// Names as a sentence would list them: "A", "A and B", "A, B and C".
fn plain_list(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// Keep ownership, state and character contracts and panel bindings intact; the reviewed changes it
/// accepted.
fn compare(
    old: &PackageManifest,
    new: &PackageManifest,
    report: &mut Conflicts,
    retired: &BTreeSet<String>,
    behaviors: &BTreeMap<String, [ModelToolBehavior; 2]>,
) -> Vec<&'static str> {
    let path = &old.package_id;
    let mut reviewed = Vec::new();
    if old.role != new.role || old.format_version != new.format_version {
        report.report(path, "Package role or snapshot format changes.");
    }
    let edges = |manifest: &PackageManifest| -> BTreeSet<(String, String, String)> {
        manifest
            .dependencies
            .iter()
            .map(|e| (e.package_id().to_owned(), e.kind().to_owned(), e.namespace().to_owned()))
            .collect()
    };
    if !edges(old).is_subset(&edges(new)) {
        report.report(path, "An inherited dependency is removed or changes ownership.");
    }
    let contract_changed = "An existing contract changes or is removed; explicit adaptation is required.";
    for prior in &old.tools {
        let other = new.tools.iter().rev().find(|tool| tool.name == prior.name);
        if other.is_some_and(|other| tool_equal(other, prior)) {
            continue;
        }
        if retired.contains(&prior.name) && other.is_none() {
            reviewed.push("retired_unavailable_actions");
            continue;
        }
        let known = behaviors.get(&prior.name).copied();
        if let Some(changes) = other.and_then(|other| tool_input_change(prior, other, known)) {
            reviewed.extend(changes);
            continue;
        }
        report.report(&format!("{path}.tools.{}", prior.name), contract_changed);
    }
    for prior in &old.state_schemas {
        let other = new.state_schemas.iter().rev().find(|item| item.key == prior.key);
        if !other.is_some_and(|other| prior.same_contract(other)) {
            report.report(&format!("{path}.state_schemas.{}", prior.key), contract_changed);
        }
    }
    for prior in &old.participant_artifacts {
        let other = new.participant_artifacts.iter().rev().find(|item| item.kind == prior.kind);
        let Some((other, added)) = other.and_then(|other| Some((other, prior.fields_added_by(other)?)))
        else {
            report.report(&format!("{path}.participant_artifacts.{}", prior.kind), contract_changed);
            continue;
        };
        if !added.is_empty() {
            reviewed.push("added_character_fields");
        }
        let checks = (&prior.initial_state_validation, &other.initial_state_validation);
        if !same_optional_object(checks.0.as_ref(), checks.1.as_ref()) {
            reviewed.push("changed_character_creation");
        }
    }
    let subset = |a: Vec<&str>, b: Vec<&str>| a.iter().all(|item| b.contains(item));
    if !subset(
        old.capabilities.iter().map(String::as_str).collect(),
        new.capabilities.iter().map(String::as_str).collect(),
    ) {
        report.report(&format!("{path}.capabilities"), "Existing content is removed.");
    }
    if !subset(
        old.prompt_fragments.iter().map(|x| x.identity.as_str()).collect(),
        new.prompt_fragments.iter().map(|x| x.identity.as_str()).collect(),
    ) {
        report.report(&format!("{path}.prompt_fragments"), "Existing content is removed.");
    }
    // The lines about what a version changes are read before an update. No campaign holds or names
    // them, so a version may drop the file, and its link in the content declarations.
    let kept = old.files.iter().map(|x| x.path()).filter(|path| *path != PLAYER_CHANGES_PATH).collect();
    if !subset(kept, new.files.iter().map(|x| x.path()).collect()) {
        report.report(&format!("{path}.files"), "Existing content is removed.");
    }
    for surface in &old.ui_surfaces {
        let other = new.ui_surfaces.iter().rev().find(|item| item.identity == surface.identity);
        if let Some(other) = other {
            let comparable = without_added_cast_modes(surface, other);
            if comparable.is_some() {
                reviewed.push("additional_cast_modes");
            }
            let other = comparable.as_ref().unwrap_or(other);
            // Fixed casts that became one cast template are compared as that template.
            let templated = casts_become_template(surface, other, &new.tools);
            if templated.is_some() {
                reviewed.push("cast_template_replaces_fixed_casts");
            }
            let surface = templated.as_ref().unwrap_or(surface);
            let equal = surface_presentation_equal(surface, other);
            let kept = if equal { None } else { actions_kept(surface, other, &new.tools) };
            if kept.is_some_and(|(measured, _)| measured) {
                reviewed.push("panel_inputs_measured");
            }
            if kept.is_some_and(|(_, added)| added) {
                reviewed.push("added_panel_actions");
            }
            if (equal || kept.is_some())
                && surface
                    .allowed_placements
                    .iter()
                    .all(|placement| other.allowed_placements.contains(placement))
            {
                if same_optional_object(surface.source.as_ref(), other.source.as_ref()) {
                    continue;
                }
                if panel_source_adds_fields(&surface.source, &other.source) {
                    reviewed.push("added_panel_data");
                    continue;
                }
            }
        }
        report.report(
            &format!("{path}.panels.{}", surface.identity),
            "An existing panel is removed or its saved view/binding becomes incompatible.",
        );
    }
    let inventory = |manifest: &PackageManifest| {
        manifest.ui_surfaces.iter().any(|s| s.renderer_kind() == Some(Renderer::Inventory))
    };
    if inventory(old) != inventory(new) {
        report.report(
            &format!("{path}.panels.inventory"),
            "Changing the inventory panel representation requires adaptation.",
        );
    }
    for surface in &new.ui_surfaces {
        if surface.renderer.is_some()
            && !old.ui_surfaces.iter().any(|prior| prior.identity == surface.identity)
            && !surface.allowed_placements.iter().any(|placement| placement == "docked")
        {
            report.report(
                &format!("{path}.panels.{}", surface.identity),
                "A new panel must allow sidebar placement.",
            );
        }
    }
    reviewed
}

/// What `incoming` changes for the player since `prior`, in its author's words. A file that is
/// missing, unreadable or over its limits says nothing: the lines never stop an update.
fn player_changes(
    store: &AuthorityStore,
    prior: &PackageManifest,
    incoming: &PackageManifest,
) -> Vec<VersionChanges> {
    let lines = |manifest: &PackageManifest| -> Vec<VersionChanges> {
        let (id, version, sha256) = manifest.identity();
        let limit = PLAYER_CHANGES_BYTE_LIMIT as i64;
        let bytes = store.package_file_bytes(id, version, sha256, PLAYER_CHANGES_PATH, limit);
        let bytes = bytes.ok().flatten().unwrap_or_default();
        parse_player_changes(&bytes, version).unwrap_or_default()
    };
    changes_since(&lines(incoming), &prior.version, &lines(prior)).to_vec()
}

/// How a campaign's saved records are held to the packages of an update.
struct SavedRecords<'a> {
    store: &'a AuthorityStore,
    campaign_id: &'a str,
    old: &'a [(String, PackageManifest)],
    new: &'a [(String, PackageManifest)],
}

impl Fits for SavedRecords<'_> {
    fn sheet(&self, participant: &Participant, data: &JsonMap) -> Outcome<bool> {
        let Some(manifest) = find(self.old, participant.package_id()) else { return Ok(false) };
        Ok(self.store.mechanic_mutations_are_owned(
            self.campaign_id,
            &manifest.package_id,
            &manifest.version,
            &manifest.content_sha256,
            &MechanicOutcome {
                result: JsonMap::new(),
                mutations: Vec::new(),
                consequences: Vec::new(),
                choice: None,
                participant_mutations: vec![ParticipantMutation {
                    participant_id: participant.participant_id().to_owned(),
                    data: data.clone(),
                }],
            },
        )?)
    }

    /// Current values and references, without recalculating creation-time outputs.
    fn state(&self, state: &JsonMap) -> Outcome<Vec<(String, String)>> {
        let mut faults = Vec::new();
        for (_, manifest) in self.new {
            let mechanics: Vec<Json> = manifest
                .state_schemas
                .iter()
                .filter_map(|declaration| {
                    let identity = format!("{}.{}", manifest.package_id, declaration.key);
                    state.get(&identity).map(|value| {
                        serde_json::json!({"namespace": manifest.package_id, "key": declaration.key, "value": value})
                    })
                })
                .collect();
            let payload = serde_json::json!({"initial_state": {"mechanics": mechanics}});
            let Json::Object(payload) = payload else { unreachable!() };
            match crate::plan_state_admission::validate_starting_declarations(
                &payload,
                &manifest.package_id,
                &manifest.version,
                &manifest.state_schemas,
            ) {
                Ok(()) => {}
                Err(DomainError::Diagnosed { error_type: "ContentShapeError", diagnostics, .. }) => {
                    faults.extend(diagnostics.into_iter().map(|diagnostic| {
                        let path = diagnostic.path.clone().unwrap_or_else(|| "None".into());
                        let message = diagnostic.message.replace("Starting field", "Saved field");
                        (format!("{}:{path}", manifest.package_id), message)
                    }));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(faults)
    }
}

/// A campaign none of whose saved values change.
fn uncorrected(campaign: &CampaignState) -> Corrected {
    Corrected { state: campaign.state.clone(), ..Corrected::default() }
}

/// The preview, under the caller's lane.
fn preview_on(store: &AuthorityStore, campaign_id: &str, candidate_id: &str) -> Outcome<JsonMap> {
    Ok(review(store, campaign_id, candidate_id)?.0)
}

/// The preview, and the saved values the update corrects, under the caller's lane.
fn review(
    store: &AuthorityStore,
    campaign_id: &str,
    candidate_id: &str,
) -> Outcome<(JsonMap, Vec<ValueCorrection>)> {
    let snapshot = store.snapshot(campaign_id)?;
    let current = store.current_package_lock(campaign_id)?;
    let candidate = store.package_candidate(candidate_id)?;
    let (old, new) = (manifests(store, &current.package_lock)?, manifests(store, candidate.package_lock())?);
    let mut report = Conflicts::default();
    let state = &snapshot.state;
    if state.lifecycle != LifecycleState::Active || state.writer != WriterRole::Dm {
        report.report("campaign", "Select an active, playable campaign.");
    }
    // Stopping the session keeps the TURN of an open question, so only the question is named.
    if let Some(pending) = store.pending_mechanics_action(campaign_id)? {
        report.report("session", question_first(&pending));
    } else if store.current_open_turn(campaign_id)?.is_some()
        || !snapshot.turns.iter().any(|(_, status)| *status == TurnStatus::Completed)
    {
        report
            .report("session", "Use Stop Session to reach a completed TURN checkpoint, then preview again.");
    }
    for context in store.campaign_session_contexts(campaign_id, &[])? {
        let queue = context.messages.iter().rev().find(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content_kind() == Some(ContentKind::ActionSequence)
        });
        if let Some(queue) = queue {
            let unfinished = match queue.content().get("steps") {
                Some(Json::Array(steps)) => steps.iter().any(|step| {
                    step.as_object().is_none_or(|step| step.get("status") != Some(&Json::from("committed")))
                }),
                _ => true,
            };
            if unfinished {
                report.report("session", "Clear or finish the current action sequence before updating.");
                break;
            }
        }
    }
    if ownership(&current.package_lock) != ownership(candidate.package_lock()) {
        report.report("snapshot", "Select a snapshot of this campaign's Ruleset and Campaign Setting.");
    }
    if candidate.package_lock().entries().iter().any(|e| ARCHIVED_RULESET_IDS.contains(&e.package_id())) {
        report.report("snapshot", "An archived executable Ruleset cannot be adopted.");
    }
    if current.closure_sha256 == candidate.closure_sha256() {
        report.report("snapshot", "This campaign already uses the selected exact version.");
    }
    let mut changes = Vec::new();
    let mut tool_changes = Vec::new();
    let mut added_panels: Vec<Json> = Vec::new();
    let mut added_fields: Vec<String> = Vec::new();
    let ruleset = ownership(&current.package_lock).0;
    let mut told: Vec<VersionChanges> = Vec::new();
    let records = SavedRecords { store, campaign_id, old: &old, new: &new };
    let mut corrected: Option<Corrected> = None;
    let mut settled = Settled::default();
    let runtime_of = |manifest: &PackageManifest| -> Outcome<Option<Vec<u8>>> {
        let (a, b, c) = manifest.identity();
        Ok(store.package_file_bytes(a, b, c, PACKAGE_RUNTIME_PATH, PACKAGE_RUNTIME_BYTE_LIMIT as i64)?)
    };
    for (package_id, prior) in &old {
        let Some(incoming) = find(&new, package_id) else {
            report.report(package_id, "An existing package is removed.");
            continue;
        };
        let old_raw = if prior.files.iter().any(|file| file.path() == PACKAGE_RUNTIME_PATH) {
            runtime_of(prior)?
        } else {
            None
        };
        let mut retired: BTreeSet<String> = BTreeSet::new();
        for tool in &prior.tools {
            if incoming.tools.iter().any(|other| other.name == tool.name) {
                continue;
            }
            if let Some(raw) = &old_raw {
                if package_tool_permanently_refused(package_id, tool, raw).map_err(runtime_failure)? {
                    retired.insert(tool.name.clone());
                }
            }
        }
        // How each tool whose state predicates change runs, before and after. A runtime that
        // cannot say leaves the tool out, so its change is not reviewed.
        let new_raw = if incoming.files.iter().any(|file| file.path() == PACKAGE_RUNTIME_PATH) {
            runtime_of(incoming)?
        } else {
            None
        };
        let mut behaviors: BTreeMap<String, [ModelToolBehavior; 2]> = BTreeMap::new();
        if let (Some(old_raw), Some(new_raw)) = (&old_raw, &new_raw) {
            for tool in &prior.tools {
                let Some(other) = incoming.tools.iter().rev().find(|other| other.name == tool.name) else {
                    continue;
                };
                if other.state_predicates == tool.state_predicates {
                    continue;
                }
                if let (Ok((before, _)), Ok((after, _))) = (
                    package_tool_model_behavior(package_id, tool, old_raw),
                    package_tool_model_behavior(package_id, other, new_raw),
                ) {
                    behaviors.insert(tool.name.clone(), [before, after]);
                }
            }
        }
        let reviewed = compare(prior, incoming, &mut report, &retired, &behaviors);
        if !reviewed.is_empty() {
            // The package, then a count of each kind in first-seen order.
            let mut item = JsonMap::new();
            item.insert("package_id".into(), package_id.as_str().into());
            for kind in &reviewed {
                let count = reviewed.iter().filter(|other| *other == kind).count();
                item.entry(*kind).or_insert_with(|| count.into());
            }
            tool_changes.push(item);
        }
        for artifact in &prior.participant_artifacts {
            let other = incoming.participant_artifacts.iter().rev().find(|item| item.kind == artifact.kind);
            for name in other.and_then(|other| artifact.fields_added_by(other)).unwrap_or_default() {
                let label = state_field_label(name);
                if !added_fields.contains(&label) {
                    added_fields.push(label);
                }
            }
        }
        compare_structured(store, prior, incoming, &mut report, &retired)?;
        let before: BTreeMap<&str, &str> = prior.files.iter().map(|f| (f.path(), f.sha256())).collect();
        let after: BTreeMap<&str, &str> = incoming.files.iter().map(|f| (f.path(), f.sha256())).collect();
        if prior.content_sha256 != incoming.content_sha256 {
            let paths: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
            let changed: Vec<Json> = paths
                .into_iter()
                .filter(|path| before.get(path) != after.get(path))
                .map(Json::from)
                .collect();
            let mut change = JsonMap::new();
            change.insert("package_id".into(), package_id.as_str().into());
            change.insert("from_version".into(), prior.version.as_str().into());
            change.insert("to_version".into(), incoming.version.as_str().into());
            change.insert("changed_files".into(), Json::Array(changed));
            changes.push(Json::Object(change));
        }
        if ruleset.as_ref() == Some(package_id) {
            told = player_changes(store, prior, incoming);
            let corrections = format!("{package_id}.{CHARACTER_CORRECTIONS_PATH}");
            match corrections_due(store, incoming, &told) {
                Some(due) if keeps_corrections(store, prior, incoming) => {
                    corrected = Some(correct_party(store, state, prior, &due, &records)?);
                }
                Some(_) => report.report(
                    &corrections,
                    "An earlier version's correction to the game's own characters is removed.",
                ),
                None => {
                    report.report(&corrections, "The corrections to the game's own characters can't be read.")
                }
            }
            if let Some(runtime) = &new_raw {
                let corrected = corrected.get_or_insert_with(|| uncorrected(state));
                settled = settle_party(store, state, (prior, incoming), runtime, corrected, &records)?;
                if let Some(fault) = &settled.unreadable {
                    report.report(
                        &format!("{package_id}.character_building"),
                        &format!("The new version's rules for characters can't be read: {fault}"),
                    );
                }
            }
        }
        for surface in &incoming.ui_surfaces {
            if surface.renderer.is_some() && !prior.ui_surfaces.iter().any(|x| x.identity == surface.identity)
            {
                let title = surface
                    .title
                    .clone()
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| surface.identity.clone());
                added_panels.push(title.into());
            }
        }
        if before.get(PACKAGE_RUNTIME_PATH) != after.get(PACKAGE_RUNTIME_PATH) {
            let runtime = |manifest: &PackageManifest| -> Outcome<Data> {
                match runtime_of(manifest)? {
                    Some(raw) if !raw.is_empty() => load_bounded_runtime_yaml(&raw).map_err(runtime_failure),
                    _ => Ok(Data::Dict(Vec::new())),
                }
            };
            let declared = prior.tools.iter().map(|tool| tool.name.as_str()).collect();
            runtime_removals(
                runtime(prior)?,
                &runtime(incoming)?,
                &format!("{package_id}.runtime"),
                &declared,
                &retired,
                &mut report,
            )?;
        }
    }
    // The added packages, sorted.
    let mut added: Vec<&String> =
        new.iter().map(|(id, _)| id).filter(|id| find(&old, id).is_none()).collect();
    added.sort();
    for package_id in added {
        report.report(package_id, "Adding a package requires an explicit ownership migration.");
    }
    for participant in &state.participants {
        if !records.sheet(participant, participant.data())? {
            report.report(
                &format!("characters.{}", participant.participant_id()),
                "Existing character ownership or saved data requires explicit adaptation.",
            );
        }
    }
    if let Some(accepted) = store.accepted_campaign_plan(campaign_id)? {
        if let Some(Json::Object(plan)) = accepted.content().get("campaign_plan") {
            let setting_id = plan
                .get("bindings")
                .and_then(Json::as_object)
                .and_then(|b| b.get("campaign_setting"))
                .and_then(Json::as_object)
                .and_then(|b| b.get("id"))
                .cloned();
            let selected = campaign_setting_entries(candidate.package_lock())
                .into_iter()
                .find(|entry| {
                    setting_id.as_ref().is_some_and(|id| same_value(id, &Json::from(entry.package_id())))
                })
                .cloned();
            let checked = (|| -> Outcome<()> {
                super::content_reads::campaign_secret_catalog_with(store, campaign_id, plan, None)?;
                let facts = match &selected {
                    None => Vec::new(),
                    Some(entry) => {
                        super::content_reads::exact_setting_knowledge(
                            store,
                            (entry.package_id(), entry.version(), entry.sha256()),
                        )?
                        .0
                    }
                };
                super::content_reads::campaign_secret_catalog_with(store, campaign_id, plan, Some(facts))?;
                Ok(())
            })();
            if let Err(error) = checked {
                let rejection = match &error {
                    ActionError::Store(sylvia_store::StoreError::Coded(coded))
                        if coded.error_type.unwrap_or("CommandRejected") == "CommandRejected" =>
                    {
                        Some(coded.message.clone())
                    }
                    ActionError::Domain(domain) if domain.python_class() == "CommandRejected" => {
                        Some(domain.message().to_owned())
                    }
                    _ => None,
                };
                match rejection {
                    Some(message) => report.report(
                        "campaign.knowledge",
                        &format!("Accepted Plan or retained adventure knowledge conflicts: {message}"),
                    ),
                    None => return Err(error),
                }
            }
        }
    }
    let corrected = corrected.unwrap_or_else(|| uncorrected(state));
    for (path, message) in records.state(&corrected.state)? {
        report.report(&path, &message);
    }
    let flag = |key: &str| {
        tool_changes.iter().any(|change| change.get(key).is_some_and(|count| count != &Json::from(0)))
    };
    let mut notice = String::new();
    if flag("changed_input_choices") || flag("changed_model_guidance") {
        notice.push_str("Action input guidance is updated. ");
    }
    if flag("relaxed_required_inputs") || flag("added_optional_inputs") || flag("typed_object_inputs") {
        notice.push_str(
            "Actions describe their inputs more fully, and some can be left for Sylvia to work out. ",
        );
    }
    if flag("widened_number_inputs") {
        notice.push_str("Some actions take fractions where they took whole numbers. ");
    }
    if flag("retired_unavailable_actions") {
        notice.push_str("Actions that always refused are removed. ");
    }
    if flag("relaxed_state_predicates") {
        notice.push_str("Some actions are offered in more situations. ");
    }
    if flag("widened_actor_reference") {
        notice.push_str("Some actions can be taken by any creature, not only a character. ");
    }
    if flag("engine_transition_predicates") {
        notice.push_str("Some automatic steps happen in different situations. ");
    }
    if flag("dropped_host_input") {
        notice.push_str("Some actions stop taking a value Sylvia worked out for them. ");
    }
    if flag("dropped_optional_inputs") {
        notice.push_str("Some actions stop taking an optional detail. ");
    }
    if flag("added_panel_data") {
        notice.push_str("Panels show additional information. ");
    }
    if flag("additional_cast_modes") {
        notice.push_str("The combat map offers more ways to aim spells. ");
    }
    if flag("panel_inputs_measured") {
        notice.push_str("Panel actions leave inputs that Sylvia now measures for itself. ");
    }
    if flag("added_panel_actions") {
        notice.push_str("Panels offer more actions. ");
    }
    notice.push_str(&added_fields_notice(&added_fields));
    if flag("changed_character_creation") {
        notice.push_str(
            "The rules for making a character change. Characters already in this campaign stay as they are. ",
        );
    }
    let compatible = report.0.is_empty();
    let mut result = JsonMap::new();
    result.insert("campaign_id".into(), campaign_id.into());
    result.insert("campaign_name".into(), state.display_name.clone().into());
    result.insert("candidate_id".into(), candidate_id.into());
    result.insert("expected_revision".into(), state.revision.into());
    result.insert("expected_lock_id".into(), current.lock_id.clone().into());
    result.insert("current_label".into(), label(&old).into());
    result.insert("selected_label".into(), label(&new).into());
    result.insert("closure_sha256".into(), candidate.closure_sha256().into());
    result.insert("changes".into(), Json::Array(changes));
    if !told.is_empty() {
        result.insert("player_changes".into(), serde_json::json!(told));
    }
    if !corrected.told.is_empty() {
        result.insert("corrections".into(), Json::Array(corrected.told));
    }
    if !settled.updated.is_empty() || !settled.left.is_empty() {
        let left: Vec<Json> = settled
            .left
            .iter()
            .map(|(name, fault)| serde_json::json!({"name": name, "fault": fault}))
            .collect();
        result.insert("saved_values".into(), serde_json::json!({"updated": settled.updated, "left": left}));
    }
    result.insert("tool_changes".into(), Json::Array(tool_changes.into_iter().map(Json::Object).collect()));
    result.insert("added_panels".into(), Json::Array(added_panels));
    result.insert("conflicts".into(), Json::Array(report.0.into_iter().map(Json::Object).collect()));
    result.insert("compatible".into(), compatible.into());
    result.insert(
        "recovery".into(),
        format!(
            "{notice}Treat this update as one-way. Previous versions stay retained, but a return to one needs its \
             own compatibility preview, and that preview is usually blocked. Export the campaign first if you \
             may want the earlier rules back."
        )
        .into(),
    );
    let confirmation = sha256_hex(canonical_json_bytes(&Json::Object(result.clone())));
    result.insert("confirmation".into(), confirmation.into());
    Ok((owned_payload(&Json::Object(result))?, corrected.corrections))
}

/// The reviewed changes and conflicts, under the campaign's transition reservation and lane,
/// changing nothing.
pub async fn preview_campaign_rules_update(
    store: &StoreHandle,
    campaign_id: &str,
    candidate_id: &str,
) -> Outcome<JsonMap> {
    let _operation = store.operation()?;
    let _transition = store.lanes().work.reserve_transition(campaign_id).await?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    let (campaign, candidate) = (campaign_id.to_owned(), candidate_id.to_owned());
    store.call(move |store| Ok(preview_on(store, &campaign, &candidate))).await?
}

/// Whether the rules `candidate_id` brings are the ones this Sylvia ships, unchanged. A Ruleset the
/// Builder made or revised has other contents.
pub async fn rules_came_with_sylvia(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    candidate_id: &str,
) -> Outcome<bool> {
    let _operation = store.operation()?;
    let (bundled, id) = (Arc::clone(bundled), candidate_id.to_owned());
    let shipped = move |store: &AuthorityStore| -> Outcome<bool> {
        let candidate = store.package_candidate(&id)?;
        for entry in candidate.package_lock().entries() {
            let Some(raw) = bundled.bundled_ruleset_update_archive(entry.package_id())? else { continue };
            let identity =
                (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
            if archive_records(&raw)?.iter().any(|record| record_identity(record) == identity) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    store.call(move |store| Ok(shipped(store))).await?
}

/// What an adoption names.
#[derive(Debug, Clone)]
pub struct RulesUpdateAdoption<'a> {
    pub campaign_id: &'a str,
    pub candidate_id: &'a str,
    pub activation_id: &'a str,
    pub expected_revision: i64,
    pub expected_lock_id: &'a str,
    pub confirmation: &'a str,
}

/// The exactly reviewed selection, revalidated inside the activation reservation.
pub async fn adopt_campaign_rules_update(
    store: &StoreHandle,
    adoption: &RulesUpdateAdoption<'_>,
) -> Outcome<ActivationResult> {
    let confirmation = adoption.confirmation;
    if confirmation.chars().count() != 64 || confirmation.chars().any(|c| !"0123456789abcdef".contains(c)) {
        return Err(rejected_with(
            "Preview the selected rules update before adopting it.",
            "command_rejected",
        ));
    }
    let command = ActivationCommand::new(
        adoption.campaign_id,
        adoption.candidate_id,
        adoption.activation_id,
        adoption.expected_revision,
        adoption.expected_lock_id,
        format!("compatible-update-{confirmation}"),
    )?;
    let (campaign, candidate, reviewed_confirmation) =
        (adoption.campaign_id.to_owned(), adoption.candidate_id.to_owned(), confirmation.to_owned());
    let preserve = move |state: JsonMap| async move {
        let (reviewed, corrections) =
            store.call(move |store| Ok(review(store, &campaign, &candidate))).await??;
        if reviewed.get("compatible") != Some(&Json::Bool(true)) {
            return Err(rejected_with(
                "This update has conflicts. Preview again; no rules changed.",
                "rules_update_conflict",
            ));
        }
        if reviewed.get("confirmation") != Some(&Json::from(reviewed_confirmation)) {
            return Err(rejected_with(
                "The campaign changed. Preview the update again.",
                "rules_update_stale_preview",
            ));
        }
        Ok(Reviewed { state: Json::Object(state), corrections })
    };
    super::activation::activate_package_reviewed(store, &command, preserve).await
}

#[cfg(test)]
mod tests {
    use super::{
        actions_kept, added_fields_notice, casts_become_template, keeps_source_documents,
        panel_source_adds_fields, plain_list, runtime_removals, state_field_label,
        surface_presentation_equal, tool_input_change, Conflicts, ContentSourceAuthority, ModelToolBehavior,
        StatePredicate, SurfaceDeclaration, ToolBehaviors, ToolDeclaration,
    };
    use serde_json::json;
    use std::collections::BTreeSet;

    fn tool(schema: serde_json::Value) -> ToolDeclaration {
        ToolDeclaration {
            name: "cast".into(),
            capability: "test.cap".into(),
            input_schema: schema.as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: vec!["open".into()],
            writers: vec!["dm".into()],
        }
    }

    fn schema(properties: serde_json::Value, required: &[&str]) -> ToolDeclaration {
        tool(
            json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false}),
        )
    }

    /// Inputs that stop being required, new optional inputs, typed shapes for bare objects and
    /// Sylvia's fact and role annotations are reviewed changes a saved campaign can take.
    #[test]
    fn engine_action_input_changes_are_reviewed() {
        let before = schema(
            json!({"target": {"type": "string"}, "target_distance": {"type": "number"},
                   "scenes": {"type": "array", "items": {"type": "object"}}, "spot": {"type": "object"}}),
            &["target", "target_distance"],
        );
        let typed = json!({"type": "object", "properties": {"x": {"type": "number"}}, "required": ["x"]});
        let after = schema(
            json!({"target": {"type": "string", "x-sylvia-gm-role": "choice"},
                   "target_distance": {"type": "number", "x-sylvia-gm-fact": {"fact": "distance", "from": "target"}},
                   "scenes": {"type": "array", "items": typed.clone()}, "spot": typed,
                   "route_ended": {"type": "boolean"}}),
            &["target"],
        );
        assert_eq!(
            tool_input_change(&before, &after, None).unwrap(),
            ["relaxed_required_inputs", "added_optional_inputs", "typed_object_inputs"]
        );
        let only_guidance =
            schema(json!({"target": {"type": "string", "x-sylvia-gm-role": "ruling"}}), &["target"]);
        let plain = schema(json!({"target": {"type": "string"}}), &["target"]);
        assert_eq!(tool_input_change(&plain, &only_guidance, None).unwrap(), ["changed_model_guidance"]);
    }

    /// A newly required input, a new required input, a removed required input, or a changed typed
    /// shape is not reviewed.
    #[test]
    fn changes_an_existing_call_could_fail_are_not() {
        let base = schema(json!({"target": {"type": "string"}, "range": {"type": "number"}}), &["target"]);
        let newly_required =
            schema(json!({"target": {"type": "string"}, "range": {"type": "number"}}), &["target", "range"]);
        assert!(tool_input_change(&base, &newly_required, None).is_none());
        let new_required = schema(
            json!({"target": {"type": "string"}, "range": {"type": "number"}, "extra": {"type": "string"}}),
            &["target", "extra"],
        );
        assert!(tool_input_change(&base, &new_required, None).is_none());
        let removed = schema(json!({"range": {"type": "number"}}), &[]);
        assert!(tool_input_change(&base, &removed, None).is_none());
        let typed = schema(json!({"spot": {"type": "object", "properties": {"x": {"type": "number"}}}}), &[]);
        let retyped =
            schema(json!({"spot": {"type": "object", "properties": {"y": {"type": "number"}}}}), &[]);
        assert!(tool_input_change(&typed, &retyped, None).is_none());
    }

    /// `fields` as the fields of an object inside an input, and inside the items of a list there.
    fn inside(fields: serde_json::Value, required: Option<&[&str]>) -> [ToolDeclaration; 2] {
        let mut object = json!({"type": "object", "properties": fields, "additionalProperties": false});
        if let Some(names) = required {
            object["required"] = json!(names);
        }
        let entry = |fields: serde_json::Value| {
            json!({"type": "object", "properties": {"crew": {"type": "string"}, "cargo": fields},
                   "required": ["crew", "cargo"], "additionalProperties": false})
        };
        let list = json!({"type": "array", "items": entry(object.clone())});
        [
            schema(json!({"voyage": entry(object)}), &["voyage"]),
            schema(json!({"voyages": list}), &["voyages"]),
        ]
    }

    /// The same question is asked inside an input as of the input itself, in an object and in the
    /// items of a list: a field may stop being required, also when the whole list of required names
    /// goes, and an optional field may be added.
    #[test]
    fn a_field_inside_an_input_may_be_relaxed_or_added() {
        let before = inside(json!({"hold": {"type": "string"}, "deck": {"type": "string"}}), Some(&["hold"]));
        let relaxed = inside(json!({"hold": {"type": "string"}, "deck": {"type": "string"}}), None);
        let added = inside(
            json!({"hold": {"type": "string"}, "deck": {"type": "string"},
                   "loaded": {"type": "array", "items": {"type": "string"}}}),
            Some(&["hold"]),
        );
        let both = inside(
            json!({"hold": {"type": "string"}, "deck": {"type": "string"}, "loaded": {"type": "string"}}),
            None,
        );
        for at in 0..2 {
            let change = |after: &[ToolDeclaration; 2]| tool_input_change(&before[at], &after[at], None);
            assert_eq!(change(&relaxed).unwrap(), ["relaxed_required_inputs"]);
            assert_eq!(change(&added).unwrap(), ["added_optional_inputs"]);
            assert_eq!(change(&both).unwrap(), ["relaxed_required_inputs", "added_optional_inputs"]);
        }
    }

    /// The shape of an action that writes on characters: a list of updates, each with a character
    /// and the fields to write. Its one required field may become optional beside two new ones.
    #[test]
    fn a_character_update_may_take_new_fields() {
        let count = json!({"type": "integer", "minimum": 0, "maximum": 100});
        let list = json!({"type": "array", "items": {
            "type": "object", "properties": {"item": {"type": "string"}, "count": count},
            "required": ["item", "count"], "additionalProperties": false}});
        let update = |fields: serde_json::Value| {
            let mut declared = schema(
                json!({"updates": {"type": "array", "minItems": 1, "items": {
                    "type": "object", "properties": {"participant_id": {"type": "string"}, "fields": fields},
                    "required": ["participant_id", "fields"], "additionalProperties": false}}}),
                &["updates"],
            );
            let key = json!({"namespace": "test", "key": "character"});
            declared.input_schema.insert("x-sylvia-gm-character-update".into(), key);
            declared
        };
        let before = update(json!({"type": "object", "properties": {"pack": list}, "required": ["pack"],
                                   "additionalProperties": false}));
        let fields = json!({"pack": list, "gave": list, "received": list});
        let after = update(json!({"type": "object", "properties": fields, "additionalProperties": false}));
        assert_eq!(
            tool_input_change(&before, &after, None).unwrap(),
            ["relaxed_required_inputs", "added_optional_inputs"]
        );
        assert!(tool_input_change(&after, &before, None).is_none());
    }

    /// Text may gain choices, take any text where it took a list, or get its first list, in an input
    /// and inside one. Losing a choice or swapping one stops the update.
    #[test]
    fn text_may_gain_choices_and_never_lose_one() {
        let shapes = |text: serde_json::Value| {
            let [object, list] = inside(json!({"hold": text}), None);
            [schema(json!({"hold": text}), &["hold"]), object, list]
        };
        let text = |choices: &[&str]| json!({"type": "string", "enum": choices});
        let any = json!({"type": "string"});
        let before = shapes(text(&["fore", "aft"]));
        let (more, fewer) = (shapes(text(&["aft", "fore", "deck"])), shapes(text(&["fore"])));
        let (other, open) = (shapes(text(&["fore", "deck"])), shapes(any));
        for at in 0..3 {
            for after in [&more, &open] {
                let change = tool_input_change(&before[at], &after[at], None);
                assert_eq!(change.unwrap(), ["changed_input_choices"], "{at}");
            }
            for after in [&fewer, &other] {
                assert!(tool_input_change(&before[at], &after[at], None).is_none(), "{at}");
            }
            let first_list = tool_input_change(&open[at], &before[at], None);
            assert_eq!(first_list.unwrap(), ["changed_input_choices"], "{at}");
        }
    }

    /// A whole number may become any number, in an input and inside one, with its limits as they were.
    /// Any number that must now be whole stops the update, and so does a limit that changes with it.
    #[test]
    fn a_whole_number_may_become_any_number() {
        let shapes = |tons: serde_json::Value| {
            let [object, list] = inside(json!({"tons": tons}), None);
            [schema(json!({"tons": tons}), &["tons"]), object, list]
        };
        let whole = shapes(json!({"type": "integer", "minimum": 0, "maximum": 5}));
        let any = shapes(json!({"type": "number", "minimum": 0, "maximum": 5}));
        let less = shapes(json!({"type": "number", "minimum": 0, "maximum": 4}));
        let text = shapes(json!({"type": "string"}));
        for at in 0..3 {
            let change = tool_input_change(&whole[at], &any[at], None);
            assert_eq!(change.unwrap(), ["widened_number_inputs"], "{at}");
            for (before, after) in [(&any, &whole), (&whole, &less), (&whole, &text)] {
                assert!(tool_input_change(&before[at], &after[at], None).is_none(), "{at}");
            }
        }
    }

    /// A bare object may get its shape, in an input and inside one. One that already has a shape, or
    /// says anything else about itself, isn't typed for the first time.
    #[test]
    fn a_bare_object_may_be_typed_at_any_depth() {
        let shapes = |object: serde_json::Value| {
            let [inner, list] = inside(json!({"hold": object}), None);
            [schema(json!({"hold": object}), &["hold"]), inner, list]
        };
        let bare = shapes(json!({"type": "object"}));
        let closed = shapes(json!({"type": "object", "additionalProperties": false}));
        let typed = shapes(json!({"type": "object", "properties": {"deck": {"type": "string"}},
                                  "required": ["deck"], "additionalProperties": false}));
        for at in 0..3 {
            let change = tool_input_change(&bare[at], &typed[at], None);
            assert_eq!(change.unwrap(), ["typed_object_inputs"], "{at}");
            assert!(tool_input_change(&closed[at], &typed[at], None).is_none(), "{at}");
            assert!(tool_input_change(&typed[at], &bare[at], None).is_none(), "{at}");
        }
    }

    /// A description may change, come or go, in an input and inside one, and one on a bare object
    /// doesn't keep it from getting its shape. A Sylvia annotation inside an input may not change.
    #[test]
    fn a_description_may_change_at_any_depth() {
        let shapes = |hold: serde_json::Value| {
            let [object, list] = inside(json!({"hold": hold}), None);
            [schema(json!({"hold": hold}), &["hold"]), object, list]
        };
        let plain = shapes(json!({"type": "string"}));
        let short = shapes(json!({"type": "string", "description": "Where it goes."}));
        let long = shapes(json!({"type": "string", "description": "Where the cargo goes: fore or aft."}));
        let bare = shapes(json!({"type": "object", "description": "The hold."}));
        let typed = shapes(json!({"type": "object", "description": "The hold and its deck.",
                                  "properties": {"deck": {"type": "string"}}}));
        for at in 0..3 {
            for (before, after) in [(&short, &long), (&plain, &short), (&short, &plain)] {
                let change = tool_input_change(&before[at], &after[at], None);
                assert_eq!(change.unwrap(), ["changed_model_guidance"], "{at}");
            }
            let shape = tool_input_change(&bare[at], &typed[at], None);
            assert_eq!(shape.unwrap(), ["typed_object_inputs"], "{at}");
        }
        let marked = shapes(json!({"type": "string", "x-sylvia-gm-role": "actor"}));
        for at in 1..3 {
            assert!(tool_input_change(&plain[at], &marked[at], None).is_none(), "{at}");
        }
    }

    /// Anything else inside an input stops the update, in an object and in the items of a list.
    #[test]
    fn other_changes_inside_an_input_are_not() {
        let fields = json!({"hold": {"type": "string", "enum": ["fore", "aft"]},
                            "tons": {"type": "integer", "maximum": 10}, "deck": {"type": "string"}});
        let before = inside(fields.clone(), Some(&["hold"]));
        let with = |name: &str, value: serde_json::Value| {
            let mut changed = fields.clone();
            changed[name] = value;
            changed
        };
        let mut dropped = fields.clone();
        dropped.as_object_mut().unwrap().remove("deck");
        let text = json!({"type": "string"});
        for (what, after) in [
            ("a new required field", inside(with("loaded", text.clone()), Some(&["hold", "loaded"]))),
            ("a newly required field", inside(fields.clone(), Some(&["hold", "deck"]))),
            ("a changed type", inside(with("deck", json!({"type": "integer"})), Some(&["hold"]))),
            (
                "fewer choices",
                inside(with("hold", json!({"type": "string", "enum": ["aft"]})), Some(&["hold"])),
            ),
            (
                "a higher limit",
                inside(with("tons", json!({"type": "integer", "maximum": 20})), Some(&["hold"])),
            ),
            (
                "a lower limit",
                inside(with("tons", json!({"type": "integer", "maximum": 5})), Some(&["hold"])),
            ),
            ("a dropped optional field", inside(dropped, Some(&["hold"]))),
            ("alternatives", inside(with("deck", json!({"oneOf": [text]})), Some(&["hold"]))),
        ] {
            for at in 0..2 {
                assert!(tool_input_change(&before[at], &after[at], None).is_none(), "{what}, {at}");
            }
        }
    }

    /// An object that takes fields it doesn't declare can't gain one: an earlier call may already
    /// hold something else under that name. Opening or closing an object stops the update too.
    #[test]
    fn an_open_object_inside_an_input_gains_no_field() {
        let cargo = |fields: serde_json::Value, rest: serde_json::Value| {
            let mut object = json!({"type": "object", "properties": fields});
            object.as_object_mut().unwrap().extend(rest.as_object().unwrap().clone());
            schema(json!({"cargo": object}), &["cargo"])
        };
        let (one, two) = (
            json!({"hold": {"type": "string"}}),
            json!({"hold": {"type": "string"}, "deck": {"type": "string"}}),
        );
        let named = json!({"additionalProperties": false, "patternProperties": {"^d": {"type": "integer"}}});
        let labelled = json!({"cargo": {"hold": "aft", "deck": 3}});
        let valid = |tool: &ToolDeclaration| {
            sylvia_domain::schema_admission::validate_parameters(
                labelled.as_object().unwrap(),
                &tool.input_schema,
            )
            .is_ok()
        };
        assert!(valid(&cargo(one.clone(), json!({}))), "an open object takes any field");
        assert!(!valid(&cargo(two.clone(), json!({}))), "and refuses it once it means something else");
        for open in [json!({}), json!({"additionalProperties": true}), named] {
            assert!(tool_input_change(&cargo(one.clone(), open.clone()), &cargo(two.clone(), open), None)
                .is_none());
        }
        let (open, closed) =
            (cargo(one.clone(), json!({})), cargo(one, json!({"additionalProperties": false})));
        assert!(tool_input_change(&open, &closed, None).is_none());
        assert!(tool_input_change(&closed, &open, None).is_none());
    }

    /// A source document may have a new text; it may not become another document, change its licence
    /// or go.
    #[test]
    fn a_source_document_may_be_revised_but_not_replaced() {
        let source = |document: &str, version: &str, license: &str| ContentSourceAuthority {
            identity: "bell.source".into(),
            document_id: document.into(),
            version: version.into(),
            media_type: "application-yaml".into(),
            content_sha256: format!("hash of {version}"),
            license_id: license.into(),
        };
        let first = [source("bell", "1.0.0", "NOASSERTION")];
        assert!(keeps_source_documents(&first, &[source("bell", "1.0.1", "NOASSERTION")]));
        assert!(keeps_source_documents(&[], &first));
        assert!(!keeps_source_documents(&first, &[source("whistle", "1.0.1", "NOASSERTION")]));
        assert!(!keeps_source_documents(&first, &[source("bell", "1.0.1", "CC-BY-4.0")]));
        assert!(!keeps_source_documents(&first, &[]));
    }

    /// An optional input may be dropped: the update waits for the turn to finish, so no call that
    /// gave it is still to run.
    #[test]
    fn an_optional_input_may_be_dropped() {
        let before = schema(json!({"target": {"type": "string"}, "range": {"type": "number"}}), &["target"]);
        let after = schema(json!({"target": {"type": "string"}}), &["target"]);
        assert_eq!(tool_input_change(&before, &after, None).unwrap(), ["dropped_optional_inputs"]);
    }

    /// An optional or defaulted input hidden from the model is guidance; a required one with no
    /// default is not, since an earlier call could have needed to give it.
    #[test]
    fn hiding_an_optional_input_from_the_model_is_guidance() {
        let shown = schema(json!({"target": {"type": "string"}, "state": {"type": "string"}}), &["target"]);
        let hidden = schema(
            json!({"target": {"type": "string"}, "state": {"type": "string", "x-sylvia-gm-model-hidden": true}}),
            &["target"],
        );
        assert_eq!(tool_input_change(&shown, &hidden, None).unwrap(), ["changed_model_guidance"]);
        let required =
            schema(json!({"target": {"type": "string"}, "state": {"type": "string"}}), &["target", "state"]);
        let required_hidden = schema(
            json!({"target": {"type": "string"}, "state": {"type": "string", "x-sylvia-gm-model-hidden": true}}),
            &["target", "state"],
        );
        assert!(tool_input_change(&required, &required_hidden, None).is_none());
        let defaulted = schema(
            json!({"target": {"type": "string"},
                   "state": {"type": "string", "default": "state", "x-sylvia-gm-model-hidden": true}}),
            &["target", "state"],
        );
        let defaulted_shown = schema(
            json!({"target": {"type": "string"}, "state": {"type": "string", "default": "state"}}),
            &["target", "state"],
        );
        assert_eq!(
            tool_input_change(&defaulted_shown, &defaulted, None).unwrap(),
            ["changed_model_guidance"]
        );
    }

    const MODEL: ToolBehaviors = Some([ModelToolBehavior::Optional, ModelToolBehavior::Optional]);
    const TRANSITION: ToolBehaviors =
        Some([ModelToolBehavior::RequiredEngineTransition, ModelToolBehavior::RequiredEngineTransition]);
    const BECOMES_TRANSITION: ToolBehaviors =
        Some([ModelToolBehavior::Optional, ModelToolBehavior::RequiredEngineTransition]);

    fn predicate(key: &str, equals: serde_json::Value) -> StatePredicate {
        StatePredicate { namespace: "test".into(), key: key.into(), equals, negated: false }
    }

    fn guarded(tool: &ToolDeclaration, predicates: &[&StatePredicate]) -> ToolDeclaration {
        ToolDeclaration {
            state_predicates: predicates.iter().map(|item| (*item).clone()).collect(),
            ..tool.clone()
        }
    }

    /// A tool the model may call, before and after, may lose whole state predicates. Gaining one,
    /// changing one, or a tool whose runtimes do not both say it is model-callable is not reviewed.
    #[test]
    fn a_model_callable_tool_may_lose_state_predicates() {
        let tool = schema(json!({"actor": {"type": "string"}}), &["actor"]);
        let phase = predicate("combat.phase", json!("turn_active"));
        let kind = predicate("combat.active_actor_kind", json!("character"));
        let (before, after) = (guarded(&tool, &[&phase, &kind]), guarded(&tool, &[&phase]));
        assert_eq!(tool_input_change(&before, &after, MODEL).unwrap(), ["relaxed_state_predicates"]);
        assert!(tool_input_change(&after, &before, MODEL).is_none());
        let monster = predicate("combat.active_actor_kind", json!("monster"));
        assert!(tool_input_change(&before, &guarded(&tool, &[&phase, &monster]), MODEL).is_none());
        let not_character = StatePredicate { negated: true, ..kind.clone() };
        assert!(tool_input_change(&before, &guarded(&tool, &[&phase, &not_character]), MODEL).is_none());
        assert!(tool_input_change(&before, &after, None).is_none());
        assert!(tool_input_change(&before, &after, BECOMES_TRANSITION).is_none());
        assert!(tool_input_change(&before, &after, TRANSITION).is_none());
    }

    /// A required engine transition, before and after, with no required inputs may gain or replace
    /// whole state predicates. The same predicates added to a tool the model may call, to a transition with a
    /// required input or to a tool that becomes a transition are not reviewed.
    #[test]
    fn a_required_engine_transition_may_change_state_predicates() {
        let tool = schema(json!({"witness_state_ids": {"type": "array", "items": {"type": "string"}}}), &[]);
        let phase = predicate("combat.phase", json!("turn_active"));
        let still = predicate("combat.movement_remaining", json!(0));
        let (before, after) = (guarded(&tool, &[&phase]), guarded(&tool, &[&phase, &still]));
        assert_eq!(tool_input_change(&before, &after, TRANSITION).unwrap(), ["engine_transition_predicates"]);
        let own = guarded(&tool, &[&phase, &predicate("combat.active_actor.movement_remaining", json!(0))]);
        assert_eq!(tool_input_change(&after, &own, TRANSITION).unwrap(), ["engine_transition_predicates"]);
        assert!(tool_input_change(&after, &own, MODEL).is_none());
        assert!(tool_input_change(&before, &after, MODEL).is_none());
        assert!(tool_input_change(&before, &after, BECOMES_TRANSITION).is_none());
        assert!(tool_input_change(&before, &after, None).is_none());
        let needs = schema(json!({"target": {"type": "string"}}), &["target"]);
        assert!(tool_input_change(
            &guarded(&needs, &[&phase]),
            &guarded(&needs, &[&phase, &still]),
            TRANSITION
        )
        .is_none());
    }

    /// A participant reference may widen to an entity reference, and an entity reference the model
    /// gave may become a host copy of it. An entity reference narrowed to a participant, or a copy
    /// from an input that did not widen, is not reviewed.
    #[test]
    fn a_participant_reference_may_widen_to_an_entity_reference() {
        let participant = json!({"type": "string", "x-sylvia-gm-reference": "participant"});
        let entity = json!({"type": "string", "x-sylvia-gm-reference": "entity"});
        let copy = json!({"type": "string", "x-sylvia-gm-reference": "entity",
                          "x-sylvia-gm-derived": {"kind": "copy", "source": "actor"}});
        let tool = |actor: &serde_json::Value, state: &serde_json::Value| {
            schema(json!({"actor": actor, "actor_state": state}), &["actor", "actor_state"])
        };
        let before = tool(&participant, &entity);
        assert_eq!(
            tool_input_change(&before, &tool(&entity, &copy), None).unwrap(),
            ["widened_actor_reference"]
        );
        assert_eq!(
            tool_input_change(&before, &tool(&entity, &entity), None).unwrap(),
            ["widened_actor_reference"]
        );
        assert!(tool_input_change(&tool(&entity, &entity), &before, None).is_none());
        assert!(tool_input_change(&before, &tool(&participant, &copy), None).is_none());
        let other = json!({"type": "string", "x-sylvia-gm-reference": "entity",
                           "x-sylvia-gm-derived": {"kind": "copy", "source": "target"}});
        assert!(tool_input_change(&before, &tool(&entity, &other), None).is_none());
    }

    /// An input the host derived may be dropped, since the model never supplied it; dropping one
    /// the model supplied is not reviewed.
    #[test]
    fn an_input_the_host_derived_may_be_dropped() {
        let skill = json!({"type": "string", "enum": ["insight", "perception"]});
        let derived = json!({"type": "string", "enum": ["none", "normal"],
            "x-sylvia-gm-derived": {"kind": "participant_membership", "participant": "actor",
                                    "field": "skill_proficiencies", "source": "skill",
                                    "present": "normal", "absent": "none"}});
        let after = schema(json!({"skill": skill}), &["skill"]);
        let before = schema(json!({"skill": skill, "factor": derived}), &["skill", "factor"]);
        assert_eq!(tool_input_change(&before, &after, None).unwrap(), ["dropped_host_input"]);
        let given = schema(
            json!({"skill": skill, "factor": {"type": "string", "enum": ["none", "normal"]}}),
            &["skill", "factor"],
        );
        assert!(tool_input_change(&given, &after, None).is_none());
    }

    fn panel(params: serde_json::Value) -> SurfaceDeclaration {
        SurfaceDeclaration {
            identity: "map".into(),
            capability: "test.cap".into(),
            title: Some("Map".into()),
            icon: None,
            renderer: Some("coordinate_map".into()),
            source: None,
            group: None,
            order: 0,
            default_size: 1,
            minimum_size: 1,
            default_placement: "main".into(),
            allowed_placements: vec!["main".into()],
            actions: vec![json!({"id": "attack", "intent": "cast", "label": "Attack", "params": params})
                .as_object()
                .unwrap()
                .clone()],
        }
    }

    #[test]
    fn only_new_cast_modes_can_be_set_aside_when_comparing_saved_buttons() {
        let mut old = panel(json!({}));
        let mut single = json!({"id":"cast","intent":"cast_spell","params":{},
            "bindings":{"caster":"actor","spell":"spell","resource":"slot","target":"target"}});
        old.actions.push(single.as_object().unwrap().clone());
        let mut new = old.clone();
        single["id"] = json!("group");
        single["bindings"].as_object_mut().unwrap().shift_remove("target");
        single["bindings"]["targets"] = json!("targets");
        new.actions.push(single.as_object().unwrap().clone());
        let comparable = super::without_added_cast_modes(&old, &new).unwrap();
        assert!(super::surface_presentation_equal(&old, &comparable));
        assert!(super::without_added_cast_modes(&new, &new).is_none());
        let added = new.actions.last_mut().unwrap();
        added.insert("intent".into(), json!("other"));
        assert!(super::without_added_cast_modes(&old, &new).is_none());
        new.actions.last_mut().unwrap().insert("intent".into(), json!("cast_spell"));
        new.actions.last_mut().unwrap().insert("params".into(), json!({"changed":true}));
        assert!(super::without_added_cast_modes(&old, &new).is_some());
        old.actions[1].insert("params".into(), json!({"changed":false}));
        new.actions[1].insert("params".into(), json!({"changed":false}));
        assert!(super::without_added_cast_modes(&old, &new).is_none());
        new.actions.last_mut().unwrap().insert("params".into(), json!({"changed":false,"more":1}));
        assert!(super::without_added_cast_modes(&old, &new).is_some());
        new.actions.last_mut().unwrap().insert("params".into(), json!({"more":1}));
        assert!(super::without_added_cast_modes(&old, &new).is_none());
    }

    /// A panel action may leave out fixed inputs its tool now measures; leaving out any
    /// other input, or changing a value it still gives, is not reviewed.
    #[test]
    fn a_panel_may_leave_out_inputs_its_tool_measures() {
        let tools = [schema(
            json!({"target": {"type": "string"}, "distance": {"type": "number", "x-sylvia-gm-fact": {"fact": "distance"}},
                   "mode": {"type": "string"}}),
            &["target", "distance", "mode"],
        )];
        let before = panel(json!({"distance": 0, "mode": "melee"}));
        assert_eq!(actions_kept(&before, &panel(json!({"mode": "melee"})), &tools), Some((true, false)));
        assert_eq!(actions_kept(&before, &panel(json!({"distance": 0})), &tools), None);
        assert_eq!(actions_kept(&before, &panel(json!({"mode": "ranged"})), &tools), None);
    }

    fn source(fields: serde_json::Value) -> Option<sylvia_base::JsonMap> {
        json!({"kind": "object", "fields": fields}).as_object().cloned()
    }

    /// A fixed field's value may change, as display text; a bound field may not change, and no
    /// field may be dropped.
    #[test]
    fn a_panel_may_change_its_fixed_text() {
        let before = source(json!({"names": {"kind": "literal", "value": {"a": "A"}},
                                   "hp": {"kind": "state", "path": "hp"}}));
        let relabelled = source(json!({"names": {"kind": "literal", "value": {"a": "A", "b": "B"}},
                                       "hp": {"kind": "state", "path": "hp"}}));
        assert!(panel_source_adds_fields(&before, &relabelled));
        let rebound = source(json!({"names": {"kind": "literal", "value": {"a": "A"}},
                                    "hp": {"kind": "state", "path": "hit_points"}}));
        assert!(!panel_source_adds_fields(&before, &rebound));
        let unfixed = source(json!({"names": {"kind": "state", "path": "names"},
                                    "hp": {"kind": "state", "path": "hp"}}));
        assert!(!panel_source_adds_fields(&before, &unfixed));
        let dropped = source(json!({"hp": {"kind": "state", "path": "hp"}}));
        assert!(!panel_source_adds_fields(&before, &dropped));
    }

    /// The paths a runtime update reports as removed, from YAML text. The package declares `rest`
    /// and `look`; any other tool is its own.
    fn removals(before: &str, after: &str) -> Vec<String> {
        let load = |text: &str| {
            crate::package_runtime::load_bounded_runtime_yaml(text.as_bytes())
                .unwrap_or_else(|_| panic!("test YAML"))
        };
        let mut report = Conflicts(Vec::new());
        let declared = BTreeSet::from(["rest", "look"]);
        runtime_removals(load(before), &load(after), "pkg.runtime", &declared, &BTreeSet::new(), &mut report)
            .unwrap();
        report.0.iter().map(|conflict| conflict["path"].as_str().unwrap().to_owned()).collect()
    }

    /// The runtime every removal below starts from: two declared tools, one of its own, and a record
    /// of each other kind.
    const TAVERN: &str = "tools:
  rest:
    parameters:
    - {name: guest, kind: patron}
    pre_conditions:
    - {condition: guest.tired, error: Not tired.}
    effects:
    - call: settle
    metadata:
      player_controls: {}
      result_card: {version: 1, title: Rest}
  look: {effects: []}
  settle: {effects: []}
parameter_declarations:
  shared_guest: {name: guest, kind: patron}
state_kinds:
  patron: {properties: {tired: {type: boolean}, mood: {type: string}}}
definitions:
  rooms:
    attic: {beds: 2, view: moor}
procedures:
  closing: {trigger: night, steps: []}
";

    /// A saved campaign holds nothing of a tool's own rules, and can't name a tool the package
    /// doesn't declare, so a rules update may change or drop either.
    #[test]
    fn a_tools_own_rules_and_undeclared_tools_may_change_or_go() {
        let after = "tools:
  rest: {effects: []}
  look: {effects: []}
state_kinds:
  patron: {properties: {tired: {type: boolean}}}
definitions:
  rooms:
    attic: {beds: 2, view: moor}
procedures:
  closing: {trigger: night, steps: []}
";
        assert_eq!(removals(TAVERN, after), [""; 0]);
        let undeclared =
            after.replace("state_kinds:\n  patron: {properties: {tired: {type: boolean}}}\n", "");
        assert_eq!(removals(TAVERN, &undeclared), [""; 0]);
    }

    /// A declared tool, a definition or one of its fields, and any other record are what a saved
    /// campaign can name or depend on.
    #[test]
    fn a_declared_tool_or_any_other_record_going_is_a_removal() {
        for (gone, path) in [
            ("  look: {effects: []}\n", "pkg.runtime.tools.look"),
            (", view: moor", "pkg.runtime.definitions.rooms.attic.view"),
            ("    attic: {beds: 2, view: moor}\n", "pkg.runtime.definitions.rooms"),
            ("  closing: {trigger: night, steps: []}\n", "pkg.runtime.procedures"),
        ] {
            assert!(TAVERN.contains(gone));
            assert_eq!(removals(TAVERN, &TAVERN.replace(gone, "")), [path]);
        }
    }

    /// A panel's actions as a list of `(id, cost)`.
    fn costed(actions: &[(&str, Option<serde_json::Value>)]) -> SurfaceDeclaration {
        let mut surface = panel(json!({}));
        surface.actions = actions
            .iter()
            .map(|(id, cost)| {
                let mut action = json!({"id": id, "intent": "cast", "label": id, "params": {}});
                if let Some(cost) = cost {
                    action["cost"] = cost.clone();
                }
                action.as_object().unwrap().clone()
            })
            .collect();
        surface
    }

    /// A declared cost only words a refusal, so adding or changing one leaves the panel as it was;
    /// new actions after or between the old ones are a reviewed change. Removing, renaming or
    /// reordering an old action is not.
    #[test]
    fn a_panel_may_gain_actions_and_costs() {
        let before = costed(&[("attack", None), ("end", None)]);
        let costs = costed(&[("attack", Some(json!({"economy": "action"}))), ("end", None)]);
        assert!(surface_presentation_equal(&before, &costs));
        let more = costed(&[("attack", None), ("dodge", Some(json!({"economy": "action"}))), ("end", None)]);
        assert!(!surface_presentation_equal(&before, &more));
        assert_eq!(actions_kept(&before, &more, &[]), Some((false, true)));
        assert_eq!(actions_kept(&more, &before, &[]), None);
        let reordered = costed(&[("end", None), ("attack", None), ("dodge", None)]);
        assert_eq!(actions_kept(&before, &reordered, &[]), None);
        let renamed = costed(&[("strike", None), ("dodge", None), ("end", None)]);
        assert_eq!(actions_kept(&before, &renamed, &[]), None);
    }

    /// The reviewed panel changes combine: fixed casts become one template while another action
    /// leaves out a measured input and new actions with costs arrive after them.
    #[test]
    fn a_panel_may_take_a_cast_template_measured_inputs_and_new_actions_together() {
        let tools = [schema(
            json!({"target": {"type": "string"}, "distance": {"type": "number", "x-sylvia-gm-fact": {"fact": "distance"}},
                   "spell": {"type": "string"}}),
            &["target"],
        )];
        let action = |id: &str, params: serde_json::Value, bindings: serde_json::Value| {
            json!({"id": id, "intent": "cast", "label": id, "params": params, "bindings": bindings})
                .as_object()
                .unwrap()
                .clone()
        };
        let mut before = panel(json!({}));
        before.actions = vec![
            action("attack", json!({"distance": 0}), json!({"target": "target"})),
            action("cast-a", json!({"spell": "a"}), json!({"target": "target"})),
            action("cast-b", json!({"spell": "b"}), json!({"target": "target"})),
            action("end", json!({}), json!({})),
        ];
        let mut after = panel(json!({}));
        let mut end = action("end", json!({}), json!({}));
        end.insert("cost".into(), json!({"economy": "free"}));
        after.actions = vec![
            action("attack", json!({}), json!({"target": "target"})),
            action("cast", json!({}), json!({"target": "target", "spell": "spell", "slot": "slot"})),
            action("dodge", json!({}), json!({})),
            end,
        ];
        let templated =
            casts_become_template(&before, &after, &tools).expect("the casts become one template");
        assert_eq!(actions_kept(&templated, &after, &tools), Some((true, true)));
        let mut dropped = after.clone();
        dropped.actions.remove(0);
        let templated = casts_become_template(&before, &dropped, &tools);
        assert!(templated.is_none_or(|surface| actions_kept(&surface, &dropped, &tools).is_none()));
    }

    /// An old panel's fixed casts of `a` and `b` between other actions, and whether a new panel keeps
    /// it. An action is its id, its fixed inputs and its bindings.
    #[test]
    fn the_cast_template_may_stand_anywhere_in_a_panel_that_keeps_the_other_actions() {
        let action = |id: &str, params: serde_json::Value, bindings: serde_json::Value| {
            json!({"id": id, "intent": "cast", "label": id, "params": params, "bindings": bindings})
                .as_object()
                .unwrap()
                .clone()
        };
        let plain = |id: &str| action(id, json!({"mode": id}), json!({"target": "target"}));
        let fixed = |spell: &str| action(spell, json!({"spell": spell}), json!({"target": "target"}));
        let cast = |id: &str| {
            action(id, json!({}), json!({"target": "target", "spell": "spell", "slot_resource": "slot"}))
        };
        let holding = |actions: Vec<_>| {
            let mut surface = panel(json!({}));
            surface.actions = actions;
            surface
        };
        let lists = |spells: serde_json::Value| [schema(json!({"spell": spells}), &[])];
        let any_spell = lists(json!({"type": "string"}));
        let before = holding(vec![plain("walk"), plain("strike"), fixed("a"), fixed("b"), plain("end")]);
        let keeps = |actions: Vec<_>, tools: &[ToolDeclaration]| {
            let after = holding(actions);
            casts_become_template(&before, &after, tools)
                .is_some_and(|old| actions_kept(&old, &after, tools).is_some())
        };
        let new = |added: &[usize]| {
            let mut actions = vec![plain("walk"), plain("strike"), cast("cast"), plain("end")];
            for at in added {
                actions.insert(*at, plain(&format!("jump-{at}")));
            }
            actions
        };
        for added in [&[][..], &[0], &[1], &[2], &[3], &[4], &[1, 3, 6]] {
            assert!(keeps(new(added), &any_spell), "actions added at {added:?}");
        }
        for order in [[2, 0, 1, 3], [0, 1, 3, 2]] {
            let moved = order.iter().map(|at| new(&[])[*at].clone()).collect();
            assert!(keeps(moved, &any_spell), "the template moved: {order:?}");
        }

        let refused = |change: &dyn Fn(&mut Vec<sylvia_base::JsonMap>)| {
            let mut actions = new(&[1]);
            change(&mut actions);
            assert!(!keeps(actions, &any_spell));
        };
        // walk, jump-1, strike, cast, end
        refused(&|actions| drop(actions.remove(0)));
        refused(&|actions| drop(actions.remove(4)));
        refused(&|actions| actions.swap(0, 2));
        refused(&|actions| actions.swap(2, 4));
        refused(&|actions| drop(actions.remove(3)));
        refused(&|actions| actions[3] = fixed("a"));
        refused(&|actions| actions.push(cast("cast-again")));
        refused(&|actions| actions[2]["params"] = json!({"mode": "other"}));
        refused(&|actions| actions[3]["intent"] = json!("another"));

        assert!(keeps(new(&[1]), &lists(json!({"type": "string", "enum": ["a", "b", "c"]}))));
        assert!(!keeps(new(&[1]), &lists(json!({"type": "string", "enum": ["a", "c"]}))));
    }

    #[test]
    fn added_fields_read_as_a_sentence_list() {
        let names = |items: &[&str]| items.iter().map(|item| (*item).to_owned()).collect::<Vec<_>>();
        assert_eq!(state_field_label("expertise_skills"), "Expertise skills");
        assert_eq!(plain_list(&names(&["Expertise"])), "Expertise");
        assert_eq!(plain_list(&names(&["Expertise", "Weapon Mastery"])), "Expertise and Weapon Mastery");
        assert_eq!(plain_list(&names(&["A", "B", "C"])), "A, B and C");
        assert_eq!(added_fields_notice(&[]), "");
        assert_eq!(
            added_fields_notice(&names(&["Expertise skills"])),
            "Characters can now record Expertise skills. "
        );
    }
}
