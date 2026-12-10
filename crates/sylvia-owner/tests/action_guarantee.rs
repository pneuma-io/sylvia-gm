//! The guarantee test over every action tool (docs/design/engine-actions.md, section 9): generated
//! calls of every public SRD Lite tool against the real owner and SQLite, checked against a small
//! model of the promise. A refusal saves nothing and is never `tool_execution_failed`; an accepted
//! call leaves no guarantee gap and no failed execution; and after any calls, ending the turn and
//! the fight succeed and leave nothing pending.
//!
//! Each tool starts from the same fixture: the bundled Rift Awakening party in a mapped fight with
//! a wolf, the bard's turn begun. The fixture's database is built once and copied for each tool.

use serde_json::{json, Value as J};
use std::path::{Path, PathBuf};
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::actions::{execute_action, ActionError, ActionExecution};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::{snapshots, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::initial_character_state::verify_initial_character_state;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, WriterRole};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "guarantee-campaign";
const OWNER: &str = "guarantee-owner";
/// The turn `prepare_campaign`'s campaign opens with.
const TURN: &str = "scenario-turn-0";
const PACKAGE: &str = "sylvia.srd-lite.bg3";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &str) -> J {
    serde_json::from_slice(&std::fs::read(repository().join(path)).unwrap()).unwrap()
}

/// One member of the shipped Rift Awakening party, and its SRD entity state as a ready campaign
/// stores it.
fn rift_member(index: usize, id: &str) -> (J, J) {
    let ready = read_json("app-data/campaign/ready-campaigns.json");
    let rift = ready["campaigns"].as_array().unwrap().iter().find(|c| c["id"] == "rift-awakening").unwrap();
    let member = &rift["party"][index];
    let character = &member["character"];
    let record = read_json("rulesets/srd-lite/package-record.json");
    let declaration = &record["participant_artifacts"][0];
    let mut data = character["participant"].as_object().unwrap().clone();
    data.insert("party_role".into(), json!("player_character"));
    let calculations: Vec<J> = declaration["initial_state_calculations"].as_array().unwrap().clone();
    let state = verify_initial_character_state(
        &J::Object(data.clone()),
        character["entity_state"].as_object().unwrap(),
        declaration["entity_state_schema"].as_object().unwrap(),
        &calculations,
        declaration.get("initial_state_validation"),
        character.get("setting_data"),
    )
    .unwrap();
    (
        json!({"id": id, "kind": declaration["kind"], "schema_id": declaration["schema_id"], "data": data}),
        J::Object(state),
    )
}

fn body(id: &str, at: [f64; 3], creature_type: &str) -> J {
    json!({
        "id": id, "map_id": "field", "position": at,
        "footprint": {"kind": "box", "half_extents": [0.4, 0.4]}, "height": 6, "facing": [1, 0],
        "active": true, "movement": "blocking", "visibility": "opaque",
        "metadata": {"participant_ref": id, "plane": "material", "lighting": "bright",
                     "creature_type": creature_type, "player": {"label": id, "kind": "creature"}}
    })
}

/// A scratch folder, removed afterwards.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("sylvia-guarantee-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None))
    })
    .await
    .unwrap()
    .unwrap()
}

async fn close(store: StoreHandle, thread: StoreThread) {
    drop(store);
    let _ = tokio::task::spawn_blocking(move || thread.join()).await;
}

/// One call: the owner's answer, as the model reads it.
enum Answer {
    Refused { code: String, message: String },
    Committed { result: JsonMap },
    Failed { result: JsonMap },
    Awaiting,
}

async fn call(store: &StoreHandle, sequence: &mut usize, tool: &str, parameters: J) -> Answer {
    *sequence += 1;
    let revision = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision;
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: format!("action-{sequence}"),
        idempotency_key: format!("key-{sequence}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: TURN.into(),
        package_id: PACKAGE.into(),
        tool_name: tool.into(),
        parameters: parameters.as_object().cloned().unwrap_or_default(),
        initiating_session_id: None,
    };
    match execute_action(store, OWNER, &command).await {
        Ok(ActionExecution::Receipt(receipt)) if receipt.status == ActionStatus::Committed => {
            Answer::Committed { result: receipt.result }
        }
        Ok(ActionExecution::Receipt(receipt)) => Answer::Failed { result: receipt.result },
        Ok(ActionExecution::AwaitingChoice(_)) => Answer::Awaiting,
        Err(ActionError::Domain(error)) => Answer::Refused {
            code: error.code().unwrap_or_default().to_owned(),
            message: error.message().to_owned(),
        },
        Err(ActionError::Store(error)) => {
            Answer::Refused { code: "store".into(), message: error.to_string() }
        }
    }
}

