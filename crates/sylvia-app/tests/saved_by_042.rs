//! Three campaigns the published 0.4.2 saved, opened and updated by this version. How they were made is
//! in `tests/fixtures/saved-0.4.2/README.md`.

use flate2::read::GzDecoder;
use serde_json::json;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::actions::{execute_action, ActionExecution};
use sylvia_app::authority::campaign_rules_update::{
    adopt_campaign_rules_update, preview_campaign_rules_update, RulesUpdateAdoption,
};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_app::authority::snapshots::snapshot;
use sylvia_app::authority::turns::{complete_turn, current_open_turn, open_turn, stop_turn};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::install_package_archive;
use sylvia_app::package_materialization::{materialize_package_archive, NormalizedPackageDraft};
use sylvia_app::package_snapshots::{rebind_ruleset_snapshot, retained_package_drafts};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    ActionCommand, ActionStatus, MechanicOutcome, Participant, StateMutation, WriterRole,
};
use sylvia_domain::character_corrections::CHARACTER_CORRECTIONS_PATH;
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::player_changes::PLAYER_CHANGES_PATH;
use sylvia_store::actions::CommitAction;
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const RULES: &str = "sylvia.srd-lite.bg3";
/// The campaign with a ready-made character as the player's and another as a companion.
const READY_MADE: &str = "campaign-draft-ed87b3e5209a14cf8efd6e89";
/// The campaign with a Plan's own hero, played to its ending, with another adventure added.
const WITH_A_SEQUEL: &str = "campaign-draft-5985cf53af01479c9d34d4c8";
/// The campaign with a copy of a ready campaign's character, a character made in the Builder and one
/// made from an imported card.
const THEIR_OWN: &str = "campaign-draft-5defd8c4b8a5b34a8146eaa9";
/// What a saved package file is cut into.
const CHUNK: usize = 65_536;
/// The version of the rules this test makes up.
const NEXT: &str = "0.3.41-corrected";
const DECLARATIONS: &str = "content/content-declarations.json";

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn files(folder: &Path, found: &mut BTreeMap<String, Vec<u8>>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, found);
        } else {
            let bytes = std::fs::read(&path).unwrap();
            found.insert(sha256_hex(&bytes), bytes);
        }
    }
}

/// The save in a folder of its own, with what the fixture leaves out put back: the package files
/// `tests/fixtures/shipped-0.4.2` holds, by their hash, and the installer's own copy of every file.
fn save(name: &str) -> PathBuf {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("saved-by-042").join(name);
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let fixtures = repository().join("tests/fixtures");
    let packed = std::fs::File::open(fixtures.join("saved-0.4.2/campaigns.sqlite3.gz")).unwrap();
    let mut bytes = Vec::new();
    GzDecoder::new(packed).read_to_end(&mut bytes).unwrap();
    std::fs::write(&database, bytes).unwrap();

    let mut shipped = BTreeMap::new();
    files(&fixtures.join("shipped-0.4.2"), &mut shipped);
    let mut connection = rusqlite::Connection::open(&database).unwrap();
    let missing: Vec<String> = connection
        .prepare(
            "SELECT blob_sha256 FROM package_blobs WHERE blob_sha256 NOT IN
             (SELECT blob_sha256 FROM package_blob_chunks)",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let transaction = connection.transaction().unwrap();
    for sha256 in missing {
        let file = shipped.get(&sha256).expect("0.4.2 shipped every file the fixture leaves out");
        for (order, data) in file.chunks(CHUNK).enumerate() {
            transaction
                .execute(
                    "INSERT INTO package_blob_chunks VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![sha256, order as i64, data.len() as i64, sha256_hex(data), data],
                )
                .unwrap();
        }
    }
    let installs: Vec<(String, String)> = transaction
        .prepare("SELECT install_id, manifest_json FROM package_staging")
        .unwrap()
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (install, manifests) in installs {
        let manifests: Json = serde_json::from_str(&manifests).unwrap();
        let installed =
            manifests["packages"].as_array().unwrap().iter().flat_map(|package| {
                package["files"].as_array().unwrap().iter().map(move |file| (package, file))
            });
        for (order, (package, file)) in installed.enumerate() {
            let text = |value: &Json| value.as_str().unwrap().to_owned();
            transaction
                .execute(
                    "INSERT INTO package_staging_chunks
                     SELECT ?1, ?2, chunk_order, ?3, ?4, ?5, ?6, chunk_sha256, data
                     FROM package_blob_chunks WHERE blob_sha256 = ?7 ORDER BY chunk_order",
                    rusqlite::params![
                        install,
                        order as i64,
                        text(&package["id"]),
                        text(&package["version"]),
                        text(&package["content_sha256"]),
                        text(&file["path"]),
                        text(&file["sha256"]),
                    ],
                )
                .unwrap();
        }
    }
    transaction.commit().unwrap();
    database
}

fn open(database: &Path) -> (StoreHandle, StoreThread) {
    let database = database.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None)).unwrap()
}

