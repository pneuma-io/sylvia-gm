//! Rebind the bundled SRD Lite Campaign Plans to the current SRD Lite, through the Builder's
//! ordinary snapshot path.
//!
//! Each Lite Plan in `campaign-plans/` (the public catalogue's, plus the retained
//! `the-rift-awakening`) whose ruleset binding is not the bundled SRD Lite is rebuilt in a
//! scratch owner:
//!
//! 1. its saved `setting.sylvia-gm-package` is installed as it is;
//! 2. a draft of the Plan, with its revision one higher, names the current SRD Lite as its new
//!    ruleset source;
//! 3. `materialize_plan_snapshot_draft` makes the new snapshot and the rebound Plan.
//!
//! The authored Plan (everything but `revision` and `bindings`), its Markdown and the owned
//! Setting's files must come out unchanged, or the refresh stops. Plans already bound to the
//! current SRD Lite are left alone, so on an unchanged checkout nothing is written.
//!
//! Two kinds of owned Setting file have a source in the repository, and a Plan whose saved copy
//! is behind its source is refreshed too, even when its binding is current. Before step 1 its
//! saved snapshot is remade with only those files updated:
//!
//! - a file under the Plan's own `setting-files/` (its authored characters) replaces the
//!   Setting's copy whole;
//! - in the Rift party template, a player archetype with no weapon chosen takes the weapon sets
//!   of the same archetype in `app-data/campaign/the-rift-awakening.json`, and an encounter
//!   creature saved without a `size_rank` takes the same creature's. A player archetype saved
//!   without item counts takes its source's pack and counts, and the character page it names comes
//!   with them from the bundled Setting's source, because that page says what the pack holds.
//!   Nothing else in a saved template changes, so a Plan keeps the template it was made with.

use crate::fail;
use crate::util::{error, read, read_text, write, Result, TempDir};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use sylvia_app::bundled_campaign_plans::read_plan_catalogue;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_plan_sources::campaign_plan_sources;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::plan_snapshot::validate_plan_snapshot;
use sylvia_app::plan_snapshot_materializer::materialize_plan_snapshot_draft;
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_archive::zipfile::ZipArchive;
use sylvia_domain::package_library::{canonical_json_bytes, closure_sha256, PackageCandidate};
use sylvia_store::AuthorityStore;

const LITE: &str = "sylvia.srd-lite.bg3";
const PLANS: &str = "campaign-plans";
/// The retained Rift Plan, outside the public catalogue.
const RETAINED_RIFT: &str = "the-rift-awakening";

/// One Plan's identities before and after a refresh.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Rebound {
    pub id: String,
    pub before_plan_sha256: String,
    pub after_plan_sha256: String,
    pub before_bindings: Value,
    pub after_bindings: Value,
    pub before_revision: i64,
    pub after_revision: i64,
}

fn store_error(what: &str) -> impl Fn(sylvia_store::StoreError) -> crate::util::Error + '_ {
    move |e| error(format!("{what}: {e}"))
}

fn domain_error(what: &str) -> impl Fn(sylvia_domain::DomainError) -> crate::util::Error + '_ {
    move |e| error(format!("{what}: {}", e.message()))
}

/// One archive member's bytes.
pub(super) fn member(archive: &[u8], name: &str) -> Result<Vec<u8>> {
    let zip = ZipArchive::open(archive).map_err(|e| error(format!("snapshot: {}", e.message())))?;
    let info = zip
        .infos()
        .iter()
        .find(|info| info.filename == name)
        .ok_or_else(|| error(format!("snapshot has no {name}")))?;
    let mut raw = Vec::new();
    zip.read_chunks(info, 1 << 20, |chunk| {
        raw.extend_from_slice(chunk);
        Ok::<(), ()>(())
    })
    .map_err(|_| error(format!("snapshot member {name} could not be read")))?;
    Ok(raw)
}

