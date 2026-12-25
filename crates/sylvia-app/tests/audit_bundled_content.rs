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
        portraits_root: work.join("portraits"),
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
/// the SRD starters, the Plans' authored Character Files, and the characters inside every shipped
/// campaign package, which a campaign started from that Plan reads) starts with a usable active weapon
/// set: its main hand is a carried weapon of the set's kind, its off hand is empty, a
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
    for (index, character) in read(campaign.join("srd-starters.json")).as_array().unwrap().iter().enumerate()
    {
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
    // Each shipped campaign package: its Setting's Character Files and the player archetypes of
    // a party template it carries, as a campaign started from it reads them.
    for plan in std::fs::read_dir(root.join("campaign-plans")).unwrap() {
        let path = plan.unwrap().path().join("setting.sylvia-gm-package");
        let Ok(archive) = std::fs::read(&path) else { continue };
        let package = path.display().to_string();
        for (file, value) in setting_json_files(&archive) {
            if file.ends_with("/party-template.json") {
                for (index, character) in value["player_archetypes"].as_array().unwrap().iter().enumerate() {
                    characters.push((format!("{package}: {file} archetype {index}"), character.clone()));
                }
            } else if file.starts_with("characters/") && value["entity_state"].get("inventory").is_some() {
                characters.push((format!("{package}: {file}"), value));
            }
        }
    }
    assert!(characters.len() >= 40, "the shipped ready-made characters were found");

    for (label, character) in &characters {
        let state = &character["entity_state"];
        let sets = &state["weapon_sets"];
        let inventory: Vec<&str> =
            state["inventory"].as_array().unwrap().iter().filter_map(Json::as_str).collect();
        let active =
            sets["active_set"].as_str().unwrap_or_else(|| panic!("{label} has no active weapon set"));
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

/// Each ready campaign's party member records its character's hash, which the start checks, so an
/// edited character with a stale hash refuses its ready campaign ("The prepared template is
/// unavailable or changed").
#[test]
fn every_ready_campaign_character_matches_its_recorded_hash() {
    let path = repository().join("app-data/campaign/ready-campaigns.json");
    let ready: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let mut checked = 0;
    for campaign in ready["campaigns"].as_array().unwrap() {
        for member in campaign["party"].as_array().unwrap() {
            let Some(character) = member.get("character") else { continue };
            let digest = sylvia_base::hash::sha256_hex(sylvia_domain::package_library::canonical_json_bytes(
                character,
            ));
            assert_eq!(
                member["content_sha256"], digest,
                "ready campaign {}: {}'s recorded hash",
                campaign["id"], character["id"]
            );
            checked += 1;
        }
    }
    assert!(checked >= 9, "the ready campaigns' characters were found");
}

/// A made-up list of any length is offered whole, each party previewed from its data: a character the
/// adventure brings with it has their own name, summary and profile, from their Character File, in a Ruleset
/// with classes and in one without.
#[test]
fn a_ready_campaign_list_of_any_length_is_previewed_from_its_own_data() {
    let root = repository();
    let shipped: Json = serde_json::from_str(
        &std::fs::read_to_string(root.join("app-data/campaign/ready-campaigns.json")).unwrap(),
    )
    .unwrap();
    let work = Path::new(env!("CARGO_TARGET_TMPDIR")).join("audit-ready-lists");
    std::fs::create_dir_all(&work).unwrap();
    let inventory = work.join("ready-campaigns.json");
    let bundled = BundledPackages::new(BundledSources {
        ready_campaigns: inventory.clone(),
        ..BundledSources::from_repository_root(&root)
    });
    // A fifth campaign, whose Ruleset has no classes, levels or hit points and whose Plan fixes its player.
    let plan = bundled.bundled_plan("riichi-quick-test").unwrap().unwrap();
    let mut rows = shipped["campaigns"].as_array().unwrap().clone();
    rows.push(serde_json::json!({
        "id": "riichi-quick-test",
        "plan_content_sha256": plan.content_sha256,
        "bindings": plan.plan.payload["bindings"],
        "party": [{"role": "player_character", "required_character_id": "you"}],
    }));
    let brought = |plan_id: &str, character_id: &str| -> Json {
        let path = format!("campaign-plans/{plan_id}/setting-files/characters/{character_id}.json");
        serde_json::from_str(&std::fs::read_to_string(root.join(path)).unwrap()).unwrap()
    };
    let mut required = 0;
    for length in [5, 1, 0] {
        let list = serde_json::json!({
            "format_version": 1, "provenance": shipped["provenance"], "campaigns": rows[..length],
        });
        std::fs::write(&inventory, serde_json::to_vec(&list).unwrap()).unwrap();
        let offered = sylvia_app::ready_campaigns::ready_campaign_catalog(&bundled)
            .unwrap_or_else(|error| panic!("a list of {length}: {}", error.message()));
        assert_eq!(offered.len(), length, "every campaign in a list of {length} is offered");
        for (row, offered) in rows.iter().zip(&offered) {
            let id = row["id"].as_str().unwrap();
            assert_eq!(offered["id"], id);
            let members = row["party"].as_array().unwrap();
            let previews = offered["party"].as_array().unwrap();
            assert_eq!(members.len(), previews.len(), "{id}");
            for (member, preview) in members.iter().zip(previews) {
                let character = match member.get("required_character_id").and_then(Json::as_str) {
                    Some(character_id) => {
                        required += 1;
                        brought(id, character_id)
                    }
                    None => member["character"].clone(),
                };
                assert_eq!(preview["role"], member["role"], "{id}");
                assert_eq!(preview["summary"], character["summary"], "{id}");
                assert_eq!(preview["profile"], character["authored_profile"], "{id}");
                let participant = &character["participant"];
                assert_eq!(preview["name"], participant["name"], "{id}");
                assert_eq!(preview.get("level"), participant.get("level"), "{id}");
                assert_eq!(preview.get("classes"), participant.get("classes"), "{id}");
            }
        }
    }
    assert_eq!(required, 3, "characters the adventures bring with them were previewed");
    let _ = std::fs::remove_dir_all(&work);
}

/// The JSON files of a campaign package's Campaign Setting, by their path in the Setting.
fn setting_json_files(archive: &[u8]) -> Vec<(String, Json)> {
    use sylvia_domain::package_archive::zipfile::ZipArchive;
    let zip = ZipArchive::open(archive).unwrap_or_else(|error| panic!("a package: {}", error.message()));
    let member = |name: &str| -> Vec<u8> {
        let info =
            zip.infos().iter().find(|info| info.filename == name).unwrap_or_else(|| panic!("no {name}"));
        let mut raw = Vec::new();
        zip.read_chunks(info, 1 << 20, |chunk| {
            raw.extend_from_slice(chunk);
            Ok::<(), ()>(())
        })
        .unwrap_or_else(|_| panic!("{name} could not be read"));
        raw
    };
    let manifest: Json = serde_json::from_slice(&member("manifest.json")).unwrap();
    let mut files = Vec::new();
    for package in manifest["packages"].as_array().unwrap() {
        if package["content_kind"] != "campaign_setting" {
            continue;
        }
        let id = package["id"].as_str().unwrap();
        for file in package["files"].as_array().unwrap() {
            let path = file["path"].as_str().unwrap();
            if path.ends_with(".json") {
                let value = serde_json::from_slice(&member(&format!("packages/{id}/{path}")))
                    .unwrap_or_else(|error| panic!("{id}/{path} is not JSON: {error}"));
                files.push((path.to_owned(), value));
            }
        }
    }
    files
}
