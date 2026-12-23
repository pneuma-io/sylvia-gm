//! Another app's settings, kept with an imported character, and the ways a campaign leaves the
//! computer: a companion adapted from that character for a new campaign, and the campaign's export.
//! Every text here was written for this test.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::builder_references::{launch_references, reference_reader};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle};

/// In every setting of the imported file, and in nothing the character says.
const SETTING: &str = "Quillon setting";
/// In the character's own text.
const STORY: &str = "Saltmarsh";
const TITLE: &str = "The Ferry Road";

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    let params: JsonMap = params.as_object().unwrap().clone();
    let known = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, known, &params).await.unwrap_or_else(|error| panic!("{method} failed: {error:?}"))
}

fn holds(bytes: &[u8], text: &str) -> bool {
    bytes.windows(text.len()).any(|window| window == text.as_bytes())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_with_an_adaptation_chat_exports_none_of_the_kept_settings() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("adapted-character-export");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) = StoreHandle::spawn(move || {
        let mut store = AuthorityStore::open_for_application_owner(&database, None)?;
        store.prepare_new_campaign_storage()?;
        Ok(store)
    })
    .unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let bundled = Arc::new(BundledPackages::new(BundledSources {
        portraits_root: folder.join("no-portraits"),
        ..BundledSources::from_repository_root(&root)
    }));
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let context =
        DispatchContext::new("owner-adapted".into(), folder.clone(), store.clone(), Arc::clone(&bundled));

    // A character from another app, with that app's settings in it.
    let source = folder.join("vela.json");
    let card = json!({"spec": "chara_card_v2", "spec_version": "2.0", "data": {
        "name": "Vela", "description": "Poles the Saltmarsh ferry.",
        "system_prompt": format!("{SETTING}: system prompt"),
        "extensions": {"window": format!("{SETTING}: extension")},
    }});
    std::fs::write(&source, card.to_string()).unwrap();
    let preview = call(&context, "preview_character_card_file", json!({"source_path": source})).await;
    let digest = &preview["source_sha256"];
    let vela = call(&context, "confirm_character_card_import", json!({"source_sha256": digest})).await
        ["profile"]
        .clone();

    // Any shipped Plan with room for a companion the player adapts, asking nothing more itself.
    let listed = call(&context, "campaign_creation_catalog", json!({})).await;
    let kinds =
        |kind: &'static str| listed.as_array().unwrap().iter().filter(move |item| item["kind"] == kind);
    let plan = kinds("campaign_plan")
        .find(|plan| {
            let room = &plan["starting_party"]["custom_companions"];
            room["maximum"].as_i64() > Some(0)
                && room["minimum"] == 0
                && plan["interview_contribution"].is_null()
        })
        .expect("a Plan with room for a companion");
    let ruleset =
        kinds("ruleset").find(|item| item["id"] == plan["ruleset"]["id"]).expect("the Plan's Ruleset");
    let chosen = json!({"candidate_id": ruleset["selection_id"], "setting_id": plan["campaign_setting"]["id"],
        "plan_id": plan["id"]});
    let options = json!({"ruleset_selection": chosen["candidate_id"], "setting_id": chosen["setting_id"],
        "plan_id": chosen["plan_id"]});
    let options = call(&context, "campaign_party_options", options).await;
    let player = &options["player_archetypes"][0]["id"];

    // A new campaign, up to its party.
    let draft = call(
        &context,
        "create_guided_campaign_draft",
        json!({"operation_id": "ferry-draft", "display_name": TITLE, "provider_id": "standin",
               "model_id": "standin/standin-narrator"}),
    )
    .await;
    let with = |more: Json| {
        let mut params = JsonMap::new();
        params.insert("campaign_id".into(), draft["campaign_id"].clone());
        params.extend(more.as_object().unwrap().clone());
        Json::Object(params)
    };
    let answer = |revision: i64, step: &str, answer: Json| {
        with(
            json!({"operation_id": format!("ferry-{step}"), "builder_session_id": draft["builder_session_id"],
            "expected_construction_revision": revision, "current_step": step, "visible_answer": step,
            "answer": answer}),
        )
    };
    for (revision, (step, value)) in (0..).zip([
        ("ruleset", json!({"candidate_id": chosen["candidate_id"]})),
        ("setting", json!({"setting_id": chosen["setting_id"]})),
        ("plan", json!({"plan_id": chosen["plan_id"]})),
        ("name", json!({"display_name": TITLE})),
    ]) {
        call(&context, "advance_guided_campaign_draft", answer(revision, step, value)).await;
    }

    // Vela is adapted as a companion for it, in a chat of its own.
    let launch = json!({"operation_id": "ferry-adapt", "purpose": "companion",
        "parent_session_id": draft["builder_session_id"], "expected_construction_revision": 4,
        "visible_answer": "Adapt Vela", "character_profile_id": vela["id"],
        "character_profile_sha256": vela["content_sha256"]});
    let chat = call(&context, "start_guided_creation_subflow", with(launch)).await;
    let chat = store.session_context(chat["child_session_id"].as_str().unwrap()).await.unwrap();

    // On this computer the chat's record is the whole character, as 0.4.2 saved it, and the Builder
    // reads it without the settings.
    let profile = load_character_profile(&folder, vela["id"].as_str().unwrap(), None).unwrap();
    let whole = json!({"artifact_id": profile.artifact_id, "content_sha256": profile.content_sha256,
        "profile": profile.profile});
    let saved = launch_references(&chat).unwrap().unwrap()["character_profile"].clone();
    assert_eq!(saved, whole);
    assert!(saved.to_string().contains(SETTING), "the settings are in the chat's own record");
    let read = store
        .call(move |store| {
            reference_reader(store, &chat)?
                .expect("the chat has references")
                .read("character-profile/profile.json")
        })
        .await
        .unwrap();
    assert!(read.contains(STORY) && !read.contains(SETTING), "what the Builder reads: {read}");

    // The campaign is started and exported. The archive is stored, not compressed.
    for (revision, (step, value)) in (4..).zip([
        ("participants", json!({"archetype_id": player, "companion_ids": []})),
        ("boundaries_preferences", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", json!({"requests": []})),
    ]) {
        call(&context, "advance_guided_campaign_draft", answer(revision, step, value)).await;
    }
    let start = json!({"operation_id": "ferry-start", "builder_session_id": draft["builder_session_id"],
        "display_name": TITLE, "candidate_id": chosen["candidate_id"], "setting_id": chosen["setting_id"],
        "plan_id": chosen["plan_id"], "player_character_id": player, "companion_ids": []});
    call(&context, "start_guided_campaign", with(start)).await;
    let export = json!({"export_id": "ferry-road", "operation_id": "ferry-export", "include_thinking": true});
    call(&context, "export_campaign", with(export)).await;
    let archive = std::fs::read(folder.join("exports").join("ferry-road.sylvia-gm-campaign")).unwrap();
    assert!(holds(&archive, TITLE), "the archive's text can be read here");
    assert!(!holds(&archive, SETTING), "the export holds another app's settings");

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
