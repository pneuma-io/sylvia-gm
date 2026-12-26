//! The try-everything check. Given a ruleset package and nothing else, it makes the ruleset's
//! characters, puts each in every situation the ruleset's roles allow, and tries everything the
//! player is offered through the real owner: each offer alone, ordered pairs, and seeded
//! sequences, each followed by the player's way out and, where only the Game Master can decide,
//! a stand-in GM. It names every failure (`verdict::Kind`), counts each distinct cause once with a
//! shrunk example kept as a vector, and holds the counts in a ratchet (`ratchet.json`).
//!
//! - `try_everything_sample`: a seeded sample, about ten minutes, for a pull request.
//! - `try_everything_complete`: everything; the only run that moves the ratchet.
//!
//! Levels: every run builds each character up every level its package's character rules allow
//! ([`levels`]), in seconds, and counts those as built. Playing a level takes minutes, so a run
//! plays the starting level of each character it takes, and above it: in the complete run, each
//! character's highest level and `TRY_EVERYTHING_MIDDLE_LEVELS` (1) more drawn from those
//! between; in the sample, one level drawn for one sampled character. A character-level nobody
//! played at is owed. After the fight, the character also levels up once from the state the
//! fight left. A level-up's causes count at the level it builds, so the record covers them
//! where its rules were built to. A level-up's vector keeps its picks and its run's seed;
//! replaying it builds the level again (after the fight, the fight first).
//!
//! Both are `#[ignore]`d in `cargo test`; `docs/rust-port/check.sh` runs them as the parts
//! `try-everything-sample` and `try-everything-complete`. Settings, all optional:
//! `TRY_EVERYTHING_SEED` (check.sh's sample part takes it from the commit under test; the
//! complete run keeps the default, since its sequences are recorded), `TRY_EVERYTHING_WORKERS`, `TRY_EVERYTHING_OUT` (the report folder),
//! `TRY_EVERYTHING_SCRATCH`, `TRY_EVERYTHING_PACKAGES` and `TRY_EVERYTHING_CHARACTERS` (comma
//! lists, to narrow a run by hand; a narrowed run never moves the ratchet),
//! `TRY_EVERYTHING_MIDDLE_LEVELS` (1, complete run only: levels played between the starting and
//! the highest),
//! `TRY_EVERYTHING_SAMPLE_CHARACTERS` (2) and `TRY_EVERYTHING_SAMPLE_PAIRS` (12 per situation):
//! the sample's size; each case costs the owner's queue about ten worker-seconds, so these hold
//! the sample to about ten minutes on eight workers,
//! `TRY_EVERYTHING_TIMING=1` (print where the cases' time went, and what each read of the
//! player's options cost),
//! `TRY_EVERYTHING_CHUNK` (cases per chunk, 32: a situation's cases run in chunks, each on its own
//! copy of the saved campaign, under the worker limit),
//! `TRY_EVERYTHING_UPDATE=1` (record a passing complete run), `TRY_EVERYTHING_REPLAY` (a kept
//! vector, or its file, to run again with a trace), `TRY_EVERYTHING_TRACE_PLAY` (print the timing
//! and state of a play-through's set-up).

mod characters;
mod common;
mod levels;
mod offers;
mod ratchet;
mod report;
mod roles;
mod run;
mod situations;
mod verdict;

use crate::characters::{character_source, Character};
use crate::common::{
    close, gm_call, open, package_value, participant_artifacts, repository, runtime_part, state, GmCall, HERO,
};
use crate::levels::{Levelling, Step};
use crate::offers::{offers, Offer};
use crate::report::{Coverage, Finding, PackageReport, Place};
use crate::roles::{data_file, Roles};
use crate::run::{
    availability, end_turn_lit, end_turn_step, fight_can_end, hero_turn_open, is_end_turn, restore,
    run_queue, way_out, Exit,
};
use crate::situations::{Fixture, Situation};
use crate::verdict::{cause, engine_words, Kind};
use serde_json::{json, Value as J};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_store::StoreHandle;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Sample,
    Complete,
}

#[derive(Debug, Clone)]
struct Config {
    mode: Mode,
    seed: u64,
    workers: usize,
    out: PathBuf,
    scratch: PathBuf,
    update: bool,
    packages: Option<Vec<String>>,
    characters: Option<Vec<String>>,
    /// Sample: how many characters per package, and pairs per situation.
    sample_characters: usize,
    sample_pairs: usize,
    /// Complete: seeded sequences of 3 to 6 per situation.
    sequences: usize,
    /// A kept vector to run again, with a trace, instead of a check.
    replay: Option<J>,
    /// How many cases one chunk runs.
    chunk: usize,
    /// Complete: how many levels between the starting and the highest each character plays at.
    middle_levels: usize,
}

impl Config {
    fn from_env(mode: Mode) -> Config {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let list =
            |name: &str| var(name).map(|value| value.split(',').map(str::trim).map(str::to_owned).collect());
        let number =
            |name: &str, default: usize| var(name).and_then(|value| value.parse().ok()).unwrap_or(default);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let stamp = std::process::id();
        Config {
            mode,
            seed: var("TRY_EVERYTHING_SEED").and_then(|value| value.parse().ok()).unwrap_or(20_261_221),
            workers: number("TRY_EVERYTHING_WORKERS", (cores / 2).max(1)),
            out: var("TRY_EVERYTHING_OUT")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join(format!("sylvia-try-everything-{stamp}"))),
            scratch: var("TRY_EVERYTHING_SCRATCH")
                .map(PathBuf::from)
                .unwrap_or_else(|| std::env::temp_dir().join(format!("sylvia-try-scratch-{stamp}"))),
            update: var("TRY_EVERYTHING_UPDATE").as_deref() == Some("1"),
            packages: list("TRY_EVERYTHING_PACKAGES"),
            characters: list("TRY_EVERYTHING_CHARACTERS"),
            sample_characters: number("TRY_EVERYTHING_SAMPLE_CHARACTERS", 2),
            sample_pairs: number("TRY_EVERYTHING_SAMPLE_PAIRS", 12),
            sequences: number("TRY_EVERYTHING_SEQUENCES", 40),
            chunk: number("TRY_EVERYTHING_CHUNK", 32),
            middle_levels: number("TRY_EVERYTHING_MIDDLE_LEVELS", 1),
            replay: var("TRY_EVERYTHING_REPLAY").map(|value| {
                let text = if value.trim_start().starts_with('{') {
                    value
                } else {
                    std::fs::read_to_string(&value).expect("the vector file reads")
                };
                serde_json::from_str(&text).expect("the vector is JSON")
            }),
        }
        .with_the_vectors_seed()
    }

    /// A vector that names its run's seed replays with it.
    fn with_the_vectors_seed(mut self) -> Config {
        if let Some(seed) = self.replay.as_ref().and_then(|vector| vector["run_seed"].as_u64()) {
            self.seed = seed;
        }
        self
    }

    /// A kept level-up's vector: it is replayed by building the level again, not by steps.
    fn replays_a_level_up(&self) -> bool {
        self.replay.as_ref().is_some_and(|vector| vector.get("picks").is_some())
    }

    fn narrowed(&self) -> bool {
        self.packages.is_some() || self.characters.is_some()
    }
}

