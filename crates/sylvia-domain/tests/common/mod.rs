//! How the domain's recorded Python outcomes are compared since values are read by type (#628).
//!
//! The vectors stay as Python recorded them. An outcome may differ from its recording in two ways
//! only, and each test asserts exactly how many of its cases do:
//! - **An internal fault stays an internal fault.** Where Python raised a `KeyError`, `TypeError`,
//!   `AttributeError` or `IndexError` that nothing catches, Rust raises one of those too, with
//!   Sylvia's text (`differences.md`, "Value parsing"). The owner answers its fixed internal-error
//!   text either way.
//! - **An intended change**, listed in `vectors/intended_628.json` with the `differences.md` row
//!   that explains it (`VD1`..`VD9`): a damaged value that Python accepted, or refused with a
//!   different message. Each entry names its test and case and the outcome Rust gives now.
//!
//! Every other outcome (each result and each refusal a caller catches) must be byte-identical.
//! `SYLVIA_VECTOR_DIFFS=<file>` appends every case that is neither identical nor an internal-fault
//! pair to that file, one JSON line each, for review.

#![allow(dead_code)]

use serde_json::{json, Value as Json};
use std::io::Write;
use std::sync::OnceLock;

/// The Python exceptions no caller catches: each is an internal fault.
const INTERNAL: [&str; 4] = ["KeyError", "TypeError", "AttributeError", "IndexError"];

/// One intended change: `{test, case, now, row}`.
struct Intended {
    test: String,
    case: String,
    now: Json,
}

fn intended() -> &'static [Intended] {
    static INTENDED: OnceLock<Vec<Intended>> = OnceLock::new();
    INTENDED.get_or_init(|| {
        let entries: Vec<Json> = serde_json::from_str(include_str!("../vectors/intended_628.json"))
            .expect("intended_628.json is a JSON list");
        entries
            .into_iter()
            .map(|entry| {
                let row = entry["row"].as_str().expect("an entry names its row");
                assert!(row.starts_with("VD"), "a sylvia-domain differences.md row: {row}");
                Intended {
                    test: entry["test"].as_str().expect("a test").to_owned(),
                    case: entry["case"].as_str().expect("a case").to_owned(),
                    now: entry["now"].clone(),
                }
            })
            .collect()
    })
}

/// Whether an outcome is an internal fault: `[class, message]`, or `{"raise": class, ...}`.
fn is_internal_fault(outcome: &Json) -> bool {
    let class = match outcome {
        Json::Array(pair) => pair.first(),
        Json::Object(map) => map.get("raise"),
        _ => None,
    };
    class.and_then(Json::as_str).is_some_and(|class| INTERNAL.contains(&class))
}

/// How one case's outcome compares with its recording.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Same,
    InternalFault,
    Intended,
    Different,
}

/// The verdict for `case` of `test`.
pub fn judge(test: &str, case: &str, recorded: &Json, actual: &Json) -> Verdict {
    if actual == recorded {
        return Verdict::Same;
    }
    if is_internal_fault(recorded) && is_internal_fault(actual) {
        return Verdict::InternalFault;
    }
    if intended().iter().any(|entry| entry.test == test && entry.case == case && &entry.now == actual) {
        return Verdict::Intended;
    }
    if let Some(path) = std::env::var_os("SYLVIA_VECTOR_DIFFS") {
        let line = json!({"test": test, "case": case, "python": recorded, "rust": actual});
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
    }
    Verdict::Different
}

/// Counts of each verdict over a test's cases.
#[derive(Debug, Default)]
pub struct Tally {
    pub same: usize,
    pub internal_fault: usize,
    pub intended: usize,
    pub different: Vec<String>,
}

impl Tally {
    pub fn add(&mut self, test: &str, case: &str, recorded: &Json, actual: &Json) {
        match judge(test, case, recorded, actual) {
            Verdict::Same => self.same += 1,
            Verdict::InternalFault => self.internal_fault += 1,
            Verdict::Intended => self.intended += 1,
            Verdict::Different => {
                self.different.push(format!("{case}: python {recorded}, rust {actual}"));
            }
        }
    }

    /// Fails unless nothing differs unexplained, every `INTENDED` entry of `test` was met, and
    /// exactly `internal_faults` cases are internal-fault pairs.
    pub fn assert(&self, test: &str, internal_faults: usize) {
        let shown: Vec<String> =
            self.different.iter().take(8).map(|f| f.chars().take(1200).collect()).collect();
        assert!(self.different.is_empty(), "{test}: {} differ: {shown:#?}", self.different.len());
        let listed = intended().iter().filter(|entry| entry.test == test).count();
        assert_eq!(self.intended, listed, "{test}: every intended_628.json entry is met exactly once");
        assert_eq!(
            self.internal_fault, internal_faults,
            "{test}: internal faults whose text is now Sylvia's (update the count with the change)"
        );
    }
}
