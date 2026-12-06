//! The GM context's content reads against Python (`tests/vectors/content_reads/
//! content_read_runs.json`, written by `generate_content_read_runs.py`): every
//! `ruleset_gm_operating_guide`, `catalog` (with and without `include_unexposed`),
//! `model_context_owner`, `campaign_knowledge_catalog` and `campaign_knowledge_catalog_for_plan`
//! read on four Python-made profiles must be Python's value, in Python's order, or Python's
//! refusal. Each catalog tool is compared by what the model and the player see of it, and by
//! whether its player-action checker and previewer exist.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::Path;
use sylvia_app::authority::content_reads;
use sylvia_base::Json;
use sylvia_base::JsonMap;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult};

fn base(name: &str) -> Vec<u8> {
    let relative = match name {
        "cast" => "stored_authority/cast.sqlite3.gz",
        "campaigns" => "campaigns/seed.sqlite3.gz",
        "session_pages" => "session_pages/seed.sqlite3.gz",
        // The snapshot generator's base: the cast base with a Riichi game in play.
        "riichi_started" => "../../../sylvia-app/tests/vectors/snapshots/riichi_started.sqlite3.gz",
        other => panic!("unknown base {other}"),
    };
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../sylvia-store/tests/vectors").join(relative);
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// #571's No Ruleset guide in place of Python's, where Python's read gave it: the 0.4.1 guide
/// (checked by its SHA-256, so nothing else is replaced) gains the party, notes,
/// out-of-character and opening paragraphs, and, since these profiles' No Ruleset campaigns have
/// no Player Character record, the one-time party capture. Every other outcome is Python's.
fn intended_guide(outcome: &Json) -> Json {
    const PYTHON_GUIDE_SHA256: &str = "222ec9f8e4eea1ba5755bd738417140006daded0860a1beea0bbd08edabaab39";
    match outcome["ok"].as_str() {
        Some(guide) if sylvia_base::hash::sha256_hex(guide.as_bytes()) == PYTHON_GUIDE_SHA256 => json!({
            "ok": format!(
                "{}{}",
                sylvia_app::ruleless_play::RULELESS_GM_GUIDE,
                sylvia_app::ruleless_play::PARTY_CAPTURE
            )
        }),
        _ => outcome.clone(),
    }
}

/// The generator's `tool_json`: a catalog tool as the model and the player see it.
fn tool_json(tool: &content_reads::CatalogTool) -> Json {
    let predicates: Vec<Json> = tool
        .model_behavior_state_predicates
        .iter()
        .map(|predicate| {
            json!({"namespace": predicate.namespace, "key": predicate.key, "equals": predicate.equals,
                   "negated": predicate.negated})
        })
        .collect();
    let controls = &tool.player_controls;
    let maps = |items: &[JsonMap]| Json::Array(items.iter().cloned().map(Json::Object).collect());
    let player_controls = json!({
        "confirmation": controls.confirmation,
        "response": controls.response,
        "preview": controls.preview.clone().map_or(Json::Null, Json::Object),
        "actor_parameter": controls.actor_parameter,
        "checks": maps(&controls.checks),
        "queries": maps(&controls.queries),
        "calculations": maps(&controls.calculations),
        "map_preview": controls.map_preview.clone().map_or(Json::Null, Json::Object),
        "available": controls.available,
        "preflight": controls.preflight,
        "preflight_path": controls.preflight_path.clone().map_or(Json::Null, Json::Object),
    });
    json!({
        "package_id": tool.package_id,
        "package_version": tool.package_version,
        "package_sha256": tool.package_sha256,
        "name": tool.name,
        "capability": tool.capability,
        "input_schema": tool.input_schema,
        "description": tool.description,
        "model_behavior": tool.model_behavior.as_str(),
        "model_behavior_state_predicates": predicates,
        "player_controls": player_controls,
        "decision_title": tool.decision_title,
        "permanently_refused": tool.permanently_refused,
        "checks_player_action": tool.check_player_action.is_some(),
        "previews_player_action": tool.preview_player_action.is_some(),
    })
}

fn outcome(read: StoreResult<Json>) -> Json {
    match read {
        Ok(value) => json!({ "ok": value }),
        Err(error) => {
            let coded = error.rejection().unwrap_or_else(|| panic!("an unexpected failure: {error}"));
            json!({"error": coded.error_type.unwrap_or("CommandRejected"), "code": coded.code, "message": coded.message})
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn content_reads_match_python() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/content_reads/content_read_runs.json");
    let record: Json = serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let runs = record["runs"].as_array().unwrap();
    assert_eq!(runs.len(), 154);
    let mut failures = Vec::new();
    let mut current: Option<(String, StoreHandle, sylvia_store::StoreThread)> = None;
    for (index, run) in runs.iter().enumerate() {
        let name = run["base"].as_str().unwrap();
        if current.as_ref().map(|(known, _, _)| known.as_str()) != Some(name) {
            if let Some((_, handle, thread)) = current.take() {
                drop(handle);
                tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
            }
            let folder = Path::new(env!("CARGO_TARGET_TMPDIR"))
                .join("sylvia-app")
                .join(format!("content-reads-{name}"));
            // A folder left by an earlier run must go, or its files would look like this run's.
            if let Err(error) = std::fs::remove_dir_all(&folder) {
                assert_eq!(
                    error.kind(),
                    std::io::ErrorKind::NotFound,
                    "cannot clear the old work folder {}: {error}",
                    folder.display()
                );
            }
            std::fs::create_dir_all(&folder).unwrap();
            let database = folder.join("authority.sqlite3");
            std::fs::write(&database, base(name)).unwrap();
            let (handle, thread) =
                StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
                    .unwrap();
            current = Some((name.to_owned(), handle, thread));
        }
        let handle = &current.as_ref().unwrap().1;
        let campaign = run["campaign_id"].as_str().unwrap_or_default();
        let got = match run["read"].as_str().unwrap() {
            "ruleset_gm_operating_guide" => outcome(
                content_reads::ruleset_gm_operating_guide(handle, campaign)
                    .await
                    .map(|guide| guide.map_or(Json::Null, Json::from)),
            ),
            "catalog" => outcome(
                content_reads::catalog(handle, campaign, run["include_unexposed"].as_bool().unwrap())
                    .await
                    .map(|tools| tools.iter().map(tool_json).collect()),
            ),
            "model_context_owner" => outcome(
                content_reads::model_context_owner(handle, campaign)
                    .await
                    .map(|owner| owner.map_or(Json::Null, Json::Object)),
            ),
            "campaign_knowledge_catalog" => outcome(
                content_reads::campaign_knowledge_catalog(handle, run["session_id"].as_str().unwrap())
                    .await
                    .map(Json::Object),
            ),
            _ => outcome(
                content_reads::campaign_knowledge_catalog_for_plan(
                    handle,
                    campaign,
                    run["plan"].as_object().unwrap(),
                )
                .await
                .map(Json::Object),
            ),
        };
        // As text: object equality ignores key order, and Python's order is part of the value.
        let (got_text, want_text) = (got.to_string(), intended_guide(&run["outcome"]).to_string());
        if got_text != want_text {
            failures.push(format!(
                "#{index} {name} {} {campaign} {}:\n  Rust   {got_text}\n  Python {want_text}",
                run["read"], run["case"]
            ));
        }
    }
    if let Some((_, handle, thread)) = current.take() {
        drop(handle);
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }
    assert!(
        failures.is_empty(),
        "{} of {} reads differ:\n{}",
        failures.len(),
        runs.len(),
        failures.join("\n")
    );
    // Riichi's catalogs are the ones Python fills: both campaigns with every tool listed, and its
    // DM campaigns with the admitted tools.
    let filled = runs
        .iter()
        .filter(|run| {
            run["read"] == "catalog" && run["outcome"]["ok"].as_array().is_some_and(|tools| !tools.is_empty())
        })
        .count();
    assert_eq!(filled, 6);
}