/// `_setting(snapshot)`: the Campaign Setting's record and its files.
fn setting(snapshot: &[u8]) -> Result<(Value, BTreeMap<String, Vec<u8>>)> {
    let manifest: Value = serde_json::from_slice(&member(snapshot, "manifest.json")?)
        .map_err(|e| error(format!("snapshot manifest: {e}")))?;
    let record = manifest["packages"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|row| row["content_kind"] == "campaign_setting")
        .cloned()
        .ok_or_else(|| error("snapshot has no Campaign Setting"))?;
    let id = record["id"].as_str().unwrap_or_default().to_owned();
    let mut files = BTreeMap::new();
    for row in record["files"].as_array().into_iter().flatten() {
        let path = row["path"].as_str().unwrap_or_default().to_owned();
        files.insert(path.clone(), member(snapshot, &format!("packages/{id}/{path}"))?);
    }
    Ok((record, files))
}

const PARTY_TEMPLATE: &str = "campaigns/the-rift-awakening/party-template.json";
const RIFT_SOURCE: &str = "app-data/campaign/the-rift-awakening.json";

/// `data` with each CRLF read as LF.
fn lf(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (index, byte) in data.iter().enumerate() {
        if *byte != b'\r' || data.get(index + 1) != Some(&b'\n') {
            out.push(*byte);
        }
    }
    out
}

/// A Plan's authored `setting-files/`, by their path in the Setting.
fn authored_setting_files(directory: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    fn walk(base: &Path, at: &Path, found: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
        let entries = std::fs::read_dir(at).map_err(|e| error(format!("{}: {e}", at.display())))?;
        for entry in entries {
            let path = entry.map_err(|e| error(format!("{}: {e}", at.display())))?.path();
            if path.is_dir() {
                walk(base, &path, found)?;
                continue;
            }
            let relative = path.strip_prefix(base).map_err(|e| error(format!("{}: {e}", path.display())))?;
            let parts: Vec<String> =
                relative.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
            found.insert(parts.join("/"), lf(&read(&path)?));
        }
        Ok(())
    }
    let base = directory.join("setting-files");
    let mut found = BTreeMap::new();
    if base.is_dir() {
        walk(&base, &base, &mut found)?;
    }
    Ok(found)
}

/// Whether a character's weapon sets choose no weapon.
fn no_weapon_chosen(sets: &Value) -> bool {
    ["melee", "ranged"].iter().all(|set| sets[*set]["main_hand"].is_null())
}

/// Where a character's state counts its pack.
const PACK_COUNTS: &str = "inventory_quantities";

/// Gives a character saved without item counts its source's pack and counts. A pack holding
/// anything its source doesn't is the Plan's own and stays as it is.
fn take_counted_pack(saved: &mut Value, source: &Value) -> bool {
    let counts = &source[PACK_COUNTS];
    if saved.get(PACK_COUNTS).is_some() || !counts.is_object() {
        return false;
    }
    let (Some(held), Some(pack)) = (saved["inventory"].as_array(), source["inventory"].as_array()) else {
        return false;
    };
    if held.iter().any(|item| !pack.contains(item)) {
        return false;
    }
    saved["inventory"] = source["inventory"].clone();
    saved[PACK_COUNTS] = counts.clone();
    true
}

/// A saved party template brought up to date with its source.
struct TemplateUpdate {
    template: Vec<u8>,
    /// The character pages, by their path in the Setting, whose pack changed.
    pages: Vec<String>,
}

