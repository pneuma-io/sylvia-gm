//! Bundled-content situations from the lane 1 test audit (`docs/rust-port/test-audit/lane-1.md`):
//!
//! - gap AK (`tests/test_alpha_04_srd_source_authority.py`): the shipped SRD Lite package record
//!   names SRD 5.2.1 by its PDF's hash and carries no legacy SRD path;
//! - gap AL (`tests/test_bundled_catalog_reuse.py`): repeated library reads reuse the bundled
//!   packages validated by the first read. Python replaces `materialize_package_archive` with a
//!   failure; here the real condition is used instead: the bundled sources are copied, read once,
//!   then deleted, and the second read must answer the same from what the first one validated.

use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::Json;

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_tree(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn srd_package_identity_is_current_and_contains_no_legacy_srd_path() {
    let path = repository().join("rulesets").join("srd-lite").join("package-record.json");
    let text = std::fs::read_to_string(&path).unwrap();
    let record: Json = serde_json::from_str(&text).unwrap();
    assert_eq!(record["id"], "sylvia.srd-lite.bg3");
    assert_eq!(
        record["provenance"]["source_sha256"],
        "8974902d109d6e63672d7c490bde9ccf052410503d9cfa768237154fbc5e3d87"
    );
    assert_eq!(record["content_declarations"], "content/content-declarations.json");
    // Python checks `json.dumps(record, ensure_ascii=False)`; the record's own text holds the
    // same characters, and a parsed-and-printed copy covers any escaped form.
    assert!(!text.contains("dnd-5e-srd"));
    assert!(!record.to_string().contains("dnd-5e-srd"));
}

#[test]
fn repeated_library_reads_reuse_validation_and_return_owned_choices() {
    let root = repository();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-bundled-reuse");
    let _ = std::fs::remove_dir_all(&work);
    let campaign = root.join("src").join("sylvia_gm").join("campaign");
    copy_tree(&root.join("rulesets").join("srd-lite"), &work.join("srd-lite"));
    copy_tree(&root.join("campaign-settings").join("severed-lands"), &work.join("severed-lands"));
    copy_tree(&root.join("campaign-plans"), &work.join("campaign-plans"));
    std::fs::create_dir_all(work.join("riichi")).unwrap();
    let riichi = "riichi-mahjong-0.1.1.sylvia-gm-package";
    std::fs::copy(
        root.join("rulesets").join("riichi-mahjong").join(riichi),
        work.join("riichi").join(riichi),
    )
    .unwrap();
    std::fs::create_dir_all(work.join("campaign")).unwrap();
    for name in ["the-rift-awakening.json", "srd-starters.json", "ready-campaigns.json"] {
        std::fs::copy(campaign.join(name), work.join("campaign").join(name)).unwrap();
    }
    let bundled = BundledPackages::new(BundledSources {
        srd_root: work.join("srd-lite"),
        setting_root: work.join("severed-lands"),
        rift_plan_root: work.join("campaign-plans").join("the-rift-awakening"),
        riichi_archive: work.join("riichi").join(riichi),
        rift_party_template: work.join("campaign").join("the-rift-awakening.json"),
        campaign_plans_root: work.join("campaign-plans"),
        srd_starters: work.join("campaign").join("srd-starters.json"),
        ready_campaigns: work.join("campaign").join("ready-campaigns.json"),
    });

    let expected = bundled.bundled_campaign_content_catalog().unwrap();
    let expected_authority = bundled.bundled_rift_authority().unwrap().clone();
    // Nothing is left to build from: a second read can only answer from the first one's work.
    std::fs::remove_dir_all(&work).unwrap();

    let mut second =
        bundled.bundled_campaign_content_catalog().expect("the second read rebuilt the bundled packages");
    assert_eq!(second, expected);
    second[0].insert("title".into(), Json::from("Caller-local title"));
    let plan = second.iter_mut().find(|item| item["kind"] == "campaign_plan").expect("a bundled Plan");
    plan["ruleset"]["id"] = Json::from("caller-local-ruleset");
    plan["starting_party"]["player_character"]["mode"] = Json::from("caller-local-mode");

    assert_eq!(bundled.bundled_campaign_content_catalog().unwrap(), expected);
    assert_eq!(bundled.bundled_rift_authority().unwrap(), &expected_authority);
}
