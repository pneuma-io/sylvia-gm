//! Replay every `execute_tool` call Python's tests make directly, against the frozen Python's own
//! result for each (`tests/vectors/generate_execution_runs.py`).
//!
//! Each case is one top-level call made from a test module with an `AuthorityMemoryStateBridge`:
//! its tools as raw definitions, the bridge's namespace, state and participants on entry, the
//! parameters and any choice resolution, labelled with the tests that made it (`audit`). Calls
//! that could not be replayed as they ran are counted in the file's `skipped`. The path-reference
//! cases (`path_references/cases.rs`) run on the same harness.

mod exec_common;
#[path = "path_references/cases.rs"]
mod path_references;

use flate2::read::GzDecoder;
use std::io::Read;

#[test]
fn recorded_tool_calls_execute_as_python() {
    let mut text = String::new();
    GzDecoder::new(&include_bytes!("vectors/execution_runs.json.gz")[..])
        .read_to_string(&mut text)
        .expect("a gzip of JSON");
    let vectors = serde_json::from_str(&text).expect("valid JSON");
    exec_common::check_all("execution_runs", &vectors, 0);
}
