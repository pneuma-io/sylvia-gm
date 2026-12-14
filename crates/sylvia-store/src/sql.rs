//! The SQL the store executes and hashes, byte for byte.
//!
//! The stored `sqlite_master` text and every `sql_sha256` in `schema_migrations` come from the
//! files under `crates/sylvia-store/sql`, so they are frozen: `tests/schema_vectors.rs` checks
//! every digest and schema identity against the recorded vectors. The repair extension came after
//! those vectors were recorded; `tests/schema_vectors.rs` pins its digest and identity itself.

pub const MIGRATION_1: &str = include_str!("../sql/m01_f1_neutral_authority.sql");
pub const MIGRATION_2: &str = include_str!("../sql/m02_f2_provisional_event_protocol.sql");
pub const MIGRATION_3: &str = include_str!("../sql/m03_f3_sqlite_package_library.sql");
pub const MIGRATION_4: &str = include_str!("../sql/m04_f4_builder_dm_sessions.sql");
pub const PREDECESSOR_MIGRATION_5: &str = include_str!("../sql/m05_predecessor.sql");
pub const CAMPAIGN_IDENTITY_DELTA: &str = include_str!("../sql/m05_campaign_identity_delta.sql");
pub const LIFECYCLE_EXTENSION: &str = include_str!("../sql/ext_lifecycle_v3.sql");
pub const RECOVERY_EXTENSION: &str = include_str!("../sql/ext_recovery_v1.sql");
pub const PURGE_CAMPAIGN_OPERATIONS: &str = include_str!("../sql/ext_purge_campaign_operations.sql");
/// Hashed as the purge extension; its statements are run separately.
pub const PURGE_EXTENSION: &str = include_str!("../sql/ext_purge_v1.sql");
/// The repair extension: `campaign_operations` and `campaign_lifecycle_transitions` rebuilt to
/// accept `repair_campaign`, installed by the first repair's swap.
pub const REPAIR_EXTENSION: &str = include_str!("../sql/ext_repair_v1.sql");
pub const MIGRATION_6: &str = include_str!("../sql/m06_state_ownership.sql");
pub const MIGRATION_7: &str = include_str!("../sql/m07_mechanics_choice.sql");
pub const MIGRATION_8: &str = include_str!("../sql/m08_standalone_builder_chats.sql");
pub const MIGRATION_9: &str = include_str!("../sql/m09_campaign_state_continuity.sql");
pub const MIGRATION_10: &str = include_str!("../sql/m10_unbound_draft_lifecycle.sql");
pub const MIGRATION_11: &str = include_str!("../sql/m11_private_provider_records.sql");
pub const MIGRATION_12: &str = include_str!("../sql/m12_session_reasoning_preferences.sql");
/// The literal schema the expected trigger identity is built from.
pub const TRIGGER_FIXTURE: &str = include_str!("../sql/trigger_fixture.sql");

/// The predecessor text followed by the identity delta.
pub fn migration_5() -> String {
    format!("{PREDECESSOR_MIGRATION_5}{CAMPAIGN_IDENTITY_DELTA}")
}
