//! A data folder made by an earlier build holds that build's copies of the shipped Plans' Setting:
//! the same Setting id and version (`pneuma.severed-lands` `1.0.0-alpha.2.naming.1`) with other
//! content. 0.4.1 shipped one, the 0.4.2 builds before ready-made characters had weapons chosen
//! another, and the weapon sets a third. Starting a campaign from the current Plans must install and use the current copy beside
//! the old one, never refuse it or reuse the old bytes.
//!
//! The test makes the earlier profile the way the earlier build did: its bundled content
//! preinstalled and each of its ready-made campaigns started. Then it starts each current
//! ready-made campaign and a new guided Rift campaign, and checks each one locks the current
//! Setting copy, the old copy is still installed, and every character has a weapon chosen.
//!
//! The earlier content is 0.4.1's (`tests/fixtures/shipped-0.4.1`) on a 0.4.1 schema profile.
//! `SYLVIA_OLDER_SHIPPED_ROOT` adds another earlier tree, for example
//! `git archive 882d3e4b app-data campaign-plans campaign-settings rulesets`, on a new profile.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeSet;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::guided::{
    advance_guided_campaign_draft, create_guided_campaign_draft, AdvanceAnswer,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::ready_campaigns::{ready_campaign_catalog, start_ready_campaign, ReadyStart};
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle};

const SETTING_ID: &str = "pneuma.severed-lands";

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn scratch(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("older-profile-plans-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Each `(version, content_sha256)` of the Setting the root's shipped Plans carry.
fn plan_setting_copies(root: &Path) -> BTreeSet<(String, String)> {
    use sylvia_domain::package_archive::zipfile::ZipArchive;
    let mut copies = BTreeSet::new();
    for plan in std::fs::read_dir(root.join("campaign-plans")).unwrap() {
        let Ok(archive) = std::fs::read(plan.unwrap().path().join("setting.sylvia-gm-package")) else {
            continue;
        };
        let zip = ZipArchive::open(&archive).unwrap_or_else(|error| panic!("a package: {}", error.message()));
        let info = zip.infos().iter().find(|info| info.filename == "manifest.json").expect("a manifest");
        let mut raw = Vec::new();
        zip.read_chunks(info, 1 << 20, |chunk| {
            raw.extend_from_slice(chunk);
            Ok::<(), ()>(())
        })
        .unwrap_or_else(|_| panic!("the manifest could not be read"));
        let manifest: Json = serde_json::from_slice(&raw).unwrap();
        for package in manifest["packages"].as_array().unwrap() {
            if package["id"] == SETTING_ID {
                copies.insert((
                    package["version"].as_str().unwrap().to_owned(),
                    package["content_sha256"].as_str().unwrap().to_owned(),
                ));
            }
        }
    }
    copies
}

/// The Setting entry of a campaign's package lock, as `(version, sha256)`.
async fn locked_setting(store: &StoreHandle, campaign_id: &str) -> (String, String) {
    let campaign = campaign_id.to_owned();
    let snapshot = store.call(move |store| store.snapshot(&campaign)).await.unwrap();
    let entry = snapshot
        .state
        .package_lock
        .entries()
        .iter()
        .find(|entry| entry.package_id() == SETTING_ID)
        .unwrap_or_else(|| panic!("campaign {campaign_id} locks no {SETTING_ID}"));
    (entry.version().to_owned(), entry.sha256().to_owned())
}

/// Every weapon-set record in a campaign's state, by where it is.
fn weapon_sets(value: &Json, at: &str, found: &mut Vec<(String, Json)>) {
    match value {
        Json::Object(map) => {
            if let Some(sets) = map.get("weapon_sets") {
                found.push((at.to_owned(), sets.clone()));
            }
            for (key, item) in map {
                weapon_sets(item, &format!("{at}.{key}"), found);
            }
        }
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                weapon_sets(item, &format!("{at}[{index}]"), found);
            }
        }
        _ => {}
    }
}

