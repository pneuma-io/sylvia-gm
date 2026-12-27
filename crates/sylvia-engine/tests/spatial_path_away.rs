//! The grid `path` query with `away_from`: the farthest place a body reaches from a point.

use serde_json::{json, Value as Json};
use sylvia_base::yaml::{self, Data};
use sylvia_engine::ruleset::validate_effects;
use sylvia_engine::spatial::{admit_spatial_query, admit_spatial_scene, resolve_spatial_query};
use sylvia_engine::spatial::{AdmittedSpatialScene, SpatialEngine};

const CELL: f64 = 5.0;

fn centre(cell: [i64; 2]) -> [f64; 2] {
    cell.map(|at| (at as f64 + 0.5) * CELL)
}

/// A room of `size` cells with the mover in one, posts filling others and hard ground in some.
fn room(size: [i64; 2], mover: [i64; 2], posts: &[[i64; 2]], hard: &[[i64; 2]]) -> AdmittedSpatialScene {
    let body = |id: String, at: [i64; 2]| {
        let [x, y] = centre(at);
        json!({"id": id, "map_id": "room", "position": [x, y, 0],
               "footprint": {"kind": "box", "half_extents": [2, 2]}, "height": 5, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
    };
    let entities: Vec<Json> = std::iter::once(body("mover".into(), mover))
        .chain(posts.iter().enumerate().map(|(index, at)| body(format!("post-{index}"), *at)))
        .collect();
    let terrain: Vec<Json> =
        hard.iter().map(|at| json!({"cell": at, "layer_id": "ground", "cost": 2})).collect();
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "room", "revision": 1,
                "bounds": {"min": [0, 0, 0], "max": [size[0] * 5, size[1] * 5, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "geometry": [], "entities": entities, "zones": [], "terrain": terrain
    }))
    .expect("an admissible scene")
}

/// The mover's `path` query from `start`, with the keys of `end` saying where it leads.
fn query(start: [i64; 2], end: Json, max_steps: i64) -> Json {
    let mut query = json!({"kind": "path", "map_id": "room", "start": start});
    let last = json!({"allow_diagonal": true, "corner_policy": "forbid_cutting", "include_entities": true,
                      "moving_entity_id": "mover", "max_steps": max_steps});
    for part in [end, last] {
        query.as_object_mut().unwrap().extend(part.as_object().unwrap().clone());
    }
    query
}

fn path(scene: &AdmittedSpatialScene, query: &Json) -> Json {
    let query = admit_spatial_query(scene, query).expect("an admissible query");
    Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"))
}

fn away(scene: &AdmittedSpatialScene, start: [i64; 2], from: [f64; 2], max_cost: f64) -> Json {
    path(scene, &query(start, json!({"away_from": from, "max_cost": max_cost}), 10_000))
}

fn distance(cell: &Json, from: [f64; 2]) -> f64 {
    let at = centre([cell[0].as_i64().unwrap(), cell[1].as_i64().unwrap()]);
    (at[0] - from[0]).hypot(at[1] - from[1])
}

#[test]
fn a_body_with_room_to_run_goes_straight_away() {
    let scene = room([40, 20], [10, 10], &[], &[]);
    let ran = away(&scene, [10, 10], centre([9, 10]), 6.0);
    assert_eq!(ran["found"], true, "{ran}");
    assert_eq!(ran["cells"], json!([[10, 10], [11, 10], [12, 10], [13, 10], [14, 10], [15, 10], [16, 10]]));
    assert_eq!(ran["cost"].as_f64(), Some(6.0));
}

#[test]
fn a_cornered_body_stays_until_it_can_get_farther() {
    // Along the wall the fifth cell is the first that is farther from the point than the corner.
    let scene = room([12, 12], [0, 0], &[], &[]);
    let cornered = away(&scene, [0, 0], centre([2, 2]), 4.0);
    assert_eq!((&cornered["found"], &cornered["cells"]), (&json!(true), &json!([[0, 0]])), "{cornered}");
    assert_eq!(cornered["cost"].as_f64(), Some(0.0));
    let past = away(&scene, [0, 0], centre([2, 2]), 5.0);
    assert_eq!(past["cells"].as_array().unwrap().len(), 6, "{past}");
}

#[test]
fn a_body_that_may_never_come_nearer_stays_cornered() {
    let scene = room([12, 12], [0, 0], &[], &[]);
    let ends = |never: bool| {
        let end = json!({"away_from": centre([2, 2]), "max_cost": 9, "never_nearer": never});
        path(&scene, &query([0, 0], end, 10_000))["cells"].as_array().unwrap().len()
    };
    assert_eq!(ends(true), 1);
    assert!(ends(false) > 1);
}

#[test]
fn a_body_without_movement_or_a_way_out_stays() {
    let open = room([12, 12], [5, 5], &[], &[]);
    assert_eq!(away(&open, [5, 5], centre([4, 5]), 0.0)["cells"], json!([[5, 5]]));
    let round: Vec<[i64; 2]> =
        (4..=6).flat_map(|x| (4..=6).map(move |y| [x, y])).filter(|at| *at != [5, 5]).collect();
    let shut_in = room([12, 12], [5, 5], &round, &[]);
    assert_eq!(away(&shut_in, [5, 5], centre([1, 5]), 6.0)["cells"], json!([[5, 5]]));
}

/// No cell the mover can walk to for its movement is farther than the one it is sent to, asked
/// of the ordinary path query for every cell of rooms full of posts and hard ground.
#[test]
fn no_cell_in_reach_is_farther() {
    let mut seed = 7u64;
    let mut dice = |limit: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((seed >> 33) % limit) as i64
    };
    let size = [9, 9];
    let mut moved = 0;
    for _ in 0..40 {
        let mut cells: Vec<[i64; 2]> = (0..9).flat_map(|x| (0..9).map(move |y| [x, y])).collect();
        for last in (1..cells.len()).rev() {
            let other = dice(last as u64 + 1) as usize;
            cells.swap(last, other);
        }
        let (start, from, max_cost) = (cells[0], centre(cells[1]), dice(12) as f64 / 2.0);
        let scene = room(size, start, &cells[2..22], &cells[22..40]);
        let ran = away(&scene, start, from, max_cost);
        let way = ran["cells"].as_array().unwrap();
        let reached = distance(way.last().unwrap(), from);
        let cost = ran["cost"].as_f64().unwrap();
        assert!(cost <= max_cost + 1e-9, "{ran}");
        moved += usize::from(way.len() > 1);
        for goal in &cells {
            let known = path(&scene, &query(start, json!({"goal": goal}), 10_000));
            let Some(price) = known["cost"].as_f64().filter(|price| *price <= max_cost) else { continue };
            let there = distance(&json!(goal), from);
            assert!(there <= reached + 1e-9, "{goal:?} is farther than {ran}");
            if way.last() == Some(&json!(goal)) {
                assert!((price - cost).abs() < 1e-9, "the way there costs {price}: {ran}");
            }
        }
    }
    assert!(moved > 20, "most movers had somewhere to go: {moved}");
}