/// Close the store and hold the saved data to the check a start makes.
async fn close(database: &Path, store: StoreHandle, thread: StoreThread) {
    drop(store);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
    let connection = rusqlite::Connection::open(database).unwrap();
    sylvia_store::stored::verify_stored_authority(&connection).expect("the saved campaign opens");
}

/// A campaign's Game Master session.
fn session(database: &Path, campaign: &str) -> String {
    let connection = rusqlite::Connection::open(database).unwrap();
    let session = "SELECT session_id FROM agent_sessions WHERE campaign_id = ? AND role = 'dm'";
    connection.query_row(session, [campaign], |row| row.get(0)).unwrap()
}

fn corrected_extensions(database: &Path) -> i64 {
    let connection = rusqlite::Connection::open(database).unwrap();
    let count = "SELECT COUNT(*) FROM authority_schema_extensions
                 WHERE extension_name = 'saved_value_corrections_v1'";
    connection.query_row(count, [], |row| row.get(0)).unwrap()
}

/// This checkout's SRD Lite as version [`NEXT`]. With `corrects` it makes the ready-made characters
/// Medium.
fn next_rules(corrects: bool) -> Vec<NormalizedPackageDraft> {
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root));
    let (mut rules, reference) = bundled.srd_drafts().unwrap();
    let starters: Json =
        serde_json::from_slice(&std::fs::read(root.join("app-data/campaign/srd-starters.json")).unwrap())
            .unwrap();
    let ids: Vec<&Json> = starters.as_array().unwrap().iter().map(|starter| &starter["id"]).collect();
    assert_eq!(ids.len(), 12);
    let mut characters: Vec<Json> = ids.into_iter().cloned().collect();
    characters.push("a-debt-in-iron/tavin-bell".into());
    rules.record.insert("version".into(), NEXT.into());
    rules.payloads.retain(|(name, _)| name != PLAYER_CHANGES_PATH && name != CHARACTER_CORRECTIONS_PATH);
    let mut write = |path: &str, value: Json| {
        rules.payloads.push((path.to_owned(), value.to_string().into_bytes()));
    };
    write(PLAYER_CHANGES_PATH, json!([{"version": NEXT, "lines": ["Ready-made characters are Medium."]}]));
    if corrects {
        let values: Vec<Json> = ["sheet", "state"]
            .map(|place| json!({"in": place, "field": "size_rank", "was": 1, "now": 2}))
            .to_vec();
        let corrections =
            json!([{"characters": characters, "reason": "They were saved as Small.", "values": values}]);
        write(CHARACTER_CORRECTIONS_PATH, json!([{"version": NEXT, "corrections": corrections}]));
    }
    // Every file of a package is linked in its content declarations.
    let (_, declared) = rules.payloads.iter_mut().find(|(name, _)| name == DECLARATIONS).unwrap();
    let mut declarations: Json = serde_json::from_slice(declared).unwrap();
    let linked = declarations["inclusions"][0]["links"]["artifacts"].as_array_mut().unwrap();
    linked.retain(|path| path != PLAYER_CHANGES_PATH && path != CHARACTER_CORRECTIONS_PATH);
    linked.push(PLAYER_CHANGES_PATH.into());
    linked.extend(corrects.then(|| CHARACTER_CORRECTIONS_PATH.into()));
    linked.sort_by_key(|path| path.as_str().unwrap().to_owned());
    *declared = canonical_json_bytes(&declarations);
    vec![rules, reference]
}

