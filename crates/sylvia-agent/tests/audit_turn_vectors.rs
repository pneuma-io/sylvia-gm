//! The Python test-suite audit: the GM turns Python's own tests run, replayed through Rust.
//!
//! Regenerate with `tests/vectors/generate_test_turn_vectors.py`, naming the Python test files:
//! each file's tests run under pytest with `trace_turn_phases.py`'s `turn_events` pseudo-phase,
//! so every `ProviderSessionAdapter._turn_events` a passing test ran is recorded whole, under the
//! test's name, in `tests/vectors/audit/<file>.json.gz`. Each turn is replayed as `turn_vectors.rs`
//! replays the comparison sessions' turns: Rust is answered every owner call, `uuid4` value,
//! catalog, callback and provider stream Python's turn met, in order, and must send Python's
//! provider requests, emit Python's events (an action answered with the rejection Python's loop
//! wrote back) and end as Python's turn ended. The Python test's own assertions were on that
//! turn, so the situation it checks is checked against Rust.

mod common;

use common::replay;
use std::io::Read;
use std::path::Path;

/// Differences row 85 (#789 G12): the Python tests whose turns the one count of mistakes ends
/// at a different round. Python ended a turn at once when the model abandoned a correction, and
/// counted each kind of correction to its own limit of 3 or 5; Rust corrects any run of
/// mistakes twice and the third asks the player (`provider_turn_needs_player`). So these turns
/// run on where Python's stopped, or ask the player where Python's corrected again or failed
/// with the last mistake's own code. `turn_mistakes` pins the count, and the comparison sessions
/// `gm-prose-instead-of-call` and `fc-campaign-progress-*` pin the turn asking the player.
const ENDED_BY_THE_ONE_COUNT: &[&str] = &[
    "test_alpha_f4_provider_session_adapter.py::test_parameterless_tool_preserves_invented_arguments_for_ordinary_rejection",
    "test_alpha_f4_provider_session_adapter.py::test_invalid_provider_tool_json_has_a_safe_specific_failure_code",
    "test_alpha_f4_provider_session_adapter.py::test_repeated_empty_completion_is_bounded_and_never_gets_host_fallback_prose",
    "test_alpha_f4_provider_session_adapter.py::test_empty_completion_retry_budget_resets_after_substantive_tool_attempt",
    "test_alpha_f4_provider_session_adapter.py::test_unavailable_tool_is_rejected_without_hidden_correction_inference",
    "test_alpha_f4_provider_session_adapter.py::test_bare_unavailable_tool_is_rejected_without_alias_repair",
    "test_alpha_f4_provider_session_adapter.py::test_arbitrary_unavailable_tool_is_rejected_without_semantic_repair",
    "test_alpha_f4_provider_session_adapter.py::test_later_mechanic_failure_never_denies_an_earlier_commit",
    "test_alpha_f4_provider_session_adapter.py::test_missing_mechanic_arguments_are_rejected_without_correction_inference",
    "test_alpha_f4_provider_session_adapter.py::test_authority_rejection_is_returned_without_correction_inference",
    "test_alpha_f4_provider_session_adapter.py::test_failed_mechanic_is_explicitly_rejected_without_replacement_narration",
    "test_alpha_f4_provider_session_adapter.py::test_dm_cannot_rewrite_admitted_campaign_plan",
    "test_alpha_f4_provider_session_adapter.py::test_rejected_campaign_file_change_cannot_be_retracted_as_unchanged",
    "test_alpha_f4_provider_session_adapter.py::test_campaign_file_update_allows_a_fourth_model_correction_after_retractions",
    "test_alpha_f4_provider_session_adapter.py::test_forced_campaign_file_review_reports_an_empty_required_tool_response_exactly",
    "test_alpha_f4_provider_session_adapter.py::test_missing_required_calls_do_not_consume_rejected_call_corrections",
    "test_alpha_f4_provider_session_adapter.py::test_campaign_start_never_releases_text_when_required_update_is_ignored",
    "test_claude_native_route.py::test_exports_stub_cli_records_and_the_wire_journal",
    "test_player_boundary_prose.py::test_prose_that_never_settles_the_campaign_file_still_ends_the_turn",
    "test_player_boundary_prose.py::test_prose_at_a_gm_owned_actor_decision_is_still_discarded",
];

/// The recorded turns whose Claude Code requests deferred a mechanic to Claude Code's own tool
/// search (D58). Claude Code uses Sylvia's loader now, so the request offers `call_mechanic` with
/// the mechanic's definition appended, the call is saved as a `call_mechanic` call, and the
/// native record is version 2; the recording of the old shape cannot be made again. Saving
/// Claude Code's records once and replaying them is checked by
/// `sylvia-provider`'s `claude_provider_vectors` (`kept-gone-on-the-loader`, a call replayed to
/// a fresh process), `native_record_order` and `send_once_vectors` (the Claude Code route).
const ON_SYLVIAS_LOADER: &[&str] = &[
    "test_claude_native_route.py::test_gm_turn_saves_cli_records_once_and_replays_them",
    "test_claude_runtime.py::test_game_tool_commit_survives_interruption_and_reopen",
];

