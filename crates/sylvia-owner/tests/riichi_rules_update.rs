//! A Mahjong match in the middle of a hand takes a rules update: the Ruleset 0.4.1 and 0.4.2 shipped,
//! updated to the one this checkout's source builds, through the production session loop
//! (`run_scenario_with`, the owner's `scenario_owner`), then played on as the player does.

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use sylvia_agent::builder::ruleset_tests::{run_scenario, run_scenario_with};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_base::JsonMap;
use sylvia_owner::ruleset_test_worker::scenario_owner;

/// A scenario's dice are the process's, so the matches are played one after the other.
static ONE_AT_A_TIME: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The Mahjong Ruleset 0.4.1 and 0.4.2 shipped.
const SHIPPED_MAHJONG: &str =
    "tests/fixtures/shipped-0.4.1/rulesets/riichi-mahjong/riichi-mahjong-0.1.1.sylvia-gm-package";

/// This checkout's Mahjong source as the bundled update, built in `folder` as Builder builds a
/// Ruleset, with a version of its own when the source still has the shipped one. `lines` is what the
/// source says each version changes for the player, when it says anything.
fn mahjong_update(folder: &Path, lines: Option<&J>) -> BundledSources {
    let draft = folder.join("ruleset-draft");
    std::fs::create_dir_all(&draft).unwrap();
    let source = std::fs::read_to_string(repository().join("rulesets/riichi-mahjong/ruleset-source.yaml"));
    let mut source =
        source.unwrap().replace("\r\n", "\n").replacen("\nversion: 0.1.1\n", "\nversion: 0.1.2\n", 1);
    if let Some(lines) = lines {
        source.push_str(&format!("\nplayer_changes: {lines}\n"));
    }
    std::fs::write(draft.join("ruleset-source.yaml"), source).unwrap();
    let built = sylvia_app::package_materializer::materialize_ruleset_draft(folder).unwrap();
    let riichi_archive = folder.join("update.sylvia-gm-package");
    std::fs::write(&riichi_archive, built.archive).unwrap();
    BundledSources { riichi_archive, ..BundledSources::from_repository_root(&repository()) }
}