/// This checkout's SRD Lite as it ships, called `version`.
fn shipped_rules(version: &str) -> Vec<NormalizedPackageDraft> {
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository()));
    let (mut rules, reference) = bundled.srd_drafts().unwrap();
    rules.record.insert("version".into(), version.into());
    vec![rules, reference]
}

/// Stop Session, which an update asks for first.
async fn stop(database: &Path, store: &StoreHandle, campaign: &str) {
    store.stop_agent_session(&session(database, campaign)).await.unwrap();
    if let Some(turn) = current_open_turn(store, campaign).await.unwrap() {
        stop_turn(store, campaign, &turn).await.unwrap();
    }
}

/// `rules` beside the campaign's own Settings, as the app offers an update.
fn offered(store: &AuthorityStore, campaign: &str, rules: Vec<NormalizedPackageDraft>) -> String {
    let install = format!("{}-{campaign}", rules[0].record["version"].as_str().unwrap());
    let current = store.current_package_lock(campaign).unwrap().closure_sha256;
    let candidates = store.package_candidates().unwrap();
    let source = candidates.iter().find(|candidate| candidate.closure_sha256() == current).unwrap();
    let own = retained_package_drafts(store, source.candidate_id(), true).unwrap();
    let drafts = rebind_ruleset_snapshot(&own, rules).unwrap();
    let archive = materialize_package_archive(&drafts).expect("the update's archive").archive;
    install_package_archive(store, &archive, &install).unwrap().candidate_id().to_owned()
}

/// Take [`next_rules`] in `campaign`. What the preview lists as corrected.
async fn update(database: &Path, store: &StoreHandle, campaign: &str, corrects: bool) -> Json {
    take(database, store, campaign, next_rules(corrects)).await
}

/// Take `rules` in `campaign`. What the preview lists as corrected.
async fn take(
    database: &Path,
    store: &StoreHandle,
    campaign: &str,
    rules: Vec<NormalizedPackageDraft>,
) -> Json {
    stop(database, store, campaign).await;
    let id = campaign.to_owned();
    let candidate = store.call(move |store| Ok(offered(store, &id, rules))).await.unwrap();
    let shown = preview_campaign_rules_update(store, campaign, &candidate).await.unwrap();
    assert_eq!(shown["conflicts"], json!([]));
    let left = shown.get("saved_values").map_or(&Json::Null, |saved| &saved["left"]);
    assert!(left.is_null() || *left == json!([]), "nobody 0.4.2 saved is left behind: {left}");
    let adoption = RulesUpdateAdoption {
        campaign_id: campaign,
        candidate_id: &candidate,
        activation_id: &format!("take-{candidate}"),
        expected_revision: shown["expected_revision"].as_i64().unwrap(),
        expected_lock_id: shown["expected_lock_id"].as_str().unwrap(),
        confirmation: shown["confirmation"].as_str().unwrap(),
    };
    adopt_campaign_rules_update(store, &adoption).await.unwrap();
    shown.get("corrections").cloned().unwrap_or(Json::Null)
}

/// Each party member's sheet and entity.
async fn party(store: &StoreHandle, campaign: &str) -> Vec<(Json, Json)> {
    let state = snapshot(store, campaign).await.unwrap().state;
    let entities = &state.state[&format!("{RULES}.entities")];
    let member = |member: &Participant| {
        let entity = entities[member.participant_id()].clone();
        assert!(entity.is_object(), "{} is in play", member.participant_id());
        (Json::Object(member.data().clone()), entity)
    };
    state.participants.iter().map(member).collect()
}

