//! Whether anything the player's page shows can have changed: three counters the page reads
//! cheaply before its full reads, bumped by every committed write on an operation connection.
//!
//! Every [`crate::authority_store::AuthorityStore::connect`] connection records which tables each
//! transaction changes (SQLite's update hook, part of every SQLite build) and, once it has
//! committed (the write-ahead log hook, after the commit, so no counter moves before the change can
//! be read), bumps one counter:
//! - **messages**, when it only added session messages that the store's one message insert
//!   ([`inserting`]) marked as shown only by the session history: a kind on
//!   [`HISTORY_ONLY_MESSAGE_KINDS`] or evidence on [`HISTORY_ONLY_EVIDENCE`], with no canonical
//!   sequence;
//! - **gated**, when it changed only tables whose changes a held presentation point keeps from
//!   the player (a live GM response's mechanics: the page's reads stop at the point), besides such
//!   messages;
//! - **campaign** otherwise, and for a commit whose changes are unknown.
//!
//! So an unclassified table, a message kind nobody listed, a message written any other way, any
//! update or delete of a message, or a commit the hook saw nothing of, always counts as a campaign
//! change: a missed exclusion costs the page one read; a missed change would leave it stale.
//! Canonical references are not listed: the projection reads the canonical sequence of every
//! message after an interrupted input. `sylvia-app`'s `tests/display_changes.rs` ties the lists to
//! the readers: no [`ContentKind`] (the kinds the player's reads match on) is listed, the readers'
//! code names no listed kind, and appending a message of each listed kind leaves the projection,
//! panels and action sequence as they were, with or without a Retry offer.
//!
//! Rolled-back transactions change nothing and bump nothing. Changes that are not store writes (a
//! presentation point moving, a narration attempt ending, campaign work starting or finishing)
//! call [`bump_campaign`] where they happen.
//!
//! The counters are process-wide, so a store opened again never repeats a value the page has
//! already seen, and [`DisplayChanges::epoch`] tells a page that the owner itself was replaced.
//!
//! [`ContentKind`]: sylvia_domain::session::ContentKind

use rusqlite::hooks::Action;
use std::cell::Cell;
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use sylvia_domain::session::{SessionMessage, SessionMessageKind};

/// A session message only the session history shows, recorded as this table's name.
const EXCHANGE_MESSAGE: &str = "agent_session_messages";

/// Tables a live GM response's mechanics commit, whose changes the player's reads show only from
/// the presentation point on. `tests/display_changes.rs` in `sylvia-app` proves the page's reads
/// answer the same before and after such a commit while the point is held.
const GATED_TABLES: [&str; 7] = [
    "actions",
    "campaign_revisions",
    "campaign_state",
    "campaigns",
    "canonical_events",
    "idempotency_records",
    "mutations",
];

/// Every committed mechanic writes this table: a commit is gated only if it is a mechanic's, so
/// another change to one of [`GATED_TABLES`] (a campaign renamed, say) is still a campaign change.
const MECHANIC_TABLE: &str = "actions";

/// Session message kinds only the session history shows: the GM exchange's words and safe
/// thinking.
pub const HISTORY_ONLY_MESSAGE_KINDS: [SessionMessageKind; 2] =
    [SessionMessageKind::SafeThink, SessionMessageKind::Talk];

/// Evidence, by its content `kind`, only the session history shows: the GM exchange's records
/// (its request journal and native records, context checkpoints, tool calls and results, receipts,
/// corrections and the steps of an engine turn).
pub const HISTORY_ONLY_EVIDENCE: [&str; 22] = [
    "automatic_engine_transition_completed",
    "automatic_engine_transition_requested",
    "gm_fixed_tool_refusal",
    "gm_mechanic_receipt",
    "gm_native_records",
    "gm_wire_journal",
    "isolated_participant_decision",
    "isolated_participant_result",
    "local_context_window",
    "mcp_read_campaign_reference",
    "mcp_search_campaign_knowledge",
    "mechanics_activity",
    "mechanics_rejection",
    "provider_empty_completion",
    "provider_forced_tool_call_missing",
    "provider_forced_tool_json_normalized",
    "provider_player_turn_step",
    "provider_repeated_player_facing_response",
    "provider_story_goes_back",
    "provider_tool_calls",
    "provider_tool_results",
    "working_context_checkpoint",
];

