//! Party materialization situations the party vectors do not reach (lane 1 test audit, lane 2's
//! LANE1-5): Characters with shipped and adapted tier-one spell choices, through Last Cart Through,
//! and base-level pairs on The Sparring Debt, as shipped and starting at levels 1, 2, 4 and 20.
//! On the party vectors' storage root it repeats Python's saves (each id must match), then each
//! case resolves the selection, applies the starting-level edit, materializes the party and
//! hashes the saved Character files afterwards.
//!
//! Regenerate with `tests/vectors/generate_audit_party_runs.py` (needs the snapshot's Python).

mod selection_owner;

use selection_owner::{error_of, fresh_work, key, Owner};
use serde_json::json;
use std::path::{Path, PathBuf};
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_library_selection::{materialize_library_party, resolve_campaign_library_selection};
use sylvia_app::reusable_participants::save_reusable_participant;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{pyjson, Json};
use sylvia_domain::authority::{PackageRole, Participant, StateValue};
use sylvia_domain::campaign_plan::PackageBinding;
use sylvia_domain::package_library::canonical_json_bytes;

mod shipped;
use shipped::SHIPPED_0_4_1;

fn vectors() -> Json {
    pyjson::loads(include_str!("vectors/audit_party_runs.json")).expect("vector file is valid JSON")
}

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

fn participant_payload(participant: &Participant) -> Json {
    let fields = participant.fields();
    json!({
        "participant_id": fields.participant_id, "kind": fields.kind, "package_id": fields.package_id,
        "package_version": fields.package_version, "data": fields.data, "package_sha256": fields.package_sha256,
        "schema_id": fields.schema_id, "schema_sha256": fields.schema_sha256,
        "validation_status": fields.validation_status,
    })
}

fn state_payload(state: &[StateValue]) -> Json {
    Json::Array(
        state
            .iter()
            .map(|value| {
                json!([value.namespace(), value.key(), sha256_hex(canonical_json_bytes(value.value()))])
            })
            .collect(),
    )
}

/// The generator's `card_digest`: every saved Character file under `participants`, by path.
fn card_digest(storage: &Path) -> String {
    fn walk(folder: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(&path, files);
            } else {
                files.push(path);
            }
        }
    }
    let mut files = Vec::new();
    walk(&storage.join("participants"), &mut files);
    let mut listing: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            let relative = path.strip_prefix(storage).unwrap().to_string_lossy().replace('\\', "/");
            (relative, sha256_hex(std::fs::read(path).unwrap()))
        })
        .collect();
    listing.sort();
    let text = pyjson::dumps(&json!(listing), pyjson::Dump::DEFAULT);
    sha256_hex(text.as_bytes())
}

#[test]
fn audit_party_cases_match_python() {
    let vectors = vectors();
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1)));
    let archives = selection_owner::archives(&bundled, &root, vectors["riichi"].as_str().unwrap());
    let work = fresh_work("audit-party");
    let storage = work.join("storage");
    selection_owner::storage(&bundled, &root, &storage, &archives["cart"]);
    let names: Vec<String> = ["cart", "debt", "retained", "current", "riichi"].map(str::to_owned).to_vec();

    for item in vectors["saves"].as_array().unwrap() {
        let archive = &archives[item["archive"].as_str().unwrap()];
        let primary =
            archive.lock.entries().iter().find(|entry| entry.role() == PackageRole::Primary).unwrap().clone();
        let declaration = archive.declarations
            [&key(primary.package_id(), primary.version(), primary.sha256())]
            .iter()
            .find(|declaration| declaration.kind == "player_character")
            .unwrap()
            .clone();
        let setting = item["setting"].as_array().unwrap();
        let binding = PackageBinding {
            package_id: setting[0].as_str().unwrap().to_owned(),
            version: setting[1].as_str().unwrap().to_owned(),
            content_sha256: setting[2].as_str().unwrap().to_owned(),
        };
        let saved = save_reusable_participant(
            &storage,
            item["operation_id"].as_str().unwrap(),
            item["role"].as_str().unwrap(),
            item["summary"].as_str().unwrap(),
            &item["profile"],
            &item["participant"],
            &item["entity_state"],
            &primary,
            &declaration,
            &binding,
            None,
            None,
            None,
        )
        .unwrap();
        assert_eq!(saved.artifact_id, item["artifact_id"], "save {}", item["operation_id"]);
    }

    let mut failures = Vec::new();
    let cases = vectors["cases"].as_array().unwrap();
    for (index, case) in cases.iter().enumerate() {
        let owner = Owner::new(&archives, &names, &Json::Null);
        let text = |key: &str| case[key].as_str().unwrap();
        let mut selection = resolve_campaign_library_selection(
            &owner,
            &bundled,
            &storage,
            text("candidate_id"),
            text("setting_id"),
            text("plan_id"),
        )
        .unwrap();
        if let Some(update) = case["advancement"].as_object() {
            let mut payload = Json::Object(selection.plan.plan.payload.clone());
            let mechanics = payload["initial_state"]["mechanics"].as_array_mut().unwrap();
            let item = mechanics
                .iter_mut()
                .find(|item| item["namespace"] == "sylvia.srd-lite.bg3" && item["key"] == "state")
                .unwrap();
            let policy = item["value"]["advancement"].as_object_mut().unwrap();
            for (name, value) in update {
                policy.insert(name.clone(), value.clone());
            }
            let markdown = selection.plan.plan.readable_markdown.clone();
            selection.plan.plan = selection.sources.validate(&payload, &markdown).unwrap();
        }
        let companions: Vec<String> =
            case["companions"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect();
        let outcome =
            match materialize_library_party(&owner, &selection, "audit-party", text("player"), &companions) {
                Ok((participants, state, party)) => json!(["ok", {
                    "participants": participants.iter().map(participant_payload).collect::<Vec<_>>(),
                    "state": state_payload(&state),
                    "selected_party": party,
                }]),
                Err(error) => error_of(&error, &work),
            };
        let cards = card_digest(&storage);
        if outcome != case["outcome"] || cards != case["cards_sha256"] {
            let shown: String = outcome.to_string().chars().take(900).collect();
            let wanted: String = case["outcome"].to_string().chars().take(900).collect();
            failures.push(format!(
                "{index} {} {}: python {wanted}, rust {shown}",
                case["plan_id"], case["advancement"]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert_eq!(cases.len(), 15);
    assert!(
        failures.is_empty(),
        "{} of {} differ: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(4)]
    );
}
