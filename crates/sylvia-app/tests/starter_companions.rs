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
use sylvia_app::initial_character_state::CharacterCheck;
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
        CharacterCheck::Creating,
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