/// Each character the campaign starts with has a weapon in its active set.
async fn assert_weapons_chosen(store: &StoreHandle, campaign_id: &str, what: &str) {
    let campaign = campaign_id.to_owned();
    let snapshot = store.call(move |store| store.snapshot(&campaign)).await.unwrap();
    let mut found = Vec::new();
    weapon_sets(&Json::Object(snapshot.state.state.clone()), "state", &mut found);
    assert!(!found.is_empty(), "{what}: no character with weapon sets");
    for (at, sets) in &found {
        let active = sets["active_set"].as_str().unwrap_or_else(|| panic!("{what}: {at} has no active set"));
        assert!(sets[active]["main_hand"].is_string(), "{what}: {at}'s active {active} set is empty");
    }
}

/// Start each ready-made campaign `bundled` offers. Returns the campaign ids.
async fn start_ready_campaigns(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    folder: &Path,
    tag: &str,
) -> Vec<(String, String)> {
    let mut started = Vec::new();
    for (index, row) in ready_campaign_catalog(bundled).unwrap().iter().enumerate() {
        let template = row["id"].as_str().unwrap().to_owned();
        let request = ReadyStart {
            operation_id: format!("{tag}-ready-{index}"),
            template_id: template.clone(),
            expected_content_sha256: row["content_sha256"].as_str().unwrap().into(),
            display_name: format!("{tag} {template}"),
            provider_id: "standin".into(),
            model_id: "standin/standin-narrator".into(),
        };
        let campaign = start_ready_campaign(store, bundled, folder, &request)
            .await
            .unwrap_or_else(|error| panic!("{tag}: ready campaign {template} did not start: {error:?}"));
        started.push((template, campaign["campaign_id"].as_str().unwrap().to_owned()));
    }
    assert!(started.len() >= 4, "{tag}: the ready-made campaigns were found");
    started
}

