//! Campaign commands: `interfaces/commands/campaigns.py`, one file per feature.
//!
//! - [`library`]: the campaign rail, rename, archive, trash, restore and purge, exports,
//!   recovery imports and the reusable library entries;
//! - [`guided`]: guided campaign creation (the Draft, its steps and subflows);
//! - [`construction`]: confirming a new campaign and its construction;
//! - [`ready`]: ready campaigns, sequels and rules updates;
//! - [`opening`]: opening and reading a campaign.
//!
//! What more than one of them needs is in `common`, and the parameter checks every command file
//! shares are in [`crate::commands::params`].

mod common;
pub mod construction;
pub mod guided;
pub mod library;
pub mod opening;
pub mod ready;

pub(crate) use common::model_guidance_value;

#[cfg(test)]
mod tests;
