//! The shipped characters name the character schema they were made for by its hash, and a campaign
//! refuses a character file that names another. A campaign runs on the ruleset its Plan is bound to,
//! so its characters move when the Plans do: `rebind` makes the ready campaigns' characters and the
//! Plans' own (`setting-files/characters/`) name SRD Lite's current schema, and moves the hash the
//! ready campaigns record of each character. Nothing else in a file changes. Moved any earlier, by
//! hand or by `record`, they stop every ready campaign from starting.

use super::{pin, PRIMARY_RECORD};
use crate::util::{error, posix, read, read_json, sha256, write, Result};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use sylvia_domain::package_library::canonical_json_bytes;

/// Every character file in `value`: the value itself, or the ready campaigns' party members' files.
fn characters(value: &Value) -> Vec<&Value> {
    match value["campaigns"].as_array() {
        Some(campaigns) => campaigns
            .iter()
            .filter_map(|campaign| campaign["party"].as_array())
            .flatten()
            .map(|member| &member["character"])
            .filter(|character| character.is_object())
            .collect(),
        None => vec![value],
    }
}

fn digest(character: &Value) -> String {
    sha256(&canonical_json_bytes(character))
}

/// `text`, a character file or the ready campaigns, with the characters of schema `id` naming
/// `hash`; `None` when they all do.
fn follow(text: &str, id: &str, hash: &str) -> Result<Option<String>> {
    let parse = |text: &str| serde_json::from_str::<Value>(text).map_err(|e| error(e.to_string()));
    let before = parse(text)?;
    let schemas: BTreeMap<String, String> = characters(&before)
        .into_iter()
        .map(|character| &character["schema"])
        .filter(|schema| schema["id"] == id && schema["content_sha256"] != hash)
        .filter_map(|schema| Some((schema["content_sha256"].as_str()?.to_owned(), hash.to_owned())))
        .collect();
    if schemas.is_empty() {
        return Ok(None);
    }
    let (moved, _) = pin::substitute(text, &schemas);
    let after = parse(&moved)?;
    let digests: BTreeMap<String, String> = characters(&before)
        .into_iter()
        .zip(characters(&after))
        .filter(|(before, after)| before != after)
        .map(|(before, after)| (digest(before), digest(after)))
        .collect();
    Ok(Some(pin::substitute(&moved, &digests).0))
}

/// The files that hold shipped characters: the ready campaigns, and each Plan's own.
fn files(root: &Path) -> Result<Vec<PathBuf>> {
    let mut found = vec![root.join(pin::READY)];
    let plans = root.join("campaign-plans");
    for plan in std::fs::read_dir(&plans).map_err(|e| error(format!("{}: {e}", plans.display())))? {
        let folder = plan
            .map_err(|e| error(format!("{}: {e}", plans.display())))?
            .path()
            .join("setting-files/characters");
        for file in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            if file.path().extension().is_some_and(|extension| extension == "json") {
                found.push(file.path());
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Makes the shipped characters name the record's schema hash. With `check`, nothing is written.
/// The files that changed, or would.
pub(super) fn follow_record(root: &Path, check: bool) -> Result<Vec<String>> {
    let record = read_json(&root.join(PRIMARY_RECORD))?;
    let declaration = &record["participant_artifacts"][0];
    let (Some(id), Some(hash)) = (declaration["schema_id"].as_str(), declaration["schema_sha256"].as_str())
    else {
        return Err(error("SRD Lite's record names no character schema"));
    };
    let mut changed = Vec::new();
    for path in files(root)? {
        let name = posix(path.strip_prefix(root).unwrap_or(&path));
        let text = String::from_utf8(read(&path)?).map_err(|_| error(format!("{name} is not UTF-8")))?;
        let moved = follow(&text, id, hash).map_err(|e| error(format!("{name}: {e}")))?;
        if let Some(moved) = moved {
            if !check {
                write(&path, moved)?;
            }
            changed.push(name);
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::srd_lite::plans::member;
    use serde_json::json;

    fn character(id: &str, schema: &str, hash: &str) -> Value {
        json!({"id": id, "schema": {"id": schema, "content_sha256": hash}, "participant": {"name": id}})
    }

    fn ready(characters: &[&Value]) -> String {
        let party = |characters: &[&Value]| -> Vec<Value> {
            characters.iter().map(|one| json!({"character": one, "content_sha256": digest(one)})).collect()
        };
        // The first character is in two campaigns, beside one the Plan itself requires.
        let campaigns = json!({"campaigns": [
            {"party": party(characters)},
            {"party": [party(&characters[..1])[0], {"required_character_id": "tavin"}]},
        ]});
        serde_json::to_string_pretty(&campaigns).unwrap()
    }

    /// The hash moves in every character of the ruleset, with the hash recorded of each, and in
    /// nothing else.
    #[test]
    fn characters_follow_their_schema_and_nothing_else_moves() {
        let (old, new) = ("a".repeat(64), "b".repeat(64));
        let (ours, other) = (character("one", "ours", &old), character("two", "another", &old[..63]));
        let (moved, current) = (character("one", "ours", &new), character("three", "ours", &new));
        let after = follow(&ready(&[&ours, &other, &current]), "ours", &new).unwrap();
        assert_eq!(after.as_deref(), Some(ready(&[&moved, &other, &current]).as_str()));
        assert_eq!(follow(&after.unwrap(), "ours", &new).unwrap(), None);

        // A character file on its own.
        let after = follow(&ours.to_string(), "ours", &new).unwrap();
        assert_eq!(after, Some(moved.to_string()));
        assert_eq!(follow(&other.to_string(), "ours", &new).unwrap(), None);
    }

    /// Every shipped character names the character schema of the ruleset its campaign is bound to,
    /// which may be older than the ruleset beside it until the Plans are rebound.
    #[test]
    fn the_shipped_characters_fit_the_ruleset_their_campaign_is_bound_to() {
        let root = crate::util::root();
        let schema = |plan: &str| -> Value {
            let snapshot = root.join("campaign-plans").join(plan).join("setting.sylvia-gm-package");
            let manifest = member(&read(&snapshot).unwrap(), "manifest.json").unwrap();
            let manifest: Value = serde_json::from_slice(&manifest).unwrap();
            let packages = manifest["packages"].as_array().unwrap();
            let ruleset = packages.iter().find(|package| package["content_kind"] == "ruleset").unwrap();
            let declared = &ruleset["participant_artifacts"][0];
            json!({"id": declared["schema_id"], "content_sha256": declared["schema_sha256"]})
        };
        let mut wrong = Vec::new();
        let mut checked = 0;
        for path in files(&root).unwrap() {
            let file = read_json(&path).unwrap();
            let held: Vec<(String, Value)> = match file["campaigns"].as_array() {
                Some(campaigns) => campaigns
                    .iter()
                    .map(|campaign| {
                        (campaign["id"].as_str().unwrap().to_owned(), json!({"campaigns": [campaign]}))
                    })
                    .collect(),
                None => {
                    let plan = path.strip_prefix(root.join("campaign-plans")).unwrap().iter().next().unwrap();
                    vec![(plan.to_string_lossy().into_owned(), file)]
                }
            };
            for (plan, held) in held {
                for character in characters(&held) {
                    checked += 1;
                    if character["schema"] != schema(&plan) {
                        wrong.push(format!("{plan}: {}", character["id"]));
                    }
                }
            }
        }
        assert!(checked > 9, "the shipped characters were found");
        assert_eq!(wrong, Vec::<String>::new());
    }
}
