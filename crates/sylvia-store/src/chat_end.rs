//! A chat read from its newest message back, for what only its newest part can answer.
//!
//! A chat grows all through a campaign, and most questions about it are about the reply going on or
//! the one before. [`ChatEnd`] starts at the last message and reads older ones only as long as its
//! reader asks for them, so such a question costs as much late in a campaign as early.

use crate::authority_store::AuthorityStore;
use crate::error::StoreResult;
use crate::player_reads::json_list;
use crate::rows::{named_rows, stored_int, stored_text, Named};
use crate::sessions::{message_from_row, optional_int, table_exists};
use sylvia_domain::session::SessionMessage;

/// How many messages back the first read goes. Each further one goes as far again.
const FIRST: i64 = 64;

/// The messages one question about a chat needs.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    /// The message kinds taken whatever they hold.
    pub kinds: &'a [&'a str],
    /// The evidence taken, by its content's `kind`.
    pub evidence: &'a [&'a str],
}

/// The end of one Game Master's chat, as far back as it has been read.
#[derive(Debug, Clone)]
pub struct ChatEnd {
    session_id: String,
    messages: Vec<SessionMessage>,
    /// The first sequence read, or one after the last message.
    from: i64,
    /// One after the last message when the reading began.
    end: i64,
}

impl ChatEnd {
    /// The wanted messages read so far, oldest first.
    pub fn messages(&self) -> &[SessionMessage] {
        &self.messages
    }

    /// Whether the chat has nothing older.
    pub fn is_whole(&self) -> bool {
        self.from <= 1
    }
}

impl AuthorityStore {
    /// The ends of the campaign's Game Master chats, the newest chat first, with nothing read yet.
    pub fn chat_ends(&self, campaign_id: &str) -> StoreResult<Vec<ChatEnd>> {
        let connection = self.connect_read_only()?;
        if !table_exists(&connection, "agent_sessions")? {
            return Ok(Vec::new());
        }
        let sessions = named_rows(
            &connection,
            "SELECT session_id FROM agent_sessions WHERE campaign_id = ? AND role = 'dm' ORDER BY rowid DESC",
            &[&campaign_id],
        )?;
        sessions
            .1
            .iter()
            .map(|row| {
                let session_id = stored_text(&row[0])?;
                let last = "SELECT MAX(sequence) FROM agent_session_messages WHERE session_id = ?";
                let end = optional_int(&connection, last, &[&session_id])?.unwrap_or(0) + 1;
                Ok(ChatEnd { session_id, messages: Vec::new(), from: end, end })
            })
            .collect()
    }

    /// Whether the chat has been read back as far as this message.
    pub fn is_read(&self, chat: &ChatEnd, message_id: &str) -> StoreResult<bool> {
        let found = named_rows(
            &*self.connect_read_only()?,
            "SELECT sequence FROM agent_session_messages WHERE session_id = ? AND message_id = ?",
            &[&chat.session_id, &message_id],
        )?
        .1;
        found.first().map_or(Ok(false), |row| Ok(stored_int(&row[0])? >= chat.from))
    }

    /// Read the next older part of the chat.
    pub fn read_back(&self, chat: &mut ChatEnd, wanted: Wanted<'_>) -> StoreResult<()> {
        let from = (chat.from - FIRST.max(chat.end - chat.from)).max(1);
        let (columns, rows) = named_rows(
            &*self.connect_read_only()?,
            "SELECT * FROM agent_session_messages WHERE session_id = ?1 AND sequence >= ?2 AND sequence < ?3 \
             AND (kind IN (SELECT value FROM json_each(?4)) OR (kind = 'evidence' \
             AND json_extract(content_json, '$.kind') IN (SELECT value FROM json_each(?5)))) ORDER BY sequence",
            &[&chat.session_id, &from, &chat.from, &json_list(wanted.kinds), &json_list(wanted.evidence)],
        )?;
        let mut messages = rows
            .into_iter()
            .map(|values| message_from_row(&Named { columns: &columns, values }))
            .collect::<StoreResult<Vec<_>>>()?;
        messages.append(&mut chat.messages);
        (chat.messages, chat.from) = (messages, from);
        Ok(())
    }
}
