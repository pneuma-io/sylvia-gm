//! Placement on a lattice: the nearest free place among points a fixed step apart, or the kind
//! of thing that keeps the mover from it.

use serde_json::{json, Value as Json};
use std::collections::HashMap;
use sylvia_engine::exec::context::NestedMode;
use sylvia_engine::exec::{execute_tool, Combat, ExecTool, MemoryStateBridge, ToolHost};
use sylvia_engine::expr::value::{Dict, Value};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_result, admit_spatial_scene, resolve_spatial_query,
    AdmittedSpatialScene,
};
use sylvia_engine::Dice;

/// A 100 by 100 map, 20 high, with bodies 0.8 wide and 6 high at `bodies`: boxes, or
/// round ones for an id that begins with `round`.
fn scene(bodies: &[(&str, [f64; 3])], geometry: &[Json]) -> AdmittedSpatialScene {
    admit_spatial_scene(&board(bodies, geometry)).expect("an admissible scene")
}

/// The same map as a ruleset's state holds it.
fn board(bodies: &[(&str, [f64; 3])], geometry: &[Json]) -> Json {
    let entities: Vec<Json> = bodies
        .iter()
        .map(|(id, position)| {
            let footprint = match id.starts_with("round") {
                true => json!({"kind": "circle", "radius": 0.4}),
                false => json!({"kind": "box", "half_extents": [0.4, 0.4]}),
            };
            json!({"id": id, "map_id": "field", "position": position,
                   "footprint": footprint, "height": 6, "facing": [1, 0],
                   "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
        })
        .collect();
    json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [0, 0, -20], "max": [100, 100, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": -20, "max_elevation": 20}]},
        "geometry": geometry, "entities": entities, "zones": [], "terrain": []
    })
}

fn solid(id: &str, min: [f64; 3], max: [f64; 3]) -> Json {
    json!({"id": id, "map_id": "field", "volume": {"kind": "box", "min": min, "max": max},
           "active": true, "movement": "blocking", "occupies_cells": false, "visibility": "opaque",
           "metadata": {"ground": "yes"},
           "destroyed": {"active": false, "movement": "passable", "visibility": "clear"}})
}

/// The lattice of a space `width` wide on 5 by 5 squares: it always fills whole squares.
fn lattice(width: f64, taken: &[(&str, f64)]) -> Json {
    let taken: Vec<Json> = taken.iter().map(|(id, width)| json!({"entity_id": id, "width": width})).collect();
    let offset = width / 2.0 % 5.0;
    json!({"step": 5, "offset": [offset, offset], "width": width, "reach": 10, "taken": taken})
}

fn ask(scene: &AdmittedSpatialScene, origin: [f64; 3], lattice: Json) -> Json {
    ask_for("mover", scene, origin, lattice, &[])
}

fn ask_for(
    mover: &str,
    scene: &AdmittedSpatialScene,
    origin: [f64; 3],
    lattice: Json,
    left_out: &[&str],
) -> Json {
    let query = json!({"kind": "placement", "map_id": "field", "moving_entity_id": mover, "origin": origin,
        "exclude_entity_ids": left_out, "max_candidates": 100, "lattice": lattice,
        "metadata_filter": {"key": "", "value": "", "missing_matches": true}});
    let query = admit_spatial_query(scene, &query).expect("an admissible query");
    let result = Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"));
    assert_eq!(result, Json::Object(resolve_spatial_query(scene, &query).unwrap()), "the same every time");
    let admitted = admit_spatial_result(scene, &result).expect("an admissible result");
    assert_eq!(Json::Object(admitted.as_payload()), result);
    result
}

fn place(result: &Json) -> [f64; 3] {
    assert_eq!((&result["found"], &result["blocked_by"]), (&json!(true), &Json::Null), "{result}");
    [0, 1, 2].map(|i| result["position"][i].as_f64().unwrap())
}

fn why(result: &Json) -> &str {
    assert_eq!((&result["found"], &result["reason"]), (&json!(false), &json!("no_placement")), "{result}");
    result["blocked_by"].as_str().expect("a reason")
}

const MOVER: (&str, [f64; 3]) = ("mover", [90.0, 90.0, 0.0]);

#[test]
fn a_space_ends_where_it_fills_whole_squares_and_round_numbers_all_go_the_same_way() {
    let scene = scene(&[MOVER], &[]);
    for (width, origin, expected) in [
        (5.0, [50.0, 50.0, 0.0], [52.5, 52.5, 0.0]),
        (5.0, [30.0, 50.0, 0.0], [32.5, 52.5, 0.0]),
        (5.0, [51.0, 48.0, 0.0], [52.5, 47.5, 0.0]),
        (5.0, [52.5, 47.5, 3.0], [52.5, 47.5, 3.0]),
        (10.0, [50.0, 50.0, 0.0], [50.0, 50.0, 0.0]),
        (10.0, [52.5, 52.5, 0.0], [55.0, 55.0, 0.0]),
        (15.0, [50.0, 50.0, 0.0], [52.5, 52.5, 0.0]),
        (20.0, [51.0, 49.0, 0.0], [50.0, 50.0, 0.0]),
    ] {
        assert_eq!(place(&ask(&scene, origin, lattice(width, &[]))), expected, "{width} at {origin:?}");
    }
    // Four small spaces share a square.
    let mut quarter = lattice(5.0, &[]);
    for (key, value) in [("step", json!(2.5)), ("offset", json!([1.25, 1.25])), ("width", json!(2.5))] {
        quarter[key] = value;
    }
    assert_eq!(place(&ask(&scene, [51.0, 53.0, 0.0], quarter)), [51.25, 53.75, 0.0]);
}

#[test]
fn a_tie_goes_towards_the_point_named() {
    let scene = scene(&[MOVER], &[]);
    let mut back = lattice(5.0, &[]);
    back["toward"] = json!([20, 80]);
    assert_eq!(place(&ask(&scene, [50.0, 50.0, 0.0], back)), [47.5, 52.5, 0.0]);
}

#[test]
fn a_taken_space_is_passed_over_and_touching_it_is_free() {
    // The body beside is drawn 0.8 wide; its space is 5, and in the second case 10.
    let scene = scene(&[MOVER, ("beside", [52.5, 52.5, 0.0])], &[]);
    let small = place(&ask(&scene, [50.0, 50.0, 0.0], lattice(5.0, &[("beside", 5.0)])));
    assert_eq!(small, [52.5, 47.5, 0.0]);
    let large = scene_with_large();
    let next = place(&ask(&large, [55.0, 52.5, 0.0], lattice(5.0, &[("beside", 10.0)])));
    assert_eq!(next, [57.5, 52.5, 0.0]);
    // High above it nothing is taken.
    assert_eq!(place(&ask(&scene, [50.0, 50.0, 8.0], lattice(5.0, &[("beside", 5.0)]))), [52.5, 52.5, 8.0]);
}

fn scene_with_large() -> AdmittedSpatialScene {
    scene(&[MOVER, ("beside", [50.0, 50.0, 0.0])], &[])
}

#[test]
fn a_place_is_never_across_a_wall_and_the_reason_is_named() {
    // A wall along x = 50, and the point right against its western face.
    let wall = solid("wall", [50.0, 0.0, 0.0], [51.0, 100.0, 10.0]);
    let walled = scene(&[MOVER, ("beside", [47.5, 47.5, 0.0])], &[wall]);
    let near = ask(&walled, [50.0, 48.0, 0.0], lattice(5.0, &[("beside", 5.0)]));
    assert_eq!(place(&near), [47.5, 52.5, 0.0]);
    let mut short = lattice(5.0, &[]);
    short["reach"] = json!(2.5);
    assert_eq!(why(&ask(&walled, [50.5, 48.0, 0.0], short.clone())), "origin");
    short["taken"] = json!([{"entity_id": "beside", "width": 5}]);
    assert_eq!(why(&ask(&walled, [47.5, 47.5, 0.0], short.clone())), "entity");
    // Two walls leave a lane narrower than the body.
    let lane = scene(
        &[MOVER],
        &[
            solid("west", [40.0, 0.0, 0.0], [47.4, 100.0, 10.0]),
            solid("east", [47.6, 0.0, 0.0], [60.0, 100.0, 10.0]),
        ],
    );
    short["taken"] = json!([]);
    assert_eq!(why(&ask(&lane, [47.5, 47.5, 0.0], short)), "geometry");
}

#[test]
fn two_walls_that_only_touch_at_a_corner_leave_no_way_between_them() {
    // A room to the south-west of (50, 50); its two walls share that corner and nothing else.
    let walls = [
        solid("north", [40.0, 50.0, 0.0], [50.0, 51.0, 10.0]),
        solid("east", [50.0, 40.0, 0.0], [51.0, 50.0, 10.0]),
    ];
    let room = scene(&[MOVER, ("beside", [47.5, 47.5, 0.0])], &walls);
    let beside: &[(&str, f64)] = &[("beside", 5.0)];
    let mut free = lattice(5.0, &[]);
    free["reach"] = json!(4);
    let mut full = lattice(5.0, beside);
    full["reach"] = json!(4);
    let named = |mut query: Json, toward: Option<[f64; 2]>| {
        if let Some(toward) = toward {
            query["toward"] = json!(toward);
        }
        query
    };
    let inside = [49.0, 49.0, 0.0];
    let empty = scene(&[MOVER], &walls);
    assert_eq!(place(&ask(&empty, inside, free.clone())), [47.5, 47.5, 0.0]);
    assert_eq!(why(&ask(&room, inside, full.clone())), "entity", "never the place outside");
    // The corner itself: the side named is the one meant, whichever it is.
    let corner = [50.0, 50.0, 0.0];
    let (here, there) = (Some([42.0, 44.0]), Some([60.0, 57.0]));
    assert_eq!(place(&ask(&empty, corner, named(free.clone(), here))), [47.5, 47.5, 0.0]);
    assert_eq!(why(&ask(&room, corner, named(full.clone(), here))), "entity");
    assert_eq!(place(&ask(&empty, corner, named(free.clone(), there))), [52.5, 52.5, 0.0]);
    // With none named it is on both sides, and the higher coordinates win as they do anywhere.
    assert_eq!(place(&ask(&empty, corner, free)), [52.5, 52.5, 0.0]);
    // A point against one wall, or a way along it, is not between two.
    let along = scene(&[MOVER], &walls[..1]);
    let mut west = lattice(5.0, &[]);
    west["toward"] = json!([20, 50]);
    assert_eq!(place(&ask(&along, [45.0, 50.0, 0.0], west)), [42.5, 47.5, 0.0]);
}

#[test]
fn a_point_inside_something_solid_can_be_led_out_but_not_through_the_next_wall() {
    let pillar = solid("pillar", [16.0, 0.0, 0.0], [30.0, 100.0, 10.0]);
    let wall = solid("wall", [14.9, 0.0, 0.0], [15.1, 100.0, 10.0]);
    let origin = [22.0, 52.5, 0.0];
    let mut out = lattice(5.0, &[]);
    assert_eq!(why(&ask(&scene(&[MOVER], std::slice::from_ref(&pillar)), origin, out.clone())), "origin");
    out["from_inside"] = json!(false);
    assert_eq!(why(&ask(&scene(&[MOVER], std::slice::from_ref(&pillar)), origin, out.clone())), "origin");
    out["from_inside"] = json!(true);
    let led = ask(&scene(&[MOVER], std::slice::from_ref(&pillar)), origin, out.clone());
    assert_eq!((place(&led), &led["distance"]), ([12.5, 52.5, 0.0], &json!(9.5)));
    // A wall on that side leaves the other: 32.5 is a foot farther.
    let mut far = out.clone();
    far["reach"] = json!(11);
    assert_eq!(place(&ask(&scene(&[MOVER], &[pillar, wall]), origin, far)), [32.5, 52.5, 0.0]);
    // It changes nothing for a point that is free.
    assert_eq!(place(&ask(&scene(&[MOVER], &[]), [50.0, 50.0, 0.0], out)), [52.5, 52.5, 0.0]);
}

#[test]
fn the_whole_space_stays_on_the_map() {
    let scene = scene(&[MOVER], &[]);
    assert_eq!(place(&ask(&scene, [0.0, 0.0, 0.0], lattice(20.0, &[]))), [10.0, 10.0, 0.0]);
    let mut near = lattice(20.0, &[]);
    near["reach"] = json!(5);
    assert_eq!(why(&ask(&scene, [1.0, 50.0, 0.0], near)), "bounds");
    assert_eq!(why(&ask(&scene, [-3.0, 50.0, 0.0], lattice(5.0, &[]))), "bounds");
    assert_eq!(why(&ask(&scene, [50.0, 50.0, 18.0], lattice(5.0, &[]))), "bounds");
}

#[test]
fn a_point_on_a_surface_keeps_its_place_on_that_level() {
    // A ledge that ends at x = 51, with the floor far below, and a point near its end.
    let ledge = scene(
        &[MOVER],
        &[
            solid("ledge", [0.0, 0.0, -1.0], [51.0, 100.0, 0.0]),
            solid("floor", [0.0, 0.0, -20.0], [100.0, 100.0, -15.0]),
        ],
    );
    let origin = [50.5, 50.5, 0.0];
    assert_eq!(place(&ask(&ledge, origin, lattice(5.0, &[]))), [52.5, 52.5, 0.0], "any place will do");
    let mut level = lattice(5.0, &[]);
    level["surface"] = json!({"key": "ground", "value": "yes", "missing_matches": false});
    assert_eq!(place(&ask(&ledge, origin, level.clone())), [47.5, 52.5, 0.0]);
    // With nothing under the point itself, a place needs nothing under it either.
    assert_eq!(place(&ask(&ledge, [60.0, 50.5, 0.0], level.clone())), [62.5, 52.5, 0.0]);
    level["reach"] = json!(2.4);
    assert_eq!(why(&ask(&ledge, [50.5, 52.5, 0.0], level)), "surface");
}

#[test]
fn fifteen_bodies_on_one_point_each_get_a_place_of_their_own_in_120_looks() {
    let ids: Vec<String> = (0..15).map(|index| format!("body-{index:02}")).collect();
    let point = [50.0, 50.0, 0.0];
    let mut places: Vec<[f64; 3]> = Vec::new();
    let mut looks = 0;
    for (index, id) in ids.iter().enumerate() {
        // Those not placed yet all stand on the point, and are left out.
        let at = |other: usize| places.get(other).copied().unwrap_or(point);
        let bodies: Vec<(&str, [f64; 3])> =
            ids.iter().enumerate().map(|(other, id)| (id.as_str(), at(other))).collect();
        let taken: Vec<(&str, f64)> = ids[..index].iter().map(|id| (id.as_str(), 5.0)).collect();
        let waiting: Vec<&str> = ids[index + 1..].iter().map(String::as_str).collect();
        let result = ask_for(id, &scene(&bodies, &[]), point, lattice(5.0, &taken), &waiting);
        let found = place(&result);
        assert!(!places.contains(&found), "{id} has a square of its own");
        looks += result["examined"].as_u64().unwrap();
        places.push(found);
    }
    // The nth body passes over the n - 1 places already taken.
    assert_eq!(looks, 120);
}

#[test]
fn a_place_is_as_high_as_asked_and_leaves_out_the_geometry_named() {
    // A beam 8 above part of the nearest square: room for the body, not for one 10 high.
    let beam = solid("beam", [52.6, 50.0, 8.0], [55.0, 55.0, 9.0]);
    let wall = solid("wall", [45.0, 45.0, 0.0], [55.0, 50.0, 10.0]);
    let scene = scene(&[MOVER], &[beam, wall]);
    let origin = [52.0, 51.0, 0.0];
    let mut query = lattice(5.0, &[]);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [52.5, 52.5, 0.0]);
    query["height"] = json!(10);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [47.5, 52.5, 0.0]);
    query["without_geometry"] = json!(["beam"]);
    assert_eq!(place(&ask(&scene, origin, query.clone())), [52.5, 52.5, 0.0]);
    // A point inside a wall that is left out is as good as any other.
    let inside = [52.0, 48.0, 0.0];
    assert_eq!(why(&ask(&scene, inside, query.clone())), "origin");
    query["without_geometry"] = json!(["beam", "wall"]);
    assert_eq!(place(&ask(&scene, inside, query)), [52.5, 47.5, 0.0]);
}

