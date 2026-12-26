//! What each version of a package changes for the player, in its author's words:
//! `ui/player-changes.json`, the newest version first.
//!
//! The file's shape and limits are the content definition a Ruleset source is held to
//! (`player_changes` in `content/definitions/ruleset_source.json`). The newest version carries the
//! earlier versions' lines, because a campaign may skip versions.

use crate::content::catalog::definition;
use crate::content::schema::{TypeChecker, Validator};
use crate::content::shape_diagnostics;
use crate::error::RulesetDiagnostic;
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;
use sylvia_base::Json;

pub const PLAYER_CHANGES_PATH: &str = "ui/player-changes.json";
/// More than every allowed version, line and character take, escaped.
pub const PLAYER_CHANGES_BYTE_LIMIT: usize = 256 * 1024;

/// One version's lines for the player.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VersionChanges {
    pub version: String,
    pub lines: Vec<String>,
}

fn validator() -> &'static Validator<'static> {
    static ROOT: OnceLock<Json> = OnceLock::new();
    static VALIDATOR: OnceLock<Validator<'static>> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let root = ROOT.get_or_init(|| {
            let source = definition("ruleset_source").expect("the Ruleset source definition");
            serde_json::json!({"$ref": "#/$defs/player_changes", "$defs": source.schema["$defs"]})
        });
        Validator::new(root, TypeChecker::Content)
            .unwrap_or_else(|error| panic!("the player_changes definition does not compile: {error}"))
    })
}

fn fault(path: String, message: &str) -> RulesetDiagnostic {
    RulesetDiagnostic {
        code: "player_changes_invalid".into(),
        phase: "content".into(),
        message: message.into(),
        file: Some(PLAYER_CHANGES_PATH.into()),
        path: Some(path),
        guidance: Some("Read player_changes in the ruleset_source content definition.".into()),
        ..Default::default()
    }
}

/// The versions `value` lists, for a package at `version`, or everything wrong with it: the
/// definition's shape and limits, each version once, and the package's own version first.
pub fn check_player_changes(
    value: &Json,
    version: &str,
) -> Result<Vec<VersionChanges>, Vec<RulesetDiagnostic>> {
    let shape = shape_diagnostics(validator(), "ruleset_source", value, Some(PLAYER_CHANGES_PATH));
    if !shape.is_empty() {
        return Err(shape);
    }
    let versions = Vec::<VersionChanges>::deserialize(value)
        .map_err(|_| vec![fault("$".into(), "Use a list of versions, each with its lines.")])?;
    let mut faults = Vec::new();
    for (index, entry) in versions.iter().enumerate() {
        let path = || format!("$[{index}].version");
        if versions[..index].iter().any(|earlier| earlier.version == entry.version) {
            faults.push(fault(path(), "Give each version one entry."));
        } else if index > 0 && entry.version == version {
            faults.push(fault(path(), "Put this version's own entry first: the list is newest first."));
        }
    }
    if faults.is_empty() {
        Ok(versions)
    } else {
        Err(faults)
    }
}

/// [`check_player_changes`] on a package file's bytes.
pub fn parse_player_changes(
    bytes: &[u8],
    version: &str,
) -> Result<Vec<VersionChanges>, Vec<RulesetDiagnostic>> {
    if bytes.len() > PLAYER_CHANGES_BYTE_LIMIT {
        return Err(vec![fault("$".into(), "The file is too large.")]);
    }
    let value: Json =
        serde_json::from_slice(bytes).map_err(|_| vec![fault("$".into(), "Write the file as JSON.")])?;
    check_player_changes(&value, version)
}

/// The part of a new version's list that a campaign hasn't had: from the top to the first version
/// it already has, which is the one it's on, `current`, or one that version's own list names.
/// Versions are any text an author likes, so nothing here compares them by order.
pub fn changes_since<'a>(
    incoming: &'a [VersionChanges],
    current: &str,
    known: &[VersionChanges],
) -> &'a [VersionChanges] {
    let had = |version: &str| version == current || known.iter().any(|entry| entry.version == version);
    let end = incoming.iter().position(|entry| had(&entry.version)).unwrap_or(incoming.len());
    &incoming[..end]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn list(versions: &[&str]) -> Vec<VersionChanges> {
        let entry = |version: &&str| VersionChanges {
            version: (*version).to_owned(),
            lines: vec![format!("What {version} changes.")],
        };
        versions.iter().map(entry).collect()
    }

    fn shown(incoming: &[&str], current: &str, known: &[&str]) -> Vec<String> {
        let (incoming, known) = (list(incoming), list(known));
        changes_since(&incoming, current, &known).iter().map(|entry| entry.version.clone()).collect()
    }

    #[test]
    fn a_campaign_sees_the_versions_it_has_not_had() {
        assert_eq!(shown(&["3", "2", "1"], "2", &["2", "1"]), ["3"]);
        assert_eq!(shown(&["3", "2", "1"], "1", &["1"]), ["3", "2"], "a skipped version is shown too");
        assert_eq!(shown(&["3", "2"], "1", &[]), ["3", "2"], "its own version has no entry anywhere");
        assert_eq!(shown(&["4", "2"], "3", &["2"]), ["4"], "version 3 had nothing to say");
        assert_eq!(shown(&["2"], "3", &["3", "2"]), Vec::<String>::new(), "back to an earlier version");
        assert_eq!(shown(&["summer", "spring"], "spring", &[]), ["summer"], "versions are any text");
    }

    #[test]
    fn the_list_is_held_to_its_limits() {
        let lines = |count: usize, length: usize| vec!["x".repeat(length); count];
        let paths = |value: Json| -> Vec<String> {
            let faults = check_player_changes(&value, "2").expect_err("refused");
            faults.into_iter().map(|fault| fault.path.unwrap()).collect()
        };
        let fits: Vec<Json> =
            (0..20).map(|index| json!({"version": format!("v{index}"), "lines": lines(5, 200)})).collect();
        assert_eq!(check_player_changes(&Json::from(fits.clone()), "2").unwrap().len(), 20);
        let bytes = serde_json::to_vec(&fits).unwrap();
        assert!(parse_player_changes(&bytes, "2").is_ok());

        let mut many = fits;
        many.push(json!({"version": "one more", "lines": ["x"]}));
        assert_eq!(paths(Json::from(many)), ["$"]);
        assert_eq!(paths(json!([{"version": "2", "lines": lines(6, 1)}])), ["$[0].lines"]);
        assert_eq!(paths(json!([{"version": "2", "lines": []}])), ["$[0].lines"]);
        assert_eq!(paths(json!([{"version": "2", "lines": lines(1, 201)}])), ["$[0].lines[0]"]);
        assert_eq!(paths(json!([{"version": "2", "lines": ["fine", "two\nlines"]}])), ["$[0].lines[1]"]);
        assert_eq!(paths(json!([{"version": "2", "lines": ["ends in one\n"]}])), ["$[0].lines[0]"]);
        assert_eq!(paths(json!([{"version": "2", "lines": ["  "]}])), ["$[0].lines[0]"]);
        assert_eq!(paths(json!([{"version": "", "lines": ["x"]}])), ["$[0].version"]);
        assert_eq!(paths(json!({"2": ["x"]})), ["$"]);
        let twice = json!([{"version": "2", "lines": ["x"]}, {"version": "2", "lines": ["y"]}]);
        assert_eq!(paths(twice), ["$[1].version"]);
        let late = json!([{"version": "1", "lines": ["x"]}, {"version": "2", "lines": ["y"]}]);
        assert_eq!(paths(late), ["$[1].version"]);
        assert!(parse_player_changes(b"{", "2").is_err());
    }
}
