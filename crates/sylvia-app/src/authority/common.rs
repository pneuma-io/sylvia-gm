//! What the authority operations share, as a leaf of the module's import graph: the authority
//! error classes as store errors (`coded`), an operation's payload and its identity
//! (`operation_payload`), the campaign's work (`campaign_work`) and the checks the guided
//! Interview, the campaign creation and the construction handoff all make.

use crate::common::rejected_with;
use crate::interview_content::require_active_ruleset;
use crate::plan_state_admission::validate_plan_state;
use std::collections::BTreeSet;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    canonical_payload_is_safe, PackageLock, PackageRole, Participant, ParticipantValidationStatus, StateValue,
};
use sylvia_domain::model_capability::{ModelCapabilityRegistry, ModelGuidanceDecision};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::schema_admission::validate_json_value;
use sylvia_domain::DomainError;
use sylvia_store::packages::primary_manifest_for_lock;
use sylvia_store::{StoreError, StoreHandle, StoreResult};

/// One of the authority error classes, by name.
pub(super) fn coded(kind: &'static str, message: &str) -> StoreError {
    StoreError::Coded(sylvia_store::error::authority_coded(kind, message))
}

pub(super) fn canonical_sha256(value: &Json) -> String {
    sha256_hex(canonical_json_bytes(value))
}

/// `{"operation_id": ..., "operation_kind": ..., **values}` and the SHA-256 of its canonical bytes.
pub(super) fn operation_payload(
    operation_id: &str,
    operation_kind: &str,
    values: Vec<(&str, Json)>,
) -> (JsonMap, String) {
    let mut payload = JsonMap::new();
    payload.insert("operation_id".into(), operation_id.into());
    payload.insert("operation_kind".into(), operation_kind.into());
    for (key, value) in values {
        payload.insert(key.to_owned(), value);
    }
    let sha256 = canonical_sha256(&Json::Object(payload.clone()));
    (payload, sha256)
}

pub(super) fn package_lock_payload(package_lock: &PackageLock) -> Json {
    sylvia_store::guided_start::package_lock_payload(package_lock)
}

/// `AuthorityOwner._validate_campaign_inputs(captured)`, in one store call: the primary Ruleset
/// is active, each participant has its exact package, kind and schema proof (or is an admitted
/// format-1 participant), state keys are unique and nothing uses a reserved canonical channel.
pub(super) fn validate_campaign_inputs(
    store: &sylvia_store::AuthorityStore,
    package_lock: &PackageLock,
    participants: &[Participant],
    initial_state: &[StateValue],
) -> StoreResult<()> {
    for entry in package_lock.entries() {
        if entry.role() == PackageRole::Primary {
            require_active_ruleset(entry.package_id())?;
        }
    }
    let campaign_schema_is_active = store.campaign_schema_is_active()?;
    let legacy_participants_are_admitted =
        store.legacy_participants_are_admitted(package_lock, participants)?;
    let packages: Vec<(&str, &str, &str)> = package_lock
        .entries()
        .iter()
        .map(|entry| (entry.package_id(), entry.version(), entry.sha256()))
        .collect();
    let mut participant_ids: BTreeSet<&str> = BTreeSet::new();
    for participant in participants {
        if !participant_ids.insert(participant.participant_id()) {
            return Err(DomainError::value("Participant identities must be unique within a campaign").into());
        }
        if participant.validation_status() == ParticipantValidationStatus::Validated {
            let Some(package_sha256) = participant.package_sha256() else {
                return Err(rejected_with(
                    "Validated participant package proof is incomplete",
                    "command_rejected",
                ));
            };
            let identity = (participant.package_id(), participant.package_version(), package_sha256);
            if !packages.contains(&identity) {
                return Err(rejected_with(
                    "Participant exact package identity must be pinned by the campaign lock",
                    "participant_package_unlocked",
                ));
            }
            let declarations = store.exact_participant_declarations(identity.0, identity.1, identity.2)?;
            let Some(declaration) = declarations.iter().find(|item| item.kind == participant.kind()) else {
                return Err(rejected_with(
                    "Participant package does not declare its artifact kind",
                    "participant_schema_unavailable",
                ));
            };
            if participant.schema_id() != Some(declaration.schema_id.as_str())
                || participant.schema_sha256() != Some(declaration.schema_sha256.as_str())
            {
                return Err(rejected_with(
                    "Participant exact schema identity does not match its package declaration",
                    "participant_schema_mismatch",
                ));
            }
            validate_json_value(
                &Json::Object(participant.data().clone()),
                &declaration.schema,
                &format!("Participant {}", participant.participant_id()),
            )?;
            if !store.participant_adaptation_is_admitted(participant)? {
                return Err(rejected_with(
                    "Cross-schema participant reuse requires a durable adaptation operation",
                    "participant_adaptation_required",
                ));
            }
        } else if campaign_schema_is_active && !legacy_participants_are_admitted {
            return Err(rejected_with(
                "New v5 participants require exact validated package and schema proof",
                "participant_exact_proof_required",
            ));
        } else if !packages.iter().any(|(id, version, _)| {
            *id == participant.package_id() && *version == participant.package_version()
        }) {
            return Err(
                DomainError::value("Participant package context must be locked by the campaign").into()
            );
        }
    }
    let state_keys: BTreeSet<(&str, &str)> =
        initial_state.iter().map(|item| (item.namespace(), item.key())).collect();
    if state_keys.len() != initial_state.len() {
        return Err(DomainError::value("Initial state keys must be unique").into());
    }
    if participants
        .iter()
        .any(|participant| !canonical_payload_is_safe(&Json::Object(participant.data().clone())))
    {
        return Err(rejected_with(
            "Participant data contains a reserved canonical channel",
            "unsafe_canonical_payload",
        ));
    }
    let unsafe_state = initial_state.iter().any(|item| {
        let mut inner = JsonMap::new();
        inner.insert(item.key().to_owned(), item.value().clone());
        let mut outer = JsonMap::new();
        outer.insert(item.namespace().to_owned(), Json::Object(inner));
        !canonical_payload_is_safe(&Json::Object(outer))
    });
    if unsafe_state {
        return Err(rejected_with(
            "Initial state contains a reserved canonical channel",
            "unsafe_canonical_payload",
        ));
    }
    Ok(())
}