fn told(name: &str) -> Json {
    json!({"name": name, "version": NEXT, "reason": "They were saved as Small.", "applied": true})
}

/// `party` with every size on the sheets and in the state set to Medium.
fn medium(mut party: Vec<(Json, Json)>) -> Vec<(Json, Json)> {
    for (sheet, entity) in &mut party {
        assert_eq!((&sheet["size_rank"], &entity["size_rank"]), (&json!(1), &json!(1)));
        (sheet["size_rank"], entity["size_rank"]) = (2.into(), 2.into());
    }
    party
}

/// The player's character and the companion get the right size and nothing else about them changes.
/// The campaign opens again, its session stops and resumes, and its exported file opens too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_0_4_2_campaign_takes_the_corrections() {
    let database = save("corrected");
    let (store, thread) = open(&database);
    let before = party(&store, READY_MADE).await;
    assert_eq!(
        update(&database, &store, READY_MADE, true).await,
        json!([told("Neri Vale"), told("Mara Flint")])
    );
    close(&database, store, thread).await;
    assert_eq!(corrected_extensions(&database), 1);

    let (store, thread) = open(&database);
    assert_eq!(party(&store, READY_MADE).await, medium(before.clone()));
    let session = session(&database, READY_MADE);
    store.call(move |store| store.resume_agent_session(&session)).await.unwrap();
    close(&database, store, thread).await;

    let (store, thread) = open(&database);
    stop(&database, &store, READY_MADE).await;
    let exported = database.with_file_name("corrected.sylvia-gm-campaign");
    let _ = std::fs::remove_file(&exported);
    export_campaign(&store, "export", READY_MADE, &exported, false).await.unwrap();
    close(&database, store, thread).await;

    let elsewhere = database.with_file_name("elsewhere").join("authority.sqlite3");
    std::fs::create_dir_all(elsewhere.parent().unwrap()).unwrap();
    let (store, thread) = open(&elsewhere);
    let recovered = recover_campaign(&store, "recover", &exported).await.unwrap();
    assert_eq!(party(&store, &recovered.campaign_id).await, medium(before));
    close(&elsewhere, store, thread).await;
    assert_eq!(corrected_extensions(&elsewhere), 1);
}

/// A Plan's own hero is corrected in a campaign that went on to another adventure.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_campaign_with_a_sequel_takes_the_corrections() {
    let database = save("sequel");
    let (store, thread) = open(&database);
    let before = party(&store, WITH_A_SEQUEL).await;
    assert_eq!(update(&database, &store, WITH_A_SEQUEL, true).await, json!([told("Tavin Bell")]));
    close(&database, store, thread).await;

    let (store, thread) = open(&database);
    assert_eq!(party(&store, WITH_A_SEQUEL).await, medium(before));
    close(&database, store, thread).await;
}

/// Tavin Bell could always shoot twenty arrows, and 0.4.2 saved no count of anything in their pack. The
/// correction is for arrows they bought, so it finds none here and tells the player nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_0_4_2_pack_without_arrows_gets_none_from_the_correction() {
    let database = save("arrows");
    let (store, thread) = open(&database);
    let expected = party(&store, WITH_A_SEQUEL).await;
    let entity = &expected[0].1;
    assert_eq!((&entity["ammunition"]["arrow"], &entity["inventory_quantities"]), (&json!(20), &Json::Null));
    assert_eq!(take(&database, &store, WITH_A_SEQUEL, shipped_rules("0.3.42")).await, Json::Null);
    assert_eq!(party(&store, WITH_A_SEQUEL).await, expected);
    close(&database, store, thread).await;

    let (store, thread) = open(&database);
    assert_eq!(take(&database, &store, WITH_A_SEQUEL, shipped_rules("0.3.43")).await, Json::Null);
    assert_eq!(party(&store, WITH_A_SEQUEL).await, expected);
    close(&database, store, thread).await;
}

