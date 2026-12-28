//! The ruleset check: every mistake in a ruleset package, as findings an author or Builder can
//! act on, each with the file, the path and line, and what to change.
//!
//! [`check_package`] is the one entry point. It returns every finding instead of stopping at the
//! first, and it never refuses anything itself: what a caller does with the findings (refuse a
//! draft, list them beside a saved campaign, hold bundled rulesets to a ratchet) is the caller's.
//!
//! Who calls it today: `cargo xtask ruleset check` and `cargo xtask srd-lite check`. Builder's
//! draft check (`builder/ruleset_tools.rs`), import (`import_repair.rs`), the setting and Plan
//! snapshot materializers and the bundled preinstall still call package admission and the
//! authoring check themselves; they move onto `check_package` next, after which no caller runs
//! a rule on its own.
//!
//! [`check_shipped_pack`] holds the characters shipped with the app to their ruleset; only
//! `cargo xtask ruleset check` runs it.
//!
//! The rules are listed in [`RULES`]. Each finding's `code` is its rule's code. A rule reads only
//! what the package declares; nothing here names a ruleset, a tool or a campaign.

mod feature_types;
mod finding;
pub mod locate;
pub mod panel_characters;
mod rules;
pub mod rules_character_lines;
pub mod rules_controls;
mod rules_corrections;
mod rules_feature_uses;
mod rules_features;
mod rules_item_names;
pub mod rules_map_sides;
mod rules_resources;
mod runtime_tools;
mod shipped_characters;
pub mod state_draft;

pub use rules::{input_schema, resolved_runtime_tools};
pub use shipped_characters::{check_shipped_pack, is_character_of};

use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use locate::LineIndex;
use sylvia_domain::character_corrections::CHARACTER_CORRECTIONS_PATH;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_archive::{AdmittedPackageArchive, ArchiveFile};
use sylvia_domain::player_changes::{parse_player_changes, PLAYER_CHANGES_PATH};

/// The record file of a package's source (`package-record.json`), which record findings name.
/// In an installed archive the record is the package's entry in `manifest.json`.
pub const PACKAGE_RECORD_PATH: &str = "package-record.json";

/// One rule of the check: its code, which every finding it makes carries, and what it requires.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rule {
    pub code: &'static str,
    pub requires: &'static str,
}

