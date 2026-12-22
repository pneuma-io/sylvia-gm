//! The check's ratchet, in `ratchet.json` beside it, which `cargo xtask ratchet` also reads.
//!
//! - Coverage can't fall: characters, character-levels checked, situations, offers, owner
//!   checks, alone runs, pairs, sequences, dark controls called, player texts read. A control is
//!   either lit (checked by the owner and run alone) or dark (its tool called), so each of the
//!   first two is held together with the dark calls: a control may change sides, but it can't
//!   stop being tried.
//! - Owed character-levels close only by being checked: the possible count can't fall, so a level
//!   can't leave the owed list by leaving the denominator.
//! - A skip the record doesn't list is lost coverage.
//! - Controls the check can't build a selection for are owed like levels: a control newly not
//!   built fails, and a recorded one closes only by being built, not by leaving the panels' count.
//! - Each failure name's count can't rise, and the sample may only find causes the complete run
//!   recorded.
//!
//! Only the complete run moves the record (`TRY_EVERYTHING_UPDATE=1`), and only when it passes.
//!
//! How each can be fooled, and what stops it:
//! - Failure counts fall if fewer cases run (a narrower selection, a skipped situation, a control
//!   left out). Coverage can't fall in the same record, a new skip fails, and a narrowed run never
//!   writes the record.
//! - A lit control could be made dark to lose its refusals. Its tool is then called for the
//!   character, and committing is a `hidden_capability`.
//! - A failure could be moved to a name nobody watches. Every name counts, `unclassified`
//!   included, and the lint refuses a record with a name the check doesn't know.
//! - A cause could be split or reworded so the old one "goes". Totals are counted per finding,
//!   not per cause, so rewording a cause doesn't lower a total.
//! - Coverage could be padded with trivial cases. Coverage counts what the ruleset and the owner
//!   produce (characters it builds, offers its panels show, owner checks made), not what the
//!   harness chooses to repeat; a pair is an ordered pair of controls that each committed alone,
//!   counted once.
//! - Owed levels could leave the denominator (fewer levels said to be possible). The possible
//!   count can't fall, and the lint checks owed = possible - checked.
//! - A not-built control could vanish from the list because the panel stopped showing it, not
//!   because the check learnt to build it. A recorded one must be either still listed or among
//!   the controls built this run.
//! - The record itself can be edited by hand. It is a reviewed file in the pull request, and the
//!   lint refuses one whose numbers don't add up; a hand edit that adds up is caught only by review.

use crate::common::{read_json, repository};
use crate::report::{not_built_control, PackageReport};
use crate::verdict::Kind;
use serde_json::{json, Value as J};
use std::collections::BTreeSet;

pub const RATCHET_FILE: &str = "crates/sylvia-owner/tests/try_everything/ratchet.json";

pub fn read() -> Result<Option<J>, String> {
    let path = repository().join(RATCHET_FILE);
    if !path.is_file() {
        return Ok(None);
    }
    read_json(&path).map(Some)
}

/// The record of one package's complete run.
pub fn record(report: &PackageReport) -> J {
    let causes: serde_json::Map<String, J> = report
        .causes
        .iter()
        .map(|(kind, list)| (kind.name().to_owned(), json!(list.keys().collect::<Vec<_>>())))
        .collect();
    let checked = report.coverage.character_levels.len();
    json!({
        "coverage": report.coverage.counts(),
        "possible": report.possible,
        "owed": report.possible.saturating_sub(checked),
        "skips": report.skips,
        "not_built": not_built(report),
        "failures": report.totals().iter().map(|(kind, count)| (kind.name().to_owned(), json!(count))).collect::<serde_json::Map<_, _>>(),
        "causes": causes,
    })
}

/// The controls the run couldn't build a selection for.
fn not_built(report: &PackageReport) -> BTreeSet<&str> {
    report.not_built.iter().map(|line| not_built_control(line)).collect()
}

fn number(value: &J, key: &str) -> usize {
    value[key].as_u64().and_then(|n| usize::try_from(n).ok()).unwrap_or(0)
}

/// The count of dark controls' tools called, and the counts of lit controls tried.
const DARK: &str = "dark_controls_called";
const LIT: [&str; 2] = ["owner_checks", "alone"];

