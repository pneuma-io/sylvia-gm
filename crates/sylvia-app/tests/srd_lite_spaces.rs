//! Reach is counted between the squares two creatures fill, whatever bodies were drawn, and a
//! creature leaves a reach where its nearest whole square stops being within it.

use serde_json::{json, Value as Json};
use std::path::Path;
use sylvia_app::package_mechanic::PackageMechanic;
use sylvia_app::package_runtime::materialize_package_mechanic;
use sylvia_domain::authority::MechanicContext;
use sylvia_domain::package_library::ToolDeclaration;

const PACKAGE: &str = "sylvia.srd-lite.bg3";
/// Saves how far the wolf is from Ann, how far a point is from her, and where a way from her place to
/// that point leaves the wolf's 5 ft reach.
const PROBE: &str = "
tools:
  measure_the_pair:
    parameters:
    - {name: to, type: array, items: {type: number}, min_items: 3, max_items: 3}
    - {name: lasting_state, kind: state, required: false, default: state, resolve: entity}
    effects:
    - call: measure_srd_grid_distance
      params: {actor_state: ann, target_state: wolf}
      export_context: {_between: _grid_distance}
    - set: {field: _bodies, value: lasting_state.spatial_scene.entities}
    - set: {field: _ann_alone, value: ['_bodies[0]']}
    - call: measure_srd_point_grid_distance
      params: {bodies: '{_ann_alone}', point: '{to}'}
      export_context: {_to_point: _grid_distance}
    - call: find_srd_space_reach_exit
      params:
        {mover_state: ann, reactor_state: wolf, start: '{_bodies[0].position}', destination: '{to}',
         bodies: '{_bodies}'}
      export_context: {_exit: _space_reach_exit}
    - set:
        field: lasting_state.measured
        value: {between: _between, to_point: _to_point, exit: _exit}
";

struct Rules(PackageMechanic);

/// A creature's size rank, where it stands and half the width of its drawn body.
type Stands = (i64, [f64; 3], f64);

impl Rules {
    fn new() -> Self {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../rulesets/srd-lite/runtime/ruleset.yaml");
        let shipped = std::fs::read_to_string(path).unwrap();
        let runtime = shipped.replacen("\ntools:\n", PROBE, 1);
        assert_ne!(runtime.len(), shipped.len(), "the rules have a place for the probe");
        let input = json!({"type": "object", "additionalProperties": false, "required": ["to"],
                           "properties": {"to": {"type": "array", "items": {"type": "number"}}}});
        let declaration = ToolDeclaration {
            name: "measure_the_pair".into(),
            capability: PACKAGE.into(),
            input_schema: input.as_object().unwrap().clone(),
            state_predicates: Vec::new(),
            turn_statuses: vec!["open".into()],
            writers: vec!["dm".into()],
        };
        let sha = "a".repeat(64);
        Self(materialize_package_mechanic(PACKAGE, "1.0.0", &sha, &declaration, runtime.as_bytes()).unwrap())
    }

