//! Compare sylvia-app's player-action checker and previewer (`package_runtime`) and the
//! player-known scene (`tactical_grid`) with 0.4.1's recorded answers.

use serde_json::{json, Value as Json};
use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use sylvia_app::package_mechanic::{PlayerActionChecker, PlayerActionPreviewer, Seen};
use sylvia_app::package_runtime::{
    materialize_player_action_checker, materialize_player_action_previewer, PackageRuntimeFailure,
};
use sylvia_app::tactical_grid::{player_known_spatial_scene, player_known_spatial_value};
use sylvia_domain::package_library::ToolDeclaration;
use sylvia_engine::exec::handlers::with_identity_shuffle_for_vectors;
use sylvia_engine::spatial::SpatialError;

fn hex(text: &str) -> Vec<u8> {
    (0..text.len()).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect()
}

fn strings(value: &Json) -> Vec<String> {
    value.as_array().unwrap().iter().map(|s| s.as_str().unwrap().to_owned()).collect()
}

fn declaration(value: &Json) -> ToolDeclaration {
    ToolDeclaration {
        name: value["name"].as_str().unwrap().into(),
        capability: value["capability"].as_str().unwrap().into(),
        input_schema: value["input_schema"].as_object().unwrap().clone(),
        state_predicates: Vec::new(),
        turn_statuses: strings(&value["turn_statuses"]),
        writers: strings(&value["writers"]),
    }
}

struct Runtimes<'v> {
    documents: &'v serde_json::Map<String, Json>,
    riichi: Vec<u8>,
    root: std::path::PathBuf,
}

impl Runtimes<'_> {
    fn bytes(&self, reference: &Json) -> Vec<u8> {
        if let Some(digest) = reference.get("document").and_then(Json::as_str) {
            return hex(self.documents[digest].as_str().unwrap());
        }
        if reference.get("riichi").is_some() {
            return self.riichi.clone();
        }
        std::fs::read(self.root.join(reference["source"].as_str().unwrap())).expect("a shipped runtime")
    }
}

/// What answers a case: made once per check in the app.
enum Answers {
    Check(PlayerActionChecker),
    Preview(PlayerActionPreviewer),
}

/// What answers `case`, or the record of why nothing does.
fn answers(case: &Json, runtimes: &Runtimes<'_>) -> Result<Answers, Json> {
    let data = runtimes.bytes(&case["runtime"]);
    let (package_id, tool) = (case["package_id"].as_str().unwrap(), declaration(&case["declaration"]));
    let made = if case["kind"] == "check" {
        materialize_player_action_checker(package_id, &tool, &data).map(Answers::Check)
    } else {
        materialize_player_action_previewer(package_id, &tool, &data).map(Answers::Preview)
    };
    made.map_err(|error| match error {
        PackageRuntimeFailure::Rejected(error) => {
            json!({"materialize": ["PackageRuntimeError", error.message]})
        }
        PackageRuntimeFailure::Uncaught { class, message } => json!({"materialize": [class, message]}),
    })
}

/// One case's record, in the generator's shape.
fn answer(answers: &Result<Answers, Json>, case: &Json) -> Json {
    let (parameters, state, participants) = (
        case["parameters"].as_object().unwrap(),
        case["state"].as_object().unwrap(),
        case["participants"].as_object().unwrap(),
    );
    with_identity_shuffle_for_vectors(|| match answers {
        Err(failure) => failure.clone(),
        Ok(Answers::Check(checker)) => {
            let seen = Seen { state: state.clone(), participants: participants.clone() };
            json!({"reason": checker.decide(parameters, &seen, &BTreeSet::new()).reason})
        }
        Ok(Answers::Preview(previewer)) => {
            json!({"preview": previewer.preview(parameters, state, participants)})
        }
    })
}

fn record(case: &Json, runtimes: &Runtimes<'_>) -> Json {
    answer(&answers(case, runtimes), case)
}

