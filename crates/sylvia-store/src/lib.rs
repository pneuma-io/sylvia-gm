//! Lane 3 (storage and authority): the Rust home of `src/sylvia_gm/infrastructure` and
//! `application/authority.py`.
//!
//! Python's store and authority import each other; here they are modules of one crate with
//! explicit transaction operations. One dedicated thread owns the SQLite connection and takes
//! requests over a channel ([`handle::StoreHandle`]). See `docs/rust-port/README.md`.
//!
//! Ported so far: connection settings, the owner lock, the schema migration chain and the
//! exact schema identity check. The stored-content verifiers and transaction families follow.
//!
//! Dependencies point one way. The leaves ([`error`], `rows`, `json_text`, [`authority_store`],
//! [`plans`], [`campaigns`], [`schema`]) use no store family. The families (`actions`,
//! `sessions`, `packages`, ...) use the leaves and, where they must, each other; each adds its
//! operations to [`AuthorityStore`] in its own `impl` block. The open path ([`store`], with
//! [`migrations`] and the verifiers) uses the families. `cargo xtask cycles` keeps it that way.

pub mod action_execution;
pub mod actions;
pub mod activation;
pub mod archive_validation;
pub mod authority;
pub mod authority_store;
pub mod backup;
pub mod builder_launch_migration;
pub mod builder_source_ingest;
pub mod builder_sources;
pub mod campaign_archive;
pub mod campaign_confirmation;
pub mod campaign_create;
pub mod campaigns;
pub mod catalog_reads;
pub mod continuity;
pub mod creation_subflow;
pub mod error;
pub mod export;
pub mod export_writer;
pub mod f5;
pub mod guided;
pub mod guided_advance;
pub mod guided_finalize;
pub mod guided_start;
pub mod handle;
pub mod interruptions;
pub mod interview_navigation;
mod json_text;
pub mod lanes;
pub mod launch;
pub mod lifecycle;
pub mod manifest_reuse;
pub mod mechanics_choices;
pub mod migrations;
pub mod narration;
pub mod owner_lifecycle;
pub mod owner_lock;
mod owner_sessions;
pub mod package_reads;
pub mod packages;
mod participant_history;
pub mod plan_handoff;
pub mod plans;
mod player_reads;
pub mod private_records;
pub mod purge;
pub mod reasoning;
pub mod recovery;
pub mod recovery_graph;
pub mod recovery_staging;
pub mod reentry;
mod rows;
pub mod safe_file;
pub mod schema;
pub mod sequel;
pub mod sessions;
pub mod snapshots;
pub mod sql;
mod stopped_attempts;
pub mod store;
pub mod stored;
mod stored_campaigns;
mod stored_construction;
pub mod stored_sessions;
pub mod tool_cache;
mod verify;
pub mod work;

#[cfg(test)]
mod publication_fault_tests;

pub use authority_store::AuthorityStore;
pub use error::{StoreError, StoreResult};
pub use handle::{StoreHandle, StoreThread};
pub use lanes::{LaneGuard, LaneHold, LaneRegistry, OwnerLanes};
pub use owner_sessions::SessionWork;
pub use stored_construction::OperationResult;

/// The SQLite library this crate is built with (`sqlite3.sqlite_version` in Python).
pub fn sqlite_version() -> &'static str {
    rusqlite::version()
}
