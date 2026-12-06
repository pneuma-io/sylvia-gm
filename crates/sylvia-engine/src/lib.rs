//! Lane 2 (game engine): the Rust home of `src/sylvia_gm/runtime`, `ruleset`, `spatial` and
//! `dice.py`.
//!
//! A mechanic takes an in-memory view of campaign state and returns proposed changes
//! (`MechanicOutcome` in Python). Nothing here touches SQLite or an async runtime. Rolls must
//! reproduce Python's seeded `random.Random` stream exactly; see `docs/rust-port/README.md`.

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
