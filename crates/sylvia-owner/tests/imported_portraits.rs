//! An imported character's picture and an imported persona through the player's commands: in the New
//! Campaign list, and in a No Ruleset campaign's party. Every text here was written for this test,
//! and the picture shows nothing.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::authority::guided::{
    create_guided_campaign_draft, finalize_campaign_construction, FinalizeConstruction,
};
use sylvia_app::authority::snapshots::snapshot;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::{b64, Json, JsonMap};
use sylvia_owner::creation_catalog::campaign_creation_catalog;
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle};

fn png() -> Vec<u8> {
    let chunk = |kind: &[u8], data: &[u8]| {
        let mut crc = flate2::Crc::new();
        crc.update(kind);
        crc.update(data);
        [&(data.len() as u32).to_be_bytes(), kind, data, &crc.sum().to_be_bytes()].concat()
    };
    let header = [&400u32.to_be_bytes()[..], &600u32.to_be_bytes(), &[8, 6, 0, 0, 0]].concat();
    [b"\x89PNG\r\n\x1a\n".to_vec(), chunk(b"IHDR", &header), chunk(b"IDAT", b"picture"), chunk(b"IEND", b"")]
        .concat()
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    let params: JsonMap = params.as_object().unwrap().clone();
    let known = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, known, &params).await.unwrap_or_else(|error| panic!("{method} failed: {error:?}"))
}