/// A small seeded generator (splitmix64), so a seed names a run.
#[derive(Debug, Clone)]
struct Seeded(u64);

impl Seeded {
    fn new(seed: u64, salt: &str) -> Seeded {
        Seeded(salt.bytes().fold(seed ^ 0x9E37_79B9_7F4A_7C15, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3)
        }))
    }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % u64::try_from(n.max(1)).unwrap_or(1)).unwrap_or(0)
    }
    fn shuffle<T>(&mut self, items: &mut [T]) {
        for index in (1..items.len()).rev() {
            items.swap(index, self.below(index + 1));
        }
    }
}

/// A stable short name for a case, so its queue and action ids (and so its dice) repeat.
fn case_id(parts: &[&str]) -> String {
    let hash = parts.iter().fold(0xcbf2_9ce4_8422_2325_u64, |hash, part| {
        part.bytes()
            .chain([0u8])
            .fold(hash, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3))
    });
    format!("q{hash:016x}")
}

/// The levels above the starting ones a run plays, of those the rules built. Complete: each
/// character's highest, and `middle_levels` drawn from the rest. Sample: one level drawn for one
/// of the sampled characters. Seeded only: no level is chosen for what it holds.
fn levels_to_play(
    config: &Config,
    package: &str,
    starting: &[Character],
    built: &[Character],
) -> Vec<Character> {
    let mut seeded = Seeded::new(config.seed, &format!("{package}/levels played"));
    let mut chosen = Vec::new();
    let of = |label: &str| -> Vec<&Character> { built.iter().filter(|level| level.label == label).collect() };
    match config.mode {
        Mode::Complete => {
            for start in starting {
                let mut levels = of(&start.label);
                levels.sort_by_key(|level| level.level);
                let Some(highest) = levels.pop() else { continue };
                chosen.push(highest.clone());
                seeded.shuffle(&mut levels);
                chosen.extend(levels.into_iter().take(config.middle_levels).cloned());
            }
        }
        Mode::Sample => {
            let climbed: Vec<&Character> =
                starting.iter().filter(|start| !of(&start.label).is_empty()).collect();
            if !climbed.is_empty() {
                let levels = of(&climbed[seeded.below(climbed.len())].label);
                chosen.push(levels[seeded.below(levels.len())].clone());
            }
        }
    }
    chosen
}

/// One level-up from the state the fight left: the character's state as the campaign holds it
/// after the fight, in the campaign as it stands then (over the data file's campaign settings).
/// What it finds is placed at the level played, in this situation.
async fn level_up_after_fight(job: &Job, store: &StoreHandle, result: &mut JobResult) {
    let (Some(levelling), Some(hero), Some(place)) = (&job.levelling, &job.hero, result.place.clone()) else {
        return;
    };
    let (_, now) = state(store).await;
    let reference = job.roles.declared.as_ref().map_or(&J::Null, |declared| &declared["actor_entities"]);
    let namespace = reference["namespace"].as_str().unwrap_or(&job.roles.package);
    let entity = reference["key"]
        .as_str()
        .and_then(|key| package_value(&now, namespace, key))
        .and_then(|entities| entities.get(HERO));
    let Some(entity) = entity else {
        println!(
            "levels: {} {} after the fight: the character's state isn't in the campaign",
            job.roles.package, hero.label
        );
        return;
    };
    let mut campaign = levelling.campaign.as_object().cloned().unwrap_or_default();
    let prefix = format!("{namespace}.");
    for (key, value) in &now {
        if let Some(own) = key.strip_prefix(&prefix) {
            campaign.insert(own.to_owned(), value.clone());
        }
    }
    let campaign = J::Object(campaign);
    let mut sheet = hero.sheet();
    sheet.state = entity.clone();
    let due = levelling.due(&sheet, hero.level + 1);
    let tag = format!("{}/{}/{}/after the fight", job.roles.package, hero.label, hero.level);
    let mut seeded = Seeded::new(job.config.seed, &tag);
    let mut found = Vec::new();
    result.coverage.after_fight_level_ups += 1;
    match levelling.level(&campaign, &due, &json!({}), &mut seeded, &tag, &hero.label, &mut found) {
        Step::Applied { level, picks, .. } => {
            println!("levels: {tag} seed {}: level {level} picks {picks}", job.config.seed);
        }
        Step::Closed(reason) => println!("levels: {tag}: closed: {reason}"),
        Step::Undrawn(choice) => println!("levels: {tag}: the draw found no answer for {choice}"),
        Step::Failed => println!("levels: {tag}: refused"),
    }
    // A level-up's causes stay at the level-up's place, where the record's levels built say
    // whether it covers them; the vector replays the fight that came before.
    for (level_up, mut finding) in found {
        finding.vector["situation"] = json!(place.situation);
        finding.vector["level"] = json!(place.level);
        finding.vector["run_seed"] = json!(job.config.seed);
        if job.config.replay.is_some() {
            println!("found {}: {}\n  detail: {}", finding.kind.name(), finding.cause, finding.detail);
        }
        result.level_ups.push((level_up, finding));
    }
}