/// The player opens the updated campaign, resumes, and the hand that was dealt before the update is
/// played to its end: each of the player's moves is a click on the table, and the other seats make
/// theirs through the same action. Every seat discards its first tile and claims nothing, so the
/// hand ends with a result, whoever wins it.
fn finishes_the_hand(directory: &Path) {
    use sylvia_app::action_sequences::{PlayerActionAnswer, PlayerActionRequest};
    use sylvia_app::authority::actions::{execute_action, ActionExecution};
    use sylvia_app::authority::direct_actions::player_action;
    use sylvia_app::authority::{campaign_panels::campaign_panels, snapshots::snapshot, turns};
    use sylvia_domain::authority::{ActionCommand, WriterRole};
    use sylvia_store::{AuthorityStore, StoreHandle};

    const RULES: &str = "pneuma.riichi-mahjong";
    let database = directory.join("campaign.sqlite3");
    let (store, _thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let (id, session, owner) = ("scenario-campaign", "scenario-session", "scenario-owner");
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap().block_on(
        async {
            let lock = store.call(move |store| store.current_package_lock(id)).await.unwrap().package_lock;
            assert_eq!(lock.primary().unwrap().version(), "0.1.2", "the campaign took the update");
            store.call(move |store| store.resume_agent_session(session)).await.unwrap();
            let turn = turns::current_open_turn(&store, id).await.unwrap().expect("an open turn");
            let (mut clicks, mut others) = (0, 0);
            for play in 0..400 {
                let state = snapshot(&store, id).await.unwrap().state;
                let game = &state.state[&format!("{RULES}.state")];
                if game["phase"] == "hand_end" {
                    break;
                }
                let choices = game["choices"].as_array().unwrap();
                let named = |op: &str| choices.iter().find(|choice| choice["op"] == op);
                let choice = named("pass").or_else(|| named("discard")).or(choices.first()).expect("a move");
                if game["actor"] == "you.seat" {
                    let panels = J::Object(campaign_panels(&store, id, None).await.unwrap());
                    let surfaces = panels["surfaces"].as_array().unwrap();
                    let table = surfaces.iter().find(|item| item["id"] == "riichi-table").expect("the table");
                    assert!(
                        table.to_string().contains(choice["id"].as_str().unwrap()),
                        "the move is on the table"
                    );
                    let request = PlayerActionRequest {
                        campaign_id: id.into(),
                        source: json!({"kind": "panel", "surface_id": "riichi-table", "action_id": "play"}),
                        operation_id: format!("click-{play}"),
                        expected_revision: state.revision,
                        selection: json!({"piece": choice["id"]}),
                        session_id: Some(session.into()),
                        confirmation: None,
                        preview_only: false,
                    };
                    let answer = player_action(&store, owner, &request).await.unwrap();
                    assert!(matches!(answer, PlayerActionAnswer::Receipt(_)), "{answer:?}");
                    clicks += 1;
                } else {
                    let command = ActionCommand {
                        campaign_id: id.into(),
                        action_id: format!("seat-{play}"),
                        idempotency_key: format!("seat-{play}"),
                        owner_id: owner.into(),
                        writer: WriterRole::Dm,
                        expected_revision: state.revision,
                        turn_id: turn.clone(),
                        package_id: RULES.into(),
                        tool_name: "take_action".into(),
                        parameters: JsonMap::from_iter([("choice".to_owned(), choice["id"].clone())]),
                        initiating_session_id: Some(session.into()),
                    };
                    let done = execute_action(&store, owner, &command).await.unwrap();
                    assert!(matches!(done, ActionExecution::Receipt(_)), "the move asks nothing");
                    others += 1;
                }
            }
            let state = snapshot(&store, id).await.unwrap().state.state;
            let game = &state[&format!("{RULES}.state")];
            println!("{clicks} clicks, {others} other moves: {} {}", game["message"], game["result"]);
            assert_eq!(game["phase"], "hand_end");
            assert!(!game["result"].is_null() && clicks > 0 && others > 0);
            let seats = state[&format!("{RULES}.entities")].as_object().unwrap().values();
            let held: i64 = seats.map(|seat| seat["score"].as_i64().unwrap()).sum();
            assert_eq!(held + 1000 * game["sticks"].as_i64().unwrap(), 100_000);
        },
    );
}

/// A match with tiles dealt on the shipped rules takes the update, whose preview must also pass
/// `preview`, then plays `after`. The campaign's folder.
fn updates_mid_hand(name: &str, lines: Option<&J>, preview: Vec<J>, after: Vec<J>) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&folder);
    let (package, campaign) = (folder.join("package"), folder.join("campaign"));
    std::fs::create_dir_all(&package).unwrap();
    std::fs::create_dir_all(&campaign).unwrap();
    let archive = std::fs::read(repository().join(SHIPPED_MAHJONG)).unwrap();
    let update = Arc::new(BundledPackages::new(mahjong_update(&package, lines)));
    let mut scenario = json!({
        "id": "update-mahjong", "description": "A Mahjong hand is finished after the rules update.",
        "covers": [], "initial_state": [], "rolls": [],
        "participants": [{"id": "you", "kind": "player", "schema_id": "pneuma.riichi-mahjong.player.v1",
                          "data": {"name": "You", "control": "player"}}],
        "steps": [
            {"kind": "gm_turn", "message": "Deal us in, East only.",
             "replies": [
                 {"kind": "tool", "tool": "start_game",
                  "arguments": {"player": "you", "match_format": "east_only"}},
                 {"kind": "narration", "text": "The tiles are dealt."}],
             "expect": [{"subject": "tool_results", "path": [0, "result", "status"],
                         "equals": "action_committed"}]},
            {"kind": "rules_update", "expect": [
                {"subject": "receipt", "path": ["preview", "conflicts"], "equals": []},
                {"subject": "receipt", "path": ["preview", "compatible"], "equals": true},
                {"subject": "receipt", "path": ["adoption", "status"], "equals": "committed"},
                {"subject": "receipt", "path": ["state_kept"], "equals": true}]}
        ]
    });
    let steps = scenario["steps"].as_array_mut().unwrap();
    steps[1]["expect"].as_array_mut().unwrap().extend(preview);
    steps.extend(after);
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let result = runtime.block_on(run_scenario_with(
        &archive,
        scenario.as_object().unwrap(),
        &campaign,
        &scenario_owner,
        Some(&update),
    ));
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    assert_eq!(result["status"], "passed", "{}", serde_json::to_string_pretty(&result).unwrap());
    campaign
}