/// Every rule, in the order findings are reported.
pub const RULES: &[Rule] = &[
    Rule { code: "package_runtime_invalid", requires: "the package passes package admission" },
    Rule {
        code: "runtime_effect_field_invalid",
        requires: "every effect uses only the fields its effect defines",
    },
    Rule {
        code: "ruleset_configuration_invalid",
        requires: "the runtime's configuration sections have the shapes the format defines",
    },
    Rule {
        code: "ruleset_executable_invalid",
        requires:
            "tools, procedures, parameters and definitions are well formed and refer to things that exist",
    },
    Rule {
        code: "runtime_write_field_dot_less",
        requires: "every written field is a '_' variable, an entity's field or a combat field",
    },
    Rule { code: "runtime_expression_unparsed", requires: "every expression parses" },
    Rule {
        code: "runtime_expression_name_unknown",
        requires: "every name an expression reads is a parameter, a variable the tool sets, or an engine value",
    },
    Rule {
        code: "runtime_hyphenated_word_reads_names",
        requires: "a word with hyphens is quoted when each of its parts is also a value the tool has",
    },
    Rule {
        code: "runtime_placeholder_name_unknown",
        requires: "every name a {placeholder} in text reads is a parameter, a variable the tool sets, or an engine value",
    },
    Rule {
        code: "runtime_export_name_unknown",
        requires: "every name a call asks for (export_context) is one the called tool can set",
    },
    Rule {
        code: "runtime_call_input_missing",
        requires: "a call passes every input the called tool requires, unless that input has a default or comes from state",
    },
    Rule { code: "action_guarantees_missing", requires: "the runtime declares its action guarantees" },
    Rule {
        code: "character_building_feature",
        requires: "a package with a character_building section requires the engine feature that reads it",
    },
    Rule { code: "character_building_shape", requires: "each part of character_building is a mapping" },
    Rule { code: "character_building_unknown_key", requires: "character_building uses only the fields its format defines" },
    Rule { code: "character_building_field", requires: "each text field of character_building is non-empty text" },
    Rule { code: "character_building_empty", requires: "character_building declares creation, advancement or after_update" },
    Rule { code: "character_building_choice_id", requires: "each choice has a usable id" },
    Rule { code: "character_building_pick", requires: "each choice is answered by a part that exists" },
    Rule { code: "character_building_expression_invalid", requires: "every character_building expression parses" },
    Rule {
        code: "character_building_expression_root",
        requires: "every character_building expression reads only the names available where it is",
    },
    Rule {
        code: "character_building_apply_tool",
        requires: "each apply tool declares the two parameters the engine passes it the character by",
    },
    Rule {
        code: "character_building_action",
        requires: "the action that takes a level is a public tool whose inputs are the character, its state and the picks, and it calls the apply tool with the checked answers",
    },
    Rule {
        code: "character_building_award_tool",
        requires: "each tool character_building.advancement.awarded_by names is declared",
    },
    Rule {
        code: "award_unread",
        requires: "each field character_building.advancement.earned sets is read by a condition of its requires",
    },
    Rule {
        code: "character_building_literal_id",
        requires: "no expression compares a choice or an option to a literal id",
    },
    Rule {
        code: "action_guarantees_invalid",
        requires: "the public tools annotate the inputs the action guarantees need",
    },
    Rule {
        code: "tool_schema_drift",
        requires: "each public tool's input schema is the one its runtime parameters give",
    },
    Rule {
        code: "refusal_input_unknown",
        requires: "every input a tool's refusal names is an input of that tool",
    },
    Rule {
        code: "contract_input_unknown",
        requires: "every input a tool's argument contract names is an input of that tool",
    },
    Rule { code: "result_card_engine_field", requires: "result cards show players no ids or coordinates" },
    Rule { code: "state_kinds_missing", requires: "a runtime whose tools hold state declares its state_kinds" },
    Rule {
        code: "state_kind_schema_invalid",
        requires: "each kind is declared in the JSON Schema subset: type, properties, items, additionalProperties, required and the limits on a value",
    },
    Rule {
        code: "state_kind_unknown",
        requires: "every kind a parameter, a created entity or a participant artifact names is declared",
    },
    Rule {
        code: "state_participant_kind_missing",
        requires: "every participant artifact that declares its entity's state names the entity's kind",
    },
    Rule {
        code: "state_holder_kind_missing",
        requires: "every parameter, created entity and entity id whose fields a tool uses has a kind",
    },
    Rule { code: "state_engine_field_declared", requires: "no kind declares a field the engine keeps" },
    Rule {
        code: "state_field_undeclared",
        requires: "every field a tool reads or writes is declared by its holder's kind",
    },
    Rule {
        code: "state_field_never_written",
        requires: "every declared field is written by a tool, an engine step or the record",
    },
    Rule {
        code: "state_field_type_undeclared",
        requires: "every value a tool writes has a type its field's declaration allows",
    },
    Rule { code: "control_granted_when_missing", requires: "every control says who has it (granted_when)" },
    Rule {
        code: "control_granted_when_invalid",
        requires: "a control's granted_when parses and reads only the character, or names an answer some feature gives",
    },
    Rule {
        code: "control_replaces_invalid",
        requires: "a control that replaces an older one says who has it, and the older one replaces none and is used like it",
    },
    Rule {
        code: "control_input_unfilled",
        requires: "every input a control's tool requires is filled by params, a binding, a choice or a measured fact",
    },
    Rule {
        code: "control_choice_invalid",
        requires: "each choice names an input of the tool filled no other way, and gives a list (from) or a range",
    },
    Rule {
        code: "control_per_feature_invalid",
        requires: "a control for every feature runs the tool that uses features, binds its holder to the \
                   character, and leaves which feature and who has it to the features; every feature that is \
                   used has a control that stands for it",
    },
    Rule {
        code: "precondition_reason_missing",
        requires: "every precondition of a tool a control runs has a reason in the player's words",
    },
    Rule {
        code: "precondition_reason_reads",
        requires: "a reason tells the player only of the tool's plain inputs, the character that acts and definitions",
    },
    Rule {
        code: "precondition_opens",
        requires: "a precondition that opens the card of choices outside a level has a reason, and the ruleset has such choices",
    },
    Rule {
        code: "control_actor_kind",
        requires: "a control's tool takes its character as the entity kind of every character who can see it",
    },
    Rule {
        code: "item_name_placeholder",
        requires: "an item's name has {count} at most once and no other placeholder",
    },
    Rule {
        code: "character_lines_invalid",
        requires: "a panel's character lines are well formed and read only the character, the definitions and the row",
    },
    Rule {
        code: "map_sides_invalid",
        requires: "the rule a map names for its creatures' sides is one of the runtime's and needs no input",
    },
    Rule {
        code: "shipped_item_unnamed",
        requires: "every item a shipped character carries has a name in the ruleset's Inventory panel",
    },
    Rule {
        code: "shipped_item_amount",
        requires: "a shipped character carries an amount as an item and its count, not as an item of its own",
    },
    Rule {
        code: "shipped_item_uncounted",
        requires: "every item a shipped character carries has a count",
    },
    Rule {
        code: "shipped_shots_unlisted",
        requires: "a shipped character's pack lists as much of each kind of ammunition as they can shoot",
    },
    Rule {
        code: "resource_invalid",
        requires: "a resource is an integer field (or a map of integers) of a declared kind, refreshed at turn start \
                   and refilled from other resources that aren't refilled, each entry one that can be reached, and \
                   given back only by tools that write it",
    },
    Rule { code: "spends_resource_unknown", requires: "a tool spends only declared resources" },
    Rule {
        code: "spends_invalid",
        requires: "a spend's holder is an input of the resource's kind, its amount a positive number, an integer \
                   input or an integer measured fact, its key given exactly when the resource is keyed, and its when \
                   a condition over the tool's inputs and definitions",
    },
    Rule {
        code: "resource_written_outside_spends",
        requires: "a tool writes a resource's field only as one of the tools the resource names in granted_by",
    },
    Rule { code: "control_cost_hint", requires: "a package that declares resources states no control's cost by hand" },
    Rule {
        code: "spends_tool_called",
        requires: "a tool with a cost is run only by a player, the GM or a queued step: no tool or procedure calls it",
    },
    Rule {
        code: "resource_turn_start_missing",
        requires: "a runtime with a resource refreshed at turn start declares the tools that begin a turn",
    },
    Rule { code: "turn_start_holder_invalid", requires: "a turn start names an input of a declared entity kind" },
    Rule {
        code: "resource_field_shared",
        requires: "a resource refreshed at turn start holds a field no other kind uses for something else",
    },
    Rule {
        code: "character_features_invalid",
        requires: "features are held by a declared entity kind, through sources whose lists, ids and levels read \
                   the holder, at moments whose names clash with nothing a feature reads",
    },
    Rule {
        code: "feature_invalid",
        requires: "a feature is held through a declared source by an id that exists, and answers a declared moment \
                   with changes it takes, reading only what the moment gives and the holder",
    },
    Rule {
        code: "moment_step_invalid",
        requires: "a moment step raises a declared moment, for an input that can hold features, and gives it exactly \
                   what it declares",
    },
    Rule {
        code: "feature_use_invalid",
        requires: "a feature that can be used names its use tool's input, a period some step begins and a time the \
                   clock tells, does something, and is counted in fields its holder's kind declares",
    },
    Rule { code: "feature_text_missing", requires: "every feature says what it does, in the player's words" },
    Rule { code: "moment_never_raised", requires: "a tool raises every declared moment" },
    Rule {
        code: "player_changes_invalid",
        requires: "ui/player-changes.json lists at most 20 versions, newest first, each with one to five plain lines",
    },
    Rule {
        code: "character_corrections_invalid",
        requires: "ui/character-corrections.json corrects values the Ruleset's characters have, on shipped \
                   characters only, in versions that ui/player-changes.json lists",
    },
    Rule {
        code: "state_kind_schema_outside_kind",
        requires: "a participant artifact's entity_state_schema fits within the kind its entity_kind names",
    },
];

