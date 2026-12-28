//! A ruleset far larger than any that comes with Sylvia, made up for this: a harbour's ledger of 20 MB
//! and more than 700,000 values. It is made in the Builder's folder, installed, played, exported,
//! imported, shared and updated. One past either limit is refused.

use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::{confirm_new_campaign, ConfirmRequest};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, preview_campaign_rules_update, RulesUpdateAdoption,
};
use sylvia_app::authority::guided::{self, FinalizeConstruction};
use sylvia_app::authority::portable::{export_campaign, export_package_candidate, recover_campaign};
use sylvia_app::authority::{snapshots::snapshot, turns};
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::package_materializer::materialize_ruleset_draft;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{ActionCommand, Participant, ParticipantFields, StateValue, WriterRole};
use sylvia_domain::package_library::PackageCandidate;
use sylvia_store::{AuthorityStore, StoreHandle, StoreResult, StoreThread};

const RULES: &str = "example.harbour-rules";
const CLERK: &str = "participant-clerk";
/// Lines in the ledger. Each is a mapping of three values, so four nodes.
const LINES: usize = 178_000;

const HARBOUR: &str = r#"format: 1
id: example.harbour-rules
version: 1.0.0
label: Harbour Rules
publisher: Example author
mechanic_families:
  stamp:
    parameters:
    - {name: clerk, type: entity_id, source: choice, resolve: participant}
    - {name: clerk_state, type: entity_id, source: choice, resolve: entity}
    pre_conditions: []
    effects:
    - set: {field: clerk_state.stamps, value: clerk_state.stamps + definitions.stamps_at_once}
    narrative: {}
public_actions:
- name: stamp_line
  family: stamp
  description: A clerk stamps the ledger.
  configure: {}
  capability: example.harbour-rules.ledger
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {stamps_at_once: 1}
participant_artifacts:
- kind: clerk
  schema_id: example.harbour-rules.clerk.v1
  schema:
    $id: example.harbour-rules.clerk.v1
    type: object
    properties: {name: {type: string}}
    required: [name]
    additionalProperties: false
  entity_kind: clerk
  entity_state_schema:
    type: object
    properties: {stamps: {type: integer, minimum: 0}}
    required: [stamps]
    additionalProperties: false
  initial_state_calculations: []
state_kinds:
  clerk:
    type: object
    properties: {stamps: {type: integer, minimum: 0}}
    additionalProperties: false
state_schemas:
- key: office
  schema: {type: object, additionalProperties: true}
  references: []
- key: entities
  schema: {type: object, additionalProperties: {type: object, additionalProperties: true}}
  references: []
model_decision_boundary:
  active_actor: {namespace: example.harbour-rules, key: office.on_duty}
  actor_entities: {namespace: example.harbour-rules, key: entities}
  participant_control: {field: held_by, player_values: [player]}
  default_owner: gm
operating_guide: null
"#;

/// The harbour rules at `version`, with a ledger of `lines` lines and `remark` in their definitions.
fn harbour(version: &str, lines: usize, remark: &str) -> NormalizedPackageDraft {
    let source = HARBOUR.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the harbour rules compile").draft;
    let runtime = runtime(&mut draft);
    let text = std::str::from_utf8(runtime).unwrap();
    let small = "\ndefinitions:\n";
    assert_eq!(text.matches(small).count(), 1, "the runtime has its definitions:\n{text}");
    let mut ledger = format!("{small}  remark: '{remark}'\n  ledger:\n");
    for line in 0..lines {
        if line % 1_000 == 0 {
            ledger.push_str(&format!("    page_{}:\n", line / 1_000));
        }
        ledger.push_str(&format!(
            "    - cargo: crate {line} of dried apples, salted fish and lamp oil for the north quay\n      \
             weight: {}\n      paid: true\n",
            line % 97
        ));
    }
    *runtime = text.replacen(small, &ledger, 1).into_bytes();
    draft
}

fn runtime(draft: &mut NormalizedPackageDraft) -> &mut Vec<u8> {
    let found = draft.payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml");
    &mut found.expect("a ruleset has a runtime").1
}

fn archive(draft: NormalizedPackageDraft) -> Vec<u8> {
    materialize_package_archive(&[draft]).expect("it archives").archive
}

