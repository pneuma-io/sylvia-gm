//! Test tooling: how much work SQLite does, by the store call that opened the connection.
//!
//! A count of rows returned misses a lookup that returns one row and searches every saved row for
//! it. This counts SQLite's own steps through its progress handler, so a search and a decoded row
//! both show, and a busy machine changes nothing. Beside the steps it counts the rows SQLite gave
//! back, and the bytes of the rows the store read into memory. Only test builds enable the `read-meter`
//! feature (`cargo xtask owner-features` checks the shipped owner). The count is process-wide:
//! use it in a test binary of its own.

use rusqlite::trace::{TraceEvent, TraceEventCodes};
use rusqlite::types::Value;
use rusqlite::Connection;
use std::collections::BTreeMap;
use std::panic::Location;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

/// SQLite's steps by `file:line` of the store call that opened the connection.
pub type Steps = BTreeMap<String, u64>;

/// What the connections a store call opened cost.
#[derive(Default)]
struct Counter {
    steps: AtomicU64,
    rows: AtomicU64,
}

type Counters = BTreeMap<String, Arc<Counter>>;

static COUNTERS: Mutex<Option<Counters>> = Mutex::new(None);

/// Each store call's connection, in order.
static READS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The calls that loaded a campaign's whole history.
static WHOLE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The loads of every message of a chat, each by how many it read.
static CHATS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The rows SQLite gave back, by the store call that opened the connection.
static ROWS: Mutex<Steps> = Mutex::new(Steps::new());

/// The bytes of the rows read into memory, by the table their query names first.
static BYTES: Mutex<Steps> = Mutex::new(Steps::new());

/// Count from zero every connection opened from here on, until [`finish`].
pub fn start() {
    for counts in [&ROWS, &BYTES] {
        counts.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
    for loads in [&READS, &WHOLE, &CHATS] {
        loads.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
    *COUNTERS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Counters::new());
}

/// Stop counting; the steps since [`start`].
pub fn finish() -> Steps {
    let counters = COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
    let given = counters.iter().map(|(call, count)| (call.clone(), count.rows.load(Ordering::SeqCst)));
    *ROWS.lock().unwrap_or_else(PoisonError::into_inner) = given.collect();
    counters.into_iter().map(|(call, count)| (call, count.steps.load(Ordering::SeqCst))).collect()
}

/// After [`finish`], the rows SQLite gave back since [`start`], by the store call's `file:line`.
pub fn rows() -> Steps {
    ROWS.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The bytes of text and data in the rows the store's shared row reader read since [`start`], by the
/// table each query names first.
pub fn bytes() -> Steps {
    BYTES.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Rows a query read into memory.
pub(crate) fn decoded(query: &str, rows: &[Vec<Value>]) {
    if COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).is_none() {
        return;
    }
    let size = |value: &Value| match value {
        Value::Null => 0,
        Value::Integer(_) | Value::Real(_) => 8,
        Value::Text(text) => text.len(),
        Value::Blob(data) => data.len(),
    };
    let bytes: usize = rows.iter().flatten().map(size).sum();
    let table = query.split_whitespace().skip_while(|word| *word != "FROM").nth(1).unwrap_or("no table");
    let mut counts = BYTES.lock().unwrap_or_else(PoisonError::into_inner);
    *counts.entry(table.to_owned()).or_default() += bytes as u64;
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

/// Count this connection's steps and rows for `caller`, when a count is running.
pub(crate) fn watch(connection: &mut Connection, caller: &Location<'_>) -> rusqlite::Result<()> {
    let count = match COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        None => return Ok(()),
        Some(counters) => Arc::clone(counters.entry(place(caller)).or_default()),
    };
    READS.lock().unwrap_or_else(PoisonError::into_inner).push(place(caller));
    let given = Arc::clone(&count);
    connection.trace_v2(
        TraceEventCodes::SQLITE_TRACE_ROW,
        Some(move |_: TraceEvent<'_>| {
            given.rows.fetch_add(1, Ordering::SeqCst);
        }),
    )?;
    connection.progress_handler(
        1,
        Some(move || {
            count.steps.fetch_add(1, Ordering::SeqCst);
            false
        }),
    )
}
