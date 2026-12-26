//! Formats and content: identities, package locks, closure hashes, archive admission and
//! content schemas, plus the file-based formats in `state`, `campaign` and `planning`.
//!
//! This crate does no I/O beyond reading bytes it is handed, opens no database and starts no
//! async runtime, so the owner, the Builder, content tools and SylviaBench can all call it.
//!
//! Hashed or stored JSON goes through `sylvia_base::json`. See `docs/rust-port/README.md`.
//!
//! - [`authority`]: identities, roles, package locks and campaign records.
//! - [`package_library`]: canonical bytes, closure and content hashes, package files, portable
//!   paths and the strict JSON readers.
//! - [`content`]: content definitions and `validate_content_shape` (JSON Schema Draft 2020-12).
//! - [`error`]: the errors the domain raises, and `RulesetDiagnostic`.
//! - [`model_capability`]: capability tiers and model guidance.
//! - [`session`]: Builder and DM session, handoff and plan records.
//! - [`starting_state`], [`inventory`]: package-declared starting state and the shared holding schema.
//! - [`state_ownership`]: state namespace ownership under a lock.
//! - [`package_archive`]: package archive admission and the ZIP directory bounds, with the
//!   `zipfile` read path; [`panel_layout`]: a Ruleset's starting panel arrangement;
//!   [`effects_file`]: a Ruleset's effect looks and packaged sounds.
//! - [`schema_admission`]: the admitted JSON-schema subset.
//! - [`player_actions`]: the owner marker checks the stored-authority verifier uses.
//! - [`value_ops`]: comparing and probing JSON values in parsers of untrusted records.
//! - [`yaml_bounds`]: the composed-YAML size check the bounded loaders run before construction.
//! - [`campaign_plan`]: the structured Campaign Plan validator.
//! - [`campaign_ending`], [`no_ruleset_plan`]: Campaign Plan endings and No Ruleset worlds.
//! - [`interview_contribution`]: artifact-owned Campaign Interview questions.
//! - [`campaign_sequel`]: appended adventures; [`mechanics_choices`], [`provider_records`],
//!   [`ruleset_tests`]: saved choice records, private provider records and Ruleset test scenarios.

#![warn(unreachable_pub)]

pub mod authority;
pub mod campaign_ending;
pub mod campaign_plan;
pub mod campaign_sequel;
pub mod character_corrections;
pub mod content;
pub mod corrections;
pub mod effects_file;
pub mod error;
pub mod interview_contribution;
pub mod inventory;
pub mod json_read;
pub mod mechanics_choices;
pub mod model_capability;
pub mod no_ruleset_plan;
pub mod no_ruleset_world;
pub mod package_archive;
pub mod package_library;
pub mod panel_layout;
pub mod player_actions;
pub mod player_changes;
pub mod provider_records;
pub mod ruleset_tests;
pub mod schema_admission;
pub mod session;
pub mod starting_state;
pub mod state_ownership;
pub mod value_ops;
pub mod yaml_bounds;

pub use error::{DomainError, DomainResult};
