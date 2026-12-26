//! Compare sylvia_engine::exec with the frozen Python's `execute_tool`: the execution core.
//!
//! Regenerate with `tests/vectors/generate_execution_vectors.py` (needs the snapshot's Python).

mod exec_common;

use sylvia_engine::exec::tool::RULE_NOT_WORKED_OUT;

#[test]
fn tools_execute_as_python() {
    // The recorded engine had other words for a precondition it couldn't work out beside a real refusal.
    let recorded = include_str!("vectors/execution_vectors.json").replace(
        "The Ruleset could not evaluate another precondition. If the declared inputs are complete, report a \
         Ruleset defect.",
        RULE_NOT_WORKED_OUT,
    );
    let vectors = serde_json::from_str(&recorded).expect("valid JSON");
    exec_common::check_all("execution_vectors", &vectors, 2500);
}