#[test]
fn round_bodies_are_measured_as_round() {
    // One far away changes nothing, and neither does one that fills a farther square.
    let around = [MOVER, ("round", [20.0, 80.0, 0.0]), ("round-far", [10.0, 10.0, 0.0])];
    let clear = scene(&[&around[..], &[("round-beside", [52.5, 47.5, 0.0])]].concat(), &[]);
    let near = [("round-beside", [52.5, 47.5, 0.0]), ("round-near", [52.5, 52.5, 0.0])];
    let blocked = scene(&[&around[..], &near].concat(), &[]);
    let origin = [50.5, 50.5, 0.0];
    for mover in ["mover", "round"] {
        let ask = |scene| ask_for(mover, scene, origin, lattice(5.0, &[]), &[]);
        assert_eq!(place(&ask(&clear)), [52.5, 52.5, 0.0], "{mover}");
        // Round bodies fill the two nearest squares.
        assert_eq!(place(&ask(&blocked)), [47.5, 52.5, 0.0], "{mover}");
    }
}

#[test]
fn the_search_is_bounded_and_a_malformed_lattice_is_refused() {
    let scene = scene(&[MOVER, ("beside", [52.5, 52.5, 0.0])], &[]);
    let mut wide = lattice(5.0, &[]);
    wide["reach"] = json!(1000);
    let result = ask(&scene, [50.0, 50.0, 0.0], wide);
    assert_eq!(
        (&result["supported"], &result["reason"], &result["examined"], &result["blocked_by"]),
        (&json!(false), &json!("candidate_limit"), &json!(0), &json!("places"))
    );
    let mut near = lattice(5.0, &[]);
    near["reach"] = json!(2);
    assert_eq!(why(&ask(&scene, [50.0, 50.0, 0.0], near.clone())), "reach");
    near["reach"] = json!(0);
    assert_eq!(place(&ask(&scene, [42.5, 42.5, 0.0], near)), [42.5, 42.5, 0.0]);
    let refused = |change: &dyn Fn(&mut Json)| {
        let mut query = json!({"kind": "placement", "map_id": "field", "moving_entity_id": "mover",
            "origin": [50, 50, 0], "exclude_entity_ids": [], "max_candidates": 100,
            "metadata_filter": {"key": "", "value": "", "missing_matches": true},
            "lattice": lattice(5.0, &[("beside", 5.0)])});
        change(&mut query);
        admit_spatial_query(&scene, &query).is_err()
    };
    assert!(!refused(&|_| ()));
    assert!(refused(&|query| query["lattice"]["step"] = json!(0)));
    assert!(refused(&|query| query["lattice"]["width"] = json!(-5)));
    assert!(refused(&|query| query["lattice"]["reach"] = json!("far")));
    assert!(refused(&|query| query["lattice"]["extra"] = json!(1)));
    assert!(refused(&|query| query["lattice"]["height"] = json!(0)));
    assert!(refused(&|query| query["lattice"]["from_inside"] = json!("yes")));
    assert!(refused(&|query| query["lattice"]["without_geometry"] = json!("wall")));
    assert!(refused(&|query| query["lattice"]["taken"] = json!([{"entity_id": "mover", "width": 5}])));
    assert!(refused(&|query| query["lattice"]["taken"] = json!([{"entity_id": "nobody", "width": 5}])));
    assert!(refused(&|query| {
        query["reference_face"] = json!({"target": {"kind": "entity", "id": "beside"}, "face": "east"});
    }));
}

