//! The parts of a campaign's history a Game Master's reply reads. The history grows all through a
//! campaign, so a reply never loads the whole of it ([`AuthorityStore::snapshot`]): each of its steps
//! asks for the part it uses, as it is saved at that moment. Each part is what the complete snapshot
//! holds, in its order, and a campaign that isn't there is refused as the snapshot refuses it.

use crate::authority_store::AuthorityStore;
use crate::error::{rejected, StoreResult};
use crate::player_reads::json_list;
use crate::rows::{named_rows, stored_text};
use crate::snapshots::{action, each, event};
use rusqlite::Connection;
use sylvia_domain::authority::{ActionRecord, CanonicalEvent};

impl AuthorityStore {
    #[cfg_attr(feature = "read-meter", track_caller)]
    fn history_of(&self, campaign_id: &str) -> StoreResult<Connection> {
        let connection = self.connect_read_only()?;
        let known =
            named_rows(&connection, "SELECT 1 FROM campaigns WHERE campaign_id = ?", &[&campaign_id])?;
        if known.1.is_empty() {
            return Err(rejected("Campaign is unavailable: missing or purged", "command_rejected"));
        }
        Ok(connection)
    }

    /// Whether the campaign has this TURN.
    pub fn has_turn(&self, campaign_id: &str, turn_id: &str) -> StoreResult<bool> {
        let found = named_rows(
            &self.history_of(campaign_id)?,
            "SELECT 1 FROM turns WHERE campaign_id = ? AND turn_id = ?",
            &[&campaign_id, &turn_id],
        )?;
        Ok(!found.1.is_empty())
    }

    /// Every TALK event: the words the player was shown.
    pub fn campaign_talk(&self, campaign_id: &str) -> StoreResult<Vec<CanonicalEvent>> {
        each(
            &self.history_of(campaign_id)?,
            "SELECT * FROM canonical_events WHERE campaign_id = ? AND event_type = 'talk' ORDER BY sequence",
            &[&campaign_id],
            event,
        )
    }

    /// The events one narration attempt saved.
    pub fn attempt_events(&self, campaign_id: &str, attempt_id: &str) -> StoreResult<Vec<CanonicalEvent>> {
        each(
            &self.history_of(campaign_id)?,
            "SELECT * FROM canonical_events WHERE campaign_id = ? AND attempt_id = ? ORDER BY sequence",
            &[&campaign_id, &attempt_id],
            event,
        )
    }

    /// Every event of these actions.
    pub fn events_of_actions(
        &self,
        campaign_id: &str,
        action_ids: &[&str],
    ) -> StoreResult<Vec<CanonicalEvent>> {
        each(
            &self.history_of(campaign_id)?,
            "SELECT * FROM canonical_events WHERE campaign_id = ? \
             AND action_id IN (SELECT value FROM json_each(?)) ORDER BY sequence",
            &[&campaign_id, &json_list(action_ids)],
            event,
        )
    }

    /// The tool results of the actions committed after `sequence`.
    pub fn results_committed_after(
        &self,
        campaign_id: &str,
        sequence: i64,
    ) -> StoreResult<Vec<CanonicalEvent>> {
        each(
            &self.history_of(campaign_id)?,
            "SELECT * FROM canonical_events WHERE campaign_id = ?1 AND event_type = 'tool_result' \
             AND action_id IN (SELECT action_id FROM canonical_events WHERE campaign_id = ?1 \
             AND event_type = 'action_committed' AND sequence > ?2) ORDER BY sequence",
            &[&campaign_id, &sequence],
            event,
        )
    }

    /// The id of every committed action, in the order they were committed.
    pub fn committed_action_ids(&self, campaign_id: &str) -> StoreResult<Vec<String>> {
        let found = named_rows(
            &self.history_of(campaign_id)?,
            "SELECT action_id FROM canonical_events WHERE campaign_id = ? \
             AND event_type = 'action_committed' ORDER BY sequence",
            &[&campaign_id],
        )?;
        found.1.iter().map(|row| stored_text(&row[0])).collect()
    }

    /// These actions' records, in the order they were saved.
    pub fn actions_of(&self, campaign_id: &str, action_ids: &[&str]) -> StoreResult<Vec<ActionRecord>> {
        each(
            &self.history_of(campaign_id)?,
            "SELECT * FROM actions WHERE campaign_id = ? AND action_id IN (SELECT value FROM json_each(?)) \
             ORDER BY resulting_revision, action_id",
            &[&campaign_id, &json_list(action_ids)],
            action,
        )
    }
}
