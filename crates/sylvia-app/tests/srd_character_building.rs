//! SRD Lite's characters through the one path (`sylvia_app::character_building`): levels drawn at
//! random from what each level offers, applied, and counted by how they ended.

use std::collections::BTreeMap;

use serde_json::json;
use sylvia_app::character_building::{Character, OfferedChoice, Rules, Stage};
use sylvia_app::initial_character_state::{
    initialize_campaign_character_state, materialize_initial_character_state,
};
use sylvia_base::Json;
use sylvia_domain::package_library::{manifest_from_record, ParticipantArtifactDeclaration};

const PACKAGE: &str = "sylvia.srd-lite.bg3";

fn repository(path: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path)
}

fn read_json(path: &str) -> Json {
    serde_json::from_str(&std::fs::read_to_string(repository(path)).unwrap()).unwrap()
}

struct Srd {
    rules: Rules,
    declaration: ParticipantArtifactDeclaration,
}

fn srd() -> Srd {
    let record = read_json("rulesets/srd-lite/package-record.json");
    let manifest = manifest_from_record(&record, None).unwrap();
    let mut declaration =
        manifest.participant_artifacts.iter().find(|item| item.kind == "player_character").unwrap().clone();
    // The character's state as the package source declares it; the record copies it at a bump.
    let content = read_json("rulesets/srd-lite/content/character-creation-state.json");
    declaration.entity_state_schema = content["entity_state_schema"].as_object().cloned();
    declaration.initial_state_calculations = content["initial_state_calculations"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|c| c.as_object().cloned())
        .collect();
    declaration.initial_state_validation = content["initial_state_validation"].as_object().cloned();
    let runtime = std::fs::read(repository("rulesets/srd-lite/runtime/ruleset.yaml")).unwrap();
    let rules = match Rules::load(PACKAGE, runtime.as_slice(), Some(&declaration)) {
        Ok(rules) => rules,
        Err(unavailable) => panic!("SRD Lite's character_building doesn't load: {unavailable:#?}"),
    };
    Srd { rules, declaration }
}

/// A campaign that awards levels by milestone, up to 20.
fn campaign() -> Json {
    json!({"advancement": {"method": "milestone", "starting_level": 1, "maximum_level": 20,
                           "recipients": "per_character"}})
}

/// Every level-1 character SRD Lite ships, as a campaign holds it: its state materialized by the
/// Ruleset, then initialized for the campaign.
fn level_one_characters(srd: &Srd) -> Vec<(String, Character)> {
    let starters = read_json("app-data/campaign/srd-starters.json");
    let declaration = &srd.declaration;
    let schema = declaration.entity_state_schema.clone().unwrap();
    let calculations: Vec<Json> =
        declaration.initial_state_calculations.iter().cloned().map(Json::Object).collect();
    let validation = declaration.initial_state_validation.clone().map(Json::Object);
    starters
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            let state = materialize_initial_character_state(
                &row["participant"],
                row["entity_state"].as_object().unwrap(),
                &schema,
                &calculations,
                validation.as_ref(),
                None,
            )
            .unwrap();
            let state = initialize_campaign_character_state(
                &row["participant"],
                &state,
                declaration,
                &campaign(),
                None,
            )
            .unwrap();
            let mut character = srd.rules.blank_character();
            character.data = row["participant"].clone();
            character.state = Json::Object(state);
            (row["id"].as_str().unwrap().to_owned(), character)
        })
        .collect()
}

/// splitmix64: the fuzz's own seeded draws, so a failure replays.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }

    fn take<T: Clone>(&mut self, items: &[T], count: usize) -> Vec<T> {
        let mut pool = items.to_vec();
        let mut out = Vec::new();
        while out.len() < count && !pool.is_empty() {
            out.push(pool.remove(self.below(pool.len())));
        }
        out
    }
}

/// How one drawn level ended.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Outcome {
    Applied,
    /// Applied, with the Ruleset defects the path reported (a choice nothing could answer is
    /// left out and reported, and the level goes ahead).
    AppliedWithDefects(String),
    /// The offer closed; its reason.
    Closed(String),
    /// The drawn classes left nothing to pick for this choice (the draw's limit, not the path's).
    NothingToDraw(String),
    /// The answers passed the check, and the Ruleset's tool refused them anyway.
    CheckedThenRefused,
    /// Anything else the path refused, by finding code.
    Refused(String),
}

