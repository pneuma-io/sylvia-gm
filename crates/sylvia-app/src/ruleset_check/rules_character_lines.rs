//! The rule about the lines a panel shows for each character (`character_lines`): each
//! expression parses and reads only the character, the ruleset's definitions and the row it is
//! for. A line the owner can't work out is left out, so nothing else would tell the author.

use super::finding::finding;
use super::rules_controls::{entity_kinds, viewers, CHARACTER_ROOTS, CHOICE_ROOTS};
use super::PACKAGE_RECORD_PATH;
use std::collections::BTreeMap;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parse_expression;
use sylvia_engine::ruleset::state_kinds::{Declarations, Root};

const INVALID: &str = "character_lines_invalid";
/// The field of a panel's data that declares the lines, and then holds them by character id.
pub const CHARACTER_LINES: &str = "character_lines";
/// What an author can do about a wrong expression.
const EXPRESSION_ADVICE: &str =
    "Write an expression over actor (the character's record), actor_state (its entity), definitions and, in a \
     line's own expressions, value (the row).";

/// One group of lines as a panel declares it.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineGroup {
    pub id: String,
    pub label: String,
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
) -> Vec<RulesetDiagnostic> {
    let empty = Declarations::default();
    let artifacts = entity_kinds(record);
    let mut found: Vec<RulesetDiagnostic> = Vec::new();
    for (index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let source = surface.source.clone().map_or(Json::Null, Json::from);
        let Some(declared) = declared_lines(&source) else { continue };
        let at = format!("$.ui_surfaces[{index}].source.fields.{CHARACTER_LINES}.value");
        let groups: Vec<LineGroup> = match serde_json::from_value(declared.clone()) {
            Ok(groups) => groups,
            Err(error) => {
                found.push(invalid(
                    id,
                    at,
                    format!("panel '{}': its character lines can't be read: {error}", surface.id),
                    "Write a list of groups, each with id, label, from and text, and number, note or marked where \
                     the lines have them.",
                ));
                continue;
            }
        };
        let reads = Reads { id, read: declarations.unwrap_or(&empty), declared: declarations.is_some() };
        let mut kinds: Vec<Option<&str>> = viewers(&artifacts, &source).into_iter().map(Some).collect();
        if kinds.is_empty() {
            kinds.push(None);
        }
        for (index, group) in groups.iter().enumerate() {
            let own = [("text", Some(&group.text)), ("number", group.number.as_ref())];
            let more = [("note", group.note.as_ref()), ("marked", group.marked.as_ref())];
            let texts = std::iter::once(("from", Some(&group.from))).chain(own).chain(more);
            for (key, text) in texts.filter_map(|(key, text)| Some((key, text?))) {
                for kind in &kinds {
                    for finding in reads.expression(group, key, text, &format!("{at}[{index}].{key}"), *kind)
                    {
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

/// What the expressions of one package are read with.
struct Reads<'a> {
    id: &'a str,
    read: &'a Declarations,
    /// Whether the package declares its state kinds; without them only the roots are checked.
    declared: bool,
}

impl Reads<'_> {
    /// The findings about the expression `key` of `group`, for a character whose entity is of
    /// `kind` when it is known.
    fn expression(
        &self,
        group: &LineGroup,
        key: &str,
        text: &str,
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
        let mut scope =
            BTreeMap::from([(record, participant), (entity, entity_root), (definitions, Root::Unchecked)]);
        if key != "from" {
            scope.insert(value, Root::Unchecked);
        }
        let what = format!("character lines '{}': {key} {text:?}", group.id);
        if parse_expression(text).is_err() {
            return vec![invalid(self.id, at.into(), format!("{what} doesn't parse"), EXPRESSION_ADVICE)];
        }
        let (fields, outside) = self.read.reads(text, at, &scope);
        let outside = outside.into_iter().map(|root| {
            let message = format!("{what} reads '{root}', which it can't, so the player would never see it");
            invalid(self.id, at.into(), message, EXPRESSION_ADVICE)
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
