//! The provider-backed GM session.
//!
//! - [`tools`]: the tool list a provider is shown.
//! - [`context`]: the adapter's construction and the campaign context it projects.
//! - [`messages`]: the GM request's canonical messages.
//! - [`tagged`]: a message and its context-ledger tags.
//! - [`request`]: one provider round's request.
//! - `earlier_replies`: the saved replies and the context that request's earlier exchanges need.
//! - [`texts`]: the GM request's fixed texts and the small messages built from them.
//! - [`control_texts`]: the turn's application-owned control messages.
//! - [`arguments`]: a mechanic call's derived, normalized and missing arguments.
//! - [`campaign_file`]: the Campaign File and response-block helpers the tool batch uses.
//! - [`narration_facts`]: the exact facts a GM narrates from after committed work.
//! - [`opening_size`]: a campaign's first request, measured without sending it.

pub mod arguments;
pub mod campaign_file;
pub mod character_files;
pub mod context;
pub mod control_texts;
mod earlier_replies;
pub mod ledger_route;
pub mod local_window;
pub mod messages;
pub mod narration_facts;
pub mod opening_size;
pub mod request;
mod saved_records;
pub mod tagged;
pub mod texts;
pub mod tools;
pub mod turn_provider;
