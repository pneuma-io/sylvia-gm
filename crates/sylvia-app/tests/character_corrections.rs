//! A rules update that corrects a value on the characters that came with the game, on a ruleset made
//! up for it: a ship's crew whose cook was shipped with one rope instead of two.
//!
//! A sailor's ropes are on the sheet and in the campaign state. A borrowed rope counts on top in the
//! state, and a storm puts the state's ropes aside until it ends. A pledge does too, and no correction
//! here says so.
//!
//! The same crew shows what the new version's own step moves on every sailor (`after_update`).

use serde_json::json;
use std::path::PathBuf;
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_creation::{confirm_new_campaign, ConfirmRequest};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, preview_campaign_rules_update, RulesUpdateAdoption,
};
use sylvia_app::authority::guided::FinalizeConstruction;
use sylvia_app::authority::{guided, snapshots::snapshot, turns};
use sylvia_app::bundled_starter_characters::starter_file_prefixes;
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::materialize_package_archive;
use sylvia_app::ruleset_source::compile_ruleset_source;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{ActionCommand, Participant, ParticipantFields, StateValue, WriterRole};
use sylvia_domain::package_archive::admit_package_archive;
use sylvia_domain::package_library::PackageCandidate;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const RULES: &str = "example.crew-rules";
const COOK: &str = "participant-cook";
const MATE: &str = "participant-mate";
const GUEST: &str = "participant-guest";

const CREW: &str = r#"format: 1
id: example.crew-rules
version: 1.0.0
label: Crew Rules
publisher: Example author
mechanic_families:
  tie:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: participant}
    - {name: sailor_state, type: entity_id, source: choice, resolve: entity}
    pre_conditions: []
    effects:
    - set: {field: _ropes, value: sailor.data.ropes + 1}
    - set_participant: {participant: _sailor_id, field: ropes, value: _ropes}
    - set: {field: sailor_state.ropes, value: sailor_state.ropes + 1}
    narrative: {}
  cut:
    parameters:
    - {name: sailor, type: entity_id, source: choice, resolve: participant}
    - {name: sailor_state, type: entity_id, source: choice, resolve: entity}
    pre_conditions: []
    effects:
    - set: {field: _ropes, value: sailor.data.ropes - 1}
    - set_participant: {participant: _sailor_id, field: ropes, value: _ropes}
    - set: {field: sailor_state.ropes, value: sailor_state.ropes - 1}
    narrative: {}
public_actions:
- name: tie_rope
  family: tie
  description: A sailor takes one more rope.
  configure: {}
  capability: example.crew-rules.crew
  state_predicates: []
  turn_statuses: [open]
  writers: [dm]
  reference_availability: included
  gameplay_resolution: engine_family
  deterministic_part: null
  gm_part: null
- name: cut_rope
  family: cut
  description: A sailor gives one rope away.
  configure: {}
  capability: example.crew-rules.crew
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
- kind: sailor
  schema_id: example.crew-rules.sailor.v1
  schema:
    $id: example.crew-rules.sailor.v1
    type: object
    properties:
      name: {type: string}
      ropes: {type: integer, minimum: 0, maximum: 9}
    required: [name, ropes]
    additionalProperties: false
  entity_kind: sailor
  entity_state_schema:
    type: object
    properties:
      ropes: {type: integer, minimum: 0}
    required: [ropes]
    additionalProperties: false
  initial_state_calculations: []
state_kinds:
  sailor:
    type: object
    properties:
      ropes: {type: integer, minimum: 0}
      borrowed: {type: boolean}
      lent: {type: integer}
      candles: {type: integer, minimum: 0}
      matches: {type: integer, minimum: 0}
      inventory: {type: array, items: {type: string}}
      inventory_quantities: {type: object, additionalProperties: {type: integer}}
      chest: {type: object, additionalProperties: {type: integer}}
      stowed: {type: object, properties: {ropes: {type: integer}}, additionalProperties: false}
      pledged: {type: object, properties: {ropes: {type: integer}}, additionalProperties: false}
    additionalProperties: false
state_schemas:
- key: crew
  schema: {type: object, additionalProperties: true}
  references: []
- key: entities
  schema:
    type: object
    additionalProperties:
      type: object
      properties: {ropes: {type: integer, minimum: 0, maximum: 9}}
      additionalProperties: true
  references: []
model_decision_boundary:
  active_actor: {namespace: example.crew-rules, key: crew.at_the_helm}
  actor_entities: {namespace: example.crew-rules, key: entities}
  participant_control: {field: held_by, player_values: [player]}
  default_owner: gm
operating_guide: null
"#;

/// Two ropes instead of `was`, everywhere the crew keeps them.
fn ropes(characters: &[&str], was: i64) -> Json {
    let now = was + 1;
    json!({
        "characters": characters,
        "reason": "A cook carries two ropes, as the book says.",
        "values": [
            {"in": "sheet", "field": "ropes", "was": was, "now": now},
            {"in": "state", "field": "ropes", "was": was, "now": now,
             "while": {"borrowed": null, "stowed": null}},
            {"in": "state", "field": "ropes", "was": was + 1, "now": now + 1,
             "while": {"borrowed": true, "stowed": null}},
            {"in": "state", "field": "stowed.ropes", "was": was, "now": now},
            {"in": "state", "field": "ropes", "keep": true, "while": {"stowed.ropes": was}},
        ],
    })
}

/// A borrowed rope counts on the sheet too, and the state says how many are lent out: earlier
/// versions only marked that one was.
const LENDS: &str = "
    - condition: character_state.borrowed == true
      on_true:
      - set: {field: _ropes, value: character.data.ropes + 1}
      - set_participant: {participant: _character_id, field: ropes, value: _ropes}
      - set: {field: character_state.lent, value: '1'}
      - set: {field: character_state.borrowed, value: 'false'}
      on_false: []
