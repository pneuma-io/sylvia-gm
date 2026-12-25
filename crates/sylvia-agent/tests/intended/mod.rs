//! The agent's recorded Python outcomes since values are read by type (#628).
//!
//! The vectors stay as Python recorded them. `vectors/intended_628.json` lists each case whose
//! outcome changed on purpose, with the ledger row (`VA…`) that explains it: a damaged
//! value that Python read with `str()`, iterated, hashed or took as truthy, and the text of an
//! internal fault; or with the file in `docs/rust-port/differences` that does:
//! [`WRONG_ARGUMENTS`], a Builder tool's arguments refused by its schema check, or [`FILE_UNNAMED`],
//! a character without the file it came from. A
//! test passes its recorded outcome through [`expected`], which gives the listed
//! outcome instead for such a case, and calls [`assert_all_met`] at its end.
//!
//! `SYLVIA_VECTOR_DIFFS=<file>` appends every unlisted case whose outcome differs to that file, one
//! JSON line each, and lets the test go on, for review.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

/// The difference that explains a Builder tool's arguments refused by its schema check.
const WRONG_ARGUMENTS: &str = "builder-names-wrong-arguments";

/// The difference that explains a character without the file and picture it came with.
const FILE_UNNAMED: &str = "builder-not-told-the-file";

/// The Builder tools with optional arguments whose arguments are checked against their schema
/// before they run.
pub const CHECKED_TOOLS: [&str; 8] = [
    "select_builder_ruleset",
    "select_builder_setting",
    "copy_builder_reference",
    "inspect_library_sources",
    "copy_library_source",
    "open_character_draft",
    "reuse_character_copy",
    "get_content_definition",
];

/// `call` with each optional argument it leaves out given as `null` instead, for a checked tool:
/// the tool must answer both alike. Other tools get `call` as it is.
pub fn with_null_optionals(tool: &str, call: &Json, schema: Option<&Json>) -> Json {
    let mut call = call.clone();
    let (Some(schema), Some(arguments)) =
        (schema.filter(|_| CHECKED_TOOLS.contains(&tool)), call.as_object_mut())
    else {
        return call;
    };
    let required = schema["required"].as_array().cloned().unwrap_or_default();
    for name in schema["properties"].as_object().into_iter().flat_map(|properties| properties.keys()) {
        if !required.iter().any(|item| item == name) {
            arguments.entry(name.clone()).or_insert(Json::Null);
        }
    }
    call
}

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
            assert!(
                entry["row"].as_str().is_some_and(
                    |row| row.starts_with("VA") || [WRONG_ARGUMENTS, FILE_UNNAMED].contains(&row)
                ),
                "a sylvia-agent row"
            );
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