/// The update has no conflict and leaves the tiles and scores as they were, and the hand is played to
/// its end on the new rules.
#[test]
fn a_mahjong_match_takes_the_rules_update_mid_hand() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    finishes_the_hand(&updates_mid_hand("riichi-rules-update", None, Vec::new(), Vec::new()));
}

/// A Ruleset revised in its source, as the Builder revises one, says what its new version changes. The
/// player reads that before the update, without what the version they already have changed, and the
/// next turn's request to the model holds none of it.
#[test]
fn the_player_reads_what_changes_and_the_model_does_not() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (new, old) = ("You can see how many tiles are left.", "The table shows the round.");
    let entry = |version: &str, line: &str| json!({"version": version, "lines": [line]});
    let lines = json!([entry("0.1.2", new), entry("0.1.1", old)]);
    let told = json!({"subject": "receipt", "path": ["preview", "player_changes"],
                      "equals": [entry("0.1.2", new)]});
    let after = vec![
        json!({"kind": "resume", "expect": []}),
        json!({"kind": "gm_turn", "message": "How does the table look?",
               "replies": [{"kind": "narration", "text": "The wall stands ready.",
                            "expect_request": {"contains": ["How does the table look?"],
                                               "omits": [new, old]}}],
               "expect": []}),
    ];
    updates_mid_hand("riichi-player-changes", Some(&lines), vec![told], after);
}

/// A scenario's `resume` step after an ordinary turn closes the campaign and opens it again: the
/// tiles are where they were, and the next turn plays.
#[test]
fn a_scenario_closes_and_opens_a_campaign_between_turns() {
    let _turn = ONE_AT_A_TIME.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let campaign = Path::new(env!("CARGO_TARGET_TMPDIR")).join("riichi-reopened");
    let _ = std::fs::remove_dir_all(&campaign);
    std::fs::create_dir_all(&campaign).unwrap();
    let archive = std::fs::read(repository().join(SHIPPED_MAHJONG)).unwrap();
    let dealt =
        json!([{"subject": "state", "path": ["pneuma.riichi-mahjong.state", "phase"], "equals": "discard"}]);
    let scenario = json!({
        "id": "reopened", "description": "A match is closed and opened between two turns.",
        "covers": [], "initial_state": [], "rolls": [],
        "participants": [{"id": "you", "kind": "player", "schema_id": "pneuma.riichi-mahjong.player.v1",
                          "data": {"name": "You", "control": "player"}}],
        "steps": [
            {"kind": "gm_turn", "message": "Deal us in, East only.",
             "replies": [
                 {"kind": "tool", "tool": "start_game",
                  "arguments": {"player": "you", "match_format": "east_only"}},
                 {"kind": "narration", "text": "The tiles are dealt."}],
             "expect": dealt},
            {"kind": "resume", "expect": dealt},
            {"kind": "gm_turn", "message": "How does the table look?",
             "replies": [{"kind": "narration", "text": "The wall stands ready."}], "expect": dealt}
        ]
    });
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let played = run_scenario(&archive, scenario.as_object().unwrap(), &campaign, &scenario_owner);
    let result = runtime.block_on(played);
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    assert_eq!(result["status"], "passed", "{}", serde_json::to_string_pretty(&result).unwrap());
}
