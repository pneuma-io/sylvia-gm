//! Characters above their starting level, built by the package's own character rules
//! (`character_building`, through `sylvia_app::character_building::Rules`): each starting
//! character goes up one level at a time, every pick drawn, seeded, from what the rules offer it.
//!
//! - A pick repeats the answer the same choice got at the level before, when the offer still
//!   allows it, four times in five; at the first level built, a single pick takes an option the
//!   sheet already holds (an id among its texts or keys) four times in five; otherwise it is
//!   drawn from the options on offer. Advancement stays mostly on one path, with a turn now and
//!   then, whatever the rules call their choices.
//! - Each level is classed under the check's failure names: answers drawn from the offer that the
//!   rules' own check refuses are `offered_refused`; a refusal after that check passed is
//!   `checked_then_refused`; offer text that shows engine words is `engine_words`. Defects that
//!   never refuse (a choice nothing could answer, a wording defect) are counted in the notes.
//! - A choice no answer fits is the rules' fault and an `offered_refused`: a total no spread of
//!   the points on offer meets (200 tried), or values that don't match the options they go on.
//! - A level the offer closes (its own reason), or one the draw doesn't know how to answer, ends
//!   that character's climb; every level above it stays owed.
//! - Every level's picks, and the level each climb reached, are printed with the seed, so a
//!   failure is rebuilt from the log alone.
//!
//! - Each level is answered once more by a reader who calls with no picks and knows only what the
//!   refusal says ([`crate::refusals`]). Answers the rules don't take are `offered_refused`.
//!
//! Each level is earned first, by the award the rules declare (`advancement.earned`), in the
//! campaign the package's own `state` example describes.

use crate::report::{Finding, Place};
use crate::verdict::{cause, engine_words, Kind};
use crate::Seeded;
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};
use sylvia_app::character_building::{
    Character as Sheet, Offer, OfferedChoice, Refusal, Rules, Stage, UNANSWERABLE,
};

/// The situation name a levelling finding is reported under.
pub const LEVELLING: &str = "levelling";

/// The package's rules, and the campaign its characters climb in.
pub struct Levelling {
    pub package: String,
    pub rules: Rules,
    /// The campaign's state, as the rules read it (`campaign`).
    pub campaign: J,
}

/// How one level went.
pub enum Step {
    /// The level applied: the character it made, the picks, and the defects that didn't refuse.
    Applied { character: Box<Sheet>, level: i64, picks: J, defects: Vec<String> },
    /// The offer is closed, with the rules' reason (the highest level, say).
    Closed(String),
    /// The draw doesn't know how to answer a choice: the check's limit.
    Undrawn(String),
    /// The rules refused the level: a failure, already in the findings.
    Failed,
}

/// One choice's draw.
enum Drawn {
    Answer(J),
    /// The rules refused every answer tried: the last one, and what they said of it.
    Refused(J, String),
    /// Nothing the draw knows how to answer.
    Nothing,
}

/// One character's climb.
#[derive(Default)]
pub struct Climb {
    /// The characters it made, by level, with their picks.
    pub levels: Vec<(i64, Sheet, J)>,
    /// The highest level the rules allow it.
    pub maximum: Option<i64>,
    pub findings: Vec<(Place, Finding)>,
    /// Why it stopped below its highest level, if it did.
    pub stopped: Option<String>,
    /// Defects that didn't refuse, counted by `code choice`.
    pub defects: BTreeMap<String, usize>,
}