/// A new guided campaign from the shipped Rift Plan with its ready-made adventurer.
async fn start_guided_rift(context: &DispatchContext, tag: &str) -> String {
    let call = |method: &str, params: Json| {
        let params: JsonMap = params.as_object().unwrap().clone();
        let method = Method::parse(method).unwrap();
        async move {
            dispatch(context, method, &params)
                .await
                .unwrap_or_else(|error| panic!("{tag}: {method:?} failed: {error:?}"))
        }
    };
    let draft = create_guided_campaign_draft(
        &context.store,
        &format!("{tag}-draft"),
        &format!("{tag} Rift"),
        &format!("session-{tag}-rift"),
        "standin",
        "standin/standin-narrator",
    )
    .await
    .unwrap_or_else(|error| panic!("{tag}: the guided draft: {error:?}"));
    let campaign_id = draft.campaign_id.clone();
    let answers = [
        ("ruleset", "D&D 5e SRD 5.2.1", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
        ("setting", "Severed Lands", json!({"setting_id": SETTING_ID})),
        ("plan", "The Rift Awakening", json!({"plan_id": "the-rift-awakening"})),
        ("name", "Rift", json!({"display_name": format!("{tag} Rift")})),
        ("participants", "The adventurer", json!({"archetype_id": "open-adventurer", "companion_ids": []})),
        ("boundaries_preferences", "None", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", "No additional requests", json!({"requests": []})),
    ];
    let mut revision = 0;
    for (ordinal, (step, visible, answer)) in answers.iter().enumerate() {
        revision = advance_guided_campaign_draft(
            &context.store,
            &context.bundled,
            &AdvanceAnswer {
                operation_id: &format!("{tag}-answer-{ordinal}"),
                campaign_id: &draft.campaign_id,
                builder_session_id: &draft.builder_session_id,
                expected_construction_revision: revision,
                current_step: step,
                visible_answer: visible,
                answer,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("{tag}: the guided {step} answer: {error:?}"))
        .construction_revision;
    }
    call(
        "start_guided_campaign",
        json!({"operation_id": format!("{tag}-start"), "campaign_id": campaign_id,
               "builder_session_id": draft.builder_session_id, "display_name": format!("{tag} Rift"),
               "candidate_id": "sylvia.srd-lite.bg3", "setting_id": SETTING_ID,
               "plan_id": "the-rift-awakening", "player_character_id": "open-adventurer",
               "companion_ids": []}),
    )
    .await;
    campaign_id
}

/// Make the earlier profile from `older`, then start everything from the current content.
async fn older_profile_starts_the_current_plans(tag: &str, older: &Path, fixture: Option<&str>) {
    let folder = scratch(tag);
    let database = folder.join("authority.sqlite3");
    if let Some(fixture) = fixture {
        let mut bytes = Vec::new();
        GzDecoder::new(std::fs::File::open(repository_root().join(fixture)).unwrap())
            .read_to_end(&mut bytes)
            .unwrap();
        std::fs::write(&database, bytes).unwrap();
    }
    let path = database.clone();
    let (store, thread) = StoreHandle::spawn(move || {
        let mut store = AuthorityStore::open_for_application_owner(&path, None)?;
        store.prepare_new_campaign_storage()?;
        Ok(store)
    })
    .unwrap();

    // The earlier build's profile.
    let earlier = Arc::new(BundledPackages::new(BundledSources::from_repository_root(older)));
    let installing = Arc::clone(&earlier);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let old_campaigns = start_ready_campaigns(&store, &earlier, &folder, &format!("{tag}-old")).await;
    let old_copies = plan_setting_copies(older);
    for (template, campaign_id) in &old_campaigns {
        let locked = locked_setting(&store, campaign_id).await;
        assert!(old_copies.contains(&locked), "{tag}: old {template} locks {locked:?}");
    }

    // This build on the same profile.
    let current_root = repository_root();
    let current = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&current_root)));
    let installing = Arc::clone(&current);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let new_copies = plan_setting_copies(&current_root);
    let same_identity: Vec<_> = old_copies
        .iter()
        .filter(|(version, sha)| new_copies.iter().any(|(new, new_sha)| new == version && new_sha != sha))
        .collect();
    assert!(
        !same_identity.is_empty(),
        "{tag}: the earlier content has a same-version copy with other content"
    );

    let mut started = start_ready_campaigns(&store, &current, &folder, &format!("{tag}-new")).await;
    let context = DispatchContext::new(
        "owner-older-profile".into(),
        folder.clone(),
        store.clone(),
        Arc::clone(&current),
    );
    started.push(("guided the-rift-awakening".into(), start_guided_rift(&context, tag).await));
    for (template, campaign_id) in &started {
        let locked = locked_setting(&store, campaign_id).await;
        assert!(
            new_copies.contains(&locked),
            "{tag}: new {template} locks {locked:?}, not the current Plans' copy"
        );
        assert_weapons_chosen(&store, campaign_id, &format!("{tag}: new {template}")).await;
    }

    // The old copies are still installed, and the old campaigns still read them.
    for (version, sha) in &old_copies {
        let (version, sha) = (version.clone(), sha.clone());
        store
            .call(move |store| store.exact_package_manifest(SETTING_ID, &version, &sha))
            .await
            .unwrap_or_else(|error| panic!("{tag}: the old Setting copy is gone: {error:?}"));
    }
    for (template, campaign_id) in &old_campaigns {
        let locked = locked_setting(&store, campaign_id).await;
        assert!(old_copies.contains(&locked), "{tag}: old {template} now locks {locked:?}");
    }

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_041_profile_starts_every_ready_campaign_and_a_new_rift_from_the_current_plans() {
    let older = repository_root().join("tests/fixtures/shipped-0.4.1");
    older_profile_starts_the_current_plans(
        "v041",
        &older,
        Some("crates/sylvia-store/tests/vectors/fixtures/v11.sqlite3.gz"),
    )
    .await;
}

/// Another earlier tree when `SYLVIA_OLDER_SHIPPED_ROOT` names one; nothing otherwise.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_earlier_profile_starts_the_current_plans() {
    let Some(older) = std::env::var_os("SYLVIA_OLDER_SHIPPED_ROOT") else { return };
    older_profile_starts_the_current_plans("older", Path::new(&older), None).await;
}