fn folder(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("large-ruleset").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

fn open(folder: &Path) -> (StoreHandle, StoreThread) {
    let database = folder.join("authority.sqlite3");
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap()
}

async fn close(store: StoreHandle, thread: StoreThread) {
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

async fn install(store: &StoreHandle, archive: Vec<u8>, id: &'static str) -> StoreResult<PackageCandidate> {
    store.call(move |store| install_package_archive(store, &archive, id)).await
}

/// The same draft as the Builder keeps it: a descriptor beside the ruleset's files.
fn builder_folder(root: &Path, draft: &NormalizedPackageDraft) {
    let draft_root = root.join("ruleset-draft");
    let mut descriptor = draft.record.clone();
    descriptor.shift_remove("content_kind");
    for (path, bytes) in &draft.payloads {
        let file = draft_root.join("files").join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
    std::fs::write(draft_root.join("package.json"), Json::Object(descriptor).to_string()).unwrap();
}

/// A campaign with one clerk on an installed ruleset, past its start page.
async fn start(store: &StoreHandle, first: &PackageCandidate) -> String {
    let lock = first.package_lock().clone();
    let package = lock.primary().unwrap().clone();
    let identity =
        (package.package_id().to_owned(), package.version().to_owned(), package.sha256().to_owned());
    let declared = store
        .call(move |store| store.exact_package_manifest(&identity.0, &identity.1, &identity.2))
        .await
        .unwrap()
        .participant_artifacts[0]
        .clone();
    let clerk = Participant::new(ParticipantFields {
        participant_id: CLERK.into(),
        kind: declared.kind.clone(),
        package_id: package.package_id().into(),
        package_version: package.version().into(),
        data: JsonMap::from_iter([("name".to_owned(), "Odile".into())]),
        package_sha256: Some(package.sha256().into()),
        schema_id: Some(declared.schema_id.clone()),
        schema_sha256: Some(declared.schema_sha256),
        validation_status: "validated".into(),
        adaptation_id: None,
    })
    .unwrap();
    let state = [
        StateValue::new(RULES, "office", json!({})).unwrap(),
        StateValue::new(RULES, "entities", json!({CLERK: {"stamps": 0}})).unwrap(),
    ];
    let confirmed = confirm_new_campaign(
        store,
        &ConfirmRequest {
            operation_id: "confirm",
            display_name: "The harbour",
            package_lock: &lock,
            turn_id: "turn-0",
            package_candidate_id: Some(first.candidate_id()),
            builder_session_id: Some("builder"),
            builder_provider_id: Some("test"),
            builder_model_id: Some("test"),
            builder_selected_skill: "BUILD CAMPAIGN PLAN",
            participants: &[clerk],
            initial_state: &state,
        },
        None,
    )
    .await
    .unwrap();
    let party = json!([{"participant_id": CLERK, "character_file": {"source_id": "clerk"}}]);
    guided::begin_campaign_construction(
        store,
        "begin",
        &confirmed.campaign_id,
        "quick_start",
        confirmed.resulting_revision,
        &json!({"plan_id": "busy-quay", "selected_party": party}),
    )
    .await
    .unwrap();
    let finished = FinalizeConstruction {
        campaign_id: &confirmed.campaign_id,
        dm_provider_id: "test",
        dm_model_id: "test",
        plan_artifact_text: "# The harbour",
        structured_plan: None,
        world: None,
        lore: &[],
    };
    guided::finalize_campaign_construction(store, &finished).await.unwrap();
    confirmed.campaign_id
}

/// One turn in which the clerk stamps the ledger, and the stamps they have after it.
async fn stamp(store: &StoreHandle, campaign: &str, turn: &str) -> Json {
    turns::open_turn(store, campaign, turn).await.unwrap();
    let state = snapshot(store, campaign).await.unwrap().state;
    let command = ActionCommand {
        campaign_id: campaign.to_owned(),
        action_id: format!("stamp-{turn}"),
        idempotency_key: format!("stamp-{turn}"),
        owner_id: "owner".into(),
        writer: WriterRole::Dm,
        expected_revision: state.revision,
        turn_id: turn.to_owned(),
        package_id: RULES.into(),
        tool_name: "stamp_line".into(),
        parameters: JsonMap::from_iter([
            ("clerk".to_owned(), CLERK.into()),
            ("clerk_state".to_owned(), CLERK.into()),
        ]),
        initiating_session_id: None,
    };
    let done = execute_action(store, "owner", &command).await.unwrap();
    assert!(matches!(done, ActionExecution::Receipt(_)), "stamping asks nothing");
    turns::complete_turn(store, campaign, turn).await.unwrap();
    let state = snapshot(store, campaign).await.unwrap().state;
    state.state[&format!("{RULES}.entities")][CLERK]["stamps"].clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_large_ruleset_installs_plays_and_travels() {
    let mut draft = harbour("1.0.0", LINES, "as written");
    let bytes = runtime(&mut draft).len();
    assert!((20_000_000..22_000_000).contains(&bytes), "the runtime is {bytes} bytes");

    let workspace = folder("builder");
    builder_folder(&workspace, &draft);
    let made = materialize_ruleset_draft(&workspace).expect("the Builder's folder makes the package");
    assert!(made.archive == archive(draft), "the Builder's folder makes the same package");

    let here = folder("here");
    let (store, thread) = open(&here);
    let first = install(&store, made.archive, "first").await.expect("a large ruleset installs");
    let campaign = start(&store, &first).await;
    assert_eq!(stamp(&store, &campaign, "turn-1").await, json!(1));

    let (file, shared) = (here.join("harbour.sylvia-gm-campaign"), here.join("harbour.zip"));
    export_campaign(&store, "export", &campaign, &file, false).await.expect("the campaign exports");
    let mut target = std::fs::File::create(&shared).unwrap();
    export_package_candidate(&store, first.candidate_id(), &mut target).await.expect("the ruleset exports");
    drop(target);

    let next = archive(harbour("1.1.0", LINES, "revised"));
    let next = install(&store, next, "next").await.expect("its next version installs");
    let shown = preview_campaign_rules_update(&store, &campaign, next.candidate_id()).await.unwrap();
    assert_eq!(shown["conflicts"], json!([]));
    let text = |key: &str| shown[key].as_str().unwrap().to_owned();
    let taken = RulesUpdateAdoption {
        campaign_id: &campaign,
        candidate_id: next.candidate_id(),
        activation_id: "take",
        expected_revision: shown["expected_revision"].as_i64().unwrap(),
        expected_lock_id: &text("expected_lock_id"),
        confirmation: &text("confirmation"),
    };
    adopt_campaign_rules_update(&store, &taken).await.expect("the campaign takes its next version");
    assert_eq!(stamp(&store, &campaign, "turn-2").await, json!(2));
    close(store, thread).await;

    let (store, thread) = open(&folder("elsewhere"));
    let recovered = recover_campaign(&store, "recover", &file).await.expect("the campaign imports");
    assert_eq!(stamp(&store, &recovered.campaign_id, "turn-9").await, json!(2));
    close(store, thread).await;

    let (store, thread) = open(&folder("shared"));
    let again = install(&store, std::fs::read(&shared).unwrap(), "shared").await;
    let again = again.expect("the shared ruleset installs");
    assert_eq!(again.closure_sha256(), first.closure_sha256());
    close(store, thread).await;
}

/// Past a limit nothing is installed, and the player reads the sentence any unusable ruleset gets.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_ruleset_past_either_limit_is_refused() {
    let (store, thread) = open(&folder("refused"));
    let too_many_bytes = harbour("1.0.0", 1, &"x".repeat(32 * 1024 * 1024));
    let mut too_many_values = harbour("1.0.0", 1, "as written");
    let ticks =
        format!("\ndefinitions:\n  ticks:\n{}", format!("  - [{}]\n", "1,".repeat(24_000)).repeat(50));
    let many = String::from_utf8(runtime(&mut too_many_values).clone()).unwrap();
    *runtime(&mut too_many_values) = many.replacen("\ndefinitions:\n", &ticks, 1).into_bytes();
    for (draft, id) in [(too_many_bytes, "bytes"), (too_many_values, "values")] {
        let error = format!("{:?}", install(&store, archive(draft), id).await.expect_err(id));
        assert!(error.contains("Package runtime admission failed"), "{id}: {error}");
        assert_eq!(
            error.contains("too many nodes") || error.contains("node limit"),
            id == "values",
            "{error}"
        );
    }
    assert!(store.call(|store| store.package_candidates()).await.unwrap().is_empty());
    close(store, thread).await;
}
