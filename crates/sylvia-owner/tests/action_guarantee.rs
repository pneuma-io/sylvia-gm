//! The guarantee test over every action tool (docs/design/engine-actions.md, section 9): generated
//! calls of every public SRD Lite tool against the real owner and SQLite, checked against a small
//! model of the promise that knows nothing of the Ruleset:
//!
//! 1. a refusal leaves the revision unchanged, has a code and a reason, names the input it
//!    blames in its field paths, and is never `tool_execution_failed`;
//! 2. an accepted call leaves no guarantee gap and no failed execution, and a choice it asks can
//!    be answered;
//! 3. every pending state an accepted call opens can be completed, and abandoned where its kind
//!    declares an abandon exit (the Ruleset's own `action_guarantees` declarations);
//! 4. after any calls, ending the turn and the fight succeed and leave nothing open.
//!
//! The calls come in five shapes: choices only, with every fact omitted; facts that contradict the
//! map; the target out of range; random schema-valid values; and theatre of the mind, where no
//! map answers a fact. They run in four fixtures built once each: the bundled Rift Awakening bard
//! in a mapped fight with a wolf 30 ft away, the same with the wolf 300 ft away, the map after the
//! fight (mapped exploration), the two with no map and no fight (SRD Lite fights always have a
//! map, so theatre of the mind is out of combat), the mapped fight on the wolf's turn, and a mapped
//! group fight of the bard and two wolves.
//!
//! Each tool's calls come from its own seeded stream, so a run of some tools
//! (`SYLVIA_ACTION_GUARANTEE_TOOLS`) repeats the full run's calls. `SYLVIA_ACTION_GUARANTEE_CASES`
//! sets the calls per tool and shape (2 by default), `SYLVIA_ACTION_GUARANTEE_SHARD=i/n` runs a
//! share of the tools, `SYLVIA_ACTION_GUARANTEE_JOBS` the tools checked at once, and
//! `SYLVIA_ACTION_GUARANTEE_VERBOSE` prints every call. A failing case is shrunk (steps, then
//! optional inputs, then values) and printed as a `REGRESSION` line; once fixed, it goes in
//! `tests/vectors/action_guarantee_regressions.json`, which `saved_regressions_keep_the_promise`
//! replays on every run.

use serde_json::{json, Value as J};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use sylvia_agent::builder::ruleset_tests::prepare_campaign;
use sylvia_app::authority::actions::{
    execute_action, resolve_mechanics_choice, ActionError, ActionExecution,
};
use sylvia_app::authority::campaign_creation::create_campaign;
use sylvia_app::authority::{snapshots, turns};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::initial_character_state::verify_initial_character_state;
use sylvia_base::JsonMap;
use sylvia_domain::authority::{ActionCommand, ActionStatus, ResolveMechanicsChoiceCommand, WriterRole};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "guarantee-campaign";
const OWNER: &str = "guarantee-owner";
/// The turn `prepare_campaign`'s campaign opens with.
const TURN: &str = "scenario-turn-0";
const PACKAGE: &str = "sylvia.srd-lite.bg3";
const REGRESSIONS: &str = "crates/sylvia-owner/tests/vectors/action_guarantee_regressions.json";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_json(path: &str) -> J {
    serde_json::from_slice(&std::fs::read(repository().join(path)).unwrap()).unwrap()
}

fn verbose() -> bool {
    std::env::var_os("SYLVIA_ACTION_GUARANTEE_VERBOSE").is_some()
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

async fn revision(store: &StoreHandle) -> i64 {
    snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.revision
}

/// Where a case runs: the fixtures, each built once.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Setting {
    /// A mapped fight, the wolf 30 ft from the bard, the bard's turn begun.
    Mapped,
    /// The same, the wolf 300 ft away.
    Far,
    /// The bard and the wolf with no map and no fight: theatre of the mind.
    Theatre,
    /// The map after the fight ended: mapped exploration.
    Exploring,
    /// The mapped fight on the wolf's turn: a creature acts.
    Creature,
    /// A mapped group fight of the bard and two wolves, the bard's turn begun.
    Group,
}

impl Setting {
    const ALL: [Setting; 6] = [
        Setting::Mapped,
        Setting::Far,
        Setting::Theatre,
        Setting::Exploring,
        Setting::Creature,
        Setting::Group,
    ];

    fn name(self) -> &'static str {
        match self {
            Setting::Mapped => "mapped",
            Setting::Far => "far",
            Setting::Theatre => "theatre",
            Setting::Exploring => "exploring",
            Setting::Creature => "creature",
            Setting::Group => "group",
        }
    }

    fn named(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|setting| setting.name() == name)
            .unwrap_or_else(|| panic!("setting {name}"))
    }
}

/// The calls' shapes (section 9), each with the setting it runs in.
#[derive(Clone, Copy, Debug)]
enum Shape {
    ChoicesOnly,
    ContradictingFacts,
    OutOfRange,
    Random,
    TheatreOfTheMind,
}

/// Each setting's shapes, run as one sequence of calls: a sequence copies its fixture once.
const RUNS: [(Setting, &[Shape]); 6] = [
    (Setting::Mapped, &[Shape::ChoicesOnly, Shape::ContradictingFacts, Shape::Random]),
    (Setting::Exploring, &[Shape::ChoicesOnly, Shape::ContradictingFacts]),
    (Setting::Far, &[Shape::OutOfRange]),
    (Setting::Theatre, &[Shape::TheatreOfTheMind]),
    (Setting::Creature, &[Shape::ChoicesOnly, Shape::Random]),
    (Setting::Group, &[Shape::ChoicesOnly]),
];

/// One call: the owner's answer, as the model reads it.
enum Answer {
    Refused {
        code: String,
        message: String,
        paths: Vec<String>,
        facts: Vec<J>,
    },
    Committed {
        result: JsonMap,
    },
    Failed {
        result: JsonMap,
    },
    /// A choice the owner couldn't take an answer for.
    Unanswerable {
        message: String,
    },
}

