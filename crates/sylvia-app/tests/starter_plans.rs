//! A Plan that offers itself to a new player: the line's bounds, the catalogue row that carries it to
//! Home, and that the Game Master neither finds nor reads it.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::authority::knowledge::{read_campaign_reference, search_campaign_knowledge, KnowledgeSearch};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_plan_sources::validate_no_ruleset_campaign_plan;
use sylvia_app::reusable_plans::save_reusable_campaign_plan;
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::content::get_content_definition;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_store::{AuthorityStore, StoreHandle};

mod installed_base;
mod shipped;
use shipped::SHIPPED_0_4_1;

const PITCH: &str = "Row one quiet passenger across before the tide turns.";

fn crate_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn bundled(root: &Path) -> BundledPackages {
    BundledPackages::new(BundledSources::from_repository_root(root))
}

fn work_folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("starter-plans").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// A made-up No Ruleset Plan, with `starter` when given.
fn plan(starter: Option<Json>) -> (Json, String) {
    let folder = crate_root().join("tests/vectors/no_ruleset_saved_plan");
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    let mut payload: Json = serde_json::from_str(&read("harbour-lights.plan.json")).unwrap();
    if let Some(starter) = starter {
        payload["starter"] = starter;
    }
    (payload, read("harbour-lights.plan.md"))
}

#[test]
fn the_line_is_one_short_line_and_nothing_else() {
    let check = |starter: Json| {
        let (payload, markdown) = plan(Some(starter));
        validate_no_ruleset_campaign_plan(&payload, &markdown).map(|_| ())
    };
    check(json!({"pitch": PITCH})).unwrap();
    check(json!({"pitch": "é".repeat(160)})).unwrap();
    // Markup is only text to every page that shows it, so an author may type it.
    check(json!({"pitch": "<b>Bold</b> & \"quoted\""})).unwrap();
    for refused in [
        json!({"pitch": "x".repeat(161)}),
        json!({"pitch": ""}),
        json!({"pitch": " padded "}),
        json!({"pitch": "two\nlines"}),
        json!({"pitch": 3}),
        json!({}),
        json!({"pitch": PITCH, "level": 1}),
        json!(PITCH),
        json!(true),
        Json::Null,
    ] {
        assert!(check(refused.clone()).is_err(), "accepted {refused}");
    }
    let schema = get_content_definition("campaign_plan").unwrap();
    assert_eq!(schema["schema"]["properties"]["starter"]["properties"]["pitch"]["maxLength"], 160);
}

#[test]
fn only_a_marked_plan_carries_the_line_to_the_catalogue() {
    let bundled = bundled(&crate_root().join("../.."));
    let validate = |payload: &Json, text: &str| validate_no_ruleset_campaign_plan(payload, text);
    let row = |name: &str, starter: Option<Json>| {
        let (payload, markdown) = plan(starter);
        save_reusable_campaign_plan(
            &work_folder(name),
            &bundled,
            "save-it",
            &payload,
            &markdown,
            &validate,
            None,
            None,
            None,
        )
        .unwrap()
        .catalog_payload()
    };
    assert_eq!(row("marked", Some(json!({"pitch": PITCH})))["starter"], json!({"pitch": PITCH}));
    assert!(!row("plain", None).contains_key("starter"));
}

fn open(database: &Path) -> (StoreHandle, sylvia_store::handle::StoreThread) {
    let path = database.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap()
}

/// Every search and every path a Game Master can read of a campaign whose Plan has the line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_game_master_neither_finds_nor_reads_the_line() {
    let recorded = crate_root().join("tests/vectors/knowledge_read/srd_runs.json");
    let record: Json = serde_json::from_str(&std::fs::read_to_string(recorded).unwrap()).unwrap();

    let database = work_folder("knowledge").join("authority.sqlite3");
    installed_base::seed_copy(&database);
    let (handle, thread) = open(&database);
    let archive = bundled(&crate_root().join("../..").join(SHIPPED_0_4_1)).bundled_srd_archive().unwrap();
    installed_base::install(&handle, archive, record["install_id"].as_str().unwrap()).await;
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    installed_base::write_rows(&database, record["setup_tables"].as_object().unwrap());

    let (handle, thread) = open(&database);
    let campaign = record["campaign_id"].as_str().unwrap();
    // The recorded campaign's accepted Plan, with the line added. Opening the campaign checked its
    // records against each other, so the line goes in after that.
    let mut content: Json =
        serde_json::from_str(record["setup_tables"]["campaign_plans"][0][5].as_str().unwrap()).unwrap();
    content["campaign_plan"]["starter"] = json!({"pitch": PITCH});
    // The recorded Plan holds only what its own runs read; the list of adventures names these two.
    content["campaign_plan"]["title"] = json!("The Harbour Crossing");
    content["campaign_plan"]["structure"] = json!([]);
    let bytes = canonical_json_bytes(&content);
    let changed = rusqlite::Connection::open(&database)
        .unwrap()
        .execute(
            "UPDATE campaign_plans SET content_sha256 = ?, content_json = ? WHERE campaign_id = ?",
            (sha256_hex(&bytes), String::from_utf8(bytes).unwrap(), campaign),
        )
        .unwrap();
    assert_eq!(changed, 1);
    let source = json!("campaign_plan");
    for (path, part) in [
        ("structured", "bindings"),
        ("readable", "campaign_plan"),
        ("adventures", "structure"),
        ("adventures/1/structured", "bindings"),
        ("adventures/1/markdown", "campaign_plan"),
    ] {
        let read = read_campaign_reference(&handle, campaign, &source, &json!(path), None).await.unwrap();
        let read = Json::Object(read).to_string();
        assert!(read.contains(part), "the rest of {path} is still read: {read}");
        assert!(!read.contains("starter\\\"") && !read.contains(PITCH), "{path}: {read}");
    }
    for path in ["structured/starter", "structured/starter/pitch", "adventures/1/structured/starter"] {
        let read = read_campaign_reference(&handle, campaign, &source, &json!(path), None).await;
        assert!(read.is_err(), "{path} was read");
    }
    for query in [PITCH, "starter pitch"] {
        let request =
            KnowledgeSearch { query: json!(query), sources: None, limit: json!(8), offset: json!(0) };
        let found = search_campaign_knowledge(&handle, campaign, &request).await.unwrap();
        // The answer repeats the query, so only what it found is read.
        let found = found["matches"].to_string();
        assert!(!found.contains("structured/starter") && !found.contains("quiet passenger"), "{found}");
    }
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
