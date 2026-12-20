//! The ruleset check: every mistake in a ruleset package, as findings an author or Builder can
//! act on, each with the file, the path and line, and what to change.
//!
//! [`check_package`] is the one entry point. Builder's draft check and publication, install and
//! import, load, and `cargo xtask ruleset check` all call it, and none runs a rule on its own.
//! It returns every finding instead of stopping at the first, and it never refuses anything
//! itself: what a caller does with the findings (refuse a draft, list them beside a saved
//! campaign, hold bundled rulesets to a ratchet) is the caller's.
//!
//! The rules are listed in [`RULES`]. Each finding's `code` is its rule's code. A rule reads only
//! what the package declares; nothing here names a ruleset, a tool or a campaign.

pub mod locate;
mod rules;

pub use rules::{input_schema, resolved_runtime_tools};

use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use locate::LineIndex;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_archive::AdmittedPackageArchive;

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
    Rule { code: "action_guarantees_missing", requires: "the runtime declares its action guarantees" },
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
    }
    order(dedupe(findings))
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
/// A repeat keeps the first finding, with the line of whichever copy has one.
fn dedupe(findings: Vec<RulesetDiagnostic>) -> Vec<RulesetDiagnostic> {
    let mut kept: Vec<RulesetDiagnostic> = Vec::with_capacity(findings.len());
    for finding in findings {
        let repeat = kept.iter_mut().find(|seen| {
            seen.code == finding.code
                && seen.package_id == finding.package_id
                && seen.path == finding.path
                && seen.message == finding.message
        });
        match repeat {
            // Admission's copy has no line; the rule's copy does.
            Some(seen) => seen.line = seen.line.or(finding.line),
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