/// Every finding for every package in `admitted`, rule by rule in [`RULES`] order, then in the
/// order each rule found them. Runtime findings carry their line; record findings carry it once a
/// caller with the record's source text runs [`locate_record_lines`].
pub fn check_package(admitted: &AdmittedPackageArchive) -> Vec<RulesetDiagnostic> {
    let mut findings = rules::admission(admitted);
    for (index, manifest) in admitted.manifests.iter().enumerate() {
        let runtime = admitted
            .files
            .iter()
            .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)
            .and_then(|file| admitted.read_file(file).ok());
        let package = rules::Package { manifest, runtime: runtime.as_deref() };
        let mut found = package.findings();
        if let Some(text) = runtime.as_deref().and_then(|bytes| std::str::from_utf8(bytes).ok()) {
            locate_lines(&mut found, PACKAGE_RUNTIME_PATH, text);
        }
        findings.extend(found);
        let file = |path: &str| {
            let named = |file: &&ArchiveFile| file.manifest == index && file.file.path() == path;
            admitted.files.iter().find(named).and_then(|file| admitted.read_file(file).ok())
        };
        let told = file(PLAYER_CHANGES_PATH).map(|bytes| parse_player_changes(&bytes, &manifest.version));
        if let Some(bytes) = file(CHARACTER_CORRECTIONS_PATH) {
            let told = told.iter().flatten().flatten().cloned().collect::<Vec<_>>();
            findings.extend(rules_corrections::corrections(manifest, runtime.as_deref(), &bytes, &told));
        }
        findings.extend(told.and_then(Result::err).into_iter().flatten().map(|fault| RulesetDiagnostic {
            code: "player_changes_invalid".into(),
            package_id: Some(manifest.package_id.clone()),
            ..fault
        }));
    }
    order(dedupe(findings))
}

