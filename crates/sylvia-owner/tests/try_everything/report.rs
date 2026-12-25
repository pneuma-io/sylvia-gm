//! What a run found, gathered per package: counts by character, level, situation and failure
//! name; each failure name's distinct causes once, with one shrunk example kept as a vector;
//! what the check could and couldn't do; and the character-levels it still owes.

use crate::verdict::Kind;
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// Where a finding happened.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub character: String,
    pub level: i64,
    pub situation: String,
}

/// One failure.
#[derive(Debug, Clone)]
pub struct Finding {
    pub kind: Kind,
    pub cause: String,
    /// The control (`surface/action`) or step that showed it.
    pub control: String,
    pub detail: String,
    /// The case that reproduces it.
    pub vector: J,
    /// Whether the case had more than one step, so shrinking may help.
    pub steps: usize,
    /// Whether it came from one offer run on its own (or the check before any run).
    pub alone: bool,
}

/// One distinct cause of one failure name.
#[derive(Debug, Clone, Default)]
pub struct Cause {
    pub count: usize,
    pub controls: BTreeSet<String>,
    pub places: BTreeSet<String>,
    /// The same places, for the ratchet to tell which character-levels a cause was found at.
    pub found_at: BTreeSet<Place>,
    pub example: J,
    pub example_steps: usize,
    pub detail: String,
}

/// What the check tried, counted so it can't quietly shrink.
#[derive(Debug, Clone, Default)]
pub struct Coverage {
    pub characters: BTreeSet<String>,
    /// The character-levels played: every situation was set up and tried at them.
    pub character_levels: BTreeSet<(String, i64)>,
    /// The character-levels the package's character rules built and checked.
    pub levels_built: BTreeSet<(String, i64)>,
    /// Level-ups tried from the state a fight left (the after-the-fight situation).
    pub after_fight_level_ups: usize,
    pub situations: BTreeSet<String>,
    pub offers: usize,
    pub checked: usize,
    pub alone: usize,
    pub pairs: usize,
    pub sequences: usize,
    pub dark_called: usize,
    pub texts: usize,
    /// The controls (`surface/action`) the check built at least one selection for.
    pub controls: BTreeSet<String>,
}

impl Coverage {
    pub fn add(&mut self, other: &Coverage) {
        self.characters.extend(other.characters.iter().cloned());
        self.character_levels.extend(other.character_levels.iter().cloned());
        self.levels_built.extend(other.levels_built.iter().cloned());
        self.after_fight_level_ups += other.after_fight_level_ups;
        self.situations.extend(other.situations.iter().cloned());
        self.offers += other.offers;
        self.checked += other.checked;
        self.alone += other.alone;
        self.pairs += other.pairs;
        self.sequences += other.sequences;
        self.dark_called += other.dark_called;
        self.texts += other.texts;
        self.controls.extend(other.controls.iter().cloned());
    }

    /// The counts the ratchet keeps.
    pub fn counts(&self) -> BTreeMap<String, usize> {
        [
            ("characters", self.characters.len()),
            ("character_levels_checked", self.character_levels.len()),
            ("character_levels_built", self.levels_built.len()),
            ("after_fight_level_ups", self.after_fight_level_ups),
            ("situations", self.situations.len()),
            ("offers", self.offers),
            ("owner_checks", self.checked),
            ("alone", self.alone),
            ("pairs", self.pairs),
            ("sequences", self.sequences),
            ("dark_controls_called", self.dark_called),
            ("player_texts", self.texts),
        ]
        .into_iter()
        .map(|(name, count)| (name.to_owned(), count))
        .collect()
    }
}

/// One package's results.
/// The control (`surface/action`) a not-built line names.
pub fn not_built_control(line: &str) -> &str {
    line.split_once(": not built").map_or(line, |(control, _)| control)
}

#[derive(Debug, Clone, Default)]
pub struct PackageReport {
    pub package: String,
    /// Every character-level the ruleset allows, for the characters the source knows.
    pub possible: usize,
    /// Character-levels allowed but not checked.
    pub owed: Vec<String>,
    /// The starting characters' levels.
    pub starting: BTreeSet<(String, i64)>,
    /// What the check couldn't do, each said once.
    pub skips: BTreeSet<String>,
    pub not_built: BTreeSet<String>,
    pub notes: Vec<String>,
    pub coverage: Coverage,
    pub counts: BTreeMap<(Place, Kind), usize>,
    /// The part of `counts` from offers run on their own.
    pub alone_counts: BTreeMap<(Place, Kind), usize>,
    pub causes: BTreeMap<Kind, BTreeMap<String, Cause>>,
    pub seconds: f64,
}

impl PackageReport {
    pub fn add_finding(&mut self, place: &Place, finding: Finding) {
        *self.counts.entry((place.clone(), finding.kind)).or_default() += 1;
        if finding.alone {
            *self.alone_counts.entry((place.clone(), finding.kind)).or_default() += 1;
        }
        let entry = self.causes.entry(finding.kind).or_default().entry(finding.cause.clone()).or_default();
        entry.count += 1;
        entry.controls.insert(finding.control.clone());
        entry.places.insert(format!("{} level {} {}", place.character, place.level, place.situation));
        entry.found_at.insert(place.clone());
        // The smallest example seen stands for the cause.
        if entry.example.is_null() || finding.steps < entry.example_steps {
            entry.example = finding.vector;
            entry.example_steps = finding.steps;
            entry.detail = finding.detail;
        }
    }

