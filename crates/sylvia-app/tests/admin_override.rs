//! GM admin overrides (`gm_admin_override`) on a saved campaign with an open GM turn: an applied
//! change saved with its labelled card, each refusal saving only its refused card, and the
//! change surviving reopen, export and recovery.

use flate2::read::GzDecoder;
use serde_json::json;
use std::io::Read;
use std::path::{Path, PathBuf};
use sylvia_app::authority::admin_override::{admin_override, AdminOverrideRequest};
use sylvia_app::authority::portable::{export_campaign, recover_campaign};
use sylvia_base::Json;
use sylvia_domain::admin_override::{AdminOverride, AdminOverrideEntry, OverrideOutcome};
use sylvia_domain::session::{LabelledEntry, LabelledEntryContent, SessionMessageKind};
use sylvia_store::{AuthorityStore, StoreHandle, StoreThread};

const CAMPAIGN: &str = "campaign";
const SESSION: &str = "gm";
const OWNER: &str = "owner";
const KEY: &str = "synthetic.coordinate.state";

fn gunzip(path: &Path) -> Vec<u8> {
    let mut bytes = Vec::new();
    GzDecoder::new(std::fs::File::open(path).unwrap()).read_to_end(&mut bytes).unwrap();
    bytes
}

/// A fresh copy of the card-action campaign: one Ruleset value, an open GM turn, an active GM
/// session.
fn campaign(name: &str) -> (PathBuf, PathBuf) {
    let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join("sylvia-app").join(name);
    if let Err(error) = std::fs::remove_dir_all(&folder) {
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound, "cannot clear {}: {error}", folder.display());
    }
    std::fs::create_dir_all(&folder).unwrap();
    let database = folder.join("authority.sqlite3");
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/vectors/card_action/base.sqlite3.gz");
    std::fs::write(&database, gunzip(&base)).unwrap();
    (folder, database)
}

fn open(path: &Path) -> (StoreHandle, StoreThread) {
    let path = path.to_path_buf();
    StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&path, None)).unwrap()
}

async fn close(handle: StoreHandle, thread: StoreThread) {
    drop(handle);
    tokio::task::spawn_blocking(move || thread.join()).await.unwrap();
}

fn arguments(value: Json) -> AdminOverride {
    serde_json::from_value(value).unwrap()
}

fn set<S: AsRef<str>>(path: &[S], value: &str) -> Json {
    let path: Vec<&str> = path.iter().map(AsRef::as_ref).collect();
    json!({"path": path, "value_json": value})
}

async fn call(handle: &StoreHandle, call_id: &str, value: Json) -> AdminOverrideEntry {
    let request = AdminOverrideRequest {
        session_id: SESSION.into(),
        call_id: call_id.into(),
        arguments: arguments(value),
    };
    admin_override(handle, OWNER, &request).await.unwrap()
}

async fn state(handle: &StoreHandle) -> (i64, Json) {
    handle
        .call(|store| {
            let snapshot = store.snapshot(CAMPAIGN)?;
            Ok((snapshot.state.revision, snapshot.state.state[KEY].clone()))
        })
        .await
        .unwrap()
}

/// The admin override entries in the GM session, in order.
async fn cards(handle: &StoreHandle) -> Vec<AdminOverrideEntry> {
    let context = handle.call(|store| store.session_context(SESSION)).await.unwrap();
    context
        .messages
        .iter()
        .filter(|message| message.kind() == SessionMessageKind::Evidence)
        .filter_map(|message| LabelledEntryContent::read(&Json::Object(message.content().clone())))
        .map(|content| match content.entry {
            LabelledEntry::AdminOverride(entry) => entry,
            other => panic!("unexpected labelled entry {other:?}"),
        })
        .collect()
}