impl Levelling {
    /// Climbs from `start` (at `level`) to the highest level the rules allow, one level at a time.
    pub fn climb(&self, label: &str, start: &Sheet, level: i64, seed: u64) -> Climb {
        let mut climb = Climb::default();
        let mut seeded = Seeded::new(seed, &format!("{}/{label}/levels", self.package));
        let mut character = start.clone();
        let mut previous = json!({});
        let mut at = level;
        loop {
            let offer = self.rules.offer(Stage::Advancement, &character, &json!({}), &self.campaign);
            climb.maximum = climb.maximum.or(offer.maximum_level);
            if !offer.open && offer.maximum_level.is_some_and(|maximum| at >= maximum) {
                break;
            }
            let tag = format!("{}/{label}/{}", self.package, at + 1);
            match self.level(
                &self.campaign,
                &character,
                &previous,
                &mut seeded,
                &tag,
                label,
                &mut climb.findings,
            ) {
                Step::Applied { character: next, level: reached, picks, defects } => {
                    println!("levels: {} {label} seed {seed}: level {reached} picks {picks}", self.package);
                    for defect in defects {
                        *climb.defects.entry(defect).or_default() += 1;
                    }
                    climb.levels.push((reached, (*next).clone(), picks.clone()));
                    character = *next;
                    previous = picks;
                    at = reached;
                }
                Step::Closed(reason) => {
                    climb.stopped = Some(format!("level {}: closed: {reason}", at + 1));
                    break;
                }
                Step::Undrawn(choice) => {
                    climb.stopped = Some(format!("level {}: the draw found no answer for {choice}", at + 1));
                    break;
                }
                Step::Failed => {
                    climb.stopped = Some(format!("level {}: refused", at + 1));
                    break;
                }
            }
        }
        println!(
            "levels: {} {label} seed {seed}: reached level {at} of {}{}",
            self.package,
            climb.maximum.map_or("?".to_owned(), |maximum| maximum.to_string()),
            climb.stopped.as_ref().map_or(String::new(), |stopped| format!(", stopped at {stopped}"))
        );
        climb
    }

