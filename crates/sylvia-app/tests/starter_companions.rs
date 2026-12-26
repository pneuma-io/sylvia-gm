//! A Plan whose party takes companions, needed or optional, also offers the twelve built-in
//! starters as companions, after the player's own; and one party can't hold the same starter as
//! both its Player Character and a Companion.
//!
//! Runs over the selection vectors' fake owner, with Rift Awakening's bundled snapshot (custom
//! companions 1–5) beside Last Cart Through's (0–2).

mod selection_owner;

use selection_owner::{fresh_work, key, Archive, Owner};
use serde_json::json;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_library_selection::{materialize_library_party, resolve_campaign_library_selection};
use sylvia_app::reusable_participants::save_reusable_participant;
use sylvia_base::{json, Json};
use sylvia_domain::authority::PackageRole;
use sylvia_domain::campaign_plan::PackageBinding;

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn rows<'a>(options: &'a serde_json::Map<String, Json>, key: &str) -> &'a Vec<Json> {
    options[key].as_array().unwrap()
}

#[test]
fn plans_that_take_companions_offer_the_starters_once_per_party() {
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let snapshot = |plan_id: &str| bundled.bundled_plan(plan_id).unwrap().unwrap().package_snapshot.unwrap();
    let mut archives = HashMap::new();
    archives.insert("cart".to_owned(), Rc::new(Archive::new(&snapshot("last-cart-through"))));
    archives.insert("rift".to_owned(), Rc::new(Archive::new(&snapshot("rift-awakening"))));
    let work = fresh_work("starter-companions");
    let storage = work.join("storage");
    let (_, saved) = selection_owner::storage(&bundled, &root, &storage, &archives["cart"]);
    let cart_friend = &saved[1];
    // The player's own companion for Rift Awakening's exact Setting.
    let rift_archive = &archives["rift"];
    let primary = rift_archive
        .lock
        .entries()
        .iter()
        .find(|entry| entry.role() == PackageRole::Primary)
        .unwrap()
        .clone();
    let declaration =
        rift_archive.declarations[&key(primary.package_id(), primary.version(), primary.sha256())][0].clone();
    let setting = &bundled.bundled_plan("rift-awakening").unwrap().unwrap().plan.payload["bindings"]
        ["campaign_setting"];
    let binding = PackageBinding {
        package_id: setting["id"].as_str().unwrap().to_owned(),
        version: setting["version"].as_str().unwrap().to_owned(),
        content_sha256: setting["content_sha256"].as_str().unwrap().to_owned(),
    };
    let starter_rows =
        json::loads(&std::fs::read_to_string(root.join("app-data/campaign/srd-starters.json")).unwrap())
            .unwrap();
    let fighter = starter_rows.as_array().unwrap().iter().find(|row| row["id"] == "fighter").unwrap().clone();
    let mut participant = fighter["participant"].clone();
    participant["name"] = json!("Rift Friend");
    let saved_friend = save_reusable_participant(
        &storage,
        "starter-companions-rift-friend",
        "companion",
        "Rift Friend.",
        &json!("Rift Friend is saved."),
        &participant,
        &fighter["entity_state"],
        &primary,
        &declaration,
        &binding,
        None,
        None,
        None,
    )
    .unwrap()
    .artifact_id;
    let owner = Owner::new(&archives, &["cart".to_owned(), "rift".to_owned()], &Json::Null);

    // Rift Awakening needs 1–5 companions: the saved companion, then the twelve starters.
    let rift = resolve_campaign_library_selection(
        &owner,
        &bundled,
        &storage,
        "cand-rift",
        "pneuma.severed-lands",
        "rift-awakening",
    )
    .unwrap();
    let options = rift.party_options(&bundled).unwrap();
    let players = rows(&options, "player_archetypes");
    let companions = rows(&options, "companions");
    let starters: Vec<&Json> = players.iter().filter(|row| row["builtin_starter"] == json!(true)).collect();
    assert_eq!(starters.len(), 12);
    assert_eq!(companions.len(), 13);
    assert_eq!(companions[0]["id"], json!(saved_friend));
    assert_eq!(companions[0]["name"], json!("Rift Friend"));
    assert!(companions[0].get("starter_player_character_id").is_none());
    for (companion, player) in companions[1..].iter().zip(&starters) {
        assert_eq!(companion["kind"], json!("companion"));
        assert_eq!(companion["builtin_starter"], json!(true));
        assert_eq!(companion["campaign_ready"], json!(true));
        assert_eq!(companion["name"], player["name"]);
        assert_eq!(companion["starter_player_character_id"], player["id"]);
        assert_ne!(companion["id"], player["id"]);
        assert_eq!(companion["starter_preview"]["participant"]["party_role"], json!("companion"));
    }

    // Two starters make a party: one as the Player Character, the other as a Companion.
    let player = starters[0]["id"].as_str().unwrap();
    let other = companions[2]["id"].as_str().unwrap().to_owned();
    let (participants, _, party) =
        materialize_library_party(&owner, &rift, "party-operation", player, std::slice::from_ref(&other))
            .unwrap();
    assert_eq!(participants.len(), 2);
    assert_eq!(party[1]["party_role"], json!("companion"));
    assert_eq!(party[1]["name"], companions[2]["name"]);
    assert_eq!(participants[1].data()["party_role"], json!("companion"));

    // The chosen Player Character's own companion form is refused.
    let twin = companions[1]["id"].as_str().unwrap().to_owned();
    let error = materialize_library_party(&owner, &rift, "party-operation", player, &[twin]).unwrap_err();
    assert_eq!(error.message(), "The Player Character can't also join the party as a Companion");

    // Last Cart Through's companions are optional (0–2): the player's own, then the same starters.
    let cart = resolve_campaign_library_selection(
        &owner,
        &bundled,
        &storage,
        "cand-cart",
        "pneuma.severed-lands",
        "last-cart-through",
    )
    .unwrap();
    let options = cart.party_options(&bundled).unwrap();
    let companions = rows(&options, "companions");
    assert_eq!(companions.len(), 13);
    assert_eq!(companions[0]["id"], json!(cart_friend));
    assert!(companions[1..].iter().all(|row| row["builtin_starter"] == json!(true)));
    let players = rows(&options, "player_archetypes");
    let starters: Vec<&Json> = players.iter().filter(|row| row["builtin_starter"] == json!(true)).collect();
    for (companion, player) in companions[1..].iter().zip(&starters) {
        assert_eq!(companion["starter_player_character_id"], player["id"]);
    }
    // Every Player Character, the player's own included, carries the preview the party step shows.
    assert!(players.iter().all(|row| row["starter_preview"]["participant"].is_object()));

    let _ = std::fs::remove_dir_all(&work);
}

