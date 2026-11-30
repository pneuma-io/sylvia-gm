//! Compare reference excerpts and searches with Python, on `tests/test_reference_text.py`'s own
//! inputs: Unicode continuation, the JSON escaping budget, invalid offsets and budgets, and a
//! term late in a long source.
//!
//! Regenerate with `tests/vectors/generate_reference_text_vectors.py`; the Markdown section
//! cases replay in `authority/knowledge.rs`'s unit tests.

use serde_json::Value as J;
use sylvia_app::reference_text::{matching_text_excerpts, text_excerpt, TextExcerpt};
use sylvia_base::hash::sha256_hex;

fn vectors() -> J {
    serde_json::from_str(include_str!("vectors/reference_text_vectors.json"))
        .expect("vector file is valid JSON")
}

/// A source recipe: each part's text repeated its count, in order.
fn source(recipe: &J) -> String {
    recipe["parts"]
        .as_array()
        .expect("parts")
        .iter()
        .map(|part| part[0].as_str().expect("text").repeat(part[1].as_u64().expect("count") as usize))
        .collect()
}

fn page(excerpt: &TextExcerpt) -> J {
    serde_json::json!({
        "chars": excerpt.content.chars().count(),
        "sha256": sha256_hex(excerpt.content.as_bytes()),
        "truncated": excerpt.truncated,
        "next_offset": excerpt.next_offset,
        "selection": J::Object(excerpt.selection.clone()),
    })
}

fn budget(value: &J) -> i64 {
    value.as_i64().unwrap_or(sylvia_app::reference_text::REFERENCE_REPLY_BYTE_LIMIT)
}

#[test]
fn paging_a_source_to_its_end_matches_python() {
    let vectors = vectors();
    let cases = vectors["pages"].as_array().expect("pages");
    assert_eq!(cases.len(), 3);
    for case in cases {
        let text = source(&case["source"]);
        let maximum = budget(&case["maximum_bytes"]);
        for step in case["pages"].as_array().expect("steps") {
            let offset = step["offset"].as_i64().expect("offset");
            let excerpt = text_excerpt(&text, offset, maximum).expect("a page");
            let mut expected = step.clone();
            expected.as_object_mut().expect("a step").remove("offset");
            assert_eq!(page(&excerpt), expected, "{} at {offset}", case["name"]);
        }
    }
}

#[test]
fn single_excerpts_and_their_refusals_match_python() {
    let vectors = vectors();
    let cases = vectors["excerpts"].as_array().expect("excerpts");
    assert_eq!(cases.len(), 8);
    for case in cases {
        let text = source(&case["source"]);
        let outcome = match text_excerpt(
            &text,
            case["offset"].as_i64().expect("offset"),
            budget(&case["maximum_bytes"]),
        ) {
            Ok(excerpt) => serde_json::json!({"ok": page(&excerpt)}),
            Err(error) => serde_json::json!({
                "error": "CommandRejected",
                "code": error.code(),
                "message": error.message(),
            }),
        };
        assert_eq!(outcome, case["outcome"], "{}", case["name"]);
    }
}

#[test]
fn searches_match_python() {
    let vectors = vectors();
    let cases = vectors["searches"].as_array().expect("searches");
    assert_eq!(cases.len(), 2);
    for case in cases {
        let text = source(&case["source"]);
        let found: Vec<J> = matching_text_excerpts(
            &text,
            case["query"].as_str().expect("query"),
            case["limit"].as_i64().expect("limit"),
        )
        .into_iter()
        .map(|(offset, part)| serde_json::json!([offset, part.chars().count(), sha256_hex(part.as_bytes())]))
        .collect();
        assert_eq!(J::Array(found), case["excerpts"], "{}", case["name"]);
    }
}
