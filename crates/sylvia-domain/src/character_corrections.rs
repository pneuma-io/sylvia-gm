//! Values a Ruleset version corrects on the characters that came with the game:
//! `ui/character-corrections.json`, the versions that have any, the newest first.
//!
//! The file's shape and limits are the content definition a Ruleset source is held to
//! (`character_corrections` in `content/definitions/ruleset_source.json`). A rules update takes the
//! corrections of the versions a campaign hasn't had, which `player_changes` says.

use crate::content::catalog::definition;
use crate::content::schema::{TypeChecker, Validator};
use crate::content::shape_diagnostics;
use crate::error::RulesetDiagnostic;
use serde::{Deserialize, Serialize};
use serde_json::Number;
use std::collections::BTreeMap;
use std::sync::OnceLock;
use sylvia_base::Json;

pub const CHARACTER_CORRECTIONS_PATH: &str = "ui/character-corrections.json";
pub const CHARACTER_CORRECTIONS_BYTE_LIMIT: usize = 1024 * 1024;

/// Where a character keeps a value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// The participant's record.
    Sheet,
    /// Its entity in the campaign state.
    State,
}

/// One place a value is kept, and what it changes from and to, what is added to it, or that it stays.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PlacedValue {
    #[serde(rename = "in")]
    pub place: Place,
    /// A field's name, or a dotted path to one.
    pub field: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<Json>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub now: Option<Json>,
    /// A number to add to the one there, whatever play has made of it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub add: Option<Number>,
    /// The value belongs to an effect while `while` holds, so it stays as it is.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    /// Fields of the same record and what each must hold; null also stands for a missing field.
    #[serde(rename = "while", default, skip_serializing_if = "BTreeMap::is_empty")]
    pub only_while: BTreeMap<String, Json>,
}

/// One correction, for every character it names.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCorrection {
    /// Each a Plan's id, a slash and its character's id, or the id of one of the game's own starters.
    pub characters: Vec<String>,
    pub reason: String,
    /// Every place the value is kept, the sheet's or the state's own first. A character is corrected
    /// when each place it has is one of these, and left alone otherwise.
    pub values: Vec<PlacedValue>,
}

/// One version's corrections.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct VersionCorrections {
    pub version: String,
    pub corrections: Vec<CharacterCorrection>,
}

/// The names a dotted field leads through.
pub fn field_path(field: &str) -> Vec<String> {
    field.split('.').map(str::to_owned).collect()
}

fn validator() -> &'static Validator<'static> {
    static ROOT: OnceLock<Json> = OnceLock::new();
    static VALIDATOR: OnceLock<Validator<'static>> = OnceLock::new();
    VALIDATOR.get_or_init(|| {
        let root = ROOT.get_or_init(|| {
            let source = definition("ruleset_source").expect("the Ruleset source definition");
            serde_json::json!({"$ref": "#/$defs/character_corrections", "$defs": source.schema["$defs"]})
        });
        Validator::new(root, TypeChecker::Content)
            .unwrap_or_else(|error| panic!("the character_corrections definition does not compile: {error}"))
    })
}

fn fault(path: String, message: &str) -> RulesetDiagnostic {
    RulesetDiagnostic {
        code: "character_corrections_invalid".into(),
        phase: "content".into(),
        message: message.into(),
        file: Some(CHARACTER_CORRECTIONS_PATH.into()),
        path: Some(path),
        guidance: Some("Read corrections in the ruleset_source content definition.".into()),
        ..Default::default()
    }
}

/// The versions `value` lists, or everything wrong with it: the definition's shape and limits, each
/// version once, a first value that always applies, and values that either change or stay.
pub fn check_character_corrections(value: &Json) -> Result<Vec<VersionCorrections>, Vec<RulesetDiagnostic>> {
    let shape = shape_diagnostics(validator(), "ruleset_source", value, Some(CHARACTER_CORRECTIONS_PATH));
    if !shape.is_empty() {
        return Err(shape);
    }
    let versions = Vec::<VersionCorrections>::deserialize(value)
        .map_err(|_| vec![fault("$".into(), "Use a list of versions, each with its corrections.")])?;
    let mut faults = Vec::new();
    for (index, entry) in versions.iter().enumerate() {
        if versions[..index].iter().any(|earlier| earlier.version == entry.version) {
            faults.push(fault(format!("$[{index}].version"), "Give each version one entry."));
        }
        for (at, correction) in entry.corrections.iter().enumerate() {
            for (row, value) in correction.values.iter().enumerate() {
                let path = |key: &str| format!("$[{index}].corrections[{at}].values[{row}].{key}");
                let wrong = match (&value.was, &value.now, &value.add) {
                    (Some(was), Some(now), None) if !value.keep => {
                        (was == now).then_some(("now", "Give a value that differs from was."))
                    }
                    (None, None, Some(add)) if !value.keep => {
                        (add.as_f64() == Some(0.0)).then_some(("add", "Give a number other than 0."))
                    }
                    (None, None, None) if value.keep => value
                        .only_while
                        .is_empty()
                        .then_some(("while", "Say with while when the value belongs to something else.")),
                    _ => Some(("keep", "Give was and now, or add alone, or keep: true alone.")),
                };
                faults.extend(wrong.map(|(key, message)| fault(path(key), message)));
                let same = |other: &&PlacedValue| (other.place, &other.field) == (value.place, &value.field);
                let mut here = correction.values.iter().filter(same);
                if row == 0 && here.all(|value| value.keep || !value.only_while.is_empty()) {
                    let message = "Give the first place a value with was and now, or add, without while: it \
                                   decides whether the character is corrected at all.";
                    faults.push(fault(path(if value.keep { "keep" } else { "while" }), message));
                }
            }
        }
    }
    if faults.is_empty() {
        Ok(versions)
    } else {
        Err(faults)
    }
}