/// How many calls of each package ask the called tool for a name `runtime_export_name_unknown` can't
/// decide, because that tool writes variables whose names it picks as it runs. Only packages with
/// such a call are listed.
pub fn undecided_exports(admitted: &AdmittedPackageArchive) -> Vec<(String, usize)> {
    admitted
        .manifests
        .iter()
        .enumerate()
        .filter_map(|(index, manifest)| {
            let file = admitted
                .files
                .iter()
                .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)?;
            let count = rules::undecided_exports(&admitted.read_file(file).ok()?);
            (count > 0).then(|| (manifest.package_id.clone(), count))
        })
        .collect()
}

/// Fill in the line of every finding about `file` from its source `text`.
pub fn locate_lines(findings: &mut [RulesetDiagnostic], file: &str, text: &str) {
    let mut index = None;
    for finding in findings.iter_mut().filter(|finding| finding.file.as_deref() == Some(file)) {
        let Some(path) = finding.path.as_deref() else { continue };
        let index = index.get_or_insert_with(|| LineIndex::new(text));
        finding.line = index.line(path);
    }
}

/// [`locate_lines`] for one package's record findings, from its `package-record.json` text.
pub fn locate_record_lines(findings: &mut [RulesetDiagnostic], package_id: &str, record_text: &str) {
    let mut index = None;
    for finding in findings.iter_mut().filter(|finding| {
        finding.file.as_deref() == Some(PACKAGE_RECORD_PATH)
            && finding.package_id.as_deref() == Some(package_id)
    }) {
        let Some(path) = finding.path.as_deref() else { continue };
        let index = index.get_or_insert_with(|| LineIndex::new(record_text));
        finding.line = index.line(path);
    }
}

/// The number of findings each rule made, in [`RULES`] order, rules with none included.
pub fn counts_by_rule(findings: &[RulesetDiagnostic]) -> Vec<(&'static str, usize)> {
    RULES.iter().map(|rule| (rule.code, findings.iter().filter(|f| f.code == rule.code).count())).collect()
}

/// The findings without repeats: admission repeats some of the findings a rule makes in full.
/// A repeat keeps the first finding, with the line and the package of whichever copy has one.
/// Admission names no package for some of its diagnostics, so a copy without a package matches
/// the same finding of any package.
fn dedupe(findings: Vec<RulesetDiagnostic>) -> Vec<RulesetDiagnostic> {
    let mut kept: Vec<RulesetDiagnostic> = Vec::with_capacity(findings.len());
    for finding in findings {
        let same_package = |seen: &RulesetDiagnostic| {
            seen.package_id == finding.package_id || seen.package_id.is_none() || finding.package_id.is_none()
        };
        let repeat = kept.iter_mut().find(|seen| {
            seen.code == finding.code
                && same_package(seen)
                && seen.file == finding.file
                && seen.path == finding.path
                && seen.message == finding.message
        });
        match repeat {
            // Admission's copy may have no line or package; the rule's copy has both.
            Some(seen) => {
                seen.line = seen.line.or(finding.line);
                if seen.package_id.is_none() {
                    seen.package_id = finding.package_id;
                }
            }
            None => kept.push(finding),
        }
    }
    kept
}

/// Findings by rule in [`RULES`] order, keeping each rule's own order; an unlisted code last.
fn order(mut findings: Vec<RulesetDiagnostic>) -> Vec<RulesetDiagnostic> {
    let rank = |code: &str| RULES.iter().position(|rule| rule.code == code).unwrap_or(RULES.len());
    findings.sort_by_key(|finding| rank(&finding.code));
    findings
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_character_lines;
#[cfg(test)]
mod tests_controls;
#[cfg(test)]
mod tests_features;
#[cfg(test)]
mod tests_resources;
#[cfg(test)]
mod tests_shipped_characters;
