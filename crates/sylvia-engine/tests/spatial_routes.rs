//! Routes round creatures (`circle_route`): which creatures a mover is led round.

use serde_json::{json, Value as Json};
use sylvia_engine::spatial::{admit_spatial_query, admit_spatial_scene, resolve_spatial_query};

/// The route from `start` to `end` for a 5 ft creature among others of its size: `blocking` ones
/// it may not pass, `passable` ones it may walk through but not stop in.
fn route(start: [f64; 2], end: [f64; 2], blocking: &[[f64; 2]], passable: &[[f64; 2]]) -> Json {
    asked(start, end, blocking, passable, json!({}))
}

/// The same, asked for with `more` in the query.
fn asked(start: [f64; 2], end: [f64; 2], blocking: &[[f64; 2]], passable: &[[f64; 2]], more: Json) -> Json {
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
    let mut query = json!({"kind": "circle_route", "map_id": "field", "moving_entity_id": "mover",
        "destination": [end[0], end[1], 0], "moving_radius": 2.5, "circles": circles,
        "metadata_filter": {"key": "plane", "value": "material", "missing_matches": true},
        "max_tests": 16384});
    query.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    let query = admit_spatial_query(&scene, &query).expect("an admissible query");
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

#[test]
fn a_thorough_search_answers_the_same_and_does_not_run_out() {
    thorough(60, 25);
}

#[test]
#[ignore = "the same for 1,500 crowds and 300 round the goal, some minutes"]
fn a_thorough_search_answers_the_same_for_thousands_of_crowds() {
    thorough(1500, 300);
}

/// `count` creatures standing anywhere, not in rows, so that the gaps between them are of every
/// width.
fn anywhere(next: &mut impl FnMut(u64) -> u64, count: usize) -> Vec<[f64; 2]> {
    let mut standing: Vec<[f64; 2]> = Vec::new();
    while standing.len() < count {
        let at = [next(500) as f64 / 10.0 - 25.0, next(500) as f64 / 10.0 - 25.0];
        if standing.iter().chain(&[START, END]).all(|b| (at[0] - b[0]).hypot(at[1] - b[1]) > 5.0) {
            standing.push(at);
        }
    }
    standing
}

/// The legs of a route found, after checking that none passes through anybody and that together
/// they are as long as the route says.
fn legs(result: &Json, blocking: &[[f64; 2]]) -> Vec<f64> {
    let points: Vec<[f64; 2]> = result["points"]
        .as_array()
        .unwrap()
        .iter()
        .map(|at| [at[0].as_f64().unwrap(), at[1].as_f64().unwrap()])
        .collect();
    let legs: Vec<f64> = points
        .windows(2)
        .map(|leg| {
            let (from, to) = (leg[0], leg[1]);
            let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
            for body in blocking {
                let along = ((body[0] - from[0]) * dx + (body[1] - from[1]) * dy) / (dx * dx + dy * dy);
                let along = along.clamp(0.0, 1.0);
                let near = (from[0] + along * dx - body[0]).hypot(from[1] + along * dy - body[1]);
                assert!(near > 5.0 - 1e-6, "{near} ft from {body:?}: {result}");
            }
            dx.hypot(dy)
        })
        .collect();
    let length: f64 = legs.iter().sum();
    assert!((length - result["distance"].as_f64().unwrap()).abs() < 1e-6, "{length}: {result}");
    legs
}

fn thorough(spread_out: usize, round_the_goal: i64) {
    let mut next = dice(20_261_225);
    let (mut plain, mut full) = (Searches::default(), Searches::default());
    let (mut routes, mut with_a_short_leg, mut most) = (0, 0, 0);
    let mut ask = |goal: [f64; 2], blocking: &[[f64; 2]]| {
        let first = route(START, goal, blocking, &[]);
        let second = asked(START, goal, blocking, &[], json!({"thorough": true}));
        if first["truncated"] == false {
            for part in ["found", "points", "distance"] {
                assert_eq!(first[part], second[part], "{part} for {blocking:?}");
            }
        }
        plain.count(&first);
        full.count(&second);
        if second["found"] == true {
            let legs = legs(&second, blocking);
            routes += 1;
            with_a_short_leg += i32::from(legs.iter().any(|leg| *leg < 0.5));
            most = most.max(legs.len());
        }
        second["found"] == false && second["tests"] == 1
    };
    for _ in 0..spread_out {
        let count = 4 + next(12) as usize;
        let blocking = anywhere(&mut next, count);
        assert!(!ask(END, &blocking), "someone can always go round: {blocking:?}");
    }
    let (goal, mut shut_in) = ([20.0, 0.0], 0_i64);
    for _ in 0..round_the_goal {
        // A ring round the goal, uneven enough that one in a few has a gap to step through.
        let count = 7 + next(5);
        let blocking: Vec<[f64; 2]> = (0..count)
            .map(|index| {
                let angle = (index as f64 + next(30) as f64 / 100.0) * std::f64::consts::TAU / count as f64;
                let reach = 7.0 + next(50) as f64 / 10.0;
                [goal[0] + reach * angle.cos(), goal[1] + reach * angle.sin()]
            })
            .collect();
        shut_in += i64::from(ask(goal, &blocking));
    }
    println!(
        "CROWDS plain {plain:?}, thorough {full:?}, {shut_in} of {round_the_goal} goals shut in at once"
    );
    println!(
        "CROWDS {with_a_short_leg} of {routes} routes have a leg under half a foot; at most {most} legs"
    );
    assert_eq!(full.cut_off, 0, "{full:?}");
    assert_eq!(full.no_way, shut_in, "each goal nobody can reach is known at once: {full:?}");
    assert!((round_the_goal / 5..round_the_goal).contains(&shut_in), "{shut_in}");
}

#[test]
fn a_ring_is_closed_only_while_nobody_can_step_between() {
    // Eight round the goal, the last of them standing further off, step by step.
    let ring = |last: f64| -> Vec<[f64; 2]> {
        (0..8)
            .map(|index| {
                let angle = f64::from(index) * std::f64::consts::TAU / 8.0;
                let reach = if index == 7 { last } else { 10.0 };
                [20.0 + reach * angle.cos(), reach * angle.sin()]
            })
            .collect()
    };
    for last in [10.0, 12.0, 13.0, 14.0, 15.0, 17.0, 20.0] {
        let first = route(START, [20.0, 0.0], &ring(last), &[]);
        let second = asked(START, [20.0, 0.0], &ring(last), &[], json!({"thorough": true}));
        assert_eq!(first["found"], second["found"], "{last}: {first}, {second}");
        assert_eq!(second["found"] == false, second["tests"] == 1, "{last}: {second}");
    }
    assert_eq!(route(START, [20.0, 0.0], &ring(10.0), &[])["found"], false);
    assert_eq!(route(START, [20.0, 0.0], &ring(20.0), &[])["found"], true);
}
