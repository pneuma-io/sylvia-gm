//! #575: what the owner warms after `ready`. On a new profile, the bundled SRD Lite, which the
//! first campaign uses. With campaigns, their primary packages, each once. The bytes it reads
//! are the ones the first tool read then finds in the owner's runtime slot.

use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::ready_campaigns::{ready_campaign_catalog, start_ready_campaign, ReadyStart};
use sylvia_app::runtime_warmup::{read_runtime, runtimes_to_warm, warm};
use sylvia_domain::authority::PackageRole;
use sylvia_owner::preinstall::{preinstall_bundled, SRD_PACKAGE_ID};
use sylvia_store::{AuthorityStore, StoreHandle};

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn scratch(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("sylvia-runtime-warmup-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

#[tokio::test(flavor = "multi_thread")]
async fn the_owner_warms_the_bundled_srd_then_the_campaigns_rulesets() {
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository_root())));
    let folder = scratch("choice");
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();

    // A new profile: only the bundled SRD Lite, at the version this build ships.
    let choosing = Arc::clone(&bundled);
    let chosen = store.call(move |store| runtimes_to_warm(store, &choosing)).await.unwrap();
    assert_eq!(chosen.len(), 1);
    let srd = chosen[0].clone();
    assert_eq!(srd.0, SRD_PACKAGE_ID);
    assert_eq!(srd.1, bundled.bundled_srd_version().unwrap());

    // The bytes are kept in the owner's runtime slot, so the first tool read uses this
    // allocation, and a second read finds the same one.
    let reading = srd.clone();
    let bytes = store.call(move |store| read_runtime(store, &reading)).await.unwrap().unwrap();
    assert!(!bytes.is_empty());
    assert!(Arc::ptr_eq(&bytes, &store.tool_cache().with(|cache| cache.runtime_payload(&srd)).unwrap()));
    let reading = srd.clone();
    let again = store.call(move |store| read_runtime(store, &reading)).await.unwrap().unwrap();
    assert!(Arc::ptr_eq(&bytes, &again));

    // Two campaigns on the same Ruleset: still one runtime, theirs, which is the bundled one.
    let catalog = ready_campaign_catalog(&bundled).unwrap();
    for (index, template) in ["a-debt-in-iron", "last-cart-through"].into_iter().enumerate() {
        let row = catalog.iter().find(|row| row["id"] == template).unwrap();
        let request = ReadyStart {
            operation_id: format!("warm-{index}"),
            template_id: template.into(),
            expected_content_sha256: row["content_sha256"].as_str().unwrap().into(),
            display_name: template.into(),
            provider_id: "standin".into(),
            model_id: "standin/standin-narrator".into(),
            model_guidance_override: true,
        };
        start_ready_campaign(&store, &bundled, &folder, &request).await.unwrap();
    }
    let choosing = Arc::clone(&bundled);
    let chosen = store.call(move |store| runtimes_to_warm(store, &choosing)).await.unwrap();
    let primaries = store
        .call(|store| {
            Ok(store
                .campaign_index()?
                .iter()
                .filter_map(|record| {
                    let lock = record.package_lock.as_ref()?;
                    let primary = lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary)?;
                    Some((
                        primary.package_id().to_owned(),
                        primary.version().to_owned(),
                        primary.sha256().to_owned(),
                    ))
                })
                .collect::<Vec<_>>())
        })
        .await
        .unwrap();
    assert_eq!(primaries.len(), 2);
    assert!(primaries.iter().all(|primary| *primary == srd));
    assert_eq!(chosen, vec![srd.clone()]);

    // The parse itself, off the store thread, leaves nothing to report.
    warm(&[(srd, bytes)]);

    drop(store);
    thread.join();
    let _ = std::fs::remove_dir_all(&folder);
}