    /// One level for `character` in `campaign`: earned, picks drawn from the offer, then applied.
    /// Findings go to `findings`, placed at the level tried under [`LEVELLING`].
    #[expect(
        clippy::too_many_arguments,
        reason = "one level's inputs; the after-fight level-up passes its own campaign"
    )]
    pub fn level(
        &self,
        campaign: &J,
        character: &Sheet,
        previous: &J,
        seeded: &mut Seeded,
        tag: &str,
        label: &str,
        findings: &mut Vec<(Place, Finding)>,
    ) -> Step {
        let next_level = self.rules.offer(Stage::Advancement, character, &json!({}), campaign).next_level;
        let place = Place {
            character: label.to_owned(),
            level: next_level.unwrap_or(0),
            situation: LEVELLING.to_owned(),
        };
        let mut picks = json!({});
        let earned = match self.rules.earn(character, campaign) {
            Ok(earned) => earned,
            Err(refusal) => {
                findings.push((
                    place.clone(),
                    finding(&self.package, &place, Kind::OfferedRefused, &refused(&refusal), &picks, tag),
                ));
                return Step::Failed;
            }
        };
        let character = &earned;
        let mut read = BTreeSet::new();
        loop {
            let offer = self.rules.offer(Stage::Advancement, character, &picks, campaign);
            for text in player_texts(&offer) {
                if engine_words(&text) && read.insert(text.clone()) {
                    findings.push((
                        place.clone(),
                        finding(&self.package, &place, Kind::EngineWords, &text, &picks, tag),
                    ));
                }
            }
            // A choice whose values don't match its options can never be answered, whatever the
            // character has: the rules' mistake. (One with nothing left to pick may be no mistake,
            // and is counted as a defect.)
            for defect in offer.findings.iter().filter(|found| found.code == UNANSWERABLE) {
                let id = defect.choice.as_deref().unwrap_or_default().split('.').next().unwrap_or_default();
                if self.assigns(id) && read.insert(defect.reason.clone()) {
                    let text = format!("{}: {}", defect.code, defect.reason);
                    findings.push((
                        place.clone(),
                        finding(&self.package, &place, Kind::OfferedRefused, &text, &picks, tag),
                    ));
                }
            }
            if !offer.open {
                return Step::Closed(offer.reason.unwrap_or_default());
            }
            let Some(choice) = offer.choices.iter().find(|choice| answer(&picks, choice).is_none()) else {
                break;
            };
            match self.draw(campaign, character, &picks, choice, previous, seeded) {
                Drawn::Answer(drawn) => set(&mut picks, choice, drawn),
                Drawn::Refused(given, why) => {
                    set(&mut picks, choice, given);
                    findings.push((
                        place.clone(),
                        finding(&self.package, &place, Kind::OfferedRefused, &why, &picks, tag),
                    ));
                    return Step::Failed;
                }
                Drawn::Nothing => return Step::Undrawn(choice.key()),
            }
        }
        let refusing: Vec<_> = self
            .rules
            .check(Stage::Advancement, character, &picks, campaign)
            .into_iter()
            .filter(|found| found.refuses())
            .collect();
        if let Some(first) = refusing.first() {
            let text = format!("{}: {}", first.code, first.reason);
            findings.push((
                place.clone(),
                finding(&self.package, &place, Kind::OfferedRefused, &text, &picks, tag),
            ));
            return Step::Failed;
        }
        if let Some(text) = crate::refusals::unanswerable(&self.rules, character, campaign) {
            findings.push((
                place.clone(),
                finding(&self.package, &place, Kind::OfferedRefused, &text, &json!({}), tag),
            ));
        }
        match self.rules.apply(Stage::Advancement, character, &picks, campaign, tag) {
            Ok(applied) => Step::Applied {
                level: applied.level.unwrap_or(place.level),
                character: Box::new(applied.character),
                picks,
                defects: applied
                    .defects
                    .iter()
                    .map(|defect| format!("{} {}", defect.code, defect.choice.as_deref().unwrap_or("-")))
                    .collect(),
            },
            Err(refusal) => {
                findings.push((
                    place.clone(),
                    finding(&self.package, &place, Kind::CheckedThenRefused, &refused(&refusal), &picks, tag),
                ));
                Step::Failed
            }
        }
    }

    /// An answer for `choice` drawn from what it offers: the last level's answer to the same
    /// choice four times in five when the offer still allows it, otherwise a fresh draw. A fresh
    /// draw isn't asked about first, so a wrong offer shows when the level is checked; only an
    /// allocation is, since most random spreads miss its total.
    fn draw(
        &self,
        campaign: &J,
        character: &Sheet,
        picks: &J,
        choice: &OfferedChoice,
        previous: &J,
        seeded: &mut Seeded,
    ) -> Drawn {
        let available: Vec<&str> = choice
            .options
            .iter()
            .filter(|option| option.available)
            .map(|option| option.id.as_str())
            .collect();
        if let Some(again) = answer(previous, choice) {
            if seeded.below(5) > 0 && self.takes(campaign, character, picks, choice, again) {
                return Drawn::Answer(again.clone());
            }
        } else if choice.pick == "one" {
            let held: Vec<&str> = available.iter().copied().filter(|id| on_sheet(character, id)).collect();
            if !held.is_empty() && seeded.below(5) > 0 {
                let again = json!(held[seeded.below(held.len())]);
                if self.takes(campaign, character, picks, choice, &again) {
                    return Drawn::Answer(again);
                }
            }
        }
        let drawn = match choice.pick {
            "one" => (!available.is_empty()).then(|| json!(available[seeded.below(available.len())])),
            "many" => {
                let (min, max) = choice.count.unwrap_or((1, 1));
                let max = max.min(i64::try_from(available.len()).unwrap_or(i64::MAX));
                if max < min || min < 0 {
                    return Drawn::Nothing;
                }
                let size = min
                    + i64::try_from(seeded.below(usize::try_from(max - min + 1).unwrap_or(1))).unwrap_or(0);
                Some(json!(together(seeded, choice, usize::try_from(size).unwrap_or(0))))
            }
            "allocate" => {
                // A point may cost more than one: a spread is kept when the rules find nothing
                // wrong with this choice's answer. When they refuse every one, that is theirs.
                let mut refused = Drawn::Nothing;
                let points = choice.points.unwrap_or(0);
                let room: Vec<(&str, i64)> = choice
                    .options
                    .iter()
                    .filter(|option| option.available)
                    .map(|option| (option.id.as_str(), option.max.unwrap_or(points)))
                    .filter(|(_, max)| *max > 0)
                    .collect();
                for _ in 0..200 {
                    let mut spread: BTreeMap<&str, i64> = BTreeMap::new();
                    for _ in 0..=seeded.below(usize::try_from(points.max(1)).unwrap_or(1)) {
                        let open: Vec<&(&str, i64)> = room
                            .iter()
                            .filter(|(id, max)| spread.get(id).copied().unwrap_or(0) < *max)
                            .collect();
                        if open.is_empty() {
                            break;
                        }
                        let (id, _) = open[seeded.below(open.len())];
                        *spread.entry(id).or_insert(0) += 1;
                    }
                    let candidate = json!(spread);
                    match self.refusal(campaign, character, picks, choice, &candidate) {
                        None => return Drawn::Answer(candidate),
                        Some(why) => refused = Drawn::Refused(candidate, why),
                    }
                }
                return refused;
            }
            "assign" => {
                let values = choice.values.clone().unwrap_or_default();
                let mut options = available.clone();
                seeded.shuffle(&mut options);
                (options.len() == values.len())
                    .then(|| J::Object(options.iter().map(|id| (*id).to_owned()).zip(values).collect()))
            }
            "text" => {
                let text = format!("Drawn {}", seeded.below(1000));
                Some(json!(text.chars().take(choice.max_length.unwrap_or(40).max(1)).collect::<String>()))
            }
            _ => None,
        };
        drawn.map_or(Drawn::Nothing, Drawn::Answer)
    }

    /// Whether the rules take `given` for `choice`, with the picks so far.
    fn takes(&self, campaign: &J, character: &Sheet, picks: &J, choice: &OfferedChoice, given: &J) -> bool {
        self.refusal(campaign, character, picks, choice, given).is_none()
    }

    /// What the rules say against `given` for `choice`, with the picks so far.
    fn refusal(
        &self,
        campaign: &J,
        character: &Sheet,
        picks: &J,
        choice: &OfferedChoice,
        given: &J,
    ) -> Option<String> {
        let mut trial = picks.clone();
        set(&mut trial, choice, given.clone());
        let key = choice.key();
        self.rules
            .check(Stage::Advancement, character, &trial, campaign)
            .iter()
            .find(|found| found.refuses() && found.choice.as_deref() == Some(key.as_str()))
            .map(|found| format!("{}: {}", found.code, found.reason))
    }

    /// Whether the choice `id` places a list of values, one on each option.
    fn assigns(&self, id: &str) -> bool {
        let choices = self.rules.declaration().all_choices();
        choices
            .iter()
            .any(|(flow, choice)| *flow == "advancement" && choice.id == id && choice.pick.name() == "assign")
    }
}

