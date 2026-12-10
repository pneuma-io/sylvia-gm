//! A canonical message with its ledger tags.
//!
//! The message and its tags are kept apart: a request is built from [`Tagged::message`], and
//! only the context ledger reads [`Tagged::tags`].

use serde_json::Value as Json;
use sylvia_base::JsonMap;

/// A fixed instruction block.
pub const STABLE_KEY: &str = "_stable_instruction";
/// A saved message's conversation identity.
pub const LEDGER_KEY: &str = "_ledger_key";
/// An application-created user-role record.
pub const HOST_RECORD_KEY: &str = "_host_record";
pub const LEDGER_ENTRY_KEY: &str = "_ledger_entry";
/// On the fresh-state message, the still-active continuity record ids per fact list. Host-only
/// metadata, never message content.
pub const ACTIVE_RECORDS_KEY: &str = "_active_record_ids";

/// A canonical message and its ledger tags (`Tagged`).
#[derive(Debug, Clone, PartialEq)]
pub struct Tagged {
    pub message: JsonMap,
    pub tags: JsonMap,
}

impl Tagged {
    /// A message without tags.
    pub fn plain(message: JsonMap) -> Self {
        Self { message, tags: JsonMap::new() }
    }

    pub fn with(message: JsonMap, key: &str, value: Json) -> Self {
        let mut tags = JsonMap::new();
        tags.insert(key.to_owned(), value);
        Self { message, tags }
    }

    /// The tag, else the message's own item of that name.
    pub fn tag_of(&self, name: &str) -> Option<&Json> {
        self.tags.get(name).or_else(|| self.message.get(name))
    }
}

impl From<JsonMap> for Tagged {
    fn from(message: JsonMap) -> Self {
        Self::plain(message)
    }
}
