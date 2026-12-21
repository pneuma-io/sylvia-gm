//! The check's ratchet, in `ratchet.json` beside it, which `cargo xtask ratchet` also reads.
//!
//! - Coverage can't fall: characters, character-levels checked, situations, offers, owner
//!   checks, alone runs, pairs, sequences, dark controls called, player texts read.
//! - Owed character-levels close only by being checked: the possible count can't fall, so a level
//!   can't leave the owed list by leaving the denominator.
//! - A skip the record doesn't list is lost coverage.
//! - Controls the check can't build a selection for are owed like levels: a control newly not
//!   built fails, and a recorded one closes only by being built, not by leaving the panels' count.
//! - Each failure name's count can't rise, and the sample may only find causes the complete run
//!   recorded at the character-levels it covers: those it played (`played`) and, for a level-up,
//!   those its character rules built (`built_to`, each character's highest level built). A new
//!   cause found only at a level the record doesn't cover is reported, not a failure.
//!
//! Only the complete run moves the record (`TRY_EVERYTHING_UPDATE=1`), and only when it passes.
//!
//! How each can be fooled, and what stops it:
//! - Failure counts fall if fewer cases run (a narrower selection, a skipped situation, a control
//!   left out). Coverage can't fall in the same record, a new skip fails, and a narrowed run never
//!   writes the record.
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
use crate::levels::LEVELLING;
use crate::report::{not_built_control, PackageReport, Place};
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
    let played: Vec<String> = report
        .coverage
        .character_levels
        .iter()
        .map(|(label, level)| format!("{label} level {level}"))
        .collect();
    let mut built_to = serde_json::Map::new();
    for (label, level) in &report.coverage.levels_built {
        let highest = built_to.get(label).and_then(J::as_i64).unwrap_or(0);
        built_to.insert(label.clone(), json!(highest.max(*level)));
    }
    json!({
        "coverage": report.coverage.counts(),
        "played": played,
        "built_to": built_to,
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

/// What a complete run did worse than the record.
pub fn compare_complete(recorded: &J, report: &PackageReport) -> Vec<String> {
    let package = &report.package;
    let mut problems = Vec::new();
    let now = record(report);
    for (name, count) in report.coverage.counts() {
        let before = number(&recorded["coverage"], &name);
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

/// Whether the record covers `place`: a level-up at a level its rules built, anything else at
/// a character-level it played. A record from before levels were played lists none, and covers
/// the starting levels (`starting`), which were all it played.
fn covers(recorded: &J, place: &Place, starting: &BTreeSet<(String, i64)>) -> bool {
    if place.situation == LEVELLING {
        return recorded["built_to"][&place.character].as_i64().is_some_and(|highest| place.level <= highest);
    }
    match recorded["played"].as_array() {
        Some(played) => played.iter().any(|entry| {
            entry.as_str() == Some(format!("{} level {}", place.character, place.level).as_str())
        }),
        None => starting.contains(&(place.character.clone(), place.level)),
    }
}

/// What a sample run found that the complete run's record doesn't know: the problems, and the
/// new causes found only at character-levels the record doesn't cover, which are reported.
pub fn compare_sample(
    recorded: &J,
    report: &PackageReport,
    starting: &BTreeSet<(String, i64)>,
) -> (Vec<String>, Vec<String>) {
    let mut problems = Vec::new();
    let mut reported = Vec::new();
    for (kind, list) in &report.causes {
        let known: BTreeSet<&str> =
            recorded["causes"][kind.name()].as_array().into_iter().flatten().filter_map(J::as_str).collect();
        for (cause, found) in list {
            if known.contains(cause.as_str()) {
                continue;
            }
            let line = format!("{}: a new {} cause: {cause}", report.package, kind.name());
            if found.found_at.iter().any(|place| covers(recorded, place, starting)) {
                problems.push(line);
            } else {
                let places: Vec<&str> = found.places.iter().map(String::as_str).collect();
                reported.push(format!("{line} (only where the record doesn't reach: {})", places.join(", ")));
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
    (problems, reported)
}

/// The whole file, for the packages run.
pub fn file(reports: &[PackageReport], previous: Option<&J>) -> J {
    let mut packages = previous.and_then(|file| file["packages"].as_object().cloned()).unwrap_or_default();
    for report in reports {
        packages.insert(report.package.clone(), record(report));
    }
    json!({
        "format": 1,
        "about": "The try-everything check's ratchet (crates/sylvia-owner/tests/try_everything/ratchet.rs). Coverage can't fall, possible character-levels can't fall (owed levels close only by being played), a skip the record doesn't list fails, failure counts can't rise, and a sample may only find causes recorded here at the character-levels this record covers (played, and for a level-up built_to); one found only elsewhere is reported. Only the complete run with TRY_EVERYTHING_UPDATE=1 moves it, and only when it passes; raising a failure count is a hand edit a reviewer sees.",
        "failure_names": Kind::ALL.iter().map(|kind| kind.name()).collect::<Vec<_>>(),
        "packages": packages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::Finding;

    fn found(report: &mut PackageReport, character: &str, level: i64, situation: &str, cause: &str) {
        let place = Place { character: character.into(), level, situation: situation.into() };
        report.add_finding(
            &place,
            Finding {
                kind: Kind::CheckedThenRefused,
                vector: json!({}),
                cause: cause.into(),
                control: "(level-up)".into(),
                detail: String::new(),
                steps: 0,
                alone: true,
            },
        );
    }

    /// A new cause fails where the record covers it and is reported where it doesn't: a level-up
    /// by the levels the record built, anything else by the character-levels it played.
    #[test]
    fn a_new_cause_fails_only_where_the_record_covers_it() {
        let starting = BTreeSet::from([("hero".to_owned(), 1)]);
        let recorded = json!({"causes": {}, "skips": [], "played": ["hero level 1", "hero level 7"],
                              "built_to": {"hero": 4}});
        let compare = |character: &str, level: i64, situation: &str| {
            let mut report = PackageReport { package: "practice".into(), ..PackageReport::default() };
            found(&mut report, character, level, situation, "a cause");
            let (problems, reported) = compare_sample(&recorded, &report, &starting);
            (problems.len(), reported.len())
        };
        assert_eq!(compare("hero", 4, LEVELLING), (1, 0), "a level-up the record built to");
        assert_eq!(compare("hero", 5, LEVELLING), (0, 1), "a level-up past what the record built");
        assert_eq!(compare("hero", 7, "after_fight"), (1, 0), "a character-level the record played");
        assert_eq!(compare("hero", 2, "after_fight"), (0, 1), "a character-level it didn't play");
        assert_eq!(compare("ally", 1, LEVELLING), (0, 1), "a character the record never built");
        let old = json!({"causes": {}, "skips": []});
        let mut report = PackageReport { package: "practice".into(), ..PackageReport::default() };
        found(&mut report, "hero", 2, LEVELLING, "a cause");
        found(&mut report, "hero", 1, "own_turn_near", "another cause");
        let (problems, reported) = compare_sample(&old, &report, &starting);
        assert_eq!(
            (problems.len(), reported.len()),
            (1, 1),
            "a record from before levels covers the starting levels"
        );
    }
}