/// The saved party template with each unchosen player archetype's weapon sets, each uncounted
/// player archetype's pack, and each sizeless encounter creature's `size_rank`, taken from its
/// source, or `None` when nothing changes.
fn template_update(source: &Value, saved: &[u8]) -> Result<Option<TemplateUpdate>> {
    let mut template: Value =
        serde_json::from_slice(saved).map_err(|e| error(format!("{PARTY_TEMPLATE}: {e}")))?;
    if canonical_json_bytes(&template) != saved {
        fail!("{PARTY_TEMPLATE} is not saved in canonical form");
    }
    let mut changed = false;
    let mut pages = Vec::new();
    for archetype in template["player_archetypes"].as_array_mut().into_iter().flatten() {
        let Some(current) = source["player_archetypes"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|candidate| candidate["id"] == archetype["id"])
            .map(|candidate| &candidate["entity_state"])
        else {
            continue;
        };
        let sets = &archetype["entity_state"]["weapon_sets"];
        let chosen = &current["weapon_sets"];
        if sets.is_object() && no_weapon_chosen(sets) && chosen.is_object() && !no_weapon_chosen(chosen) {
            archetype["entity_state"]["weapon_sets"] = chosen.clone();
            changed = true;
        }
        if take_counted_pack(&mut archetype["entity_state"], current) {
            pages.extend(archetype["source_ref"]["path"].as_str().map(str::to_owned));
            changed = true;
        }
    }
    // A creature with no size can't occupy space on the map or be grappled, shoved, enlarged or
    // reduced, so an encounter creature saved without one takes its source's.
    for (id, creature) in
        template.get_mut("encounter_entities").and_then(Value::as_object_mut).into_iter().flatten()
    {
        let size = &source["encounter_entities"][id.as_str()]["size_rank"];
        if creature.get("size_rank").is_none() && size.is_i64() {
            creature.as_object_mut().expect("a creature record").insert("size_rank".into(), size.clone());
            changed = true;
        }
    }
    Ok(changed.then(|| TemplateUpdate { template: canonical_json_bytes(&template), pages }))
}

/// The owned Setting files whose repository source is ahead of the saved snapshot's copies.
fn setting_updates(
    root: &Path,
    id: &str,
    saved: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let authored = authored_setting_files(&root.join(PLANS).join(id))?;
    let mut updates: BTreeMap<String, Vec<u8>> = authored
        .iter()
        .filter(|(path, data)| saved.get(*path) != Some(*data))
        .map(|(path, data)| (path.clone(), data.clone()))
        .collect();
    if let Some(template) = saved.get(PARTY_TEMPLATE) {
        let source: Value = serde_json::from_slice(&read(&root.join(RIFT_SOURCE))?)
            .map_err(|e| error(format!("{RIFT_SOURCE}: {e}")))?;
        if let Some(updated) = template_update(&source, template)? {
            updates.insert(PARTY_TEMPLATE.to_owned(), updated.template);
            let pages = BundledSources::from_repository_root(root).setting_root;
            // A page the Plan wrote itself is already up to date above.
            for page in updated.pages.into_iter().filter(|page| !authored.contains_key(page)) {
                let current = lf(&read(&pages.join(&page))?);
                if saved.get(&page).is_some_and(|data| *data != current) {
                    updates.insert(page, current);
                }
            }
        }
    }
    Ok(updates)
}

/// The snapshot remade from its own packages, with the Setting's `updates` in place of its copies.
fn updated_snapshot(snapshot: &[u8], updates: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let manifest: Value = serde_json::from_slice(&member(snapshot, "manifest.json")?)
        .map_err(|e| error(format!("snapshot manifest: {e}")))?;
    let format = manifest["format"].as_i64().ok_or_else(|| error("snapshot manifest has no format"))?;
    let mut drafts = Vec::new();
    for row in manifest["packages"].as_array().into_iter().flatten() {
        let id = row["id"].as_str().unwrap_or_default().to_owned();
        let setting = row["content_kind"] == "campaign_setting";
        let mut payloads = Vec::new();
        for file in row["files"].as_array().into_iter().flatten() {
            let path = file["path"].as_str().unwrap_or_default().to_owned();
            let data = match updates.get(&path).filter(|_| setting) {
                Some(updated) => updated.clone(),
                None => member(snapshot, &format!("packages/{id}/{path}"))?,
            };
            payloads.push((path, data));
        }
        if setting {
            let missing: Vec<&String> =
                updates.keys().filter(|path| !payloads.iter().any(|(name, _)| name == *path)).collect();
            if !missing.is_empty() {
                fail!("the saved Setting has no {missing:?} to update");
            }
        }
        let record = row.as_object().cloned().ok_or_else(|| error("snapshot package record"))?;
        drafts.push(NormalizedPackageDraft::new(record, payloads, format));
    }
    Ok(materialize_package_archive(&drafts).map_err(domain_error("remaking the snapshot"))?.archive)
}