impl Answer {
    fn describe(&self) -> String {
        match self {
            Answer::Refused { code, message, paths, .. } => {
                format!("refused {code} {paths:?}: {}", message.chars().take(200).collect::<String>())
            }
            Answer::Committed { .. } => "committed".into(),
            Answer::Failed { result } => format!("FAILED {}", J::Object(result.clone())),
            Answer::Unanswerable { message } => format!("UNANSWERABLE {message}"),
        }
    }
}

fn refused(error: ActionError) -> Answer {
    match error {
        ActionError::Domain(error) => Answer::Refused {
            code: error.code().unwrap_or_default().to_owned(),
            message: error.message().to_owned(),
            paths: error.mechanics().map(|details| details.field_paths.clone()).unwrap_or_default(),
            facts: error.mechanics().map(|details| details.derived_facts.clone()).unwrap_or_default(),
        },
        ActionError::Store(error) => Answer::Refused {
            code: "store".into(),
            message: error.to_string(),
            paths: Vec::new(),
            facts: Vec::new(),
        },
    }
}

/// Runs one call; a choice it asks is answered with its first option, as many times as it asks.
async fn call(store: &StoreHandle, sequence: &mut usize, tool: &str, parameters: &J) -> Answer {
    *sequence += 1;
    let command = ActionCommand {
        campaign_id: CAMPAIGN.into(),
        action_id: format!("action-{sequence}"),
        idempotency_key: format!("key-{sequence}"),
        owner_id: OWNER.into(),
        writer: WriterRole::Dm,
        expected_revision: revision(store).await,
        turn_id: TURN.into(),
        package_id: PACKAGE.into(),
        tool_name: tool.into(),
        parameters: parameters.as_object().cloned().unwrap_or_default(),
        initiating_session_id: None,
    };
    let mut execution = execute_action(store, OWNER, &command).await;
    for answer in 0.. {
        match execution {
            Ok(ActionExecution::Receipt(receipt)) if receipt.status == ActionStatus::Committed => {
                return Answer::Committed { result: receipt.result }
            }
            Ok(ActionExecution::Receipt(receipt)) => return Answer::Failed { result: receipt.result },
            Err(error) => return refused(error),
            Ok(ActionExecution::AwaitingChoice(awaiting)) => {
                let Some(option) = awaiting.choice.options.first() else {
                    return Answer::Unanswerable {
                        message: format!("{} offers no option", awaiting.choice.choice_id),
                    };
                };
                if answer == 16 {
                    return Answer::Unanswerable { message: "it asks more than 16 choices".into() };
                }
                let resolution = ResolveMechanicsChoiceCommand {
                    campaign_id: CAMPAIGN.into(),
                    action_id: awaiting.action_id.clone(),
                    resolution_id: format!("resolution-{sequence}-{answer}"),
                    owner_id: OWNER.into(),
                    expected_revision: revision(store).await,
                    choice_id: awaiting.choice.choice_id.clone(),
                    option_id: option.option_id.clone(),
                    session_id: None,
                    choice_sequence: awaiting.choice_sequence,
                };
                execution = resolve_mechanics_choice(store, OWNER, &resolution).await;
                if let Err(error) = execution {
                    let refusal = refused(error);
                    return Answer::Unanswerable { message: refusal.describe() };
                }
            }
        }
    }
    unreachable!()
}

/// The fixture for one setting.
async fn fixture(directory: &Path, setting: Setting) -> PathBuf {
    fixture_of(directory, setting, rift_member(0, "neri"), 11).await
}

/// [`fixture`] with `bard` for its bard, and wolves of `wolf_hit_points`.
async fn fixture_of(
    directory: &Path,
    setting: Setting,
    (bard, bard_state): (J, J),
    wolf_hit_points: i64,
) -> PathBuf {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository()));
    let archive = bundled.bundled_srd_archive().unwrap();
    let scenario = json!({
        "participants": [bard],
        "initial_state": [{"key": "entities", "value": {"neri": bard_state}}],
    });
    let path = directory.join(format!("fixture-{}.sqlite3", setting.name()));
    let (store, thread) = open(&path).await;
    let mut create = prepare_campaign(&store, &archive, scenario.as_object().unwrap()).await.unwrap();
    create.campaign_id = Some(CAMPAIGN.into());
    create_campaign(&store, &create).await.unwrap();
    assert_eq!(turns::current_open_turn(&store, CAMPAIGN).await.unwrap().as_deref(), Some(TURN));
    let (reach, wolf_x) = if setting == Setting::Far { (400, 300.0) } else { (60, 30.0) };
    let mut entities =
        vec![body("neri", [0.0, 0.0, 0.0], "humanoid"), body("wolf-1", [wolf_x, 0.0, 0.0], "beast")];
    if setting == Setting::Group {
        entities.push(body("wolf-2", [0.0, 30.0, 0.0], "beast"));
    }
    let scenes = json!([{"format": 1,
        "map": {"id": "field", "revision": 1, "bounds": {"min": [-reach, -reach, 0], "max": [reach, reach, 20]},
                "grid": {"cell_size": 5, "unit": "ft", "origin": [-reach, -reach]},
                "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
        "entities": entities, "geometry": [], "zones": [], "terrain": []}]);
    let wolf = |id: &str| {
        json!({"creature_id": id, "name": "Wolf", "source": "SRD 5.2.1 Wolf stat block.",
        "armor_class": 12, "hit_points": wolf_hit_points, "speed": 40, "size_rank": 2, "initiative_modifier": 2,
        "creature_type": "beast", "strength_score": 14, "dexterity_score": 15, "constitution_score": 12,
        "intelligence_score": 3, "wisdom_score": 12, "charisma_score": 6})
    };
    let mut steps = vec![("prepare_srd_creature", wolf("wolf-1"))];
    match setting {
        Setting::Theatre => {}
        Setting::Group => {
            steps.push(("prepare_srd_creature", wolf("wolf-2")));
            steps.push((
                "start_group_combat_encounter",
                json!({"combatants": ["neri", "wolf-1", "wolf-2"], "combat_scenes": scenes}),
            ));
            steps.push(("begin_combat_turn", json!({})));
        }
        _ => {
            steps.push((
                "start_combat_encounter_entities",
                json!({"first_actor": "neri", "second_actor": "wolf-1", "first_surprised": false,
                    "second_surprised": false, "tie_winner": "first", "combat_scenes": scenes}),
            ));
            steps.push(("begin_combat_turn", json!({})));
        }
    }
    let mut sequence = 0;
    for (tool, parameters) in steps {
        match call(&store, &mut sequence, tool, &parameters).await {
            Answer::Committed { .. } => {}
            other => panic!("fixture {} {tool}: {}", setting.name(), other.describe()),
        }
    }
    // Whichever way initiative fell, the bard acts in each fight fixture, the wolf in `Creature`.
    let actor = if setting == Setting::Creature { "wolf-1" } else { "neri" };
    let advance = if setting == Setting::Group {
        "advance_group_combat_encounter_turn"
    } else {
        "advance_combat_encounter_turn"
    };
    let active = |state: &JsonMap| {
        state.get(&format!("{PACKAGE}.combat")).map(|combat| combat["active_actor"].clone())
    };
    for _ in 0..3 {
        if setting == Setting::Theatre
            || active(&snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.state) == Some(json!(actor))
        {
            break;
        }
        for tool in ["end_combat_turn", advance, "begin_combat_turn"] {
            match call(&store, &mut sequence, tool, &json!({})).await {
                Answer::Committed { .. } => {}
                other => panic!("fixture {} {tool}: {}", setting.name(), other.describe()),
            }
        }
    }
    if setting != Setting::Theatre {
        assert_eq!(
            active(&snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.state),
            Some(json!(actor)),
            "fixture {}",
            setting.name()
        );
    }
    if setting == Setting::Exploring {
        match call(&store, &mut sequence, "end_combat_encounter", &json!({"end_reason": "fighting_stopped"}))
            .await
        {
            Answer::Committed { .. } => {}
            other => panic!("fixture exploring end_combat_encounter: {}", other.describe()),
        }
        let state = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state;
        assert!(
            state
                .state
                .get(&format!("{PACKAGE}.state"))
                .is_some_and(|lasting| lasting["spatial_scene"].is_object()),
            "the map outlasts the fight"
        );
    }
    close(store, thread).await;
    path
}