/// The fixture: the party and a wolf 30 ft away on a mapped field, the bard's turn begun.
async fn fixture(directory: &Path) -> PathBuf {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository()));
    let archive = bundled.bundled_srd_archive().unwrap();
    let (bard, bard_state) = rift_member(0, "neri");
    let scenario = json!({
        "participants": [bard],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
    });
    let path = directory.join("fixture.sqlite3");
    let (store, thread) = open(&path).await;
    let mut create = prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.unwrap();
    create.campaign_id = Some(CAMPAIGN.into());
    create_campaign(&store, &create).await.unwrap();
    assert_eq!(turns::current_open_turn(&store, CAMPAIGN).await.unwrap().as_deref(), Some(TURN));
    let mut sequence = 0;
    for (tool, parameters) in [
        (
            "prepare_srd_creature",
            json!({"creature_id": "wolf-1", "name": "Wolf", "source": "SRD 5.2.1 Wolf stat block.",
            "armor_class": 12, "hit_points": 11, "speed": 40, "size_rank": 2, "initiative_modifier": 2,
            "creature_type": "beast", "strength_score": 14, "dexterity_score": 15, "constitution_score": 12,
            "intelligence_score": 3, "wisdom_score": 12, "charisma_score": 6}),
        ),
        (
            "start_combat_encounter_entities",
            json!({"first_actor": "neri", "second_actor": "wolf-1",
            "first_surprised": false, "second_surprised": false, "tie_winner": "first",
            "combat_scenes": [{"format": 1,
                "map": {"id": "field", "revision": 1, "bounds": {"min": [-60, -60, 0], "max": [60, 60, 20]},
                        "grid": {"cell_size": 5, "unit": "ft", "origin": [-60, -60]},
                        "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
                "entities": [body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [30.0, 0.0, 0.0], "beast")],
                "geometry": [], "zones": [], "terrain": []}]}),
        ),
        ("begin_combat_turn", json!({})),
    ] {
        match call(&store, &mut sequence, tool, parameters).await {
            Answer::Committed { .. } => {}
            Answer::Refused { message, .. } => panic!("fixture {tool}: {message}"),
            _ => panic!("fixture {tool} did not commit"),
        }
    }
    close(store, thread).await;
    path
}

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

const IDS: [&str; 2] = ["neri", "wolf-1"];

