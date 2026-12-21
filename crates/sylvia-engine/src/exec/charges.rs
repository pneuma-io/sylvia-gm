//! The counts a decided run takes (`spending.rs`), kept on its context between its
//! preconditions and its effects. A leaf: it names nothing else in the executor.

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