/// The text a player reads on the offer: its reason when closed, and each choice's label, its
/// options' labels and details, and why an option is unavailable.
fn player_texts(offer: &Offer) -> Vec<String> {
    let mut texts: Vec<String> = offer.reason.iter().cloned().collect();
    for choice in &offer.choices {
        texts.push(choice.label.clone());
        for option in &choice.options {
            texts.push(option.label.clone());
            texts.extend(option.detail.iter().cloned());
            texts.extend(option.reason.iter().cloned());
        }
    }
    texts
}

/// A choice's answer in `picks`: under its id, or a repeated choice's row under `<id>.<row>`.
fn answer<'a>(picks: &'a J, choice: &OfferedChoice) -> Option<&'a J> {
    let given = picks.get(&choice.id)?;
    match &choice.row {
        None => Some(given),
        Some(row) => given.get(row),
    }
}

fn set(picks: &mut J, choice: &OfferedChoice, given: J) {
    match &choice.row {
        None => picks[&choice.id] = given,
        Some(row) => {
            if picks.get(&choice.id).and_then(J::as_object).is_none() {
                picks[&choice.id] = json!({});
            }
            picks[&choice.id][row] = given;
        }
    }
}

/// Whether the character already has `id`, on the sheet or in its live state.
pub fn on_sheet(Sheet { data, state, .. }: &Sheet, id: &str) -> bool {
    holds(data, id) || holds(state, id)
}