/// A ruleset with one tool: a game of counters on a board of tiles.
struct Board {
    tools: HashMap<String, ExecTool>,
    nothing: Value,
}

impl ToolHost for Board {
    fn tool(&self, name: &str) -> Option<&ExecTool> {
        self.tools.get(name)
    }
    fn ruleset_config(&self) -> &Value {
        &self.nothing
    }
    fn definitions(&self) -> &Value {
        &self.nothing
    }
}

/// The step that asks for a counter's place, its `lattice` as given.
fn asks(lattice: &Json) -> Json {
    json!([{"spatial_query": {"scene": "state.board", "operation": "placement", "query": {
        "map_id": "field", "moving_entity_id": "{counter}", "origin": "{point}", "max_candidates": 100,
        "exclude_entity_ids": [], "metadata_filter": {"key": "", "value": "", "missing_matches": true},
        "lattice": lattice,
    }}, "store_as": "_place"}])
}

/// What the Ruleset check says of a tool that asks with this `lattice`.
fn findings(lattice: &Json) -> Vec<String> {
    let effects = sylvia_base::yaml::load(&asks(lattice).to_string(), sylvia_base::yaml::Options::default())
        .expect("JSON is YAML")
        .to_data()
        .expect("not recursive")
        .expect("a list");
    let sylvia_base::yaml::Data::List(effects) = effects else { panic!("a list") };
    sylvia_engine::ruleset::validate_effects("set_down", &effects).expect("checked").into_iter().collect()
}

