//! An imported character's picture and an imported persona through the player's commands: in the New
//! Campaign list, in a No Ruleset campaign's party and in a campaign with a ruleset. Every text here was written for this test,
//! and the picture shows nothing.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::authority::guided::{
    create_guided_campaign_draft, finalize_campaign_construction, FinalizeConstruction,
};
use sylvia_app::authority::knowledge::{read_campaign_reference, search_campaign_knowledge, KnowledgeSearch};
use sylvia_app::authority::snapshots::snapshot;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::reusable_participants::save_reusable_participant;
use sylvia_base::{b64, Json, JsonMap};
use sylvia_domain::authority::{PackageLockEntry, PackageRole};
use sylvia_owner::creation_catalog::campaign_creation_catalog;
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

#[path = "support/rift.rs"]
mod rift;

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

struct Opened {
    folder: PathBuf,
    store: StoreHandle,
    thread: StoreThread,
    bundled: Arc<BundledPackages>,
    context: DispatchContext,
}

/// An empty Sylvia of its own, without shipped portraits.
fn open(name: &str) -> Opened {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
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
    Opened { folder, store, thread, bundled, context }
}

fn persona(avatar: &str) -> Json {
    json!({"type": "marinara_persona", "version": 1, "data": {
        "name": "Wren", "personaVersion": "1.0", "description": "A courier with a limp.", "avatar": avatar,
    }})
}

/// The player deletes a library entry for good.
async fn delete(context: &DispatchContext, kind: &str, id: &str, content_sha256: &str) {
    let asked = json!({"kind": kind, "artifact_id": id, "expected_content_sha256": content_sha256,
        "confirmation": format!("permanently delete {id}")});
    let answer = call(context, "delete_reusable_library_entry", asked).await;
    assert_eq!(answer["deleted"], true, "{id}");
}

/// The player takes a character's picture off, or puts it back.
async fn show_picture(context: &DispatchContext, character: &Json, shown: bool) -> Json {
    call(context, "show_character_picture", json!({"artifact_id": character["id"], "shown": shown})).await
}

/// How many characters have the player's choice about their picture saved.
fn choices(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder.join("character-pictures")).map_or(0, Iterator::count)
}

