//! A body that already overlaps something solid can always come out of it, on its own side: over open
//! floor, never deeper in, never through it and never out on the other side of a wall.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{
    admit_spatial_query, admit_spatial_scene, resolve_spatial_query, AdmittedSpatialScene,
};

fn solid(id: &str, shape: Json) -> Json {
    json!({"id": id, "map_id": "room", "shape": shape, "movement": "blocking", "visibility": "opaque",
           "active": true, "metadata": {}})
}

fn block(id: &str, min: [f64; 3], max: [f64; 3]) -> Json {
    solid(id, json!({"kind": "box", "min": min, "max": max}))
}

fn post(id: &str, center: [f64; 3], radius: f64) -> Json {
    solid(id, json!({"kind": "cylinder", "center": center, "radius": radius, "height": 8}))
}

const SQUARE: &str = "box";
const ROUND: &str = "circle";

/// A 40 by 40 ft room with one creature, 5 ft wide and 6 ft high, and what is solid in it.
fn room(body: &str, at: [f64; 3], solids: &[Json]) -> AdmittedSpatialScene {
    let footprint = if body == ROUND {
        json!({"kind": "circle", "radius": 2.5})
    } else {
        json!({"kind": "box", "half_extents": [2.5, 2.5]})
    };
    admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "room", "revision": 1, "bounds": {"min": [0, 0, -5], "max": [40, 40, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                "layers": [{"id": "ground", "min_elevation": -5, "max_elevation": 20}]},
        "geometry": solids,
        "entities": [{"id": "mover", "map_id": "room", "position": at, "footprint": footprint, "height": 6,
                      "facing": [1, 0], "active": true, "movement": "blocking", "visibility": "opaque",
                      "metadata": {}}],
        "zones": [], "terrain": []
    }))
    .expect("an admissible scene")
}

fn resolve(scene: &AdmittedSpatialScene, query: Json) -> Json {
    let query = admit_spatial_query(scene, &query).expect("an admissible query");
    Json::Object(resolve_spatial_query(scene, &query).expect("a resolved query"))
}

fn sweep(scene: &AdmittedSpatialScene, to: [f64; 3]) -> Json {
    resolve(
        scene,
        json!({"kind": "sweep", "map_id": "room", "moving_entity_id": "mover", "destination": to,
               "include_entities": false}),
    )
}

fn open(scene: &AdmittedSpatialScene, to: [f64; 3]) -> bool {
    sweep(scene, to)["clear"] == json!(true)
}

/// Asserts which ways are open from where the creature is: each a point and whether it can go there.
fn ways(what: &str, scene: &AdmittedSpatialScene, expected: &[([f64; 3], bool)]) {
    for (to, may) in expected {
        let answer = sweep(scene, *to);
        assert_eq!(answer["clear"], json!(may), "{what}, to {to:?}: {answer}");
    }
}

/// A lever a foot wide, drawn a foot into where the creature stands.
fn lever() -> Json {
    block("lever", [19.0, 22.0, 0.0], [20.0, 23.0, 4.0])
}

#[test]
fn a_creature_a_foot_into_a_lever_can_walk_away_from_it_and_not_through_it() {
    for body in [SQUARE, ROUND] {
        let scene = room(body, [17.5, 22.5, 0.0], &[lever()]);
        ways(
            body,
            &scene,
            &[
                ([12.5, 22.5, 0.0], true),
                ([7.5, 32.5, 0.0], true),
                ([7.5, 12.5, 0.0], true),
                // Along it.
                ([17.5, 32.5, 0.0], true),
                ([17.5, 12.5, 0.0], true),
                // Deeper into it, and through it.
                ([18.0, 22.5, 0.0], false),
                ([27.5, 22.5, 0.0], false),
                ([27.5, 32.5, 0.0], false),
            ],
        );
        let answer = sweep(&scene, [27.5, 22.5, 0.0]);
        assert_eq!(answer["blockers"], json!([{"kind": "geometry", "id": "lever"}]), "{body}");
    }
}

#[test]
fn where_it_stands_is_still_no_place_that_fits() {
    let inside = room(SQUARE, [17.5, 22.5, 0.0], &[lever()]);
    assert!(!open(&inside, [17.5, 22.5, 0.0]));
    let outside = room(SQUARE, [1.0, 20.0, 0.0], &[]);
    assert!(!open(&outside, [1.0, 20.0, 0.0]));
}

