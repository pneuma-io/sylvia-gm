//! What a caller whose answers were refused reads: what is wrong, then every choice still open
//! and what each allows, in the names the action's `picks` takes. A Game Master that calls with no
//! picks at all can answer everything in its next call.
//!
//! A choice's answer can open further choices, so each option of an open choice that something
//! else depends on is tried, and what it opens is listed under it (`if class is fighter`). Choices
//! that several options open alike are listed once. An answer that can rule out an option of another
//! open choice is named, since the lists can't show it.

use super::{format, Character, Finding, OfferedChoice, OfferedOption, Rules, Stage, Walk};
use serde_json::json;
use sylvia_base::Json;
use sylvia_engine::expr::Dict;
use sylvia_engine::ruleset::character_building::{Choice, PICKS};

/// The most lines a refusal carries (the domain keeps 64), and the longest one.
const MOST_LINES: usize = 62;
const LONGEST_LINE: usize = 480;

/// A choice still to answer.
#[derive(Debug, Clone, PartialEq)]
struct Open {
    /// The answers it depends on: a choice, and the options of it that open this one.
    under: Vec<(String, Vec<String>)>,
    choice: OfferedChoice,
}

impl Rules {
    /// What a caller whose `picks` are refused is told: the problem, then every choice still open
    /// and what each allows, one line at a time. Empty when `apply` takes them.
    pub fn refusal(&self, stage: Stage, character: &Character, picks: &Json, campaign: &Json) -> Vec<String> {
        match self.checked(stage, character, picks, campaign) {
            Ok(_) => Vec::new(),
            Err(findings) => self.guide(stage, character, picks, campaign, &findings),
        }
    }

    /// The lines of a refusal for `findings`. The first is a whole sentence a player can read.
    pub(super) fn guide(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
        findings: &[Finding],
    ) -> Vec<String> {
        let (Some(scope), offer) = self.open(stage, character, campaign) else {
            return findings.iter().map(|finding| line(&finding.reason)).collect();
        };
        let picks = if picks.is_object() { picks.clone() } else { json!({}) };
        let base = self.walk_open(stage, scope.clone(), &picks, &mut Vec::new());
        if stage == Stage::BetweenLevels && base.offered.is_empty() {
            return findings.iter().map(|finding| line(&finding.reason)).collect();
        }
        let named = |key: &str| base.offered.iter().find(|choice| choice.key() == key);
        let label = |key: &str| named(key).map_or_else(|| key.to_owned(), |choice| choice.label.clone());
        let wrong: Vec<&Finding> =
            findings.iter().filter(|finding| finding.code != "choice_missing").collect();
        let missing: Vec<String> = findings
            .iter()
            .filter(|finding| finding.code == "choice_missing")
            .filter_map(|finding| finding.choice.as_deref().map(label))
            .collect();
        let mut lines = Vec::new();
        match wrong.first().map(|finding| (finding, finding.choice.as_deref())) {
            Some((finding, Some(choice))) if label(choice) != choice => {
                lines.push(line(&format!("{}: {}", label(choice), finding.reason)));
            }
            Some((finding, _)) => lines.push(line(&finding.reason)),
            None => lines.push(line(&format!("Still to choose: {}.", missing.join(", ")))),
        }
        for finding in &wrong {
            let choice = finding.choice.as_deref().unwrap_or(PICKS);
            lines.push(line(&format!("{choice}, given {}: {}", finding.given, finding.reason)));
        }
        let (open, all) = self.still_open(stage, character, &scope, &picks, &base);
        lines.push(line(&format!(
            "Give every answer together in input '{PICKS}', keyed by choice id. The open choices are:"
        )));
        if open.iter().any(|open| open.choice.row.is_some()) {
            lines.push(line(
                "A dotted name is a mapping: the answer to a.b goes in as {\"a\": {\"b\": answer}}.",
            ));
        }
        let mut told = all;
        for open in &open {
            let more = open.lines();
            if lines.len() + more.len() > MOST_LINES {
                told = false;
                break;
            }
            lines.extend(more);
        }
        for (choice, other) in self.answered_together(stage, &open) {
            if lines.len() < MOST_LINES {
                lines.push(line(&format!("What {choice} allows depends on the answer to {other}.")));
            }
        }
        if !told {
            lines.push(line(
                "More choices follow from the ones above. Answer those first to see what they open.",
            ));
        }
        debug_assert!(offer.open);
        lines
    }

    /// The choices with no allowed answer yet, each followed by the ones its options open, and
    /// whether that is all of them.
    fn still_open(
        &self,
        stage: Stage,
        character: &Character,
        scope: &Dict,
        picks: &Json,
        base: &Walk,
    ) -> (Vec<Open>, bool) {
        let mut search =
            Search { rules: self, stage, character, scope, leads: self.leading_choices(stage), found: 0 };
        let open = search.under(picks, base);
        (open, search.found <= MOST_LINES)
    }