/// One character in one situation.
struct Job {
    config: Config,
    roles: Arc<Roles>,
    archive: Arc<Vec<u8>>,
    /// The package's character rules, for the level-up after a fight.
    levelling: Option<Arc<Levelling>>,
    hero: Option<Character>,
    ally: Option<Character>,
    situation: Situation,
}

/// What one job found.
#[derive(Default)]
struct JobResult {
    place: Option<Place>,
    findings: Vec<Finding>,
    /// What the level-up after the fight found, at the level-up's place.
    level_ups: Vec<(Place, Finding)>,
    coverage: Coverage,
    skips: BTreeSet<String>,
    not_built: BTreeSet<String>,
}

struct Context<'a> {
    job: &'a Job,
    store: &'a StoreHandle,
    fixture: &'a Fixture,
    surfaces: Vec<J>,
    place: Place,
}

impl Context<'_> {
    fn vector(&self, steps: &[&Offer], kind: Kind, cause: &str) -> J {
        json!({
            "package": self.job.roles.package,
            "character": self.place.character,
            "level": self.place.level,
            "situation": self.job.situation.key(),
            "steps": steps.iter().map(|offer| json!({"surface": offer.surface, "action": offer.action, "selection": offer.selection})).collect::<Vec<_>>(),
            "expect": {"kind": kind.name(), "cause": cause},
        })
    }

    fn finding(&self, kind: Kind, text: &str, control: &str, steps: &[&Offer], detail: String) -> Finding {
        let cause = cause(text);
        let alone = steps.len() <= 1;
        Finding {
            kind,
            vector: self.vector(steps, kind, &cause),
            cause,
            control: control.to_owned(),
            detail,
            steps: steps.len(),
            alone,
        }
    }
}

/// What a case is asked to compare: the owner's verdict for an offer run alone.
#[derive(Clone, Copy)]
enum Checked<'a> {
    Alone(&'a (bool, String)),
    Several,
}

/// Runs `steps` as one queue (then End turn on the character's own turn), and everything after:
/// the verdicts, the way out, the fight still endable. Returns the findings and whether every
/// chosen step committed.
async fn case(context: &Context<'_>, steps: &[&Offer], checked: Checked<'_>) -> (Vec<Finding>, bool) {
    let mut found = Vec::new();
    let labels: Vec<&str> = steps.iter().map(|offer| offer.label.as_str()).collect();
    let control = labels.join(" + ");
    let clock = Instant::now();
    let restored = restore(context.store, &context.fixture.path).await;
    phase(0, clock);
    if let Err(error) = restored {
        found.push(context.finding(Kind::Unclassified, &error, &control, steps, error.clone()));
        return (found, false);
    }
    let roles = &context.job.roles;
    let mut raw: Vec<J> =
        steps.iter().enumerate().map(|(index, offer)| offer.step(&format!("s{index}"))).collect();
    let own_turn = context.job.situation.own_turn();
    // Every run on the character's own turn ends with End turn, unless it is End turn already.
    if own_turn && !steps.last().is_some_and(|offer| is_end_turn(roles, offer)) {
        if let Some(end) = end_turn_step(roles, &context.surfaces, "end") {
            raw.push(end);
        }
    }
    let mut parts = vec![context.job.situation.key(), context.place.character.as_str()];
    parts.extend(labels.iter().copied());
    let sequence_id = case_id(&parts);
    let clock = Instant::now();
    let ran = run_queue(context.store, &sequence_id, J::from(0), raw.clone()).await;
    phase(1, clock);
    if let Some(refused) = &ran.compose_refused {
        // Refusing at compose, before anything commits, is what a refusal should do; for an offer
        // alone it still has to match the owner's check.
        if let Checked::Alone((true, _)) = checked {
            found.push(context.finding(
                Kind::CheckedThenRefused,
                refused,
                &control,
                steps,
                format!("compose: {refused}"),
            ));
        }
        if engine_words(refused) {
            found.push(context.finding(
                Kind::EngineWords,
                refused,
                &control,
                steps,
                format!("compose: {refused}"),
            ));
        }
        return (found, false);
    }
    let all = ran.steps.iter().take(steps.len()).all(|(status, _)| status == "committed");
    for (index, (status, error)) in ran.steps.iter().enumerate().take(steps.len()) {
        let Some(error) = error else { continue };
        let offer_control = steps.get(index).map_or(control.as_str(), |offer| offer.label.as_str());
        let detail = format!("step {index} ({status}): {error}");
        if error.starts_with("This rule couldn't be worked out, so nothing has changed.") {
            found.push(context.finding(
                Kind::AcceptedThenFailed,
                &format!("{}: {error}", steps[index].action),
                offer_control,
                steps,
                detail,
            ));
        } else {
            match checked {
                Checked::Alone((true, _)) => {
                    found.push(context.finding(Kind::CheckedThenRefused, error, offer_control, steps, detail))
                }
                Checked::Alone((false, _)) => {}
                Checked::Several if index > 0 => found.push(context.finding(
                    Kind::OfferedRefused,
                    &format!("refused after an earlier step committed: {error}"),
                    offer_control,
                    steps,
                    detail,
                )),
                Checked::Several => {}
            }
        }
        if engine_words(error) {
            found.push(context.finding(
                Kind::EngineWords,
                error,
                offer_control,
                steps,
                format!("step {index}: {error}"),
            ));
        }
    }
    if let Checked::Alone((false, reason)) = checked {
        if all {
            found.push(context.finding(
                Kind::CheckedThenRefused,
                &format!("the owner's check said no, the run committed it: {reason}"),
                &control,
                steps,
                reason.clone(),
            ));
        }
    }
    if let Some(error) = ran.error.as_deref().filter(|error| error.starts_with("execute refused")) {
        found.push(context.finding(Kind::Unclassified, error, &control, steps, error.to_owned()));
    }
    if let Some(reason) = ran.shown_pause().filter(|reason| engine_words(reason)) {
        found.push(context.finding(Kind::EngineWords, reason, &control, steps, format!("pause: {reason}")));
    }
    // A waiting state shows its way out: on the character's own turn, End turn is lit.
    if own_turn && roles.get("end_turn_control").is_some() && hero_turn_open(context.store, roles).await {
        let now = offers(context.store, roles, context.fixture).await;
        if !end_turn_lit(roles, &now.surfaces) {
            let text = format!(
                "the turn is still open and End turn isn't lit (queue {}{})",
                ran.status,
                ran.pause_reason.as_deref().map(|reason| format!(": {reason}")).unwrap_or_default()
            );
            found.push(context.finding(Kind::NoExit, &text, &control, steps, text.clone()));
        }
    }
    let clock = Instant::now();
    let exit = way_out(context.store, roles, context.fixture, &sequence_id, &raw, &context.surfaces).await;
    phase(2, clock);
    match exit {
        Exit::Clear | Exit::Player => {}
        Exit::NeedsGm(tool) => {
            let text = format!("only a Game Master decision gets out ({tool})");
            found.push(context.finding(Kind::NeedsGm, &text, &control, steps, text.clone()));
        }
        Exit::Jam(blocked) => {
            let detail =
                format!("queue {} ({}); {blocked}", ran.status, ran.pause_reason.clone().unwrap_or_default());
            found.push(context.finding(Kind::Jam, &blocked, &control, steps, detail));
        }
    }
    if context.job.situation.in_fight() {
        let clock = Instant::now();
        let ended = fight_can_end(context.store, roles).await;
        phase(3, clock);
        if let Err(blocked) = ended {
            found.push(context.finding(Kind::Jam, &blocked, &control, steps, blocked.clone()));
        }
    }
    (found, all)
}

