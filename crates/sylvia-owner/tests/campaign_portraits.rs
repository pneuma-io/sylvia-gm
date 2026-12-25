//! `campaign_portraits` and `portrait_image` on real campaigns, with a placeholder catalogue (no
//! shipped art): each ready-made campaign's party matches by its Character Files, in play and on the
//! card that offers it, a new Rift campaign's opening creature by the Setting file its Plan names, the
//! Open Adventurer keeps initials, no reply carries an image, and an image comes back once by art id.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::authority::guided::{
    advance_guided_campaign_draft, create_guided_campaign_draft, AdvanceAnswer,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::ready_campaigns::{ready_campaign_catalog, start_ready_campaign, ReadyStart};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::Participant;
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle};

const SETTING_ID: &str = "pneuma.severed-lands";

fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn scratch(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("campaign-portraits-{name}"));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A few placeholder bytes with a WebP header: not an image anyone drew.
fn placeholder_webp(tag: &str) -> Vec<u8> {
    let body = format!("VP8Lplaceholder {tag}");
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&((body.len() + 4) as u32).to_le_bytes());
    bytes.extend_from_slice(b"WEBP");
    bytes.extend_from_slice(body.as_bytes());
    bytes
}

/// A placeholder portrait for each ready-made Character File, and one for the Rift Plan's opening
/// creature's Setting file. Every image file is written.
fn placeholder_portraits(folder: &Path) {
    let mut portraits = Vec::new();
    let mut add = |id: &str, scope: Json, subjects: Json| {
        let bytes = placeholder_webp(id);
        std::fs::write(folder.join(format!("{id}.webp")), &bytes).unwrap();
        portraits.push(json!({
            "id": id, "name": id, "group": "test", "scope": scope, "subjects": subjects,
            "portrait": {"file": format!("{id}.webp"), "sha256": sha256_hex(&bytes),
                         "frame": {"x": 0.5, "y": 0.3, "zoom": 1.2}, "source_png_sha256": "0".repeat(64)},
        }));
    };
    for (id, files) in [
        ("srd-starter-cleric", vec!["ready-cleric-1", "ready-cleric-2"]),
        ("srd-starter-fighter", vec!["ready-fighter-1", "ready-fighter-2"]),
        ("srd-starter-rogue", vec!["ready-rogue-2"]),
        ("srd-starter-bard", vec!["ready-bard-1"]),
        ("severed-party-tavin-bell", vec!["tavin-bell"]),
    ] {
        let subjects: Vec<Json> =
            files.iter().map(|file| json!({"kind": "character_file", "id": file})).collect();
        add(id, json!({}), Json::Array(subjects));
    }
    add(
        "severed-monster-rifthound",
        json!({"campaign_setting_id": SETTING_ID}),
        json!([{"kind": "setting_file", "path": "content/monsters/rifthound.md"}]),
    );
    let catalogue = json!({
        "format_id": "sylvia-gm-portrait-catalogue", "format_version": 1,
        "image": {"media_type": "image/webp", "width": 384, "height": 384},
        "portraits": portraits,
    });
    std::fs::write(folder.join("catalogue.json"), catalogue.to_string()).unwrap();
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    let params: JsonMap = params.as_object().unwrap().clone();
    let method = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, method, &params).await.unwrap_or_else(|error| panic!("{method:?} failed: {error:?}"))
}