/// A choice's answer in `picks`: under its id, or a repeated choice's row under `<id>.<row>`.
fn answer_of<'a>(picks: &'a Json, choice: &OfferedChoice) -> Option<&'a Json> {
    let given = picks.get(&choice.id)?;
    match &choice.row {
        None => Some(given),
        Some(row) => given.get(row),
    }
}

fn set_answer(picks: &mut Json, choice: &OfferedChoice, answer: Json) {
    match &choice.row {
        None => picks[&choice.id] = answer,
        Some(row) => {
            if picks.get(&choice.id).is_none() {
                picks[&choice.id] = json!({});
            }
            picks[&choice.id][row] = answer;
        }
    }
}

/// Answers every choice the offer reaches, drawn at random from what it offers; the `class`
/// choice only from `classes`.
fn draw_answers(
    srd: &Srd,
    character: &Character,
    draw: &mut Draw,
    classes: &[&str],
) -> Result<Json, Outcome> {
    let mut picks = json!({});
    loop {
        let offer = srd.rules.offer(Stage::Advancement, character, &picks, &campaign());
        if !offer.open {
            return Err(Outcome::Closed(offer.reason.unwrap_or_default()));
        }
        let Some(choice) = offer.choices.iter().find(|choice| answer_of(&picks, choice).is_none()) else {
            return Ok(picks);
        };
        let answer = draw_answer(srd, character, &picks, choice, draw, classes)
            .ok_or_else(|| Outcome::NothingToDraw(choice.id.clone()))?;
        set_answer(&mut picks, choice, answer);
    }
}

fn draw_answer(
    srd: &Srd,
    character: &Character,
    picks: &Json,
    choice: &OfferedChoice,
    draw: &mut Draw,
    classes: &[&str],
) -> Option<Json> {
    let available: Vec<&str> = choice
        .options
        .iter()
        .filter(|option| option.available)
        .filter(|option| choice.parent.is_some() || classes.contains(&option.id.as_str()))
        .map(|option| option.id.as_str())
        .collect();
    match choice.pick {
        "one" => (!available.is_empty()).then(|| json!(available[draw.below(available.len())])),
        "many" => {
            let (min, max) = choice.count.unwrap_or((1, 1));
            let size = min + draw.below((max - min + 1).max(1) as usize) as i64;
            (available.len() as i64 >= size).then(|| json!(draw.take(&available, size as usize)))
        }
        "allocate" => {
            // A point may cost more than one; a candidate is kept when the check finds nothing
            // wrong with this choice.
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
                let target = 1 + draw.below(points.max(1) as usize);
                for _ in 0..target {
                    let open: Vec<&(&str, i64)> =
                        room.iter().filter(|(id, max)| spread.get(id).copied().unwrap_or(0) < *max).collect();
                    if open.is_empty() {
                        break;
                    }
                    let (id, _) = open[draw.below(open.len())];
                    *spread.entry(id).or_insert(0) += 1;
                }
                let candidate = json!(spread);
                let mut trial = picks.clone();
                trial[&choice.id] = candidate.clone();
                let findings = srd.rules.check(Stage::Advancement, character, &trial, &campaign());
                if !findings.iter().any(|finding| finding.choice.as_deref() == Some(choice.key().as_str())) {
                    return Some(candidate);
                }
            }
            None
        }
        _ => None,
    }
}

