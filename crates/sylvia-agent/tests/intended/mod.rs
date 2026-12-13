//! The agent's recorded Python outcomes since values are read by type (#628).
//!
//! The vectors stay as Python recorded them. `vectors/intended_628.json` lists each case whose
//! outcome changed on purpose, with the `differences.md` row (`VA…`) that explains it: a damaged
//! value that Python read with `str()`, iterated, hashed or took as truthy, and the text of an
//! internal fault; and (`VA5`) a Builder tool's arguments refused by its schema check. A
//! test passes its recorded outcome through [`expected`], which gives the listed
//! outcome instead for such a case, and calls [`assert_all_met`] at its end.
//!
//! `SYLVIA_VECTOR_DIFFS=<file>` appends every unlisted case whose outcome differs to that file, one
//! JSON line each, and lets the test go on, for review.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

use serde_json::{json, Value as Json};
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::io::Write;

thread_local! {
    static MET: RefCell<BTreeSet<(String, String)>> = const { RefCell::new(BTreeSet::new()) };
}

fn entries() -> Vec<(String, String, Json)> {
    let all: Json = serde_json::from_str(include_str!("../vectors/intended_628.json")).expect("a JSON list");
    all.as_array()
        .expect("a JSON list")
        .iter()
        .map(|entry| {
            assert!(entry["row"].as_str().is_some_and(|row| row.starts_with("VA")), "a sylvia-agent row");
            (
                entry["test"].as_str().expect("a test").to_owned(),
                entry["case"].as_str().expect("a case").to_owned(),
                entry["now"].clone(),
            )
        })
        .collect()
}

/// The outcome `case` of `test` must have: its listed one, else the recorded one.
pub fn expected(test: &str, case: &str, found: &Json, recorded: &Json) -> Json {
    if let Some((_, _, now)) = entries().into_iter().find(|(t, c, _)| t == test && c == case) {
        MET.with(|met| met.borrow_mut().insert((test.to_owned(), case.to_owned())));
        return now;
    }
    if found != recorded {
        if let Some(path) = std::env::var_os("SYLVIA_VECTOR_DIFFS") {
            let line = json!({"test": test, "case": case, "python": recorded, "rust": found});
            if let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
                let _ = writeln!(file, "{line}");
            }
            return found.clone();
        }
    }
    recorded.clone()
}

/// Every listed case of `test` was met.
pub fn assert_all_met(test: &str) {
    let listed: BTreeSet<String> =
        entries().into_iter().filter(|(t, _, _)| t == test).map(|(_, c, _)| c).collect();
    let met: BTreeSet<String> =
        MET.with(|met| met.borrow().iter().filter(|(t, _)| t == test).map(|(_, c)| c.clone()).collect());
    let missing: Vec<&String> = listed.difference(&met).collect();
    assert!(missing.is_empty(), "{test}: intended_628.json entries met by no case: {missing:?}");
}
