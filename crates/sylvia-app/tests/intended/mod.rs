//! sylvia-app's recorded 0.4.1 outcomes since values are read by type.
//!
//! The vectors stay as 0.4.1 recorded them. A case's outcome may differ from its recording in two
//! ways only:
//! - **An internal fault stays an internal fault.** Where 0.4.1 raised a `KeyError`, `TypeError`,
//!   `AttributeError` or `IndexError` that nothing catches, Rust raises one of those too, with
//!   Sylvia's text (`differences.md` VP2). The owner answers its fixed internal-error text either
//!   way. Each test asserts how many of its cases are such a pair.
//! - **An intended change**, listed in `vectors/intended_628.json` with the `differences.md` row
//!   that explains it (`D…`, `VE…` for the engine's Ruleset validator, `VP…` for sylvia-app), or its
//!   file in `docs/rust-port/differences/`, and the outcome Rust gives now. Every entry must be met
//!   exactly once.
//!
//! Every other outcome must be identical. `SYLVIA_VECTOR_DIFFS=<file>` appends every case that is
//! neither to that file, one JSON line each, and lets the test go on, for review (run it with
//! `--test-threads=1`).

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Write;
use std::path::Path;
use std::sync::OnceLock;

/// The 0.4.1 exceptions no caller catches: each is an internal fault.
const INTERNAL: [&str; 4] = ["KeyError", "TypeError", "AttributeError", "IndexError"];

thread_local! {
    static MET: RefCell<BTreeSet<(String, String)>> = const { RefCell::new(BTreeSet::new()) };
    static FAULTS: RefCell<BTreeMap<String, usize>> = const { RefCell::new(BTreeMap::new()) };
}

fn entries() -> &'static [(String, String, Json)] {
    static ENTRIES: OnceLock<Vec<(String, String, Json)>> = OnceLock::new();
    ENTRIES.get_or_init(|| {
        let all: Json =
            serde_json::from_str(include_str!("../vectors/intended_628.json")).expect("a JSON list");
        let mut seen = BTreeSet::new();
        all.as_array()
            .expect("a JSON list")
            .iter()
            .map(|entry| {
                let row = entry["row"].as_str().expect("an entry names its row");
                let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/rust-port/differences");
                assert!(
                    ["D", "VE", "VP"].iter().any(|kind| row.starts_with(kind))
                        || row.ends_with(".md") && Path::new(folder).join(row).is_file(),
                    "a difference row or file: {row}"
                );
                let test = entry["test"].as_str().expect("a test").to_owned();
                let case = entry["case"].as_str().expect("a case").to_owned();
                assert!(seen.insert((test.clone(), case.clone())), "listed twice: {test} {case}");
                (test, case, entry["now"].clone())
            })
            .collect()
    })
}

/// The key a test wraps its outcome in, beside other recorded parts (calls made, files left).
const WRAPPERS: [&str; 2] = ["result", "outcome"];

/// The exception class of an outcome: `[class, message, ...]`, `["error", class, ...]`,
/// `{"raise": class, ...}`, `{"error": class | [class, ...] | {"type"|"error_type"|"class": class}}`, or
/// one of those under a [`WRAPPERS`] key.
fn class_of(outcome: &Json) -> Option<&str> {
    match outcome {
        Json::Array(items) => match items.first().and_then(Json::as_str) {
            Some("error") => items.get(1).and_then(Json::as_str),
            first => first,
        },
        Json::Object(map) => {
            if let Some(class) = map.get("raise") {
                return class.as_str();
            }
            if let Some(error) = map.get("error") {
                return match error {
                    Json::String(class) => Some(class),
                    Json::Array(items) => items.first().and_then(Json::as_str),
                    Json::Object(fields) => ["type", "error_type", "class"]
                        .iter()
                        .find_map(|key| fields.get(*key))
                        .and_then(Json::as_str),
                    _ => None,
                };
            }
            WRAPPERS.iter().find_map(|key| map.get(*key)).and_then(class_of)
        }
        _ => None,
    }
}

/// For an internal-fault pair: the recorded outcome with the fault found in place of 0.4.1's (only
/// the wrapped outcome, where the other recorded parts must still match).
fn with_fault(found: &Json, recorded: &Json) -> Json {
    if let (Json::Object(found_map), Json::Object(recorded_map)) = (found, recorded) {
        if let Some(key) = WRAPPERS.iter().find(|key| recorded_map.contains_key(**key)) {
            let mut expected = recorded_map.clone();
            expected.insert((*key).to_owned(), found_map.get(*key).cloned().unwrap_or(Json::Null));
            return Json::Object(expected);
        }
    }
    found.clone()
}

/// Whether `outcome` is an internal fault.
pub fn is_internal_fault(outcome: &Json) -> bool {
    class_of(outcome).is_some_and(|class| INTERNAL.contains(&class))
}

/// Whether `case` of `test` is listed.
pub fn listed(test: &str, case: &str) -> Option<&'static Json> {
    entries().iter().find(|(t, c, _)| t == test && c == case).map(|(_, _, now)| now)
}

/// The outcome `case` of `test` must have: its listed one; the one found when both it and the
/// recorded one are internal faults; else the recorded one.
pub fn expected(test: &str, case: &str, found: &Json, recorded: &Json) -> Json {
    if let Some(now) = listed(test, case) {
        MET.with(|met| met.borrow_mut().insert((test.to_owned(), case.to_owned())));
        return now.clone();
    }
    if found == recorded {
        return recorded.clone();
    }
    if is_internal_fault(recorded) && is_internal_fault(found) {
        FAULTS.with(|faults| *faults.borrow_mut().entry(test.to_owned()).or_default() += 1);
        return with_fault(found, recorded);
    }
    if let Some(path) = std::env::var_os("SYLVIA_VECTOR_DIFFS") {
        let line = json!({"test": test, "case": case, "python": recorded, "rust": found});
        if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(file, "{line}");
        }
        return found.clone();
    }
    recorded.clone()
}

/// Every listed case of `test` was met, and `internal_faults` of its cases were internal-fault
/// pairs.
pub fn assert_all_met(test: &str, internal_faults: usize) {
    let listed: BTreeSet<String> =
        entries().iter().filter(|(t, _, _)| t == test).map(|(_, c, _)| c.clone()).collect();
    let met: BTreeSet<String> =
        MET.with(|met| met.borrow().iter().filter(|(t, _)| t == test).map(|(_, c)| c.clone()).collect());
    let missing: Vec<&String> = listed.difference(&met).collect();
    assert!(missing.is_empty(), "{test}: intended_628.json entries met by no case: {missing:?}");
    let faults = FAULTS.with(|faults| faults.borrow().get(test).copied().unwrap_or(0));
    if std::env::var_os("SYLVIA_VECTOR_DIFFS").is_none() {
        assert_eq!(faults, internal_faults, "{test}: cases that are internal faults with Sylvia's text");
    } else {
        eprintln!("{test}: {faults} internal-fault pairs");
    }
}
