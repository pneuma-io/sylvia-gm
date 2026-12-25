//! The rule about the lines a panel shows for each character or creature (`character_lines`):
//! each expression parses and reads only what it may (the character, the ruleset's definitions,
//! the row it is for and what the group's procedure found), and a group's procedure only reads. A
//! line the owner can't work out is left out, so nothing else would tell the author.

use super::finding::finding;
use super::panel_characters::{entity_kinds, viewers, CHARACTER_ROOTS, CHOICE_ROOTS};
use super::PACKAGE_RECORD_PATH;
use crate::package_mechanic::CREATURE_INPUT;
use std::collections::BTreeMap;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parse_expression;
use sylvia_engine::ruleset::expression_names::{fields_read, placeholders, reading_run, ReadingRun};
use sylvia_engine::ruleset::state_kinds::{Declarations, Root};

const INVALID: &str = "character_lines_invalid";
/// The field of a panel's data that declares the lines, and then holds them by character id.
pub const CHARACTER_LINES: &str = "character_lines";
/// The name a group's expressions read what its procedure set by.
pub const FOUND_ROOT: &str = "found";
/// What an author can do about a wrong expression.
const EXPRESSION_ADVICE: &str =
    "Write an expression over actor (the character's record), actor_state (its entity), definitions and, in a \
     line's own expressions, value (the row).";
const CREATURE_ADVICE: &str =
    "Write an expression over actor_state (the creature's entity), definitions, found (what worked_out_by set) \
     and, in a line's own expressions, value (the row). A creature has no actor: only a character has a record.";
const PROCEDURE_ADVICE: &str =
    "Name a procedure that takes the creature's id as its one required input, 'creature', and only reads: set, \
     require, condition, for_each, sort, list_push, list_pop, table_lookup, spatial_query and calls to procedures \
     like it, into names that start with '_'.";

/// One group of lines as a panel declares it, under its id.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineGroup {
    pub label: String,
    /// Who has it: the panel's characters, or every creature the player is shown.
    #[serde(default, rename = "for")]
    pub who: Who,
    /// The procedure that is run for the creature first, only reading, on what the player knows.
    pub worked_out_by: Option<String>,
    /// The rows: an expression that gives a list.
    pub from: String,
    /// A row's name.
    pub text: String,
    /// The number shown beside it.
    pub number: Option<String>,
    /// What it does, in a line.
    pub note: Option<String>,
    /// Whether the row stands out, such as a skill the character is trained in.
    pub marked: Option<String>,
    /// How long it still lasts, in words.
    pub ends: Option<String>,
}

/// Who a group of lines is worked out for.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Who {
    #[default]
    Characters,
    Creatures,
}

/// What a panel's source declares under `character_lines`, when it declares any.
pub fn declared_lines(source: &Json) -> Option<&Json> {
    let field = source.get("fields")?.get(CHARACTER_LINES)?;
    (field["kind"] == "literal").then(|| &field["value"])
}

/// The findings about every group of lines the package's panels declare.
pub(super) fn character_lines(
    id: &str,
    manifest: &PackageManifest,
    record: &Json,
    declarations: Option<&Declarations>,
    resolved: Option<&Data>,
) -> Vec<RulesetDiagnostic> {
    let empty = Declarations::default();
    let artifacts = entity_kinds(record);
    let mut found: Vec<RulesetDiagnostic> = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let Some(declared) = declared_lines(&source) else { continue };
        let at = format!("$.ui_surfaces[{index}].source.fields.{CHARACTER_LINES}.value");
        let groups: BTreeMap<String, LineGroup> = match serde_json::from_value(declared.clone()) {
            Ok(groups) => groups,
            Err(error) => {
                found.push(invalid(
                    id,
                    at,
                    format!("panel '{}': its character lines can't be read: {error}", surface.identity),
                    "Write each group under its own id, with label, from and text, and number, note, marked or ends \
                     where its lines have them; for is 'characters' or 'creatures'.",
                ));
                continue;
            }
        };
        let reads = Reads { id, read: declarations.unwrap_or(&empty), declared: declarations.is_some() };
        let mut kinds: Vec<Option<&str>> = viewers(&artifacts, &source).into_iter().map(Some).collect();
        if kinds.is_empty() {
            kinds.push(None);
        }
        for (name, group) in &groups {
            let run = group.worked_out_by.as_deref().zip(resolved).and_then(|(by, resolved)| {
                let run = reading_run(resolved, by);
                let at = format!("{at}.{name}.worked_out_by");
                found.extend(procedure(id, name, by, run.as_ref(), &at));
                run
            });
            let own = [("text", Some(&group.text)), ("number", group.number.as_ref())];
            let more = [("note", &group.note), ("marked", &group.marked), ("ends", &group.ends)];
            let more = more.map(|(key, text)| (key, text.as_ref()));
            let texts = std::iter::once(("from", Some(&group.from))).chain(own).chain(more);
            for (key, text) in texts.filter_map(|(key, text)| Some((key, text?))) {
                let at = format!("{at}.{name}.{key}");
                found.extend(run.as_ref().and_then(|run| never_set(id, name, key, text, run, &at)));
                for kind in &kinds {
                    for finding in reads.expression(name, group, (key, text), &at, *kind) {
                        if !found.contains(&finding) {
                            found.push(finding);
                        }
                    }
                }
            }
        }
    }
    found
}