/// A path into the campaign's one Ruleset value.
fn value_path(steps: &[&str]) -> Vec<String> {
    ["campaign_state", "ruleset_owned_values", KEY]
        .iter()
        .chain(steps)
        .map(|step| (*step).to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_override_saves_its_change_and_card_together_and_survives_reopen_export_and_recovery() {
    let (folder, database) = campaign("admin-override-applied");
    let (handle, thread) = open(&database);
    let (revision, before) = state(&handle).await;
    assert_eq!(before["preview"]["path_cost"], json!(3));

    let entry = call(
        &handle,
        "call-1",
        json!({
            "reason_kind": "player_request",
            "reason": "  The player asked to move further this turn.  ",
            "change": {"kind": "set", "values": [
                set(&value_path(&["preview", "path_cost"]), "1"),
                set(&value_path(&["last_destination", "0"]), "6"),
            ]},
        }),
    )
    .await;
    assert_eq!(entry.outcome, OverrideOutcome::Applied, "{entry:?}");
    assert_eq!(entry.reason, "The player asked to move further this turn.");
    assert_eq!(entry.campaign_revision, Some(revision + 1));
    let texts: Vec<&str> = entry.changes.iter().map(|change| change.text.as_str()).collect();
    assert_eq!(texts, [format!("{KEY}: path cost 3 → 1"), format!("{KEY}: last destination 4 → 6")]);
    let (after_revision, after) = state(&handle).await;
    assert_eq!(after_revision, revision + 1);
    assert_eq!(after["preview"]["path_cost"], json!(1));
    assert_eq!(after["last_destination"], json!([6, 4]));
    assert_eq!(cards(&handle).await, std::slice::from_ref(&entry));

    // The same call again is the same override: nothing more changes.
    let again = call(
        &handle,
        "call-1",
        json!({
            "reason_kind": "player_request",
            "reason": "  The player asked to move further this turn.  ",
            "change": {"kind": "set", "values": [
                set(&value_path(&["preview", "path_cost"]), "1"),
                set(&value_path(&["last_destination", "0"]), "6"),
            ]},
        }),
    )
    .await;
    assert_eq!(again.outcome, OverrideOutcome::Applied);
    assert_eq!(state(&handle).await.0, revision + 1);
    assert_eq!(cards(&handle).await.len(), 1);

    // The saved action is the override, under the Ruleset that owns the value.
    let actions = handle.call(|store| Ok(store.snapshot(CAMPAIGN)?.actions)).await.unwrap();
    let saved = actions.last().unwrap();
    assert_eq!(saved.tool_name, "gm_admin_override");
    assert_eq!(saved.package_id, "synthetic.coordinate");

    close(handle, thread).await;
    let (handle, thread) = open(&database);
    assert_eq!(state(&handle).await.1, after);
    assert_eq!(cards(&handle).await, std::slice::from_ref(&entry));

    let archive = folder.join("campaign.sylvia-gm-campaign");
    export_campaign(&handle, "export-1", CAMPAIGN, &archive, false).await.unwrap();
    close(handle, thread).await;
    let recovered = folder.join("recovered.sqlite3");
    let (handle, thread) = open(&recovered);
    recover_campaign(&handle, "recovery-1", &archive).await.unwrap();
    let recovered_campaign = handle
        .call(|store| Ok(store.snapshot(CAMPAIGN).map(|snapshot| snapshot.state.state[KEY].clone())))
        .await
        .unwrap();
    assert_eq!(recovered_campaign.unwrap(), after);
    close(handle, thread).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_override_changes_nothing_and_saves_its_refused_card() {
    let (_folder, database) = campaign("admin-override-refused");
    let (handle, thread) = open(&database);
    let (revision, before) = state(&handle).await;
    let refusals = [
        (
            set(&value_path(&["preview", "path_cost"]), "\"far\""),
            "campaign_state/ruleset_owned_values/synthetic.coordinate.state/preview/path_cost holds a whole \
             number; the new value must be the same type.",
        ),
        (
            set(&value_path(&["preview", "path_cost"]), "1.5"),
            "campaign_state/ruleset_owned_values/synthetic.coordinate.state/preview/path_cost holds a whole \
             number; the new value must be the same type.",
        ),
        (
            set(&value_path(&["preview", "no_such_field"]), "1"),
            "Nothing is saved at campaign_state/ruleset_owned_values/synthetic.coordinate.state/preview/no_such_field.",
        ),
        (
            set(&["campaign_state", "ruleset_owned_values", "synthetic.coordinate.missing"], "1"),
            "Nothing is saved at campaign_state/ruleset_owned_values/synthetic.coordinate.missing.",
        ),
        (set(&value_path(&["preview", "path_cost"]), "not json"), ""),
        (set(&["campaign_state", "current_scene", "summary"], "\"x\""), ""),
        (set(&["participants", "pc-1", "level"], "20"), ""),
        (set(&["campaign_record", "nobody", "attributes", "hp"], "1"), "No Campaign State record has the id nobody."),
        (set(&["elsewhere"], "1"), ""),
    ];
    for (index, (value, expected)) in refusals.iter().enumerate() {
        let entry = call(
            &handle,
            &format!("refused-{index}"),
            json!({"reason_kind": "correction", "reason": "Testing a refusal.", "change": {"kind": "set", "values": [value]}}),
        )
        .await;
        assert_eq!(entry.outcome, OverrideOutcome::Refused, "{value}");
        assert!(entry.changes.is_empty() && entry.action_id.is_none() && entry.campaign_revision.is_none());
        let refusal = entry.refusal.unwrap();
        if !expected.is_empty() {
            assert_eq!(refusal, *expected);
        }
    }
    let character = cards(&handle).await[6].refusal.clone().unwrap();
    assert!(character.starts_with("A character's Character File changes only through"), "{character}");
    let note = cards(&handle).await[5].refusal.clone().unwrap();
    assert!(note.contains("update_campaign_file"), "{note}");

    let empty_reason = call(
        &handle,
        "empty-reason",
        json!({"reason_kind": "correction", "reason": "  ", "change": {"kind": "set", "values": [
            set(&value_path(&["preview", "path_cost"]), "1")
        ]}}),
    )
    .await;
    assert_eq!(empty_reason.refusal.as_deref(), Some("Give the reason for the override."));
    let reversal = call(
        &handle,
        "reverse",
        json!({"reason_kind": "player_request", "reason": "Undo that.", "change": {"kind": "reverse_turns", "turns": 1}}),
    )
    .await;
    assert_eq!(reversal.outcome, OverrideOutcome::Refused);

    assert_eq!(state(&handle).await, (revision, before));
    assert_eq!(cards(&handle).await.len(), refusals.len() + 2);
    close(handle, thread).await;
}

#[test]
fn unknown_arguments_are_refused_when_parsed() {
    let parsed = serde_json::from_value::<AdminOverride>(json!({
        "reason_kind": "player_request", "reason": "x", "change": {"kind": "set", "values": []}, "extra": 1
    }));
    assert!(parsed.is_err());
    let parsed = serde_json::from_value::<AdminOverride>(json!({
        "reason_kind": "cheat", "reason": "x", "change": {"kind": "set", "values": []}
    }));
    assert!(parsed.is_err());
}
