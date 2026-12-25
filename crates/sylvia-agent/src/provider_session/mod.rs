//! The provider-backed GM session.
//!
//! - [`tools`]: the tool list a provider is shown.
//! - [`context`]: the adapter's construction and the campaign context it projects.
//! - [`messages`]: the GM request's canonical messages.
//! - [`tagged`]: a message and its context-ledger tags.
//! - `question_replies`: which message each reply answers, and the calls of one that ended at the rules'
//!   question to the player.
//! - [`request`]: one provider round's request.
//! - [`texts`]: the GM request's fixed texts and the small messages built from them.
//! - [`control_texts`]: the turn's application-owned control messages.
//! - [`arguments`]: a mechanic call's derived, normalized and missing arguments.
//! - [`campaign_file`]: the Campaign File and response-block helpers the tool batch uses.
//! - [`narration_facts`]: the exact facts a GM narrates from after committed work.

pub mod arguments;
pub mod campaign_file;
pub mod character_files;
pub mod context;
pub mod control_texts;
pub mod ledger_route;
pub mod local_window;
pub mod messages;
pub mod narration_facts;
mod question_replies;
pub mod request;
pub mod tagged;
pub mod texts;
pub mod tools;
pub mod turn_provider;