async fn import(context: &DispatchContext, folder: &std::path::Path, file: &str, card: Json) -> Json {
    let path = folder.join(file);
    std::fs::write(&path, card.to_string()).unwrap();
    let preview = call(context, "preview_character_card_file", json!({"source_path": path})).await;
    let digest = &preview["source_sha256"];
    call(context, "confirm_character_card_import", json!({"source_sha256": digest})).await["profile"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_imported_party_shows_its_pictures_in_a_no_ruleset_campaign() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imported-portraits");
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
    let context =
        DispatchContext::new("owner-portraits".into(), folder.clone(), store.clone(), Arc::clone(&bundled));

    let avatar = format!("data:image/png;base64,{}", b64::b64encode(&png()));
    let persona = json!({"type": "marinara_persona", "version": 1, "data": {
        "name": "Wren", "personaVersion": "1.0", "description": "A courier with a limp.", "avatar": avatar,
    }});
    let companion =
        json!({"spec": "chara_card_v2", "data": {"name": "Old Bram", "description": "Mends nets."}});
    let wren = import(&context, &folder, "wren.json", persona).await;
    let bram = import(&context, &folder, "bram.json", companion).await;

    // The player's list says who has a picture and who is their own; Builder's list doesn't.
    let marks = |items: &[Json], id: &Json| {
        let item = items.iter().find(|item| &item["id"] == id).expect("the character is listed");
        (item.get("portrait").cloned(), item.get("persona").cloned())
    };
    let listed = call(&context, "campaign_creation_catalog", json!({})).await;
    let listed = listed.as_array().unwrap();
    let (art, own) = marks(listed, &wren["id"]);
    let art = art.expect("Wren has a picture");
    assert_eq!(own, Some(json!(true)));
    assert_eq!(marks(listed, &bram["id"]), (None, None));
    let (storage, sources) = (folder.clone(), Arc::clone(&bundled));
    let builders = store
        .call(move |store| campaign_creation_catalog(&storage, store, &sources, true))
        .await
        .unwrap()
        .into_iter()
        .map(Json::Object)
        .collect::<Vec<_>>();
    assert_eq!(marks(&builders, &wren["id"]), (None, None));

    let draft = create_guided_campaign_draft(
        &store,
        "lantern-draft",
        "Lantern Road",
        "session-lantern",
        "standin",
        "standin/standin-narrator",
    )
    .await
    .unwrap();
    let ids = json!({"campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id});
    let with = |more: Json| {
        let mut params = ids.as_object().unwrap().clone();
        params.extend(more.as_object().unwrap().clone());
        Json::Object(params)
    };
    for (revision, (step, visible, answer)) in [
        ("ruleset", "No Ruleset", json!({"candidate_id": null})),
        ("name", "Lantern Road", json!({"display_name": "Lantern Road"})),
        ("boundaries_preferences", "None", json!({"boundaries": "None", "preferences": "Mystery"})),
        ("specific_requests", "None", json!({"no_additional_requests": true, "requests": ""})),
    ]
    .into_iter()
    .enumerate()
    {
        let answer = json!({"operation_id": format!("lantern-{step}"), "expected_construction_revision": revision,
            "current_step": step, "visible_answer": visible, "answer": answer});
        call(&context, "advance_guided_campaign_draft", with(answer)).await;
    }
    let start = json!({"operation_id": "lantern-start", "display_name": "Lantern Road", "candidate_id": null,
        "setting_id": null, "plan_id": null, "player_character_id": wren["id"], "companion_ids": [bram["id"]],
        "premise": "A courier and a friend walk the lantern road at dusk."});
    call(&context, "start_guided_campaign", with(start)).await;
    // The handoff itself: the command around it also needs a connected model.
    let plan = folder.join("campaigns").join(&draft.campaign_id).join("campaign-plan.md");
    let (_, _, handoff) = finalize_campaign_construction(
        &store,
        &FinalizeConstruction {
            campaign_id: &draft.campaign_id,
            dm_provider_id: "standin",
            dm_model_id: "standin/standin-narrator",
            plan_artifact_text: &std::fs::read_to_string(plan).unwrap(),
            structured_plan: None,
            world: None,
            lore: &[],
        },
    )
    .await
    .unwrap();

    let campaign = json!({"campaign_id": draft.campaign_id});
    let shown = call(&context, "campaign_portraits", campaign).await;
    assert_eq!(shown["actors"], json!({"pc-wren": art}), "{shown}");
    assert_eq!(shown["speakers"], json!({"Wren": art}), "{shown}");
    assert_eq!(shown["art"][art.as_str().unwrap()]["frame"]["zoom"], 1.0, "{shown}");
    assert!(!shown.to_string().contains("base64"), "ids only: {shown}");
    let image = call(&context, "portrait_image", json!({"art_id": art})).await;
    assert_eq!(image["image"], json!(avatar));

    // Both are deleted from the library: the campaign still shows her, until it is deleted too.
    for character in [&wren, &bram] {
        let asked = json!({"kind": "character_profile", "artifact_id": character["id"],
            "expected_content_sha256": character["content_sha256"],
            "confirmation": format!("permanently delete {}", character["id"].as_str().unwrap())});
        let answer = call(&context, "delete_reusable_library_entry", asked).await;
        assert_eq!(answer["deleted"], true, "{}", character["name"]);
    }
    let listed = call(&context, "campaign_creation_catalog", json!({})).await;
    assert!(!listed.to_string().contains("character-profile-"), "{listed}");
    let campaign = json!({"campaign_id": draft.campaign_id});
    assert_eq!(call(&context, "campaign_portraits", campaign).await, shown);
    assert_eq!(call(&context, "portrait_image", json!({"art_id": art})).await["image"], json!(avatar));
    let originals = || std::fs::read_dir(folder.join("character-card-imports")).unwrap().count();
    assert_eq!(originals(), 1, "only the file with the picture the campaign shows");

    let revision = snapshot(&store, &draft.campaign_id).await.unwrap().state.revision;
    let trash = json!({"operation_id": "lantern-trash", "campaign_id": draft.campaign_id,
        "expected_revision": revision, "designated_session_id": handoff.fields().dm_session_id});
    let trashed = call(&context, "trash_campaign", trash).await;
    assert_eq!(originals(), 1, "a campaign in the trash can come back");
    let purge = json!({"operation_id": "lantern-purge", "campaign_id": draft.campaign_id,
        "expected_revision": trashed["resulting_revision"],
        "confirmation": format!("permanently purge {}", draft.campaign_id)});
    call(&context, "purge_campaign", purge).await;
    assert_eq!(originals(), 0);

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
