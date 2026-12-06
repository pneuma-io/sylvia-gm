//! Sylvia's geometry helpers (`sylvia_engine::float_math`: correctly rounded `hypot` and `dist`, and
//! rounding to 12 digits), bit for bit. Correct rounding decides boundary cases such as a target
//! exactly 30 feet away. The cases are a sample of those 0.4.1 computed: the first 50 of each
//! kind (zeros, signed zeros, infinities, NaN, extremes) and every 100th of the rest.

use serde_json::Value as Json;
use sylvia_engine::float_math::{dist, hypot, round_digits};

fn floats(value: &Json) -> Vec<f64> {
    value.as_array().unwrap().iter().map(|bits| f64::from_bits(bits.as_u64().unwrap())).collect()
}

/// NaN results compare as NaN (CPython returns its own NaN constant).
fn same(actual: f64, wanted: u64) -> bool {
    let wanted = f64::from_bits(wanted);
    (actual.is_nan() && wanted.is_nan()) || actual.to_bits() == wanted.to_bits()
}

#[test]
fn hypot_dist_and_rounding_keep_their_bits() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/float_math_vectors.json")).expect("valid JSON");
    let mut failures = Vec::new();
    for case in vectors["hypot"].as_array().unwrap() {
        let input = floats(&case["input"]);
        let actual = hypot(&input);
        if !same(actual, case["result"].as_u64().unwrap()) {
            failures.push(format!(
                "hypot{input:?} = {actual:e}, python {:e}",
                f64::from_bits(case["result"].as_u64().unwrap())
            ));
        }
    }
    for case in vectors["dist"].as_array().unwrap() {
        let (p, q) = (floats(&case["p"]), floats(&case["q"]));
        let actual = dist(&p, &q);
        if !same(actual, case["result"].as_u64().unwrap()) {
            failures.push(format!(
                "dist({p:?}, {q:?}) = {actual:e}, python {:e}",
                f64::from_bits(case["result"].as_u64().unwrap())
            ));
        }
    }
    for case in vectors["round12"].as_array().unwrap() {
        let input = f64::from_bits(case["input"].as_u64().unwrap());
        let actual = round_digits(input, 12);
        if !same(actual, case["result"].as_u64().unwrap()) {
            failures.push(format!(
                "round({input:e}, 12) = {actual:e}, python {:e}",
                f64::from_bits(case["result"].as_u64().unwrap())
            ));
        }
    }
    assert!(vectors["hypot"].as_array().unwrap().len() > 200);
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(5)]
    );
}