/// Reuses an installed candidate with the same closure, or installs it.
fn install(store: &AuthorityStore, snapshot: &[u8]) -> Result<PackageCandidate> {
    let admitted = admit_package_archive(snapshot).map_err(domain_error("admitting a snapshot"))?;
    let closure = closure_sha256(&admitted.package_lock);
    let candidates = store.package_candidates().map_err(store_error("listing candidates"))?;
    if let Some(found) = candidates.into_iter().find(|candidate| candidate.closure_sha256() == closure) {
        return Ok(found);
    }
    let install_id = format!("source-{}", crate::util::sha256(snapshot));
    sylvia_app::package_library::install_package_archive(store, snapshot, &install_id)
        .map_err(store_error("installing a snapshot"))
}

/// The Lite Plans to consider: the catalogue's Lite Plans, then the retained Rift Plan.
fn lite_plans(root: &Path) -> Result<Vec<(String, Value)>> {
    let plans = root.join(PLANS);
    let catalogue = read_plan_catalogue(&plans).map_err(domain_error("the Plan catalogue"))?;
    let mut ids: Vec<String> =
        catalogue.iter().filter_map(|row| row.get("id").and_then(Value::as_str)).map(str::to_owned).collect();
    ids.push(RETAINED_RIFT.to_owned());
    let mut selected = Vec::new();
    for id in ids {
        let payload: Value = serde_json::from_slice(&read(&plans.join(&id).join("plan.json"))?)
            .map_err(|e| error(format!("{id}/plan.json: {e}")))?;
        if payload["bindings"]["ruleset"]["id"] == LITE {
            selected.push((id, payload));
        }
    }
    Ok(selected)
}