/// A schema-valid value for one input, choosing among the fixture's ids where it names one.
fn value(schema: &J, rng: &mut Rng) -> J {
    if let Some(options) = schema["enum"].as_array() {
        return options[rng.below(options.len())].clone();
    }
    if schema.get("x-sylvia-gm-reference").is_some() {
        return json!(IDS[rng.below(IDS.len())]);
    }
    match schema["type"].as_str() {
        Some("boolean") => json!(rng.below(2) == 0),
        Some("integer") => {
            let low = schema["minimum"].as_i64().unwrap_or(0);
            let high = schema["maximum"].as_i64().unwrap_or(low + 10).min(low + 20);
            json!(low + rng.below((high - low + 1) as usize) as i64)
        }
        Some("number") => json!(schema["minimum"].as_f64().unwrap_or(0.0) + rng.below(30) as f64),
        Some("array") => {
            let minimum = schema["minItems"].as_u64().unwrap_or(0) as usize;
            J::Array((0..minimum.max(1)).map(|_| value(&schema["items"], rng)).collect())
        }
        Some("object") => {
            let required: Vec<&str> =
                schema["required"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
            let fields: JsonMap = schema["properties"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(name, _)| required.contains(&name.as_str()))
                .map(|(name, child)| (name.clone(), value(child, rng)))
                .collect();
            J::Object(fields)
        }
        // Free text that is no saved id: the engine reads a value naming an entity as that entity.
        _ => json!(["moonlit", "the north gate", "a quiet word"][rng.below(3)]),
    }
}

/// The "choices only" shape: every required choice, a few optional ones, and no fact.
fn choices_only(schema: &J, rng: &mut Rng) -> J {
    let required: Vec<&str> =
        schema["required"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
    let mut call = JsonMap::new();
    for (name, property) in schema["properties"].as_object().into_iter().flatten() {
        let hidden = property.get("x-sylvia-gm-model-hidden") == Some(&J::Bool(true))
            || property.get("x-sylvia-gm-derived").is_some();
        let fact = property.get("x-sylvia-gm-fact").is_some();
        if hidden || fact {
            continue;
        }
        if required.contains(&name.as_str()) || rng.below(4) == 0 {
            call.insert(name.clone(), value(property, rng));
        }
    }
    J::Object(call)
}

/// What the model finds wrong with one tool's calls, from the fixture.
async fn check_tool(fixture: &Path, directory: &Path, tool: &J, rng: &mut Rng) -> Vec<String> {
    let name = tool["name"].as_str().unwrap();
    let path = directory.join(format!("{name}.sqlite3"));
    std::fs::copy(fixture, &path).unwrap();
    let (store, thread) = open(&path).await;
    let mut problems = Vec::new();
    let mut sequence = 100;
    for attempt in 0..3 {
        let parameters = choices_only(&tool["input_schema"], rng);
        let before = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision;
        let answer = call(&store, &mut sequence, name, parameters.clone()).await;
        if std::env::var_os("SYLVIA_ACTION_GUARANTEE_VERBOSE").is_some() {
            println!(
                "CALL {name} #{attempt} {}",
                match &answer {
                    Answer::Refused { code, message } =>
                        format!("refused {code}: {}", message.chars().take(160).collect::<String>()),
                    Answer::Committed { .. } => "committed".into(),
                    Answer::Failed { .. } => "FAILED".into(),
                    Answer::Awaiting => "awaiting".into(),
                }
            );
        }
        match answer {
            Answer::Refused { code, message } => {
                let after = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.revision;
                if after != before {
                    problems.push(format!("{name} #{attempt}: refused ({code}) but the revision moved"));
                }
                if code == "tool_execution_failed" {
                    problems.push(format!("{name} #{attempt}: refused as tool_execution_failed: {message}"));
                }
            }
            Answer::Failed { result } => problems.push(format!(
                "{name} #{attempt}: accepted, then failed: {} ({parameters})",
                J::Object(result)
            )),
            Answer::Committed { result } => {
                if serde_json::to_string(&result).unwrap().contains(sylvia_app::action_guarantees::GAP) {
                    problems.push(format!("{name} #{attempt}: a guarantee gap ({parameters})"));
                }
            }
            Answer::Awaiting => problems.push(format!("{name} #{attempt}: awaits a choice ({parameters})")),
        }
    }
    for (boundary, parameters) in
        [("end_combat_turn", json!({})), ("end_combat_encounter", json!({"end_reason": "fighting_stopped"}))]
    {
        match call(&store, &mut sequence, boundary, parameters).await {
            Answer::Committed { .. } => {}
            Answer::Refused { code, message } if code != "tool_execution_failed" => {
                // A boundary refused because the fight already ended (the boundary tool is no
                // longer offered, or says so) is not a lock.
                if code != "tool_unavailable"
                    && !message.contains("not active")
                    && !message.contains("No combat")
                {
                    problems.push(format!("{name}: then {boundary} was refused ({code}): {message}"));
                }
            }
            Answer::Refused { message, .. } => {
                problems.push(format!("{name}: then {boundary} failed: {message}"))
            }
            Answer::Failed { result } => {
                problems.push(format!("{name}: then {boundary} failed: {}", J::Object(result)))
            }
            Answer::Awaiting => problems.push(format!("{name}: then {boundary} awaits a choice")),
        }
    }
    let state = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state;
    let pending = state
        .state
        .get(&format!("{PACKAGE}.state"))
        .map_or(J::Null, |lasting| lasting["pending_srd_actions"].clone());
    if pending.as_object().is_some_and(|open| !open.is_empty()) {
        problems.push(format!("{name}: something is still pending after the fight ended: {pending}"));
    }
    close(store, thread).await;
    let _ = std::fs::remove_file(&path);
    problems
}

#[test]
#[ignore = "a long SRD Lite sweep: docs/rust-port/check.sh runs it"]
fn every_tool_keeps_the_promise() {
    let scratch = Scratch::new("every-tool");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().build().unwrap();
    let record = read_json("rulesets/srd-lite/package-record.json");
    let only = std::env::var("SYLVIA_ACTION_GUARANTEE_TOOLS").ok();
    let problems: Vec<String> = runtime.block_on(async {
        let fixture = fixture(&scratch.0).await;
        let mut problems = Vec::new();
        for tool in record["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            if only.as_deref().is_some_and(|only| !only.split(',').any(|item| item == name)) {
                continue;
            }
            // Each tool's own stream, so a run of some tools repeats the full run's calls.
            let seed = name
                .bytes()
                .fold(0x5eed_0291_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
            let mut rng = Rng(seed | 1);
            problems.extend(check_tool(&fixture, &scratch.0, tool, &mut rng).await);
        }
        problems
    });
    for problem in &problems {
        println!("PROBLEM {problem}");
    }
    assert!(problems.is_empty(), "{} problems", problems.len());
}