/// What the player's character has left to shoot, and how many arrows their pack counts.
async fn arrows(store: &StoreHandle, campaign: &str) -> (Json, Json) {
    let entity = party(store, campaign).await.swap_remove(0).1;
    (entity["ammunition"]["arrow"].clone(), entity["inventory_quantities"]["arrow"].clone())
}

/// One turn in which the player's character's pack changes as the Game Master's `update_campaign_file`
/// changes it, under the rules the campaign is on.
async fn trade(store: &StoreHandle, campaign: &str, name: &str, fields: Json) {
    open_turn(store, campaign, name).await.unwrap();
    let state = snapshot(store, campaign).await.unwrap().state;
    let hero = state.participants[0].participant_id();
    let Json::Object(parameters) = json!({"updates": [{"participant_id": hero, "fields": fields}]}) else {
        unreachable!()
    };
    let command = ActionCommand {
        campaign_id: campaign.into(),
        action_id: name.into(),
        idempotency_key: name.into(),
        owner_id: "owner".into(),
        writer: WriterRole::Dm,
        expected_revision: state.revision,
        turn_id: name.into(),
        package_id: RULES.into(),
        tool_name: "update_srd_carried_inventory".into(),
        parameters,
        initiating_session_id: None,
    };
    let done = execute_action(store, "owner", &command).await.unwrap();
    let ActionExecution::Receipt(receipt) = done else { panic!("a trade asks nothing") };
    assert_eq!(receipt.status, ActionStatus::Committed, "{name}: {:?}", receipt.result);
    complete_turn(store, campaign, name).await.unwrap();
}

/// One turn that leaves what `shots` arrows shot under 0.4.2 left: the shots, and those that can be
/// picked up again. 0.4.2 never touched the pack.
async fn shoot_under_0_4_2(store: &StoreHandle, campaign: &str, shots: i64) {
    let turn = "shooting";
    open_turn(store, campaign, turn).await.unwrap();
    let state = snapshot(store, campaign).await.unwrap().state;
    let mut entities = state.state[&format!("{RULES}.entities")].clone();
    let hero = &mut entities[state.participants[0].participant_id()];
    hero["ammunition"]["arrow"] = (hero["ammunition"]["arrow"].as_i64().unwrap() - shots).into();
    hero["ammunition_expended"] = json!({"arrow": shots});
    let campaign_id = campaign.to_owned();
    let shot = move |store: &mut AuthorityStore| {
        let lock = store.current_package_lock(&campaign_id)?;
        let (package_id, version, sha256) = lock.package_lock.primary().expect("the rules").identity();
        let write = StateMutation { namespace: RULES.into(), key: "entities".into(), value: entities };
        let tool = "resolve_combat_attack";
        let hashed = json!({"campaign_id": campaign_id, "action_id": turn, "writer": WriterRole::Dm.as_str(),
            "expected_revision": state.revision, "turn_id": turn, "package_id": package_id,
            "package_version": version, "package_sha256": sha256, "tool_name": tool, "parameters": {}});
        let hashed = sylvia_base::json::dumps(&hashed, sylvia_base::json::Dump::CANONICAL);
        store.commit_action(&CommitAction {
            campaign_id,
            action_id: turn.into(),
            idempotency_key: turn.into(),
            payload_hash: sha256_hex(hashed.as_bytes()),
            expected_revision: state.revision,
            writer: WriterRole::Dm,
            turn_id: turn.into(),
            package_id: package_id.into(),
            package_version: version.into(),
            package_sha256: sha256.into(),
            tool_name: tool.into(),
            parameters: JsonMap::new(),
            outcome: MechanicOutcome { mutations: vec![write], ..MechanicOutcome::default() },
            status: ActionStatus::Committed,
            choice_resolution: None,
            campaign_file_commands: Vec::new(),
        })
    };
    let receipt = store.call(shot).await.unwrap();
    assert_eq!(receipt.status, ActionStatus::Committed);
    complete_turn(store, campaign, turn).await.unwrap();
}