/// A pending kind the Ruleset declares (`action_guarantees.pending`), as the model reads it.
struct Kind {
    kind: String,
    collection: String,
    kind_field: String,
    open_when: Option<(String, String)>,
    id_field: Option<String>,
    complete: (String, String),
    abandon: Option<(String, String)>,
}

fn kinds() -> Vec<Kind> {
    let text = std::fs::read_to_string(repository().join("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let runtime = sylvia_base::yaml::safe_load(&text).unwrap().to_json().unwrap();
    let exit = |exit: &J| {
        (exit["tool"].as_str().unwrap().to_owned(), exit["id_parameter"].as_str().unwrap().to_owned())
    };
    let text = |value: &J| value.as_str().map(str::to_owned);
    runtime["action_guarantees"]["pending"]
        .as_array()
        .unwrap()
        .iter()
        .map(|kind| Kind {
            kind: text(&kind["kind"]).unwrap(),
            collection: text(&kind["collection"]).unwrap(),
            kind_field: text(&kind["kind_field"]).unwrap(),
            open_when: kind["open_when"]
                .as_object()
                .map(|open| (text(&open["field"]).unwrap(), text(&open["equals"]).unwrap())),
            id_field: text(&kind["id_field"]),
            complete: exit(&kind["complete"]),
            abandon: kind["abandon"].is_object().then(|| exit(&kind["abandon"])),
        })
        .collect()
}

/// The open states, as (kind, id), in the package's saved state.
async fn open_states(store: &StoreHandle, kinds: &[Kind]) -> Vec<(String, J)> {
    let state = snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.state;
    let mut open = Vec::new();
    for kind in kinds {
        let mut parts = kind.collection.split('.');
        let mut value =
            state.get(&format!("{PACKAGE}.{}", parts.next().unwrap())).cloned().unwrap_or(J::Null);
        for part in parts {
            value = value.get(part).cloned().unwrap_or(J::Null);
        }
        let is_open = |entry: &J| {
            entry.get(&kind.kind_field).and_then(J::as_str) == Some(kind.kind.as_str())
                && kind.open_when.as_ref().is_none_or(|(field, equals)| {
                    entry.get(field).and_then(J::as_str) == Some(equals.as_str())
                })
        };
        match &kind.id_field {
            Some(field) if is_open(&value) && !value[field].is_null() => {
                open.push((kind.kind.clone(), value[field].clone()))
            }
            Some(_) => {}
            None => {
                for (id, entry) in value.as_object().into_iter().flatten() {
                    if is_open(entry) {
                        open.push((kind.kind.clone(), J::String(id.clone())));
                    }
                }
            }
        }
    }
    open
}

/// A sequence of calls in one setting. With `exit`, the named open state must be gone after the
/// calls: the case checks that exit (section 9, model rules 2 and 3).
#[derive(Clone, Debug)]
struct Case {
    setting: Setting,
    steps: Vec<(String, J)>,
    exit: Option<(String, J)>,
}

impl Case {
    fn to_json(&self) -> J {
        let mut case = json!({
            "setting": self.setting.name(),
            "steps": self.steps.iter().map(|(tool, parameters)| json!({"tool": tool, "parameters": parameters}))
                .collect::<Vec<_>>(),
        });
        if let Some((kind, id)) = &self.exit {
            case["exit_closes"] = json!({"kind": kind, "id": id});
        }
        case
    }

    fn from_json(case: &J) -> Self {
        Case {
            setting: Setting::named(case["setting"].as_str().unwrap()),
            steps: case["steps"]
                .as_array()
                .unwrap()
                .iter()
                .map(|step| (step["tool"].as_str().unwrap().to_owned(), step["parameters"].clone()))
                .collect(),
            exit: case
                .get("exit_closes")
                .map(|exit| (exit["kind"].as_str().unwrap().to_owned(), exit["id"].clone())),
        }
    }
}

/// What the model found wrong, by kind, so shrinking keeps the same kind of failure.
#[derive(Clone, Debug)]
struct Problem {
    kind: &'static str,
    text: String,
}

/// What everything shares: the fixtures, the tools' schemas and the declared pending kinds.
struct Shared {
    directory: PathBuf,
    fixtures: BTreeMap<Setting, PathBuf>,
    schemas: BTreeMap<String, J>,
    kinds: Vec<Kind>,
    copies: AtomicUsize,
}

/// The input names a refusal blames: each `input 'NAME'` in its reason that is an input of the tool.
fn blamed(message: &str, schema: &J) -> Vec<String> {
    let lower = message.to_lowercase();
    let mut names = Vec::new();
    let mut rest = lower.as_str();
    while let Some(at) = rest.find("input '") {
        rest = &rest[at + 7..];
        if let Some(end) = rest.find('\'') {
            let name = &rest[..end];
            if schema["properties"].get(name).is_some() && !names.iter().any(|known| known == name) {
                names.push(name.to_owned());
            }
            rest = &rest[end..];
        }
    }
    names
}

/// The model's verdict on one answer.
fn judge(tool: &str, step: usize, answer: &Answer, moved: bool, schema: &J, problems: &mut Vec<Problem>) {
    let mut problem =
        |kind, text: String| problems.push(Problem { kind, text: format!("{tool} step {step}: {text}") });
    match answer {
        Answer::Refused { code, message, paths, facts } => {
            if moved {
                problem("refusal_saved", format!("refused ({code}) but the revision moved"));
            }
            if code == "tool_execution_failed" {
                problem("refused_as_defect", format!("refused as tool_execution_failed: {message}"));
            }
            if code.is_empty() || message.trim().is_empty() {
                problem(
                    "refusal_unexplained",
                    format!("a refusal without a code or reason: {code:?} {message:?}"),
                );
            }
            for name in blamed(message, schema) {
                let named = paths.iter().any(|path| {
                    path == &name
                        || path.starts_with(&format!("{name}."))
                        || path.starts_with(&format!("{name}["))
                });
                // Map measurements are returned as facts. Only arguments the caller can
                // correct belong in field_paths. A failed measurement still needs a path.
                let measured = facts
                    .iter()
                    .any(|fact| fact["input"].as_str() == Some(name.as_str()) && !fact["value"].is_null());
                if measured && named {
                    problem("measured_field", format!("asks for a correction to measured input '{name}'"));
                }
                if !measured && !named {
                    problem(
                        "refusal_without_path",
                        format!("blames input '{name}' but its field paths are {paths:?}: {message}"),
                    );
                }
            }
        }
        Answer::Failed { result } => {
            problem("accepted_then_failed", format!("accepted, then failed: {}", J::Object(result.clone())))
        }
        Answer::Committed { result } => {
            if serde_json::to_string(result).unwrap().contains(sylvia_app::action_guarantees::GAP) {
                problem("guarantee_gap", format!("a guarantee gap: {}", J::Object(result.clone())));
            }
        }
        Answer::Unanswerable { message } => {
            problem("choice_unanswerable", format!("asks a choice it can't take: {message}"))
        }
    }
}

/// Runs a case from its fixture and returns the model's problems, and the states each step opened.
async fn run_case(shared: &Shared, case: &Case) -> (Vec<Problem>, Vec<(usize, String, J)>) {
    let copy = shared.copies.fetch_add(1, Ordering::Relaxed);
    let path = shared.directory.join(format!("case-{copy}.sqlite3"));
    std::fs::copy(&shared.fixtures[&case.setting], &path).unwrap();
    let (store, thread) = open(&path).await;
    let mut problems = Vec::new();
    let mut opened = Vec::new();
    let mut sequence = 100;
    let mut seen = open_states(&store, &shared.kinds).await;
    for (step, (tool, parameters)) in case.steps.iter().enumerate() {
        let before = revision(&store).await;
        let answer = call(&store, &mut sequence, tool, parameters).await;
        if verbose() {
            println!("CALL {} {tool} {parameters} -> {}", case.setting.name(), answer.describe());
        }
        let moved = revision(&store).await != before;
        judge(tool, step, &answer, moved, &shared.schemas[tool], &mut problems);
        if matches!(answer, Answer::Committed { .. }) {
            for state in open_states(&store, &shared.kinds).await {
                if !seen.contains(&state) {
                    opened.push((step, state.0.clone(), state.1.clone()));
                    seen.push(state);
                }
            }
        }
    }
    if let Some((kind, id)) = &case.exit {
        if open_states(&store, &shared.kinds).await.contains(&(kind.clone(), id.clone())) {
            problems.push(Problem {
                kind: "exit_left_open",
                text: format!("{kind} {id} is still open after its exit"),
            });
        }
    }
    for (boundary, parameters) in
        [("end_combat_turn", json!({})), ("end_combat_encounter", json!({"end_reason": "fighting_stopped"}))]
    {
        let answer = call(&store, &mut sequence, boundary, &parameters).await;
        if verbose() {
            println!("CALL {} {boundary} -> {}", case.setting.name(), answer.describe());
        }
        match answer {
            Answer::Committed { .. } => {}
            // A boundary refused because no fight is running (the tool isn't offered, or says so)
            // is not a lock.
            Answer::Refused { code, message, .. }
                if code == "tool_unavailable"
                    || message.contains("not active")
                    || message.contains("No combat") => {}
            other => problems.push(Problem {
                kind: "boundary_refused",
                text: format!("then {boundary}: {}", other.describe()),
            }),
        }
    }
    let left = open_states(&store, &shared.kinds).await;
    if !left.is_empty() {
        problems
            .push(Problem { kind: "left_open", text: format!("still open after the fight ended: {left:?}") });
    }
    close(store, thread).await;
    let _ = std::fs::remove_file(&path);
    (problems, opened)
}

/// A small deterministic generator (xorshift64*).
struct Rng(u64);

impl Rng {
    fn seeded(name: &str, run: usize) -> Self {
        let hash = name
            .bytes()
            .fold(0x5eed_0291_u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
        Rng((hash ^ (run as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15)) | 1)
    }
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

/// A schema-valid value for one input. `wide` spreads further: any integer in range, optional
/// fields, longer arrays and an id nothing is saved under.
fn value(schema: &J, rng: &mut Rng, wide: bool) -> J {
    if let Some(options) = schema["enum"].as_array() {
        return options[rng.below(options.len())].clone();
    }
    if schema.get("x-sylvia-gm-reference").is_some() {
        if wide && rng.below(5) == 0 {
            return json!("nobody");
        }
        return json!(IDS[rng.below(IDS.len())]);
    }
    match schema["type"].as_str() {
        Some("boolean") => json!(rng.below(2) == 0),
        Some("integer") => {
            let low = schema["minimum"].as_i64().unwrap_or(if wide { -5 } else { 0 });
            let span = if wide { 200 } else { 20 };
            let high = schema["maximum"].as_i64().unwrap_or(low + span).min(low + span);
            json!(low + rng.below((high - low + 1) as usize) as i64)
        }
        Some("number") => {
            json!(schema["minimum"].as_f64().unwrap_or(0.0) + rng.below(if wide { 400 } else { 30 }) as f64)
        }
        Some("array") => {
            let minimum = schema["minItems"].as_u64().unwrap_or(0) as usize;
            let maximum = schema["maxItems"].as_u64().map_or(usize::MAX, |most| most as usize);
            let count = if wide { minimum + rng.below(4) } else { minimum.max(1) }.min(maximum);
            J::Array((0..count).map(|_| value(&schema["items"], rng, wide)).collect())
        }
        Some("object") => {
            let required: Vec<&str> =
                schema["required"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
            let mut fields = JsonMap::new();
            for (name, child) in schema["properties"].as_object().into_iter().flatten() {
                if required.contains(&name.as_str()) || (wide && rng.below(3) == 0) {
                    fields.insert(name.clone(), value(child, rng, wide));
                }
            }
            J::Object(fields)
        }
        // Free text that is no saved id: the engine reads a value naming an entity as that entity.
        _ => json!(["moonlit", "the north gate", "a quiet word"][rng.below(3)]),
    }
}

/// A value for a fact that the mapped fixtures contradict (the bard and the wolf 30 ft apart, in
/// bright light, on open ground, neither mounted nor charmed), where the input's type allows one.
fn contradiction(fact: &str, schema: &J, rng: &mut Rng) -> J {
    let wrong = match fact {
        "distance" | "space_distance" => json!(5),
        "touch"
        | "within_5_feet"
        | "unseen"
        | "unseen_by"
        | "cover"
        | "half_cover"
        | "three_quarters_cover"
        | "mounted"
        | "charmed_by" => json!(true),
        "sight" | "seen_by" | "seen_or_heard_by" | "hearing" | "same_plane" | "clear_path" => json!(false),
        "medicine_modifier" => json!(9),
        _ => return value(schema, rng, false),
    };
    let fits = match schema["type"].as_str() {
        Some("boolean") => wrong.is_boolean(),
        Some("integer") | Some("number") => wrong.is_number(),
        _ => false,
    };
    if fits {
        wrong
    } else {
        value(schema, rng, false)
    }
}

/// One generated call of `schema` in `shape`.
fn generate(schema: &J, shape: Shape, rng: &mut Rng) -> J {
    let required: Vec<&str> =
        schema["required"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
    let mut call = JsonMap::new();
    for (name, property) in schema["properties"].as_object().into_iter().flatten() {
        let hidden = property.get("x-sylvia-gm-model-hidden") == Some(&J::Bool(true))
            || property.get("x-sylvia-gm-derived").is_some();
        if hidden {
            continue;
        }
        let needed = required.contains(&name.as_str());
        let given = match property.get("x-sylvia-gm-fact") {
            Some(fact) => match shape {
                Shape::ContradictingFacts => {
                    Some(contradiction(fact["fact"].as_str().unwrap_or_default(), property, rng))
                }
                Shape::Random if needed || rng.below(2) == 0 => Some(value(property, rng, true)),
                _ => None,
            },
            None => match shape {
                Shape::Random if needed || rng.below(2) == 0 => Some(value(property, rng, true)),
                Shape::Random => None,
                _ if needed || rng.below(4) == 0 => Some(value(property, rng, false)),
                _ => None,
            },
        };
        if let Some(given) = given {
            call.insert(name.clone(), given);
        }
    }
    J::Object(call)
}

/// The cases that check each state a case opened: its completion, and its abandon exit if it has one.
fn exit_cases(shared: &Shared, case: &Case, opened: &[(usize, String, J)], rng: &mut Rng) -> Vec<Case> {
    let mut cases = Vec::new();
    for (step, kind, id) in opened {
        let declared = shared.kinds.iter().find(|declared| &declared.kind == kind).unwrap();
        let prefix = case.steps[..=*step].to_vec();
        let mut exits = vec![(declared.complete.clone(), true)];
        exits.extend(declared.abandon.clone().map(|abandon| (abandon, false)));
        for ((tool, id_parameter), complete) in exits {
            let mut steps = prefix.clone();
            // A completion may need the GM's choices: a few tries, each refused one saving nothing.
            for _ in 0..if complete { 3 } else { 1 } {
                let mut parameters = generate(&shared.schemas[&tool], Shape::ChoicesOnly, rng);
                parameters[&id_parameter] = id.clone();
                steps.push((tool.clone(), parameters));
            }
            cases.push(Case { setting: case.setting, steps, exit: Some((kind.clone(), id.clone())) });
        }
    }
    cases
}

/// Shrinks a failing case: steps first, then optional inputs, then values; it keeps any change
/// that still fails with a problem of the same kind.
async fn shrink(shared: &Shared, case: Case, kind: &str) -> Case {
    let fails = |problems: &[Problem]| problems.iter().any(|problem| problem.kind == kind);
    let mut best = case;
    let mut index = 0;
    while index < best.steps.len() && best.steps.len() > 1 {
        let mut smaller = best.clone();
        smaller.steps.remove(index);
        if fails(&run_case(shared, &smaller).await.0) {
            best = smaller;
        } else {
            index += 1;
        }
    }
    for step in 0..best.steps.len() {
        let (tool, parameters) = best.steps[step].clone();
        let required: Vec<String> = shared.schemas[&tool]["required"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str().map(str::to_owned))
            .collect();
        for name in parameters.as_object().into_iter().flatten().map(|(name, _)| name.clone()) {
            let mut smaller = best.clone();
            let J::Object(inputs) = &mut smaller.steps[step].1 else { continue };
            if !required.contains(&name) {
                inputs.remove(&name);
            } else {
                let plain = value(&shared.schemas[&tool]["properties"][&name], &mut Rng(1), false);
                if inputs.get(&name) == Some(&plain) {
                    continue;
                }
                inputs.insert(name.clone(), plain);
            }
            if fails(&run_case(shared, &smaller).await.0) {
                best = smaller;
            }
        }
    }
    best
}

/// Checks one tool in every run: its problems, and a shrunk case for the first of each kind.
/// One tool's problems, and a shrunk case for each failing sequence.
type Checked = (Vec<String>, Vec<J>);

async fn check_tool(shared: &Shared, name: &str, cases_per_run: usize) -> Checked {
    let mut problems = Vec::new();
    let mut regressions = Vec::new();
    for (run, (setting, shapes)) in RUNS.into_iter().enumerate() {
        let mut rng = Rng::seeded(name, run);
        let mut steps: Vec<(String, J)> = Vec::new();
        for shape in shapes {
            for _ in 0..cases_per_run {
                steps.push((name.to_owned(), generate(&shared.schemas[name], *shape, &mut rng)));
            }
        }
        let case = Case { setting, steps, exit: None };
        let (found, opened) = run_case(shared, &case).await;
        let mut failing: Vec<(Case, Vec<Problem>)> = vec![(case.clone(), found)];
        for exit in exit_cases(shared, &case, &opened, &mut rng) {
            let (found, _) = run_case(shared, &exit).await;
            failing.push((exit, found));
        }
        for (case, found) in failing {
            let Some(first) = found.first() else { continue };
            for problem in &found {
                problems.push(format!("{name} in {}: {}", setting.name(), problem.text));
            }
            let small = shrink(shared, case, first.kind).await;
            let mut saved = small.to_json();
            saved["found"] = json!(format!("{}: {}", first.kind, first.text));
            regressions.push(saved);
        }
    }
    (problems, regressions)
}

fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// Builds the shared fixtures; `settings` limits them to what a run needs.
async fn shared(directory: &Path, settings: &[Setting]) -> Shared {
    let record = read_json("rulesets/srd-lite/package-record.json");
    let schemas = record["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| (tool["name"].as_str().unwrap().to_owned(), tool["input_schema"].clone()))
        .collect();
    let mut fixtures = BTreeMap::new();
    for setting in settings {
        fixtures.insert(*setting, fixture(directory, *setting).await);
    }
    Shared { directory: directory.to_owned(), fixtures, schemas, kinds: kinds(), copies: AtomicUsize::new(0) }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap()
}

#[test]
#[ignore = "a long SRD Lite sweep: docs/rust-port/check.sh runs it"]
fn every_tool_keeps_the_promise() {
    let scratch = Scratch::new("every-tool");
    let shared = Arc::new(runtime().block_on(shared(&scratch.0, &Setting::ALL)));
    let only = environment("SYLVIA_ACTION_GUARANTEE_TOOLS");
    let cases_per_run: usize =
        environment("SYLVIA_ACTION_GUARANTEE_CASES").map_or(2, |cases| cases.parse().unwrap());
    let (share, shares): (usize, usize) =
        environment("SYLVIA_ACTION_GUARANTEE_SHARD").map_or((1, 1), |shard| {
            let (share, shares) = shard.split_once('/').unwrap();
            (share.parse().unwrap(), shares.parse().unwrap())
        });
    let tools: Vec<String> = shared
        .schemas
        .keys()
        .enumerate()
        .filter(|(index, _)| index % shares == share - 1)
        .map(|(_, name)| name.clone())
        .filter(|name| only.as_deref().is_none_or(|only| only.split(',').any(|item| item == name)))
        .collect();
    let jobs = environment("SYLVIA_ACTION_GUARANTEE_JOBS")
        .map_or_else(
            || std::thread::available_parallelism().map_or(4, |count| count.get()),
            |jobs| jobs.parse().unwrap(),
        )
        .clamp(1, 16);
    let next = Arc::new(AtomicUsize::new(0));
    let tools = Arc::new(tools);
    let workers: Vec<_> = (0..jobs)
        .map(|_| {
            let (shared, next, tools) = (shared.clone(), next.clone(), tools.clone());
            std::thread::spawn(move || {
                let runtime = runtime();
                let mut found = Vec::new();
                while let Some(name) = tools.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let started = std::time::Instant::now();
                    let checked = runtime.block_on(check_tool(&shared, name, cases_per_run));
                    println!("TOOL {name} {:.1} s", started.elapsed().as_secs_f64());
                    found.push((name.clone(), checked));
                }
                found
            })
        })
        .collect();
    let mut results: Vec<(String, Checked)> =
        workers.into_iter().flat_map(|worker| worker.join().unwrap()).collect();
    results.sort_by(|a, b| a.0.cmp(&b.0));
    let mut count = 0;
    for (_, (problems, regressions)) in &results {
        for problem in problems {
            println!("PROBLEM {problem}");
            count += 1;
        }
        for regression in regressions {
            println!("REGRESSION {regression}");
        }
    }
    println!("checked {} tools, {cases_per_run} calls per tool and shape", tools.len());
    assert_eq!(count, 0, "{count} problems; each REGRESSION line is a shrunk case for {REGRESSIONS}");
}

/// Every saved regression, replayed: each was a broken promise once, and keeps it now.
#[test]
fn saved_regressions_keep_the_promise() {
    let saved = read_json(REGRESSIONS);
    let cases: Vec<Case> = saved["cases"].as_array().unwrap().iter().map(Case::from_json).collect();
    assert!(!cases.is_empty());
    let mut settings: Vec<Setting> = cases.iter().map(|case| case.setting).collect();
    settings.sort();
    settings.dedup();
    let scratch = Scratch::new("regressions");
    let runtime = runtime();
    let shared = runtime.block_on(shared(&scratch.0, &settings));
    let mut problems = Vec::new();
    for (index, case) in cases.iter().enumerate() {
        for problem in runtime.block_on(run_case(&shared, case)).0 {
            problems.push(format!("case {index} ({}): {}", saved["cases"][index]["found"], problem.text));
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
}

/// The wolf's hit points after the bard begins `spell` at it and her turn ends with it unfinished.
/// With `refused_first`, the GM ends the fight as won before that, which the standing wolf refuses.
async fn wolf_after_unfinished(fixture: &Path, copy: &Path, spell: &str, refused_first: bool) -> J {
    std::fs::copy(fixture, copy).unwrap();
    let (store, thread) = open(copy).await;
    let mut sequence = 100;
    let slot = if spell == "vicious_mockery" { "cantrip" } else { "spell_slot_1" };
    let begun = json!({"spell": spell, "caster": "neri", "caster_state": "neri", "slot_resource": slot,
        "target": "wolf-1", "verbal_component_available": true, "somatic_component_available": true});
    let answer = call(&store, &mut sequence, "begin_srd_spell_action", &begun).await;
    assert!(matches!(answer, Answer::Committed { .. }), "{spell}: {}", answer.describe());
    if refused_first {
        let won = json!({"end_reason": "one_side_defeated"});
        let answer = call(&store, &mut sequence, "end_combat_encounter", &won).await;
        assert!(matches!(answer, Answer::Refused { .. }), "{spell}: {}", answer.describe());
    }
    let answer = call(&store, &mut sequence, "end_combat_turn", &json!({})).await;
    assert!(matches!(answer, Answer::Committed { .. }), "{spell}: {}", answer.describe());
    let state = snapshots::snapshot(&store, CAMPAIGN).await.unwrap().state.state;
    close(store, thread).await;
    std::fs::remove_file(copy).unwrap();
    state[&format!("{PACKAGE}.entities")]["wolf-1"]["hp"].clone()
}

/// A refused end of the fight saves nothing, the spell it finished included, and trying again gives
/// the spell the rolls it had: a refusal is not a second chance.
#[test]
fn an_unfinished_spell_keeps_its_rolls_after_a_refused_end() {
    let scratch = Scratch::new("same-rolls");
    let runtime = runtime();
    // No roll of either spell fells this wolf, so the rules refuse to end the fight as won.
    let wolf_hit_points = 60;
    let neri = rift_member(0, "neri");
    let fixture = runtime.block_on(fixture_of(&scratch.0, Setting::Mapped, neri, wolf_hit_points));
    let copy = scratch.0.join("play.sqlite3");
    let after = |refused_first| {
        ["vicious_mockery", "dissonant_whispers"]
            .map(|spell| runtime.block_on(wolf_after_unfinished(&fixture, &copy, spell, refused_first)))
    };
    let (once, again) = (after(false), after(true));
    println!("{once:?} {again:?}");
    assert_eq!(once, again);
}

/// Commit `tool`, which must be carried out.
async fn carried_out(store: &StoreHandle, sequence: &mut usize, tool: &str, parameters: J) -> JsonMap {
    match call(store, sequence, tool, &parameters).await {
        Answer::Committed { result } => result,
        other => panic!("{tool}: {}", other.describe()),
    }
}

/// Pass turns until it is the bard's.
async fn to_the_bard(store: &StoreHandle, sequence: &mut usize) {
    let combat = format!("{PACKAGE}.combat");
    for _ in 0..3 {
        carried_out(store, sequence, "begin_combat_turn", json!({})).await;
        if snapshots::snapshot(store, CAMPAIGN).await.unwrap().state.state[&combat]["active_actor"] == "neri"
        {
            return;
        }
        for tool in ["end_combat_turn", "advance_combat_encounter_turn"] {
            carried_out(store, sequence, tool, json!({})).await;
        }
    }
    panic!("the bard never had a turn");
}

/// The cards of the steps that finish the `spell` the bard leaves unfinished in each of four rounds,
/// in two fights with the same bear. With `refused_first`, each turn's end follows one the rules
/// refuse.
async fn unfinished_cards(fixture: &Path, copy: &Path, spell: &J, refused_first: bool) -> Vec<Vec<J>> {
    std::fs::copy(fixture, copy).unwrap();
    let (store, thread) = open(copy).await;
    let (mut sequence, mut cards) = (100, Vec::new());
    let stops = json!({"end_reason": "fighting_stopped"});
    carried_out(&store, &mut sequence, "end_combat_encounter", stops.clone()).await;
    let bear = json!({"creature_id": "bear-1", "name": "Bear", "source": "authored", "armor_class": 5,
        "hit_points": 400, "speed": 40, "size_rank": 3, "initiative_modifier": 2, "creature_type": "beast",
        "strength_score": 14, "dexterity_score": 15, "constitution_score": 12, "intelligence_score": 3,
        "wisdom_score": 12, "charisma_score": 6});
    carried_out(&store, &mut sequence, "prepare_srd_creature", bear).await;
    let bodies = [body("neri", [0.0, 0.0, 0.0], "humanoid"), body("bear-1", [30.0, 0.0, 0.0], "beast")];
    let fight = json!({"first_actor": "neri", "second_actor": "bear-1", "first_surprised": false,
        "second_surprised": false, "tie_winner": "first", "combat_scenes": [{"format": 1,
            "map": {"id": "field", "revision": 1, "bounds": {"min": [-60, -60, 0], "max": [60, 60, 20]},
                    "grid": {"cell_size": 5, "unit": "ft", "origin": [-60, -60]},
                    "layers": [{"id": "ground", "min_elevation": 0, "max_elevation": 20}]},
            "entities": bodies, "geometry": [], "zones": [], "terrain": []}]});
    let mut cast = json!({"caster": "neri", "caster_state": "neri", "verbal_component_available": true,
        "somatic_component_available": true});
    cast.as_object_mut().unwrap().extend(spell.as_object().unwrap().clone());
    for each in 1..=2 {
        // Initiative is rolled from the call's own number: a refused call in the fight before mustn't
        // change who goes first in this one.
        sequence = 1000 * each;
        carried_out(&store, &mut sequence, "start_combat_encounter_entities", fight.clone()).await;
        for _ in 0..4 {
            to_the_bard(&store, &mut sequence).await;
            carried_out(&store, &mut sequence, "begin_srd_spell_action", cast.clone()).await;
            if refused_first {
                let won = json!({"end_reason": "one_side_defeated"});
                let answer = call(&store, &mut sequence, "end_combat_encounter", &won).await;
                assert!(matches!(answer, Answer::Refused { .. }), "{}", answer.describe());
            }
            let ended = carried_out(&store, &mut sequence, "end_combat_turn", json!({})).await;
            let steps = ended["resolved_first"].as_array().expect("the spell is finished first");
            cards.push(steps.iter().map(|step| step["result_card"].clone()).collect());
            carried_out(&store, &mut sequence, "advance_combat_encounter_turn", json!({})).await;
        }
        carried_out(&store, &mut sequence, "end_combat_encounter", stops.clone()).await;
    }
    close(store, thread).await;
    std::fs::remove_file(copy).unwrap();
    cards
}

/// The same spell left unfinished at the same creature, round after round and in a later fight, rolls
/// anew each time; a refused end on the way changes none of the rolls.
#[test]
fn an_unfinished_spell_rolls_anew_on_every_occasion() {
    let scratch = Scratch::new("new-rolls");
    let runtime = runtime();
    let fixture = runtime.block_on(fixture(&scratch.0, Setting::Mapped));
    let copy = scratch.0.join("play.sqlite3");
    let cantrip = json!({"spell": "vicious_mockery", "slot_resource": "cantrip", "target": "bear-1"});
    // The bear's save against each.
    let rolls = |refused_first| -> Vec<i64> {
        let cards = runtime.block_on(unfinished_cards(&fixture, &copy, &cantrip, refused_first));
        let roll = |turn: &Vec<J>| turn[0]["equations"][0]["equation"]["roll"].as_i64();
        cards.iter().map(|turn| roll(turn).expect("the save's roll")).collect()
    };
    let (once, again) = (rolls(false), rolls(true));
    let rolls = once;
    println!("{rolls:?}");
    let apart = |rolls: &[i64]| rolls.iter().collect::<std::collections::BTreeSet<_>>().len() > 1;
    assert!(apart(&rolls[..4]) && apart(&rolls[4..]), "each round rolls for itself: {rolls:?}");
    assert_ne!(rolls[..4], rolls[4..], "a later fight rolls for itself");
    assert_eq!(rolls, again);
}

/// The first two dice with `sides` of each roll the last of `steps` tells of: what one start of the
/// dice gives, whatever a critical hit adds.
fn dice(steps: &[J], sides: i64) -> Vec<J> {
    let told = steps.last().unwrap()["details"].as_array().unwrap();
    let rolls = told.iter().map(|row| &row["equation"]).filter(|roll| roll["die_sides"] == sides);
    rolls
        .map(|roll| match roll["rolls"].as_array() {
            Some(rolls) => rolls.iter().take(2).cloned().collect(),
            None => roll["roll"].clone(),
        })
        .collect()
}

/// Each ray of a spell the turn's end finishes rolls for itself, to hit and for its damage; the same
/// after a refused end.
#[test]
fn the_steps_of_an_unfinished_spell_roll_apart() {
    let scratch = Scratch::new("rays");
    let runtime = runtime();
    let (mut caster, mut state) = rift_member(0, "neri");
    let data = &mut caster["data"];
    data["classes"].as_array_mut().unwrap().push(json!({"id": "sorcerer", "level": 17}));
    data["level"] = json!(18);
    let grant = json!({"ability": "charisma", "source": "sorcerer", "spells": ["scorching_ray"]});
    data["spellcasting_grants"].as_array_mut().unwrap().push(grant);
    state["prepared_spells"].as_array_mut().unwrap().push(json!("scorching_ray"));
    for slots in ["resources", "resource_maxima"] {
        state[slots]["spell_slot_2"] = json!(8);
    }
    let fixture = runtime.block_on(fixture_of(&scratch.0, Setting::Mapped, (caster, state), 11));
    let copy = scratch.0.join("play.sqlite3");
    let rays = json!({"spell": "scorching_ray", "slot_resource": "spell_slot_2",
        "attack_targets": ["bear-1", "bear-1", "bear-1"]});
    let cards = |refused_first| runtime.block_on(unfinished_cards(&fixture, &copy, &rays, refused_first));
    let (once, again) = (cards(false), cards(true));
    let turns: Vec<_> = once.iter().map(|steps| (dice(steps, 20), dice(steps, 6))).collect();
    println!("{turns:?}");
    let hits_apart = turns.iter().any(|(hits, _)| hits[1] != hits[2]);
    let harms_apart = turns.iter().any(|(_, harms)| harms.iter().any(|harm| *harm != harms[0]));
    assert!(hits_apart, "two rays of one spell roll to hit apart: {turns:?}");
    assert!(harms_apart, "and for damage: {turns:?}");
    assert_ne!(turns[0], turns[1], "a later round rolls for itself");
    assert_ne!(turns[..4], turns[4..], "a later fight rolls for itself");
    assert_eq!(once, again, "a refused end changes no roll");
}
