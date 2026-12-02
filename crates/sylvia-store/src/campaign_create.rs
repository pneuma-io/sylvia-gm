//! `SQLiteAuthorityStore.create_campaign`: one new campaign with its exact lock, participants,
//! starting state and first TURN, in one immediate transaction. The application half
//! (`AuthorityOwner.create_campaign` and `_create_campaign`) is
//! `sylvia_app::authority::campaign_creation::create_campaign`.
//!
//! Python's store also takes a campaign session and a handoff id, which must come together and
//! are then refused (`existing_campaign_handoff_only`); its owner refuses both before the store
//! is reached, so the Rust store takes neither.
//!
//! The rows follow the database's schema: at the current campaign schema (`user_version` 12,
//! Python's `has_f5`) participants carry their exact proof, an unvalidated one is quarantined,
//! and the lifecycle state and namespace owners are written; an older database gets the older
//! rows. A lock with a content-declarations package advances the schema first.

use crate::actions::package_uses_content_declarations;
use crate::authority_store::AuthorityStore;
use crate::error::{rejected, StoreResult};
use crate::guided_start::{initial_owner, insert_campaign_lock, participant_adaptation_admitted_on};
use crate::json_text::dump;
use crate::packages::verify_published_lock;
use rusqlite::params;
use std::collections::BTreeMap;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{
    canonical_payload_is_safe, CampaignRecord, LifecycleState, PackageLock, Participant,
    ParticipantValidationStatus, StateValue,
};

/// One `create_campaign` call.
#[derive(Debug, Clone, Copy)]
pub struct CreateCampaign<'a> {
    pub campaign: &'a CampaignRecord,
    pub package_lock: &'a PackageLock,
    pub turn_id: &'a str,
    pub participants: &'a [Participant],
    pub initial_state: &'a [StateValue],
}

