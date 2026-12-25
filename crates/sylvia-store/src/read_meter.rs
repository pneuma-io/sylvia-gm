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

/// Count from zero every connection opened from here on, until [`finish`].
pub fn start() {
    *COUNTERS.lock().unwrap_or_else(PoisonError::into_inner) = Some(Counters::new());
}

/// Stop counting; the steps since [`start`].
pub fn finish() -> Steps {
    let counters = COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).take().unwrap_or_default();
    counters.into_iter().map(|(call, steps)| (call, steps.load(Ordering::SeqCst))).collect()
}

/// Count this connection's steps for `caller`, when a count is running.
pub(crate) fn watch(connection: &mut Connection, caller: &Location<'_>) -> rusqlite::Result<()> {
    let steps = match COUNTERS.lock().unwrap_or_else(PoisonError::into_inner).as_mut() {
        None => return Ok(()),
        Some(counters) => {
            let file = caller.file().rsplit(['/', '\\']).next().unwrap_or_default();
            Arc::clone(counters.entry(format!("{file}:{}", caller.line())).or_default())
        }
    };
    connection.progress_handler(
        1,
        Some(move || {
            steps.fetch_add(1, Ordering::SeqCst);
            false
        }),
    )
}