#[test]
fn a_ruleset_asks_with_templates_and_the_check_reports_a_malformed_lattice() {
    let written = json!({"step": "{tile}", "offset": ["{half}", 2.5], "width": 5, "reach": "{far}",
        "taken": "{others}", "toward": "{home}", "height": "{tall}", "without_geometry": ["{hidden}"]});
    assert_eq!(findings(&written), Vec::<String>::new());
    let board = board(&[MOVER, ("beside", [52.5, 52.5, 0.0])], &[]);
    let values = json!({"tiles.state": {"board": board}});
    let Value::Dict(values) = Value::from_json(&values) else { unreachable!("an object") };
    let mut bridge = MemoryStateBridge::new("tiles", &values, None).expect("a bridge over the board");
    let tool = ExecTool {
        name: "set_down".into(),
        parameters: Vec::new(),
        pre_conditions: Value::None,
        effects: Value::from_json(&asks(&written)),
        range: Value::None,
        spends: None,
        refuses_failed_values: false,
    };
    let host = Board { tools: HashMap::from([("set_down".to_owned(), tool)]), nothing: Value::None };
    let given = json!({"counter": "mover", "point": [50, 50, 0], "tile": 5, "half": 2.5, "far": 10,
        "others": [{"entity_id": "beside", "width": 5}], "home": [80, 20], "tall": 6, "hidden": "unknown"});
    let Value::Dict(given) = Value::from_json(&given) else { unreachable!("an object") };
    let result = execute_tool(
        "set_down",
        &given,
        &host,
        Some(&mut bridge),
        Combat::Own(Default::default()),
        None,
        &mut Dice::new(),
        None,
        None,
        NestedMode::Package,
    )
    .expect("the tool runs");
    assert!(result.success, "{:?}", result.error);
    let Some(Value::Dict(answer)) = result.context.get("_place") else { panic!("an answer") };
    let position = answer.get("position").and_then(Value::sequence).expect("a position");
    assert_eq!([position[0].repr(), position[1].repr()], ["52.5", "47.5"]);
    assert_eq!(answer.get("blocked_by").expect("a word").repr(), "None");

    assert_eq!(findings(&json!("{lattice}")), Vec::<String>::new());
    let mut still = lattice(5.0, &[]);
    still["reach"] = json!(0);
    assert_eq!(findings(&still), Vec::<String>::new());
    for (key, value) in [
        ("step", json!(0)),
        ("width", json!("wide")),
        ("reach", json!(-1)),
        ("offset", json!([1])),
        ("taken", json!([{"entity_id": "beside"}])),
        ("toward", json!([1, 2, 3])),
        ("surface", json!("ground")),
        ("height", json!(0)),
        ("without_geometry", json!("wall")),
        ("from_inside", json!("maybe")),
        ("extra", json!(1)),
    ] {
        let mut wrong = lattice(5.0, &[]);
        wrong[key] = value;
        let found = findings(&wrong);
        assert!(found.iter().any(|line| line.contains("lattice is invalid")), "{key}: {found:?}");
    }
}
