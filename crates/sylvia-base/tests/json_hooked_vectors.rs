//! `sylvia_base::json::loads_hooked` over 842 texts under all four combinations of its two
//! refusals (repeated keys, `NaN`/`Infinity` literals), recorded from 0.4.1.
//!
//! The first refusal must be the same, in the order the locator meets them: the decode reason,
//! line and column; the refused literal; or the repeated key. A read must give the same value
//! (non-finite numbers as `null`) and the same `non_finite`. A text marked with another error
//! (very deep nesting) must be refused; one Sylvia cannot hold may only be refused for a
//! declared limit.

use serde_json::Value;
use sylvia_base::json::{self as pyjson, Dump, HookFailure, HookPolicy};

#[test]
fn hooked_reads_keep_their_values_and_refusals() {
    let record: Value = serde_json::from_str(include_str!("vectors/json_hooked_vectors.json")).unwrap();
    let cases = record["cases"].as_array().unwrap();
    assert!(cases.len() > 700, "expected the full corpus, got {}", cases.len());
    let mut failures = Vec::new();
    let mut checked = 0;
    for case in cases {
        let text = case["text"].as_str().unwrap();
        for (key, want) in case["outcomes"].as_object().unwrap() {
            let policy =
                HookPolicy { refuse_duplicates: &key[..1] == "1", refuse_constants: &key[1..] == "1" };
            let got = pyjson::loads_hooked(text, policy);
            checked += 1;
            let agrees = match (&got, want) {
                (Err(HookFailure::Decode(error)), want) if want.get("decode").is_some() => {
                    want["decode"].as_str() == Some(error.to_string().as_str())
                        && want["lineno"].as_u64() == Some(error.lineno as u64)
                        && want["colno"].as_u64() == Some(error.colno as u64)
                }
                (Err(HookFailure::Constant(literal)), want) if want.get("constant").is_some() => {
                    want["constant"].as_str() == Some(literal)
                }
                (Err(HookFailure::Duplicate(found)), want) if want.get("duplicate").is_some() => {
                    let encoded = want["duplicate"].as_str().unwrap_or_default();
                    // A key holding a lone surrogate cannot be a Rust string (declared row 3).
                    encoded == pyjson::dumps(&Value::String(found.clone()), Dump::DEFAULT)
                        || (found.contains('\u{fffd}')
                            && (encoded.contains("\\ud8") || encoded.contains("\\udc")))
                }
                (Err(_), want) if want.get("other").is_some() => true,
                (Ok(hooked), want) if want.get("ok").is_some() => {
                    want["ok"].as_str()
                        == Some(pyjson::dumps(&hooked.value, Dump::DEFAULT.sorted(true)).as_str())
                        && want["non_finite"].as_bool() == Some(hooked.non_finite)
                }
                // Python reads it; Rust may only refuse it for a declared limit.
                (Err(HookFailure::Unsupported(_)), want) => want.get("ok").is_some(),
                _ => false,
            };
            if !agrees {
                failures.push(format!("{text:?} [{key}]: python {want}, rust {got:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{} of {checked} reads differ:\n{}", failures.len(), failures.join("\n"));
}