";

/// The crew ruleset at `version`, with `changes` as its `player_changes`. An update to it runs
/// `after_update`, when there is one, on each sailor.
fn crew(version: &str, changes: &Json, after_update: &str) -> Vec<u8> {
    crew_naming("settle_sailor", version, changes, after_update)
}

/// The same, naming `step` as its step; its one tool for that is `settle_sailor`.
fn crew_naming(step: &str, version: &str, changes: &Json, after_update: &str) -> Vec<u8> {
    let source = CREW.replacen("version: 1.0.0", &format!("version: {version}"), 1);
    let source = format!("{source}player_changes: {changes}\n");
    let mut draft = compile_ruleset_source(source.as_bytes()).expect("the crew ruleset compiles").draft;
    if !after_update.is_empty() {
        let payloads = &mut draft.payloads;
        let (_, runtime) = payloads.iter_mut().find(|(path, _)| path == "runtime/ruleset.yaml").unwrap();
        let section = format!("character_building: {{participant_kind: sailor, after_update: {step}}}");
        let tool = format!(
            "tools:\n  settle_sailor:\n    parameters:\n    - {{name: character, type: entity_id, \
             resolve: participant}}\n    - {{name: character_state, type: entity_id, resolve: entity}}\n    \
             effects:{after_update}"
        );
        let text = String::from_utf8(std::mem::take(runtime)).unwrap();
        assert_eq!(text.matches("\ntools:\n").count(), 1);
        *runtime = text.replacen("\ntools:\n", &format!("\n{section}\n{tool}"), 1).into_bytes();
    }
    materialize_package_archive(&[draft]).expect("it archives").archive
}

fn entry(version: &str, corrections: &Json) -> Json {
    let mut entry = json!({"version": version, "lines": [format!("What {version} changes.")]});
    if !corrections.is_null() {
        entry["corrections"] = corrections.clone();
    }
    entry
}

/// One member of a new campaign: the character file they come from, their sheet's ropes and their
/// state (null for none saved).
struct Sailor {
    id: &'static str,
    file: String,
    ropes: i64,
    state: Json,
}

fn sailor(id: &'static str, file: impl Into<String>, ropes: i64, state: Json) -> Sailor {
    Sailor { id, file: file.into(), ropes, state }
}

/// A starter's file, as the campaign records it.
fn starter(id: &str) -> String {
    format!("{}0123456789abcdef", starter_file_prefixes(id)[0])
}

/// A campaign on version 1.0.0 of the crew ruleset, in a store of its own.
struct Voyage {
    store: Option<StoreHandle>,
    thread: Option<StoreThread>,
    database: PathBuf,
    campaign: String,
    acts: usize,
}

impl Voyage {
    async fn sail(name: &str, plan: &str, party: &[Sailor]) -> Self {
        let folder =
            std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("character-corrections").join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let database = folder.join("authority.sqlite3");
        let mut voyage = Self { store: None, thread: None, database, campaign: String::new(), acts: 0 };
        voyage.open();
        let first = voyage.install("1.0.0", &json!([])).await;
        let lock = first.package_lock().clone();
        let package = lock.primary().unwrap().clone();
        let id = package.package_id().to_owned();
        let (version, sha256) = (package.version().to_owned(), package.sha256().to_owned());
        let declared = voyage
            .store()
            .call(move |store| store.exact_package_manifest(&id, &version, &sha256))
            .await
            .unwrap()
            .participant_artifacts[0]
            .clone();
        let participants: Vec<Participant> = party
            .iter()
            .map(|member| {
                let Json::Object(data) = json!({"name": member.id, "ropes": member.ropes}) else {
                    unreachable!()
                };
                Participant::new(ParticipantFields {
                    participant_id: member.id.into(),
                    kind: declared.kind.clone(),
                    package_id: package.package_id().into(),
                    package_version: package.version().into(),
                    data,
                    package_sha256: Some(package.sha256().into()),
                    schema_id: Some(declared.schema_id.clone()),
                    schema_sha256: Some(declared.schema_sha256.clone()),
                    validation_status: "validated".into(),
                    adaptation_id: None,
                })
                .unwrap()
            })
            .collect();
        let with_state = party.iter().filter(|member| !member.state.is_null());
        let members: JsonMap =
            with_state.map(|member| (member.id.to_owned(), member.state.clone())).collect();
        let state = [
            StateValue::new(RULES, "crew", json!({})).unwrap(),
            StateValue::new(RULES, "entities", Json::Object(members)).unwrap(),
        ];
        let confirmed = confirm_new_campaign(
            voyage.store(),
            &ConfirmRequest {
                operation_id: "confirm",
                display_name: "The voyage",
                package_lock: &lock,
                turn_id: "turn-0",
                package_candidate_id: Some(first.candidate_id()),
                builder_session_id: Some("builder"),
                builder_provider_id: Some("test"),
                builder_model_id: Some("test"),
                builder_selected_skill: "BUILD CAMPAIGN PLAN",
                participants: &participants,
                initial_state: &state,
            },
            None,
        )
        .await
        .unwrap();
        voyage.campaign = confirmed.campaign_id.clone();
        let selected: Vec<Json> = party
            .iter()
            .map(|member| json!({"participant_id": member.id, "character_file": {"source_id": member.file}}))
            .collect();
        guided::begin_campaign_construction(
            voyage.store(),
            "begin",
            &confirmed.campaign_id,
            "quick_start",
            confirmed.resulting_revision,
            &json!({"plan_id": plan, "selected_party": selected}),
        )
        .await
        .unwrap();
        guided::finalize_campaign_construction(
            voyage.store(),
            &FinalizeConstruction {
                campaign_id: &confirmed.campaign_id,
                dm_provider_id: "test",
                dm_model_id: "test",
                plan_artifact_text: "# The voyage",
                structured_plan: None,
                world: None,
                lore: &[],
            },
        )
        .await
        .unwrap();
        voyage
    }

