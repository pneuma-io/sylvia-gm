//! Lane 1's `run_scenario` (`sylvia_agent::builder::ruleset_tests`) end to end, through the
//! worker's own owner factory (`ruleset_test_worker::scenario_owner`), against Python's
//! `agent/_ruleset_test_runner.py` `run_scenario` on the same archives and scenarios
//! (`sylvia-agent/tests/vectors/ruleset_test_vectors.json`, `run_scenario`, written by
//! `generate_ruleset_test_vectors.py`): each scenario's whole result, its steps, failures and
//! coverage, compared exactly.
//!
//! The scenarios play real campaign turns through the production session loop with scripted
//! replies and dice (lane 2's `install_roll_source`), so they run one at a time, as the worker
//! does. Each takes a second or two; one with no result after 120 s fails by name.

use std::path::PathBuf;
use sylvia_agent::builder::ruleset_tests::run_scenario;
use sylvia_base::testing::assert_same_json;
use sylvia_base::{Json, JsonMap};
use sylvia_owner::ruleset_test_worker::scenario_owner;

fn vectors() -> Json {
    serde_json::from_str(include_str!("../../sylvia-agent/tests/vectors/ruleset_test_vectors.json"))
        .expect("the recorded vectors")
}

/// A scratch folder, removed afterwards; a stale one is cleared loudly first.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path =
            std::env::temp_dir().join(format!("sylvia-ruleset-scenario-{name}-{}", std::process::id()));
        if path.exists() {
            std::fs::remove_dir_all(&path)
                .unwrap_or_else(|error| panic!("could not clear {}: {error}", path.display()));
        }
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The scenarios on the worker's kind of runtime. A scenario with no result after 120 s (a store
/// handle that outlives it keeps its store thread from joining) fails by name: the runtime is
/// shut down without waiting for the abandoned join, so the test ends instead of hanging.
#[test]
fn run_scenario_answers_as_python() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("a runtime");
    let stuck = runtime.block_on(async {
        let record = vectors();
        let archives = record["archives"].as_object().unwrap();
        let cases = record["run_scenario"].as_array().unwrap();
        assert_eq!(cases.len(), 25);
        for case in cases {
            let name = case["name"].as_str().unwrap();
            let archive = archives[case["archive"].as_str().unwrap()].as_str().unwrap();
            let archive = sylvia_base::pybase64::b64decode_validate(archive).unwrap();
            let scenario: JsonMap = case["scenario"].as_object().unwrap().clone();
            let scratch = Scratch::new(name);
            let played = tokio::time::timeout(
                std::time::Duration::from_secs(120),
                run_scenario(&archive, &scenario, &scratch.0, &scenario_owner),
            )
            .await;
            let Ok(result) = played else { return Some(name.to_owned()) };
            assert_same_json(&Json::Object(result), &case["result"], name);
            // Every store handle is gone once `run_scenario` returns, so the folder can go.
            std::fs::remove_dir_all(&scratch.0)
                .unwrap_or_else(|error| panic!("{name}: the scenario's folder is still held: {error}"));
        }
        None
    });
    runtime.shutdown_timeout(std::time::Duration::from_secs(1));
    if let Some(name) = stuck {
        panic!("{name}: no result after 120 s");
    }
}
