//! Pins that trust no runtime: none, another package's, one without a runtime hash (as the
//! `record` before runtime hashes wrote it), and one with another runtime's hash. With each, the
//! bundled SRD runtime's execution parses are checked in full, and an old pin still installs the
//! bundled SRD as before. Nothing in this test binary trusts the bundled runtime, so these checks
//! can't be satisfied by another test's trust; `preinstall.rs` has the pin that does.

use sha2::{Digest, Sha256};
use std::path::PathBuf;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_runtime::{trust_validated_runtime_sha256, validated_in_full};
use sylvia_app::runtime_warmup::{read_runtime, runtimes_to_warm};
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_owner::preinstall::{
    preinstall_bundled_srd_with, srd_runtime, trust_pinned_srd_runtime, SrdPin, SrdValidation, SRD_PACKAGE_ID,
};
use sylvia_store::AuthorityStore;

fn bundled() -> BundledPackages {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    BundledPackages::new(BundledSources::from_repository_root(&root))
}

/// The pin for the bundled archive as the `record` before runtime hashes wrote it, and the
/// bundled runtime's bytes.
fn old_pin_and_runtime(bundled: &BundledPackages) -> (SrdPin, Vec<u8>) {
    let archive = bundled.bundled_srd_archive().unwrap();
    let written = SrdPin::of(&bundled.bundled_srd_version().unwrap(), &archive).to_json();
    assert!(!written.contains("runtime_sha256"), "{written}");
    let runtime = srd_runtime(&admit_package_archive(&archive).unwrap()).unwrap();
    (SrdPin::from_json(&written).expect("an old pin still reads"), runtime)
}

#[test]
fn an_old_pin_trusts_nothing_and_still_installs_the_srd() {
    let bundled = bundled();
    let (old, runtime) = old_pin_and_runtime(&bundled);
    assert_eq!(old.runtime_sha256, None);
    assert!(!trust_pinned_srd_runtime(Some(&old)));
    assert!(!validated_in_full(&runtime));

    // A normal start: the pin still names the archive, so the install skips its validation as
    // before, and the installed runtime's parses are checked in full.
    let folder = std::env::temp_dir().join(format!("sylvia-srd-pin-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let mut store =
        AuthorityStore::open_for_application_owner(&folder.join("authority.sqlite3"), None).unwrap();
    store.prepare_new_campaign_storage().unwrap();
    let installed = preinstall_bundled_srd_with(&mut store, &bundled, Some(&old)).unwrap();
    assert_eq!(installed.map(|install| install.validation), Some(SrdValidation::Pinned));
    let packages = runtimes_to_warm(&store, &bundled).unwrap();
    let srd = packages.iter().find(|package| package.0 == SRD_PACKAGE_ID).expect("the SRD is installed");
    let bytes = read_runtime(&store, srd).unwrap().expect("the SRD has a runtime");
    assert!(*bytes == runtime);
    assert!(!validated_in_full(&bytes));
    drop(store);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn a_pin_with_another_runtimes_hash_trusts_nothing_the_srd_parses() {
    let bundled = bundled();
    let (old, runtime) = old_pin_and_runtime(&bundled);
    let wrong = SrdPin { runtime_sha256: Some("0".repeat(64)), ..old };
    trust_pinned_srd_runtime(Some(&wrong));
    assert!(!validated_in_full(&runtime));
    // The hash covers bytes, not a name or a version: a pin naming the bundled archive with
    // another runtime's hash never trusts the bundled runtime.
    assert_ne!(hex::encode(Sha256::digest(&runtime)), "0".repeat(64));
}

#[test]
fn no_pin_another_package_or_a_malformed_hash_trusts_nothing() {
    let bundled = bundled();
    let (old, runtime) = old_pin_and_runtime(&bundled);
    let hash = hex::encode(Sha256::digest(&runtime));
    assert!(!trust_pinned_srd_runtime(None));
    let other =
        SrdPin { package_id: "sylvia.other".into(), runtime_sha256: Some(hash.clone()), ..old.clone() };
    assert!(!trust_pinned_srd_runtime(Some(&other)));
    let upper = SrdPin { runtime_sha256: Some(hash.to_uppercase()), ..old.clone() };
    assert!(!trust_pinned_srd_runtime(Some(&upper)));
    let short = SrdPin { runtime_sha256: Some(hash[..63].to_owned()), ..old };
    assert!(!trust_pinned_srd_runtime(Some(&short)));
    assert!(!trust_validated_runtime_sha256("not a hash"));
    assert!(!validated_in_full(&runtime));
}
