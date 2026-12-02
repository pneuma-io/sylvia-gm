//! Session commands: `interfaces/commands/sessions.py`, on lane 4's `CampaignSessionLoop`, one
//! file per feature:
//!
//! - [`reads`]: resuming a session, its context and history pages, the narration attempt status;
//! - [`model_settings`]: the reasoning, speed and model switches and the `/model` command;
//! - [`run_control`]: submitting input, starting the DM, steering, stopping and retrying a turn,
//!   and the narration stream commands.
//!
//! What more than one of them needs is in [`common`].

pub mod common;
pub mod model_settings;
pub mod reads;
pub mod run_control;
