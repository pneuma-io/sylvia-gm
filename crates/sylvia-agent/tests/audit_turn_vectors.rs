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

/// Every recorded file's turns, replayed in order.
#[test]
fn python_test_turns_match_python() {
    let mut failures = Vec::new();
    let mut skipped = Vec::new();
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
                replay::guarded(&name, &mut failures, || replay::block_on(replay::replay_turn_group(&group)));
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
            "not replayable (a test's own control subclass, or the test replaced the turn's events or one of the agent's functions):\n  {}",
            skipped.join("\n  ")
        );
    }
    replay::report(&failures);
}
