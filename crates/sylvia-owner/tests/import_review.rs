//! "Bring your world into Sylvia" through the owner's commands, as a page would use them. Every text
//! here was written for this test.

use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_base::{Json, JsonMap};
use sylvia_owner::dispatch::{dispatch, DispatchContext, DispatchResult, Failure};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle};

const SECRET: &str = "an-ordinary-looking-secret";

async fn ask(context: &DispatchContext, method: &str, params: Json) -> DispatchResult {
    let params: JsonMap = params.as_object().unwrap().clone();
    let known = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    dispatch(context, known, &params).await
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    ask(context, method, params).await.unwrap_or_else(|error| panic!("{method} failed: {error:?}"))
}

/// Every file under `folder` that holds `text`.
fn holding(folder: &Path, text: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(holding(&path, text));
        } else if std::fs::read(&path)
            .is_ok_and(|bytes| bytes.windows(text.len()).any(|part| part == text.as_bytes()))
        {
            found.push(path);
        }
    }
    found
}

/// A page that sends every file it has still can't get the other app's keys or settings opened.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_that_sends_everything_brings_in_no_keys() {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("import-review-commands");
    let _ = std::fs::remove_dir_all(&folder);
    let (storage, uploads) = (folder.join("storage"), folder.join("uploads"));
    std::fs::create_dir_all(&storage).unwrap();
    std::fs::create_dir_all(&uploads).unwrap();
    let database = storage.join("authority.sqlite3");
    let (store, thread) = StoreHandle::spawn(move || {
        let mut store = AuthorityStore::open_for_application_owner(&database, None)?;
        store.prepare_new_campaign_storage()?;
        Ok(store)
    })
    .unwrap();
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&root)));
    let context = DispatchContext::new("owner-import".into(), storage.clone(), store.clone(), bundled);

    let bram_card = json!({"spec": "chara_card_v2", "data": {"name": "Old Bram", "description": "Mends nets.",
        "extensions": {"depth_prompt": {"prompt": "Bram never sings.", "depth": 4}}}});
    let marsh =
        json!({"name": "Saltmarsh", "entries": {"0": {"uid": 0, "content": "It rings at low tide."}}});
    let secrets = json!({"api_key_openai": [{"id": "one", "value": SECRET, "label": SECRET}]});
    let settings = json!({"name": SECRET, "description": SECRET, "entries": {"0": {"content": SECRET}}});
    let mut paths = Vec::new();
    for (name, content) in [
        ("bram.json", &bram_card),
        ("marsh.json", &marsh),
        ("secrets.json", &secrets),
        ("SETTINGS.JSON", &settings),
    ] {
        paths.push(uploads.join(name));
        std::fs::write(paths.last().unwrap(), content.to_string()).unwrap();
    }

    let mut chat =
        json!({"user_name": "Wren", "character_name": "Old Bram", "chat_metadata": {"vault": SECRET}})
            .to_string();
    let reply = json!({"name": "Old Bram", "is_user": false, "mes": "The net holds.", "extra": {"reasoning": SECRET}});
    chat.push_str(&format!("\n{reply}"));
    paths.push(uploads.join("Nets.jsonl"));
    std::fs::write(paths.last().unwrap(), chat).unwrap();

    let review = call(
        &context,
        "open_import_review",
        json!({"source_paths": paths, "folder": false, "read_now": true}),
    )
    .await;
    // An upload's files are gone as soon as it is answered.
    std::fs::remove_dir_all(&uploads).unwrap();
    assert_eq!(review["status"], "ready");
    let names: Vec<&Json> = review["items"].as_array().unwrap().iter().map(|item| &item["name"]).collect();
    assert_eq!(names, ["Old Bram", "Saltmarsh", "Nets"]);
    let unread: Vec<&Json> = review["unread"].as_array().unwrap().iter().map(|file| &file["file"]).collect();
    assert_eq!(unread, ["secrets.json", "SETTINGS.JSON"]);
    assert!(!review.to_string().contains(SECRET));
    assert_eq!(holding(&storage, SECRET), Vec::<PathBuf>::new());

    let id = &review["review_id"];
    let item = |index: usize| {
        let item = &review["items"][index];
        json!({"review_id": id, "source_sha256": item["source_sha256"], "name": "As I named it"})
    };
    // The player emptied his note.
    let mut bram = item(0);
    bram["character_note"] = "".into();
    let saved = call(&context, "save_import_review_item", bram).await;
    assert_eq!(saved["profile"]["name"], "As I named it");
    let saved = load_character_profile(&storage, saved["profile"]["id"].as_str().unwrap(), None).unwrap();
    assert_eq!(saved.profile["biography"]["description"], "Mends nets.");
    let saved = call(&context, "save_import_review_item", item(1)).await;
    assert_eq!(saved["lorebook"]["name"], "As I named it");
    let saved = call(&context, "save_import_review_item", item(2)).await["chat"].clone();
    let chat = json!({"artifact_id": saved["id"], "content_sha256": saved["content_sha256"], "from": 0});
    let page = call(&context, "read_imported_chat", chat.clone()).await;
    assert_eq!(
        page["messages"],
        json!([{"voice": "character", "name": "Old Bram", "text": "The net holds."}])
    );
    assert_eq!(holding(&storage, SECRET), Vec::<PathBuf>::new());

    // Closed, the review keeps nothing, and answers in words the player can act on.
    assert_eq!(call(&context, "close_import_review", json!({"review_id": id})).await["status"], "closed");
    let held = std::fs::read_dir(storage.join("import-reviews")).map_or(0, Iterator::count);
    assert_eq!(held, 0);
    for (method, params) in
        [("save_import_review_item", item(0)), ("read_import_review", json!({"review_id": id}))]
    {
        let error = ask(&context, method, params).await.unwrap_err();
        assert!(
            matches!(&error, Failure::Rejected(error) if error.code == "import_review_invalid"),
            "{method}: {error:?}"
        );
    }
    let listed = call(&context, "campaign_creation_catalog", json!({})).await;
    let ours = listed.as_array().unwrap().iter().filter(|item| item["name"] == "As I named it").count();
    assert_eq!(ours, 3);
    let id = saved["id"].as_str().unwrap();
    let asked = json!({"kind": "imported_chat", "artifact_id": id, "expected_content_sha256": saved["content_sha256"],
        "confirmation": format!("permanently delete {id}")});
    assert_eq!(call(&context, "delete_reusable_library_entry", asked).await["deleted"], true);
    ask(&context, "read_imported_chat", chat).await.unwrap_err();

    // A folder from a browser: its names first, then only what the review wants of it.
    let names = ["mine/secrets.json", "mine/bram.json", "mine/holiday.txt"];
    let listed = call(&context, "list_import_folder", json!({"names": names, "sizes": [9, 9, 9]})).await;
    assert_eq!(listed["wanted"], json!([[1]]));
    let copy = folder.join("bram.json");
    std::fs::write(&copy, bram_card.to_string()).unwrap();
    let sent = json!({"review_id": listed["review_id"], "source_paths": [copy], "files": [1]});
    let read = call(&context, "add_import_review_files", sent.clone()).await;
    assert_eq!((&read["status"], &read["items"][0]["name"]), (&json!("ready"), &json!("Old Bram")));
    assert_eq!(read["items"][0]["in_library"], true, "the same file was brought in above");
    ask(&context, "add_import_review_files", sent).await.unwrap_err();

    drop(context);
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let _ = std::fs::remove_dir_all(&folder);
}
