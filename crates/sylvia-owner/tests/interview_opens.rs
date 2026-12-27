//! A new campaign from its first Interview question to its first scene, read as the page reads it after
//! every answer. Until it starts, a campaign has no rules saved with it, and a No Ruleset campaign never
//! has any to look up. Each read must answer all the same: the page can't start a campaign whose chat
//! doesn't load.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_app::authority::guided::{
    create_guided_campaign_draft, finalize_campaign_construction, FinalizeConstruction,
};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle};

const PROVIDER: &str = "standin";
const MODEL: &str = "standin/standin-narrator";

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    let known = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, known, params.as_object().unwrap())
        .await
        .unwrap_or_else(|error| panic!("{method} {params} failed: {error:?}"))
}

/// What the page asks when it opens a chat, whichever chat it is. Nobody has a level to take yet.
async fn opens(context: &DispatchContext, campaign_id: &str, session_id: &str) {
    let history = call(context, "session_history_page", json!({"session_id": session_id})).await;
    assert_eq!(history["level_up_offers"], json!([]), "{campaign_id}");
    call(context, "display_snapshot", json!({"campaign_id": campaign_id})).await;
}

/// Answers the Interview's questions, starts the campaign and opens its first Game Master chat.
async fn from_interview_to_play(
    context: &DispatchContext,
    name: &str,
    answers: Vec<(&str, Json)>,
    choices: Json,
) {
    let session = format!("session-{name}");
    let operation = format!("{name}-draft");
    let draft = create_guided_campaign_draft(&context.store, &operation, name, &session, PROVIDER, MODEL)
        .await
        .unwrap();
    let (campaign, builder) = (draft.campaign_id.as_str(), draft.builder_session_id.as_str());
    opens(context, campaign, builder).await;
    let with = |more: Json| {
        let mut params = json!({"campaign_id": campaign, "builder_session_id": builder});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    let rest = [
        ("boundaries_preferences", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", json!({"no_additional_requests": true, "requests": ""})),
    ];
    for (revision, (step, answer)) in answers.into_iter().chain(rest).enumerate() {
        let answer = json!({"operation_id": format!("{name}-{step}"), "current_step": step,
            "expected_construction_revision": revision, "visible_answer": "As chosen", "answer": answer});
        call(context, "advance_guided_campaign_draft", with(answer)).await;
        opens(context, campaign, builder).await;
    }
    let mut start = with(choices);
    start["operation_id"] = format!("{name}-start").into();
    start["display_name"] = name.into();
    call(context, "start_guided_campaign", start).await;
    opens(context, campaign, builder).await;

    // The handoff itself: the command around it also needs a connected model.
    let folder = context.storage_root.join("campaigns").join(campaign);
    let plan = std::fs::read_to_string(folder.join("campaign-plan.md")).unwrap();
    let structured: Option<JsonMap> = std::fs::read_to_string(folder.join("campaign-plan.json"))
        .ok()
        .map(|text| serde_json::from_str(&text).unwrap());
    let finalize = FinalizeConstruction {
        campaign_id: campaign,
        dm_provider_id: PROVIDER,
        dm_model_id: MODEL,
        plan_artifact_text: &plan,
        structured_plan: structured.as_ref(),
        world: None,
        lore: &[],
    };
    let (_, _, handoff) = finalize_campaign_construction(&context.store, &finalize).await.unwrap();
    opens(context, campaign, &handoff.fields().dm_session_id).await;
    // A Game Master's chat has panels beside it, with their buttons.
    call(context, "campaign_panels", json!({"campaign_id": campaign})).await;
    call(context, "player_options", json!({"campaign_id": campaign})).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_campaign_opens_at_every_step_with_a_ruleset_and_without() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("interview-opens");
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
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let installing = Arc::clone(&bundled);
    store.call(move |store| preinstall_bundled(store, &installing)).await.unwrap();
    let context = DispatchContext::new("owner-interview".into(), folder.clone(), store.clone(), bundled);

    let quay = vec![
        ("ruleset", json!({"candidate_id": null, "setup": "structured"})),
        ("plan", json!({"plan_id": null, "plan_mode": "open_story"})),
        ("name", json!({"display_name": "Quay"})),
        (
            "participants",
            json!({"player_character_id": null, "companion_ids": [],
                "player_character": {"name": "Mara", "description": "She waits for a boat."}}),
        ),
    ];
    let nobody = json!({"candidate_id": null, "setting_id": null, "plan_id": null,
        "player_character_id": null, "companion_ids": [], "premise": "A courier waits for a boat."});
    from_interview_to_play(&context, "Quay", quay, nobody).await;

    let rift = vec![
        ("ruleset", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
        ("setting", json!({"setting_id": "pneuma.severed-lands"})),
        ("plan", json!({"plan_id": "the-rift-awakening"})),
        ("name", json!({"display_name": "Rift"})),
        ("participants", json!({"archetype_id": "open-adventurer", "companion_ids": []})),
    ];
    let adventurer = json!({"candidate_id": "sylvia.srd-lite.bg3", "setting_id": "pneuma.severed-lands",
        "plan_id": "the-rift-awakening", "player_character_id": "open-adventurer", "companion_ids": []});
    from_interview_to_play(&context, "Rift", rift, adventurer).await;

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