/// Under 0.4.2 Tavin shot fifteen of their twenty arrows and bought twenty. The pack counted the twenty
/// bought and never said that another twenty were there from the start. After the update Tavin has all
/// twenty-five: the pack says so at the next trade, and taking a later update adds none.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn arrows_shot_and_bought_under_0_4_2_are_all_counted_after_the_update() {
    let database = save("arrows-bought");
    let (store, thread) = open(&database);
    stop(&database, &store, WITH_A_SEQUEL).await;
    shoot_under_0_4_2(&store, WITH_A_SEQUEL, 15).await;
    let mut pack = party(&store, WITH_A_SEQUEL).await[0].1["inventory"].as_array().unwrap().clone();
    assert!(!pack.contains(&json!("arrow")), "0.4.2 never listed them");
    pack.push("arrow".into());
    let bought =
        json!({"inventory": pack, "inventory_quantities": [{"inventory_item": "arrow", "quantity": 20}]});
    trade(&store, WITH_A_SEQUEL, "buying-arrows", bought).await;
    assert_eq!(arrows(&store, WITH_A_SEQUEL).await, (5.into(), 20.into()));

    let told = take(&database, &store, WITH_A_SEQUEL, shipped_rules("0.3.42")).await;
    assert_eq!((&told[0]["name"], &told[0]["applied"]), (&json!("Tavin Bell"), &json!(true)), "{told}");
    let rope = |name: &'static str| {
        trade(&store, WITH_A_SEQUEL, name, json!({"received": [{"inventory_item": "rope", "quantity": 1}]}))
    };
    rope("buying-rope").await;
    assert_eq!(arrows(&store, WITH_A_SEQUEL).await, (25.into(), 25.into()));

    assert_eq!(take(&database, &store, WITH_A_SEQUEL, shipped_rules("0.3.43")).await, Json::Null);
    rope("more-rope").await;
    assert_eq!(arrows(&store, WITH_A_SEQUEL).await, (25.into(), 25.into()));
    close(&database, store, thread).await;
}

/// The other two campaigns take the shipped update too, and nobody in them is named as left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_0_4_2_campaign_takes_the_shipped_update() {
    let database = save("shipped-update");
    let (store, thread) = open(&database);
    for campaign in [READY_MADE, THEIR_OWN] {
        let listed = take(&database, &store, campaign, shipped_rules("0.3.42")).await;
        let left = listed.as_array().into_iter().flatten().filter(|item| item["applied"] != true);
        assert_eq!(left.count(), 0, "{listed}");
    }
    close(&database, store, thread).await;
}

/// A copy of a ready campaign's character, a character made in the Builder and one made from an
/// imported card hold the same size. They are the player's own: the same update leaves them alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_player_s_own_characters_are_never_corrected() {
    let database = save("their-own");
    let (store, thread) = open(&database);
    let before = party(&store, THEIR_OWN).await;
    let sizes: Vec<_> =
        before.iter().map(|(sheet, entity)| (&sheet["size_rank"], &entity["size_rank"])).collect();
    assert_eq!(sizes, vec![(&json!(1), &json!(1)); 3]);
    assert_eq!(update(&database, &store, THEIR_OWN, true).await, Json::Null);
    assert_eq!(party(&store, THEIR_OWN).await, before);
    close(&database, store, thread).await;
    assert_eq!(corrected_extensions(&database), 0);
}

/// An update that corrects nothing leaves the characters as they were saved and the saved data
/// readable by 0.4.2.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_0_4_2_campaign_without_corrections_stays_readable_by_0_4_2() {
    let database = save("uncorrected");
    let (store, thread) = open(&database);
    let before = party(&store, READY_MADE).await;
    assert_eq!(update(&database, &store, READY_MADE, false).await, Json::Null);
    assert_eq!(party(&store, READY_MADE).await, before);
    close(&database, store, thread).await;
    assert_eq!(corrected_extensions(&database), 0);
}