    fn store(&self) -> &StoreHandle {
        self.store.as_ref().expect("the store is open")
    }

    fn open(&mut self) {
        self.try_open().unwrap();
    }

    fn try_open(&mut self) -> sylvia_store::StoreResult<()> {
        let database = self.database.clone();
        let (store, thread) =
            StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))?;
        (self.store, self.thread) = (Some(store), Some(thread));
        Ok(())
    }

    async fn close(&mut self) {
        drop(self.store.take());
        let thread = self.thread.take().expect("the store is open");
        tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    }

    /// Close the campaign, hold its saved data to the check a start makes, and open it again.
    async fn reopen(&mut self) {
        self.close().await;
        let connection = rusqlite::Connection::open(&self.database).unwrap();
        sylvia_store::stored::verify_stored_authority(&connection).expect("the saved campaign opens");
        drop(connection);
        self.open();
        self.basis().await.expect("how the campaign was made still reads");
    }

    async fn basis(&self) -> sylvia_store::StoreResult<()> {
        let campaign = self.campaign.clone();
        self.store().call(move |store| store.campaign_construction_basis(&campaign).map(drop)).await
    }

    async fn install(&self, version: &str, changes: &Json) -> PackageCandidate {
        self.install_with(version, changes, "").await
    }

    async fn install_with(&self, version: &str, changes: &Json, after_update: &str) -> PackageCandidate {
        let (archive, install) = (crew(version, changes, after_update), format!("crew-{version}"));
        self.store().call(move |store| install_package_archive(store, &archive, &install)).await.unwrap()
    }

    async fn preview(&self, candidate: &PackageCandidate) -> JsonMap {
        preview_campaign_rules_update(self.store(), &self.campaign, candidate.candidate_id()).await.unwrap()
    }

    /// Preview an update and take it. What the preview lists as corrected.
    async fn update(&mut self, candidate: &PackageCandidate) -> Json {
        let shown = self.preview(candidate).await;
        assert_eq!(shown["conflicts"], json!([]));
        self.adopt(candidate, &shown).await.unwrap();
        shown.get("corrections").cloned().unwrap_or(Json::Null)
    }

    async fn adopt(&mut self, candidate: &PackageCandidate, shown: &JsonMap) -> Result<(), String> {
        let text = |key: &str| shown[key].as_str().unwrap().to_owned();
        self.acts += 1;
        let adoption = RulesUpdateAdoption {
            campaign_id: &self.campaign,
            candidate_id: candidate.candidate_id(),
            activation_id: &format!("take-{}", self.acts),
            expected_revision: shown["expected_revision"].as_i64().unwrap(),
            expected_lock_id: &text("expected_lock_id"),
            confirmation: &text("confirmation"),
        };
        let adopted = adopt_campaign_rules_update(self.store(), &adoption).await;
        adopted.map(drop).map_err(|error| format!("{error:?}"))
    }

    /// One turn in which a sailor uses `tool`.
    async fn act(&mut self, tool: &str, sailor: &str) {
        self.acts += 1;
        let turn = format!("turn-{}", self.acts);
        turns::open_turn(self.store(), &self.campaign, &turn).await.unwrap();
        let state = snapshot(self.store(), &self.campaign).await.unwrap().state;
        let command = ActionCommand {
            campaign_id: self.campaign.clone(),
            action_id: format!("act-{}", self.acts),
            idempotency_key: format!("act-{}", self.acts),
            owner_id: "owner".into(),
            writer: WriterRole::Dm,
            expected_revision: state.revision,
            turn_id: turn.clone(),
            package_id: RULES.into(),
            tool_name: tool.into(),
            parameters: JsonMap::from_iter([
                ("sailor".to_owned(), sailor.into()),
                ("sailor_state".to_owned(), sailor.into()),
            ]),
            initiating_session_id: None,
        };
        let done = execute_action(self.store(), "owner", &command).await.unwrap();
        assert!(matches!(done, ActionExecution::Receipt(_)), "{tool} asks nothing");
        turns::complete_turn(self.store(), &self.campaign, &turn).await.unwrap();
    }

    /// A member's ropes on the sheet, and their entity.
    async fn member(&self, id: &str) -> (i64, Json) {
        let state = snapshot(self.store(), &self.campaign).await.unwrap().state;
        let sheet = state.participants.iter().find(|member| member.participant_id() == id).unwrap();
        let ropes = sheet.data()["ropes"].as_i64().unwrap();
        (ropes, state.state[&format!("{RULES}.entities")][id].clone())
    }
}

fn told(name: &str, version: &str, why: Option<&str>) -> Json {
    let mut told = json!({"name": name, "version": version, "applied": why.is_none(),
                          "reason": "A cook carries two ropes, as the book says."});
    if let Some(why) = why {
        told["why"] = why.into();
    }
    told
}

const CHANGED_SINCE: &str = "This character's value has changed since, so it stays as it is.";

