//! The Sylvia GM owner process.
//!
//! The desktop shell starts one owner, sends a launch envelope on stdin, checks the HMAC reply
//! and then exchanges one JSON object per line: requests carry `id`, `method` and `params`,
//! replies carry the same `id`. Replies may come back out of order. [`method`] lists the
//! methods, [`run`](mod@run) answers the run loop's own and [`dispatch`](mod@dispatch) routes
//! the rest to [`commands`].

#![warn(unreachable_pub)]

pub mod background_priority;
pub mod builder_owner;
pub mod chat_start;
pub mod claude_settings_cli;
pub mod commands;
pub mod creation_catalog;
pub mod damaged_campaigns;
pub mod desktop_update;
pub mod diagnostics;
pub mod dictation;
pub mod dispatch;
pub mod dispatch_types;
pub mod display_reads;
pub mod leases;
pub mod method;
pub mod owner_reads;
pub mod preflight;
pub mod preinstall;
pub mod problem_report;
pub mod protocol;
mod provider_adapter;
pub mod providers;
pub mod ruleset_test_worker;
pub mod run;
pub mod sentences;
pub mod services;
pub mod session_reasoning;
pub mod startup_refusal;
pub mod turn_owner;
pub mod util;
pub mod webui;

pub use run::run;
pub use sylvia_commands::owner_json;