#[test]
fn a_chest_and_a_post_beside_a_creature_leave_it_the_open_floor() {
    let chest = block("chest", [19.5, 19.0, 0.0], [22.5, 21.0, 2.0]);
    let scene = room(SQUARE, [17.5, 20.0, 0.0], &[chest]);
    ways(
        "a chest",
        &scene,
        &[([10.0, 20.0, 0.0], true), ([10.0, 30.0, 0.0], true), ([25.0, 20.0, 0.0], false)],
    );
    for body in [SQUARE, ROUND] {
        let scene = room(body, [17.5, 20.0, 0.0], &[post("post", [20.0, 20.0, 0.0], 0.5)]);
        ways(
            "a post",
            &scene,
            &[
                ([10.0, 20.0, 0.0], true),
                ([17.5, 30.0, 0.0], true),
                ([17.5, 10.0, 0.0], true),
                ([25.0, 20.0, 0.0], false),
                ([25.0, 23.0, 0.0], false),
            ],
        );
    }
}

#[test]
fn a_creature_half_in_a_wall_comes_out_on_its_own_side_only() {
    // The wall is 1 ft thick and reaches across the room.
    let wall = || block("wall", [20.0, 0.0, 0.0], [21.0, 40.0, 10.0]);
    // Its middle a foot off the wall, then inside it: nearer one side, and nearer the other.
    for (x, own, other) in [(19.0, 10.0, 30.0), (20.3, 10.0, 30.0), (20.7, 30.0, 10.0), (22.0, 30.0, 10.0)] {
        for body in [SQUARE, ROUND] {
            let scene = room(body, [x, 20.0, 0.0], &[wall()]);
            ways(
                &format!("{body} at {x}"),
                &scene,
                &[
                    ([own, 20.0, 0.0], true),
                    ([own, 30.0, 0.0], true),
                    ([other, 20.0, 0.0], false),
                    ([other, 30.0, 0.0], false),
                ],
            );
        }
    }
    // Inside, the length of the wall is no way out.
    assert!(!open(&room(SQUARE, [20.3, 20.0, 0.0], &[wall()]), [20.3, 30.0, 0.0]));
}

#[test]
fn right_in_the_middle_the_side_is_the_same_every_time() {
    let wall = block("wall", [20.0, 0.0, 0.0], [21.0, 40.0, 10.0]);
    let across = block("wall", [0.0, 20.0, 0.0], [40.0, 21.0, 10.0]);
    let round = post("post", [20.0, 20.0, 0.0], 0.5);
    for body in [SQUARE, ROUND] {
        let scene = room(body, [20.5, 20.0, 0.0], std::slice::from_ref(&wall));
        ways("a wall north to south", &scene, &[([10.0, 20.0, 0.0], true), ([30.0, 20.0, 0.0], false)]);
        let scene = room(body, [20.0, 20.5, 0.0], std::slice::from_ref(&across));
        ways("a wall west to east", &scene, &[([20.0, 10.0, 0.0], true), ([20.0, 30.0, 0.0], false)]);
        let scene = room(body, [20.0, 20.0, 0.0], std::slice::from_ref(&round));
        ways(
            "on a post",
            &scene,
            &[([10.0, 20.0, 0.0], true), ([30.0, 20.0, 0.0], false), ([20.0, 30.0, 0.0], false)],
        );
    }
}

#[test]
fn leaving_one_solid_never_goes_deeper_into_another() {
    // The corner of a room: a foot into the wall to the east, half a foot into the one to the south.
    let east = block("east", [20.0, 0.0, 0.0], [21.0, 40.0, 10.0]);
    let south = block("south", [0.0, 9.0, 0.0], [20.0, 10.0, 10.0]);
    let scene = room(SQUARE, [18.5, 12.0, 0.0], &[east, south]);
    ways(
        "a corner",
        &scene,
        &[
            ([10.0, 20.0, 0.0], true),
            ([18.5, 20.0, 0.0], true),
            ([10.0, 12.0, 0.0], true),
            // Away from the one, into the other.
            ([10.0, 11.5, 0.0], false),
            ([19.0, 20.0, 0.0], false),
            ([10.0, 5.0, 0.0], false),
        ],
    );
    let answer = sweep(&scene, [10.0, 11.5, 0.0]);
    assert_eq!(answer["blockers"], json!([{"kind": "geometry", "id": "south"}]));
    // And everything it doesn't overlap yet blocks as ever.
    let barrel = post("barrel", [10.0, 22.5, 0.0], 1.0);
    let scene = room(SQUARE, [17.5, 22.5, 0.0], &[lever(), barrel]);
    ways("a barrel in the way", &scene, &[([5.0, 22.5, 0.0], false), ([14.0, 22.5, 0.0], true)]);
}