/// Everyone holds the same wrong value. Only the shipped starter and the Plan's own character are
/// corrected: a character the player made, imported or copied has a file of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_shipped_characters_are_corrected() {
    let party = [
        sailor(COOK, starter("cook"), 1, json!({"ropes": 1})),
        sailor(MATE, "first-mate", 1, json!({"ropes": 1})),
        sailor(GUEST, format!("participant-{}-0123456789abcdef", "a".repeat(24)), 1, json!({"ropes": 1})),
        sailor("participant-stowaway", "other-mate", 1, json!({"ropes": 1})),
    ];
    let mut voyage = Voyage::sail("origins", "stormy-crossing", &party).await;
    let named = ["cook", "stormy-crossing/first-mate", "calm-crossing/other-mate"];
    let next = voyage.install("1.1.0", &json!([entry("1.1.0", &json!([ropes(&named, 1)]))])).await;
    let listed = voyage.update(&next).await;
    assert_eq!(listed, json!([told(COOK, "1.1.0", None), told(MATE, "1.1.0", None)]));
    for (id, ropes) in [(COOK, 2), (MATE, 2), (GUEST, 1), ("participant-stowaway", 1)] {
        assert_eq!(voyage.member(id).await, (ropes, json!({"ropes": ropes})), "{id}");
    }
    voyage.reopen().await;
    assert_eq!(voyage.member(COOK).await, (2, json!({"ropes": 2})));
}

/// Every place the value is kept changes, also under an effect: the borrowed rope still counts on
/// top, and the ropes a storm put aside come back right.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_an_effect_is_changing_is_corrected_under_it() {
    let party = [
        sailor(COOK, starter("cook"), 1, json!({"ropes": 2, "borrowed": true})),
        sailor(MATE, starter("cook"), 1, json!({"ropes": 0, "stowed": {"ropes": 1}})),
    ];
    let mut voyage = Voyage::sail("effects", "stormy-crossing", &party).await;
    let next = voyage.install("1.1.0", &json!([entry("1.1.0", &json!([ropes(&["cook"], 1)]))])).await;
    voyage.update(&next).await;
    assert_eq!(voyage.member(COOK).await, (2, json!({"ropes": 3, "borrowed": true})));
    assert_eq!(voyage.member(MATE).await, (2, json!({"ropes": 0, "stowed": {"ropes": 2}})));
    voyage.reopen().await;
}

/// What a character should have had more of is added to whatever play has made of it, once: a missing
/// count or chest starts empty, and a character without any matches is left without, as the line says.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_character_should_have_had_is_added_to_what_they_have() {
    let party = [
        sailor(COOK, starter("cook"), 1, json!({"ropes": 1, "candles": 2, "matches": 3})),
        sailor(MATE, starter("cook"), 1, json!({"ropes": 1})),
        sailor(
            GUEST,
            starter("cook"),
            1,
            json!({"ropes": 1, "candles": 0, "matches": 0, "chest": {"candles": 2}}),
        ),
        sailor("participant-owl", starter("cook"), 1, json!({"ropes": 1, "candles": 3, "chest": "locked"})),
    ];
    let mut voyage = Voyage::sail("added", "stormy-crossing", &party).await;
    voyage.act("tie_rope", COOK).await;
    let reason = "Cooks start with six candles, which the first version left out.";
    let candles = json!({"characters": ["cook"], "reason": reason, "values": [
        {"in": "state", "field": "matches", "keep": true, "while": {"matches": null}},
        {"in": "state", "field": "matches", "keep": true, "while": {"matches": 0}},
        {"in": "state", "field": "matches", "add": 20},
        {"in": "state", "field": "candles", "add": 6},
        {"in": "state", "field": "chest.candles", "add": 1},
        {"in": "state", "field": "chest.wicks", "add": 9},
    ]});
    let first = entry("1.1.0", &json!([candles]));
    let next = voyage.install("1.1.0", &json!([first])).await;
    let listed = voyage.update(&next).await;
    let applied: Vec<&Json> = listed.as_array().unwrap().iter().map(|item| &item["applied"]).collect();
    assert_eq!(json!(applied), json!([true, true, true, false]), "{listed}");
    let chest = json!({"candles": 1, "wicks": 9});
    let after = [
        (COOK, json!({"ropes": 2, "candles": 8, "matches": 23, "chest": chest})),
        (MATE, json!({"ropes": 1, "candles": 6, "chest": chest})),
        (GUEST, json!({"ropes": 1, "candles": 6, "matches": 0, "chest": {"candles": 3, "wicks": 9}})),
        ("participant-owl", json!({"ropes": 1, "candles": 3, "chest": "locked"})),
    ];
    for (id, state) in &after {
        assert_eq!(voyage.member(id).await.1, *state, "{id}");
    }
    voyage.reopen().await;
    voyage.act("cut_rope", COOK).await;
    let later = voyage.install("1.2.0", &json!([entry("1.2.0", &Json::Null), first])).await;
    assert!(!voyage.preview(&later).await.contains_key("corrections"));
    voyage.update(&later).await;
    voyage.reopen().await;
    let kept = json!({"ropes": 1, "candles": 8, "matches": 23, "chest": chest});
    assert_eq!(voyage.member(COOK).await.1, kept);
}

