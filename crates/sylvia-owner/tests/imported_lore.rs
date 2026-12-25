//! Imported lorebooks through the player's commands: kept in the library, chosen for a campaign with
//! a ruleset and for one without, and known only to the Game Master. The lore is written for this test.

use serde_json::json;
use std::path::PathBuf;
use std::sync::Arc;
use sylvia_agent::owner_port::OpeningReads;
use sylvia_app::authority::guided::{
    campaign_construction_basis, create_guided_campaign_draft, finalize_campaign_construction,
    FinalizeConstruction,
};
use sylvia_app::authority::knowledge::{read_campaign_reference, search_campaign_knowledge, KnowledgeSearch};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_app::lorebook::is_imported_lore;
use sylvia_app::lorebook_library::started_with_lore;
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_owner::owner_reads::OwnerReads;
use sylvia_owner::preinstall::preinstall_bundled;
use sylvia_store::{AuthorityStore, StoreHandle};

/// In every lore text, and in nothing else a campaign holds.
const LORE: &str = "Quillmere";

async fn try_call(context: &DispatchContext, method: &str, params: Json) -> Result<Json, String> {
    let params: JsonMap = params.as_object().unwrap().clone();
    let known = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, known, &params).await.map_err(|error| format!("{error:?}"))
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    try_call(context, method, params).await.unwrap_or_else(|error| panic!("{method} failed: {error}"))
}

/// Bring a file in as the player does: preview it, then save it.
async fn import(context: &DispatchContext, file: &str, content: Json, name: Option<&str>) -> Json {
    let path = context.storage_root.join(file);
    std::fs::write(&path, content.to_string()).unwrap();
    let before = std::fs::read(&path).unwrap();
    let preview = call(context, "preview_character_card_file", json!({"source_path": path})).await;
    let mut chosen = json!({"source_sha256": preview["source_sha256"]});
    if let Some(name) = name {
        assert_eq!(preview["kind"], "lorebook", "{preview}");
        chosen["lorebook_name"] = name.into();
    }
    let saved = call(context, "confirm_character_card_import", chosen).await;
    assert_eq!(std::fs::read(&path).unwrap(), before, "the player's file is not changed");
    saved[if name.is_some() { "lorebook" } else { "profile" }].clone()
}

