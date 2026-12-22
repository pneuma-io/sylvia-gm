//! The content 0.4.1 shipped, for sylvia-app's parity tests.
//!
//! 0.4.1's vectors were recorded on 0.4.1's shipped content, and the live tree moves on with each
//! package bump. The parity tests read the frozen copy in `tests/fixtures/shipped-0.4.1` (see its
//! README), so a later change to the shipped content leaves them alone. Re-recording a vector that
//! covers what ships now is described in `docs/rust-port/comparison-tool.md`.

#![allow(dead_code, reason = "each test binary uses only part of this shared module")]

use std::path::PathBuf;

/// The frozen copy, under the repository root.
pub const SHIPPED_0_4_1: &str = "tests/fixtures/shipped-0.4.1";

/// The repository root.
pub fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// Where a repository path's bytes come from: content 0.4.1 shipped is read from the frozen copy;
/// everything else from the checkout.
pub fn recorded(path: impl AsRef<str>) -> PathBuf {
    const SHIPPED: [&str; 6] = [
        "rulesets/srd-lite/",
        "rulesets/riichi-mahjong/riichi-mahjong-0.1.1.sylvia-gm-package",
        "rulesets/riichi-mahjong/ruleset-source.yaml",
        "campaign-plans/",
        "campaign-settings/severed-lands/",
        "app-data/campaign/",
    ];
    let path = path.as_ref();
    if SHIPPED.iter().any(|prefix| path.starts_with(prefix)) {
        repository().join(SHIPPED_0_4_1).join(path)
    } else {
        repository().join(path)
    }
}
