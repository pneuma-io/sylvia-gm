//! `sylvia_owner::owner_json::json_value` against the real `owner_process._json_value`
//! (`tests/vectors/generate_owner_json_vectors.py`): 30 values covering the mapping kinds that
//! never cross the wire as saved, nested and at the top, with the shapes Python tolerates and the
//! `TypeError`s it raises. Compared as text, so key order counts.

use sylvia_base::Json;

#[test]
fn owner_json_matches_python() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/owner_json_vectors.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let vectors: Json = serde_json::from_str(&text).unwrap();
    let cases = vectors["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 30);
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let got = sylvia_owner::owner_json::json_value(&case["value"]);
        // Results that are a string or a mapping were iterated as a list; only a list is one now
        // (#628; differences.md VO1), so they are the owner's internal fault. Likewise a journal's
        // `entries` or a native record's `records` that is text, `0` or `false` (#16, #18, #19,
        // #26): Python counted them; sylvia-agent reads a list (differences.md VA1).
        let intended = serde_json::json!({"class": "TypeError"});
        let changed = [3, 4, 16, 18, 19, 26].contains(&index);
        let error = if changed { Some(&intended) } else { case.get("error") };
        let ok_value = if changed { None } else { case.get("ok") };
        let ok = match (&got, ok_value, error) {
            // As text: `serde_json`'s equality ignores key order, which Python's projection fixes.
            (Ok(value), Some(want), None) => {
                let (value, want) = (value.to_string(), want.to_string());
                value == want
            }
            // An internal fault is compared by class: the owner replies with its fixed text, and the
            // fault's own text is Sylvia's (#628).
            (Err(error), None, Some(want)) => {
                error.code == "internal_error" && error.error_type == want["class"].as_str()
            }
            _ => false,
        };
        if !ok {
            failures.push(format!("#{index}\n  Rust   {got:?}\n  Python {case}"));
        }
    }
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}