/// What a complete run did worse than the record.
pub fn compare_complete(recorded: &J, report: &PackageReport) -> Vec<String> {
    let package = &report.package;
    let mut problems = Vec::new();
    let now = record(report);
    let counts = report.coverage.counts();
    let called = |name: &str| counts.get(name).copied().unwrap_or(0);
    for (name, count) in &counts {
        // A dark control's own count falls when the control lights up; both sums below hold it.
        if name == DARK {
            continue;
        }
        let (mut name, mut count) = (name.clone(), *count);
        let mut before = number(&recorded["coverage"], &name);
        if LIT.contains(&name.as_str()) {
            count += called(DARK);
            before += number(&recorded["coverage"], DARK);
            name = format!("{name} with {DARK}");
        }
        if count < before {
            problems.push(format!("{package}: coverage {name} fell from {before} to {count}"));
        }
    }
    let before = number(recorded, "possible");
    if report.possible < before {
        problems.push(format!(
            "{package}: the character-levels allowed fell from {before} to {}; owed levels close only by being checked",
            report.possible
        ));
    }
    let owed_before = number(recorded, "owed");
    let owed_now = number(&now, "owed");
    if owed_now > owed_before && report.possible <= before {
        problems.push(format!("{package}: owed character-levels rose from {owed_before} to {owed_now}"));
    }
    let known: BTreeSet<&str> =
        recorded["skips"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
    for skip in &report.skips {
        if !known.contains(skip.as_str()) {
            problems.push(format!("{package}: a new skip: {skip}"));
        }
    }
    let owed_controls: BTreeSet<&str> =
        recorded["not_built"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
    let now_not_built = not_built(report);
    for control in &now_not_built {
        if !owed_controls.contains(control) {
            problems.push(format!("{package}: a control newly not built: {control}"));
        }
    }
    for control in &owed_controls {
        if !now_not_built.contains(control) && !report.coverage.controls.contains(*control) {
            problems.push(format!(
                "{package}: {control} was owed as not built and is now neither built nor listed"
            ));
        }
    }
    for (kind, count) in report.totals() {
        let before = number(&recorded["failures"], kind.name());
        if count > before {
            problems.push(format!("{package}: {} rose from {before} to {count}", kind.name()));
        }
    }
    problems
}

/// What a sample run found that the complete run's record doesn't know.
pub fn compare_sample(recorded: &J, report: &PackageReport) -> Vec<String> {
    let mut problems = Vec::new();
    for (kind, list) in &report.causes {
        let known: BTreeSet<&str> =
            recorded["causes"][kind.name()].as_array().into_iter().flatten().filter_map(J::as_str).collect();
        for cause in list.keys() {
            if !known.contains(cause.as_str()) {
                problems.push(format!("{}: a new {} cause: {cause}", report.package, kind.name()));
            }
        }
    }
    let known: BTreeSet<&str> =
        recorded["skips"].as_array().into_iter().flatten().filter_map(J::as_str).collect();
    for skip in &report.skips {
        if !known.contains(skip.as_str()) {
            problems.push(format!("{}: a new skip: {skip}", report.package));
        }
    }
    problems
}

/// The whole file, for the packages run.
pub fn file(reports: &[PackageReport], previous: Option<&J>) -> J {
    let mut packages = previous.and_then(|file| file["packages"].as_object().cloned()).unwrap_or_default();
    for report in reports {
        packages.insert(report.package.clone(), record(report));
    }
    json!({
        "format": 1,
        "about": "The try-everything check's ratchet (crates/sylvia-owner/tests/try_everything/ratchet.rs). Coverage can't fall (a control may go from lit to dark, but not untried), possible character-levels can't fall (owed levels close only by being checked), a skip the record doesn't list fails, failure counts can't rise, and a sample may only find causes recorded here. Only the complete run with TRY_EVERYTHING_UPDATE=1 moves it, and only when it passes; raising a failure count is a hand edit a reviewer sees.",
        "failure_names": Kind::ALL.iter().map(|kind| kind.name()).collect::<Vec<_>>(),
        "packages": packages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Coverage;

    fn report(lit: usize, dark: usize) -> PackageReport {
        PackageReport {
            package: "example.rowing".into(),
            coverage: Coverage { checked: lit, alone: lit, dark_called: dark, ..Coverage::default() },
            ..PackageReport::default()
        }
    }

    #[test]
    fn a_control_may_change_between_lit_and_dark_but_not_stop_being_tried() {
        let recorded = record(&report(10, 4));
        assert_eq!(compare_complete(&recorded, &report(7, 7)), Vec::<String>::new());
        assert_eq!(compare_complete(&recorded, &report(12, 2)), Vec::<String>::new());
        assert_eq!(
            compare_complete(&recorded, &report(7, 6)),
            [
                "example.rowing: coverage alone with dark_controls_called fell from 14 to 13",
                "example.rowing: coverage owner_checks with dark_controls_called fell from 14 to 13",
            ]
        );
    }
}