/// SRD Lite's own correction for the arrows two of its characters never had counted, as it ships.
/// Each of them gets the twenty with the ones they bought, once. A pack that counts none stays as it is,
/// for that may be someone who has shot them all, and nobody else gets any.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_shipped_arrows_are_added_once() {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../rulesets/srd-lite/ui/character-corrections.json");
    let shipped: Json = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    let arrows = |correction: &&Json| correction["values"][0]["field"] == "inventory_quantities.arrow";
    let correction = shipped[0]["corrections"].as_array().unwrap().iter().find(arrows).unwrap();
    let archers = [("a-debt-in-iron", "tavin-bell"), ("the-rift-awakening", "open-adventurer")];
    let named = json!(archers.map(|(plan, id)| format!("{plan}/{id}")));
    assert_eq!(correction["characters"], named, "each is played here");
    let pack = |arrows: i64| json!({"ropes": 1, "inventory": ["arrow", "bow"], "inventory_quantities": {"arrow": arrows}});
    let none = json!({"ropes": 1, "inventory": ["bow"]});
    for (plan, id) in archers {
        let party = [
            sailor(COOK, id, 1, pack(20)),
            sailor(MATE, id, 1, none.clone()),
            sailor("participant-owl", id, 1, pack(0)),
            sailor(GUEST, starter("ranger"), 1, pack(20)),
        ];
        let mut voyage = Voyage::sail(&format!("arrows-{id}"), plan, &party).await;
        let first = entry("1.1.0", &json!([correction]));
        let next = voyage.install("1.1.0", &json!([first])).await;
        let listed = voyage.update(&next).await;
        let names: Vec<_> =
            listed.as_array().unwrap().iter().map(|item| (&item["name"], &item["applied"])).collect();
        assert_eq!(names, [(&json!(COOK), &json!(true))], "{listed}");
        let after = [(COOK, pack(40)), (MATE, none.clone()), ("participant-owl", pack(0)), (GUEST, pack(20))];
        for (member, pack) in &after {
            assert_eq!(voyage.member(member).await.1, *pack, "{id}: {member}");
        }
        let again = voyage.install("1.2.0", &json!([entry("1.2.0", &Json::Null), first])).await;
        assert!(!voyage.preview(&again).await.contains_key("corrections"));
        voyage.update(&again).await;
        voyage.reopen().await;
        for (member, pack) in &after {
            assert_eq!(voyage.member(member).await.1, *pack, "{id}: {member}, a second time");
        }
    }
}

/// A character whose value is another one by now is left alone, and the player is told; one that
/// already holds the right one says nothing. Neither stops the update, and a version that offered a
/// correction doesn't offer it again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_character_that_changed_is_left_alone_and_named() {
    let party = [
        sailor(COOK, starter("cook"), 5, json!({"ropes": 5})),
        sailor(MATE, starter("cook"), 2, json!({"ropes": 2})),
    ];
    let mut voyage = Voyage::sail("changed", "stormy-crossing", &party).await;
    let first = entry("1.1.0", &json!([ropes(&["cook"], 1)]));
    let next = voyage.install("1.1.0", &json!([first])).await;
    assert_eq!(voyage.update(&next).await, json!([told(COOK, "1.1.0", Some(CHANGED_SINCE))]));
    assert_eq!(voyage.member(COOK).await, (5, json!({"ropes": 5})));
    let later = voyage.install("1.2.0", &json!([entry("1.2.0", &Json::Null), first])).await;
    assert!(!voyage.preview(&later).await.contains_key("corrections"));
    voyage.reopen().await;
    assert_eq!(extensions(&voyage).await, 0, "nothing was corrected, so an older Sylvia still opens it");
}

/// A character in a state the correction doesn't describe keeps every value, on the sheet too, and is
/// named: a sheet put right over a state that will turn back is worse than one left alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_character_in_a_state_nobody_described_is_left_alone_whole() {
    let states = [
        // The pledge took the rope and gives it back later.
        json!({"ropes": 0, "pledged": {"ropes": 1}}),
        // It left two ropes, the number the correction would write.
        json!({"ropes": 2, "pledged": {"ropes": 1}}),
        // A storm put no ropes aside.
        json!({"ropes": 0, "stowed": {}}),
    ];
    let ids = [COOK, GUEST, MATE];
    let party: Vec<Sailor> =
        ids.iter().zip(&states).map(|(id, state)| sailor(id, starter("cook"), 1, state.clone())).collect();
    let mut voyage = Voyage::sail("undescribed", "stormy-crossing", &party).await;
    let next = voyage.install("1.1.0", &json!([entry("1.1.0", &json!([ropes(&["cook"], 1)]))])).await;
    let why = "Something else is changing this value on this character, so it stays as it is.";
    let listed = ids.map(|id| told(id, "1.1.0", Some(why)));
    assert_eq!(voyage.update(&next).await, json!(listed));
    for (id, state) in ids.iter().zip(&states) {
        assert_eq!(voyage.member(id).await, (1, state.clone()), "{id}");
    }
    voyage.reopen().await;
    assert_eq!(extensions(&voyage).await, 0);
}

/// A corrected value the campaign's rules don't allow is skipped and named.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_the_rules_refuse_is_skipped_and_named() {
    let party = [sailor(COOK, starter("cook"), 9, json!({"ropes": 9}))];
    let mut voyage = Voyage::sail("refused", "stormy-crossing", &party).await;
    let next = voyage.install("1.1.0", &json!([entry("1.1.0", &json!([ropes(&["cook"], 9)]))])).await;
    let why = "The corrected value doesn't fit this campaign's saved character, so it stays as it is.";
    assert_eq!(voyage.update(&next).await, json!([told(COOK, "1.1.0", Some(why))]));
    assert_eq!(voyage.member(COOK).await, (9, json!({"ropes": 9})));
    voyage.reopen().await;
}