// D72. Keep the recorded answers and account only for SRD Lite's changed
// cast refusal. Preview data, eligibility and all other reasons still compare exactly.
fn expected_check(input: &Json, wanted: &Json) -> Json {
    if input["package_id"] == "sylvia.srd-lite.bg3"
        && input["declaration"]["name"] == "cast_spell"
        && wanted == &json!({"reason": "Casting needs this creature's available combat action."})
    {
        return json!({"reason": "Action already used this turn."});
    }
    wanted.clone()
}

fn compare(name: &str, actual: &Json, wanted: &Json, failures: &mut Vec<String>) {
    let mut wanted = wanted.clone();
    if let Some(map) = wanted.as_object_mut() {
        for key in
            ["name", "kind", "package_id", "declaration", "runtime", "parameters", "state", "participants"]
        {
            map.shift_remove(key);
        }
    }
    // A refusal's `{path}` text is filled in where the recorded one kept it as written.
    let mut actual = actual.clone();
    sylvia_base::testing::accept_filled_templates(&mut actual, &wanted);
    let (a, w) = (serde_json::to_string(&actual).unwrap(), serde_json::to_string(&wanted).unwrap());
    if a != w {
        failures.push(format!("{name}\n  python {w}\n  rust   {a}"));
    }
}

fn spatial(result: Result<Json, SpatialError>) -> Json {
    match result {
        Ok(value) => json!({"result": value}),
        Err(error) => {
            let class = match &error {
                SpatialError::Validation(_) => "SpatialValidationError",
                SpatialError::Uncaught { error_type, .. } => error_type,
            };
            json!({"error": [class, error.to_string()]})
        }
    }
}

#[test]
fn player_known_scenes_as_python() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/player_action_check_vectors.json")).expect("valid JSON");
    let mut failures = Vec::new();
    let scenes = vectors["scenes"].as_array().unwrap();
    for case in scenes {
        let value = &case["value"];
        let actual = json!({
            "scene_false": spatial(player_known_spatial_scene(value, false).map(Json::Object)),
            "scene_true": spatial(player_known_spatial_scene(value, true).map(Json::Object)),
            "value_result": spatial(player_known_spatial_value(&json!({
                "outer": [value, {"format": 1.0, "map": 1}], "n": 1, "scene": value,
            }))),
        });
        let wanted = json!({"scene_false": case["scene_False"], "scene_true": case["scene_True"],
                            "value_result": case["value_result"]});
        compare(case["name"].as_str().unwrap(), &actual, &wanted, &mut failures);
    }
    assert!(scenes.len() > 25);
    assert!(
        failures.is_empty(),
        "{} differ, first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(4)]
    );
}

#[test]
fn player_action_checks_and_previews_as_python() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/player_action_check_vectors.json")).expect("valid JSON");
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    let runtimes = Runtimes {
        documents: vectors["documents"].as_object().unwrap(),
        riichi: hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()),
        root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    for case in cases {
        compare(case["name"].as_str().unwrap(), &record(case, &runtimes), case, &mut failures);
    }
    let inputs = vectors["recorded_inputs"].as_array().unwrap();
    let recorded = vectors["recorded"].as_array().unwrap();
    assert_eq!(inputs.len(), recorded.len());
    for (index, (input, wanted)) in inputs.iter().zip(recorded).enumerate() {
        let name = format!(
            "recorded {index} {} {} {}",
            input["kind"],
            input["package_id"].as_str().unwrap(),
            input["declaration"]["name"]
        );
        compare(&name, &record(input, &runtimes), &expected_check(input, wanted), &mut failures);
    }
    assert!(cases.len() > 50);
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len() + inputs.len(),
        &failures[..failures.len().min(6)]
    );
}