/// Creation rules with a value that can't be worked out for anyone, and that nothing requires: each
/// character of the party joins, and the campaign's record of them holds the private note.
#[test]
fn a_party_made_with_a_value_missing_starts_with_the_note() {
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let snapshot = bundled.bundled_plan("last-cart-through").unwrap().unwrap().package_snapshot.unwrap();
    let party_of = |name: &str, archive: Archive| {
        let archives = HashMap::from([("cart".to_owned(), Rc::new(archive))]);
        let work = fresh_work(name);
        let storage = work.join("storage");
        selection_owner::storage(&bundled, &root, &storage, &archives["cart"]);
        let owner = Owner::new(&archives, &["cart".to_owned()], &Json::Null);
        let cart = resolve_campaign_library_selection(
            &owner,
            &bundled,
            &storage,
            "cand-cart",
            "pneuma.severed-lands",
            "last-cart-through",
        )
        .unwrap();
        let options = cart.party_options(&bundled).unwrap();
        let starter = |key: &str, index: usize| {
            let mut starters = rows(&options, key).iter().filter(|row| row["builtin_starter"] == json!(true));
            starters.nth(index).unwrap()["id"].as_str().unwrap().to_owned()
        };
        let (player, companion) = (starter("player_archetypes", 0), starter("companions", 1));
        let (_, _, party) =
            materialize_library_party(&owner, &cart, "party-operation", &player, &[companion]).unwrap();
        let _ = std::fs::remove_dir_all(&work);
        party
    };
    let shipped = party_of("starters-as-shipped", Archive::new(&snapshot));
    assert_eq!(shipped.len(), 2);

    let mut archive = Archive::new(&snapshot);
    for rules in
        archive.declarations.values_mut().flatten().filter_map(|one| one.initial_state_validation.as_mut())
    {
        rules["definitions"]["harbours"] = json!({"Gull": 3});
        let steps = rules["effects"].as_array_mut().unwrap();
        steps.push(json!({"set": {"field": "_berth", "value": "definitions.harbours[participant.name]"}}));
        steps.push(json!({"require": {"condition": "_berth == null", "error": "No berth is left."}}));
    }
    for (member, before) in party_of("starters-with-a-gap", archive).iter().zip(&shipped) {
        let note = &member["character_file"]["creation_not_worked_out"];
        let values = note["values"].as_array().expect("a note");
        assert!(values.iter().any(|one| one["value"] == "definitions.harbours[participant.name]"), "{note}");
        assert!(note["requirements"].as_array().unwrap().contains(&json!("_berth == null")), "{note}");
        let mut without = member.clone();
        without["character_file"] = before["character_file"].clone();
        assert_eq!(&without, before);
    }
}