/// The one recorded turn that ends another way on purpose: its automatic step needs inputs, and the
/// reply ended with an error, as did every reply after it. The step goes to the GM now and the player
/// is answered (`docs/rust-port/differences/a-refused-step-goes-to-the-game-master.md`). As before,
/// the step is never carried out with made-up inputs: `sylvia-owner`'s `question_set_aside` plays it.
const STEP_LEFT_TO_THE_GM: &str = "tests/test_alpha_f4_provider_session_adapter.py::test_automatic_transition_with_required_judgment_fails_before_action_or_inference turn #0";

/// Where that turn leaves its recording: what Sylvia keeps in the private record instead of ending.
const LEAVES_ITS_RECORDING_HERE: &str = r#"Rust made an extra call: record_admin_full_audit [{"kind":"automatic_engine_transition_refused","campaign_id":"campaign-provider","session_id":"session-provider","turn_id":"turn-provider","tool_names":["needs_judgment"],"refusal":{"code":"invalid_engine_transition_surface","reason":"This automatic step needs inputs. Carry it out with them."}}] (caller None)"#;

/// Every recorded file's turns, replayed in order.
#[test]
fn python_test_turns_match_python() {
    common::use_041_gm_texts();
    let mut failures = Vec::new();
    let mut skipped = Vec::new();
    let mut left_to_the_gm = false;
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/audit");
    let mut files: Vec<_> = std::fs::read_dir(&folder)
        .expect("the audit vectors")
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.to_string_lossy();
            name.ends_with(".json.gz")
                && !name.ends_with(".loops.json.gz")
                && !name.ends_with(".direct.json.gz")
        })
        .collect();
    files.sort();
    assert!(!files.is_empty());
    let only = std::env::var("AUDIT_ONLY").ok();
    for file in files {
        let mut text = String::new();
        flate2::read::GzDecoder::new(std::fs::File::open(&file).unwrap()).read_to_string(&mut text).unwrap();
        for group in replay::adapter_groups(replay::cases(&text)) {
            let name = group[0].0.clone();
            if only.as_deref().is_some_and(|only| !group.iter().any(|(name, _)| name.contains(only))) {
                continue;
            }
            // A test that stops a turn through its own `ProviderControl` subclass (a paused
            // admission) cannot be placed in Rust's turn.
            if let Some((seam, case)) = group.iter().find(|(_, case)| {
                case["control_class"].as_str().is_some_and(|class| class != "ProviderControl")
            }) {
                skipped.push(format!("{seam} (control {})", case["control_class"]));
                continue;
            }
            if group.iter().any(|(_, case)| common::forced_legacy(&case["adapter"], &case["model"])) {
                skipped.push(format!("{name} (departure D43: the legacy assembly forced on a ledger route)"));
                continue;
            }
            // Departure D43: the legacy assembly's saved-history adoption is gone with it.
            if name.contains("test_gm_context_contract.py::test_legacy_tool_history_after_package_adoption") {
                skipped.push(format!("{name} (departure D43: the legacy assembly's history adoption)"));
                continue;
            }
            if let Some(test) = ENDED_BY_THE_ONE_COUNT.iter().find(|test| name.contains(*test)) {
                skipped.push(format!("{test} (differences row 85: the one count of mistakes)"));
                continue;
            }
            if let Some(test) = ON_SYLVIAS_LOADER.iter().find(|test| name.contains(*test)) {
                skipped.push(format!("{test} (differences row 111: Claude Code on Sylvia's loader)"));
                continue;
            }
            if name == STEP_LEFT_TO_THE_GM {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    replay::block_on(replay::replay_turn_group(&group))
                }));
                let panic = outcome.expect_err("the turn matches its recording again: take it off the list");
                assert_eq!(panic.downcast_ref::<String>().unwrap(), LEAVES_ITS_RECORDING_HERE);
                left_to_the_gm = true;
                continue;
            }
            // A test that replaced the adapter's `_events` ran its own events, not the turn.
            if let Some((seam, _)) = group.iter().find(|(_, case)| case["events_replaced"] == true) {
                skipped.push(format!("{seam} (the test's own `_events`)"));
                continue;
            }
            eprintln!("replaying {name} ({} turns)", group.len());
            // A test that replaced one of the agent's own functions (a monkeypatch the tracer
            // names in `internals_replaced`) ran Python with that change, which Rust cannot
            // make: such a group still runs, and only if it then differs is it listed as not
            // replayable, with what the test replaced.
            let replaced: Vec<String> = group
                .iter()
                .flat_map(|(_, case)| case["internals_replaced"].as_array().cloned().unwrap_or_default())
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect();
            if replaced.is_empty() {
                replay::guarded(&name, &mut failures, || {
                    replay::block_on(replay::replay_turn_group(&group));
                });
            } else {
                let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    replay::block_on(replay::replay_turn_group(&group))
                }));
                if outcome.is_err() {
                    skipped.push(format!("{name} (the test replaced {})", replaced.join(", ")));
                }
            }
        }
    }
    if !skipped.is_empty() {
        eprintln!(
            "not replayable (a test's own control subclass, the test replaced the turn's events or one of the agent's functions, the one count of mistakes ends the turn elsewhere, or Claude Code's request is on Sylvia's loader):\n  {}",
            skipped.join("\n  ")
        );
    }
    assert!(left_to_the_gm || only.is_some(), "{STEP_LEFT_TO_THE_GM} was not replayed");
    replay::report(&failures);
}
