//! Property tests of spatial admission and resolution on generated queries: the recorded engine
//! queries with one value nudged, replaced or removed somewhere inside them. Admission and resolution
//! never panic, an admitted query admits again unchanged, and a resolved result admits as the
//! query's kind and then again unchanged. Admission rescales a prism's direction and up vectors,
//! and rescaling a rescaled vector can move its last bits, so floats compare within 1e-12.

use proptest::prelude::*;
use serde_json::Value as Json;
use std::sync::OnceLock;
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_result, admit_spatial_scene, resolve_spatial_query,
    AdmittedSpatialScene,
};

#[cfg(windows)]
const VECTORS: &str = include_str!("vectors/spatial_engine_vectors.windows.json");
#[cfg(not(windows))]
const VECTORS: &str = include_str!("vectors/spatial_engine_vectors.linux.json");

struct Recorded {
    scenes: Vec<AdmittedSpatialScene>,
    queries: Vec<(usize, Json)>,
}

fn recorded() -> &'static Recorded {
    static RECORDED: OnceLock<Recorded> = OnceLock::new();
    RECORDED.get_or_init(|| {
        let vectors: Json = serde_json::from_str(VECTORS).expect("valid JSON");
        let scenes = vectors["scenes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|scene| admit_spatial_scene(scene).expect("an admissible scene"))
            .collect();
        let queries = vectors["cases"]
            .as_array()
            .unwrap()
            .iter()
            .map(|case| (case["scene"].as_u64().unwrap() as usize, case["query"].clone()))
            .collect();
        Recorded { scenes, queries }
    })
}

fn leaf() -> impl Strategy<Value = Json> {
    prop_oneof![
        Just(Json::Null),
        any::<bool>().prop_map(Json::from),
        (-3i64..=3).prop_map(Json::from),
        prop::sample::select(vec![i64::MIN, i64::MAX, 4096, 16385, 100_001]).prop_map(Json::from),
        prop::sample::select(vec![0.0, -0.0, 0.5, -1.5, 1e-7, 1e308, -1e308, 2.5e6]).prop_map(Json::from),
        prop::sample::select(vec![
            "",
            "a",
            "ray",
            "area",
            "sweep",
            "geometry",
            "entity",
            "zone",
            "zones",
            "entities",
            "box",
            "cylinder",
            "prism",
            "sphere",
            "cone",
            "north",
            "forbid_cutting",
        ])
        .prop_map(Json::from),
    ]
}

#[derive(Debug, Clone)]
enum Change {
    /// A number scaled and shifted, or a flag flipped; anything else kept.
    Nudge(f64, f64),
    Set(Json),
    Remove,
}

fn change() -> impl Strategy<Value = Change> {
    let value = prop_oneof![
        3 => leaf(),
        1 => prop::collection::vec(leaf(), 0..4).prop_map(Json::Array),
        1 => prop::collection::vec(("[a-z_]{1,8}", leaf()), 0..3)
            .prop_map(|fields| Json::Object(fields.into_iter().collect())),
    ];
    let factor = prop::sample::select(vec![1.0, 1.0, 0.5, 2.0, -1.0, 0.0]);
    let offset = prop::sample::select(vec![0.0, 1.0, -1.0, 0.25, -0.5, 3.0, 64.0]);
    prop_oneof![
        6 => (factor, offset).prop_map(|(factor, offset)| Change::Nudge(factor, offset)),
        2 => value.prop_map(Change::Set),
        1 => Just(Change::Remove),
    ]
}

fn nudged(value: &Json, factor: f64, offset: f64) -> Json {
    match value {
        Json::Bool(flag) => Json::from(!flag),
        Json::Number(number) => match number.as_i64() {
            Some(int) => Json::from(int.saturating_mul(factor as i64).saturating_add(offset as i64)),
            None => Json::from(number.as_f64().unwrap() * factor + offset),
        },
        other => other.clone(),
    }
}

/// Applies the change to the value the steps lead to: each step picks a child of an object or
/// array, and the walk stops at the last step or a scalar.
fn edit(value: &mut Json, steps: &[usize], change: Change) {
    match (value, steps.split_first()) {
        (Json::Object(map), Some((&step, rest))) if !map.is_empty() => {
            let key = map.keys().nth(step % map.len()).unwrap().clone();
            if rest.is_empty() || !matches!(map[&key], Json::Object(_) | Json::Array(_)) {
                match change {
                    Change::Nudge(factor, offset) => {
                        let new = nudged(&map[&key], factor, offset);
                        map.insert(key, new);
                    }
                    Change::Set(new) => drop(map.insert(key, new)),
                    Change::Remove => drop(map.shift_remove(&key)),
                }
            } else {
                edit(map.get_mut(&key).unwrap(), rest, change);
            }
        }
        (Json::Array(items), Some((&step, rest))) if !items.is_empty() => {
            let index = step % items.len();
            if rest.is_empty() || !matches!(items[index], Json::Object(_) | Json::Array(_)) {
                match change {
                    Change::Nudge(factor, offset) => items[index] = nudged(&items[index], factor, offset),
                    Change::Set(new) => items[index] = new,
                    Change::Remove => drop(items.remove(index)),
                }
            } else {
                edit(&mut items[index], rest, change);
            }
        }
        (value, _) => match change {
            Change::Nudge(factor, offset) => *value = nudged(value, factor, offset),
            Change::Set(new) => *value = new,
            Change::Remove => {}
        },
    }
}

fn edited_query() -> impl Strategy<Value = (usize, Json)> {
    let count = recorded().queries.len();
    (0..count, prop::collection::vec(any::<usize>(), 1..5), change()).prop_map(|(index, steps, change)| {
        let (scene, mut query) = recorded().queries[index].clone();
        edit(&mut query, &steps, change);
        (scene, query)
    })
}

/// Equal, except that floats need only agree to 1e-12 of their size.
fn close(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) if x.is_f64() && y.is_f64() => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-12 * x.abs().max(y.abs()).max(1.0)
        }
        (Json::Array(xs), Json::Array(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| close(x, y))
        }
        (Json::Object(xs), Json::Object(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|((kx, x), (ky, y))| kx == ky && close(x, y))
        }
        _ => a == b,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2_000, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn admitted_queries_admit_again_unchanged((scene, query) in edited_query()) {
        let scene = &recorded().scenes[scene];
        if let Ok(admitted) = admit_spatial_query(scene, &query) {
            let again = admit_spatial_query(scene, &Json::Object(admitted.as_payload())).expect("admits again");
            prop_assert_eq!((again.kind, &again.map_id), (admitted.kind, &admitted.map_id));
            let (first, second) = (Json::Object(admitted.as_payload()), Json::Object(again.as_payload()));
            prop_assert!(close(&first, &second), "{first} became {second}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 300, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn resolved_results_admit_again_unchanged((scene, query) in edited_query()) {
        let scene = &recorded().scenes[scene];
        if let Ok(admitted) = admit_spatial_query(scene, &query) {
            if let Ok(resolved) = resolve_spatial_query(scene, &admitted) {
                let result = admit_spatial_result(scene, &Json::Object(resolved)).expect("a resolved result admits");
                prop_assert_eq!(result.kind, admitted.kind);
                let again = admit_spatial_result(scene, &Json::Object(result.as_payload())).expect("admits again");
                prop_assert_eq!((again.kind, &again.snapshot_id), (result.kind, &result.snapshot_id));
                let (first, second) = (Json::Object(result.as_payload()), Json::Object(again.as_payload()));
                prop_assert!(close(&first, &second), "{first} became {second}");
            }
        }
    }
}
