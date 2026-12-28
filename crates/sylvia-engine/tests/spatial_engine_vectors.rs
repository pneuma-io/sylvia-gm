//! Compare sylvia_engine::spatial's engine resolvers with the frozen Python
//! (`spatial._engine._resolve_*`), on this platform.
//!
//! Regenerate with `tests/vectors/generate_spatial_engine_vectors.py` on each platform (needs the
//! snapshot's Python): Windows writes `spatial_engine_vectors.windows.json`, Linux
//! `spatial_engine_vectors.linux.json`. `math.cos`, `math.sin` and `math.atan2` are the platform
//! C library's on both sides, so the two recordings may differ.
//!
//! Larger records are kept as `{key}_sha256`: the SHA-256 of Python's compact JSON in its own
//! key order, which `json::dumps(.., Dump::WIRE)` reproduces. Every tenth engine case keeps its
//! whole result.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

#[cfg(windows)]
const VECTORS: &str = include_str!("vectors/spatial_engine_vectors.windows.json");
#[cfg(not(windows))]
const VECTORS: &str = include_str!("vectors/spatial_engine_vectors.linux.json");

/// `record` with `key` replaced by `{key}_sha256` wherever the wanted record holds a hash.
fn hashed_like(mut record: Json, wanted: &Json, key: &str) -> Json {
    let hash_key = format!("{key}_sha256");
    if wanted.get(&hash_key).is_some() {
        if let Some(fields) = record.as_object_mut() {
            if let Some(value) = fields.shift_remove(key) {
                let text = sylvia_base::json::dumps(&value, sylvia_base::json::Dump::WIRE);
                let digest: String =
                    sylvia_base::hash::sha256(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                fields.insert(hash_key, Json::String(digest));
            }
        }
    }
    record
}

/// Cases where circle bodies only touch, by less than the engine's touch tolerance, and 0.4.1's
/// recorded answer counts an overlap (port difference D61): the engine's answer, as a result hash.
/// Moves of 1e-9 to 1e-6 starting 5e-14 inside a body and leaving it are the same answer as
/// case 947's, which only touches; a route ending 3e-12 into a passable body doesn't pass it.
const TOUCHING: [(usize, &str); 4] = [
    (950, "f89e7b32533d8849c918aea208c9984ab1c1b7902a6708d1f776a8e0ae550eab"),
    (953, "f89e7b32533d8849c918aea208c9984ab1c1b7902a6708d1f776a8e0ae550eab"),
    (956, "f89e7b32533d8849c918aea208c9984ab1c1b7902a6708d1f776a8e0ae550eab"),
    (8906, "c3fb4ef9c7622063b912152511a8fd851cebc2fbd3100a77ea633df346c5ba17"),
];

/// 0.4.1 searched for a way to a goal nothing can stand on; the engine now says "no way" after the
/// direct leg alone (difference `a-fallen-creature-is-walked-round`). Whether 0.4.1's search ran
/// out, where `wanted`'s `key` is that same answer after one: the same in all but how many legs
/// it tried and whether it ran out.
fn searched_for_the_same(actual: &Json, wanted: &Json, key: &str, maximum: i64) -> Option<bool> {
    let result = &actual[key];
    if result["found"] != json!(false) || result["tests"] != json!(1) {
        return None;
    }
    [false, true].into_iter().find(|ran_out| {
        (1..=maximum).any(|tests| {
            let mut searched = actual.clone();
            searched[key]["tests"] = json!(tests);
            searched[key]["truncated"] = json!(ran_out);
            same(&hashed_like(searched, wanted, key), wanted)
        })
    })
}

/// How many recorded searches for such a goal ended with "no way", and how many ran out.
#[derive(Debug, Default, PartialEq)]
struct NotSearched {
    no_way: usize,
    ran_out: usize,
}

impl NotSearched {
    fn count(&mut self, ran_out: bool) {
        *(if ran_out { &mut self.ran_out } else { &mut self.no_way }) += 1;
    }
}

/// 0.4.1 held a body that already stood in something solid there for good; the engine now lets it come
/// out (difference `a-way-out-of-a-solid`). Whether that is all that is new in `result`. A sweep's
/// answer is the recorded one again once the solids the body begins in are put back among its
/// blockers. A route's recorded answer is "no way", from a body that begins in something solid.
fn only_comes_out(
    scene: &AdmittedSpatialScene,
    query: &Json,
    result: &Json,
    wanted: &Json,
    key: &str,
) -> bool {
    let mut entities = scene.payload()["entities"].as_array().unwrap().iter();
    let mover = entities.find(|entity| entity["id"] == query["moving_entity_id"]).unwrap();
    let route = query["kind"] == json!("circle_route");
    let on_the_spot = json!({
        "kind": "sweep", "map_id": query["map_id"], "moving_entity_id": query["moving_entity_id"],
        "destination": mover["position"], "include_entities": !route && query["include_entities"] == json!(true),
        "exclude_entity_ids": query.get("exclude_entity_ids").unwrap_or(&json!([])),
        "metadata_filter": query["metadata_filter"]
    });
    let on_the_spot = resolve_spatial_query(scene, &admit_spatial_query(scene, &on_the_spot).unwrap());
    let begins_in = on_the_spot.unwrap()["blockers"].as_array().unwrap().clone();
    if begins_in.is_empty() {
        return false;
    }
    let mut before = result.clone();
    let recorded = |before: &Json| same(&hashed_like(json!({key: before}), wanted, key), wanted);
    if route {
        (before["found"], before["points"], before["distance"]) = (json!(false), json!([]), json!(null));
        return [false, true].iter().any(|ran_out| {
            before["truncated"] = json!(ran_out);
            (0..=query["max_tests"].as_i64().unwrap()).any(|tests| {
                before["tests"] = json!(tests);
                recorded(&before)
            })
        });
    }
    let blockers = before["blockers"].as_array_mut().unwrap();
    blockers.extend(begins_in.into_iter().filter(|solid| !blockers.contains(solid)).collect::<Vec<_>>());
    blockers.sort_by_key(|solid| (solid["kind"].to_string(), solid["id"].to_string()));
    (before["clear"], before["reason"]) = (json!(false), json!("blocked"));
    recorded(&before)
}

#[test]
fn engine_resolves_as_python() {
    let vectors: Json = serde_json::from_str(VECTORS).expect("valid JSON");
    let scenes: Vec<_> = vectors["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scene| admit_spatial_scene(scene).expect("an admissible scene"))
        .collect();
    let cases = vectors["cases"].as_array().unwrap();
    assert!(cases.len() >= 7000);
    let (mut failures, mut not_searched) = (Vec::new(), NotSearched::default());
    let mut come_out = [0; 2];
    for (index, case) in cases.iter().enumerate() {
        let scene = &scenes[case["scene"].as_u64().unwrap() as usize];
        let query = admit_spatial_query(scene, &case["query"]).expect("an admissible query");
        let actual = match resolve_spatial_query(scene, &query) {
            Ok(result) => json!({"result": result}),
            Err(error) => {
                json!({"error": ["SpatialValidationError", error.to_string(), error.code, error.path]})
            }
        };
        let mut wanted = case.clone();
        let fields = wanted.as_object_mut().unwrap();
        fields.shift_remove("scene");
        fields.shift_remove("query");
        if let Some((_, hash)) = TOUCHING.iter().find(|(case, _)| *case == index) {
            let python = hashed_like(wanted.clone(), &json!({"result_sha256": ""}), "result");
            let actual = hashed_like(actual, &json!({"result_sha256": ""}), "result");
            assert_ne!(actual, python, "case {index} now resolves as Python: take it out of TOUCHING");
            assert_eq!(actual, json!({"result_sha256": hash}), "case {index}");
            continue;
        }
        let hashed = hashed_like(actual.clone(), &wanted, "result");
        if case["query"]["kind"] == json!("circle_route") && !same(&hashed, &wanted) {
            let maximum = case["query"]["max_tests"].as_i64().unwrap();
            if let Some(ran_out) = searched_for_the_same(&actual, &wanted, "result", maximum) {
                not_searched.count(ran_out);
                continue;
            }
        }
        let (kind, result) = (&case["query"]["kind"], &actual["result"]);
        if (*kind == json!("sweep") || *kind == json!("circle_route"))
            && result.is_object()
            && !same(&hashed, &wanted)
            && only_comes_out(scene, &case["query"], result, &wanted, "result")
        {
            come_out[usize::from(*kind == json!("circle_route"))] += 1;
            continue;
        }
        let (actual, wanted) =
            (serde_json::to_string(&hashed).unwrap(), serde_json::to_string(&wanted).unwrap());
        if actual != wanted {
            failures.push(format!(
                "case {index} ({}): {}\n  python {}\n  rust   {}",
                case["query"]["kind"],
                case["query"],
                &wanted[..wanted.len().min(900)],
                &actual[..actual.len().min(900)]
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(4)]
    );
    assert_eq!(not_searched, NotSearched { no_way: 293, ran_out: 213 });
    assert_eq!(come_out, [73, 43], "sweeps and routes that come out of something solid");
}

fn error_record(error: &sylvia_engine::spatial::SpatialError) -> Json {
    match error {
        sylvia_engine::spatial::SpatialError::Validation(error) => {
            json!({"error": ["SpatialValidationError", error.to_string(), error.code, error.path]})
        }
        sylvia_engine::spatial::SpatialError::Uncaught { error_type, message } => {
            json!({"error": [error_type, message]})
        }
    }
}

/// Text comparison: key order counts.
fn same(actual: &Json, wanted: &Json) -> bool {
    serde_json::to_string(actual).unwrap() == serde_json::to_string(wanted).unwrap()
}

#[test]
fn results_admit_as_python() {
    use sylvia_engine::spatial::admit_spatial_result;
    let vectors: Json = serde_json::from_str(VECTORS).expect("valid JSON");
    let scenes: Vec<_> = vectors["scenes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|scene| admit_spatial_scene(scene).unwrap())
        .collect();
    let engine_cases = vectors["cases"].as_array().unwrap();
    let cases = vectors["results"].as_array().unwrap();
    assert!(cases.len() > 2500);
    let mut failures = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        let scene = &scenes[case["scene"].as_u64().unwrap() as usize];
        // An engine result admitted as it is names its case, whose result is kept whole.
        let input = match case.get("case").and_then(Json::as_u64) {
            Some(number) => &engine_cases[number as usize]["result"],
            None => &case["input"],
        };
        let actual = match admit_spatial_result(scene, input) {
            Ok(result) => {
                json!({"payload": result.as_payload(), "kind": result.kind, "snapshot_id": result.snapshot_id})
            }
            Err(error) => error_record(&error),
        };
        let mut wanted = case.clone();
        let fields = wanted.as_object_mut().unwrap();
        for key in ["scene", "input", "case"] {
            fields.shift_remove(key);
        }
        let actual = hashed_like(actual, &wanted, "payload");
        if !same(&actual, &wanted) {
            failures.push(format!("result {index}\n  python {wanted}\n  rust   {actual}"));
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(4)]
    );
}

#[test]
fn engine_sessions_run_as_python() {
    use sylvia_engine::spatial::SpatialEngine;
    let vectors: Json = serde_json::from_str(VECTORS).expect("valid JSON");
    let (mut failures, mut not_searched) = (Vec::new(), NotSearched::default());
    for (number, session) in vectors["sessions"].as_array().unwrap().iter().enumerate() {
        let base = &vectors["scenes"][session["scene"].as_u64().unwrap() as usize];
        let mut engine = SpatialEngine::new(base).expect("an admissible scene");
        let mut snapshots = vec![engine.snapshot().clone()];
        for (index, step) in session["steps"].as_array().unwrap().iter().enumerate() {
            let (actual, mut wanted) = if let Some(replacement) = step.get("replace") {
                let actual = match engine.replace_scene(replacement) {
                    Ok(admitted) => {
                        snapshots.push(admitted.clone());
                        json!({"snapshot_id": admitted.snapshot_id})
                    }
                    Err(error) => error_record(&error),
                };
                (actual, step.clone())
            } else {
                let snapshot = step["snapshot"].as_u64().map(|i| snapshots[i as usize].clone());
                let actual = match engine.query(&step["query"], snapshot.as_ref()) {
                    Ok(result) => json!({"payload": result.as_payload()}),
                    Err(error) => error_record(&error),
                };
                (actual, step.clone())
            };
            let fields = wanted.as_object_mut().unwrap();
            for key in ["replace", "query", "snapshot"] {
                fields.shift_remove(key);
            }
            let hashed = hashed_like(actual.clone(), &wanted, "payload");
            if step["query"]["kind"] == json!("circle_route") && !same(&hashed, &wanted) {
                let maximum = step["query"]["max_tests"].as_i64().unwrap();
                if let Some(ran_out) = searched_for_the_same(&actual, &wanted, "payload", maximum) {
                    not_searched.count(ran_out);
                    continue;
                }
            }
            let actual = hashed;
            if !same(&actual, &wanted) {
                failures.push(format!("session {number} step {index}\n  python {wanted}\n  rust   {actual}"));
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(4)]
    );
    assert_eq!(not_searched, NotSearched { no_way: 0, ran_out: 5 });
}