/// Rebind every stale Lite Plan. With `check`, nothing is written and each stale Plan is only
/// reported.
pub(super) fn refresh(root: &Path, check: bool) -> Result<Vec<Rebound>> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let current_archive = bundled.bundled_srd_archive().map_err(domain_error("the bundled SRD Lite"))?;
    let current_record: Value =
        serde_json::from_slice(&read(&root.join("rulesets/srd-lite/package-record.json"))?)
            .map_err(|e| error(format!("package-record.json: {e}")))?;
    let current_sha = current_record["content_sha256"].as_str().unwrap_or_default().to_owned();
    let mut stale: Vec<(String, Value)> = Vec::new();
    let mut updates: BTreeMap<String, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for (id, payload) in lite_plans(root)? {
        let (_, saved) = setting(&read(&root.join(PLANS).join(&id).join("setting.sylvia-gm-package"))?)?;
        let behind = setting_updates(root, &id, &saved)?;
        let bound = payload["bindings"]["ruleset"]["content_sha256"] == current_sha.as_str();
        if !behind.is_empty() {
            updates.insert(id.clone(), behind);
        } else if bound {
            continue;
        }
        stale.push((id, payload));
    }
    if check || stale.is_empty() {
        return Ok(stale
            .into_iter()
            .map(|(id, payload)| Rebound {
                id,
                before_plan_sha256: String::new(),
                after_plan_sha256: String::new(),
                before_bindings: payload["bindings"].clone(),
                after_bindings: Value::Null,
                before_revision: payload["revision"].as_i64().unwrap_or_default(),
                after_revision: 0,
            })
            .collect());
    }
    let work = TempDir::new("srd-lite-plans")?;
    let store = AuthorityStore::open_for_application_owner(&work.path().join("sources.sqlite3"), None)
        .map_err(store_error("opening the scratch owner"))?;
    let current = install(&store, &current_archive)?;
    let mut rebound = Vec::new();
    for (id, original) in stale {
        let directory = root.join(PLANS).join(&id);
        let old_snapshot = read(&directory.join("setting.sylvia-gm-package"))?;
        let readable = read_text(&directory.join("plan.md"))?;
        let old_plan = validate_plan_snapshot(&old_snapshot, &original, &readable)
            .map_err(domain_error(&format!("{id}: the saved Plan")))?;
        let source_snapshot = match updates.get(&id) {
            Some(files) => {
                let names: Vec<&str> = files.keys().map(String::as_str).collect();
                println!("updating {id}: {}", names.join(", "));
                updated_snapshot(&old_snapshot, files)?
            }
            None => old_snapshot.clone(),
        };
        let retained = install(&store, &source_snapshot)?;
        let setting_id = original["bindings"]["campaign_setting"]["id"].as_str().unwrap_or_default();
        let authority = campaign_plan_sources(&store, retained.package_lock(), Some(setting_id))
            .map_err(store_error(&format!("{id}: the Plan's sources")))?
            .ok_or_else(|| error(format!("{id}: the retained Plan has no exact Setting authority")))?;
        let workspace = work.path().join("drafts").join(&id);
        let draft = workspace.join("campaign-plan-draft");
        std::fs::create_dir_all(&draft).map_err(|e| error(format!("{}: {e}", draft.display())))?;
        let mut payload = original.clone();
        let revision = original["revision"].as_i64().ok_or_else(|| error(format!("{id}: no revision")))?;
        payload["revision"] = json!(revision + 1);
        if updates.contains_key(&id) {
            // The draft names the Setting it is made from: the saved one with its updated files.
            payload["bindings"] = json!({
                "ruleset": Value::Object(authority.ruleset.as_payload()),
                "campaign_setting": Value::Object(authority.setting.as_payload()),
                "package_closure_sha256": authority.closure_sha256,
            });
        }
        write(&draft.join("plan.json"), canonical_json_bytes(&payload))?;
        write(&draft.join("plan.md"), readable.as_bytes())?;
        write(
            &draft.join("ruleset-source.json"),
            canonical_json_bytes(&json!({
                "candidate_id": current.candidate_id(),
                "expected_closure_sha256": current.closure_sha256(),
            })),
        )?;
        let result = materialize_plan_snapshot_draft(&store, &workspace, retained.candidate_id(), &authority)
            .map_err(store_error(&format!("{id}: materializing the draft")))?;
        let effective = Value::Object(result.plan.payload.clone());
        let mut preserved = effective.clone();
        preserved["bindings"] = original["bindings"].clone();
        preserved["revision"] = original["revision"].clone();
        if preserved != original || result.plan.readable_markdown != readable.trim() {
            fail!("{id}: the authored Plan changed");
        }
        let (old_record, old_files) = setting(&source_snapshot)?;
        let (new_record, new_files) = setting(&result.archive)?;
        if old_files != new_files {
            fail!("{id}: the owned Setting's files changed and need explicit adaptation");
        }
        let mut normalized = new_record.clone();
        normalized["content_sha256"] = old_record["content_sha256"].clone();
        normalized["dependencies"] = old_record["dependencies"].clone();
        if normalized != old_record {
            fail!("{id}: the owned Setting's declarations changed");
        }
        write(&directory.join("plan.json"), canonical_json_bytes(&effective))?;
        write(&directory.join("setting.sylvia-gm-package"), &result.archive)?;
        println!("rebound {id}: revision {} -> {}", revision, effective["revision"]);
        rebound.push(Rebound {
            id,
            before_plan_sha256: old_plan.content_sha256,
            after_plan_sha256: result.plan.content_sha256.clone(),
            before_bindings: original["bindings"].clone(),
            after_bindings: effective["bindings"].clone(),
            before_revision: revision,
            after_revision: effective["revision"].as_i64().unwrap_or_default(),
        });
    }
    Ok(rebound)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn template(state: Value) -> Value {
        json!({"player_archetypes": [{
            "id": "wanderer",
            "source_ref": {"id": "wanderer", "path": "characters/wanderer.md"},
            "entity_state": state,
        }]})
    }

    /// A character's state with this pack, counted.
    fn counted(level: i64, counts: Value) -> Value {
        let items: Vec<&String> = counts.as_object().unwrap().keys().collect();
        json!({"inventory": items, PACK_COUNTS: counts, "level": level})
    }

    fn updated(saved: Value, source: Value) -> Option<(Value, Vec<String>)> {
        template_update(&template(source), &canonical_json_bytes(&template(saved))).unwrap().map(|update| {
            let template: Value = serde_json::from_slice(&update.template).unwrap();
            (template["player_archetypes"][0]["entity_state"].clone(), update.pages)
        })
    }

    #[test]
    fn a_character_saved_without_counts_takes_its_sources_pack_and_page() {
        let source = counted(2, json!({"coin": 9, "rope": 1}));
        let (state, pages) = updated(json!({"inventory": ["rope"], "level": 1}), source)
            .expect("the pack is behind its source");
        assert_eq!(state, counted(1, json!({"coin": 9, "rope": 1})));
        assert_eq!(pages, ["characters/wanderer.md"]);
    }

    #[test]
    fn a_pack_that_is_counted_or_the_plans_own_stays() {
        let source = counted(1, json!({"coin": 9, "rope": 1}));
        let own_counts = counted(1, json!({"rope": 3}));
        assert!(updated(own_counts, source.clone()).is_none());
        assert!(updated(json!({"inventory": ["rope", "lute"]}), source).is_none());
        assert!(updated(json!({"inventory": ["rope"]}), json!({"inventory": ["rope"]})).is_none());
    }

    #[test]
    fn a_refreshed_pack_brings_its_page_unless_the_plan_wrote_its_own() {
        let work = TempDir::new("srd-lite-plans-test").unwrap();
        let root = work.path();
        let place = |path: &Path, data: &[u8]| {
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            write(path, data).unwrap();
        };
        let page = "characters/wanderer.md";
        let source = template(counted(1, json!({"rope": 2})));
        place(&root.join(RIFT_SOURCE), &canonical_json_bytes(&source));
        place(
            &BundledSources::from_repository_root(root).setting_root.join(page),
            b"Carries two\r\nropes.\n",
        );
        place(&root.join(PLANS).join("own-page/setting-files").join(page), b"Carries the Plan's ropes.\n");
        let saved = BTreeMap::from([
            (
                PARTY_TEMPLATE.to_owned(),
                canonical_json_bytes(&template(json!({"inventory": ["rope"], "level": 1}))),
            ),
            (page.to_owned(), b"Carries rope.\n".to_vec()),
        ]);

        let updates = setting_updates(root, "shared-page", &saved).unwrap();
        assert_eq!(updates[PARTY_TEMPLATE], canonical_json_bytes(&source));
        assert_eq!(updates[page], b"Carries two\nropes.\n");
        assert_eq!(updates.len(), 2);

        let updates = setting_updates(root, "own-page", &saved).unwrap();
        assert_eq!(updates[page], b"Carries the Plan's ropes.\n");
        let mut own_page_saved = saved.clone();
        own_page_saved.insert(page.to_owned(), b"Carries the Plan's ropes.\n".to_vec());
        let updates = setting_updates(root, "own-page", &own_page_saved).unwrap();
        assert_eq!(updates.keys().collect::<Vec<_>>(), [PARTY_TEMPLATE]);

        let current = BTreeMap::from([(PARTY_TEMPLATE.to_owned(), canonical_json_bytes(&source))]);
        assert!(setting_updates(root, "shared-page", &current).unwrap().is_empty());
    }
}
