//! The values that rules already published don't work out. Those packages can't be corrected, and a
//! campaign may stay on one, where its player can do nothing about such a gap but take a rules
//! update. So the card and the Game Master's result don't mention it; the action's private record
//! does. `shipped_rules_gaps.json` lists the values and the exact packages, by their contents' hash:
//! a corrected or edited package has another hash, and every gap in it is told.
//!
//! A gap is empty, which is what those rules do without it, but for one: whether a creature is hostile
//! to the one moving away from it. Empty means no, and a creature in the middle of the fight would
//! give up its Opportunity Attack. The list says what such a value stands as.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;
use sylvia_engine::expr::eval::StandsAs;

static SHIPPED: LazyLock<Shipped> = LazyLock::new(|| {
    serde_json::from_str(include_str!("shipped_rules_gaps.json")).expect("the shipped rules' gaps")
});

#[derive(Deserialize)]
struct Shipped {
    rules: Vec<ShippedPackage>,
    /// By rule, the values as the rule writes them.
    gaps: BTreeMap<String, BTreeSet<String>>,
    /// By rule, the listed gaps that aren't empty, and what they stand as.
    stand_as: StandsAs,
}

/// One published package.
#[derive(Deserialize)]
pub struct ShippedPackage {
    /// The Sylvia release it came with.
    pub release: String,
    pub id: String,
    pub version: String,
    pub content_sha256: String,
}

/// The published packages whose gaps are listed.
pub fn packages() -> &'static [ShippedPackage] {
    &SHIPPED.rules
}

/// The listed gaps, by rule.
pub fn gaps() -> &'static BTreeMap<String, BTreeSet<String>> {
    &SHIPPED.gaps
}

/// Whether `value` of `rule` is a listed gap.
pub fn is_listed(rule: &str, value: &str) -> bool {
    SHIPPED.gaps.get(rule).is_some_and(|values| values.contains(value))
}

/// The listed gaps that aren't empty, by rule, and what they stand as.
pub fn stand_as() -> &'static StandsAs {
    &SHIPPED.stand_as
}

/// Whether the package with this identity is one of the published ones.
pub(crate) fn is_shipped(id: &str, version: &str, content_sha256: &str) -> bool {
    SHIPPED.rules.iter().any(|package| {
        (package.id.as_str(), package.version.as_str(), package.content_sha256.as_str())
            == (id, version, content_sha256)
    })
}