/// Whether `id` is among `value`'s texts or keys, however deep.
fn holds(value: &J, id: &str) -> bool {
    match value {
        J::String(text) => text == id,
        J::Array(items) => items.iter().any(|item| holds(item, id)),
        J::Object(fields) => fields.iter().any(|(key, field)| key == id || holds(field, id)),
        _ => false,
    }
}

/// `count` of `choice`'s options, drawn without repeats, each with the ones it needs. One that has
/// no room for what it needs is left out.
fn together<'a>(seeded: &mut Seeded, choice: &'a OfferedChoice, count: usize) -> Vec<&'a str> {
    let mut pool: Vec<_> = choice.options.iter().filter(|option| option.available).collect();
    let mut out: Vec<&str> = Vec::new();
    while out.len() < count && !pool.is_empty() {
        let mut group = vec![pool.remove(seeded.below(pool.len()))];
        let mut next = 0;
        while let Some(option) = group.get(next).copied() {
            for need in &option.needs {
                let had = out.contains(&need.as_str()) || group.iter().any(|known| known.id == *need);
                if let Some(needed) = choice.options.iter().find(|other| other.id == *need && !had) {
                    group.push(needed);
                }
            }
            next += 1;
        }
        if out.len() + group.len() <= count {
            pool.retain(|option| !group.iter().any(|taken| taken.id == option.id));
            out.extend(group.iter().map(|option| option.id.as_str()));
        }
    }
    out
}

/// A refusal's first finding, as a cause.
fn refused(refusal: &Refusal) -> String {
    refusal
        .findings
        .first()
        .map_or_else(|| "refused".to_owned(), |first| format!("{}: {}", first.code, first.reason))
}

fn finding(package: &str, place: &Place, kind: Kind, text: &str, picks: &J, tag: &str) -> Finding {
    let cause = cause(text);
    Finding {
        kind,
        vector: json!({"package": package, "character": place.character, "level": place.level,
                       "situation": place.situation, "seed": tag, "picks": picks,
                       "expect": {"kind": kind.name(), "cause": cause}}),
        cause,
        control: "(level-up)".into(),
        detail: format!("picks {picks}: {text}"),
        steps: 0,
        alone: true,
    }
}

#[cfg(test)]
mod tests {
    //! The level builder on a made-up ruleset: climbers who take a path at every rank and, at
    //! some ranks, knacks from tables repeated over their rows.

    use super::*;

    const RUNTIME: &str = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.climbers}
definitions:
  paths:
  - {id: stone, name: Stone path}
  - {id: river, name: River path}
  ranks:
  - {}
  - {}
  - {knacks: [{id: hands, label: Hand knacks, choose: 1, options: [knots, herbs]}]}
  - {}
  - knacks:
    - {id: hands, label: Hand knacks, choose: 1, options: [knots, herbs]}
    - {id: eyes, label: Eye knacks, choose: 2, options: [tracks, stars, weather]}
  - {}
character_building:
  participant_kind: climber
  advancement:
    level: state.rank
    maximum_level: '5'
    requires:
    - condition: state.due != null and state.due >= next_level
      reason: 'Rank {next_level} hasn''t been earned yet.'
    earned:
    - set: {field: due, value: next_level}
    choices:
    - id: path
      label: Path
      pick: one
      options: {from: definitions.paths, label: option.name}
    - id: knack
      label: Knacks
      label_from: item.label
      pick: many
      each: {from: 'definitions.ranks[next_level].knacks', id: item.id}
      count: {min: item.choose, max: item.choose}
      options: {from: item.options, label: option.id}
    apply: climb