/// Time spent in each part of a case, across the run (`TRY_EVERYTHING_TIMING=1` prints it):
/// restoring the saved campaign, the queue run, the way out, and ending the fight.
static PHASES: [std::sync::atomic::AtomicU64; 4] = [
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
    std::sync::atomic::AtomicU64::new(0),
];

fn phase(index: usize, since: Instant) {
    let micros = u64::try_from(since.elapsed().as_micros()).unwrap_or(u64::MAX);
    PHASES[index].fetch_add(micros, std::sync::atomic::Ordering::Relaxed);
}

/// The smallest sub-list of `steps` (dropping one step at a time) that still shows `kind` with
/// `wanted` as its cause.
async fn shrink<'a>(
    context: &Context<'_>,
    steps: Vec<&'a Offer>,
    kind: Kind,
    wanted: &str,
) -> Vec<&'a Offer> {
    let mut current = steps;
    'outer: while current.len() > 1 {
        for drop in 0..current.len() {
            let mut smaller = current.clone();
            smaller.remove(drop);
            let (found, _) = case(context, &smaller, Checked::Several).await;
            if found.iter().any(|finding| finding.kind == kind && finding.cause == wanted) {
                current = smaller;
                continue 'outer;
            }
        }
        break;
    }
    current
}

/// A kept vector run again, with the trace on: its steps, found among today's offers by control
/// and selection, as one queue.
async fn replay(context: &Context<'_>, offered: &offers::Offered, vector: &J) -> Vec<Finding> {
    let mut steps = Vec::new();
    for step in vector["steps"].as_array().into_iter().flatten() {
        let found = offered.offers.iter().find(|offer| {
            step["surface"] == offer.surface.as_str()
                && step["action"] == offer.action.as_str()
                && step["selection"] == offer.selection
        });
        match found {
            Some(offer) => steps.push(offer),
            None => {
                println!("not offered now: {step}");
                return Vec::new();
            }
        }
    }
    run::TRACE.store(true, std::sync::atomic::Ordering::Relaxed);
    let (found, committed) = case(context, &steps, Checked::Several).await;
    run::TRACE.store(false, std::sync::atomic::Ordering::Relaxed);
    println!("every step committed: {committed}; expected {}", vector["expect"]);
    for finding in &found {
        println!("found {}: {}\n  detail: {}", finding.kind.name(), finding.cause, finding.detail);
    }
    found
}

/// Whether an offer moves the character to a point (the `aim_point` role's move intents).
fn is_move(roles: &Roles, offer: &Offer) -> bool {
    roles.selection("aim_point").and_then(|entry| entry["move_intents"].as_array()).is_some_and(|moves| {
        offer.intent.as_ref().is_some_and(|intent| moves.iter().any(|known| known == intent.as_str()))
    })
}

async fn run_job(
    job: Arc<Job>,
    permit: tokio::sync::OwnedSemaphorePermit,
    semaphore: Arc<tokio::sync::Semaphore>,
) -> JobResult {
    let started = Instant::now();
    let name = format!(
        "{} {} {}",
        job.roles.package,
        job.hero.as_ref().map_or("(no character)", |hero| hero.label.as_str()),
        job.situation.key()
    );
    let result = run_job_inner(job, permit, semaphore).await;
    println!("job {name}: {:.0} s", started.elapsed().as_secs_f64());
    result
}

