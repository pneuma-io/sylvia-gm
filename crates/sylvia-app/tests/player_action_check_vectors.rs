//! Compare sylvia-app's player-action checker and previewer (`package_runtime`) and the
//! player-known scene (`tactical_grid`) with 0.4.1's recorded answers.

use serde_json::{json, Value as Json};
use std::collections::BTreeSet;
use std::path::Path;
use sylvia_app::package_mechanic::Seen;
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

/// The turn budget 0.4.1 kept on SRD Lite's fight record, on the creature whose turn it is, where the
/// ruleset keeps it now (D234), so a recorded state with something spent still has it spent.
fn budget_on_the_creature(state: &mut serde_json::Map<String, Json>) {
    let Some(combat) = state.get_mut("sylvia.srd-lite.bg3.combat").and_then(Json::as_object_mut) else {
        return;
    };
    if combat.get("turn_active") != Some(&json!(true)) {
        return;
    }
    let kept = ["movement_remaining", "movement_spent", "dashes_taken"];
    let mut budget: Vec<_> =
        kept.iter().filter_map(|field| Some((*field, combat.shift_remove(*field)?))).collect();
    let left = |available: Option<Json>| json!(i64::from(available != Some(json!(false))));
    budget.push(("action", left(combat.shift_remove("action_available"))));
    budget.push(("attack", combat.shift_remove("attacks_remaining").unwrap_or(json!(0))));
    combat.insert("turns_running".into(), json!(true));
    let actor = combat["active_actor"].as_str().unwrap_or_default().to_owned();
    let entity = state.get_mut("sylvia.srd-lite.bg3.entities").and_then(|all| all.get_mut(&actor));
    if let Some(entity) = entity.and_then(Json::as_object_mut) {
        budget.push(("bonus_action", left(entity.shift_remove("bonus_action_available"))));
        entity.extend(budget.into_iter().map(|(field, value)| (field.to_owned(), value)));
    }
}

/// One case's record, in the generator's shape.
fn record(case: &Json, runtimes: &Runtimes<'_>) -> Json {
    let mut state = case["state"].as_object().unwrap().clone();
    budget_on_the_creature(&mut state);
    answer(case, runtimes, &state)
}

fn answer(case: &Json, runtimes: &Runtimes<'_>, state: &serde_json::Map<String, Json>) -> Json {
    let data = runtimes.bytes(&case["runtime"]);
    let (package_id, tool) = (case["package_id"].as_str().unwrap(), declaration(&case["declaration"]));
    let (parameters, participants) =
        (case["parameters"].as_object().unwrap(), case["participants"].as_object().unwrap());
    let failure = |error: PackageRuntimeFailure| match error {
        PackageRuntimeFailure::Rejected(error) => {
            json!({"materialize": ["PackageRuntimeError", error.message]})
        }
        PackageRuntimeFailure::Uncaught { class, message } => json!({"materialize": [class, message]}),
    };
    with_identity_shuffle_for_vectors(|| {
        if case["kind"] == "check" {
            match materialize_player_action_checker(package_id, &tool, &data) {
                Err(error) => failure(error),
                Ok(checker) => {
                    let seen = Seen { state: state.clone(), participants: participants.clone() };
                    json!({"reason": checker.decide(parameters, &seen, &BTreeSet::new()).reason})
                }
            }
        } else {
            match materialize_player_action_previewer(package_id, &tool, &data) {
                Err(error) => failure(error),
                Ok(previewer) => json!({"preview": previewer.preview(parameters, state, participants)}),
            }
        }
    })
}

// D72 and D234. Keep the recorded answers and account only for SRD Lite's changed
// cast refusal, and for the move preview giving its feet a unit (move-names-who-may-attack).
// Preview data, eligibility and all other reasons still compare exactly.
fn expected_check(input: &Json, wanted: &Json) -> Json {
    if input["package_id"] == "sylvia.srd-lite.bg3"
        && input["declaration"]["name"] == "cast_spell"
        && wanted == &json!({"reason": "Casting needs this creature's available combat action."})
    {
        return json!({"reason": "No Action left"});
    }
    let mut wanted = wanted.clone();
    for row in move_preview_rows(input, &mut wanted).into_iter().flatten() {
        if row["label"] == "Movement spent" {
            row["label"] = json!("Movement spent (feet)");
        }
    }
    wanted
}