tools:
  climb:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    effects:
    - set: {field: _next, value: character_state.rank + 1}
    - set: {field: character_state.rank, value: _next}
    - set: {field: _paths, value: character_state.paths}
    - list_push: {list: _paths, value: picks.path}
    - set: {field: character_state.paths, value: _paths}
    - condition: picks.knack != null
      on_true: [{set: {field: character_state.knacks, value: picks.knack}}]
      on_false: []
    - publish: {fields: {rank: _next}}
";

    fn levelling(runtime: &str) -> Levelling {
        Levelling {
            package: "practice.climbers".into(),
            rules: Rules::load("practice.climbers", runtime.as_bytes(), None)
                .expect("the made-up rules load"),
            campaign: json!({}),
        }
    }

    fn start() -> Sheet {
        Sheet {
            kind: "climber".into(),
            schema_id: String::new(),
            data: json!({"name": "Wren"}),
            state: json!({"rank": 1, "paths": []}),
        }
    }

    #[test]
    fn a_climb_reaches_the_highest_level_answering_every_row_and_repeats_with_its_seed() {
        let levelling = levelling(RUNTIME);
        let climb = levelling.climb("wren", &start(), 1, 7);
        assert_eq!(climb.maximum, Some(5));
        assert_eq!(climb.stopped, None);
        assert!(climb.findings.is_empty());
        let levels: Vec<i64> = climb.levels.iter().map(|(level, _, _)| *level).collect();
        assert_eq!(levels, [2, 3, 4, 5]);
        // Rank 4 asks two rows of knacks, each answered on its own with its own count.
        let (_, rank_four, picks) = &climb.levels[2];
        assert_eq!(picks["knack"]["hands"].as_array().map(Vec::len), Some(1));
        assert_eq!(picks["knack"]["eyes"].as_array().map(Vec::len), Some(2));
        assert_eq!(rank_four.state["knacks"], picks["knack"]);
        assert_eq!(climb.levels[3].1.state["paths"].as_array().map(Vec::len), Some(4));
        let again = levelling.climb("wren", &start(), 1, 7);
        let picks =
            |climb: &Climb| climb.levels.iter().map(|(_, _, picks)| picks.clone()).collect::<Vec<_>>();
        assert_eq!(picks(&again), picks(&climb));
    }

    /// With no earlier answer to repeat, a single pick mostly takes what the sheet holds.
    #[test]
    fn the_first_level_mostly_keeps_to_the_path_the_sheet_holds() {
        let levelling = levelling(RUNTIME);
        let mut sheet = start();
        sheet.state["paths"] = json!(["river"]);
        let kept = (0..40)
            .filter(|seed| {
                let climb = levelling.climb("wren", &sheet, 1, *seed);
                climb.levels[0].2["path"] == "river"
            })
            .count();
        assert!(kept >= 28, "the held path was taken {kept} times in 40");
    }

    /// Points no spread can spend exactly, and three values for two options: no answer fits
    /// either, and both are the rules' to mend.
    #[test]
    fn a_choice_no_answer_fits_is_offered_refused_in_the_rules_words() {
        let refused = |choice: &str| {
            let runtime = RUNTIME.replace("definitions:\n", "definitions:\n  paces: [1, 2, 3]\n").replace(
                "    choices:\n    - id: path\n",
                &format!("    choices:\n{choice}    - id: path\n"),
            );
            let climb = levelling(&runtime).climb("wren", &start(), 1, 7);
            let kinds: BTreeSet<&str> = climb.findings.iter().map(|(_, found)| found.kind.name()).collect();
            assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["offered_refused"]);
            (climb.findings[0].1.cause.clone(), climb.findings[0].1.vector["picks"].clone(), climb.stopped)
        };
        let (cause, picks, stopped) = refused(
            "    - id: pack\n      label: Pack\n      pick: allocate\n      points: '3'\n      options: {from: definitions.paths, label: option.name, cost: 'amount * 2'}\n",
        );
        assert!(cause.starts_with("allocation_total: "), "{cause}");
        assert!(picks["pack"].as_object().is_some(), "the last spread tried is kept: {picks}");
        assert_eq!(stopped.as_deref(), Some("level 2: refused"));
        // The path leaves this one out and the level goes on, so the climb does too.
        let (cause, _, stopped) = refused(
            "    - id: pace\n      label: Pace\n      pick: assign\n      values: definitions.paces\n      options: {from: definitions.paths, label: option.name}\n",
        );
        assert!(cause.starts_with("choice_unanswerable: "), "{cause}");
        assert!(cause.contains("values to place on"), "{cause}");
        assert_eq!(stopped, None);
    }

    #[test]
    fn a_level_no_award_opens_ends_the_climb_with_the_rules_reason_and_is_no_failure() {
        let runtime = RUNTIME.replace("    earned:\n    - set: {field: due, value: next_level}\n", "");
        assert_ne!(runtime, RUNTIME);
        let climb = levelling(&runtime).climb("wren", &start(), 1, 7);
        assert!(climb.levels.is_empty());
        assert!(climb.findings.is_empty());
        assert_eq!(climb.stopped.as_deref(), Some("level 2: closed: Rank 2 hasn't been earned yet."));
    }

    #[test]
    fn an_award_the_rules_cannot_make_is_offered_refused_at_the_level_it_was_for() {
        let runtime =
            RUNTIME.replace("{field: due, value: next_level}", "{field: due, value: state.toll + 1}");
        assert_ne!(runtime, RUNTIME);
        let climb = levelling(&runtime).climb("wren", &start(), 1, 7);
        assert_eq!(climb.findings.len(), 1);
        let (place, found) = &climb.findings[0];
        assert_eq!((found.kind, place.level), (Kind::OfferedRefused, 2));
        assert!(found.cause.starts_with("ruleset_award: "), "{}", found.cause);
        assert_eq!(climb.stopped.as_deref(), Some("level 2: refused"));
    }

    #[test]
    fn a_level_the_rules_refuse_after_their_own_check_is_checked_then_refused_where_it_was_tried() {
        // The apply tool needs a campaign value nobody gave.
        let runtime = RUNTIME.replace(
            "    - {name: character_state, resolve: entity}\n    effects:",
            "    - {name: character_state, resolve: entity}\n    - {name: toll, type: integer, from_state: state.toll}\n    effects:",
        );
        let climb = levelling(&runtime).climb("wren", &start(), 1, 7);
        assert!(climb.levels.is_empty());
        let kinds: Vec<(Kind, i64, &str)> = climb
            .findings
            .iter()
            .map(|(place, finding)| (finding.kind, place.level, place.situation.as_str()))
            .collect();
        assert_eq!(kinds, [(Kind::CheckedThenRefused, 2, LEVELLING)]);
        assert_eq!(climb.stopped.as_deref(), Some("level 2: refused"));
    }

    #[test]
    fn engine_words_in_the_offer_are_found_once_per_level() {
        let runtime = RUNTIME.replace("      label: Path\n", "      label: path_taken\n");
        let climb = levelling(&runtime).climb("wren", &start(), 1, 7);
        let words: Vec<(Kind, i64)> = climb
            .findings
            .iter()
            .filter(|(_, finding)| finding.kind == Kind::EngineWords)
            .map(|(place, finding)| (finding.kind, place.level))
            .collect();
        assert_eq!(
            words,
            [(Kind::EngineWords, 2), (Kind::EngineWords, 3), (Kind::EngineWords, 4), (Kind::EngineWords, 5)]
        );
        assert_eq!(climb.levels.len(), 4, "a wording defect doesn't stop a level");
    }
}
