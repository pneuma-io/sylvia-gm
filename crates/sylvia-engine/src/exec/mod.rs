//! Running a Ruleset's tools: the tool executor, the effect handlers, templates, the
//! execution context and tool result, and the in-memory state bridge. A mechanic reads an
//! in-memory view of state and returns proposed changes; nothing here touches storage.

pub mod aoe;
pub mod bridge;
pub mod charges;
pub mod context;
pub mod effect_events;
pub mod effects;
pub mod error;
pub mod failed_values;
pub mod feature_use;
pub mod features_held;
pub mod handlers;
pub mod moments;
pub mod procedures;
pub mod shape;
pub mod shot_effects;
mod snapshots;
pub mod spatial_bridge;
pub mod spending;
pub mod template;
pub mod time;
pub mod tool;

pub use bridge::{MemoryStateBridge, StateBridge};
pub use context::{Combat, ExecutionContext};
pub use error::ExecError;
pub use failed_values::FailedValue;
pub use tool::{execute_tool, ExecTool, ToolHost, ToolResult};
