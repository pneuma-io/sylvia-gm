//! The comparison tool's reusable parts, for crates that compare with recordings below the owner.
//!
//! - [`dbdump`]: dump a SQLite database table by table in the recording format, so a store
//!   test can compare a database with a recorded one the same way the sessions do.
//! - [`diff`]: normalise two recordings under declared rules and list where they differ.
//! - [`journal_chain`]: whether a recorded database's context-ledger journal links up.
//! - [`kinds`]: say what kind of change each difference is, and group them across sessions.
//!
//! The `sylvia-compare` executable (`main.rs`) builds on these.

#![warn(unreachable_pub)]

pub mod dbdump;
pub mod diff;
pub mod journal_chain;
pub mod kinds;