/// A run along a passage one cell wide, 5 ft creatures all: the mover at `x` feet, flees from the
/// passage's start, and others stand at the given feet, each passable or not.
fn passage(x: f64, max_cost: f64, others: &[(f64, bool)]) -> Json {
    let body = |id: String, x: f64| {
        json!({"id": id, "map_id": "room", "position": [x, 2.5, 0],
               "footprint": {"kind": "circle", "radius": 0.5}, "height": 5, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
    };
    let mut entities = vec![body("mover".into(), x)];
    let mut circles = Vec::new();
    for (index, (at, passable)) in others.iter().enumerate() {
        entities.push(body(format!("other-{index}"), *at));
        circles.push(json!({"entity_id": format!("other-{index}"), "radius": 2.5, "blocking": !passable}));
    }
    let scene = admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "room", "revision": 1, "bounds": {"min": [0, 0, 0], "max": [60, 5, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "geometry": [], "entities": entities, "zones": [], "terrain": []
    }))
    .expect("an admissible scene");
    let bodies: Vec<&Json> = circles.iter().map(|circle| &circle["entity_id"]).collect();
    let asked = query(
        [(x / CELL).floor() as i64, 0],
        json!({"away_from": [0, 2.5], "max_cost": max_cost, "moving_radius": 2.5, "circles": circles,
               "exclude_entity_ids": bodies}),
        10_000,
    );
    path(&scene, &asked)["cells"].clone()
}

#[test]
fn a_body_passes_a_creature_that_lets_it_and_stops_past_it() {
    // The creature at 17.5 ft fills the fourth cell.
    assert_eq!(passage(7.5, 5.0, &[(17.5, true)]), json!([[1, 0], [2, 0], [4, 0], [5, 0], [6, 0]]));
    assert_eq!(passage(7.5, 2.0, &[(17.5, true)]), json!([[1, 0], [2, 0]]), "nobody stops inside another");
    assert_eq!(passage(7.5, 5.0, &[(17.5, false)]), json!([[1, 0], [2, 0]]), "this one bars the way");
    // One that already shares its cell doesn't hold it back.
    assert_eq!(passage(7.5, 2.0, &[(5.0, false)]), json!([[1, 0], [2, 0], [3, 0]]));
}

#[test]
fn a_body_between_cells_runs_its_whole_movement() {
    // Two cells on, the mover touches the creature at 25 ft.
    assert_eq!(passage(10.0, 3.0, &[(25.0, false)]), json!([[2, 0], [3, 0], [4, 0]]));
    assert_eq!(passage(10.0, 3.0, &[]), json!([[2, 0], [3, 0], [4, 0], [5, 0]]));
}

#[test]
fn a_search_cut_short_says_so() {
    let scene = room([40, 40], [20, 20], &[], &[]);
    let cut = path(&scene, &query([20, 20], json!({"away_from": centre([19, 20]), "max_cost": 10}), 5));
    assert_eq!((&cut["found"], &cut["truncated"]), (&json!(false), &json!(true)), "{cut}");
}

#[test]
fn a_path_leads_to_a_goal_or_away_but_not_both() {
    let scene = room([12, 12], [5, 5], &[], &[]);
    for end in [
        json!({}),
        json!({"away_from": [0, 0]}),
        json!({"max_cost": 3}),
        json!({"goal": [1, 1], "max_cost": 3}),
        json!({"goal": [1, 1], "away_from": [0, 0], "max_cost": 3}),
        json!({"away_from": [0, 0], "max_cost": -1}),
        json!({"away_from": [0, 0, 0], "max_cost": 3}),
        json!({"away_from": [0, 0], "max_cost": 3, "moving_radius": 2.5}),
        json!({"away_from": [0, 0], "max_cost": 3, "circles": []}),
        json!({"goal": [1, 1], "moving_radius": 2.5, "circles": []}),
        json!({"goal": [1, 1], "never_nearer": true}),
        json!({"goal": [1, 1], "exclude_entity_ids": []}),
        json!({"away_from": [0, 0], "max_cost": 3, "exclude_entity_ids": ["nobody"]}),
        json!({"away_from": [0, 0], "max_cost": 3, "never_nearer": 1}),
        json!({"away_from": [0, 0], "max_cost": 3, "moving_radius": 2.5,
               "circles": [{"entity_id": "mover", "radius": 2.5, "blocking": true}]}),
    ] {
        assert!(admit_spatial_query(&scene, &query([5, 5], end.clone(), 100)).is_err(), "{end}");
    }
    // An answer is kept with the question it answers, the point and the movement included.
    let mut engine = SpatialEngine::new(&Json::Object(scene.as_payload())).expect("an engine");
    let asked = query([5, 5], json!({"away_from": [0, 0], "max_cost": 3}), 100);
    assert_eq!(engine.query(&asked, None).expect("an answer").as_payload()["found"], true);
}

#[test]
fn the_format_check_reads_both_kinds_of_path() {
    let errors = |end: &str| {
        let step = format!(
            "- spatial_query:\n    scene: state.scene\n    operation: path\n    query:\n      map_id: room\n      \
             start: '{{_start}}'\n{end}      allow_diagonal: true\n      corner_policy: forbid_cutting\n      \
             include_entities: true\n      moving_entity_id: '{{_id}}'\n      max_steps: 100\n  store_as: _way\n"
        );
        let loaded = yaml::load(&step, yaml::Options::default()).expect("YAML");
        let Some(Data::List(effects)) = loaded.to_data().expect("plain data") else { unreachable!("a list") };
        validate_effects("flee", &effects).expect("a check")
    };
    let none: Vec<String> = Vec::new();
    assert_eq!(errors("      goal: [1, 1]\n"), none);
    assert_eq!(errors("      away_from: ['{_x}', 2.5]\n      max_cost: '{_cells}'\n"), none);
    assert_eq!(errors("      away_from: [1, 2]\n      max_cost: 0\n      never_nearer: true\n"), none);
    let spaces = "      moving_radius: '{_radius}'\n      circles: '{_circles}'\n      \
                  exclude_entity_ids: '{_bodies}'\n";
    assert_eq!(errors(&format!("      away_from: '{{_from}}'\n      max_cost: 6\n{spaces}")), none);
    let with_goal = errors(&format!("      goal: [1, 1]\n{spaces}"));
    assert!(!with_goal.is_empty(), "a goal takes no spaces");
    for wrong in [
        "",
        "      goal: [1, 1]\n      max_cost: 2\n",
        "      goal: [1, 1]\n      away_from: [1, 2]\n      max_cost: 2\n",
        "      away_from: [1, 2]\n",
        "      goal: [1, 1]\n      never_nearer: true\n",
        "      goal: [1, 1]\n      exclude_entity_ids: []\n",
        "      away_from: [1, 2]\n      max_cost: 2\n      exclude_entity_ids: 3\n",
        "      away_from: [1, 2]\n      max_cost: 2\n      never_nearer: 3\n",
        "      away_from: [1]\n      max_cost: 2\n",
        "      away_from: [1, 2]\n      max_cost: -2\n",
        "      away_from: [1, 2]\n      max_cost: 2\n      circles: []\n",
        "      away_from: [1, 2]\n      max_cost: 2\n      moving_radius: 0\n      circles: []\n",
    ] {
        assert!(!errors(wrong).is_empty(), "accepted:\n{wrong}");
    }
}