#[test]
fn a_floor_drawn_a_little_high_holds_nobody_and_a_low_wall_is_not_crossed() {
    let floor = block("floor", [0.0, 0.0, -1.0], [40.0, 40.0, 0.5]);
    let scene = room(SQUARE, [20.0, 20.0, 0.0], &[floor]);
    ways(
        "a floor",
        &scene,
        &[
            ([10.0, 20.0, 0.0], true),
            ([30.0, 35.0, 0.0], true),
            ([20.0, 20.0, 5.0], true),
            ([20.0, 20.0, -0.5], false),
        ],
    );
    let ceiling = block("ceiling", [0.0, 0.0, 5.5], [40.0, 40.0, 7.0]);
    let scene = room(SQUARE, [20.0, 20.0, 0.0], &[ceiling]);
    ways("a ceiling", &scene, &[([10.0, 20.0, 0.0], true), ([20.0, 20.0, 1.0], false)]);
    // A foot thick and two high: lower than the way out to the side is long, and still a wall.
    let low = block("low", [20.0, 0.0, 0.0], [21.0, 40.0, 2.0]);
    let scene = room(SQUARE, [20.3, 20.0, 0.0], &[low]);
    ways("a low wall", &scene, &[([10.0, 20.0, 0.0], true), ([30.0, 20.0, 0.0], false)]);
}

#[test]
fn a_creature_over_the_edge_of_the_map_comes_back_and_goes_no_further_out() {
    let scene = room(SQUARE, [1.0, 20.0, 0.0], &[]);
    ways(
        "over the edge",
        &scene,
        &[
            ([10.0, 20.0, 0.0], true),
            ([2.0, 20.0, 0.0], true),
            ([1.0, 30.0, 0.0], true),
            ([0.5, 20.0, 0.0], false),
            ([10.0, 39.0, 0.0], false),
        ],
    );
    assert_eq!(sweep(&scene, [0.5, 20.0, 0.0])["reason"], json!("out_of_bounds"));
    let inside = room(SQUARE, [10.0, 20.0, 0.0], &[]);
    ways("from inside", &inside, &[([1.0, 20.0, 0.0], false), ([2.5, 20.0, 0.0], true)]);
}

/// A route is made of the same moves: out of the lever, round a creature and on.
#[test]
fn a_route_begins_with_the_way_out() {
    let route = |to: [f64; 3]| {
        let scene = room(SQUARE, [17.5, 22.5, 0.0], &[lever()]);
        resolve(
            &scene,
            json!({"kind": "circle_route", "map_id": "room", "moving_entity_id": "mover", "destination": to,
                   "moving_radius": 2.5, "circles": [], "max_tests": 4096,
                   "metadata_filter": {"key": "plane", "value": "material", "missing_matches": true}}),
        )
    };
    let away = route([7.5, 22.5, 0.0]);
    assert_eq!((&away["found"], &away["distance"]), (&json!(true), &json!(10.0)), "{away}");
    let through = route([27.5, 22.5, 0.0]);
    assert_eq!(through["found"], json!(false), "{through}");
}

/// How far a square body is from the nearest way out of a box as high as the room; 0 outside it.
fn depth(at: [f64; 2], min: [f64; 2], max: [f64; 2]) -> f64 {
    (0..2).map(|i| (at[i] + 2.5 - min[i]).min(max[i] + 2.5 - at[i])).fold(f64::INFINITY, f64::min).max(0.0)
}

#[test]
fn on_every_way_out_the_overlap_grows_at_no_point() {
    let boxes = [
        ([20.0, 5.0], [21.0, 35.0]),
        ([18.0, 18.0], [22.0, 22.0]),
        ([19.5, 19.5], [20.0, 20.0]),
        ([15.0, 20.0], [30.0, 26.0]),
    ];
    let (mut opened, mut shut) = (0, 0);
    for (min, max) in boxes {
        for from in [[18.4, 20.2], [20.3, 19.9], [21.9, 21.1], [17.7, 17.8], [20.0, 23.0]] {
            let solid = block("solid", [min[0], min[1], -5.0], [max[0], max[1], 20.0]);
            let scene = room(SQUARE, [from[0], from[1], 0.0], &[solid]);
            let start = depth(from, min, max);
            let mut leaves = false;
            for degrees in (0..360).step_by(5) {
                let turn = f64::from(degrees).to_radians();
                for length in [0.5, 3.0, 12.0] {
                    let way = [turn.cos() * length, turn.sin() * length];
                    let to = [from[0] + way[0], from[1] + way[1], 0.0];
                    if !open(&scene, to) {
                        shut += 1;
                        continue;
                    }
                    opened += 1;
                    leaves |= depth([to[0], to[1]], min, max) == 0.0;
                    let mut last = start;
                    for step in 1..=200 {
                        let part = f64::from(step) / 200.0;
                        let now = depth([from[0] + way[0] * part, from[1] + way[1] * part], min, max);
                        assert!(
                            now <= last + 1e-9,
                            "{min:?}..{max:?} from {from:?} to {to:?}: {last} to {now}"
                        );
                        last = now;
                    }
                }
            }
            assert!(leaves, "{min:?}..{max:?} from {from:?}: no way out");
        }
    }
    println!("{opened} ways open, {shut} shut");
    assert!(opened > 1000 && shut > 1000);
}