/// Play before the correction, after it, and after a second update that corrects the same field: the
/// saved campaign opens at every step.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_corrected_campaign_plays_on_and_updates_again() {
    let party = [
        sailor(COOK, starter("cook"), 1, json!({"ropes": 1})),
        sailor(GUEST, format!("participant-{}-0123456789abcdef", "b".repeat(24)), 1, json!({"ropes": 1})),
    ];
    let mut voyage = Voyage::sail("plays-on", "stormy-crossing", &party).await;
    for id in [COOK, GUEST] {
        voyage.act("tie_rope", id).await;
        voyage.act("cut_rope", id).await;
    }
    voyage.reopen().await;
    let first = entry("1.1.0", &json!([ropes(&["cook"], 1)]));
    let next = voyage.install("1.1.0", &json!([first])).await;
    voyage.update(&next).await;
    assert_eq!(extensions(&voyage).await, 1, "an older Sylvia says the saved data is newer");
    voyage.reopen().await;
    for id in [COOK, GUEST] {
        voyage.act("tie_rope", id).await;
    }
    assert_eq!(voyage.member(COOK).await, (3, json!({"ropes": 3})));
    voyage.act("cut_rope", COOK).await;
    voyage.reopen().await;
    let second = entry("1.2.0", &json!([ropes(&["cook"], 2)]));
    let next = voyage.install("1.2.0", &json!([second, first])).await;
    assert_eq!(voyage.update(&next).await, json!([told(COOK, "1.2.0", None)]));
    voyage.act("tie_rope", COOK).await;
    voyage.reopen().await;
    assert_eq!(voyage.member(COOK).await, (4, json!({"ropes": 4})));
    assert_eq!(voyage.member(GUEST).await, (2, json!({"ropes": 2})));
}

/// A campaign that skipped a version takes both versions' corrections of one field, oldest first.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_skipped_version_s_correction_is_taken_first() {
    let party = [sailor(COOK, starter("cook"), 1, json!({"ropes": 1}))];
    let mut voyage = Voyage::sail("skipped", "stormy-crossing", &party).await;
    let changes =
        json!(
            [entry("1.2.0", &json!([ropes(&["cook"], 2)])), entry("1.1.0", &json!([ropes(&["cook"], 1)])),]
        );
    let next = voyage.install("1.2.0", &changes).await;
    let listed = voyage.update(&next).await;
    assert_eq!(listed, json!([told(COOK, "1.1.0", None), told(COOK, "1.2.0", None)]));
    assert_eq!(voyage.member(COOK).await, (3, json!({"ropes": 3})));
    voyage.reopen().await;
}

/// A version can't leave out a correction the one before it had, or the whole file: a campaign that
/// skipped the earlier version would never get it. The refusal names what is missing, and a version
/// that brings it forward is taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_version_that_leaves_out_an_earlier_correction_is_refused() {
    let party = [sailor(COOK, starter("cook"), 1, json!({"ropes": 1}))];
    let mut voyage = Voyage::sail("left-out", "stormy-crossing", &party).await;
    let first = entry("1.1.0", &json!([ropes(&["cook"], 1)]));
    let next = voyage.install("1.1.0", &json!([first])).await;
    voyage.update(&next).await;

    let bare = entry("1.1.0", &Json::Null);
    let file = json!({"path": format!("{RULES}.files"), "message": "Existing content is removed."});
    let correction = json!({"path": format!("{RULES}.ui/character-corrections.json"),
                            "message": "An earlier version's correction to the game's own characters is removed."});
    let later = |version: &str| entry(version, &json!([ropes(&["cook"], 2)]));
    let left_out = [
        ("1.2.0", json!([entry("1.2.0", &Json::Null), bare]), vec![&file, &correction]),
        ("1.3.0", json!([later("1.3.0"), bare]), vec![&correction]),
        ("1.4.0", json!([later("1.4.0")]), vec![&correction]),
        ("1.5.0", json!([later("1.5.0"), entry("1.1.0", &json!([ropes(&["mate"], 1)]))]), vec![&correction]),
    ];
    for (version, changes, refused) in left_out {
        let next = voyage.install(version, &changes).await;
        let shown = voyage.preview(&next).await;
        let conflicts = shown["conflicts"].as_array().unwrap();
        for conflict in refused {
            assert!(conflicts.contains(conflict), "{version}: {conflicts:?}");
        }
        assert_eq!(shown["compatible"], false, "{version}");
    }
    assert_eq!(voyage.member(COOK).await, (2, json!({"ropes": 2})), "a preview changes nothing");

    let kept = voyage.install("1.6.0", &json!([later("1.6.0"), first])).await;
    assert_eq!(voyage.update(&kept).await, json!([told(COOK, "1.6.0", None)]));
    assert_eq!(voyage.member(COOK).await, (3, json!({"ropes": 3})));
    voyage.reopen().await;
}

/// The new version's own step runs on every character, whoever made them. It writes sheet and state
/// together with the new rules, adds what wasn't there, and does nothing on a later update.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_moves_what_an_earlier_version_saved() {
    let guest = format!("participant-{}-0123456789abcdef", "c".repeat(24));
    let party = [
        sailor(COOK, starter("cook"), 1, json!({"ropes": 2, "borrowed": true})),
        sailor(MATE, starter("cook"), 1, json!({"ropes": 1})),
        sailor(GUEST, guest, 1, json!({"ropes": 2, "borrowed": true})),
    ];
    let mut voyage = Voyage::sail("after-update", "stormy-crossing", &party).await;
    for id in [COOK, GUEST] {
        voyage.act("tie_rope", id).await;
    }
    let next = voyage.install_with("1.1.0", &json!([]), LENDS).await;
    let shown = voyage.preview(&next).await;
    assert_eq!(shown["saved_values"], json!({"updated": [COOK, GUEST], "left": []}));
    assert_eq!(
        voyage.member(COOK).await,
        (2, json!({"ropes": 3, "borrowed": true})),
        "a preview changes nothing"
    );
    voyage.update(&next).await;
    let settled = (3, json!({"ropes": 3, "borrowed": false, "lent": 1}));
    assert_eq!(voyage.member(COOK).await, settled);
    assert_eq!(voyage.member(GUEST).await, settled);
    assert_eq!(voyage.member(MATE).await, (1, json!({"ropes": 1})));
    voyage.reopen().await;
    voyage.act("cut_rope", COOK).await;
    voyage.act("tie_rope", COOK).await;
    let later = voyage.install_with("1.2.0", &json!([]), LENDS).await;
    assert!(!voyage.preview(&later).await.contains_key("saved_values"));
    voyage.update(&later).await;
    voyage.reopen().await;
    assert_eq!(voyage.member(COOK).await, settled);
}

