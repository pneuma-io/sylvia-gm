//! The counts a decided run takes (`spending.rs`), kept on its context between its
//! preconditions and its effects, and its cost as the player is told it. A leaf: it names
//! nothing else in the executor.

/// One count to take: the holder entity, the field path (with the key), the count it holds
/// (an absent field as it reads), how much, and what a refill first converts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Charge {
    pub entity: String,
    pub field: String,
    pub have: i64,
    pub amount: i64,
    pub refill: Option<Refilled>,
}

/// A refill made to pay a charge: `spend` taken from `field` (which holds `have`), `gives`
/// added to the charge's count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refilled {
    pub field: String,
    pub have: i64,
    pub spend: i64,
    pub gives: i64,
}

/// One payable alternative, as the player is told it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Price {
    pub resource: String,
    pub label: String,
    pub amount: i64,
    /// The key's value for a keyed resource (the charm, the slot).
    pub key: Option<String>,
}

/// One entry of a tool's cost: a payment, or alternatives of which the first payable pays.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Cost {
    pub alternatives: Vec<Price>,
    /// What paying it now takes: the alternative that pays, after the refill it needs. Empty in every
    /// entry when the cost as a whole can't be paid, and for a per-turn count while turns aren't running.
    pub takes: Vec<Price>,
}
