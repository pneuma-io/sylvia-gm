//! Routes round creatures (`circle_route`): which creatures a mover is led round.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{admit_spatial_query, admit_spatial_scene, resolve_spatial_query};

/// The route from `start` to `end` for a 5 ft creature among others of its size: `blocking` ones
/// it may not pass, `passable` ones it may walk through but not stop in.
fn route(start: [f64; 2], end: [f64; 2], blocking: &[[f64; 2]], passable: &[[f64; 2]]) -> Json {
    let body = |id: &str, at: [f64; 2]| {
        json!({"id": id, "map_id": "field", "position": [at[0], at[1], 0],
               "footprint": {"kind": "circle", "radius": 0.5}, "height": 5.5, "facing": [1, 0],
               "active": true, "movement": "blocking", "visibility": "opaque", "metadata": {}})
    };
    let others: Vec<([f64; 2], bool)> =
        blocking.iter().map(|at| (*at, true)).chain(passable.iter().map(|at| (*at, false))).collect();
    let mut entities = vec![body("mover", start)];
    let mut circles = Vec::new();
    for (index, (at, blocks)) in others.iter().enumerate() {
        let id = format!("other-{index}");
        entities.push(body(&id, *at));
        circles.push(json!({"entity_id": id, "radius": 2.5, "blocking": blocks}));
    }
    let scene = admit_spatial_scene(&json!({
        "format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [-60, -60, 0], "max": [60, 60, 30]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [-60, -60]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 30}]},
        "geometry": [], "entities": entities, "zones": [], "terrain": []
    }))
    .expect("an admissible scene");
    let query = admit_spatial_query(
        &scene,
        &json!({"kind": "circle_route", "map_id": "field", "moving_entity_id": "mover",
                "destination": [end[0], end[1], 0], "moving_radius": 2.5, "circles": circles,
                "metadata_filter": {"key": "plane", "value": "material", "missing_matches": true},
                "max_tests": 16384}),
    )
    .expect("an admissible query");
    Json::Object(resolve_spatial_query(&scene, &query).expect("a resolved query"))
}

#[test]
fn a_passable_creature_is_walked_round_like_any_other() {
    // Two creatures block the straight way, and a third lies on the other side of the mover's
    // goal. The short way is round that one, whether or not it could be walked through.
    let (start, end) = ([-15.0, -5.0], [-20.0, 5.0]);
    let (first, second, third, fourth) = ([-15.0, 0.0], [-15.0, 5.0], [-20.0, 0.0], [-20.0, 10.0]);
    let round_all = route(start, end, &[first, second, third, fourth], &[]);
    let passable = route(start, end, &[first, second, fourth], &[third]);
    assert_eq!(round_all["found"], true, "{round_all}");
    assert_eq!(passable["found"], true, "{passable}");
    let (known, found) = (round_all["distance"].as_f64().unwrap(), passable["distance"].as_f64().unwrap());
    assert!(known < 25.0, "round all of them: {known}");
    assert!(found <= known, "{found} ft with a passable creature, {known} ft without: {passable}");
}

/// The same crowds each time: a number below `limit` from a fixed seed.
fn dice(mut seed: u64) -> impl FnMut(u64) -> u64 {
    move |limit| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % limit
    }
}

/// What a set of searches came to.
#[derive(Debug, Default, PartialEq)]
struct Searches {
    found: i64,
    no_way: i64,
    cut_off: i64,
    most_legs: i64,
}

impl Searches {
    fn count(&mut self, result: &Json) {
        *(if result["found"] == true {
            &mut self.found
        } else if result["truncated"] == true {
            &mut self.cut_off
        } else {
            &mut self.no_way
        }) += 1;
        self.most_legs = self.most_legs.max(result["tests"].as_i64().unwrap());
    }
}

/// `blocking` and `passable` creatures standing about on a field 12 places wide and 11 deep, with
/// the places in `kept` left free.
fn crowd(
    next: &mut impl FnMut(u64) -> u64,
    blocking: u64,
    passable: u64,
    kept: &[[f64; 2]],
) -> (Vec<[f64; 2]>, Vec<[f64; 2]>) {
    let mut taken = kept.to_vec();
    let mut standing = |count: u64| {
        (0..count)
            .map(|_| loop {
                let at = [next(12) as f64 * 5.0 - 27.5, next(11) as f64 * 5.0 - 25.0];
                if !taken.contains(&at) {
                    taken.push(at);
                    return at;
                }
            })
            .collect::<Vec<_>>()
    };
    (standing(blocking), standing(passable))
}

