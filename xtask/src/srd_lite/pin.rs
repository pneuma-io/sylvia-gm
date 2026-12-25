//! Re-pin what quotes the bundled Plans' identities after `plans` rebinds them.
//!
//! - `app-data/campaign/ready-campaigns.json`: each prepared campaign's `plan_content_sha256`
//!   and `bindings` follow its Plan, and the rules line names the bundled SRD Lite version.
//! - The Builder's worked examples are byte copies of two Plans
//!   (`references/combat-plan.json` of `last-cart-through`, `references/multi-act-plan.json` of
//!   `the-map-of-tomorrow`), and `sylvia-agent` compiles their text in
//!   (`builder_texts.json`); both follow the Plans.
//!
//! Nothing else is edited. Test vectors and fixtures that quote these identities record saved
//! data or frozen outcomes (a 0.4.1 campaign, 0.4.1's answer for the shipped package), so a
//! changed identity there is a changed outcome for its test to re-record, not a pin to swap.
//! Comparison recordings are re-recorded under docs/rust-port/comparison-tool.md.
//!
//! On an unchanged checkout nothing is rebound, so nothing changes.

use super::plans::Rebound;
use crate::fail;
use crate::util::{error, read, read_json, write, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use sylvia_base::json::{dumps, Dump};

pub(super) const READY: &str = "app-data/campaign/ready-campaigns.json";
const BUILDER_TEXTS: &str = "crates/sylvia-agent/src/builder/builder_texts.json";
const REFERENCES: [(&str, &str); 2] = [
    ("last-cart-through", "app-data/skills/build_campaign_plan/references/combat-plan.json"),
    ("the-map-of-tomorrow", "app-data/skills/build_campaign_plan/references/multi-act-plan.json"),
];

/// Every old identity with the one that replaces it, checked to map one way only.
pub(super) fn identity_pairs(rebound: &[Rebound]) -> Result<BTreeMap<String, String>> {
    let mut pairs: BTreeMap<String, String> = BTreeMap::new();
    let mut add = |old: &Value, new: &Value| -> Result<()> {
        let (Some(old), Some(new)) = (old.as_str(), new.as_str()) else { return Ok(()) };
        if old == new {
            return Ok(());
        }
        match pairs.get(old) {
            Some(existing) if existing != new => fail!("{old} would map to both {existing} and {new}"),
            _ => {
                pairs.insert(old.to_owned(), new.to_owned());
            }
        }
        Ok(())
    };
    for plan in rebound {
        let (before, after) = (&plan.before_bindings, &plan.after_bindings);
        add(&before["ruleset"]["content_sha256"], &after["ruleset"]["content_sha256"])?;
        add(&before["campaign_setting"]["content_sha256"], &after["campaign_setting"]["content_sha256"])?;
        add(&before["package_closure_sha256"], &after["package_closure_sha256"])?;
        add(&Value::from(plan.before_plan_sha256.clone()), &Value::from(plan.after_plan_sha256.clone()))?;
    }
    Ok(pairs)
}

/// `text` with every key of `pairs` replaced, and how many replacements were made.
pub(super) fn substitute(text: &str, pairs: &BTreeMap<String, String>) -> (String, usize) {
    let mut out = text.to_owned();
    let mut count = 0;
    for (old, new) in pairs {
        let found = out.matches(old.as_str()).count();
        if found > 0 {
            out = out.replace(old.as_str(), new);
            count += found;
        }
    }
    (out, count)
}

/// Re-pin the ready campaigns and the Builder references.
pub(super) fn pin(root: &Path, rebound: &[Rebound], srd_version: &str) -> Result<usize> {
    let pairs = identity_pairs(rebound)?;
    let mut changed = 0;
    changed += ready_campaigns(root, &pairs, srd_version)?;
    changed += builder_references(root)?;
    Ok(changed)
}

/// The ready campaigns follow their Plans' current identities and the bundled SRD Lite version.
fn ready_campaigns(root: &Path, pairs: &BTreeMap<String, String>, srd_version: &str) -> Result<usize> {
    let path = root.join(READY);
    let before = String::from_utf8(read(&path)?).map_err(|_| error(format!("{READY} is not UTF-8")))?;
    let (mut text, _) = substitute(&before, pairs);
    let ready: Value = serde_json::from_str(&text).map_err(|e| error(format!("{READY}: {e}")))?;
    let mut old_versions: Vec<String> = Vec::new();
    for campaign in ready["campaigns"].as_array().into_iter().flatten() {
        if let Some(version) = campaign["bindings"]["ruleset"]["version"].as_str() {
            if version != srd_version && !old_versions.iter().any(|seen| seen == version) {
                old_versions.push(version.to_owned());
            }
        }
    }
    for old in &old_versions {
        text = text.replace(&format!("\"version\": \"{old}\""), &format!("\"version\": \"{srd_version}\""));
        text = text.replace(&format!("SRD Lite {old};"), &format!("SRD Lite {srd_version};"));
    }
    if text == before {
        return Ok(0);
    }
    write(&path, text.as_bytes())?;
    println!("re-pinned {READY}");
    Ok(1)
}

/// The Builder's worked examples are byte copies of their Plans, compiled into `sylvia-agent`.
fn builder_references(root: &Path) -> Result<usize> {
    let texts_path = root.join(BUILDER_TEXTS);
    let mut texts =
        String::from_utf8(read(&texts_path)?).map_err(|_| error("builder_texts.json is not UTF-8"))?;
    let mut changed = 0;
    for (plan, reference) in REFERENCES {
        let source = read(&root.join("campaign-plans").join(plan).join("plan.json"))?;
        let target = root.join(reference);
        let current = read(&target)?;
        if current == source {
            continue;
        }
        let encode = |bytes: &[u8]| -> Result<String> {
            let text =
                String::from_utf8(bytes.to_vec()).map_err(|_| error(format!("{reference} is not UTF-8")))?;
            Ok(dumps(&Value::String(text), Dump::DEFAULT))
        };
        let (old, new) = (encode(&current)?, encode(&source)?);
        if texts.matches(old.as_str()).count() != 1 {
            fail!("builder_texts.json does not hold {reference} exactly once");
        }
        texts = texts.replace(old.as_str(), &new);
        write(&target, &source)?;
        println!("copied {plan} to {reference}");
        changed += 1;
    }
    if changed > 0 {
        write(&texts_path, texts.as_bytes())?;
        println!("updated {BUILDER_TEXTS}");
    }
    Ok(changed)
}

/// Whether a Builder reference differs from the Plan it copies.
pub(super) fn references_stale(root: &Path) -> Result<bool> {
    for (plan, reference) in REFERENCES {
        if read(&root.join("campaign-plans").join(plan).join("plan.json"))? != read(&root.join(reference))? {
            return Ok(true);
        }
    }
    Ok(false)
}

/// The bundled SRD Lite version, from its record.
pub(super) fn srd_version(root: &Path) -> Result<String> {
    let record = read_json(&root.join("rulesets/srd-lite/package-record.json"))?;
    record["version"].as_str().map(str::to_owned).ok_or_else(|| error("package-record.json has no version"))
}