async fn run_job_inner(
    job: Arc<Job>,
    permit: tokio::sync::OwnedSemaphorePermit,
    semaphore: Arc<tokio::sync::Semaphore>,
) -> JobResult {
    let mut result = JobResult::default();
    let label = job.hero.as_ref().map_or("(no character)".to_owned(), |hero| hero.label.clone());
    let level = job.hero.as_ref().map_or(0, |hero| hero.level);
    let place = Place { character: label.clone(), level, situation: job.situation.key().to_owned() };
    result.place = Some(place.clone());
    let tag = format!("{}-{label}-{level}-{}", job.roles.package.replace('.', "_"), job.situation.key());
    let fixture = match situations::build(
        &job.config.scratch,
        &tag,
        &job.archive,
        &job.roles,
        job.hero.as_ref(),
        job.ally.as_ref(),
        job.situation,
    )
    .await
    {
        Ok(fixture) => fixture,
        Err(reason) if reason.contains(" skipped: ") => {
            result.skips.insert(reason);
            return result;
        }
        Err(reason) => {
            let text = format!("the situation couldn't be set up: {reason}");
            result.findings.push(Finding {
                kind: Kind::Unclassified,
                cause: cause(&text),
                control: "(set-up)".into(),
                detail: text,
                vector: json!({"package": job.roles.package, "character": label, "level": level, "situation": job.situation.key(), "steps": []}),
                steps: 0,
                alone: true,
            });
            return result;
        }
    };
    let work = job.config.scratch.join(format!("{tag}-work.sqlite3"));
    if let Err(error) = std::fs::copy(&fixture.path, &work) {
        result
            .skips
            .insert(format!("{}: the saved campaign couldn't be copied: {error}", job.situation.name()));
        return result;
    }
    let (store, thread) = open(&work).await;
    let _ = restore(&store, &fixture.path).await;
    let offered = offers(&store, &job.roles, &fixture).await;
    let context = Context {
        job: &job,
        store: &store,
        fixture: &fixture,
        surfaces: offered.surfaces.clone(),
        place: place.clone(),
    };
    if job.hero.is_some() {
        result.coverage.characters.insert(label.clone());
        result.coverage.character_levels.insert((label.clone(), level));
        result.coverage.situations.insert(format!("{label} level {level} {}", job.situation.key()));
    } else {
        result.coverage.situations.insert(format!("{label} {}", job.situation.key()));
    }
    result.coverage.offers += offered.offers.len();
    result.coverage.texts += offered.texts.len();
    result.not_built.extend(offered.not_built.iter().cloned());
    result
        .coverage
        .controls
        .extend(offered.offers.iter().map(|offer| format!("{}/{}", offer.surface, offer.action)));
    let mut seen_texts = BTreeSet::new();
    for (place_text, text) in &offered.texts {
        if engine_words(text) && seen_texts.insert(text.clone()) {
            result.findings.push(context.finding(
                Kind::EngineWords,
                text,
                place_text,
                &[],
                format!("{place_text}: {text}"),
            ));
        }
    }
    if job.situation == Situation::AfterFight
        && (job.config.replay.is_none() || job.config.replays_a_level_up())
    {
        level_up_after_fight(&job, &store, &mut result).await;
    }
    // With no End turn control, a turn ends with the move that ends it (the way out reads lit
    // controls instead).
    if job.situation.own_turn()
        && job.roles.get("end_turn_control").is_some()
        && !end_turn_lit(&job.roles, &offered.surfaces)
    {
        let text = "the character's own turn is open and End turn isn't lit";
        result.findings.push(context.finding(Kind::NoExit, text, "(start)", &[], text.into()));
    }
    if let Some(vector) = &job.config.replay {
        if !job.config.replays_a_level_up() {
            result.findings.extend(replay(&context, &offered, vector).await);
        }
        close(store, thread).await;
        let _ = std::fs::remove_file(&work);
        let _ = std::fs::remove_file(&fixture.path);
        return result;
    }
    let lit: Vec<&Offer> = offered.offers.iter().filter(|offer| offer.lit).collect();
    // Every dark control: its tool called with the selection the page would send. While the
    // decision is the Game Master's, a control that takes no character isn't the character's to
    // use at all (its tool commits for the Game Master), so only the character's own are called.
    let dark: Vec<&Offer> = offered
        .offers
        .iter()
        .filter(|offer| !offer.lit && offer.intent.is_some())
        .filter(|offer| {
            offered.player_decides
                || offer.bindings.values().any(|source| source == "actor" || source == "party")
        })
        .collect();
    let verdicts = match availability(&store, &lit).await {
        Ok(verdicts) => verdicts,
        Err(error) => {
            result.findings.push(context.finding(
                Kind::Unclassified,
                &format!("the owner's check failed: {error}"),
                "(check)",
                &[],
                error,
            ));
            vec![(true, String::new()); lit.len()]
        }
    };
    result.coverage.checked += lit.len();
    for (offer, (yes, reason)) in lit.iter().zip(&verdicts) {
        if !yes {
            result.findings.push(context.finding(
                Kind::OfferedRefused,
                reason,
                &offer.label,
                &[*offer],
                reason.clone(),
            ));
            if engine_words(reason) {
                result.findings.push(context.finding(
                    Kind::EngineWords,
                    reason,
                    &offer.label,
                    &[*offer],
                    reason.clone(),
                ));
            }
        }
    }
    // Each dark control's tool, called for the character as the Game Master would.
    for offer in &dark {
        if restore(&store, &fixture.path).await.is_err() {
            continue;
        }
        let mut sequence = 3000;
        let tool = offer.intent.as_deref().unwrap_or_default();
        result.coverage.dark_called += 1;
        if gm_call(&store, &mut sequence, &job.roles.package, tool, &offer.parameters()).await
            == GmCall::Committed
        {
            let text =
                format!("{}: the control is dark, and its tool commits for the character", offer.action);
            result.findings.push(context.finding(
                Kind::HiddenCapability,
                &text,
                &offer.label,
                &[*offer],
                text.clone(),
            ));
        }
    }
    let all: Arc<Vec<Offer>> = Arc::new(offered.offers.clone());
    let lit_at: Vec<usize> = (0..all.len()).filter(|index| all[*index].lit).collect();
    let surfaces = Arc::new(offered.surfaces.clone());
    drop(context);
    close(store, thread).await;
    let _ = std::fs::remove_file(&work);
    // The cases run in chunks, each on its own copy of the saved campaign and under the worker
    // limit, so one situation with many controls doesn't hold the whole run to one worker.
    drop(permit);
    let fixture = Arc::new(fixture);
    let chunks = Chunks {
        job: Arc::clone(&job),
        fixture: Arc::clone(&fixture),
        offers: Arc::clone(&all),
        surfaces,
        place,
        semaphore,
        tag: tag.clone(),
    };
    // Each offer alone.
    let alone: Vec<CaseSpec> = lit_at
        .iter()
        .zip(&verdicts)
        .map(|(index, verdict)| CaseSpec { steps: vec![*index], verdict: Some(verdict.clone()) })
        .collect();
    result.coverage.alone += alone.len();
    let mut worked: Vec<usize> = Vec::new();
    for (spec, (found, committed)) in alone.iter().zip(chunks.run("a", alone.clone()).await) {
        result.findings.extend(found);
        let offer = &all[spec.steps[0]];
        // One selection per control in pairs and sequences (the first spell that worked, say).
        if committed
            && !worked
                .iter()
                .any(|known| all[*known].action == offer.action && all[*known].surface == offer.surface)
        {
            worked.push(spec.steps[0]);
        }
    }
    // Ordered pairs, then seeded sequences, on the character's own turn.
    // End turn closes every run already, so it isn't combined. A move made twice would go to the
    // point it already reached; the player picks a new point, so a list holds each move once.
    worked.retain(|index| !is_end_turn(&job.roles, &all[*index]));
    let moves: Vec<bool> = worked.iter().map(|index| is_move(&job.roles, &all[*index])).collect();
    if job.situation.own_turn() && !worked.is_empty() {
        let mut pairs: Vec<(usize, usize)> = (0..worked.len())
            .flat_map(|first| (0..worked.len()).map(move |second| (first, second)))
            .filter(|(first, second)| first != second || !moves[*first])
            .collect();
        let mut seeded = Seeded::new(job.config.seed, &tag);
        if job.config.mode == Mode::Sample {
            seeded.shuffle(&mut pairs);
            pairs.truncate(job.config.sample_pairs);
        }
        let mut lists: Vec<Vec<usize>> = pairs.iter().map(|(a, b)| vec![worked[*a], worked[*b]]).collect();
        result.coverage.pairs += lists.len();
        if job.config.mode == Mode::Complete && worked.len() > 1 {
            for _ in 0..job.config.sequences {
                let length = 3 + seeded.below(4);
                let mut picks: Vec<usize> = Vec::new();
                while picks.len() < length {
                    let pick = seeded.below(worked.len());
                    if moves[pick] && picks.contains(&pick) {
                        // Only moves left to draw: the list ends here.
                        if (0..worked.len()).all(|other| moves[other] && picks.contains(&other)) {
                            break;
                        }
                        continue;
                    }
                    picks.push(pick);
                }
                lists.push(picks.into_iter().map(|pick| worked[pick]).collect());
                result.coverage.sequences += 1;
            }
        }
        let specs: Vec<CaseSpec> = lists.into_iter().map(|steps| CaseSpec { steps, verdict: None }).collect();
        for (found, _) in chunks.run("p", specs).await {
            result.findings.extend(found);
        }
    }
    let _ = std::fs::remove_file(&fixture.path);
    result
}