/// A check reads the map once for as long as nothing writes to it. What it read is gone with its
/// answer: the one checker, asked about every recorded campaign in turn and then about each of them
/// again from the last to the first (another campaign's map in between, a step taken back), answers
/// each as a new one does.
#[test]
fn a_check_remembers_nothing_for_the_next_one() {
    let vectors: Json =
        serde_json::from_str(include_str!("vectors/player_action_check_vectors.json")).expect("valid JSON");
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    let runtimes = Runtimes {
        documents: vectors["documents"].as_object().unwrap(),
        riichi: hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()),
        root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let mut groups: HashMap<String, Vec<&Json>> = HashMap::new();
    for case in ["cases", "recorded_inputs"].iter().flat_map(|list| vectors[*list].as_array().unwrap()) {
        let one = json!([case["kind"], case["runtime"], case["package_id"], case["declaration"]]);
        groups.entry(one.to_string()).or_default().push(case);
    }
    let mut states_of_the_largest = 0;
    for cases in groups.values() {
        let kept = answers(cases[0], &runtimes);
        let alone: Vec<Json> = cases.iter().map(|case| record(case, &runtimes)).collect();
        let there: Vec<Json> = cases.iter().map(|case| answer(&kept, case)).collect();
        let mut back: Vec<Json> = cases.iter().rev().map(|case| answer(&kept, case)).collect();
        back.reverse();
        assert_eq!(there, alone);
        assert_eq!(back, alone);
        let states: BTreeSet<String> = cases.iter().map(|case| case["state"].to_string()).collect();
        states_of_the_largest = states_of_the_largest.max(states.len());
    }
    assert!(states_of_the_largest > 3, "one checker saw {states_of_the_largest} states");
}

/// A value with every `{"__shared__": key}` replaced by its shared value, at any depth.
fn expand(value: &Json, shared: &Json) -> Json {
    match value {
        Json::Object(map) if map.len() == 1 && map.contains_key("__shared__") => {
            expand(&shared[map["__shared__"].as_str().unwrap()], shared)
        }
        Json::Object(map) => Json::Object(map.iter().map(|(k, v)| (k.clone(), expand(v, shared))).collect()),
        Json::Array(items) => Json::Array(items.iter().map(|item| expand(item, shared)).collect()),
        other => other.clone(),
    }
}

/// The test audit's recording (`player_action_check_runs.json.gz`): every distinct checker and
/// previewer call 0.4.1's tests made, with the tests that made it.
#[test]
fn recorded_test_checks_and_previews_as_python() {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("vectors/player_action_check_runs.json.gz")[..])
        .read_to_string(&mut text)
        .unwrap();
    let vectors: Json = serde_json::from_str(&text).unwrap();
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    let runtimes = Runtimes {
        documents: vectors["documents"].as_object().unwrap(),
        riichi: hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()),
        root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    let shared = &vectors["shared"];
    let cases = vectors["cases"].as_array().unwrap();
    assert!(!cases.is_empty());
    // Recorded on Windows; elsewhere the few previews whose path geometry differs by C library are
    // 0.4.1's, recorded on Linux.
    #[cfg(windows)]
    let overrides = Json::Null;
    #[cfg(not(windows))]
    let overrides: Json =
        serde_json::from_str(include_str!("vectors/player_action_check_runs.linux-overrides.json")).unwrap();
    // The port's deliberate differences (`docs/rust-port/ledger/port-differences.md`), on every
    // platform.
    let differences: Json =
        serde_json::from_str(include_str!("vectors/player_action_check_runs.port-differences.json")).unwrap();
    let mut failures = Vec::new();
    for case in cases {
        let input = expand(case, shared);
        let name = format!("{} {} ({})", input["kind"], input["identity"], input["tests"]);
        let identity = case["identity"].as_str().unwrap();
        let wanted = differences["records"]
            .get(identity)
            .or_else(|| overrides["records"].get(identity))
            .unwrap_or(&case["record"]);
        compare(&name, &record(&input, &runtimes), &expected_check(&input, wanted), &mut failures);
    }
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
