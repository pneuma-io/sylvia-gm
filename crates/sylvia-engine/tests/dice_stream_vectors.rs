//! Sylvia's dice stream (`sylvia_engine::dice_stream`, on `rand_mt`) against the draw sequences
//! 0.4.1 made: 41 integer seeds (zero, the 32-, 64- and 96-bit edges, negatives, and seeds of
//! real tool bases) each run the same 1,753-draw script, and the package tool seeds derived from
//! action bases. The draws are Sylvia's expectations: a pending mechanics choice is resolved by
//! drawing them again, so they may never change.
//!
//! The script also has draws only 0.4.1's interface offered (`randrange` with a step or a stop
//! alone, `random()`); they are kept here, built from the stream's own `randbelow` and raw words,
//! because every later draw depends on how many words they used.

use serde_json::Value;
use sylvia_base::json;
use sylvia_base::testing::json_difference;
use sylvia_engine::dice_stream::{seed_from_basis, DiceStream};
use sylvia_engine::{EngineError, EngineResult};

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/dice_stream_vectors.json")).expect("valid JSON")
}

fn int(value: &Value) -> i128 {
    value.as_str().expect("integer as decimal string").parse().expect("fits in i128")
}

/// A seed written as signed hex.
fn hex_seed(hex: &str) -> i128 {
    let magnitude = i128::from_str_radix(hex.trim_start_matches('-'), 16).expect("seed within i128");
    if hex.starts_with('-') {
        -magnitude
    } else {
        magnitude
    }
}

/// `randrange(start, stop, step)` as 0.4.1 drew it.
fn randrange_step(rng: &mut DiceStream, start: i128, stop: i128, step: i128) -> EngineResult<i128> {
    if step == 1 {
        return rng.randrange(start, stop);
    }
    let width = stop - start;
    let n = match step {
        0 => return Err(EngineError::value("zero step for randrange()")),
        step if step > 0 => (width + step - 1).div_euclid(step),
        step => (width + step + 1).div_euclid(step),
    };
    // Floor division: `div_euclid` floors for a positive divisor; for a negative one, adjust.
    let n = if step < 0 && (width + step + 1).rem_euclid(step) != 0 { n - 1 } else { n };
    if n <= 0 {
        return Err(EngineError::value(format!("empty range in randrange({start}, {stop}, {step})")));
    }
    Ok(start + step * i128::try_from(rng.randbelow(u128::try_from(n).unwrap())).unwrap())
}

/// `random()` as 0.4.1 drew it: 53 bits from two raw words.
fn random(rng: &mut DiceStream) -> f64 {
    let a = rng.next_u32() >> 5;
    let b = rng.next_u32() >> 6;
    (f64::from(a) * 67_108_864.0 + f64::from(b)) * (1.0 / 9_007_199_254_740_992.0)
}

fn error_value(error: &EngineError) -> Value {
    serde_json::json!({"error": error.kind.name(), "message": error.message})
}

fn run(rng: &mut DiceStream, op: &Value) -> Value {
    let text = |result: Result<i128, EngineError>| match result {
        Ok(value) => Value::String(value.to_string()),
        Err(error) => error_value(&error),
    };
    match op["op"].as_str().unwrap() {
        "randint" => text(rng.randint(int(&op["a"]), int(&op["b"]))),
        "randrange" => {
            let (start, stop) = (int(&op["start"]), int(&op["stop"]));
            if op["step"].is_null() {
                text(rng.randrange(start, stop))
            } else {
                text(randrange_step(rng, start, stop, int(&op["step"])))
            }
        }
        "randrange_to" => {
            let stop = int(&op["stop"]);
            if stop > 0 {
                text(rng.randrange(0, stop))
            } else {
                text(Err(EngineError::value("empty range for randrange()")))
            }
        }
        "getrandbits" => {
            let k = u32::try_from(int(&op["k"])).unwrap();
            Value::String(rng.getrandbits(k).to_string())
        }
        "choice" => {
            let len = usize::try_from(int(&op["len"])).unwrap();
            let items: Vec<usize> = (0..len).collect();
            match rng.choice(&items) {
                Ok(item) => Value::String(item.to_string()),
                Err(error) => error_value(&error),
            }
        }
        "shuffle" => {
            let len = usize::try_from(int(&op["len"])).unwrap();
            let mut items: Vec<usize> = (0..len).collect();
            rng.shuffle(&mut items);
            serde_json::json!(items)
        }
        "random" => Value::String(json::float_repr(random(rng))),
        other => panic!("unknown operation {other}"),
    }
}

fn seeded(seed: &Value) -> DiceStream {
    assert_eq!(seed["kind"], "int", "Sylvia seeds dice with integers only");
    DiceStream::from_i128(hex_seed(seed["hex"].as_str().unwrap()))
}

#[test]
fn every_seed_draws_what_0_4_1_drew() {
    let vectors = vectors();
    let script = vectors["script"].as_array().unwrap();
    let seeds = vectors["seeds"].as_array().unwrap();
    assert!(script.len() > 1500 && seeds.len() == 41, "expected the full corpus");
    let mut failures = Vec::new();
    for seed in seeds {
        let mut rng = seeded(seed);
        assert_eq!(seed["results"].as_array().unwrap().len(), script.len());
        for (index, (op, expected)) in script.iter().zip(seed["results"].as_array().unwrap()).enumerate() {
            let actual = run(&mut rng, op);
            if json_difference(&actual, expected).is_some() {
                failures.push(format!(
                    "seed {seed_id} op {index} {op}: 0.4.1 {expected}, now {actual}",
                    seed_id = seed["hex"]
                ));
                break;
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} seeds differ, first: {:?}",
        failures.len(),
        &failures[..failures.len().min(5)]
    );
}

#[test]
fn integer_seed_helpers_agree() {
    for seed in [0i64, 1, -1, 42, -42, i64::MAX, i64::MIN, 1 << 32, -(1 << 40)] {
        let mut by_i64 = DiceStream::from_i64(seed);
        let mut by_i128 = DiceStream::from_i128(i128::from(seed));
        let mut by_magnitude = DiceStream::from_u64(seed.unsigned_abs());
        for _ in 0..700 {
            let draw = by_i64.next_u32();
            assert_eq!(draw, by_i128.next_u32(), "seed {seed}");
            assert_eq!(draw, by_magnitude.next_u32(), "seed {seed}");
        }
    }
}

#[test]
fn derived_tool_seeds_and_their_d20s_are_unchanged() {
    let vectors = vectors();
    for case in vectors["derived"].as_array().unwrap() {
        let canonical = String::from_utf8(json::canonical_bytes(&case["basis"])).unwrap();
        assert_eq!(canonical, case["canonical"].as_str().unwrap());
        let seed = seed_from_basis(&case["basis"]);
        assert_eq!(seed.to_string(), case["seed"].as_str().unwrap());
        let mut rng = DiceStream::from_u64(seed);
        let d20s: Vec<i128> = (0..20).map(|_| rng.randint(1, 20).unwrap()).collect();
        let expected: Vec<i128> =
            case["d20s"].as_array().unwrap().iter().map(|v| i128::from(v.as_i64().unwrap())).collect();
        assert_eq!(d20s, expected, "seed {seed}");
    }
}
