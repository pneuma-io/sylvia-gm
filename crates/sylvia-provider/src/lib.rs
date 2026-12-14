//! Model providers: the connections Sylvia sends model requests through, and their settings.
//!
//! Stream event types, the scripted transport used by tests, four API protocols, two supervised
//! account runtimes, model settings and credential storage. See `docs/rust-port/README.md`.
//!
//! - [`types`] holds the messages, tool calls, stream chunks and replies providers exchange.
//! - [`provider`] holds the `Provider` contract and `FakeProvider`.
//! - [`error`] holds the provider error kinds.
//! - [`reply`] holds the owner's player-facing sentence for each provider error.
//! - [`retry`] holds the retry settings and `Retry-After` reading.
//! - [`tool_delta`] joins streamed tool-call pieces into whole calls.
//! - [`chat`] holds the Chat Completions transport without HTTP.
//! - [`http`] holds the HTTP seam and the scripted transport for tests.
//! - [`sse`] holds the OpenAI SDK's server-sent-event reading.
//! - [`chat_models`] holds the Chat Completions SDK's declared fields, and [`json_value`] the typed
//!   reads of provider JSON (text, flags, values, lists, usage counts) and the [`json_value::Malformed`]
//!   fault.
//! - [`openai_compat`] holds `OpenAICompatProvider` over the HTTP seam.
//! - [`hooks`] holds the request and response hooks and their manager.
//! - [`request_url`] reads the URLs requests go to, and [`endpoints`] holds every URL check
//!   (sign-in links, endpoint facts, loopback presets, saved base URLs, OpenCode, audit).
//! - [`catalog`] holds the model catalog and output limits.
//! - [`reasoning`] and [`speed`] hold the reasoning-effort and speed settings.
//! - [`admin_audit`] holds Admin Full Audit.
//! - [`context_mode`] holds the parts of the GM context ledger that providers read.
//! - [`context_fit`] trims a request to the model's context, and [`token_estimate`] estimates
//!   token counts.
//! - [`request_metadata`] holds the metadata sent with requests.
//! - [`registry`] holds `ProviderRegistry`.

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
mod sdk_models;
pub mod speed;
pub mod sse;
pub mod timestamp;
pub mod tls;
pub mod token_estimate;
pub mod tool_delta;
pub mod types;

pub use error::{ErrorCategory, ErrorKind, ProviderError, ProviderResult};
pub use provider::{BoxFuture, ChunkStream, FakeProvider, Provider, ProviderRequest};
pub use reply::{provider_error_reply, ProviderErrorReply};
pub use types::{
    CacheUsage, ModelInfo, ProviderConfig, ProviderResponse, ProviderStreamChunk, RetryConfig, SpeedOption,
    TimeoutConfig, TokenUsage, ToolCall,
};
