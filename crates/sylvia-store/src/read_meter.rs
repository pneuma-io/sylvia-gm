//! Test tooling: how much work SQLite does, by the store call that opened the connection.
//!
//! A count of rows returned misses a lookup that returns one row and searches every saved row for
//! it. This counts SQLite's own steps through its progress handler, so a search and a decoded row
//! both show, and a busy machine changes nothing. Only test builds enable the `read-meter`
//! feature (`cargo xtask owner-features` checks the shipped owner). The count is process-wide:
//! use it in a test binary of its own.

use rusqlite::Connection;
use std::collections::BTreeMap;
use std::panic::Location;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// SQLite's steps by `file:line` of the store call that opened the connection.
pub type Steps = BTreeMap<String, u64>;

type Counters = BTreeMap<String, Arc<AtomicU64>>;

static COUNTERS: Mutex<Option<Counters>> = Mutex::new(None);

/// Each store call's connection, in order.
static READS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The calls that loaded a campaign's whole history.
static WHOLE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The loads of every message of a chat, each by how many it read.
static CHATS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The reads of a chat's saved evidence of some kinds, each by how many messages it gave.
static EVIDENCE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Count from zero every connection opened from here on, until [`finish`].
pub fn start() {
    for loads in [&READS, &WHOLE, &CHATS, &EVIDENCE] {
        loads.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
    *COUNTERS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Counters::new());
}

/// Stop counting; the steps since [`start`].
pub fn finish() -> Steps {
    let counters = COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
    counters.into_iter().map(|(call, steps)| (call, steps.load(Ordering::SeqCst))).collect()
}

/// Between [`start`] and [`finish`], the `file:line` of each store call that opened a connection, in order.
pub fn reads() -> Vec<String> {
    READS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Between [`start`] and [`finish`], each call that loaded a campaign's whole history (`AuthorityStore::snapshot`), by
/// its `file:line`, in order.
pub fn whole_histories() -> Vec<String> {
    WHOLE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Between [`start`] and [`finish`], each load of every message of a chat (`AuthorityStore::session_context` and the
/// like), as `<session> (<messages>)`, in order.
pub fn whole_chats() -> Vec<String> {
    CHATS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn whole_chat(session_id: &str, messages: usize) {
    if COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
        CHATS.lock().unwrap_or_else(PoisonError::into_inner).push(format!("{session_id} ({messages})"));
    }
}

/// Between [`start`] and [`finish`], each read of a chat's evidence by kind (`AuthorityStore::session_evidence_of_kinds`),
/// as `<session> <kinds> (<messages>)`, in order.
pub fn evidence_reads() -> Vec<String> {
    EVIDENCE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub(crate) fn saved_evidence(session_id: &str, kinds: &[&str], messages: usize) {
    if COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).is_some() {
        let read = format!("{session_id} {} ({messages})", kinds.join(" "));
        EVIDENCE.lock().unwrap_or_else(PoisonError::into_inner).push(read);
    }
}

fn place(caller: &Location<'_>) -> String {
    let file = caller.file().rsplit(['/', '\\']).next().unwrap_or_default();
    format!("{file}:{}", caller.line())
}

pub(crate) fn whole_history(caller: &Location<'_>) {
    if COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
        return;
    }
    WHOLE.lock().unwrap_or_else(PoisonError::into_inner).push(place(caller));
}

/// Count this connection's steps for `caller`, when a count is running.
pub(crate) fn watch(connection: &mut Connection, caller: &Location<'_>) -> rusqlite::Result<()> {
    let steps = match COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        None => return Ok(()),
        Some(counters) => Arc::clone(counters.entry(place(caller)).or_default()),
    };
    READS.lock().unwrap_or_else(PoisonError::into_inner).push(place(caller));
    connection.progress_handler(
        1,
        Some(move || {
            steps.fetch_add(1, Ordering::SeqCst);
            false
        }),
    )
}