/// The rows of SRD Lite's move preview, when `answer` is one.
fn move_preview_rows<'a>(input: &Json, answer: &'a mut Json) -> Option<&'a mut Vec<Json>> {
    let moves = input["package_id"] == "sylvia.srd-lite.bg3"
        && input["declaration"]["name"] == "move_srd_scene_creature"
        && input["kind"] == "preview";
    answer.pointer_mut("/preview/preview/summary").filter(|_| moves)?.as_array_mut()
}

/// 0.4.1's move preview had no line for who may attack on the way (move-names-who-may-attack): takes
/// it out of `answer`, so that everything else still compares exactly, and says whether it was there.
fn take_move_warning(input: &Json, answer: &mut Json) -> bool {
    let Some(rows) = move_preview_rows(input, answer) else { return false };
    let before = rows.len();
    rows.retain(|row| {
        let text = row["value"].as_str().unwrap_or_default();
        let warns = text.ends_with(" may attack as you leave its reach")
            || text.ends_with(" may attack as you leave their reach");
        row["label"] != "Opportunity Attack" || !warns
    });
    rows.len() < before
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
        let mut actual = record(input, &runtimes);
        take_move_warning(input, &mut actual);
        compare(&name, &actual, &expected_check(input, wanted), &mut failures);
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
fn recorded_runs() -> (Json, Vec<u8>) {
    use std::io::Read;
    let mut text = String::new();
    flate2::read::GzDecoder::new(&include_bytes!("vectors/player_action_check_runs.json.gz")[..])
        .read_to_string(&mut text)
        .unwrap();
    let catalog: Json =
        serde_json::from_str(include_str!("vectors/catalog_tool_vectors.json")).expect("valid JSON");
    (serde_json::from_str(&text).unwrap(), hex(catalog["riichi"]["runtime_hex"].as_str().unwrap()))
}

/// A turn open when the campaign takes the update still has its budget where 0.4.1 kept it: every
/// recorded check gets a definite answer there, never that it couldn't be worked out.
#[test]
fn a_turn_open_at_the_update_gets_a_definite_answer() {
    let (vectors, riichi) = recorded_runs();
    let documents = vectors["documents"].as_object().unwrap();
    let runtimes = Runtimes { documents, riichi, root: Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") };
    let mut checked = 0;
    for case in vectors["cases"].as_array().unwrap() {
        let undetermined = json!({"reason": "This action's availability could not be determined"});
        if case["kind"] == "check" && case["record"] != undetermined {
            let input = expand(case, &vectors["shared"]);
            let given = answer(&input, &runtimes, input["state"].as_object().unwrap());
            assert_ne!(given, undetermined, "{}", input["tests"]);
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");
}

#[test]
fn recorded_test_checks_and_previews_as_python() {
    let (vectors, riichi) = recorded_runs();
    let runtimes = Runtimes {
        documents: vectors["documents"].as_object().unwrap(),
        riichi,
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
    let mut warned = 0;
    let mut failures = Vec::new();
    for case in cases {
        let input = expand(case, shared);
        let name = format!("{} {} ({})", input["kind"], input["identity"], input["tests"]);
        let identity = case["identity"].as_str().unwrap();
        let wanted = differences["records"]
            .get(identity)
            .or_else(|| overrides["records"].get(identity))
            .unwrap_or(&case["record"]);
        let mut actual = record(&input, &runtimes);
        warned += usize::from(take_move_warning(&input, &mut actual));
        compare(&name, &actual, &expected_check(&input, wanted), &mut failures);
    }
    assert!(warned > 0, "a recorded move that leaves an enemy's reach is warned about");
    assert!(
        failures.is_empty(),
        "{} of {} differ, first: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