/// [`check_character_corrections`] on a package file's bytes.
pub fn parse_character_corrections(bytes: &[u8]) -> Result<Vec<VersionCorrections>, Vec<RulesetDiagnostic>> {
    if bytes.len() > CHARACTER_CORRECTIONS_BYTE_LIMIT {
        return Err(vec![fault("$".into(), "The file is too large.")]);
    }
    let value: Json =
        serde_json::from_slice(bytes).map_err(|_| vec![fault("$".into(), "Write the file as JSON.")])?;
    check_character_corrections(&value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// One version that gives the ship's cook a second rope.
    fn ropes() -> Json {
        json!([{"version": "1.3.0", "corrections": [{
            "characters": ["cook", "stormy-crossing/first-mate"],
            "reason": "Cooks and mates carry two ropes, as the book says.",
            "values": [
                {"in": "sheet", "field": "ropes", "was": 1, "now": 2},
                {"in": "state", "field": "before.ropes", "was": 1, "now": 2,
                 "while": {"borrowed": true, "drenched": null}},
                {"in": "state", "field": "ropes", "keep": true, "while": {"before.ropes": 1}},
                {"in": "state", "field": "candles", "add": 6},
            ],
        }]}])
    }

    #[test]
    fn a_list_of_corrections_reads_back_as_written() {
        let read = check_character_corrections(&ropes()).unwrap();
        assert_eq!(serde_json::to_value(&read).unwrap(), ropes());
        let values = &read[0].corrections[0].values;
        assert_eq!((values[0].place, values[1].place), (Place::Sheet, Place::State));
        assert_eq!(field_path(&values[1].field), ["before", "ropes"]);
        assert_eq!(parse_character_corrections(&serde_json::to_vec(&ropes()).unwrap()).unwrap(), read);
        assert!(check_character_corrections(&json!([])).unwrap().is_empty());
    }

    #[test]
    fn a_list_past_the_definition_is_refused_where_it_is_wrong() {
        let correction = "/0/corrections/0";
        let cases = [
            (
                "/characters",
                json!(["participant-0123456789abcdef01234567-0123456789abcdef"]),
                "characters[0]",
            ),
            ("/characters", json!(["stormy-crossing/deck/first-mate"]), "characters[0]"),
            ("/characters", json!([]), "characters"),
            ("/reason", json!("Two\nropes."), "reason"),
            ("/values/0/in", json!("map"), "values[0].in"),
            ("/values/0/field", json!("ropes."), "values[0].field"),
            ("/values/0/now", json!([2]), "values[0].now"),
            ("/values/0/now", json!(1), "values[0].now"),
            ("/values/0/while", json!({"borrowed": true}), "values[0].while"),
            ("/values/1/keep", json!(true), "values[1].keep"),
            ("/values/2/keep", json!(false), "values[2].keep"),
            ("/values/2/now", json!(2), "values[2].keep"),
            ("/values/2/add", json!(2), "values[2].keep"),
            ("/values/3/add", json!(0), "values[3].add"),
            ("/values/3/add", json!("six"), "values[3].add"),
            ("/values/3/was", json!(1), "values[3].keep"),
            ("/values/1/while", json!({"a": 1, "b": 1, "c": 1, "d": 1, "e": 1}), "values[1].while"),
            ("/values/1/while", json!({"borrowed": {"above": 1}}), "values[1].while.borrowed"),
        ];
        for (at, wrong, path) in cases {
            let mut list = ropes();
            let (parent, key) = at.rsplit_once('/').unwrap();
            let parent = list.pointer_mut(&format!("{correction}{parent}")).unwrap();
            parent.as_object_mut().unwrap().insert(key.into(), wrong.clone());
            let faults = check_character_corrections(&list).unwrap_err();
            let paths: Vec<_> = faults.iter().filter_map(|fault| fault.path.as_deref()).collect();
            assert_eq!(paths, [format!("$[0].corrections[0].{path}")], "{wrong}");
        }
        let check = |values: Json| {
            let mut list = ropes();
            list[0]["corrections"][0]["values"] = values;
            check_character_corrections(&list)
        };
        let faults = |values: Json| {
            let faults = check(values).unwrap_err();
            faults.into_iter().filter_map(|fault| fault.path).collect::<Vec<_>>()
        };
        let sheet = json!({"in": "sheet", "field": "ropes", "was": 1, "now": 2});
        let at = |place: &str| vec![format!("$[0].corrections[0].values{place}")];
        assert_eq!(faults(json!([sheet, {"in": "state", "field": "ropes", "keep": true}])), at("[1].while"));
        assert_eq!(faults(json!([sheet, {"in": "state", "field": "ropes", "was": 1}])), at("[1].keep"));
        let kept = json!({"in": "state", "field": "ropes", "keep": true, "while": {"borrowed": true}});
        assert_eq!(faults(json!([kept, sheet])), at("[0].keep"));
        // An exception may come before the value of the first place that has none.
        let own = json!({"in": "state", "field": "ropes", "add": 2});
        assert!(check(json!([kept, own])).is_ok());
        let entry = ropes()[0].clone();
        let twice = check_character_corrections(&json!([entry, entry])).unwrap_err();
        assert_eq!(twice[0].path.as_deref(), Some("$[1].version"));
        assert!(parse_character_corrections(b"two ropes").is_err());
        assert!(parse_character_corrections(&vec![b' '; CHARACTER_CORRECTIONS_BYTE_LIMIT + 1]).is_err());
    }
}
