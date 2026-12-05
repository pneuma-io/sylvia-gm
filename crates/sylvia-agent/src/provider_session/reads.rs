//! The application-owner reads the GM request assembly makes (`ProviderSessionAdapter._owner`).
//!
//! Python's adapter holds an `AuthorityOwner` and calls these methods on it, some directly and
//! some through `getattr`; every one exists on the real owner, so they are plain methods here.
//! Lane 3 implements this trait over the store in `sylvia-app`. The shapes are Python's: the
//! arguments it passes and the values it reads back.
//!
//! The items moved to [`crate::owner_port`] (#635); they are re-exported here under their old
//! path for the other crates until the final sweep (#636).

pub use crate::owner_port::{
    AttemptStarted, HeldWork, LoopRetryNarration, ManualRetryCall, NarrationAttemptStart, OpeningReads,
    RetryRefusal, TurnOwner,
};