struct Start {
    tag: &'static str,
    answers: Vec<(&'static str, Json)>,
    choices: Json,
    lorebooks: Json,
}

/// A campaign started with these choices, or why it could not start.
async fn start(context: &DispatchContext, start: Start) -> Result<String, String> {
    let Start { tag, answers, choices, lorebooks } = start;
    let draft = create_guided_campaign_draft(
        &context.store,
        &format!("{tag}-draft"),
        tag,
        &format!("session-{tag}"),
        "standin",
        "standin/standin-narrator",
    )
    .await
    .unwrap();
    let with = |more: Json| {
        let mut params =
            json!({"campaign_id": draft.campaign_id, "builder_session_id": draft.builder_session_id});
        params.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        params
    };
    let rest = [
        ("boundaries_preferences", json!({"boundaries": "", "preferences": ""})),
        ("specific_requests", json!({"no_additional_requests": true, "requests": ""})),
    ];
    for (revision, (step, answer)) in answers.into_iter().chain(rest).enumerate() {
        let answer = json!({"operation_id": format!("{tag}-{step}"), "expected_construction_revision": revision,
            "current_step": step, "visible_answer": "As chosen", "answer": answer});
        call(context, "advance_guided_campaign_draft", with(answer)).await;
    }
    let mut chosen = with(choices);
    chosen["operation_id"] = format!("{tag}-start").into();
    chosen["display_name"] = tag.into();
    chosen["lorebooks"] = lorebooks;
    try_call(context, "start_guided_campaign", chosen).await?;

    // The handoff itself: the command around it also needs a connected model.
    let basis = campaign_construction_basis(&context.store, &draft.campaign_id).await.unwrap();
    let lore = started_with_lore(&context.storage_root, &basis.canonical_input).unwrap();
    let folder = context.storage_root.join("campaigns").join(&draft.campaign_id);
    let plan = std::fs::read_to_string(folder.join("campaign-plan.md")).unwrap();
    let structured: Option<JsonMap> = std::fs::read_to_string(folder.join("campaign-plan.json"))
        .ok()
        .map(|text| serde_json::from_str(&text).unwrap());
    finalize_campaign_construction(
        &context.store,
        &FinalizeConstruction {
            campaign_id: &draft.campaign_id,
            dm_provider_id: "standin",
            dm_model_id: "standin/standin-narrator",
            plan_artifact_text: &plan,
            structured_plan: structured.as_ref(),
            world: None,
            lore: &lore,
        },
    )
    .await
    .unwrap();
    Ok(draft.campaign_id)
}

/// The lore the Game Master's side of the campaign holds, in order.
async fn lore_of(context: &DispatchContext, campaign_id: &str) -> CodedResult<Vec<JsonMap>> {
    let reads = OwnerReads::for_owner(context.store.clone(), "owner-lore");
    let (snapshot, _) = reads.model_context_snapshot(campaign_id).await?;
    let mut lore = snapshot.continuity.facts.clone();
    lore.retain(is_imported_lore);
    lore.sort_by_key(|record| record["title"].to_string());
    Ok(lore)
}

/// Her saved card as the Game Master looks it up, and the records a search for her lore names.
async fn looked_up(context: &DispatchContext, campaign_id: &str) -> (String, Vec<Json>) {
    let (source, path) = (json!("campaign_state"), json!("pc-wren/card"));
    let card = read_campaign_reference(&context.store, campaign_id, &source, &path, None).await.unwrap();
    let search = KnowledgeSearch {
        // Only a keyword of hers: neither the title nor the text has it.
        query: json!("Mirelle"),
        sources: Some(json!(["campaign_state"])),
        limit: json!(8),
        offset: json!(0),
    };
    let found = search_campaign_knowledge(&context.store, campaign_id, &search).await.unwrap();
    (
        card["content"].as_str().unwrap().to_owned(),
        found["matches"].as_array().unwrap().iter().map(|found| found["label"].clone()).collect(),
    )
}

/// Nothing the player's screens read holds the lore.
async fn the_player_is_not_told(context: &DispatchContext, campaign_id: &str) {
    let campaign = json!({"campaign_id": campaign_id});
    let page = json!({"campaign_id": campaign_id, "after_sequence": 0, "load_id": null});
    for (method, params) in [("display_snapshot", campaign), ("player_projection_page", page)] {
        let shown = call(context, method, params).await.to_string();
        assert!(!shown.contains(LORE), "{method} shows the lore: {shown}");
    }
}

fn lorebook() -> Json {
    let entry = |title: &str, text: &str, more: Json| {
        let mut entry = json!({"key": ["ferry"], "comment": title, "content": text});
        entry.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        entry
    };
    json!({"entries": {
        "0": entry("A debt", "{{user}} owes the Quillmere ferry a crossing.", json!({"constant": true})),
        "1": entry("B tide", "Quillmere's ferry waits for slack water.", json!({})),
        "2": entry("C rumour", "Quillmere has a fourth ferry.", json!({"disable": true})),
    }})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chosen_lorebooks_start_either_kind_of_campaign_as_the_game_masters_own() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("imported-lore");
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
    let context =
        DispatchContext::new("owner-lore".into(), folder.clone(), store.clone(), Arc::clone(&bundled));

    let ferry = import(&context, "ferry.json", lorebook(), Some("Quillmere Ferry")).await;
    let wren = json!({"spec": "chara_card_v2", "data": {"name": "Wren", "description": "A courier.",
        "extensions": {"world": "Quillmere Ferry"},
        "character_book": {"entries": [{"keys": ["Mirelle", "harbourmaster"], "name": "D licence",
            "enabled": true, "use_regex": true, "content": "{{char}}'s Quillmere licence ran out.",
            "insertion_order": 1}]}}});
    let wren = import(&context, "wren.json", wren, None).await;

    // A character's note the player emptied before saving is left out, and the character still saved.
    let tamsin = json!({"spec": "chara_card_v2", "data": {"name": "Tamsin", "description": "Keeps the ferry.",
        "extensions": {"depth_prompt": {"prompt": "Tamsin never sings.", "depth": 4}}}});
    let path = folder.join("tamsin.json");
    std::fs::write(&path, tamsin.to_string()).unwrap();
    let preview = call(&context, "preview_character_card_file", json!({"source_path": path})).await;
    assert_eq!(preview["character_note"], "Tamsin never sings.");
    let emptied = json!({"source_sha256": preview["source_sha256"], "character_note": ""});
    let saved = call(&context, "confirm_character_card_import", emptied).await;
    let saved = load_character_profile(&folder, saved["profile"]["id"].as_str().unwrap(), None).unwrap();
    assert_eq!(saved.profile["biography"]["description"], "Keeps the ferry.");

    // The library lists the lorebook, and the character with what the page needs to offer hers.
    let listed = call(&context, "campaign_creation_catalog", json!({"include_participants": false})).await;
    let item = |id: &Json| listed.as_array().unwrap().iter().find(|item| &item["id"] == id).cloned().unwrap();
    let (book, card) = (item(&ferry["id"]), item(&wren["id"]));
    assert_eq!((&book["kind"], &book["name"]), (&json!("lorebook"), &json!("Quillmere Ferry")));
    assert_eq!(
        (&book["entry_count"], &book["always_on_count"], &book["off_count"]),
        (&json!(3), &json!(1), &json!(1))
    );
    assert_eq!(
        (&card["lorebook_entry_count"], &card["linked_lorebook"]),
        (&json!(1), &json!("Quillmere Ferry"))
    );
    let opened = json!({"artifact_id": ferry["id"], "content_sha256": book["content_sha256"]});
    assert_eq!(call(&context, "saved_lorebook", opened).await["entries"].as_array().unwrap().len(), 3);

    let from_library = json!({"lorebook_id": ferry["id"], "content_sha256": book["content_sha256"]});
    let her_own = json!({"character_id": wren["id"], "content_sha256": card["content_sha256"]});

    let no_ruleset = |tag, lorebooks| Start {
        tag,
        answers: vec![("ruleset", json!({"candidate_id": null})), ("name", json!({"display_name": tag}))],
        choices: json!({"candidate_id": null, "setting_id": null, "plan_id": null,
            "player_character_id": wren["id"], "companion_ids": [], "premise": "A courier waits for a boat."}),
        lorebooks,
    };
    let ruleset = Start {
        tag: "Rift",
        answers: vec![
            ("ruleset", json!({"candidate_id": "sylvia.srd-lite.bg3"})),
            ("setting", json!({"setting_id": "pneuma.severed-lands"})),
            ("plan", json!({"plan_id": "the-rift-awakening"})),
            ("name", json!({"display_name": "Rift"})),
            ("participants", json!({"archetype_id": "open-adventurer", "companion_ids": []})),
        ],
        choices: json!({"candidate_id": "sylvia.srd-lite.bg3", "setting_id": "pneuma.severed-lands",
            "plan_id": "the-rift-awakening", "player_character_id": "open-adventurer", "companion_ids": []}),
        lorebooks: json!([from_library]),
    };

    // A lorebook that isn't there stops the start, before a campaign begins without it.
    let gone = json!([{"lorebook_id": ferry["id"], "content_sha256": "0".repeat(64)}]);
    let refused = start(&context, no_ruleset("Gone", gone)).await.unwrap_err();
    assert!(refused.contains("lorebook"), "{refused}");

    let quay = start(&context, no_ruleset("Quay", json!([from_library, her_own]))).await.unwrap();
    let lore = lore_of(&context, &quay).await.unwrap();
    let texts: Vec<&str> = lore.iter().map(|record| record["text"].as_str().unwrap()).collect();
    assert_eq!(
        texts,
        [
            "Wren owes the Quillmere ferry a crossing.",
            "Quillmere's ferry waits for slack water.",
            "Wren's Quillmere licence ran out.",
        ]
    );
    // SillyTavern marks every entry of a card as a pattern. Her keywords are words, and they stay.
    assert_eq!(lore[2]["keywords"], json!(["Mirelle", "harbourmaster"]));
    the_player_is_not_told(&context, &quay).await;
    // Her own is there once, as a record, and not in her saved card too.
    let (card, found) = looked_up(&context, &quay).await;
    assert!(card.contains("A courier.") && !card.contains(LORE), "{card}");
    assert_eq!(found, ["D licence"]);

    let rift = start(&context, ruleset).await.unwrap();
    let lore = lore_of(&context, &rift).await.unwrap();
    assert_eq!(lore.len(), 2);
    let debt = lore[0]["text"].as_str().unwrap();
    assert!(debt.ends_with("owes the Quillmere ferry a crossing.") && !debt.contains("{{"), "{debt}");
    for record in &lore {
        assert_eq!((&record["visibility"], &record["known_by"]), (&json!("gm_private"), &json!([])));
    }
    the_player_is_not_told(&context, &rift).await;

    // Offered and left unticked: the Game Master has it nowhere.
    let unticked = start(&context, no_ruleset("Unticked", json!([]))).await.unwrap();
    assert!(lore_of(&context, &unticked).await.unwrap().is_empty());
    let (card, found) = looked_up(&context, &unticked).await;
    assert!(card.contains("A courier.") && !card.contains(LORE), "{card}");
    assert!(found.is_empty(), "{found:?}");

    // A campaign started before there was a choice: it has no lore records, and keeps the look-up.
    let older = start(&context, no_ruleset("Older", Json::Null)).await.unwrap();
    assert!(lore_of(&context, &older).await.unwrap().is_empty());
    let (card, _) = looked_up(&context, &older).await;
    assert!(card.contains("Quillmere licence ran out."), "{card}");

    // Deleting it from the library leaves the campaigns that already use it as they are.
    let id = ferry["id"].as_str().unwrap();
    let delete = json!({"kind": "lorebook", "artifact_id": id, "expected_content_sha256": book["content_sha256"],
        "confirmation": format!("permanently delete {id}")});
    assert_eq!(call(&context, "delete_reusable_library_entry", delete).await["deleted"], true);
    assert_eq!(lore_of(&context, &quay).await.unwrap().len(), 3);

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