/// One drawn level: answers drawn from the offer, then applied.
fn draw_level(
    srd: &Srd,
    character: &Character,
    draw: &mut Draw,
    classes: &[&str],
    seed: &str,
) -> (Outcome, Option<Character>) {
    let picks = match draw_answers(srd, character, draw, classes) {
        Ok(picks) => picks,
        Err(outcome) => return (outcome, None),
    };
    match srd.rules.apply(Stage::Advancement, character, &picks, &campaign(), seed) {
        Ok(applied) => {
            let outcome = if applied.defects.is_empty() {
                Outcome::Applied
            } else {
                let codes: Vec<String> = applied
                    .defects
                    .iter()
                    .map(|finding| format!("{}:{}", finding.code, finding.choice.as_deref().unwrap_or("-")))
                    .collect();
                Outcome::AppliedWithDefects(codes.join(","))
            };
            (outcome, Some(applied.character))
        }
        Err(refusal) => {
            let codes: Vec<&str> = refusal.findings.iter().map(|finding| finding.code).collect();
            let outcome = if codes.contains(&"checked_then_refused") {
                Outcome::CheckedThenRefused
            } else {
                Outcome::Refused(codes.join(","))
            };
            eprintln!(
                "{outcome:?} at level {}: picks {picks}\n  {:#?}",
                character.data["level"], refusal.findings
            );
            (outcome, None)
        }
    }
}

/// What play leaves in a character's state that its schema doesn't declare: tools write in
/// play without a schema check, and placement adds fields of its own. A level answers only for
/// what it writes, so none of this may stop one.
fn played(character: &mut Character, draw: &mut Draw) {
    for index in 0..1 + draw.below(4) {
        let value = match draw.below(4) {
            0 => json!(draw.below(100)),
            1 => json!(format!("left by play {index}")),
            2 => json!({"x": draw.below(30), "y": draw.below(30)}),
            _ => json!([draw.below(10), {"nested": true}]),
        };
        character.state[format!("play_residue_{index}")] = value;
    }
}

/// Levels every SRD Lite level-1 character from 2 to 20, each level's class drawn from
/// `classes` (mostly one it has, sometimes another) and every pick at random; `runs` times over.
/// A third start from a state play has left fields in ([`played`]). Counts each outcome.
fn fuzz(classes: &[&str], runs: u64, seed: u64) -> BTreeMap<Outcome, usize> {
    let srd = srd();
    let starts = level_one_characters(&srd);
    let mut counts = BTreeMap::new();
    let mut draw = Draw(seed);
    for run in 0..runs {
        for (id, start) in &starts {
            let mut character = start.clone();
            if draw.below(3) == 0 {
                played(&mut character, &mut draw);
            }
            for level in 2..=20 {
                character.state["advancement_target"] = json!(level);
                let held: Vec<&str> = character.data["classes"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|class| class["id"].as_str())
                    .filter(|class| classes.contains(class))
                    .collect();
                let pool: Vec<&str> =
                    if !held.is_empty() && draw.below(5) > 0 { held } else { classes.to_vec() };
                let seed = format!("{run}-{id}-{level}");
                let (mut outcome, mut next) = draw_level(&srd, &character, &mut draw, &pool, &seed);
                if next.is_none() && pool.len() < classes.len() {
                    // The drawn class can't be taken now: count that, then draw from them all.
                    *counts.entry(outcome).or_insert(0) += 1;
                    (outcome, next) =
                        draw_level(&srd, &character, &mut draw, classes, &format!("{seed}-again"));
                }
                *counts.entry(outcome).or_insert(0) += 1;
                match next {
                    Some(next) => character = next,
                    None => break,
                }
            }
        }
    }
    counts
}

/// The classes whose every level the path covers so far.
const WITHOUT_SPELLS: [&str; 4] = ["barbarian", "fighter", "monk", "rogue"];

#[test]
fn levels_drawn_from_the_offer_apply_without_spells() {
    let counts = fuzz(&WITHOUT_SPELLS, 1, 0x5eed);
    eprintln!("{counts:#?}");
    let refused: usize = counts
        .iter()
        .filter(|(outcome, _)| matches!(outcome, Outcome::CheckedThenRefused | Outcome::Refused(_)))
        .map(|(_, count)| count)
        .sum();
    assert_eq!(refused, 0, "{counts:#?}");
}

#[test]
#[ignore = "exploration: SRD_FUZZ_RUNS and SRD_FUZZ_SEED"]
fn fuzz_counts() {
    let runs = std::env::var("SRD_FUZZ_RUNS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let seed = std::env::var("SRD_FUZZ_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let counts = fuzz(&WITHOUT_SPELLS, runs, seed);
    println!("{counts:#?}");
}
