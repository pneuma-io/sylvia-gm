//! A rules update that moves what an earlier version saved, reviewed and taken through the commands
//! the page sends. The ruleset is made up: a lighthouse whose keepers had `lamps` and now have `oil`.

use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use sylvia_app::authority::campaign_creation::{create_campaign, CampaignCreate};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::Json;
use sylvia_domain::authority::{Participant, ParticipantFields, StateValue, WriterRole};
use sylvia_domain::package_library::PackageCandidate;
use sylvia_owner::dispatch::{dispatch, DispatchContext};
use sylvia_owner::method::Method;
use sylvia_store::{AuthorityStore, StoreHandle};

const RULES: &str = "example.lighthouse-rules";

const LIGHTHOUSE: &str = r#"format: 1
id: example.lighthouse-rules
version: 1.0.0
label: Lighthouse Rules
publisher: Example author
mechanic_families:
  light:
    parameters: []
    pre_conditions: []
    effects: []
    narrative: {}
public_actions:
- name: light_lamp
  family: light
  description: Light the lamp.
  configure: {}
  capability: example.lighthouse-rules.lamp
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
private_mechanics: []
definitions: {}
participant_artifacts:
- kind: keeper
  schema_id: example.lighthouse-rules.keeper.v1
  schema:
    $id: example.lighthouse-rules.keeper.v1
    type: object
    properties: {name: {type: string}}
    required: [name]
    additionalProperties: false
  entity_kind: keeper
  entity_state_schema:
    type: object
    properties: {lamps: {type: integer}, oil: {type: integer}}
    required: []
    additionalProperties: false
  initial_state_calculations: []
state_kinds:
  keeper:
    type: object
    properties: {lamps: {type: integer}, oil: {type: integer}}
    additionalProperties: false
state_schemas:
- key: tower
  schema: {type: object, additionalProperties: true}
  references: []
- key: entities
  schema: {type: object, additionalProperties: {type: object, additionalProperties: true}}
  references: []
model_decision_boundary:
  active_actor: {namespace: example.lighthouse-rules, key: tower.on_watch}
  actor_entities: {namespace: example.lighthouse-rules, key: entities}
  participant_control: {field: held_by, player_values: [player]}
  default_owner: gm
operating_guide: null
"#;

/// What the next version runs once on every keeper.
const STEP: &str = "
character_building: {participant_kind: keeper, after_update: fill_the_oil}
tools:
  fill_the_oil:
    parameters: [{name: character, type: entity_id, resolve: participant}, {name: character_state, type: entity_id, resolve: entity}]
    effects:
    - condition: character_state.lamps > 0
      on_true: [{set: {field: character_state.oil, value: character_state.lamps * 2}}, {set: {field: character_state.lamps, value: '0'}}]
      on_false: []
";

fn lighthouse(version: &str, step: bool) -> Vec<u8> {
    let source = LIGHTHOUSE.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the lighthouse rules compile").draft;
    if step {
        let runtime = draft.payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml");
        let runtime = &mut runtime.expect("a ruleset has a runtime").1;
        let text = String::from_utf8(std::mem::take(runtime)).unwrap();
        assert_eq!(text.matches("\ntools:\n").count(), 1);
        *runtime = text.replacen("\ntools:\n", STEP, 1).into_bytes();
    }
    materialize_package_archive(&[draft]).expect("it archives").archive
}

async fn install(store: &StoreHandle, version: &'static str, step: bool) -> PackageCandidate {
    let archive = lighthouse(version, step);
    store.call(move |store| install_package_archive(store, &archive, version)).await.unwrap()
}

async fn call(context: &DispatchContext, method: &str, params: Json) -> Json {
    let method = Method::parse(method).unwrap_or_else(|| panic!("{method} is an owner method"));
    let answer = dispatch(context, method, params.as_object().unwrap()).await;
    answer.unwrap_or_else(|error| panic!("{method:?} failed: {error:?}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_that_moves_saved_values_is_reviewed_and_taken_from_the_page() {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("campaign-rules-update");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap();
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let bundled = Arc::new(BundledPackages::new(BundledSources::from_repository_root(&repository)));
    let context = DispatchContext::new("owner".into(), folder, store.clone(), bundled);

    let (first, next) = (install(&store, "1.0.0", false).await, install(&store, "1.1.0", true).await);
    let lock = first.package_lock().clone();
    let package = lock.primary().unwrap().clone();
    let identity =
        (package.package_id().to_owned(), package.version().to_owned(), package.sha256().to_owned());
    let manifest =
        store.call(move |store| store.exact_package_manifest(&identity.0, &identity.1, &identity.2));
    let declared = manifest.await.unwrap().participant_artifacts[0].clone();
    let keeper = |id: &str| {
        Participant::new(ParticipantFields {
            participant_id: id.into(),
            kind: declared.kind.clone(),
            package_id: package.package_id().into(),
            package_version: package.version().into(),
            data: json!({"name": id}).as_object().unwrap().clone(),
            package_sha256: Some(package.sha256().into()),
            schema_id: Some(declared.schema_id.clone()),
            schema_sha256: Some(declared.schema_sha256.clone()),
            validation_status: "validated".into(),
            adaptation_id: None,
        })
        .unwrap()
    };
    let mut creation = CampaignCreate::new("The lighthouse", WriterRole::Dm, lock, "turn-0");
    creation.participants = vec![keeper("bram"), keeper("tess")];
    let keepers = json!({"bram": {"lamps": 0}, "tess": {"lamps": 3}});
    creation.initial_state = vec![
        StateValue::new(RULES, "tower", json!({})).unwrap(),
        StateValue::new(RULES, "entities", keepers).unwrap(),
    ];
    let campaign = create_campaign(&store, &creation).await.unwrap().campaign_id;
    sylvia_app::authority::turns::complete_turn(&store, &campaign, "turn-0").await.unwrap();

    let named = json!({"campaign_id": campaign, "candidate_id": next.candidate_id()});
    let shown = call(&context, "preview_campaign_rules_update", named).await;
    assert_eq!(shown["conflicts"], json!([]));
    // The page tells the player who can repair a character left behind: here the Builder, not us.
    assert_eq!(shown["saved_values"], json!({"updated": ["tess"], "left": [], "came_with_sylvia": false}));
    let taken = json!({
        "campaign_id": campaign, "candidate_id": next.candidate_id(), "activation_id": "take",
        "expected_revision": shown["expected_revision"], "expected_lock_id": shown["expected_lock_id"],
        "confirmation": shown["confirmation"],
    });
    call(&context, "adopt_campaign_rules_update", taken).await;
    let state = sylvia_app::authority::snapshots::snapshot(&store, &campaign).await.unwrap().state;
    assert_eq!(
        state.state[&format!("{RULES}.entities")],
        json!({"bram": {"lamps": 0}, "tess": {"lamps": 0, "oil": 6}})
    );
    drop((context, store));
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}