/// A new guided campaign from the shipped Rift Plan with the Open Adventurer and no companions.
async fn start_guided_rift(context: &DispatchContext) -> String {
    let draft = create_guided_campaign_draft(
        &context.store,
        "portraits-draft",
        "Portraits Rift",
        "session-portraits-rift",
        "standin",
        "standin/standin-narrator",
    )
    .await
    .unwrap_or_else(|error| panic!("the guided draft: {error:?}"));
    let answers = [
        ("ruleset", "D&D 5e SRD 5.2.1", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
        ("setting", "Severed Lands", json!({"setting_id": SETTING_ID})),
        ("plan", "The Rift Awakening", json!({"plan_id": "the-rift-awakening"})),
        ("name", "Rift", json!({"display_name": "Portraits Rift"})),
        ("participants", "The adventurer", json!({"archetype_id": "open-adventurer", "companion_ids": []})),
        ("boundaries_preferences", "None", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", "No additional requests", json!({"requests": []})),
    ];
    let mut revision = 0;
    for (ordinal, (step, visible, answer)) in answers.iter().enumerate() {
        revision = advance_guided_campaign_draft(
            &context.store,
            &context.bundled,
            &AdvanceAnswer {
                operation_id: &format!("portraits-answer-{ordinal}"),
                campaign_id: &draft.campaign_id,
                builder_session_id: &draft.builder_session_id,
                expected_construction_revision: revision,
                current_step: step,
                visible_answer: visible,
                answer,
            },
        )
        .await
        .unwrap_or_else(|error| panic!("the guided {step} answer: {error:?}"))
        .construction_revision;
    }
    call(
        context,
        "start_guided_campaign",
        json!({"operation_id": "portraits-start", "campaign_id": draft.campaign_id,
               "builder_session_id": draft.builder_session_id, "display_name": "Portraits Rift",
               "candidate_id": "sylvia.srd-lite.bg3", "setting_id": SETTING_ID,
               "plan_id": "the-rift-awakening", "player_character_id": "open-adventurer",
               "companion_ids": []}),
    )
    .await;
    draft.campaign_id
}

/// Each participant's id and name, in the order the campaign keeps them.
async fn participants(store: &StoreHandle, campaign_id: &str) -> Vec<(String, String)> {
    let campaign = campaign_id.to_owned();
    let snapshot = store.call(move |store| store.snapshot(&campaign)).await.unwrap();
    let named = |participant: &Participant| {
        (participant.participant_id().to_owned(), participant.data()["name"].as_str().unwrap().to_owned())
    };
    snapshot.state.participants.iter().map(named).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ready_campaigns_and_a_new_rift_show_their_portraits_by_id() {
    let folder = scratch("owner");
    let portraits = folder.join("portraits");
    std::fs::create_dir_all(&portraits).unwrap();
    placeholder_portraits(&portraits);
    let database = folder.join("authority.sqlite3");
    let (store, thread) = StoreHandle::spawn(move || {
        let mut store = AuthorityStore::open_for_application_owner(&database, None)?;
        store.prepare_new_campaign_storage()?;
        Ok(store)
    })
    .unwrap();
    let bundled = Arc::new(BundledPackages::new(BundledSources {
        portraits_root: portraits.clone(),
        ..BundledSources::from_repository_root(&repository_root())
    }));
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let context =
        DispatchContext::new("owner-portraits".into(), folder.clone(), store.clone(), Arc::clone(&bundled));

    // Every ready-made campaign: each party member has a portrait.
    let catalog = ready_campaign_catalog(&bundled).unwrap();
    assert!(catalog.len() >= 4, "the ready-made campaigns were found");
    for (index, row) in catalog.iter().enumerate() {
        let template = row["id"].as_str().unwrap().to_owned();
        let request = ReadyStart {
            operation_id: format!("portraits-ready-{index}"),
            template_id: template.clone(),
            expected_content_sha256: row["content_sha256"].as_str().unwrap().into(),
            display_name: format!("Portraits {template}"),
            provider_id: "standin".into(),
            model_id: "standin/standin-narrator".into(),
        };
        let started = start_ready_campaign(&store, &bundled, &folder, &request)
            .await
            .unwrap_or_else(|error| panic!("ready campaign {template} did not start: {error:?}"));
        let campaign_id = started["campaign_id"].as_str().unwrap();
        let answer = call(&context, "campaign_portraits", json!({"campaign_id": campaign_id})).await;
        assert_eq!(answer["campaign_id"], json!(campaign_id));
        let party = participants(&store, campaign_id).await;
        assert!(!party.is_empty(), "{template} has a party");
        for (participant, _) in &party {
            let art = answer["actors"][participant].as_str();
            assert!(
                art.is_some_and(|art| answer["art"][art]["frame"].is_object()),
                "{template}: {participant} in {answer}"
            );
        }
        // The card on the Ready campaigns page shows the portrait, framed the same, before it starts.
        let previews = row["party"].as_array().unwrap();
        assert_eq!(previews.len(), party.len(), "{template}");
        for (participant, name) in &party {
            let preview = previews.iter().find(|preview| preview["name"] == name.as_str()).unwrap();
            let art = &answer["actors"][participant];
            assert_eq!(&preview["portrait"]["art_id"], art, "{template}: {name}");
            assert_eq!(preview["portrait"]["frame"], answer["art"][art.as_str().unwrap()]["frame"]);
        }
        assert!(!answer["speakers"].as_object().unwrap().is_empty(), "{template}: {answer}");
        let text = answer.to_string();
        assert!(!text.contains("base64") && !text.contains(".webp"), "{template}: no image in {text}");
    }

    // A new Rift campaign: the Open Adventurer keeps initials; the opening creature's Plan entry
    // names its Setting file.
    let rift = start_guided_rift(&context).await;
    let answer = call(&context, "campaign_portraits", json!({"campaign_id": rift})).await;
    for (participant, _) in participants(&store, &rift).await {
        assert!(
            answer["actors"].get(&participant).is_none(),
            "the Open Adventurer has no portrait: {answer}"
        );
    }
    assert_eq!(answer["actors"]["rift-opening-riftwolf"], json!("severed-monster-rifthound"), "{answer}");

    // An image comes back by art id; anything else is null, never an error.
    let image = call(&context, "portrait_image", json!({"art_id": "srd-starter-cleric"})).await;
    assert_eq!(image["art_id"], json!("srd-starter-cleric"));
    let encoded = image["image"].as_str().unwrap().strip_prefix("data:image/webp;base64,").unwrap();
    assert_eq!(
        sylvia_base::b64::b64decode_validate(encoded).unwrap(),
        placeholder_webp("srd-starter-cleric")
    );
    std::fs::remove_file(portraits.join("srd-starter-bard.webp")).unwrap();
    for missing in ["srd-starter-bard", "nobody", "../catalogue"] {
        let image = call(&context, "portrait_image", json!({"art_id": missing})).await;
        assert_eq!(image["image"], Json::Null, "{missing}");
    }

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