/// The step works on the corrected character, and both are in the one update.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_corrects_a_character_before_it_moves_their_values() {
    let party = [sailor(COOK, starter("cook"), 1, json!({"ropes": 2, "borrowed": true}))];
    let mut voyage = Voyage::sail("after-correction", "stormy-crossing", &party).await;
    let changes = json!([entry("1.1.0", &json!([ropes(&["cook"], 1)]))]);
    let next = voyage.install_with("1.1.0", &changes, LENDS).await;
    assert_eq!(voyage.update(&next).await, json!([told(COOK, "1.1.0", None)]));
    assert_eq!(voyage.member(COOK).await, (3, json!({"ropes": 3, "borrowed": false, "lent": 1})));
    voyage.reopen().await;
}

/// A character the step can't settle keeps every value and is named. The update goes on, for the
/// others too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_character_the_step_cannot_settle_is_left_whole() {
    let full = json!({"ropes": 2, "borrowed": true});
    let party =
        [sailor(COOK, starter("cook"), 9, full.clone()), sailor(MATE, starter("cook"), 1, full.clone())];
    let mut voyage = Voyage::sail("left-whole", "stormy-crossing", &party).await;
    let next = voyage.install_with("1.1.0", &json!([]), LENDS).await;
    let shown = voyage.preview(&next).await;
    assert_eq!(shown["saved_values"]["updated"], json!([MATE]));
    assert_eq!(shown["saved_values"]["left"][0]["name"], COOK);
    voyage.update(&next).await;
    assert_eq!(voyage.member(COOK).await, (9, full.clone()));
    assert_eq!(voyage.member(MATE).await.0, 2);
    voyage.reopen().await;
    voyage.act("cut_rope", COOK).await;
    assert_eq!(voyage.member(COOK).await.0, 8, "the character that was left plays on");
    voyage.act("tie_rope", COOK).await;

    let again = "
    - set: {field: character_state.ropes, value: character_state.ropes + 1}
";
    let next = voyage.install_with("1.2.0", &json!([]), again).await;
    let shown = voyage.preview(&next).await;
    assert_eq!(shown["saved_values"]["updated"], json!([]));
    let fault = shown["saved_values"]["left"][0]["fault"].as_str().unwrap();
    assert!(fault.contains("a second time"), "{fault}");
    voyage.update(&next).await;
    assert_eq!(voyage.member(COOK).await, (9, full));

    voyage.act("cut_rope", COOK).await;
    let repaired = voyage.install_with("1.3.0", &json!([]), LENDS).await;
    assert_eq!(voyage.preview(&repaired).await["saved_values"], json!({"updated": [COOK], "left": []}));
    voyage.update(&repaired).await;
    assert_eq!(voyage.member(COOK).await, (9, json!({"ropes": 1, "borrowed": false, "lent": 1})));
    voyage.reopen().await;
}

/// A character the campaign saves no state for is named as left, never passed over.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_character_without_saved_state_is_named_as_left() {
    let party = [
        sailor(COOK, starter("cook"), 1, Json::Null),
        sailor(MATE, starter("cook"), 1, json!({"ropes": 2, "borrowed": true})),
    ];
    let mut voyage = Voyage::sail("stateless", "stormy-crossing", &party).await;
    let next = voyage.install_with("1.1.0", &json!([]), LENDS).await;
    let shown = voyage.preview(&next).await;
    let fault = "The campaign holds no saved state for this character.";
    assert_eq!(shown["saved_values"], json!({"updated": [MATE], "left": [{"name": COOK, "fault": fault}]}));
    voyage.update(&next).await;
    voyage.reopen().await;
}

/// When the new version's rules for characters can't be read, nobody knows whether it has a step: the
/// preview says so and the update can't be taken.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_whose_step_cannot_be_read_is_refused() {
    let lending = json!({"ropes": 2, "borrowed": true});
    let party = [sailor(COOK, starter("cook"), 1, lending.clone())];
    let mut voyage = Voyage::sail("unreadable", "stormy-crossing", &party).await;
    let (archive, install) = (crew_naming("nobody", "1.1.0", &json!([]), LENDS), "crew-1.1.0");
    // Stored without an install's own checks, as by a Sylvia that read the rules otherwise.
    let next = voyage
        .store()
        .call(move |store| {
            let admitted = admit_package_archive(&archive)?;
            store.stage_package_archive(&admitted, install)?;
            store.publish_package_archive(&admitted, install)
        })
        .await
        .unwrap();
    let shown = voyage.preview(&next).await;
    let conflicts = shown["conflicts"].as_array().unwrap();
    let path = format!("{RULES}.character_building");
    assert!(conflicts.iter().any(|conflict| conflict["path"] == path.as_str()), "{conflicts:?}");
    assert_eq!(shown["compatible"], false);
    let refused = voyage.adopt(&next, &shown).await.unwrap_err();
    assert!(refused.contains("rules_update_conflict"), "{refused}");
    assert_eq!(voyage.member(COOK).await, (1, lending));
    voyage.reopen().await;
}