/// One case for a chunk: offers by their place in the job's list, and for an offer run alone the
/// owner's verdict on it.
#[derive(Debug, Clone)]
struct CaseSpec {
    steps: Vec<usize>,
    verdict: Option<(bool, String)>,
}

/// What every chunk of one job shares.
struct Chunks {
    job: Arc<Job>,
    fixture: Arc<Fixture>,
    offers: Arc<Vec<Offer>>,
    surfaces: Arc<Vec<J>>,
    place: Place,
    semaphore: Arc<tokio::sync::Semaphore>,
    tag: String,
}

impl Chunks {
    /// Runs `cases` in chunks of `TRY_EVERYTHING_CHUNK` (32), each a task with its own copy of
    /// the saved campaign; the results come back in the cases' order. A list of several offers
    /// that shows a cause is shrunk, once per cause in each chunk.
    async fn run(&self, prefix: &str, cases: Vec<CaseSpec>) -> Vec<(Vec<Finding>, bool)> {
        let size = self.job.config.chunk.max(1);
        let mut handles = Vec::new();
        for (number, chunk) in cases.chunks(size).enumerate() {
            let (job, fixture, offers, surfaces, place, semaphore) = (
                Arc::clone(&self.job),
                Arc::clone(&self.fixture),
                Arc::clone(&self.offers),
                Arc::clone(&self.surfaces),
                self.place.clone(),
                Arc::clone(&self.semaphore),
            );
            let chunk = chunk.to_vec();
            let name = format!("{}-{prefix}{number}", self.tag);
            handles.push(tokio::spawn(async move {
                let _permit = semaphore.acquire_owned().await.expect("the semaphore stays open");
                run_chunk(&job, &fixture, &offers, &surfaces, place, chunk, &name).await
            }));
        }
        let mut out = Vec::new();
        for handle in handles {
            match handle.await {
                Ok(results) => out.extend(results),
                Err(error) => {
                    let text = format!("a chunk of cases stopped: {error}");
                    out.push((vec![self.stopped(&text)], false));
                }
            }
        }
        out
    }

    fn stopped(&self, text: &str) -> Finding {
        Finding {
            kind: Kind::Unclassified,
            cause: cause(text),
            control: "(chunk)".into(),
            detail: text.to_owned(),
            vector: json!({"package": self.job.roles.package, "character": self.place.character, "level": self.place.level, "situation": self.job.situation.key(), "steps": []}),
            steps: 0,
            alone: true,
        }
    }
}

