//! Compare sylvia_app::campaign_library_selection's party materialization with 0.4.1's recorded
//! answers: each case resolves a library selection over the selection vectors' fake owner and
//! storage root, then materializes a party from it (`materialize_library_party`, or
//! `materialize_template_party` for the Rift party-template setup).
//!
//! The cases share one `BundledPackages`, as the selection vectors do. Every party made also shows
//! that each participant's ID is its entity's ID, which the rules update's widened actor
//! references rely on.

mod selection_owner;

use selection_owner::{error_of, fresh_work, Owner};
use serde_json::json;
use std::path::PathBuf;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::campaign_library_selection::{
    materialize_library_party, materialize_template_party, resolve_campaign_library_selection,
};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{json, Json};
use sylvia_domain::authority::{Participant, StateValue};
use sylvia_domain::package_library::canonical_json_bytes;

mod shipped;
use shipped::SHIPPED_0_4_1;

fn vectors() -> Json {
    json::loads(include_str!("vectors/party_vectors.json")).expect("vector file is valid JSON")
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

/// Each participant's ID is its entity's ID: the starting state holds one entity map with every
/// participant under its own participant ID, so a participant reference also names an entity.
/// The party roles, player character and companion, that it held, read from the selected party.
/// A monster is never a participant: it is only a prepared entity.
fn participants_are_entities(
    participants: &[Participant],
    state: &[StateValue],
    party: &[Json],
) -> Vec<String> {
    let held = state.iter().any(|value| {
        value.value().as_object().is_some_and(|entities| {
            participants
                .iter()
                .all(|participant| entities.get(participant.participant_id()).is_some_and(Json::is_object))
        })
    });
    assert!(held, "a participant is not its own entity: {:?}", participants);
    assert_eq!(party.len(), participants.len());
    party.iter().map(|member| member["party_role"].to_string()).collect()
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

#[test]
fn party_matches_python() {
    let vectors = vectors();
    let root = repository();
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&root.join(SHIPPED_0_4_1)));
    let archives = selection_owner::archives(&bundled, &root, vectors["riichi"].as_str().unwrap());
    let work = fresh_work("party-vectors");
    let storage = work.join("storage");
    let (sibling, saved) =
        selection_owner::storage(&bundled, &root.join(SHIPPED_0_4_1), &storage, &archives["cart"]);
    assert_eq!(sibling, vectors["sibling"]);
    assert_eq!(json!(saved), vectors["saved"]);
    let names: Vec<String> = ["cart", "debt", "retained", "current", "riichi"].map(str::to_owned).to_vec();
    let mut failures = Vec::new();
    let mut roles = std::collections::BTreeSet::new();
    let cases = vectors["cases"].as_array().unwrap();
    for (index, case) in cases.iter().enumerate() {
        let owner = Owner::new(&archives, &names, &case["variant"]);
        let text = |key: &str| case[key].as_str().unwrap();
        let selection = resolve_campaign_library_selection(
            &owner,
            &bundled,
            &storage,
            text("candidate_id"),
            text("setting_id"),
            text("plan_id"),
        )
        .unwrap();
        let companions: Vec<String> =
            case["companions"].as_array().unwrap().iter().map(|id| id.as_str().unwrap().to_owned()).collect();
        let outcome = if case["kind"] == "library" {
            match materialize_library_party(
                &owner,
                &selection,
                "party-operation",
                text("player"),
                &companions,
            ) {
                Ok((participants, state, party)) => {
                    roles.extend(participants_are_entities(&participants, &state, &party));
                    json!(["ok", {
                    "participants": participants.iter().map(participant_payload).collect::<Vec<_>>(),
                    "state": state_payload(&state),
                    "selected_party": party,
                    }])
                }
                Err(error) => error_of(&error, &work),
            }
        } else {
            let intent = case["intent"].as_object().unwrap();
            match materialize_template_party(
                &owner,
                &bundled,
                &selection,
                "party-operation",
                text("player"),
                &companions,
                intent,
            ) {
                Ok((participants, state, party, plan)) => {
                    roles.extend(participants_are_entities(&participants, &state, &party));
                    let base = &selection.plan.plan.readable_markdown;
                    let tail = plan.readable_markdown.strip_prefix(base.as_str()).map(str::to_owned);
                    json!(["ok", {
                        "participants": participants.iter().map(participant_payload).collect::<Vec<_>>(),
                        "state": state_payload(&state),
                        "selected_party": party,
                        "plan_sha256": sha256_hex(canonical_json_bytes(&Json::Object(plan.payload.clone()))),
                        "markdown_tail": tail,
                        "content_sha256": plan.content_sha256,
                    }])
                }
                Err(error) => error_of(&error, &work),
            }
        };
        if outcome != case["outcome"] {
            let shown: String = outcome.to_string().chars().take(900).collect();
            let wanted: String = case["outcome"].to_string().chars().take(900).collect();
            failures.push(format!(
                "{index} {} {} {}: python {wanted}, rust {shown}",
                case["kind"], case["plan_id"], case["player"]
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert_eq!(roles, ["\"companion\"", "\"player_character\""].map(str::to_owned).into());
    assert!(
        failures.is_empty(),
        "{} of {} differ: {:#?}",
        failures.len(),
        cases.len(),
        &failures[..failures.len().min(6)]
    );
}
