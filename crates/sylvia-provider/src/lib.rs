//! Lane 4 (providers): the Rust home of `src/sylvia_gm/provider` and `config`.
//!
//! Stream event types, the scripted transport used by tests, four API protocols, two supervised
//! account runtimes, model settings and credential storage. See `docs/rust-port/README.md`.
//!
//! - [`types`] holds `provider/_base.py` data types.
//! - [`provider`] holds the `Provider` contract and `FakeProvider`.
//! - [`error`] holds `provider/_exceptions.py`.
//! - [`reply`] holds the owner's player-facing sentence for each provider error.
//! - [`sign_in`] holds the words for a connection that needs a sign-in or a new key.
//! - [`retry`] holds `provider/_retry.py` and `provider/_retry_after.py`.
//! - [`tool_delta`] holds `provider/_tool_delta.py`.
//! - `tool_history` puts right the tool calls of a request whose saved conversation is damaged.
//! - [`chat`] holds the Chat Completions transport (`provider/_openai_compat.py` without HTTP).
//! - [`http`] holds the HTTP seam and the scripted transport for tests.
//! - [`sse`] holds the OpenAI SDK's server-sent-event reading.
//! - [`chat_models`] holds the Chat Completions SDK's declared fields, and [`json_value`] the typed
//!   reads of provider JSON (text, flags, values, lists, usage counts) and the [`json_value::Malformed`]
//!   fault.
//! - [`openai_compat`] holds `OpenAICompatProvider` over the HTTP seam.
//! - [`hooks`] holds `provider/_hooks.py`'s context and manager.
//! - [`request_url`] reads the URLs requests go to, and [`endpoints`] holds every URL check
//!   (sign-in links, endpoint facts, loopback presets, saved base URLs, OpenCode, audit).
//! - [`catalog`] holds `provider/_models.py` and `provider/_output_policy.py`.
//! - [`reasoning`] and [`speed`] hold `provider/_reasoning.py` and `provider/_speed.py`.
//! - [`admin_audit`] holds `provider/_admin_audit.py` (Admin Full Audit).
//! - [`context_mode`] holds the parts of the GM context ledger that providers read.
//! - [`context_fit`] holds `provider/_context_fit.py`, and [`token_estimate`] `provider/_token_estimate.py`.
//! - [`request_metadata`] holds `provider/_request_metadata.py`.
//! - [`registry`] holds `provider/_registry.py`'s `ProviderRegistry`.

#![warn(unreachable_pub)]

pub mod admin_audit;
pub mod anthropic;
pub mod catalog;
pub mod chat;
pub mod chat_models;
pub mod chatgpt;
pub mod claude;
pub mod config;
pub mod context_capacity;
pub mod context_fit;
pub mod context_mode;
pub mod download;
pub mod endpoints;
pub mod error;
pub mod factory;
pub mod gemini;
pub(crate) mod generator;
pub mod hooks;
pub mod http;
pub mod httpx_text;
pub mod json_value;
pub mod lifecycle;
pub mod log;
pub mod model_facts;
pub mod net;
pub mod ollama_native;
pub mod openai_compat;
pub mod provider;
pub mod proxy;
pub mod public_web;
pub mod reasoning;
pub mod registry;
pub mod request_metadata;
/// The shared URL reading of `sylvia_base::weburl`, under the name `sylvia-agent` imports
/// (`pyurl::UrlError`) until the clean-up's final sweep renames it there.
pub use sylvia_base::weburl as pyurl;
pub mod reply;
pub mod request_url;
pub mod responses;
pub mod retry;
pub mod routes;
pub mod runtime_process;
pub mod runtime_text;
mod sdk_models;
pub mod sign_in;
pub mod small_window;
pub mod speed;
pub mod sse;
pub mod timestamp;
pub mod tls;
pub mod token_estimate;
pub mod tool_delta;
pub(crate) mod tool_history;
pub mod types;

pub use error::{ErrorCategory, ErrorKind, ProviderError, ProviderResult};
pub use provider::{BoxFuture, ChunkStream, FakeProvider, Provider, ProviderRequest};
pub use reply::{provider_error_reply, ProviderErrorReply};
pub use types::{
    CacheUsage, ModelInfo, ProviderConfig, ProviderResponse, ProviderStreamChunk, RetryConfig, SpeedOption,
    TimeoutConfig, TokenUsage, ToolCall,
};