    /// The flow's choices, those under another included.
    fn flat_choices(&self, stage: Stage) -> Vec<&Choice> {
        fn all<'a>(choices: &'a [Choice], out: &mut Vec<&'a Choice>) {
            for choice in choices {
                out.push(choice);
                all(&choice.then, out);
            }
        }
        let mut choices = Vec::new();
        all(self.flow(stage).map_or(&[][..], |flow| &flow.choices), &mut choices);
        choices
    }

    /// The ids of the choices whose answer another choice depends on: it is asked under a `one`, or
    /// reads it. A `many` leads only to a choice that its answer opens (`when`, `each`).
    fn leading_choices(&self, stage: Stage) -> Vec<String> {
        let choices = self.flat_choices(stage);
        let opened_by = |id: &str, choice: &Choice| {
            choice.when.iter().any(|when| mentions(when, id))
                || choice.each.iter().any(|each| mentions(&each.from, id))
        };
        let read_by = |id: &str, choice: &Choice| {
            [&choice.points, &choice.values].into_iter().flatten().any(|text| mentions(text, id))
                || choice.count.iter().any(|count| mentions(&count.min, id) || mentions(&count.max, id))
                || choice.options.iter().any(|options| {
                    mentions(&options.from, id)
                        || options.needs.iter().any(|needs| mentions(needs, id))
                        || options.requires.iter().any(|required| mentions(&required.condition, id))
                })
        };
        choices
            .iter()
            .filter(|choice| {
                let mut others = choices.iter().filter(|other| other.id != choice.id);
                match choice.pick {
                    format::Pick::One if choice.each.is_none() => {
                        !choice.then.is_empty()
                            || others.any(|other| opened_by(&choice.id, other) || read_by(&choice.id, other))
                    }
                    format::Pick::Many => others.any(|other| opened_by(&choice.id, other)),
                    _ => false,
                }
            })
            .map(|choice| choice.id.clone())
            .collect()
    }

    /// Each open choice that refuses an option because of the answer to another open `many`, and
    /// that other.
    fn answered_together(&self, stage: Stage, open: &[Open]) -> Vec<(String, String)> {
        let asked = |id: &str| open.iter().any(|open| open.choice.id == id && !open.choice.optional());
        let choices = self.flat_choices(stage);
        let several: Vec<&str> = choices
            .iter()
            .filter(|choice| choice.pick == format::Pick::Many && asked(&choice.id))
            .map(|choice| choice.id.as_str())
            .collect();
        let mut out = Vec::new();
        for choice in choices.iter().filter(|choice| asked(&choice.id)) {
            let requires = choice.options.iter().flat_map(|options| &options.requires);
            let conditions: Vec<&String> = requires.map(|required| &required.condition).collect();
            for other in several.iter().filter(|other| **other != choice.id) {
                if conditions.iter().any(|condition| mentions(condition, other)) {
                    out.push((choice.id.clone(), (*other).to_owned()));
                }
            }
        }
        out
    }
}

/// Whether an expression reads the answer to `id`, as `pick.<id>` or `chosen.<id>`.
fn mentions(text: &str, id: &str) -> bool {
    [format!("pick.{id}"), format!("chosen.{id}")].iter().any(|name| {
        text.match_indices(name.as_str()).any(|(at, _)| {
            !text[at + name.len()..].starts_with(|next: char| next.is_ascii_alphanumeric() || next == '_')
        })
    })
}

/// The search for what each option opens.
struct Search<'a> {
    rules: &'a Rules,
    stage: Stage,
    character: &'a Character,
    scope: &'a Dict,
    leads: Vec<String>,
    /// How many choices were found; past [`MOST_LINES`] no further option is tried.
    found: usize,
}

/// What `walk` offers and has no answer for. A list with nothing left on it has nothing to answer.
fn unanswered(walk: &Walk) -> impl Iterator<Item = &OfferedChoice> {
    walk.offered.iter().filter(|choice| !choice.nothing_left() && !walk.answered.contains(&choice.key()))
}

