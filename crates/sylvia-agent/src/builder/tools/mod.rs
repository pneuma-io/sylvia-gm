//! The tools the Builder runner is built on: tool specs and their model-facing JSON, toolsets,
//! the registry, and the Builder's workspace tools.

pub mod glob;
pub mod handlers;
pub mod pattern;
pub mod registry;
pub mod research;
pub mod spec;
pub mod web_search;

pub use registry::ToolRegistry;
pub use spec::{tool_spec_to_openai, ToolHandler, ToolParameter, ToolSpec, ToolsetName};