/// An update cut off after it wrote one character leaves every character, and the rules, as they
/// were. Taken again, it settles them all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_update_cut_off_midway_changes_nobody() {
    let lending = json!({"ropes": 2, "borrowed": true});
    let party = [
        sailor(COOK, starter("cook"), 1, lending.clone()),
        sailor(MATE, starter("cook"), 1, lending.clone()),
    ];
    let mut voyage = Voyage::sail("cut-off", "stormy-crossing", &party).await;
    let next = voyage.install_with("1.1.0", &json!([]), LENDS).await;
    let shown = voyage.preview(&next).await;
    let connection = rusqlite::Connection::open(&voyage.database).unwrap();
    let stop = format!(
        "CREATE TRIGGER cut_off BEFORE UPDATE OF data_json ON participants WHEN NEW.participant_id = '{MATE}' \
         BEGIN SELECT RAISE(ABORT, 'the disk is full'); END"
    );
    connection.execute(&stop, []).unwrap();
    let refused = voyage.adopt(&next, &shown).await.unwrap_err();
    connection.execute("DROP TRIGGER cut_off", []).unwrap();
    drop(connection);
    voyage.reopen().await;
    for id in [COOK, MATE] {
        assert_eq!(voyage.member(id).await, (1, lending.clone()), "{id}: {refused}");
    }
    assert_eq!(voyage.preview(&next).await["saved_values"], shown["saved_values"]);
    voyage.update(&next).await;
    for id in [COOK, MATE] {
        assert_eq!(voyage.member(id).await, (2, json!({"ropes": 2, "borrowed": false, "lent": 1})), "{id}");
    }
    voyage.reopen().await;
}

/// The preview the player confirmed is what is applied: a value that changed since needs a new one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_correction_nobody_confirmed_is_never_applied() {
    let party = [sailor(COOK, starter("cook"), 1, json!({"ropes": 1}))];
    let mut voyage = Voyage::sail("confirmed", "stormy-crossing", &party).await;
    let next = voyage.install("1.1.0", &json!([entry("1.1.0", &json!([ropes(&["cook"], 1)]))])).await;
    let shown = voyage.preview(&next).await;
    voyage.act("tie_rope", COOK).await;
    let revision = snapshot(voyage.store(), &voyage.campaign).await.unwrap().state.revision;
    let adoption = RulesUpdateAdoption {
        campaign_id: &voyage.campaign,
        candidate_id: next.candidate_id(),
        activation_id: "late",
        expected_revision: revision,
        expected_lock_id: shown["expected_lock_id"].as_str().unwrap(),
        confirmation: shown["confirmation"].as_str().unwrap(),
    };
    let refused = adopt_campaign_rules_update(voyage.store(), &adoption).await.unwrap_err();
    assert!(format!("{refused:?}").contains("rules_update_stale_preview"), "{refused:?}");
    assert_eq!(voyage.member(COOK).await, (2, json!({"ropes": 2})));
}

/// A saved value that differs from the campaign's history, with no correction that says so, still
/// keeps the campaign from opening. The history knows a state value once an action has written it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_changed_outside_the_history_still_stops_the_campaign() {
    for (name, corrected, edit) in [
        (
            "sheet",
            false,
            "UPDATE participants SET data_json = replace(data_json, '\"ropes\":1', '\"ropes\":2')",
        ),
        (
            "state",
            false,
            "UPDATE campaign_state SET value_json = replace(value_json, '\"ropes\":1', '\"ropes\":2')",
        ),
        (
            "sheet-after",
            true,
            "UPDATE participants SET data_json = replace(data_json, '\"ropes\":2', '\"ropes\":7')",
        ),
        (
            "state-after",
            true,
            "UPDATE campaign_state SET value_json = replace(value_json, '\"ropes\":2', '\"ropes\":7')",
        ),
    ] {
        let party = [sailor(COOK, starter("cook"), 1, json!({"ropes": 1}))];
        let mut voyage = Voyage::sail(&format!("outside-{name}"), "stormy-crossing", &party).await;
        voyage.act("tie_rope", COOK).await;
        voyage.act("cut_rope", COOK).await;
        if corrected {
            let changes = json!([entry("1.1.0", &json!([ropes(&["cook"], 1)]))]);
            let next = voyage.install("1.1.0", &changes).await;
            voyage.update(&next).await;
        }
        voyage.close().await;
        let connection = rusqlite::Connection::open(&voyage.database).unwrap();
        assert!(connection.execute(edit, []).unwrap() > 0, "{name}: a value to change");
        drop(connection);
        assert!(voyage.try_open().is_err(), "{name}: the changed value is found");
    }
}

/// How many times the saved data says an older Sylvia can't read its corrections.
async fn extensions(voyage: &Voyage) -> i64 {
    let count = "SELECT COUNT(*) FROM authority_schema_extensions WHERE extension_name = 'saved_value_corrections_v1'";
    rusqlite::Connection::open(&voyage.database).unwrap().query_row(count, [], |row| row.get(0)).unwrap()
}

/// A source's corrections are refused where they are wrong, at the place in the source.
#[test]
fn a_source_with_a_wrong_correction_names_the_place() {
    let refused = |changes: Json| {
        let source = format!("{CREW}player_changes: {changes}\n");
        let error = compile_ruleset_source(source.as_bytes()).expect_err("the correction is wrong");
        error.diagnostics()[0].path.clone().unwrap()
    };
    let mut same = ropes(&["cook"], 1);
    same["values"][1]["now"] = json!(1);
    let changes = json!([entry("1.0.0", &Json::Null), entry("0.9.0", &json!([same]))]);
    assert_eq!(refused(changes), "$.player_changes[1].corrections[0].values[1].now");
    let guest = ropes(&["participant-0123456789abcdef01234567-0123456789abcdef"], 1);
    let changes = json!([entry("1.0.0", &json!([guest]))]);
    assert_eq!(refused(changes), "$.player_changes[0].corrections[0].characters[0]");
}
