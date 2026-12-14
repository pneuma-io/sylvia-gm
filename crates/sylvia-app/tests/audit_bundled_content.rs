//! Bundled-content situations:
//!
//! - the shipped SRD Lite package record names SRD 5.2.1 by its PDF's hash and carries no legacy
//!   SRD path;
//! - repeated library reads reuse the bundled packages validated by the first read. 0.4.1's test
//!   replaced `materialize_package_archive` with a failure; here the real condition is used
//!   instead: the bundled sources are copied, read once, then deleted, and the second read must
//!   answer the same from what the first one validated.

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
    // 0.4.1 checks `json.dumps(record, ensure_ascii=False)`; the record's own text holds the same
    // characters, and a parsed-and-printed copy covers any escaped form.
    assert!(!text.contains("dnd-5e-srd"));
    assert!(!record.to_string().contains("dnd-5e-srd"));
}

#[test]
fn repeated_library_reads_reuse_validation_and_return_owned_choices() {
    let root = repository();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-bundled-reuse");
    let _ = std::fs::remove_dir_all(&work);
    let campaign = root.join("app-data").join("campaign");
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

/// Every ready-made character Sylvia ships (the Rift party template, the ready campaigns' parties,
/// the SRD starters and the Plans' authored Character Files) starts with a usable active weapon
/// set (#952): its main hand is a carried weapon of the set's kind, its off hand is empty, a
/// carried shield beside a one-handed weapon, or the same two-handed weapon, and a ranged set has
/// ammunition. A filled inactive set obeys the same rules.
#[test]
fn every_shipped_ready_made_character_has_a_usable_active_weapon_set() {
    let root = repository();
    let read = |path: PathBuf| -> Json {
        serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap_or_else(|error| {
            panic!("{} is not JSON: {error}", path.display());
        })
    };
    let catalog = read(root.join("rulesets/srd-lite/content/weapon-catalog.source.json"));
    let weapons = catalog["weapons"].as_object().expect("the weapon catalogue");

    let campaign = root.join("app-data").join("campaign");
    let mut characters: Vec<(String, Json)> = Vec::new();
    for (index, character) in read(campaign.join("the-rift-awakening.json"))["player_archetypes"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
    {
        characters.push((format!("the Rift party template {index}"), character.clone()));
    }
    for ready in read(campaign.join("ready-campaigns.json"))["campaigns"].as_array().unwrap() {
        for member in ready["party"].as_array().unwrap() {
            if let Some(character) = member.get("character") {
                characters.push((format!("ready campaign {}", ready["id"]), character.clone()));
            }
        }
    }
    for (index, character) in read(campaign.join("srd-starters.json")).as_array().unwrap().iter().enumerate() {
        characters.push((format!("SRD starter {index} ({})", character["id"]), character.clone()));
    }
    for plan in std::fs::read_dir(root.join("campaign-plans")).unwrap() {
        let files = plan.unwrap().path().join("setting-files").join("characters");
        let Ok(entries) = std::fs::read_dir(&files) else { continue };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|extension| extension == "json") {
                let character = read(path.clone());
                // A Character File for another Ruleset (Riichi Mahjong's table seat) has no weapons.
                if character["entity_state"].get("inventory").is_some() {
                    characters.push((path.display().to_string(), character));
                }
            }
        }
    }
    assert!(characters.len() >= 20, "the shipped ready-made characters were found");

    for (label, character) in &characters {
        let state = &character["entity_state"];
        let sets = &state["weapon_sets"];
        let inventory: Vec<&str> =
            state["inventory"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
        let active = sets["active_set"].as_str().unwrap_or_else(|| panic!("{label} has no active weapon set"));
        assert!(matches!(active, "melee" | "ranged"), "{label}: active set {active}");
        assert!(sets[active]["main_hand"].is_string(), "{label}: the active {active} set is empty");
        for kind in ["melee", "ranged"] {
            let Some(main) = sets[kind]["main_hand"].as_str() else {
                assert!(sets[kind]["off_hand"].is_null(), "{label}: an off hand without a main hand");
                continue;
            };
            let weapon = weapons.get(main).unwrap_or_else(|| panic!("{label}: {main} is not a weapon"));
            assert_eq!(weapon["kind"], kind, "{label}: {main} in the {kind} set");
            assert!(inventory.contains(&main), "{label}: {main} is not carried");
            let two_handed = weapon["properties"].as_array().unwrap().iter().any(|item| item == "two_handed");
            match sets[kind]["off_hand"].as_str() {
                None => assert!(!two_handed, "{label}: two-handed {main} with an empty off hand"),
                Some(off) if off == main && two_handed => {}
                Some("shield") => {
                    assert!(kind == "melee" && !two_handed, "{label}: a shield beside {main}");
                    assert!(inventory.contains(&"shield"), "{label}: the shield is not carried");
                }
                Some(off) => {
                    assert!(!two_handed, "{label}: {off} beside two-handed {main}");
                    assert!(inventory.contains(&off), "{label}: {off} is not carried");
                }
            }
            if let Some(ammunition) = weapon["ammunition_type"].as_str() {
                let count = state["ammunition"][ammunition].as_i64().unwrap_or(0);
                assert!(count > 0, "{label}: {main} has no {ammunition}");
            }
        }
    }
}