static MESSAGES: AtomicU64 = AtomicU64::new(0);
static CAMPAIGN: AtomicU64 = AtomicU64::new(0);
static GATED: AtomicU64 = AtomicU64::new(0);

/// The counters as the page reads them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayChanges {
    /// This process's own value: counters from another owner are not comparable.
    pub epoch: u64,
    pub messages: u64,
    pub campaign: u64,
    pub gated: u64,
}

/// The counters now.
pub fn display_changes() -> DisplayChanges {
    static EPOCH: OnceLock<u64> = OnceLock::new();
    let epoch = *EPOCH.get_or_init(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        // A browser page has no process, and asking for its id stops the program.
        let process = if cfg!(target_family = "wasm") { 0 } else { std::process::id() };
        // Below 2^53, so a page's number holds it exactly.
        (now.as_nanos() as u64 ^ u64::from(process).rotate_left(40)) & ((1 << 53) - 1)
    });
    DisplayChanges {
        epoch,
        messages: MESSAGES.load(Ordering::SeqCst),
        campaign: CAMPAIGN.load(Ordering::SeqCst),
        gated: GATED.load(Ordering::SeqCst),
    }
}

/// A change the page shows that is not a classified store write.
pub fn bump_campaign() {
    CAMPAIGN.fetch_add(1, Ordering::SeqCst);
}

/// Whether `message` is of a kind only the session history shows, with no canonical sequence.
pub fn history_only(message: &SessionMessage) -> bool {
    if message.canonical_sequence().is_some() {
        return false;
    }
    match message.kind() {
        SessionMessageKind::Evidence => match message.content().get("kind") {
            Some(sylvia_base::Json::String(kind)) => HISTORY_ONLY_EVIDENCE.contains(&kind.as_str()),
            _ => false,
        },
        kind => HISTORY_ONLY_MESSAGE_KINDS.contains(&kind),
    }
}

thread_local! {
    /// Whether the session message being inserted on this thread now is [`history_only`]. SQLite
    /// calls the update hook on the inserting thread, inside the insert.
    static HISTORY_ONLY_INSERT: Cell<bool> = const { Cell::new(false) };
}

/// Run `insert`, the statement that inserts `message`, so the commit counts it as a messages
/// change if it is [`history_only`]. Every other insert of a session message is a campaign change.
pub(crate) fn inserting<T>(message: &SessionMessage, insert: impl FnOnce() -> T) -> T {
    struct Unmark;
    impl Drop for Unmark {
        fn drop(&mut self) {
            HISTORY_ONLY_INSERT.set(false);
        }
    }
    HISTORY_ONLY_INSERT.set(history_only(message));
    let _unmark = Unmark;
    insert()
}

/// What one changed row records: its table's name, or a name no class allows for a session
/// message another read may look at.
fn change_of(action: Action, table: &str) -> String {
    let history_only = action == Action::SQLITE_INSERT && HISTORY_ONLY_INSERT.get();
    if table != EXCHANGE_MESSAGE || history_only {
        table.to_owned()
    } else {
        format!("{table}: read by the player")
    }
}

/// Which counter a commit that changed `tables` bumps.
fn classify(tables: &BTreeSet<String>) -> &'static AtomicU64 {
    let only =
        |allowed: &[&str]| !tables.is_empty() && tables.iter().all(|table| allowed.contains(&table.as_str()));
    if only(&[EXCHANGE_MESSAGE]) {
        &MESSAGES
    } else if tables.contains(MECHANIC_TABLE)
        && only(&[[EXCHANGE_MESSAGE].as_slice(), GATED_TABLES.as_slice()].concat())
    {
        &GATED
    } else {
        &CAMPAIGN
    }
}

type Observer = Box<dyn Fn(&BTreeSet<String>) + Send + Sync>;

static OBSERVER: Mutex<Option<Observer>> = Mutex::new(None);

/// Tests: see what every commit changed (`None` stops).
#[doc(hidden)]
pub fn observe_commits(observer: Option<Observer>) {
    *OBSERVER.lock().unwrap_or_else(PoisonError::into_inner) = observer;
}

/// Record `connection`'s changes and bump a counter at each commit.
pub(crate) fn watch(connection: rusqlite::Connection) -> rusqlite::Result<WatchedConnection> {
    watch_with(connection, |tables| {
        classify(tables).fetch_add(1, Ordering::SeqCst);
        if let Some(observer) = OBSERVER.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
            observer(tables);
        }
    })
}