async fn run_chunk(
    job: &Job,
    fixture: &Fixture,
    offers: &[Offer],
    surfaces: &[J],
    place: Place,
    cases: Vec<CaseSpec>,
    name: &str,
) -> Vec<(Vec<Finding>, bool)> {
    let work = job.config.scratch.join(format!("{name}.sqlite3"));
    if let Err(error) = std::fs::copy(&fixture.path, &work) {
        let text = format!("the saved campaign couldn't be copied for a chunk of cases: {error}");
        let finding = Finding {
            kind: Kind::Unclassified,
            cause: cause(&text),
            control: "(chunk)".into(),
            detail: text,
            vector: json!({"package": job.roles.package, "character": place.character, "level": place.level, "situation": job.situation.key(), "steps": []}),
            steps: 0,
            alone: true,
        };
        let mut out: Vec<(Vec<Finding>, bool)> = cases.iter().map(|_| (Vec::new(), false)).collect();
        if let Some(first) = out.first_mut() {
            first.0.push(finding);
        }
        return out;
    }
    let (store, thread) = open(&work).await;
    let context = Context { job, store: &store, fixture, surfaces: surfaces.to_vec(), place };
    let mut shrunk: BTreeSet<(Kind, String)> = BTreeSet::new();
    let mut out = Vec::new();
    for spec in cases {
        let steps: Vec<&Offer> = spec.steps.iter().map(|index| &offers[*index]).collect();
        let checked = match &spec.verdict {
            Some(verdict) => Checked::Alone(verdict),
            None => Checked::Several,
        };
        let (mut found, committed) = case(&context, &steps, checked).await;
        if spec.verdict.is_none() && steps.len() > 1 {
            for finding in &mut found {
                if shrunk.insert((finding.kind, finding.cause.clone())) {
                    let smaller = shrink(&context, steps.clone(), finding.kind, &finding.cause).await;
                    finding.vector = context.vector(&smaller, finding.kind, &finding.cause);
                    finding.steps = smaller.len();
                }
            }
        }
        out.push((found, committed));
    }
    drop(context);
    close(store, thread).await;
    let _ = std::fs::remove_file(&work);
    out
}

/// Everything for one package.
async fn run_package(config: &Config, data: &roles::DataFile, package: &str) -> PackageReport {
    let started = Instant::now();
    let mut report = PackageReport { package: package.to_owned(), ..PackageReport::default() };
    let mut roles = Roles::new(package, data);
    let bundled = BundledPackages::new(BundledSources::from_repository_root(&repository()));
    let archive = match bundled.bundled_ruleset_update_archive(package) {
        Ok(Some(archive)) => archive,
        Ok(None) => {
            report.notes.push("nothing checked: no bundled archive holds this package".into());
            return report;
        }
        Err(error) => {
            report.notes.push(format!("nothing checked: the archive couldn't be read: {}", error.message()));
            return report;
        }
    };
    match runtime_part(&archive, package, "model_decision_boundary") {
        Ok(declared) => roles.declared = declared,
        Err(error) => report.notes.push(format!("the package's declarations couldn't be read: {error}")),
    }
    match participant_artifacts(&archive, package) {
        Ok(participants) => roles.participants = participants,
        Err(error) => report.notes.push(format!("the package's participants couldn't be read: {error}")),
    }
    for entry in &roles.undeclared {
        report.notes.push(format!(
            "leaned on {} ({} role, for {}): the format should declare it as {}; retired by {}",
            entry.id, entry.role, entry.needed_by, entry.declare_as, entry.retired_by
        ));
    }
    if roles.declared.is_none() {
        report
            .notes
            .push("the package declares no decision boundary (active creature, creatures' state)".into());
    }
    let source = character_source(&roles, &archive, config.seed);
    let wanted = |label: &str| {
        config.characters.as_ref().is_none_or(|only| only.iter().any(|name| label.contains(name.as_str())))
    };
    report.possible = source.allowed.len();
    report.notes.extend(source.notes.iter().cloned());
    report.starting =
        source.characters.iter().map(|character| (character.label.clone(), character.level)).collect();
    report.coverage.levels_built = source.built.iter().filter(|(label, _)| wanted(label)).cloned().collect();
    match &config.replay {
        None => {
            for (place, finding) in source.findings.iter().filter(|(place, _)| wanted(&place.character)) {
                report.add_finding(place, finding.clone());
            }
        }
        // A level the climb built: the climb above ran again with the vector's seed.
        Some(vector) if vector["situation"] == levels::LEVELLING => {
            for (place, finding) in &source.findings {
                if vector["character"] == place.character.as_str() && vector["level"] == place.level {
                    println!(
                        "found {}: {}\n  detail: {}",
                        finding.kind.name(),
                        finding.cause,
                        finding.detail
                    );
                }
            }
        }
        Some(_) => {}
    }
    let mut characters: Vec<Character> = source.characters.clone();
    characters.retain(|character| wanted(&character.label));
    if config.mode == Mode::Sample {
        let mut seeded = Seeded::new(config.seed, package);
        seeded.shuffle(&mut characters);
        characters.truncate(config.sample_characters);
        characters.sort_by(|a, b| a.label.cmp(&b.label));
    }
    characters.extend(levels_to_play(config, package, &characters, &source.levels));
    if let Some(vector) = &config.replay {
        characters.retain(|character| {
            vector["character"] == character.label.as_str()
                && vector["level"].as_i64().is_none_or(|level| level == character.level)
        });
    }
    let roles = Arc::new(roles);
    let archive = Arc::new(archive);
    let all = source.characters.clone();
    let semaphore = Arc::new(tokio::sync::Semaphore::new(config.workers));
    let mut handles = Vec::new();
    let heroes: Vec<Option<Character>> =
        if characters.is_empty() { vec![None] } else { characters.iter().cloned().map(Some).collect() };
    for hero in heroes {
        // The ally is the next character the source makes.
        let ally = hero.as_ref().and_then(|hero| {
            let at = all.iter().position(|known| known.label == hero.label)?;
            (all.len() > 1).then(|| all[(at + 1) % all.len()].clone())
        });
        for situation in Situation::ALL {
            if config.replay.as_ref().is_some_and(|vector| vector["situation"] != situation.key()) {
                continue;
            }
            let job = Job {
                config: config.clone(),
                roles: Arc::clone(&roles),
                archive: Arc::clone(&archive),
                levelling: source.levelling.clone(),
                hero: hero.clone(),
                ally: ally.clone(),
                situation,
            };
            let semaphore = Arc::clone(&semaphore);
            handles.push(tokio::spawn(async move {
                let permit = Arc::clone(&semaphore).acquire_owned().await.expect("the semaphore stays open");
                run_job(Arc::new(job), permit, semaphore).await
            }));
        }
    }
    for handle in handles {
        let result = match handle.await {
            Ok(result) => result,
            Err(error) => {
                report.skips.insert(format!("a job stopped: {error}"));
                continue;
            }
        };
        report.coverage.add(&result.coverage);
        report.skips.extend(result.skips);
        report.not_built.extend(result.not_built);
        if let Some(place) = &result.place {
            for finding in result.findings {
                report.add_finding(place, finding);
            }
        }
        for (place, finding) in result.level_ups {
            report.add_finding(&place, finding);
        }
    }
    // Owed: every character-level allowed that nobody played at.
    report.owed = source
        .allowed
        .iter()
        .filter(|allowed| !report.coverage.character_levels.contains(*allowed))
        .map(|(label, level)| format!("{label} level {level}"))
        .collect();
    if source.characters.is_empty() && source.allowed.is_empty() {
        report.notes.push("no character-levels: the package declares no characters".into());
    }
    report.seconds = started.elapsed().as_secs_f64();
    report
}