fn invalid(id: &str, at: String, message: String, guidance: &str) -> RulesetDiagnostic {
    finding(INVALID, id, PACKAGE_RECORD_PATH, Some(at), message, guidance)
}

/// The findings about the procedure `by` that works out the group `name`: `run` is how it would run
/// where it may only read.
fn procedure(id: &str, name: &str, by: &str, run: Option<&ReadingRun>, at: &str) -> Vec<RulesetDiagnostic> {
    let wrong = |message: String| {
        let message = format!("character lines '{name}': worked_out_by '{by}' {message}");
        invalid(id, at.into(), message, PROCEDURE_ADVICE)
    };
    let Some(run) = run else { return vec![wrong("is no procedure of this ruleset".to_owned())] };
    let mut found = Vec::new();
    if run.required != [CREATURE_INPUT] {
        let inputs = match run.required.as_slice() {
            [] => "nothing".to_owned(),
            inputs => format!("'{}'", inputs.join("', '")),
        };
        found.push(wrong(format!("requires {inputs}, and it is given '{CREATURE_INPUT}' alone")));
    }
    let steps = run.refused.iter();
    found.extend(
        steps.map(|(path, does)| wrong(format!("{does} at {path}, so the player would never see it"))),
    );
    found
}

/// The finding about an expression that reads something its group's procedure never sets.
fn never_set(
    id: &str,
    name: &str,
    key: &str,
    text: &str,
    run: &ReadingRun,
    at: &str,
) -> Option<RulesetDiagnostic> {
    let read = fields_read(text, FOUND_ROOT);
    let missing = read.into_iter().find(|field| !run.sets.contains(field) && !run.sets_any)?;
    let message =
        format!("character lines '{name}': {key} {text:?} reads '{missing}', which its procedure never sets");
    Some(invalid(
        id,
        at.into(),
        message,
        "Read a name the procedure sets, '_' included, such as found._total.",
    ))
}

/// What the expressions of one package are read with.
struct Reads<'a> {
    id: &'a str,
    read: &'a Declarations,
    /// Whether the package declares its state kinds; without them only the roots are checked.
    declared: bool,
}

impl Reads<'_> {
    /// The findings about the expression `text` under `key` of the group `name`, for a character whose
    /// entity is of `kind` when it is known.
    fn expression(
        &self,
        name: &str,
        group: &LineGroup,
        (key, text): (&str, &str),
        at: &str,
        kind: Option<&str>,
    ) -> Vec<RulesetDiagnostic> {
        let [record, entity] = CHARACTER_ROOTS;
        let [_, _, definitions, value] = CHOICE_ROOTS;
        let participant = if self.declared { Root::ParticipantRecord } else { Root::Unchecked };
        let entity_root = match kind {
            Some(kind) if self.declared => Root::Kind(kind.to_owned()),
            _ => Root::Unchecked,
        };
        let mut scope = BTreeMap::from([(entity, entity_root), (definitions, Root::Unchecked)]);
        let mut advice = CREATURE_ADVICE;
        if group.who == Who::Characters {
            scope.insert(record, participant);
            advice = EXPRESSION_ADVICE;
        }
        if group.worked_out_by.is_some() {
            scope.insert(FOUND_ROOT, Root::Unchecked);
        }
        if key != "from" {
            scope.insert(value, Root::Unchecked);
        }
        let what = format!("character lines '{}': {key} {text:?}", name);
        if parse_expression(text).is_err() {
            return vec![invalid(self.id, at.into(), format!("{what} doesn't parse"), advice)];
        }
        if let Some(path) = placeholders(text).first() {
            let message = format!("{what} shows '{{{path}}}' to the player as it is written");
            let advice =
                "Only a tool's text fills a placeholder: set the sentence in worked_out_by and read it here.";
            return vec![invalid(self.id, at.into(), message, advice)];
        }
        let (fields, outside) = self.read.reads(text, at, &scope);
        let outside = outside.into_iter().map(|root| {
            let message = format!("{what} reads '{root}', which it can't, so the player would never see it");
            invalid(self.id, at.into(), message, advice)
        });
        let fields = fields.into_iter().map(|field| {
            finding(
                field.code,
                self.id,
                PACKAGE_RECORD_PATH,
                Some(field.path),
                field.message,
                "Declare the field in its kind, or correct the name.",
            )
        });
        outside.chain(fields).collect()
    }
}
