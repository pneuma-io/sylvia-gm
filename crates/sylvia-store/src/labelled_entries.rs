//! A labelled entry in a session's saved history: something that happened to the campaign outside
//! normal play, saved in the same transaction as the change it names.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::sessions::append_message;
use sylvia_domain::authority::owned_payload;
use sylvia_domain::session::{LabelledEntryContent, SessionMessage, SessionMessageKind};

/// One labelled entry for a session's history.
#[derive(Debug, Clone, Copy)]
pub struct SessionEntry<'a> {
    pub session_id: &'a str,
    pub message_id: &'a str,
    pub entry: &'a LabelledEntryContent,
}

impl SessionEntry<'_> {
    /// The entry appended on the caller's transaction, so it is saved or lost with the change.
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
    /// A labelled entry with no change of its own to be saved with.
    pub fn append_labelled_entry(&self, entry: &SessionEntry<'_>) -> StoreResult<SessionMessage> {
        self.ensure_session_schema()?;
        self.in_immediate(|connection| entry.append_on(connection))
    }
}
