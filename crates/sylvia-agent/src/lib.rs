//! The GM and Builder agents: their session loop, provider turns, request assembly and tools.
//!
//! - [`session_loop`]: a campaign session's turns, Stop, Retry and live steering.
//! - [`provider_turn`]: one GM turn's provider rounds, tool calls and the mistakes in a row.
//! - [`provider_session`]: the GM request: canonical messages, the tool list a provider is shown,
//!   and the route to the context ledger.
//! - [`context_ledger`]: append-only request assembly, so each request extends the last.
//! - [`working_context`]: compaction and the working copy of a long conversation.
//! - [`stateless_mcp`], [`tool_loader`], [`tool_exposure`], [`argument_contracts`] and
//!   [`fixed_tool_projection`]: the Ruleset tools a model is shown, and how a call reaches them.
//! - [`builder`]: the Builder agent and its tools.
//! - [`character_chat`]: a character chat's provider call.
//! - [`owner_port`]: the application owner as a turn sees it.
//! - [`provider_resolver`]: a session's configured provider, resolved inside the owner.
//! - [`activity`], [`campaign_memory`], [`inference_identity`], [`native_continuation`] and
//!   [`request_data`]: small parts the turn reads.
//!
//! Long texts the model reads are data files beside the code, so a change to one is a reviewed
//! data change.

#![warn(unreachable_pub)]

pub mod activity;
pub mod argument_contracts;
pub mod builder;
pub mod campaign_memory;
pub mod character_chat;
pub mod context_ledger;
pub mod fixed_tool_projection;
pub mod inference_identity;
mod json_map;
pub mod native_continuation;
pub mod owner_port;
pub mod provider_resolver;
pub mod provider_session;
pub mod provider_turn;
mod refusals;
pub mod request_data;
pub mod session_loop;
pub mod stateless_mcp;
mod tool_args;
pub mod tool_exposure;
pub mod tool_loader;
mod tool_reply;
pub mod working_context;