/// SQLite's own default: checkpoint the write-ahead log once it holds this many pages.
const AUTOCHECKPOINT_PAGES: i32 = 1000;

/// A connection whose committed changes move the counters. It takes its hooks away before it
/// closes: SQLite frees them (rusqlite keeps them as the connection's client data) before it rolls
/// back a transaction left open at close, and that rollback would call the freed rollback hook.
pub struct WatchedConnection(Option<rusqlite::Connection>);

impl WatchedConnection {
    /// Close it, as [`rusqlite::Connection::close`].
    pub fn close(mut self) -> Result<(), (rusqlite::Connection, rusqlite::Error)> {
        let mut connection = self.0.take().expect("an open connection");
        unwatch(&mut connection);
        connection.close()
    }
}

impl std::ops::Deref for WatchedConnection {
    type Target = rusqlite::Connection;

    fn deref(&self) -> &rusqlite::Connection {
        self.0.as_ref().expect("an open connection")
    }
}

impl std::ops::DerefMut for WatchedConnection {
    fn deref_mut(&mut self) -> &mut rusqlite::Connection {
        self.0.as_mut().expect("an open connection")
    }
}

impl Drop for WatchedConnection {
    fn drop(&mut self) {
        if let Some(connection) = &mut self.0 {
            unwatch(connection);
        }
    }
}

/// Take `connection`'s hooks away; a transaction still open then rolls back unrecorded, as its
/// connection goes.
fn unwatch(connection: &mut rusqlite::Connection) {
    let _ = connection.rollback_hook(None::<fn()>);
    let _ =
        connection.wal_hook(None::<fn(&mut rusqlite::hooks::Wal, std::ffi::c_int) -> rusqlite::Result<()>>);
    let _ = connection.update_hook(None::<fn(Action, &str, &str, i64)>);
}