impl AuthorityStore {
    /// `package_lock_requires_state_ownership`: whether the lock holds a package with content
    /// declarations (format 3).
    pub fn package_lock_requires_state_ownership(&self, package_lock: &PackageLock) -> StoreResult<bool> {
        let connection = self.connect_read_only()?;
        for entry in package_lock.entries() {
            if package_uses_content_declarations(
                &connection,
                entry.package_id(),
                entry.version(),
                entry.sha256(),
            )? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// `SQLiteAuthorityStore.create_campaign(campaign, package_lock, turn_id, participants,
    /// initial_state)`.
    pub fn create_campaign(&self, create: &CreateCampaign<'_>) -> StoreResult<()> {
        let legacy_participants_are_admitted =
            self.legacy_participants_are_admitted(create.package_lock, create.participants)?;
        let locked: Vec<(&str, &str)> =
            create.package_lock.entries().iter().map(|entry| (entry.package_id(), entry.version())).collect();
        if create.participants.iter().any(|participant| {
            !locked.contains(&(participant.package_id(), participant.fields().package_version.as_str()))
        }) {
            return Err(rejected(
                "Participant package context is not in the campaign lock",
                "participant_package_unlocked",
            ));
        }
        let requires_state_ownership = self.package_lock_requires_state_ownership(create.package_lock)?;
        let unsafe_state = create.initial_state.iter().any(|item| {
            let mut inner = JsonMap::new();
            inner.insert(item.key().to_owned(), item.value().clone());
            let mut outer = JsonMap::new();
            outer.insert(item.namespace().to_owned(), Json::Object(inner));
            !canonical_payload_is_safe(&Json::Object(outer))
        });
        if create
            .participants
            .iter()
            .any(|item| !canonical_payload_is_safe(&Json::Object(item.data().clone())))
            || unsafe_state
        {
            return Err(rejected(
                "Persistence rejected an unsafe campaign payload",
                "unsafe_canonical_payload",
            ));
        }
        let campaign = create.campaign;
        let campaign_id = campaign.campaign_id.as_str();
        self.in_immediate(|connection| {
            if requires_state_ownership {
                self.ensure_campaign_schema(connection)?;
            }
            let has_f5 = crate::verify::user_version(connection)? == crate::schema::CAMPAIGN_SCHEMA_VERSION;
            if has_f5
                && create
                    .participants
                    .iter()
                    .any(|participant| participant.validation_status() != ParticipantValidationStatus::Validated)
                && !legacy_participants_are_admitted
            {
                return Err(rejected(
                    "New v5 participants require exact validated package and schema proof",
                    "participant_exact_proof_required",
                ));
            }
            if has_f5 {
                for participant in create.participants {
                    if !participant_adaptation_admitted_on(connection, participant)? {
                        return Err(rejected(
                            "Cross-schema participant reuse requires a durable adaptation operation",
                            "participant_adaptation_required",
                        ));
                    }
                }
            }
            verify_published_lock(connection, create.package_lock)?;
            let lock_hash = crate::stored::lock_representation(create.package_lock);
            connection.execute(
                "INSERT INTO campaigns \
                 (campaign_id, display_name, lifecycle, writer, revision, lock_hash, current_lock_id) \
                 VALUES (?, ?, ?, ?, ?, ?, NULL)",
                params![
                    campaign_id,
                    campaign.display_name,
                    campaign.lifecycle.as_str(),
                    campaign.writer.as_str(),
                    campaign.revision,
                    lock_hash
                ],
            )?;
            if has_f5 {
                let retained = (campaign.lifecycle == LifecycleState::Active).then(|| campaign.writer.as_str());
                connection.execute(
                    "INSERT INTO campaign_lifecycle_state (campaign_id, retained_active_writer) VALUES (?, ?)",
                    params![campaign_id, retained],
                )?;
            }
            let lock_record = insert_campaign_lock(connection, campaign_id, create.package_lock, campaign.revision, None)?;
            connection.execute(
                "UPDATE campaigns SET current_lock_id = ? WHERE campaign_id = ?",
                params![lock_record.lock_id, campaign_id],
            )?;
            for entry in create.package_lock.entries() {
                connection.execute(
                    "INSERT INTO campaign_package_memberships VALUES (?, ?, ?, ?, ?, ?)",
                    params![
                        campaign_id,
                        entry.package_id(),
                        entry.version(),
                        entry.sha256(),
                        entry.role().as_str(),
                        entry.load_order()
                    ],
                )?;
            }
            for participant in create.participants {
                let fields = participant.fields();
                let data = dump(&Json::Object(fields.data.clone()));
                if has_f5 {
                    connection.execute(
                        "INSERT INTO participants VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                        params![
                            campaign_id,
                            fields.participant_id,
                            fields.kind,
                            fields.package_id,
                            fields.package_version,
                            data,
                            fields.package_sha256,
                            fields.schema_id,
                            fields.schema_sha256,
                            fields.validation_status,
                            fields.adaptation_id
                        ],
                    )?;
                    if participant.validation_status() != ParticipantValidationStatus::Validated {
                        connection.execute(
                            "INSERT INTO participant_quarantines (campaign_id, participant_id, reason_code) \
                             VALUES (?, ?, 'exact_schema_proof_unavailable')",
                            params![campaign_id, fields.participant_id],
                        )?;
                    }
                } else {
                    connection.execute(
                        "INSERT INTO participants VALUES (?, ?, ?, ?, ?, ?)",
                        params![
                            campaign_id,
                            fields.participant_id,
                            fields.kind,
                            fields.package_id,
                            fields.package_version,
                            data
                        ],
                    )?;
                }
            }
            if has_f5 {
                let mut owners = BTreeMap::new();
                for state_value in create.initial_state {
                    owners.insert(
                        state_value.namespace().to_owned(),
                        initial_owner(create.package_lock, state_value.namespace())?,
                    );
                }
                for (namespace, owner_package_id) in &owners {
                    connection.execute(
                        "INSERT INTO campaign_state_namespace_owners (campaign_id, namespace, owner_package_id) \
                         VALUES (?, ?, ?)",
                        params![campaign_id, namespace, owner_package_id],
                    )?;
                }
            }
            for state_value in create.initial_state {
                connection.execute(
                    "INSERT INTO campaign_state VALUES (?, ?, ?, ?)",
                    params![campaign_id, state_value.namespace(), state_value.key(), dump(state_value.value())],
                )?;
            }
            connection.execute(
                "INSERT INTO turns VALUES (?, ?, 'open', ?)",
                params![campaign_id, create.turn_id, campaign.revision],
            )?;
            connection.execute(
                "INSERT INTO campaign_revisions (campaign_id, revision, action_id, activation_id) VALUES (?, ?, NULL, NULL)",
                params![campaign_id, campaign.revision],
            )?;
            Ok(())
        })
    }
}