/// What the Game Master reads about the party member at `source` and `path`, which must say nothing of the
/// picture `art`; nor may a search find it.
async fn gm_reads(store: &StoreHandle, campaign: &str, source: &str, path: &str, art: &str) -> String {
    let read = read_campaign_reference(store, campaign, &json!(source), &json!(path), None).await.unwrap();
    let digest = art.strip_prefix("imported-").expect("an imported picture");
    let text = Json::Object(read).to_string();
    for picture in [digest, r#"picture\""#, "card://", "pictured_character", "no picture"] {
        assert!(!text.contains(picture), "{path} tells the Game Master of the picture: {text}");
    }
    let search = KnowledgeSearch { query: json!(digest), sources: None, limit: json!(8), offset: json!(0) };
    let found = search_campaign_knowledge(store, campaign, &search).await.unwrap();
    assert_eq!(found["matches"], json!([]));
    text
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_imported_party_shows_its_pictures_in_a_no_ruleset_campaign() {
    let Opened { folder, store, thread, bundled, context } = open("imported-portraits");
    let avatar = format!("data:image/png;base64,{}", b64::b64encode(&png()));
    let companion =
        json!({"spec": "chara_card_v2", "data": {"name": "Old Bram", "description": "Mends nets."}});
    let wren = import(&context, &folder, "wren.json", persona(&avatar)).await;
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
    let card =
        gm_reads(&store, &draft.campaign_id, "campaign_state", "pc-wren/card", art.as_str().unwrap()).await;
    assert!(card.contains("A courier with a limp."), "{card}");

    // The player takes her picture off: the campaign follows, and it can be put back.
    let looks = show_picture(&context, &wren, false).await;
    assert_eq!(looks, json!({"artifact_id": wren["id"], "picture_removed": true, "persona": true}));
    let asked = json!({"campaign_id": draft.campaign_id});
    let without = call(&context, "campaign_portraits", asked.clone()).await;
    assert_eq!((&without["actors"], &without["speakers"]), (&json!({}), &json!({})), "{without}");
    let listed = call(&context, "campaign_creation_catalog", json!({})).await;
    let item = listed.as_array().unwrap().iter().find(|item| item["id"] == wren["id"]).unwrap().clone();
    assert_eq!((item.get("portrait"), &item["picture_removed"]), (None, &json!(true)));
    gm_reads(&store, &draft.campaign_id, "campaign_state", "pc-wren/card", art.as_str().unwrap()).await;
    assert_eq!(show_picture(&context, &wren, true).await["portrait"], art);
    assert_eq!(call(&context, "campaign_portraits", asked).await, shown);
    assert_eq!(choices(&folder), 0);

    // Both are deleted from the library: the campaign still shows her, until it is deleted too.
    for character in [&wren, &bram] {
        let text = |key: &str| character[key].as_str().unwrap();
        delete(&context, "character_profile", text("id"), text("content_sha256")).await;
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
    assert_eq!((originals(), choices(&folder)), (0, 0));

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_with_a_ruleset_keeps_its_picture_whatever_leaves_the_library() {
    let Opened { folder, store, thread, bundled, context } = open("imported-portraits-ruleset");
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let avatar = format!("data:image/png;base64,{}", b64::b64encode(&png()));
    let wren = import(&context, &folder, "wren.json", persona(&avatar)).await;
    let text = |key: &str| wren[key].as_str().unwrap();

    // With no campaign, the player's choice about her picture goes with her.
    show_picture(&context, &wren, false).await;
    assert_eq!(choices(&folder), 1);
    delete(&context, "character_profile", text("id"), text("content_sha256")).await;
    assert_eq!(choices(&folder), 0);
    assert_eq!(import(&context, &folder, "wren.json", persona(&avatar)).await["id"], wren["id"]);

    // Her Character File for the ruleset, from a shipped starter's numbers.
    let authority = bundled.bundled_rift_authority().unwrap();
    let ruleset = &authority.ruleset;
    let package = PackageLockEntry::new(
        &ruleset.package_id,
        &ruleset.version,
        &ruleset.content_sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )
    .unwrap();
    let starters = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../app-data/campaign/srd-starters.json"),
    );
    let starter = &serde_json::from_str::<Json>(&starters.unwrap()).unwrap()[0];
    let source = json!({"artifact_id": wren["id"], "content_sha256": wren["content_sha256"], "name": "Wren"});
    let file = save_reusable_participant(
        &folder,
        "wren-file",
        "player_character",
        starter["summary"].as_str().unwrap(),
        &starter["authored_profile"],
        &starter["participant"],
        &starter["entity_state"],
        &package,
        &bundled.bundled_rift_participant_declaration().unwrap(),
        &authority.setting,
        None,
        None,
        Some(&source),
    )
    .unwrap();

    let campaign = rift::start_guided_rift(&context, &file.artifact_id).await;
    let look = || call(&context, "campaign_portraits", json!({"campaign_id": campaign}));
    let originals = || std::fs::read_dir(folder.join("character-card-imports")).unwrap().count();
    let shown = look().await;
    let art = shown["art"].as_object().unwrap().keys().find(|art| art.starts_with("imported-"));
    let art = art.unwrap_or_else(|| panic!("the campaign shows her picture: {shown}")).clone();
    let state = snapshot(&store, &campaign).await.unwrap().state;
    let read = gm_reads(&store, &campaign, "participant", state.participants[0].participant_id(), &art).await;
    assert!(read.contains(&file.artifact_id), "her Character File: {read}");

    delete(&context, "player_character", &file.artifact_id, &file.content_sha256).await;
    assert_eq!(look().await, shown, "her Character File is gone");
    show_picture(&context, &wren, false).await;
    let without = look().await;
    assert!(!without.to_string().contains(&art), "taken off, with her Character File gone: {without}");
    show_picture(&context, &wren, true).await;
    delete(&context, "character_profile", text("id"), text("content_sha256")).await;
    assert_eq!(look().await, shown, "the saved character is gone too");
    assert_eq!(call(&context, "portrait_image", json!({"art_id": art})).await["image"], json!(avatar));
    assert_eq!(originals(), 1, "only the file with the picture the campaign shows");

    // Brought in again, taken off and deleted: the picture stays off in the campaign that plays her.
    import(&context, &folder, "wren.json", persona(&avatar)).await;
    show_picture(&context, &wren, false).await;
    delete(&context, "character_profile", text("id"), text("content_sha256")).await;
    assert_eq!((look().await, choices(&folder)), (without.clone(), 1));
    // Brought in once more with her picture, she has it.
    import(&context, &folder, "wren.json", persona(&avatar)).await;
    assert_eq!((look().await, choices(&folder)), (shown, 0));
    show_picture(&context, &wren, false).await;
    delete(&context, "character_profile", text("id"), text("content_sha256")).await;

    let state = snapshot(&store, &campaign).await.unwrap().state;
    let trash = json!({"operation_id": "rift-trash", "campaign_id": campaign,
        "expected_revision": state.revision, "designated_session_id": "session-portraits-rift"});
    let trashed = call(&context, "trash_campaign", trash).await;
    assert_eq!(originals(), 1, "a campaign in the trash can come back");
    let purge = json!({"operation_id": "rift-purge", "campaign_id": campaign,
        "expected_revision": trashed["resulting_revision"],
        "confirmation": format!("permanently purge {campaign}")});
    call(&context, "purge_campaign", purge).await;
    assert_eq!((originals(), choices(&folder)), (0, 0));

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