    pub fn totals(&self) -> BTreeMap<Kind, usize> {
        let mut totals: BTreeMap<Kind, usize> = Kind::ALL.iter().map(|kind| (*kind, 0)).collect();
        for ((_, kind), count) in &self.counts {
            *totals.entry(*kind).or_default() += count;
        }
        totals
    }

    /// The first line of the report: the character-levels not checked (nobody played there),
    /// and how many the character rules built.
    pub fn owed_line(&self) -> String {
        let built = self.coverage.levels_built.len();
        let line = self.unplayed_line();
        if built == 0 {
            return line;
        }
        format!("{line} The character rules built {built} of the {}.", self.possible)
    }

    fn unplayed_line(&self) -> String {
        if self.possible == 0 {
            return format!(
                "{}: no character could be built, so no character-level was checked.",
                self.package
            );
        }
        if self.owed.is_empty() {
            return format!(
                "{}: every character-level the ruleset allows was checked ({}).",
                self.package, self.possible
            );
        }
        let levels: BTreeSet<i64> = self
            .owed
            .iter()
            .filter_map(|owed| owed.rsplit(' ').next().and_then(|level| level.parse().ok()))
            .collect();
        let range = match (levels.first(), levels.last()) {
            (Some(low), Some(high)) if low != high => format!("levels {low} to {high}"),
            (Some(level), _) => format!("level {level}"),
            _ => "levels".into(),
        };
        format!(
            "{}: {range} not checked: {} of {} character-levels.",
            self.package,
            self.owed.len(),
            self.possible
        )
    }

    pub fn to_json(&self) -> J {
        let counts: Vec<J> = self
            .counts
            .iter()
            .map(|((place, kind), count)| {
                let alone = self.alone_counts.get(&(place.clone(), *kind)).copied().unwrap_or(0);
                json!({"character": place.character, "level": place.level, "situation": place.situation,
                       "kind": kind.name(), "count": count, "alone": alone})
            })
            .collect();
        let causes: serde_json::Map<String, J> = self
            .causes
            .iter()
            .map(|(kind, list)| {
                let list: Vec<J> = list
                    .iter()
                    .map(|(cause, found)| {
                        json!({"cause": cause, "count": found.count, "controls": found.controls,
                               "places": found.places.len(), "detail": found.detail, "vector": found.example})
                    })
                    .collect();
                (kind.name().to_owned(), J::Array(list))
            })
            .collect();
        json!({
            "package": self.package,
            "owed_line": self.owed_line(),
            "possible": self.possible,
            "owed": self.owed.len(),
            "skips": self.skips,
            "not_built": self.not_built,
            "notes": self.notes,
            "coverage": self.coverage.counts(),
            "totals": self.totals().iter().map(|(kind, count)| (kind.name().to_owned(), json!(count))).collect::<serde_json::Map<_, _>>(),
            "counts": counts,
            "causes": causes,
            "seconds": self.seconds,
        })
    }

    pub fn to_markdown(&self) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "## {}\n\n**{}**\n", self.package, self.owed_line());
        let _ = writeln!(out, "Run time: {:.0} s.\n", self.seconds);
        let _ = writeln!(out, "### Coverage\n");
        for (name, count) in self.coverage.counts() {
            let _ = writeln!(out, "- {name}: {count}");
        }
        let _ = writeln!(out, "\n### What it couldn't do\n");
        if self.skips.is_empty() && self.not_built.is_empty() && self.notes.is_empty() {
            let _ = writeln!(out, "- nothing skipped");
        }
        for line in self.notes.iter().chain(&self.skips).chain(&self.not_built) {
            let _ = writeln!(out, "- {line}");
        }
        let _ = writeln!(out, "\n### Failures\n");
        let totals = self.totals();
        for (kind, count) in &totals {
            let _ = writeln!(
                out,
                "- `{}`: {count} ({} distinct causes)",
                kind.name(),
                self.causes.get(kind).map_or(0, |c| c.len())
            );
        }
        let _ = writeln!(out, "\n### By character, level and situation\n");
        let kinds: Vec<Kind> = Kind::ALL.to_vec();
        let _ = writeln!(
            out,
            "| character | level | situation | {} |\n|---|---|---|{}",
            kinds.iter().map(|kind| kind.name()).collect::<Vec<_>>().join(" | "),
            "---|".repeat(kinds.len())
        );
        let places: BTreeSet<&Place> = self.counts.keys().map(|(place, _)| place).collect();
        for place in places {
            let cells: Vec<String> = kinds
                .iter()
                .map(|kind| self.counts.get(&(place.clone(), *kind)).copied().unwrap_or(0).to_string())
                .collect();
            let _ = writeln!(
                out,
                "| {} | {} | {} | {} |",
                place.character,
                place.level,
                place.situation,
                cells.join(" | ")
            );
        }
        let _ = writeln!(out, "\n### Distinct causes\n");
        for (kind, list) in &self.causes {
            let _ = writeln!(out, "#### `{}` ({} causes)\n", kind.name(), list.len());
            let mut ordered: Vec<(&String, &Cause)> = list.iter().collect();
            ordered.sort_by(|a, b| b.1.count.cmp(&a.1.count).then(a.0.cmp(b.0)));
            for (cause, found) in ordered {
                let _ = writeln!(
                    out,
                    "- **{}** × {} ({} controls, {} places)\n  - vector: `{}`",
                    cause,
                    found.count,
                    found.controls.len(),
                    found.places.len(),
                    found.example
                );
            }
            let _ = writeln!(out);
        }
        out
    }
}