    fn measured(&self, ann: Stands, wolf: Stands, to: [f64; 3]) -> Json {
        let creature = |rank: i64| {
            json!({"creature_kind": "monster", "is_alive": true, "hp": 10, "max_hp": 10, "conditions": [],
                   "size_rank": rank, "melee_reach": 5})
        };
        let body = |id: &str, (_, at, half): Stands| {
            json!({"id": id, "map_id": "field", "position": at, "height": 5, "facing": [1, 0],
                   "footprint": {"kind": "box", "half_extents": [half, half]}, "active": true,
                   "movement": "blocking", "visibility": "opaque",
                   "metadata": {"participant_ref": id, "plane": "material", "creature_type": "beast"}})
        };
        let scene = json!({
            "format": 1,
            "map": {"id": "field", "revision": 0, "bounds": {"min": [-100, -100, 0], "max": [100, 100, 60]},
                    "grid": {"cell_size": 5, "unit": "ft", "origin": [0, 0]},
                    "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 60}]},
            "geometry": [], "zones": [], "terrain": [], "entities": [body("ann", ann), body("wolf", wolf)]});
        let state = json!({
            (format!("{PACKAGE}.combat")): {}, (format!("{PACKAGE}.state")): {"spatial_scene": scene},
            (format!("{PACKAGE}.entities")): {"ann": creature(ann.0), "wolf": creature(wolf.0)}});
        let context = MechanicContext {
            campaign_id: "campaign".into(),
            turn_id: "turn".into(),
            action_id: "action".into(),
            state: state.as_object().unwrap().clone(),
            parameters: json!({"to": to}).as_object().unwrap().clone(),
            participants: Default::default(),
            choice_resolution: None,
        };
        let outcome = self.0.execute(&context).unwrap_or_else(|error| panic!("{ann:?} {wolf:?}: {error:?}"));
        let saved = outcome.mutations.iter().find(|mutation| mutation.key == "state").expect("it is saved");
        saved.value["measured"].clone()
    }
}

const TINY: i64 = 0;
const MEDIUM: i64 = 2;
const LARGE: i64 = 3;
const HUGE: i64 = 4;
/// Half the width of a body drawn as a person stands, and of one drawn as wide as its square.
const NARROW: f64 = 0.4;
const FULL: f64 = 2.5;

#[test]
fn reach_is_counted_between_the_squares_creatures_fill() {
    let rules = Rules::new();
    let at = |x: f64, y: f64| [x, y, 0.0];
    let ann = (MEDIUM, at(2.5, 2.5), NARROW);
    let cases = [
        ("side by side", ann, (MEDIUM, at(7.5, 2.5), NARROW), 5),
        ("side by side, drawn 5 ft wide", (MEDIUM, at(2.5, 2.5), FULL), (MEDIUM, at(7.5, 2.5), FULL), 5),
        ("touching at a corner", ann, (MEDIUM, at(7.5, 7.5), NARROW), 5),
        ("an empty square between", ann, (MEDIUM, at(12.5, 2.5), NARROW), 10),
        ("the same, drawn 5 ft wide", (MEDIUM, at(2.5, 2.5), FULL), (MEDIUM, at(12.5, 2.5), FULL), 10),
        ("a Large creature drawn small, touching", ann, (LARGE, at(10.0, 5.0), NARROW), 5),
        ("a Large creature an empty square away", ann, (LARGE, at(15.0, 5.0), NARROW), 10),
        ("a Huge creature, touching", ann, (HUGE, at(12.5, 2.5), NARROW), 5),
        ("one on a corner, one in a middle", ann, (MEDIUM, at(10.0, 5.0), NARROW), 5),
        ("both on corners", (MEDIUM, at(0.0, 0.0), NARROW), (MEDIUM, at(30.0, 0.0), NARROW), 30),
        ("Tiny, in the far quarters", (TINY, at(1.25, 1.25), 0.2), (TINY, at(8.75, 1.25), 0.2), 5),
        ("in the same square", ann, (TINY, at(1.25, 1.25), 0.2), 0),
        ("a hair short of touching", ann, (MEDIUM, at(7.5000000001, 2.5), NARROW), 5),
        ("a hair short of a square away", ann, (MEDIUM, at(12.4999999999, 2.5), NARROW), 10),
        ("5 ft above her head", ann, (MEDIUM, [2.5, 2.5, 10.0], NARROW), 5),
        ("just above her head, beside her", ann, (MEDIUM, [7.5, 2.5, 5.0], NARROW), 5),
    ];
    for (name, ann, wolf, feet) in cases {
        let there = rules.measured(ann, wolf, at(2.5, 2.5));
        assert_eq!(there["between"].as_f64(), Some(f64::from(feet)), "{name}: {there}");
        let back = rules.measured(wolf, ann, at(2.5, 2.5));
        assert_eq!(back["between"].as_f64(), Some(f64::from(feet)), "{name}, the other way: {back}");
    }
    // A point is no square to stop in: the middle of the next square, and its far side, are 5 ft away.
    for (x, feet) in [(2.5, 0), (7.5, 5), (10.0, 5), (12.5, 10)] {
        let point = rules.measured(ann, (MEDIUM, at(50.0, 50.0), NARROW), at(x, 2.5));
        assert_eq!(point["to_point"].as_f64(), Some(f64::from(feet)), "a point at {x}: {point}");
    }
}

#[test]
fn a_creature_leaves_reach_half_a_square_before_the_square_out_of_reach() {
    let rules = Rules::new();
    let at = |x: f64, y: f64| [x, y, 0.0];
    let (ann, wolf) = ((MEDIUM, at(7.5, 2.5), NARROW), (MEDIUM, at(2.5, 2.5), NARROW));
    let corner = (MEDIUM, at(5.0, 5.0), NARROW);
    let far = |x: f64| (MEDIUM, at(x, 2.5), NARROW);
    // Where she goes, and where she is when she leaves the wolf's reach, if she does.
    let cases = [
        ("straight away", ann, wolf, at(22.5, 2.5), Some(at(10.0, 2.5))),
        ("one square away", ann, wolf, at(12.5, 2.5), Some(at(10.0, 2.5))),
        ("corner to corner", ann, wolf, at(12.5, 7.5), Some(at(10.0, 5.0))),
        ("round the wolf", ann, wolf, at(7.5, 7.5), None),
        ("past the wolf", far(-12.5), wolf, at(17.5, 2.5), Some(at(10.0, 2.5))),
        ("up to the wolf", far(27.5), wolf, at(7.5, 2.5), None),
        ("by, out of reach", far(27.5), wolf, at(12.5, 17.5), None),
        (
            "from a Large wolf drawn small",
            ann,
            (LARGE, at(0.0, 0.0), NARROW),
            at(17.5, 2.5),
            Some(at(10.0, 2.5)),
        ),
        // Both bodies are 5 ft high: she leaves 5 ft above the wolf's, or sideways if that comes first.
        ("straight up", ann, wolf, [7.5, 2.5, 30.0], Some([7.5, 2.5, 10.0])),
        ("up, but still in reach", ann, wolf, [7.5, 2.5, 10.0], None),
        ("up and away", ann, wolf, [22.5, 2.5, 15.0], Some([10.0, 2.5, 2.5])),
        // An old fight: the wolf is on a corner, and 7.5 ft away is as near as she gets.
        ("beside a wolf on a corner", (MEDIUM, at(12.5, 2.5), NARROW), corner, at(12.5, 7.5), None),
        ("away from it", (MEDIUM, at(12.5, 2.5), NARROW), corner, at(27.5, 2.5), Some(at(13.75, 2.5))),
        // Ann on a corner, 2.5 ft from the wolf's square: she leaves at once.
        ("from a corner", (MEDIUM, at(10.0, 5.0), NARROW), wolf, at(17.5, 5.0), Some(at(10.0, 5.0))),
    ];
    for (name, ann, wolf, to, leaves) in cases {
        let measured = rules.measured(ann, wolf, to);
        let exit = &measured["exit"];
        let left = exit["hit"] == true && exit["exit"].as_f64().unwrap() < 1.0;
        assert_eq!(left, leaves.is_some(), "{name}: {measured}");
        let Some(place) = leaves else { continue };
        for (axis, expected) in place.iter().enumerate() {
            let is = exit["exit_point"][axis].as_f64().unwrap();
            assert!((is - expected).abs() < 1e-9, "{name}: she leaves at {}", exit["exit_point"]);
        }
        // Where she waits, she is still within reach.
        let waits = rules.measured((ann.0, place, ann.2), wolf, to);
        assert_eq!(waits["between"].as_f64(), Some(5.0), "{name}: {waits}");
    }
}
