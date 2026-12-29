//! Package activation, the owner's half. The store half is `sylvia_store::activation`.
//!
//! In order:
//! 1. a `compatible-update-` migration identity only through the reviewed adoption
//!    ([`activate_package_reviewed`], for `campaign_rules_update.adopt`), and never otherwise;
//! 2. the operation, then the pending mechanics choice refusal;
//! 3. the activation identity looked up before anything else is read: the same payload replays
//!    the stored result, another payload is an `IdempotencyConflict`;
//! 4. the candidate, then the campaign's transition reservation (refused, never queued, while
//!    campaign work runs) and its owner lane;
//! 5. `activation_basis`: the expected revision (`StaleRevision`), the expected lock, a completed
//!    TURN and the candidate's closure, each refused if it changed;
//! 6. the migration, outside SQLite, on an owned copy of the state; its result must be a
//!    mapping of dotted identities (`run_migration_outside_sqlite`);
//! 7. `commit_package_activation`.
//!
//! The migration is async and fallible: `adopt`'s migration re-reads the campaign (its preview)
//! before it returns the state unchanged, with the values to correct.

use super::actions::ActionError;
use super::common::coded;
use crate::common::rejected_with;
use std::future::Future;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::corrections::ValueCorrection;
use sylvia_domain::package_library::{activation_payload_sha256, ActivationCommand, ActivationResult};
use sylvia_store::activation::ActivationCommit;
use sylvia_store::mechanics_choices::question_first;
use sylvia_store::StoreHandle;

/// What a reviewed adoption commits.
#[derive(Debug, Clone)]
pub struct Reviewed {
    /// The whole campaign state, by its dotted identities.
    pub state: Json,
    /// Values to correct in it and in the sheets, in the same commit.
    pub corrections: Vec<ValueCorrection>,
}

pub async fn activate_package<F, Fut>(
    store: &StoreHandle,
    command: &ActivationCommand,
    migrate: F,
) -> Result<ActivationResult, ActionError>
where
    F: FnOnce(JsonMap) -> Fut + Send,
    Fut: Future<Output = Result<Json, ActionError>> + Send,
{
    let unreviewed = |state| {
        let migrated = migrate(state);
        async move { Ok(Reviewed { state: migrated.await?, corrections: Vec::new() }) }
    };
    activate(store, command, unreviewed, false).await
}

/// The reviewed adoption seam.
pub async fn activate_package_reviewed<F, Fut>(
    store: &StoreHandle,
    command: &ActivationCommand,
    reviewed: F,
) -> Result<ActivationResult, ActionError>
where
    F: FnOnce(JsonMap) -> Fut + Send,
    Fut: Future<Output = Result<Reviewed, ActionError>> + Send,
{
    activate(store, command, reviewed, true).await
}

async fn activate<F, Fut>(
    store: &StoreHandle,
    command: &ActivationCommand,
    migrate: F,
    compatible_update: bool,
) -> Result<ActivationResult, ActionError>
where
    F: FnOnce(JsonMap) -> Fut + Send,
    Fut: Future<Output = Result<Reviewed, ActionError>> + Send,
{
    if command.migration_id().starts_with("compatible-update-") != compatible_update {
        return Err(rejected_with(
            "Compatible update migration identities are reserved for reviewed adoption",
            "reserved_migration_identity",
        ));
    }
    let _operation = store.operation()?;
    let campaign_id = command.campaign_id().to_owned();
    let pending = campaign_id.clone();
    if let Some(pending) = store.call(move |store| store.pending_mechanics_action(&pending)).await? {
        return Err(rejected_with(question_first(&pending), "mechanics_choice_pending"));
    }
    let payload_sha256 = activation_payload_sha256(command);
    let activation_id = command.activation_id().to_owned();
    let hit = activation_id.clone();
    if let Some((payload, existing)) = store.call(move |store| store.activation_hit(&hit)).await? {
        if payload != payload_sha256 {
            return Err(coded("IdempotencyConflict", "Activation identity payload does not match").into());
        }
        return Ok(existing);
    }
    let candidate_id = command.candidate_id().to_owned();
    let wanted = candidate_id.clone();
    let candidate = store.call(move |store| store.package_candidate(&wanted)).await?;
    let _transition = store.lanes().work.reserve_transition(&campaign_id).await?;
    let _lane = store.lanes().owner.acquire(&campaign_id).await;
    let (basis_campaign, basis_candidate) = (campaign_id.clone(), candidate_id.clone());
    let basis = store.call(move |store| store.activation_basis(&basis_campaign, &basis_candidate)).await?;
    if basis.revision != command.expected_revision() {
        return Err(coded("StaleRevision", "Activation expected revision is stale").into());
    }
    if basis.current.lock_id != command.expected_lock_id() {
        return Err(rejected_with("Activation expected lock is stale", "command_rejected"));
    }
    if !basis.completed {
        return Err(rejected_with("Activation requires a completed TURN", "command_rejected"));
    }
    if basis.candidate.closure_sha256() != candidate.closure_sha256() {
        return Err(rejected_with("Activation candidate changed", "command_rejected"));
    }
    let Reviewed { state, corrections } = migrate(basis.state.clone()).await?;
    let migrated_state = crate::package_library::run_migration_outside_sqlite(&basis.state, |_| state)?;
    let (expected_lock_id, migration_id) =
        (command.expected_lock_id().to_owned(), command.migration_id().to_owned());
    let expected_revision = command.expected_revision();
    Ok(store
        .call(move |store| {
            store.commit_package_activation(&ActivationCommit {
                campaign_id: &campaign_id,
                activation_id: &activation_id,
                candidate_id: &candidate_id,
                payload_sha256: &payload_sha256,
                expected_revision,
                expected_lock_id: &expected_lock_id,
                migration_id: &migration_id,
                migrated_state: &migrated_state,
                corrections: &corrections,
                compatible_update,
            })
        })
        .await?)
}
