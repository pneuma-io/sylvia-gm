//! TURN reads and writes, the application half: `AuthorityOwner.current_open_turn`,
//! `AuthorityOwner.open_turn` and `AuthorityOwner.complete_turn`. The store halves are `sylvia_store::actions`.
//!
//! Also `AuthorityOwner.create_agent_session`, a campaign's own session (lane 1, for the Ruleset
//! test runner); its store half is `sylvia_store::sessions`.

use crate::common::rejected_with;
use sylvia_domain::authority::{validate_authority_identity, WriterRole};
use sylvia_domain::session::{SessionRecord, SessionRecordFields, SessionStatus};
use sylvia_store::{StoreHandle, StoreResult};

/// `AuthorityOwner.current_open_turn(campaign_id)`: the exact currently open TURN, if any.
pub async fn current_open_turn(store: &StoreHandle, campaign_id: &str) -> StoreResult<Option<String>> {
    let _operation = store.operation()?;
    validate_authority_identity(campaign_id, "Campaign identity", false)?;
    let campaign_id = campaign_id.to_owned();
    store.call(move |store| store.current_open_turn(&campaign_id)).await
}

/// `AuthorityOwner.open_turn(campaign_id, turn_id)`: one new TURN after the previous one reached
/// a checkpoint, under the campaign's work and refused while a mechanics choice is pending.
///
/// Declared reduction until the mechanics-choice family lands, as for the lifecycle operations:
/// `_reject_pending_mechanics_choice` asks only whether a pending row exists.
pub async fn open_turn(store: &StoreHandle, campaign_id: &str, turn_id: &str) -> StoreResult<()> {
    let _operation = store.operation()?;
    validate_authority_identity(campaign_id, "Campaign identity", false)?;
    validate_authority_identity(turn_id, "TURN identity", false)?;
    let _work = super::common::campaign_work(store, campaign_id).await?;
    let owned = campaign_id.to_owned();
    if store.call(move |store| store.mechanics_choice_is_pending(&owned)).await? {
        return Err(rejected_with("Campaign is awaiting a mechanics choice", "mechanics_choice_pending"));
    }
    let (campaign_id, turn_id) = (campaign_id.to_owned(), turn_id.to_owned());
    store.call(move |store| store.open_turn(&campaign_id, &turn_id)).await
}

/// `AuthorityOwner.create_agent_session(campaign_id=..., role=..., provider_id=..., model_id=...,
/// session_id=..., parent_session_id=..., selected_skill=...)`: under the operation and the
/// campaign's work, `SessionApplication.create_agent_session` builds the active record (named
/// `session-<uuid4 hex>` when no identity is given), takes the session's lane, and the store
/// inserts it. The record's validation errors pass through, as the dataclass raises them.
#[expect(
    clippy::too_many_arguments,
    reason = "takes each input separately; not yet grouped into a parameter struct"
)]
pub async fn create_agent_session(
    store: &StoreHandle,
    campaign_id: &str,
    role: WriterRole,
    provider_id: &str,
    model_id: &str,
    session_id: Option<&str>,
    parent_session_id: Option<&str>,
    selected_skill: Option<&str>,
) -> StoreResult<SessionRecord> {
    let _operation = store.operation()?;
    let _work = super::common::campaign_work(store, campaign_id).await?;
    // `session_id or f"session-{uuid.uuid4().hex}"`: an empty identity is generated too.
    let session_id = match session_id.filter(|identity| !identity.is_empty()) {
        Some(identity) => identity.to_owned(),
        None => format!("session-{}", sylvia_store::interruptions::uuid4()?.replace('-', "")),
    };
    let record = SessionRecord::new(SessionRecordFields {
        session_id,
        campaign_id: Some(campaign_id.to_owned()),
        role,
        provider_id: provider_id.to_owned(),
        model_id: model_id.to_owned(),
        status: SessionStatus::Active,
        parent_session_id: parent_session_id.map(str::to_owned),
        selected_skill: selected_skill.map(str::to_owned),
        ..SessionRecordFields::default()
    })?;
    let _session = store.lanes().sessions.acquire(record.session_id()).await;
    store.call(move |store| store.create_agent_session(&record)).await
}

/// Stop Session's end of the DM's open TURN (#779): the campaign's work, then the store's
/// `stop_turn`, which settles each stopped attempt on it that follows a committed action and
/// completes it. The next input then starts the resumed TURN as ordinary input; no Retry is
/// offered for the stopped one.
pub async fn stop_turn(store: &StoreHandle, campaign_id: &str, turn_id: &str) -> StoreResult<()> {
    let _operation = store.operation()?;
    let _work = super::common::campaign_work(store, campaign_id).await?;
    let (campaign_id, turn_id) = (campaign_id.to_owned(), turn_id.to_owned());
    store.call(move |store| store.stop_turn(&campaign_id, &turn_id)).await
}

/// `AuthorityOwner.complete_turn(campaign_id, turn_id)`: the campaign's work, then the store's
/// `complete_turn`.
pub async fn complete_turn(store: &StoreHandle, campaign_id: &str, turn_id: &str) -> StoreResult<()> {
    let _operation = store.operation()?;
    let _work = super::common::campaign_work(store, campaign_id).await?;
    let (campaign_id, turn_id) = (campaign_id.to_owned(), turn_id.to_owned());
    store.call(move |store| store.complete_turn(&campaign_id, &turn_id)).await
}
