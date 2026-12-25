//! The rule about the values a version corrects on shipped characters
//! (`ui/character-corrections.json`): its shape and limits, versions the player is told about,
//! characters that come with the Ruleset, and fields they have, with values they can hold.

use super::finding::finding;
use crate::bundled_starter_characters::has_starters;
use crate::package_runtime::load_authored_runtime_yaml;
use serde_json::json;
use std::collections::BTreeMap;
use sylvia_base::Json;
use sylvia_domain::character_corrections::{
    field_path, parse_character_corrections, Place, CHARACTER_CORRECTIONS_PATH,
};
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_domain::player_changes::VersionChanges;
use sylvia_engine::ruleset::state_kinds::{shape_of_json, Declarations, StateFinding, FIELD_UNDECLARED};

const INVALID: &str = "character_corrections_invalid";
/// The name a record's own schema is checked under here, beside the runtime's kinds.
const RECORD: &str = "character";

/// What is wrong with `bytes`, the package's corrections, beside the versions `told` to the player.
pub(super) fn corrections(
    manifest: &PackageManifest,
    runtime: Option<&[u8]>,
    bytes: &[u8],
    told: &[VersionChanges],
) -> Vec<RulesetDiagnostic> {
    let id = manifest.package_id.as_str();
    let versions = match parse_character_corrections(bytes) {
        Ok(versions) => versions,
        Err(faults) => {
            let named =
                |fault| RulesetDiagnostic { code: INVALID.into(), package_id: Some(id.to_owned()), ..fault };
            return faults.into_iter().map(named).collect();
        }
    };
    let places = Places::of(manifest, runtime);
    let mut found = Vec::new();
    let mut report = |path: String, message: String, guidance: &str| {
        found.push(finding(INVALID, id, CHARACTER_CORRECTIONS_PATH, Some(path), message, guidance));
    };
    for (index, entry) in versions.iter().enumerate() {
        if !told.iter().any(|version| version.version == entry.version) {
            report(
                format!("$[{index}].version"),
                format!("version '{}' has no lines for the player, so no update takes it", entry.version),
                "Give the version its entry in player_changes, and keep the entry in later versions.",
            );
        }
        for (at, correction) in entry.corrections.iter().enumerate() {
            for (row, character) in correction.characters.iter().enumerate() {
                if !character.contains('/') && !has_starters(id) {
                    report(
                        format!("$[{index}].corrections[{at}].characters[{row}]"),
                        format!("'{character}' names no character, so the update would correct no one"),
                        "Name a Campaign Plan's character as the Plan's id, a slash and the character's id.",
                    );
                }
            }
            for (row, value) in correction.values.iter().enumerate() {
                let path = format!("$[{index}].corrections[{at}].values[{row}]");
                // A text to add goes on a list.
                let added = value.add.clone().map(|add| if add.is_string() { json!([add]) } else { add });
                let written = if added.is_some() { "add" } else { "now" };
                let now = added.as_ref().or(value.now.as_ref());
                if let Some(problem) =
                    places.refuse(value.place, &value.field, now.unwrap_or(&Json::Null), now.is_some())
                {
                    let key = if problem.code == FIELD_UNDECLARED { "field" } else { written };
                    report(
                        format!("{path}.{key}"),
                        problem.message,
                        "Name a field the Ruleset's characters have in that record, and a value it can hold.",
                    );
                }
                for (field, held) in &value.only_while {
                    if let Some(problem) = places.refuse(value.place, field, held, false) {
                        report(
                            format!("{path}.while.{field}"),
                            problem.message,
                            "Name a field of the same record.",
                        );
                    }
                }
            }
        }
    }
    found
}

/// Every declaration a character's sheet or state may follow: one per kind of participant.
struct Places {
    sheets: Vec<Declarations>,
    states: Vec<(Declarations, String)>,
}

impl Places {
    fn of(manifest: &PackageManifest, runtime: Option<&[u8]>) -> Self {
        let record: Json = serde_json::from_str(&manifest.canonical_json).unwrap_or(Json::Null);
        let kinds = runtime
            .and_then(load_authored_runtime_yaml)
            .and_then(|raw| Declarations::read(&raw, &super::state_draft::declared(&record)));
        let alone = |schema: &Json| Declarations {
            kinds: BTreeMap::from([(RECORD.to_owned(), shape_of_json(schema))]),
            ..Declarations::default()
        };
        let artifacts = &manifest.participant_artifacts;
        let sheets = artifacts.iter().map(|artifact| alone(&Json::Object(artifact.schema.clone())));
        let states = artifacts.iter().filter_map(|artifact| match (&kinds, &artifact.entity_kind) {
            (Some(kinds), Some(kind)) => Some((kinds.clone(), kind.clone())),
            _ => {
                let schema = artifact.entity_state_schema.clone()?;
                Some((alone(&Json::Object(schema)), RECORD.to_owned()))
            }
        });
        Self { sheets: sheets.collect(), states: states.collect() }
    }

    /// Why no kind of character can hold `value` at `field`, or, without `fits`, why none has the
    /// field.
    fn refuse(&self, place: Place, field: &str, value: &Json, fits: bool) -> Option<StateFinding> {
        let path = field_path(field);
        let problem = |(kinds, kind): (&Declarations, &str)| {
            let found = kinds.validate(kind, &path, value);
            found.into_iter().find(|finding| fits || finding.code == FIELD_UNDECLARED)
        };
        let problems: Vec<Option<StateFinding>> = match place {
            Place::Sheet => self.sheets.iter().map(|sheet| problem((sheet, RECORD))).collect(),
            Place::State => self.states.iter().map(|(kinds, kind)| problem((kinds, kind))).collect(),
        };
        if problems.is_empty() {
            let message = format!("the Ruleset's characters keep no such record, so '{field}' isn't there");
            return Some(StateFinding { code: FIELD_UNDECLARED, path: field.into(), message });
        }
        problems.into_iter().collect::<Option<Vec<_>>>()?.into_iter().next()
    }
}