fn run_check(mode: Mode) {
    let config = Config::from_env(mode);
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("a runtime");
    let _ = std::fs::remove_dir_all(&config.scratch);
    std::fs::create_dir_all(&config.scratch).expect("the scratch folder");
    std::fs::create_dir_all(&config.out).expect("the report folder");
    let started = Instant::now();
    let reports: Vec<PackageReport> = runtime.block_on(async {
        let data = data_file().expect("the data file reads");
        let mut reports = Vec::new();
        for package in &data.packages {
            if config.packages.as_ref().is_some_and(|only| !only.contains(package))
                || config.replay.as_ref().is_some_and(|vector| vector["package"] != package.as_str())
            {
                continue;
            }
            reports.push(run_package(&config, &data, package).await);
        }
        reports
    });
    let _ = std::fs::remove_dir_all(&config.scratch);
    if config.replay.is_some() {
        return;
    }
    let seconds = started.elapsed().as_secs_f64();
    let mut markdown = String::from("# Try-everything check\n\n");
    for report in &reports {
        markdown.push_str(&format!("**{}**\n\n", report.owed_line()));
    }
    markdown.push_str(&format!(
        "Mode: {:?}, seed {}, {} workers, {:.0} s in all.\n\n",
        config.mode, config.seed, config.workers, seconds
    ));
    for report in &reports {
        markdown.push_str(&report.to_markdown());
    }
    let json = json!({
        "mode": format!("{:?}", config.mode),
        "seed": config.seed,
        "workers": config.workers,
        "seconds": seconds,
        "packages": reports.iter().map(PackageReport::to_json).collect::<Vec<_>>(),
    });
    std::fs::write(config.out.join("report.md"), &markdown).expect("the report writes");
    std::fs::write(config.out.join("report.json"), serde_json::to_vec_pretty(&json).expect("JSON"))
        .expect("the report writes");
    for report in &reports {
        println!("{}", report.owed_line());
    }
    println!("report: {}", config.out.join("report.md").display());
    if std::env::var("TRY_EVERYTHING_TIMING").is_ok() {
        let seconds: Vec<String> = ["restore", "queue", "way out", "fight end"]
            .iter()
            .zip(&PHASES)
            .map(|(name, total)| {
                format!("{name} {:.0} s", total.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6)
            })
            .collect();
        println!("case time by part, summed over workers: {}", seconds.join(", "));
    }
    for report in &reports {
        let totals: BTreeMap<&str, usize> =
            report.totals().iter().map(|(kind, count)| (kind.name(), *count)).collect();
        println!(
            "{}: {:?} coverage {:?} in {:.0} s",
            report.package,
            totals,
            report.coverage.counts(),
            report.seconds
        );
    }
    // The ratchet.
    let recorded = ratchet::read().expect("the ratchet file reads");
    let mut problems = Vec::new();
    for report in &reports {
        let Some(previous) = recorded.as_ref().and_then(|file| file["packages"].get(&report.package)) else {
            if !(config.mode == Mode::Complete && config.update) {
                problems.push(format!(
                    "{}: no ratchet record; a complete run with TRY_EVERYTHING_UPDATE=1 makes it",
                    report.package
                ));
            }
            continue;
        };
        problems.extend(match config.mode {
            Mode::Complete => ratchet::compare_complete(previous, report),
            Mode::Sample => {
                let (found, reported) = ratchet::compare_sample(previous, report, &report.starting);
                for line in reported {
                    println!("reported, not failed: {line}");
                }
                found
            }
        });
    }
    if config.mode == Mode::Complete && config.update && problems.is_empty() && !config.narrowed() {
        let file = ratchet::file(&reports, recorded.as_ref());
        let path = repository().join(ratchet::RATCHET_FILE);
        std::fs::write(&path, format!("{}\n", serde_json::to_string_pretty(&file).expect("JSON")))
            .expect("the ratchet writes");
        println!("ratchet recorded: {}", path.display());
    }
    assert!(problems.is_empty(), "the try-everything ratchet:\n{}", problems.join("\n"));
}

#[test]
#[ignore = "the try-everything sample (about ten minutes): docs/rust-port/check.sh --part try-everything-sample"]
fn try_everything_sample() {
    run_check(Mode::Sample);
}

#[test]
#[ignore = "the complete try-everything run: docs/rust-port/check.sh --part try-everything-complete"]
fn try_everything_complete() {
    run_check(Mode::Complete);
}

#[test]
#[ignore = "runs one kept vector again with a trace: TRY_EVERYTHING_REPLAY=<file or JSON>"]
fn try_everything_replay() {
    assert!(
        std::env::var("TRY_EVERYTHING_REPLAY").is_ok(),
        "set TRY_EVERYTHING_REPLAY to a vector file or its JSON"
    );
    run_check(Mode::Complete);
}

/// The data file and the ratchet read, and agree on the packages.
#[test]
fn the_data_file_and_the_ratchet_read() {
    let data = data_file().expect("the data file reads");
    assert!(!data.packages.is_empty(), "the data file names the packages the check runs on");
    if let Some(file) = ratchet::read().expect("the ratchet reads") {
        for package in &data.packages {
            assert!(file["packages"].get(package).is_some(), "the ratchet has no record for {package}");
        }
    }
    let _ = Path::new(roles::DATA_FILE);
}
