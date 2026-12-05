//! Rebind the bundled SRD Lite Campaign Plans to the current SRD Lite, through the Builder's
//! ordinary snapshot path, as the retired `scripts/refresh_public_lite_plans.py` did.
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

use crate::fail;
use crate::util::{error, read, read_text, write, Result, TempDir};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::Path;
use sylvia_app::bundled_campaign_plans::read_plan_catalogue;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_plan_sources::campaign_plan_sources;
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
pub struct Rebound {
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
fn member(archive: &[u8], name: &str) -> Result<Vec<u8>> {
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

/// `_install_source`: reuse an installed candidate with the same closure, or install it.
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
pub fn refresh(root: &Path, check: bool) -> Result<Vec<Rebound>> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(root));
    let current_archive = bundled.bundled_srd_archive().map_err(domain_error("the bundled SRD Lite"))?;
    let current_record: Value =
        serde_json::from_slice(&read(&root.join("rulesets/srd-lite/package-record.json"))?)
            .map_err(|e| error(format!("package-record.json: {e}")))?;
    let current_sha = current_record["content_sha256"].as_str().unwrap_or_default().to_owned();
    let stale: Vec<(String, Value)> = lite_plans(root)?
        .into_iter()
        .filter(|(_, payload)| payload["bindings"]["ruleset"]["content_sha256"] != current_sha.as_str())
        .collect();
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
        let retained = install(&store, &old_snapshot)?;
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
        let (old_record, old_files) = setting(&old_snapshot)?;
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
