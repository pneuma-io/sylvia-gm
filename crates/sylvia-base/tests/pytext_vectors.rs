//! `json::loads_bytes`, `pystr::splitlines` and `pystr::isidentifier` against what 0.4.1 gave,
//! recorded from its Python. (Its replacement-template cases went with Python's `re` templates in
//! #629: a Plan title is now inserted as written.)

use serde_json::json;
use sylvia_base::{pyjson, pystr, Json};

fn vectors() -> Json {
    pyjson::loads(include_str!("vectors/pytext_vectors.json")).expect("vector file is valid JSON")
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|index| u8::from_str_radix(&text[index..index + 2], 16).unwrap()).collect()
}

/// A surrogate encoded in the bytes as their detected encoding reads them: UTF-8's `ED A0..BF`,
/// or a UTF-16 unit in `D800..DFFF` that is not part of a valid pair.
fn encodes_surrogate(data: &[u8]) -> bool {
    let encoding = pyjson::detect_encoding(data);
    if encoding.starts_with("utf-8") {
        return data.windows(2).any(|pair| pair[0] == 0xED && (0xA0..=0xBF).contains(&pair[1]));
    }
    let (start, little) = match encoding {
        "utf-16" => (2, data[0] == 0xFF),
        "utf-16-le" => (0, true),
        "utf-16-be" => (0, false),
        _ => return false,
    };
    let units: Vec<u16> = data[start..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&pair| if little { u16::from_le_bytes(pair) } else { u16::from_be_bytes(pair) })
        .collect();
    char::decode_utf16(units).any(|unit| unit.is_err())
}

fn report(failures: &[String], total: usize) {
    let shown: Vec<&String> = failures.iter().take(8).collect();
    assert!(failures.is_empty(), "{} of {total} differ: {shown:#?}", failures.len());
}

#[test]
fn loads_bytes_matches_python() {
    let vectors = vectors();
    let cases = vectors["loads_bytes"].as_array().unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let data = unhex(case["data"].as_str().unwrap());
        let result = pyjson::loads_bytes(&data);
        let agrees = match (&result, case["outcome"][0].as_str().unwrap()) {
            // Intended (differences.md, "JSON"): bytes that encode a surrogate do not decode, in
            // UTF-8 (where Python's `surrogatepass` read them) or UTF-16. Python then read or
            // refused the text as JSON; Sylvia refuses the bytes.
            (Err(error), _) if encodes_surrogate(&data) => error.error_type == Some("UnicodeDecodeError"),
            // Row 3: Python holds a lone surrogate, which a Rust string cannot.
            (Err(error), "row 3") => error.error_type.is_none(),
            (Ok(value), "ok") => *value == case["outcome"][1],
            (Err(error), class) => {
                error.error_type == Some(class) && error.message == case["outcome"][1].as_str().unwrap()
            }
            _ => false,
        };
        if !agrees {
            failures.push(format!("{}: python {}, rust {result:?}", case["data"], case["outcome"]));
        }
    }
    report(&failures, cases.len());
}

#[test]
fn splitlines_and_isidentifier_match_python() {
    let vectors = vectors();
    let cases = vectors["texts"].as_array().unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let text = case["text"].as_str().unwrap();
        let actual =
            json!({"splitlines": pystr::splitlines(text), "isidentifier": pystr::isidentifier(text)});
        let expected = json!({"splitlines": case["splitlines"], "isidentifier": case["isidentifier"]});
        if actual != expected {
            failures.push(format!("{text:?}: python {expected}, rust {actual}"));
        }
    }
    report(&failures, cases.len());
}