const START: [f64; 2] = [-27.5, 0.0];
const END: [f64; 2] = [27.5, 0.0];

#[test]
fn a_way_through_a_crowd_is_not_lost_when_some_of_it_can_be_passed() {
    small_crowds(60);
}

#[test]
#[ignore = "the same for 3,000 crowds, two minutes"]
fn a_way_through_thousands_of_crowds_is_not_lost() {
    small_crowds(3000);
}

fn small_crowds(count: usize) {
    let mut next = dice(20_261_224);
    let (mut all_blocking, mut some_passable) = (Searches::default(), Searches::default());
    for _ in 0..count {
        let (blocking, passable) = (3 + next(8), 1 + next(5));
        let (blocking, passable) = crowd(&mut next, blocking, passable, &[START, END]);
        let every: Vec<_> = blocking.iter().chain(&passable).copied().collect();
        let (round_all, through) = (route(START, END, &every, &[]), route(START, END, &blocking, &passable));
        assert!(
            through["found"] == true || round_all["found"] != true,
            "{blocking:?} {passable:?}: {through}, round all of them {round_all}"
        );
        all_blocking.count(&round_all);
        some_passable.count(&through);
    }
    println!("CROWDS of 4 to 15: all blocking {all_blocking:?}, some passable {some_passable:?}");
    assert_eq!(some_passable.cut_off, 0, "{some_passable:?}");
}

#[test]
fn a_large_crowd_is_searched_within_the_limit() {
    large_crowds(10);
}

#[test]
#[ignore = "the same for 150 crowds, a minute"]
fn many_large_crowds_are_searched_within_the_limit() {
    large_crowds(150);
}

fn large_crowds(count: usize) {
    let mut next = dice(5);
    let mut searches = Searches::default();
    for _ in 0..count {
        let (blocking, passable) = (10 + next(7), next(41));
        let (blocking, passable) = crowd(&mut next, blocking, passable, &[START, END]);
        searches.count(&route(START, END, &blocking, &passable));
    }
    println!("CROWDS of 10 to 56: {searches:?}");
    assert_eq!(searches.cut_off, 0, "{searches:?}");
}

#[test]
fn a_goal_nothing_can_stand_on_is_not_searched_for() {
    let mut next = dice(7);
    let mut searches = Searches::default();
    for at in 0..150 {
        let (blocking, passable) = (10 + next(7), 1 + next(40));
        let (blocking, passable) = crowd(&mut next, blocking, passable, &[START]);
        // Under someone who blocks, under someone who can be passed, and off the edge of the map.
        let end = [blocking[0], passable[0], [59.8, 0.0]][at % 3];
        searches.count(&route(START, end, &blocking, &passable));
    }
    println!("CROWDS with a goal nothing can stand on: {searches:?}");
    assert_eq!(searches, Searches { no_way: 150, most_legs: 1, ..Searches::default() });
}

#[test]
fn a_goal_shut_in_by_a_crowd_has_no_way_to_it() {
    shut_in(&[9], &[0, 47]);
}

#[test]
#[ignore = "larger crowds round the goal, half a minute"]
fn a_goal_shut_in_by_a_large_crowd_has_no_way_to_it() {
    shut_in(&[9, 12, 16], &[0, 10, 25, 47]);
}

/// So many creatures shut the goal in, and so many more lie about outside.
fn shut_in(all_around: &[u32], lying_about: &[u64]) {
    for &around in all_around {
        for &passable in lying_about {
            let ring: Vec<_> = (0..around)
                .map(|index| {
                    let angle = f64::from(index) * std::f64::consts::TAU / f64::from(around);
                    let reach = 2.2 / (std::f64::consts::PI / f64::from(around)).sin();
                    [40.0 + reach * angle.cos(), reach * angle.sin()]
                })
                .collect();
            let (_, passable) = crowd(&mut dice(11), 0, passable, &[START]);
            let result = route(START, [40.0, 0.0], &ring, &passable);
            println!(
                "CROWDS shut in by {around}, {} lying about: found {}, cut off {}, {} legs",
                passable.len(),
                result["found"],
                result["truncated"],
                result["tests"]
            );
            assert_eq!(result["found"], false, "{result}");
        }
    }
}