impl Search<'_> {
    /// The choices `walk` offers that `picks` doesn't answer, each with what its options open.
    fn under(&mut self, picks: &Json, walk: &Walk) -> Vec<Open> {
        self.each_with_followers(picks, walk, &unanswered(walk).collect::<Vec<_>>())
    }

    fn each_with_followers(&mut self, picks: &Json, walk: &Walk, choices: &[&OfferedChoice]) -> Vec<Open> {
        let mut out = Vec::new();
        for choice in choices {
            self.found += 1;
            out.push(Open { under: Vec::new(), choice: (*choice).clone() });
            // A list of several isn't tried: its answers are too many to go through.
            let single = choice.pick == "one" || choice.count == Some((1, 1));
            if !single || !self.leads.contains(&choice.id) {
                continue;
            }
            // What each option opens, options that open the same things together.
            let mut followers: Vec<Open> = Vec::new();
            // First the ones the character has already, so that their lines are never the ones
            // left out.
            let (held, new): (Vec<&OfferedOption>, Vec<&OfferedOption>) = choice
                .options
                .iter()
                .filter(|option| option.available)
                .partition(|option| self.character.holds(&option.id));
            for option in held.into_iter().chain(new) {
                if self.found > MOST_LINES {
                    break;
                }
                let mut with = picks.clone();
                let id = Json::from(option.id.as_str());
                let answer = if choice.pick == "one" { id } else { json!([id]) };
                match &choice.row {
                    None => with[choice.id.as_str()] = answer,
                    Some(row) => {
                        if !with[choice.id.as_str()].is_object() {
                            with[choice.id.as_str()] = json!({});
                        }
                        with[choice.id.as_str()][row.as_str()] = answer;
                    }
                }
                let next = self.rules.walk_open(self.stage, self.scope.clone(), &with, &mut Vec::new());
                let opened: Vec<&OfferedChoice> = unanswered(&next)
                    .filter(|offered| !walk.offered.iter().any(|known| known.key() == offered.key()))
                    .collect();
                let before = self.found;
                for open in self.each_with_followers(&with, &next, &opened) {
                    let same = followers.iter_mut().find(|known| {
                        known.under.get(1..) == Some(&open.under[..])
                            && asks(&known.choice) == asks(&open.choice)
                    });
                    match same {
                        Some(known) => {
                            known.under[0].1.push(option.id.clone());
                            self.found = self.found.saturating_sub(1).max(before);
                        }
                        None => {
                            let mut under = vec![(choice.key(), vec![option.id.clone()])];
                            under.extend(open.under);
                            followers.push(Open { under, choice: open.choice });
                        }
                    }
                }
            }
            out.extend(followers);
        }
        out
    }
}

/// What a caller reads of `choice` itself, whatever opened it.
fn asks(choice: &OfferedChoice) -> Vec<String> {
    Open { under: Vec::new(), choice: choice.clone() }.lines()
}

impl Open {
    /// This choice in as many lines as its options need.
    fn lines(&self) -> Vec<String> {
        let key = self.choice.key();
        let when: Vec<String> = self
            .under
            .iter()
            .map(|(choice, options)| format!("{choice} is {}", options.join(" or ")))
            .collect();
        let head = match when.as_slice() {
            [] => key,
            when => format!("If {}, {key}", when.join(" and ")),
        };
        let choice = &self.choice;
        let how = match choice.pick {
            "many" if choice.optional() => {
                format!("optional, a list of at most {} of", choice.count.map_or(1, |(_, max)| max))
            }
            "many" => {
                let (min, max) = choice.count.unwrap_or((1, 1));
                let count = if min == max { min.to_string() } else { format!("{min} to {max}") };
                format!("a list of {count} of")
            }
            "allocate" => format!(
                "a mapping from option to points that spends exactly {}, over",
                choice.points.unwrap_or_default()
            ),
            "assign" => format!(
                "a mapping that gives each option one of {}, each used once, for",
                Json::Array(choice.values.clone().unwrap_or_default())
            ),
            "text" => {
                return vec![line(&format!(
                    "{head}: the player's own words, at most {} characters.",
                    choice.max_length.unwrap_or(format::TEXT_LIMIT)
                ))]
            }
            _ => "one of".into(),
        };
        let mut lines = Vec::new();
        let mut current = format!("{head}: {how} ");
        let mut fresh = true;
        for option in choice.options.iter().filter(|option| option.available) {
            let named = named(option);
            if !fresh && current.chars().count() + named.chars().count() + 2 > LONGEST_LINE {
                current.push(',');
                lines.push(line(&current));
                current = format!("{head}, more: ");
                fresh = true;
            }
            if !fresh {
                current.push_str(", ");
            }
            current.push_str(&named);
            fresh = false;
        }
        current.push('.');
        lines.push(line(&current));
        lines
    }
}

/// An option as the answer names it, with its label when that says more than the id.
fn named(option: &OfferedOption) -> String {
    let plain = |text: &str| {
        text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect::<String>()
    };
    let mut out = option.id.clone();
    if plain(&option.label) != plain(&option.id) {
        out.push_str(&format!(" ({})", option.label));
    }
    if let Some(max) = option.max {
        out.push_str(&format!(" at most {max}"));
    }
    if !option.needs.is_empty() {
        out.push_str(&format!(" with {}", option.needs.join(" and ")));
    }
    out
}

/// `text` as one line a refusal or a question may carry: no control characters, and at most 500 characters.
pub(super) fn line(text: &str) -> String {
    let flat: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let flat = flat.trim();
    if flat.chars().count() <= 500 {
        return flat.to_owned();
    }
    let cut: String = flat.chars().take(499).collect();
    format!("{}…", cut.trim_end())
}

impl Character {
    /// Whether the sheet or the state names `id` anywhere.
    fn holds(&self, id: &str) -> bool {
        fn within(value: &Json, id: &str) -> bool {
            match value {
                Json::String(text) => text == id,
                Json::Array(items) => items.iter().any(|item| within(item, id)),
                Json::Object(fields) => fields.iter().any(|(key, value)| key == id || within(value, id)),
                _ => false,
            }
        }
        within(&self.data, id) || within(&self.state, id)
    }
}