/// `AuthorityOwner.finalize_campaign_construction`'s arguments.
pub struct FinalizeConstruction<'a> {
    pub campaign_id: &'a str,
    pub dm_provider_id: &'a str,
    pub dm_model_id: &'a str,
    pub plan_artifact_text: &'a str,
    pub structured_plan: Option<&'a JsonMap>,
    /// A No Ruleset Plan's world file, read beside the Plan; its records are seeded with the Plan's
    /// world and the party.
    pub world: Option<&'a JsonMap>,
    /// The records of the lorebooks the player chose (`lorebook_library::campaign_lore`).
    pub lore: &'a [(String, &'static str, JsonMap)],
}

/// The campaign's registered work, held while the operation runs.
pub(crate) async fn campaign_work(
    store: &StoreHandle,
    campaign_id: &str,
) -> StoreResult<sylvia_store::work::CampaignWorkGuard> {
    let owned = campaign_id.to_owned();
    store
        .lanes()
        .work
        .begin(campaign_id, || {
            let campaign_id = owned.clone();
            async move { store.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
        })
        .await
}

/// A Ruleset's required starting state, checked with `plan_state_admission` against the exact
/// retained manifest of `lock_id` (the campaign's current lock).
pub(super) async fn validate_required_plan_state(
    store: &StoreHandle,
    lock_id: &str,
    content: &JsonMap,
) -> StoreResult<()> {
    let lock_id = lock_id.to_owned();
    let manifest = store.call(move |store| primary_manifest_for_lock(&*store.connect()?, &lock_id)).await?;
    let Some(manifest) =
        manifest.filter(|manifest| manifest.state_schemas.iter().any(|schema| schema.required))
    else {
        return Ok(());
    };
    let payload = match content.get("campaign_plan") {
        Some(Json::Object(plan)) => plan.clone(),
        _ => JsonMap::new(),
    };
    match validate_plan_state(&payload, &manifest) {
        Ok(()) => Ok(()),
        Err(error) if error.python_class() != "ContentShapeError" => Err(error.into()),
        Err(error) => Err(sylvia_domain::DomainError::command_rejected_with(
            "Campaign Plan is missing or violates required Ruleset declarations",
            "plan_required_state_invalid",
            error.diagnostics().to_vec(),
        )
        .into()),
    }
}

/// The model's guidance against the owner's (empty) registry: where the model stands against the
/// primary Ruleset's minimum, recorded with a handoff. It never refuses a start.
pub(super) async fn model_guidance_for_lock(
    store: &StoreHandle,
    lock_id: &str,
    model_id: &str,
) -> StoreResult<ModelGuidanceDecision> {
    let lock_id = lock_id.to_owned();
    let minimum = store
        .call(move |store| {
            Ok(primary_manifest_for_lock(&*store.connect()?, &lock_id)?
                .map(|manifest| manifest.minimum_model_capability_tier))
        })
        .await?;
    Ok(ModelCapabilityRegistry::empty().assess(model_id, minimum.as_deref())?)
}

/// A character or creature as the rules read it: its record beside its state.
pub(super) fn participant_context(participant: &Participant) -> Json {
    let fields = participant.fields();
    let text = |value: &Option<String>| value.as_deref().map_or(Json::Null, Json::from);
    let mut payload = JsonMap::new();
    payload.insert("participant_id".into(), fields.participant_id.as_str().into());
    payload.insert("kind".into(), fields.kind.as_str().into());
    payload.insert("package_id".into(), fields.package_id.as_str().into());
    payload.insert("package_version".into(), fields.package_version.as_str().into());
    payload.insert("package_sha256".into(), text(&fields.package_sha256));
    payload.insert("schema_id".into(), text(&fields.schema_id));
    payload.insert("schema_sha256".into(), text(&fields.schema_sha256));
    payload.insert("validation_status".into(), fields.validation_status.as_str().into());
    payload.insert("adaptation_id".into(), text(&fields.adaptation_id));
    payload.insert("data".into(), Json::Object(fields.data.clone()));
    Json::Object(payload)
}

pub(super) fn projection_rejected(error: sylvia_domain::DomainError) -> StoreError {
    match &error {
        sylvia_domain::DomainError::Diagnosed {
            error_type: "DecisionScopeProjectionError", message, ..
        } => sylvia_domain::DomainError::command_rejected(message.clone()).into(),
        _ => error.into(),
    }
}
