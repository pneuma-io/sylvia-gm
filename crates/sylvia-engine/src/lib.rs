//! The game engine: Rulesets, their expression language and effects, dice and the spatial
//! engine.
//!
//! A mechanic takes an in-memory view of campaign state and returns proposed changes. Nothing here
//! touches SQLite or an async runtime. Seeded rolls repeat exactly (`dice_stream`).

#![warn(unreachable_pub)]

pub mod dice;
pub mod dice_expr;
pub mod dice_stream;
pub mod error;
pub mod exec;
pub mod expr;
pub mod float_math;
pub mod json_sum;
pub mod ruleset;
pub mod spatial;

pub use dice::Dice;
pub use dice_stream::DiceStream;
pub use error::{EngineError, EngineResult, ErrorKind};