/// Call `committed` with what each transaction `connection` commits changed, once it has
/// committed. The update hook records each changed row's table as the statement runs; the
/// write-ahead log hook, which SQLite calls after the commit has taken place and its write lock is
/// released, hands them on, so no counter moves before another connection can read the change; a
/// rollback drops them. The store's databases are always in WAL mode (`AuthorityStore::open`).
/// Registering the hook replaces SQLite's automatic checkpoint, so it checkpoints as that does.
fn watch_with(
    mut connection: rusqlite::Connection,
    committed: impl Fn(&BTreeSet<String>) + Send + 'static,
) -> rusqlite::Result<WatchedConnection> {
    let changed = Arc::new(Mutex::new(BTreeSet::<String>::new()));
    let recorded = Arc::clone(&changed);
    connection.update_hook(Some(move |action, _database: &str, table: &str, _row: i64| {
        recorded.lock().unwrap_or_else(PoisonError::into_inner).insert(change_of(action, table));
    }))?;
    let at_commit = Arc::clone(&changed);
    connection.wal_hook(Some(move |wal: &mut rusqlite::hooks::Wal, pages: std::ffi::c_int| {
        let tables = std::mem::take(&mut *at_commit.lock().unwrap_or_else(PoisonError::into_inner));
        committed(&tables);
        if pages >= AUTOCHECKPOINT_PAGES {
            // As SQLite's own hook: a passive checkpoint, whose failure leaves it to the next.
            let _ = wal.checkpoint();
        }
        Ok(())
    }))?;
    // Watched before it is hooked further, so an error from here on still unhooks it.
    let mut connection = WatchedConnection(Some(connection));
    connection.rollback_hook(Some(move || changed.lock().unwrap_or_else(PoisonError::into_inner).clear()))?;
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn tables(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    /// One step on a watched connection: SQL, or a session message inserted as the store inserts
    /// one.
    enum Step {
        Sql(String),
        Insert(SessionMessage),
    }

    fn sql(statement: &str) -> Step {
        Step::Sql(statement.to_owned())
    }

    fn insert(kind: SessionMessageKind, content: serde_json::Value, canonical_sequence: Option<i64>) -> Step {
        Step::Insert(SessionMessage::new("s", 1, "m", kind, &content, canonical_sequence).unwrap())
    }

    /// A database file in WAL mode, as the store's, removed when dropped.
    struct Scratch(std::path::PathBuf);

    impl Scratch {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let folder = std::env::temp_dir().join(format!(
                "sylvia-display-changes-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::SeqCst)
            ));
            std::fs::create_dir_all(&folder).unwrap();
            Self(folder)
        }

        fn database(&self) -> std::path::PathBuf {
            self.0.join("test.sqlite3")
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// The scratch database, in WAL mode, with the test tables.
    fn connection_on(scratch: &Scratch) -> rusqlite::Connection {
        let connection = rusqlite::Connection::open(scratch.database()).unwrap();
        let mode: String = connection.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0)).unwrap();
        assert_eq!(mode, "wal");
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS a (x); CREATE TABLE IF NOT EXISTS b (x); CREATE TABLE IF NOT EXISTS agent_session_messages (session_id, \
                 sequence, message_id, kind, content_json, canonical_sequence);",
            )
            .unwrap();
        connection
    }

    fn run(connection: &rusqlite::Connection, step: &Step) {
        match step {
            Step::Sql(statement) => connection.execute_batch(statement).unwrap(),
            Step::Insert(message) => {
                let content = serde_json::to_string(message.content()).unwrap();
                inserting(message, || {
                    connection
                        .execute(
                            "INSERT INTO agent_session_messages VALUES (?, ?, ?, ?, ?, ?)",
                            rusqlite::params![
                                message.session_id(),
                                message.sequence(),
                                message.message_id(),
                                message.kind().as_str(),
                                content,
                                message.canonical_sequence(),
                            ],
                        )
                        .unwrap()
                });
            }
        }
    }

    /// What SQLite reports on one watched connection: each commit's changes, in order.
    fn commits_of(steps: &[Step]) -> Vec<Vec<String>> {
        let scratch = Scratch::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let connection = watch_with(connection_on(&scratch), move |tables| {
            sink.lock().unwrap().push(tables.iter().cloned().collect())
        })
        .unwrap();
        for step in steps {
            run(&connection, step);
        }
        let commits = seen.lock().unwrap().clone();
        commits
    }

    fn all_classified(commits: &[Vec<String>], counter: &'static AtomicU64) {
        for commit in commits {
            assert!(std::ptr::eq(classify(&commit.iter().cloned().collect()), counter), "{commit:?}");
        }
    }

    #[test]
    fn reads_bump_nothing_and_rollbacks_forget_their_tables() {
        let reads = commits_of(&[sql("SELECT * FROM a"), sql("BEGIN; SELECT * FROM b; COMMIT;")]);
        assert_eq!(reads, Vec::<Vec<String>>::new(), "a read commits nothing");
        assert_eq!(
            commits_of(&[
                sql("BEGIN IMMEDIATE; INSERT INTO a VALUES (1); ROLLBACK;"),
                sql("INSERT INTO b VALUES (1)")
            ]),
            vec![vec!["b".to_owned()]]
        );
        assert_eq!(
            commits_of(&[sql("BEGIN; INSERT INTO a VALUES (1); UPDATE b SET x = 2; COMMIT;")]),
            vec![vec!["a".to_owned()]],
            "an update that changes no row records nothing"
        );
    }

    /// Also the proof that the update hook reports changes in the SQLite we build: without it no
    /// commit records a table, and every commit counts as a campaign change.
    #[test]
    fn history_only_messages_are_a_messages_change() {
        let commits = commits_of(&[
            insert(SessionMessageKind::Talk, json!({"text": "Hello."}), None),
            insert(SessionMessageKind::SafeThink, json!({"text": "Hmm."}), None),
            insert(SessionMessageKind::Evidence, json!({"kind": "gm_wire_journal"}), None),
        ]);
        assert_eq!(commits, vec![vec![EXCHANGE_MESSAGE.to_owned()]; 3]);
        all_classified(&commits, &MESSAGES);
    }

    #[test]
    fn every_unlisted_unmarked_or_changed_message_is_a_campaign_change() {
        let mut steps: Vec<Step> =
            ["session_attempt_terminal", "player_action_response", "a_kind_nobody_listed"]
                .iter()
                .map(|kind| insert(SessionMessageKind::Evidence, json!({"kind": kind}), None))
                .collect();
        steps.extend([
            insert(SessionMessageKind::Evidence, json!({"text": "no kind"}), None),
            insert(SessionMessageKind::Evidence, json!({"kind": 3}), None),
            insert(SessionMessageKind::User, json!({"text": "Go north."}), None),
            insert(SessionMessageKind::Steering, json!({}), None),
            insert(SessionMessageKind::HumanReview, json!({}), None),
            insert(SessionMessageKind::CanonicalReference, json!({}), Some(7)),
            // Written without the store's message insert, and after a marked insert has ended.
            sql("INSERT INTO agent_session_messages VALUES ('s', 1, 'm', 'talk', '{}', NULL)"),
            sql("BEGIN; INSERT INTO agent_session_messages VALUES ('s', 1, 'm', 'talk', '{}', NULL); \
                 UPDATE agent_session_messages SET content_json = '{\"text\": \"x\"}'; COMMIT;"),
            sql("DELETE FROM agent_session_messages WHERE kind = 'talk'"),
        ]);
        let commits = commits_of(&steps);
        assert_eq!(commits.len(), steps.len());
        all_classified(&commits, &CAMPAIGN);
    }

    #[test]
    fn a_marked_insert_marks_only_its_message() {
        let marked = insert(SessionMessageKind::Talk, json!({"text": "Hello."}), None);
        let Step::Insert(message) = &marked else { unreachable!() };
        let scratch = Scratch::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let connection =
            watch_with(connection_on(&scratch), move |tables| sink.lock().unwrap().push(tables.clone()))
                .unwrap();
        inserting(message, || connection.execute_batch("BEGIN; INSERT INTO a VALUES (1); COMMIT;").unwrap());
        assert!(!HISTORY_ONLY_INSERT.get(), "the mark ends with its insert");
        all_classified(
            &seen.lock().unwrap().iter().map(|tables| tables.iter().cloned().collect()).collect::<Vec<_>>(),
            &CAMPAIGN,
        );
    }

    #[test]
    fn an_unknown_or_empty_commit_is_a_campaign_change() {
        assert!(std::ptr::eq(classify(&tables(&[])), &CAMPAIGN));
        assert!(std::ptr::eq(
            classify(&tables(&["agent_session_messages", "pending_mechanics_actions"])),
            &CAMPAIGN
        ));
        assert!(std::ptr::eq(classify(&tables(&["narration_interruptions"])), &CAMPAIGN));
    }

    #[test]
    fn only_a_mechanic_s_own_tables_are_a_gated_change() {
        let mechanic =
            ["actions", "campaign_revisions", "campaign_state", "campaigns", "canonical_events", "mutations"];
        assert!(std::ptr::eq(classify(&tables(&mechanic)), &GATED));
        assert!(std::ptr::eq(classify(&tables(&[&mechanic[..], &[EXCHANGE_MESSAGE]].concat())), &GATED));
        assert!(std::ptr::eq(classify(&tables(&["campaigns"])), &CAMPAIGN), "not a mechanic");
        assert!(
            std::ptr::eq(classify(&tables(&["campaigns", "canonical_events"])), &CAMPAIGN),
            "not a mechanic"
        );
        assert!(
            std::ptr::eq(
                classify(&tables(&[&mechanic[..], &["pending_mechanics_actions"]].concat())),
                &CAMPAIGN
            ),
            "a table no held-point test covers"
        );
    }

    /// A poll never sees a counter move before it can read the change: nothing moves while the
    /// transaction is open, the commit moves it once, by when another connection already reads the
    /// new row, and a rollback moves nothing.
    #[test]
    fn a_change_counts_only_once_another_connection_can_read_it() {
        let scratch = Scratch::new();
        let database = scratch.database();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let connection = watch_with(connection_on(&scratch), move |tables| {
            let reader = rusqlite::Connection::open(&database).unwrap();
            let rows: i64 = reader.query_row("SELECT COUNT(*) FROM a", [], |row| row.get(0)).unwrap();
            sink.lock().unwrap().push((tables.clone(), rows));
        })
        .unwrap();
        connection.execute_batch("BEGIN IMMEDIATE; INSERT INTO a VALUES (1);").unwrap();
        connection.execute("INSERT INTO a VALUES (2)", []).unwrap();
        assert!(seen.lock().unwrap().is_empty(), "an open transaction moves nothing");
        connection.execute_batch("COMMIT").unwrap();
        assert_eq!(*seen.lock().unwrap(), vec![(tables(&["a"]), 2)], "the commit moves it once, readable");
        connection.execute_batch("BEGIN IMMEDIATE; INSERT INTO a VALUES (3); ROLLBACK;").unwrap();
        connection.execute("INSERT INTO a VALUES (4)", []).unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![(tables(&["a"]), 2), (tables(&["a"]), 3)],
            "a rollback moves nothing and leaves nothing for the next commit"
        );
    }

    /// The crash this type prevents: a watched connection dropped, or closed, with its transaction
    /// still open rolls it back without calling a hook SQLite has already freed.
    #[test]
    fn a_connection_closed_mid_transaction_closes_safely() {
        let scratch = Scratch::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        for close in [false, true] {
            let sink = Arc::clone(&seen);
            let connection =
                watch_with(connection_on(&scratch), move |tables| sink.lock().unwrap().push(tables.clone()))
                    .unwrap();
            connection.execute_batch("BEGIN IMMEDIATE; INSERT INTO a VALUES (1);").unwrap();
            if close {
                connection.close().unwrap();
            } else {
                drop(connection);
            }
        }
        let reader = connection_on(&scratch);
        let rows: i64 = reader.query_row("SELECT COUNT(*) FROM a", [], |row| row.get(0)).unwrap();
        assert_eq!((rows, seen.lock().unwrap().len()), (0, 0), "rolled back, nothing counted");
    }

    /// The hook takes the place of SQLite's automatic checkpoint, so it checkpoints as that does:
    /// the log stops growing at about a thousand pages.
    #[test]
    fn the_log_is_still_checkpointed() {
        let scratch = Scratch::new();
        let connection = watch_with(connection_on(&scratch), |_| {}).unwrap();
        let page: i64 = connection.query_row("PRAGMA page_size", [], |row| row.get(0)).unwrap();
        for _ in 0..3000 {
            connection.execute("INSERT INTO b VALUES (zeroblob(?))", [page]).unwrap();
        }
        let log = std::fs::metadata(scratch.0.join("test.sqlite3-wal")).unwrap().len();
        // Each commit adds about two pages; unchecked, 3000 commits would leave about 6000.
        assert!(log < 1200 * (page as u64 + 24), "the log holds {log} bytes");
    }

    /// What the hooks cost each write: `cargo test -p sylvia-store --lib cost_per_write --
    /// --ignored --nocapture`. Watched and unwatched rounds alternate, each going first in turn, and
    /// each side reports its median, with SQLite's sync off (the hooks' own work) and FULL (as the store writes).
    #[test]
    #[ignore]
    fn cost_per_write() {
        const WRITES: u32 = 2_000;
        const ROUNDS: usize = 15;
        let round = |watched: bool, sync: &str| {
            let scratch = Scratch::new();
            let plain = connection_on(&scratch);
            plain.execute_batch(&format!("PRAGMA synchronous = {sync}")).unwrap();
            let connection = if watched {
                watch_with(plain, |tables| {
                    std::hint::black_box(classify(tables));
                })
                .unwrap()
            } else {
                WatchedConnection(Some(plain))
            };
            let message =
                SessionMessage::new("s", 1, "m", SessionMessageKind::Talk, &json!({"text": "Hi."}), None)
                    .unwrap();
            let started = std::time::Instant::now();
            for _ in 0..WRITES {
                inserting(&message, || {
                    connection
                        .execute(
                            "INSERT INTO agent_session_messages VALUES ('s', 1, 'm', 'talk', '{}', NULL)",
                            [],
                        )
                        .unwrap()
                });
            }
            started.elapsed().as_nanos() as f64 / f64::from(WRITES)
        };
        let median = |mut values: Vec<f64>| {
            values.sort_by(f64::total_cmp);
            values[values.len() / 2]
        };
        for sync in ["OFF", "FULL"] {
            let (mut plain, mut watched) = (Vec::new(), Vec::new());
            for index in 0..ROUNDS {
                // Each side goes first in turn, so a drift in the disk's speed falls on both.
                if index % 2 == 0 {
                    plain.push(round(false, sync));
                    watched.push(round(true, sync));
                } else {
                    watched.push(round(true, sync));
                    plain.push(round(false, sync));
                }
            }
            let (plain, watched) = (median(plain), median(watched));
            println!(
                "one-row commit, WAL file, synchronous {sync}: median {plain:.0} ns unwatched, {watched:.0} ns watched, \
                 {:.0} ns added",
                watched - plain
            );
        }
    }
}
