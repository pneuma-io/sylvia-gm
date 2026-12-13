//! A GM admin override's store half: the saved Ruleset values a path is resolved against, and the
//! change committed together with its labelled chat entry, so the card and the change are saved
//! or lost together.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::sessions::append_message;
use sylvia_domain::authority::{
    owned_payload, ActionReceipt, CampaignContinuityCommand, CampaignContinuityReceipt,
};
use sylvia_domain::session::{LabelledEntryContent, SessionMessage, SessionMessageKind};

/// One saved Ruleset value's identity: its namespace, its key, and the package recorded as the
/// namespace's owner, if one is recorded yet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StateEntry {
    pub namespace: String,
    pub key: String,
    pub owner_package_id: Option<String>,
}

/// A labelled entry for one session's chat, saved in the same transaction as its change.
#[derive(Debug, Clone, Copy)]
pub struct SessionEntry<'a> {
    pub session_id: &'a str,
    pub message_id: &'a str,
    pub entry: &'a LabelledEntryContent,
}

impl SessionEntry<'_> {
    /// The entry appended as an evidence message on the caller's transaction.
    pub(crate) fn append_on(&self, connection: &rusqlite::Connection) -> StoreResult<SessionMessage> {
        let content = owned_payload(&self.entry.to_json())?;
        append_message(
            connection,
            self.session_id,
            self.message_id,
            SessionMessageKind::Evidence,
            &content,
            None,
        )
    }
}

impl AuthorityStore {
    /// Every saved Ruleset value's namespace, key and recorded owner, in key order.
    pub fn campaign_state_entries(&self, campaign_id: &str) -> StoreResult<Vec<StateEntry>> {
        let connection = self.connect()?;
        let mut statement = connection.prepare(
            "SELECT state.namespace, state.state_key, owners.owner_package_id \
             FROM campaign_state AS state \
             LEFT JOIN campaign_state_namespace_owners AS owners \
             ON owners.campaign_id = state.campaign_id AND owners.namespace = state.namespace \
             WHERE state.campaign_id = ? ORDER BY state.namespace, state.state_key",
        )?;
        let entries = statement
            .query_map([campaign_id], |row| {
                Ok(StateEntry { namespace: row.get(0)?, key: row.get(1)?, owner_package_id: row.get(2)? })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(entries)
    }

    /// One prepared action (its outcome decided without running a mechanic) and its labelled
    /// entry, in one transaction.
    pub fn commit_action_with_entry(
        &self,
        command: &crate::actions::CommitAction,
        entry: &SessionEntry<'_>,
    ) -> StoreResult<ActionReceipt> {
        self.ensure_session_schema()?;
        self.commit_action_entry(command, Some(entry))
    }

    /// One continuity batch and its labelled entry, in one transaction.
    pub fn commit_campaign_continuity_with_entry(
        &self,
        commands: &[CampaignContinuityCommand],
        entry: &SessionEntry<'_>,
    ) -> StoreResult<Vec<CampaignContinuityReceipt>> {
        self.ensure_session_schema()?;
        let connection = self.connect()?;
        let result = (|| {
            connection.execute_batch("BEGIN IMMEDIATE")?;
            let receipts = self.commit_campaign_continuity_batch_in(&connection, commands)?;
            entry.append_on(&connection)?;
            connection.execute_batch("COMMIT")?;
            Ok(receipts)
        })();
        if !connection.is_autocommit() {
            let _ = connection.execute_batch("ROLLBACK");
        }
        result
    }

    /// A labelled entry with no change of its own (a refused override).
    pub fn append_labelled_entry(&self, entry: &SessionEntry<'_>) -> StoreResult<SessionMessage> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| entry.append_on(connection))
    }
}
