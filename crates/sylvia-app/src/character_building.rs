//! Characters built by the rules: a Ruleset's `character_building` section
//! (`sylvia_engine::ruleset::character_building`) offers the choices a new character or a new
//! level asks for, checks a player's answers against it, and applies them with the Ruleset's own
//! tool. The card, New Campaign's starting levels, the GM's level-up tool, Builder and the checks
//! all go through [`Rules`]; nothing here knows a game, a class or a feature.
//!
//! A character is its participant's `kind` and `schema_id`, its sheet (`data`) and its live
//! `state`, both shaped by the package's schemas. Answers and campaign settings arrive as JSON
//! and are read where they enter; everything inside works on the engine's values. Offering and checking share
//! one walk of the choices ([`Rules::offer`], [`Rules::check`]); [`Rules::apply`] refuses before
//! anything changes, runs the apply tool against an in-memory copy, copies text answers, computes
//! the derived fields and returns the next character. [`Rules::build`] repeats that per level.
//! There is no store and no campaign: `campaign` is the package's `state` as the caller holds it,
//! with the fight as its `combat` field when there is one. Expressions read it as the `campaign`
//! root; the tools read the same two as `state` and `combat`.
//!
//! In a campaign the Ruleset's own action (`advancement.action`) takes the level, so that the
//! change, its record and its undo are one ordinary action: [`action`] checks the picks before it
//! runs and finishes the character after it, and [`guide`] writes the refusal a Game Master can
//! answer in one more call. [`card`] is the same choices as the player's card shows them.

pub(crate) mod action;
pub mod card;
mod guide;
pub mod recommend;

use crate::package_mechanic::{runtime_parameters, PackageHost};
use crate::package_runtime::{parse_runtime, PackageRuntimeFailure, RuntimeBytes};
use crate::ruleset_check::state_draft::declared;
use serde::Serialize;
use serde_json::json;
use std::collections::BTreeSet;
use std::sync::Arc;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::package_library::{canonical_json_bytes, ParticipantArtifactDeclaration};
use sylvia_engine::dice::Dice;
use sylvia_engine::exec::bridge::{json_safe, nested_get, nested_set};
use sylvia_engine::exec::context::{NestedMode, ProcedureExecutor};
use sylvia_engine::exec::{execute_tool, failed_values, Combat, MemoryStateBridge, StateBridge, ToolHost};
use sylvia_engine::expr::{evaluate_expression, Dict, EvalContext, ExecutionBudget, Value};
use sylvia_engine::ruleset::character_building::{
    self as format, Calculation, CharacterBuilding, Choice, Flow, Pick, Requirement,
};
use sylvia_engine::ruleset::state_kinds::{Declarations, STATE_KINDS};

/// The id the character has inside an apply run. Nothing outside the run sees it.
const CHARACTER_ID: &str = "character";

/// The fight's place in the `campaign` root, and the package state it is.
const FIGHT: &str = "combat";

/// Which flow of the section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Creation,
    Advancement,
    /// Choices open outside a level (`between_levels`).
    BetweenLevels,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Self::Creation => "creation",
            Self::Advancement => "advancement",
            Self::BetweenLevels => "between_levels",
        }
    }
}

/// One character: its participant's kind and schema, its sheet and its live mechanical state.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Character {
    pub kind: String,
    pub schema_id: String,
    /// The participant's data, shaped by the package's participant schema.
    pub data: Json,
    /// The live mechanical state, shaped by the package's state schema.
    pub state: Json,
}

impl Character {
    /// A character with an empty sheet and state, for creation.
    pub fn blank(kind: &str, schema_id: &str) -> Self {
        Self { kind: kind.to_owned(), schema_id: schema_id.to_owned(), data: json!({}), state: json!({}) }
    }

    /// The participant as rules read it: `{kind, schema_id, data}`.
    fn participant(&self) -> Value {
        Value::from_json(&json!({"kind": self.kind, "schema_id": self.schema_id, "data": self.data}))
    }
}

/// Something wrong with an answer, or with the rules themselves. Player findings name the
/// choice, what was given and what is allowed; a code starting `ruleset_` (or
/// `checked_then_refused`) is a defect in the Ruleset, never the player's.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Finding {
    pub code: &'static str,
    /// The choice's id, when the finding is about one.
    pub choice: Option<String>,
    pub given: Json,
    pub allowed: Json,
    /// In player words for a player finding; the declaration's path and the error for a defect.
    pub reason: String,
}

impl Finding {
    fn player(
        code: &'static str,
        choice: &str,
        given: Json,
        allowed: Json,
        reason: impl Into<String>,
    ) -> Self {
        Self { code, choice: Some(choice.to_owned()), given, allowed, reason: reason.into() }
    }

    fn ruleset(code: &'static str, choice: Option<&str>, reason: impl Into<String>) -> Self {
        Self {
            code,
            choice: choice.map(str::to_owned),
            given: Json::Null,
            allowed: Json::Null,
            reason: reason.into(),
        }
    }

    /// Whether the Ruleset, not the answer, is at fault.
    pub fn is_ruleset_defect(&self) -> bool {
        self.code.starts_with("ruleset_") || self.code == "checked_then_refused" || self.code == UNANSWERABLE
    }

    /// Whether it stops an apply. A defect in the wording only ([`TEXT_DEFECTS`]) and a choice
    /// nothing could answer ([`UNANSWERABLE`]) are reported with the offer and the result, and
    /// never refuse: the player can do nothing about either.
    pub fn refuses(&self) -> bool {
        !TEXT_DEFECTS.contains(&self.code) && self.code != UNANSWERABLE
    }
}

/// Defects that leave a sentence short but what is allowed known.
pub const TEXT_DEFECTS: [&str; 4] =
    ["ruleset_reason_placeholder", "ruleset_label", "ruleset_default", "ruleset_recommended"];

/// A choice none of its options could answer (every one taken already, say). It isn't offered,
/// and the level goes ahead without a pick for it; an apply tool that can't do without the pick
/// refuses, and that is `checked_then_refused`.
pub const UNANSWERABLE: &str = "choice_unanswerable";

/// One option of an offered choice.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfferedOption {
    pub id: String,
    pub label: String,
    pub detail: Option<String>,
    /// A few characters for the option's edge, such as a price.
    pub aside: Option<String>,
    pub available: bool,
    /// Why it is unavailable, in player words.
    pub reason: Option<String>,
    /// `many`: the options that have to be picked with it, by id.
    pub needs: Vec<String>,
    /// `allocate`: the most points it takes.
    pub max: Option<i64>,
}

/// One choice as the player sees it now.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OfferedChoice {
    pub id: String,
    pub label: String,
    pub pick: &'static str,
    /// The choice this one was asked under (`then`), if any.
    pub parent: Option<String>,
    /// A repeated choice's row: its answer goes under `picks.<id>.<row>`.
    pub row: Option<String>,
    pub options: Vec<OfferedOption>,
    /// `many`: how many to take.
    pub count: Option<(i64, i64)>,
    /// `many`: how many the rules give, when fewer than that are left to take.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub asks: Option<i64>,
    /// `allocate`: the total cost to spend.
    pub points: Option<i64>,
    /// `assign`: the values to place, one per option.
    pub values: Option<Vec<Json>>,
    /// `text`: the longest answer.
    pub max_length: Option<usize>,
    /// The answer the player's card starts with.
    pub default: Option<Json>,
    /// The option ids the Ruleset recommends, best first, for [`Rules::recommend`] alone.
    #[serde(skip)]
    pub recommended: Vec<String>,
    /// The ones it takes when none of those is left.
    #[serde(skip)]
    pub last_resort: Vec<String>,
}

impl OfferedChoice {
    /// Where its answer goes, and how findings name it: the id, or `<id>.<row>` for a row of a
    /// repeated choice.
    pub fn key(&self) -> String {
        match &self.row {
            None => self.id.clone(),
            Some(row) => format!("{}.{row}", self.id),
        }
    }

    /// Its answer in `picks`, if given.
    fn answer<'a>(&self, picks: &'a Json) -> Option<&'a Json> {
        let given = picks.get(&self.id)?;
        match &self.row {
            None => Some(given),
            Some(row) => given.get(row),
        }
    }

    /// Whether it may be left out: choosing nothing is allowed, and is what no answer means.
    fn optional(&self) -> bool {
        self.pick == "many" && self.count.is_some_and(|(min, _)| min <= 0)
    }

    /// Whether no answer but nothing is possible: a list the character already has whole.
    fn nothing_left(&self) -> bool {
        self.pick == "many" && self.count.is_some_and(|(_, max)| max <= 0)
    }
}

/// What a character may choose now. Closed offers always say why.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Offer {
    pub stage: Stage,
    pub open: bool,
    pub reason: Option<String>,
    /// Advancement: the next level is earned, and something else, such as a fight, keeps it closed.
    pub waiting: bool,
    /// Advancement: the character's level now, and the level the answers make.
    pub level: Option<i64>,
    pub next_level: Option<i64>,
    /// Advancement: the highest level earned already, such as the one a campaign starts at; `None`
    /// when the next one isn't earned, or these rules need no award.
    pub earned_level: Option<i64>,
    /// Advancement: the highest level these rules allow this character, when it can be read.
    pub maximum_level: Option<i64>,
    /// The choices the answers so far reach, in order; a `then` choice appears once its parent
    /// is answered.
    pub choices: Vec<OfferedChoice>,
    /// Defects met while offering (an expression that failed, a wording defect from
    /// [`TEXT_DEFECTS`], or a choice left out as [`UNANSWERABLE`]), for the checks and Builder.
    pub findings: Vec<Finding>,
}

/// A saved value the rules compute differently. The level applies anyway: a number keeps the
/// saved value plus the level's difference, anything else keeps the saved value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Disagreement {
    pub field: String,
    pub saved: Json,
    pub rules: Json,
    /// `None` when the rules couldn't compute the field; the reason says why.
    pub reason: Option<String>,
}

/// The character the answers make.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Applied {
    pub character: Character,
    pub level: Option<i64>,
    /// The picks as the apply tool received them (no text answers).
    pub picks: Json,
    pub disagreements: Vec<Disagreement>,
    /// What the apply tool said it did (its `publish` fields), for the card's summary.
    pub context: Json,
    /// Defects met on the way that didn't refuse: the rules' wording ([`TEXT_DEFECTS`]) and
    /// choices left out because nothing could answer them ([`UNANSWERABLE`]).
    pub defects: Vec<Finding>,
}

/// Why nothing changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Refusal {
    pub findings: Vec<Finding>,
}

impl Refusal {
    fn one(finding: Finding) -> Self {
        Self { findings: vec![finding] }
    }
}

/// A build that stopped: the characters made before the step that was refused.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BuildStop {
    pub step: usize,
    pub built: Vec<Character>,
    pub refusal: Refusal,
}

/// A package's character rules, read from the package alone.
pub struct Rules {
    package_id: String,
    host: Arc<PackageHost>,
    building: CharacterBuilding,
    participant: Option<ParticipantArtifactDeclaration>,
    /// The Ruleset's state kinds, with the one that describes the participant's entity in full.
    /// `None` when the participant has no declared kind: nothing to hold a write against.
    entity: Option<(Declarations, String)>,
}

impl std::fmt::Debug for Rules {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Rules").field("package_id", &self.package_id).finish_non_exhaustive()
    }
}

/// Why a package has no rules to build characters with.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum Unavailable {
    /// The package declares no `character_building` section: a named skip, not a failure.
    NoCharacterBuilding,
    /// The runtime or the section doesn't load; admission should have refused it.
    Invalid(Vec<String>),
}

impl Rules {
    /// The rules of one package. `participant` is the package's character declaration: every
    /// sheet made is held to its schema, and the state a level writes to the kind it names. The
    /// package's version and hash play no part:
    /// the same answers and seed roll the same dice after a data-only update.
    pub fn load(
        package_id: &str,
        runtime_bytes: &(impl RuntimeBytes + ?Sized),
        participant: Option<&ParticipantArtifactDeclaration>,
    ) -> Result<Self, Unavailable> {
        let runtime = parse_runtime(package_id, runtime_bytes).map_err(|failure| {
            Unavailable::Invalid(vec![match failure {
                PackageRuntimeFailure::Rejected(error) => error.message.to_string(),
                PackageRuntimeFailure::Uncaught { class, message } => format!("{class}: {message}"),
            }])
        })?;
        let part = |name: &str| {
            runtime
                .ruleset
                .iter()
                .find(|(key, _)| matches!(key, Data::Str(key) if key == name))
                .map(|(_, value)| value)
                .filter(|value| !matches!(value, Data::None))
        };
        let section = part(format::SECTION).ok_or(Unavailable::NoCharacterBuilding)?;
        let section = section
            .to_loaded()
            .to_json()
            .map_err(|_| Unavailable::Invalid(vec!["The section must be plain data.".into()]))?;
        let tools: Vec<String> = runtime
            .tools
            .iter()
            .filter_map(|(name, _)| match name {
                Data::Str(name) => Some(name.clone()),
                _ => None,
            })
            .collect();
        let building = format::parse(&section, &tools).map_err(|findings| {
            Unavailable::Invalid(findings.iter().map(|f| format!("{}: {}", f.path, f.message)).collect())
        })?;
        let entity = participant.and_then(|participant| {
            let record = json!({"participant_artifacts": [
                {"kind": participant.kind, "entity_kind": participant.entity_kind},
            ]});
            let kinds = Data::Dict(vec![(Data::Str(STATE_KINDS.into()), part(STATE_KINDS)?.clone())]);
            let declarations = Declarations::read(&kinds, &declared(&record))?;
            // A kind it names and doesn't declare is the ruleset check's finding.
            let kind = declarations.kind_of(&participant.kind)?.to_owned();
            declarations.kinds.contains_key(&kind).then_some((declarations, kind))
        });
        Ok(Self {
            package_id: package_id.to_owned(),
            host: PackageHost::shared(&runtime),
            building,
            participant: participant.cloned(),
            entity,
        })
    }

    /// [`Rules::load`] with the declaration, among a package's `participants`, of the kind the
    /// section builds.
    pub fn of_package(
        package_id: &str,
        runtime_bytes: &(impl RuntimeBytes + ?Sized),
        participants: &[ParticipantArtifactDeclaration],
    ) -> Result<Self, Unavailable> {
        let rules = Self::load(package_id, runtime_bytes, None)?;
        match participants.iter().find(|item| item.kind == rules.building.participant_kind) {
            Some(participant) => Self::load(package_id, runtime_bytes, Some(participant)),
            None => Ok(rules),
        }
    }

    pub fn declaration(&self) -> &CharacterBuilding {
        &self.building
    }

    /// A blank character of this package's participant kind, for creation.
    pub fn blank_character(&self) -> Character {
        let schema_id = self.participant.as_ref().map_or("", |participant| participant.schema_id.as_str());
        Character::blank(&self.building.participant_kind, schema_id)
    }

    /// `character` with its next level earned: the fields `advancement.earned` sets, for
    /// `advancement.requires` to read. Unchanged when these rules need no award, and at the highest
    /// level they allow. The award tools decide when a level is earned; this says what that leaves
    /// on the character.
    pub fn earn(&self, character: &Character, campaign: &Json) -> Result<Character, Refusal> {
        let Some(advancement) = self.building.advancement.as_ref().filter(|rules| !rules.earned.is_empty())
        else {
            return Ok(character.clone());
        };
        let refuse = |reason: String| Refusal::one(Finding::ruleset("ruleset_award", None, reason));
        let mut scope = self.scope(character, campaign);
        let whole = |expression: &str, name: &str| {
            self.eval(expression, &scope)
                .and_then(|value| {
                    as_int(&value).ok_or_else(|| "gives no whole number for this character".into())
                })
                .map_err(|error| refuse(format!("{}.advancement.{name}: {error}", format::SECTION)))
        };
        let level = whole(&advancement.level, "level")?;
        if level >= whole(&advancement.maximum_level, "maximum_level")? {
            return Ok(character.clone());
        }
        scope.insert("next_level".into(), Value::Int(level + 1));
        let mut state = to_dict(&character.state);
        for (field, value) in
            self.calculate(&advancement.earned, "advancement.earned", scope, &character.state)
        {
            let value = value.map_err(refuse)?;
            nested_set(&mut state, &field, Value::from_json(&value))
                .map_err(|error| refuse(format!("'{field}': {}", error.message())))?;
        }
        let mut earned = character.clone();
        earned.state = to_json(&state).map_err(unwritable("state"))?;
        self.check_result(character, &earned)?;
        Ok(earned)
    }

    /// The choices open to `character` given the answers so far. Never fails: a closed offer
    /// says why.
    pub fn offer(&self, stage: Stage, character: &Character, picks: &Json, campaign: &Json) -> Offer {
        let (walk, offer) = self.walk(stage, character, picks, campaign);
        let mut offer = offer;
        offer.choices = walk.map(|walk| walk.offered).unwrap_or_default();
        offer
    }

    /// Every problem with `picks` that stops `apply`: nothing missing, nothing extra, every
    /// answer allowed. Empty means `apply` takes them. Defects in the wording alone are on the
    /// offer, not here.
    pub fn check(&self, stage: Stage, character: &Character, picks: &Json, campaign: &Json) -> Vec<Finding> {
        self.checked(stage, character, picks, campaign).err().unwrap_or_default()
    }

    /// The walk through `picks` when `apply` takes them, or [`Rules::check`]'s findings.
    fn checked(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
    ) -> Result<Checked, Vec<Finding>> {
        let (walk, offer) = self.walk(stage, character, picks, campaign);
        let mut findings: Vec<Finding> =
            offer.findings.iter().filter(|finding| finding.refuses()).cloned().collect();
        let Some(mut walk) = walk else {
            if findings.is_empty() {
                findings.push(Finding::ruleset("closed", None, offer.reason.unwrap_or_default()));
                findings[0].code = match stage {
                    Stage::Creation => "creation_closed",
                    Stage::Advancement => "advancement_closed",
                    Stage::BetweenLevels => "between_levels_closed",
                };
            }
            return Err(findings);
        };
        findings.append(&mut walk.findings);
        findings.extend(misplaced(&walk, picks));
        if findings.is_empty() && stage == Stage::BetweenLevels {
            findings.extend(walk.undecided());
        }
        if findings.is_empty() {
            Ok(Checked { walk, offer })
        } else {
            Err(findings)
        }
    }

    /// The character `picks` make, or why nothing changed. `seed` makes any dice the apply tool
    /// rolls repeatable.
    pub fn apply(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
        seed: &str,
    ) -> Result<Applied, Refusal> {
        let checked =
            self.checked(stage, character, picks, campaign).map_err(|findings| Refusal { findings })?;
        let flow = self.flow(stage).expect("checked: the flow is declared");
        let (next, context) = self.run_apply(flow, character, &checked.walk, campaign, seed, stage)?;
        let (next, disagreements) = self.finish(stage, character, next, &checked.walk, campaign)?;
        Ok(Applied {
            character: next,
            level: checked.offer.next_level,
            picks: checked.walk.pick_json().map_err(unwritable("answers"))?,
            disagreements,
            context,
            defects: checked.offer.findings.into_iter().filter(|finding| !finding.refuses()).collect(),
        })
    }

    /// `next`, the character the apply tool made of `character`, with what the engine adds: the
    /// text answers, the derived fields, and the check that it fits the package's schemas.
    fn finish(
        &self,
        stage: Stage,
        character: &Character,
        mut next: Character,
        walk: &Walk,
        campaign: &Json,
    ) -> Result<(Character, Vec<Disagreement>), Refusal> {
        let prior = self.derive(character, campaign);
        // Text answers are copied, never read by a rule.
        let mut data = to_dict(&next.data);
        for (path, text) in &walk.texts {
            if let Err(error) = nested_set(&mut data, path, Value::str(text.as_str())) {
                return Err(Refusal::one(Finding::ruleset(
                    "ruleset_text_into",
                    None,
                    format!("'{path}': {}", error.message()),
                )));
            }
        }
        next.data = to_json(&data).map_err(unwritable("sheet"))?;
        let after = self.derive(&next, campaign);
        let mut disagreements = Vec::new();
        for (field, now) in &after {
            let saved = json_get(&character.state, field);
            let before = prior.iter().find(|(name, _)| name == field).map(|(_, value)| value);
            let value = match (stage, before, now) {
                (_, _, Err(reason)) => {
                    disagreements.push(Disagreement {
                        field: field.clone(),
                        saved: saved.clone(),
                        rules: Json::Null,
                        reason: Some(reason.clone()),
                    });
                    continue;
                }
                (Stage::Creation, _, Ok(now)) => now.clone(),
                // A field the character never had, such as one the rules added since.
                (_, _, Ok(now)) if saved.is_null() => now.clone(),
                (_, Some(Ok(before)), Ok(now)) if saved == *before => now.clone(),
                (_, before, Ok(now)) => {
                    let rules = before.and_then(|before| before.as_ref().ok()).cloned().unwrap_or(Json::Null);
                    let reason = before.and_then(|before| before.as_ref().err()).cloned();
                    disagreements.push(Disagreement {
                        field: field.clone(),
                        saved: saved.clone(),
                        rules: rules.clone(),
                        reason,
                    });
                    match (saved.as_f64(), rules.as_f64(), now.as_f64()) {
                        (Some(saved_number), Some(rules_number), Some(now_number)) => {
                            number_like(&saved, saved_number + (now_number - rules_number))
                        }
                        // Not a number, or the rules couldn't compute the old value: the
                        // character keeps what was saved.
                        _ => continue,
                    }
                }
            };
            let mut state = to_dict(&next.state);
            if let Err(error) = nested_set(&mut state, field, Value::from_json(&value)) {
                return Err(Refusal::one(Finding::ruleset(
                    "ruleset_derive",
                    None,
                    format!("'{field}': {}", error.message()),
                )));
            }
            next.state = to_json(&state).map_err(unwritable("state"))?;
        }
        self.check_result(character, &next)?;
        Ok((next, disagreements))
    }

    /// One character per step: creation first when `creation` is given (from a blank character
    /// when `start` is `None`), then one level per entry of `levels`.
    pub fn build(
        &self,
        start: Option<Character>,
        creation: Option<&Json>,
        levels: &[Json],
        campaign: &Json,
        seed: &str,
    ) -> Result<Vec<Character>, BuildStop> {
        let mut built = Vec::new();
        let mut current = start.unwrap_or_else(|| self.blank_character());
        let steps = creation
            .map(|picks| (Stage::Creation, picks))
            .into_iter()
            .chain(levels.iter().map(|picks| (Stage::Advancement, picks)));
        for (step, (stage, picks)) in steps.enumerate() {
            match self.apply(stage, &current, picks, campaign, &format!("{seed}/{step}")) {
                Ok(applied) => {
                    current = applied.character;
                    built.push(current.clone());
                }
                Err(refusal) => return Err(BuildStop { step, built, refusal }),
            }
        }
        Ok(built)
    }

    fn flow(&self, stage: Stage) -> Option<&Flow> {
        match stage {
            Stage::Creation => self.building.creation.as_ref(),
            Stage::Advancement => self.building.advancement.as_ref().map(|advancement| &advancement.flow),
            Stage::BetweenLevels => self.building.between_levels.as_ref().map(|between| &between.flow),
        }
    }

    /// The shared evaluator: whether the flow is open, then every reachable choice with its
    /// options, and each given answer's problems.
    fn walk(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
    ) -> (Option<Walk>, Offer) {
        let (scope, mut offer) = self.open(stage, character, campaign);
        let Some(scope) = scope else { return (None, offer) };
        let walk = self.walk_open(stage, scope, picks, &mut offer.findings);
        if closes(stage, &walk, &mut offer) {
            return (None, offer);
        }
        (Some(walk), offer)
    }

    /// Whether the flow is open to `character`, and what its choices read before any answer, the
    /// facts included. A closed offer says why.
    fn open(&self, stage: Stage, character: &Character, campaign: &Json) -> (Option<Dict>, Offer) {
        let mut offer = Offer {
            stage,
            open: false,
            reason: None,
            waiting: false,
            level: None,
            next_level: None,
            earned_level: None,
            maximum_level: None,
            choices: Vec::new(),
            findings: Vec::new(),
        };
        let Some(flow) = self.flow(stage) else {
            offer.reason = Some(match stage {
                Stage::Creation => "These rules don't say how to make a character.".into(),
                Stage::Advancement => "These rules have no advancement rules.".into(),
                Stage::BetweenLevels => NOTHING_TO_CHOOSE.into(),
            });
            return (None, offer);
        };
        let mut scope = self.scope(character, campaign);
        if let (Stage::Advancement, Some(advancement)) = (stage, &self.building.advancement) {
            let path = format!("{}.advancement", format::SECTION);
            let level = match self.eval(&advancement.level, &scope).map(|value| as_int(&value)) {
                Ok(Some(level)) => level,
                Ok(None) => {
                    offer.reason = Some("This character's level can't be read.".into());
                    offer.findings.push(Finding::ruleset(
                        "ruleset_level",
                        None,
                        format!("{path}.level gives no whole number for this character."),
                    ));
                    return (None, offer);
                }
                Err(error) => {
                    offer.reason = Some("This character's level can't be read.".into());
                    offer.findings.push(Finding::ruleset(
                        "ruleset_expression",
                        None,
                        format!("{path}.level: {error}"),
                    ));
                    return (None, offer);
                }
            };
            offer.level = Some(level);
            let maximum = match self.eval(&advancement.maximum_level, &scope).map(|value| as_int(&value)) {
                Ok(Some(maximum)) => maximum,
                Ok(None) | Err(_) => {
                    offer.reason = Some("The highest level can't be read.".into());
                    offer.findings.push(Finding::ruleset(
                        "ruleset_level",
                        None,
                        format!("{path}.maximum_level gives no whole number."),
                    ));
                    return (None, offer);
                }
            };
            offer.maximum_level = Some(maximum);
            if level >= maximum {
                offer.reason =
                    Some(format!("This character is at the highest level these rules allow ({maximum})."));
                return (None, offer);
            }
            scope.insert("next_level".into(), Value::Int(level + 1));
            offer.next_level = Some(level + 1);
            offer.earned_level = (level + 1..=maximum)
                .take_while(|next| {
                    let mut scope = scope.clone();
                    scope.insert("next_level".into(), Value::Int(*next));
                    self.is_earned(advancement, &scope)
                })
                .last();
            match self.unmet(&advancement.requires, &scope, &format!("{path}.requires"), &mut offer.findings)
            {
                Ok(Some(reason)) => {
                    offer.reason = Some(reason);
                    offer.waiting = offer.earned_level.is_some();
                    return (None, offer);
                }
                Ok(None) => {}
                Err(finding) => {
                    offer.reason = Some("The rules for levelling up couldn't be read.".into());
                    offer.findings.push(finding);
                    return (None, offer);
                }
            }
        }
        match self.facts(flow, character, campaign) {
            Ok(Some(facts)) => {
                scope.insert("facts".into(), facts);
            }
            Ok(None) => {}
            Err(error) => {
                offer.reason = Some("The rules couldn't work out what this character can choose.".into());
                offer.findings.push(Finding::ruleset(
                    "ruleset_facts",
                    None,
                    format!("{}.{}.facts: {error}", format::SECTION, stage.name()),
                ));
                return (None, offer);
            }
        }
        offer.open = true;
        (Some(scope), offer)
    }

    /// Whether `next_level` is earned: every condition that reads what an award sets holds.
    fn is_earned(&self, advancement: &format::Advancement, scope: &Dict) -> bool {
        let mut read = advancement
            .requires
            .iter()
            .filter(|requirement| {
                advancement
                    .earned
                    .iter()
                    .any(|award| format::reads_state_field(&requirement.condition, &award.field))
            })
            .peekable();
        read.peek().is_some()
            && read
                .all(|requirement| self.eval(&requirement.condition, scope).is_ok_and(|value| value.truthy()))
    }

    /// An open flow's choices walked through `picks`. The Ruleset's own defects go to `defects`;
    /// the answers' problems stay on the walk.
    fn walk_open(&self, stage: Stage, scope: Dict, picks: &Json, defects: &mut Vec<Finding>) -> Walk {
        let mut walk = Walk {
            scope,
            offered: Vec::new(),
            findings: Vec::new(),
            answered: BTreeSet::new(),
            pick: Dict::new(),
            chosen: Dict::new(),
            texts: Vec::new(),
            named: Vec::new(),
        };
        let choices = self.flow(stage).map_or(&[][..], |flow| &flow.choices);
        let path = format!("{}.{}.choices", format::SECTION, stage.name());
        self.walk_choices(choices, None, picks, &mut walk, &path);
        defects.extend(walk.findings.iter().filter(|finding| finding.is_ruleset_defect()).cloned());
        walk.findings.retain(|finding| !finding.is_ruleset_defect());
        walk
    }

    fn walk_choices(
        &self,
        choices: &[Choice],
        parent: Option<&str>,
        picks: &Json,
        walk: &mut Walk,
        path: &str,
    ) {
        for (index, choice) in choices.iter().enumerate() {
            let at = format!("{path}[{index}]");
            let scope = walk.scope_now();
            let Some(each) = &choice.each else {
                self.walk_choice(choice, None, scope, parent, picks, walk, &at);
                continue;
            };
            // A repeated choice: once per row, each reading its row as `item`. Its answers are
            // kept by row id.
            let rows = match self.each_rows(choice, each, &scope, &at) {
                Ok(rows) => rows,
                Err(finding) => {
                    walk.findings.push(finding);
                    continue;
                }
            };
            let (mut picked, mut chosen) = (Dict::new(), Dict::new());
            for (row, item) in rows {
                let mut row_scope = scope.clone();
                row_scope.insert("item".into(), item);
                let at = format!("{at}[{row}]");
                if let Some((value, rows)) =
                    self.walk_choice(choice, Some(&row), row_scope, parent, picks, walk, &at)
                {
                    picked.insert(row.clone(), value);
                    chosen.insert(row, rows);
                }
            }
            if !picked.is_empty() {
                walk.pick.insert(choice.id.clone(), Value::dict(picked));
                walk.chosen.insert(choice.id.clone(), Value::dict(chosen));
            }
        }
    }

    /// The rows a repeated choice is asked for, by id, in order.
    fn each_rows(
        &self,
        choice: &Choice,
        each: &format::Each,
        scope: &Dict,
        at: &str,
    ) -> Result<Vec<(String, Value)>, Finding> {
        let defect = |field: &str, error: String| {
            Finding::ruleset("ruleset_expression", Some(&choice.id), format!("{at}.each.{field}: {error}"))
        };
        let from = self.eval(&each.from, scope).map_err(|error| defect("from", error))?;
        let mut rows: Vec<(String, Value)> = Vec::new();
        for item in option_rows(&from) {
            let mut item_scope = scope.clone();
            item_scope.insert("item".into(), item.clone());
            let id = match self.eval(&each.id, &item_scope) {
                Ok(Value::Str(id)) => id.to_string(),
                Ok(_) => return Err(defect("id", "gives no text for a row".into())),
                Err(error) => return Err(defect("id", error)),
            };
            if !format::is_identifier(&id) {
                return Err(defect("id", format!("gives '{id}', which can't key an answer")));
            }
            if rows.iter().any(|(known, _)| *known == id) {
                return Err(defect("id", format!("gives the id '{id}' to two rows")));
            }
            rows.push((id, item));
        }
        Ok(rows)
    }

    /// One choice, or one row of a repeated choice (`row`), asked in `scope`. Returns the
    /// answer and its option rows when a row was answered.
    #[expect(
        clippy::too_many_arguments,
        reason = "the walk state a choice and its rows are asked in; a struct for one call adds nothing"
    )]
    fn walk_choice(
        &self,
        choice: &Choice,
        row: Option<&str>,
        scope: Dict,
        parent: Option<&str>,
        picks: &Json,
        walk: &mut Walk,
        at: &str,
    ) -> Option<(Value, Value)> {
        let key = match row {
            None => choice.id.clone(),
            Some(row) => format!("{}.{row}", choice.id),
        };
        {
            if let Some(when) = &choice.when {
                match self.eval(when, &scope) {
                    Ok(value) if value.truthy() => {}
                    Ok(_) => return None,
                    Err(error) => {
                        walk.findings.push(Finding::ruleset(
                            "ruleset_expression",
                            Some(&key),
                            format!("{at}.when: {error}"),
                        ));
                        return None;
                    }
                }
            }
            let offered = match self.offered(choice, parent, &scope, at, &mut walk.findings) {
                Ok(offered) => offered,
                Err(mut finding) => {
                    finding.choice = Some(key);
                    walk.findings.push(finding);
                    return None;
                }
            };
            let (mut offered_choice, rows) = offered;
            offered_choice.row = row.map(str::to_owned);
            ask_for_what_is_left(&mut offered_choice);
            let none_left = offered_choice.asks.is_some() && offered_choice.nothing_left();
            if none_left || !answerable(&offered_choice) {
                // Nothing on offer can answer it: not the player's to fix, so the level goes ahead
                // without it. A list with nothing left on it is offered as that.
                let label = &offered_choice.label;
                let reason = match &offered_choice.values {
                    Some(values) => {
                        let options = offered_choice.options.iter().filter(|option| option.available).count();
                        format!("{at}: {label} has {} values to place on {options} options.", values.len())
                    }
                    None => format!("{at}: nothing is left to choose for {label}."),
                };
                walk.findings.push(Finding::ruleset(UNANSWERABLE, Some(&key), reason));
                walk.named.push(named_row(&offered_choice, &[], "", true));
                let picked = offered_choice.answer(picks).is_some_and(|given| *given != json!([]));
                if none_left {
                    walk.offered.push(offered_choice.clone());
                }
                if !none_left || !picked {
                    return None;
                }
            } else {
                walk.offered.push(offered_choice.clone());
            }
            let given = offered_choice.answer(picks);
            let nothing = Json::Array(Vec::new());
            let answer = given.or_else(|| offered_choice.optional().then_some(&nothing))?;
            match judge(choice, &offered_choice, answer, |option, amount| {
                self.cost(choice, option, amount, &scope, at)
            }) {
                Ok(Judged::Pick(value, ids)) => {
                    if given.is_some() {
                        walk.answered.insert(key.clone());
                    }
                    let chosen: Vec<Value> = ids
                        .iter()
                        .filter_map(|id| {
                            rows.iter().find(|(row_id, _)| row_id == id).map(|(_, row)| row.clone())
                        })
                        .collect();
                    let chosen = if choice.pick == Pick::One {
                        chosen.into_iter().next().unwrap_or(Value::None)
                    } else {
                        Value::list(chosen)
                    };
                    walk.named.push(named_row(
                        &offered_choice,
                        &ids,
                        &names_of(&offered_choice, &ids, &value),
                        false,
                    ));
                    if row.is_some() {
                        return Some((value, chosen));
                    }
                    walk.pick.insert(choice.id.clone(), value);
                    walk.chosen.insert(choice.id.clone(), chosen);
                }
                Ok(Judged::Text(text)) => {
                    walk.answered.insert(key.clone());
                    walk.named.push(named_row(&offered_choice, &[], &text, false));
                    if let Some(into) = &choice.into {
                        walk.texts.push((into.clone(), text));
                    }
                }
                Err(findings) => {
                    walk.findings.extend(findings.into_iter().map(|mut finding| {
                        finding.choice = Some(key.clone());
                        finding
                    }));
                    return None;
                }
            }
            self.walk_choices(&choice.then, Some(&choice.id), picks, walk, &format!("{at}.then"));
            None
        }
    }

    /// A choice as offered now, with its options' rows by id.
    fn offered(
        &self,
        choice: &Choice,
        parent: Option<&str>,
        scope: &Dict,
        at: &str,
        defects: &mut Vec<Finding>,
    ) -> Result<(OfferedChoice, Vec<(String, Value)>), Finding> {
        let defect = |field: &str, error: String| {
            Finding::ruleset("ruleset_expression", Some(&choice.id), format!("{at}.{field}: {error}"))
        };
        let int = |field: &str, expression: &str| -> Result<i64, Finding> {
            match self.eval(expression, scope) {
                Ok(value) => as_int(&value).ok_or_else(|| defect(field, "gives no whole number".into())),
                Err(error) => Err(defect(field, error)),
            }
        };
        let label = match &choice.label_from {
            None => choice.label.clone(),
            Some(expression) => match self.eval(expression, scope) {
                Ok(Value::None) => choice.label.clone(),
                Ok(label) => render(&label),
                Err(error) => {
                    defects.push(Finding::ruleset(
                        "ruleset_label",
                        Some(&choice.id),
                        format!("{at}.label_from: {error}"),
                    ));
                    choice.label.clone()
                }
            },
        };
        let mut offered = OfferedChoice {
            id: choice.id.clone(),
            label,
            pick: choice.pick.name(),
            parent: parent.map(str::to_owned),
            row: None,
            options: Vec::new(),
            count: None,
            asks: None,
            points: None,
            values: None,
            max_length: (choice.pick == Pick::Text).then_some(choice.max_length),
            default: None,
            recommended: Vec::new(),
            last_resort: Vec::new(),
        };
        // Only the card reads it: one that can't be worked out leaves the choice for the player.
        if let Some(default) = &choice.default {
            match self.eval(default, scope).and_then(|value| json_safe(&value).map_err(|e| e.message())) {
                Ok(Json::Null) => {}
                Ok(default) => offered.default = Some(default),
                Err(error) => defects.push(Finding::ruleset(
                    "ruleset_default",
                    Some(&choice.id),
                    format!("{at}.default: {error}"),
                )),
            }
        }
        let lists = [
            ("recommended", &choice.recommended, &mut offered.recommended),
            ("last_resort", &choice.last_resort, &mut offered.last_resort),
        ];
        for (key, declared, list) in lists {
            let Some(expression) = declared else { continue };
            match self.eval(expression, scope).and_then(|value| option_ids(&value)) {
                Ok(ids) => *list = ids,
                Err(error) => defects.push(Finding::ruleset(
                    "ruleset_recommended",
                    Some(&choice.id),
                    format!("{at}.{key}: {error}"),
                )),
            }
        }
        if let Some(count) = &choice.count {
            offered.count = Some((int("count.min", &count.min)?, int("count.max", &count.max)?));
        }
        if let Some(points) = &choice.points {
            offered.points = Some(int("points", points)?);
        }
        if let Some(values) = &choice.values {
            let value = self.eval(values, scope).map_err(|error| defect("values", error))?;
            let Ok(Json::Array(items)) = json_safe(&value) else {
                return Err(defect("values", "gives no list".into()));
            };
            offered.values = Some(items);
        }
        let mut rows = Vec::new();
        if let Some(options) = &choice.options {
            let from = self.eval(&options.from, scope).map_err(|error| defect("options.from", error))?;
            for row in option_rows(&from) {
                let mut option_scope = scope.clone();
                option_scope.insert("option".into(), row.clone());
                let id = match self.eval(&options.id, &option_scope) {
                    Ok(Value::Str(id)) => id.to_string(),
                    Ok(Value::Int(id)) => id.to_string(),
                    Ok(_) => {
                        return Err(defect(
                            "options.id",
                            "gives no text or whole number for an option".into(),
                        ))
                    }
                    Err(error) => return Err(defect("options.id", error)),
                };
                let label = match self.eval(&options.label, &option_scope) {
                    Ok(Value::None) => id.clone(),
                    Ok(label) => render(&label),
                    Err(error) => return Err(defect("options.label", error)),
                };
                let words = |field: &str, expression: &Option<String>| match expression {
                    None => Ok(None),
                    Some(expression) => match self.eval(expression, &option_scope) {
                        Ok(value) => Ok(Some(render(&value)).filter(|text| !text.is_empty())),
                        Err(error) => Err(defect(field, error)),
                    },
                };
                let detail = words("options.detail", &options.detail)?;
                let aside = words("options.aside", &options.aside)?;
                let reason =
                    self.unmet(&options.requires, &option_scope, &format!("{at}.options.requires"), defects)?;
                let needs = match &options.needs {
                    None => Vec::new(),
                    Some(expression) => {
                        let value = self
                            .eval(expression, &option_scope)
                            .map_err(|error| defect("options.needs", error))?;
                        option_ids(&value).map_err(|error| defect("options.needs", error))?
                    }
                };
                let max = match &options.max {
                    None => None,
                    Some(expression) => {
                        let value = self
                            .eval(expression, &option_scope)
                            .map_err(|error| defect("options.max", error))?;
                        Some(as_int(&value).ok_or_else(|| {
                            defect("options.max", format!("gives no whole number for option '{id}'"))
                        })?)
                    }
                };
                if rows.iter().any(|(known, _)| *known == id) {
                    return Err(defect("options.id", format!("gives the id '{id}' to two options")));
                }
                offered.options.push(OfferedOption {
                    id: id.clone(),
                    label,
                    detail,
                    aside,
                    available: reason.is_none(),
                    reason,
                    needs,
                    max,
                });
                rows.push((id, row));
            }
        }
        close_unmet_needs(&mut offered);
        Ok((offered, rows))
    }

    /// What `amount` points on `option` cost: the declared cost, or the amount itself.
    fn cost(
        &self,
        choice: &Choice,
        option: &str,
        amount: i64,
        scope: &Dict,
        at: &str,
    ) -> Result<i64, Finding> {
        let Some(expression) = choice.options.as_ref().and_then(|options| options.cost.as_ref()) else {
            return Ok(amount);
        };
        let options = choice.options.as_ref().expect("has a cost");
        let from = self.eval(&options.from, scope).map_err(|error| {
            Finding::ruleset("ruleset_expression", Some(&choice.id), format!("{at}.options.from: {error}"))
        })?;
        let row = option_rows(&from)
            .into_iter()
            .find(|row| {
                let mut option_scope = scope.clone();
                option_scope.insert("option".into(), row.clone());
                matches!(self.eval(&options.id, &option_scope), Ok(id) if render(&id) == option)
            })
            .unwrap_or(Value::None);
        let mut cost_scope = scope.clone();
        cost_scope.insert("option".into(), row);
        cost_scope.insert("amount".into(), Value::Int(amount));
        match self.eval(expression, &cost_scope) {
            Ok(value) => as_int(&value).ok_or_else(|| {
                Finding::ruleset(
                    "ruleset_expression",
                    Some(&choice.id),
                    format!("{at}.options.cost gives no whole number for {amount} on '{option}'"),
                )
            }),
            Err(error) => Err(Finding::ruleset(
                "ruleset_expression",
                Some(&choice.id),
                format!("{at}.options.cost: {error}"),
            )),
        }
    }

    /// The reason of the first requirement that doesn't hold, if any. A placeholder in it that
    /// reads nothing is added to `defects`.
    fn unmet(
        &self,
        requires: &[Requirement],
        scope: &Dict,
        path: &str,
        defects: &mut Vec<Finding>,
    ) -> Result<Option<String>, Finding> {
        for (index, requirement) in requires.iter().enumerate() {
            match self.eval(&requirement.condition, scope) {
                Ok(value) if value.truthy() => {}
                Ok(_) => {
                    let at = format!("{path}[{index}].reason");
                    return Ok(Some(self.fill(&requirement.reason, scope, &at, defects)));
                }
                Err(error) => {
                    return Err(Finding::ruleset(
                        "ruleset_expression",
                        None,
                        format!("{path}[{index}].condition: {error}"),
                    ))
                }
            }
        }
        Ok(None)
    }

    /// A requirement's reason with each placeholder filled from the scope
    /// ([`format::template_parts`]). A placeholder that reads nothing is left out of the
    /// sentence the player reads, and reported in `defects`.
    fn fill(&self, template: &str, scope: &Dict, at: &str, defects: &mut Vec<Finding>) -> String {
        let mut out = String::new();
        for part in format::template_parts(template) {
            match part {
                format::TemplatePart::Text(text) => out.push_str(text),
                format::TemplatePart::Field(field) => match self.eval(field, scope) {
                    Ok(Value::None) => defects.push(Finding::ruleset(
                        "ruleset_reason_placeholder",
                        None,
                        format!("{at}: {{{field}}} reads nothing for this character."),
                    )),
                    Ok(value) => out.push_str(&render(&value)),
                    Err(error) => defects.push(Finding::ruleset(
                        "ruleset_reason_placeholder",
                        None,
                        format!("{at}: {{{field}}}: {error}"),
                    )),
                },
            }
        }
        out
    }

    fn eval(&self, expression: &str, scope: &Dict) -> Result<Value, String> {
        let empty = Dict::new();
        let combat = Value::dict(Dict::new());
        let context = EvalContext {
            params: &empty,
            vars: scope,
            entities: &empty,
            combat_state: &combat,
            ruleset_config: self.host.ruleset_config(),
            definitions: self.host.definitions(),
            budget: None,
            required_inputs: false,
        };
        evaluate_expression(expression, &context).map_err(|error| error.to_string())
    }

    /// What an expression about `character` reads before any choice.
    fn scope(&self, character: &Character, campaign: &Json) -> Dict {
        let mut scope = Dict::new();
        scope.insert("character".into(), character.participant());
        scope.insert("state".into(), Value::from_json(&character.state));
        scope.insert("campaign".into(), Value::from_json(campaign));
        scope
    }

    /// Each derived field's value for `character`, in order, or why it couldn't be computed.
    fn derive(&self, character: &Character, campaign: &Json) -> Vec<(String, Result<Json, String>)> {
        self.calculate(&self.building.derive, "derive", self.scope(character, campaign), &character.state)
    }

    /// The value each calculation of the list at `path` gives its field, in order, or why it
    /// couldn't be computed.
    fn calculate(
        &self,
        calculations: &[Calculation],
        path: &str,
        mut scope: Dict,
        state: &Json,
    ) -> Vec<(String, Result<Json, String>)> {
        let mut state = to_dict(state);
        let mut out = Vec::new();
        for (index, calculation) in calculations.iter().enumerate() {
            scope.insert("state".into(), Value::dict(state.clone()));
            let at = format!("{}.{path}[{index}]", format::SECTION);
            if let Some(condition) = &calculation.condition {
                match self.eval(condition, &scope) {
                    Ok(value) if value.truthy() => {}
                    Ok(_) => continue,
                    Err(error) => {
                        out.push((calculation.field.clone(), Err(format!("{at}.condition: {error}"))));
                        continue;
                    }
                }
            }
            let value = self
                .eval(&calculation.value, &scope)
                .and_then(|value| json_safe(&value).map_err(|error| error.message()));
            match value {
                Ok(json) => {
                    // Later calculations read earlier ones.
                    let _ = nested_set(&mut state, &calculation.field, Value::from_json(&json));
                    out.push((calculation.field.clone(), Ok(json)));
                }
                Err(error) => out.push((calculation.field.clone(), Err(format!("{at}.set.value: {error}")))),
            }
        }
        out
    }

    /// Run one of the Ruleset's tools on an in-memory copy of `character`, with the apply tool's
    /// two parameters and `extra`. Dice come from `seed`. The run's bridge is returned with the
    /// result, so the caller decides what, if anything, is kept.
    fn run_tool(
        &self,
        tool_name: &str,
        character: &Character,
        campaign: &Json,
        (extra, seed): (Dict, u64),
    ) -> Result<(sylvia_engine::exec::ToolResult, MemoryStateBridge), String> {
        let Some(tool) = self.host.tool(tool_name) else {
            return Err(format!("The tool '{tool_name}' is not in the runtime."));
        };
        // The bridge holds mappings only: a missing sheet, state or campaign is an empty one.
        let mapping = |value: &Json| if value.is_object() { value.clone() } else { json!({}) };
        let participant = json!({
            "package_id": self.package_id,
            "kind": character.kind,
            "schema_id": character.schema_id,
            "data": mapping(&character.data),
        });
        let mut participants = Dict::new();
        participants.insert(CHARACTER_ID.into(), Value::from_json(&participant));
        let mut entities = Dict::new();
        entities.insert(CHARACTER_ID.into(), Value::from_json(&mapping(&character.state)));
        let mut roots = Dict::new();
        let mut state = mapping(campaign);
        if let Some(combat) = state.as_object_mut().and_then(|state| state.remove(FIGHT)) {
            roots.insert(format!("{}.{FIGHT}", self.package_id), Value::from_json(&mapping(&combat)));
        }
        roots.insert(format!("{}.state", self.package_id), Value::from_json(&state));
        roots.insert(format!("{}.entities", self.package_id), Value::dict(entities));
        let mut bridge = MemoryStateBridge::new(&self.package_id, &roots, Some(&participants))
            .map_err(|error| error.message())?;
        let mut given = extra;
        // The format's character parameters both name the one character of the run.
        for name in format::APPLY_PARAMETERS {
            given.insert(name.into(), Value::str(CHARACTER_ID));
        }
        let parameters = runtime_parameters(tool, &given, &bridge, false).map_err(|error| error.message())?;
        let mut dice = Dice::new();
        let host = self.host.clone();
        // In play an action goes on with nothing for a value it can't work out. On a sheet that gap
        // would be saved, so here it stops the call and says which value it was.
        let budget = ExecutionBudget::default();
        let executed = dice
            .use_roll_source(Box::new(sylvia_engine::dice_stream::DiceStream::from_u64(seed)), |dice| {
                execute_tool(
                    tool_name,
                    &parameters,
                    &*host,
                    Some(&mut bridge),
                    Combat::Bridge,
                    Some(&budget),
                    dice,
                    None,
                    Some(ProcedureExecutor { depth: 0, combat: Combat::Bridge }),
                    NestedMode::Package,
                )
            })
            .0;
        let result = executed.map_err(|error| error.message())?;
        if !result.success {
            return Err(result.error.clone().unwrap_or_else(|| "The tool refused without a reason.".into()));
        }
        if budget.failures.get() > 0 {
            return Err(failed_values::described(&budget.failed_values.borrow()));
        }
        Ok((result, bridge))
    }

    /// `character` as a rules update to this package leaves it: what the declaration's
    /// `after_update` tool makes of what earlier versions saved. Unchanged when it declares none. The
    /// tool runs again on its own result, which has to change nothing: a campaign may take many
    /// updates. `Err` says what the Ruleset got wrong, and the character stays as it was.
    pub fn after_update(&self, character: &Character, campaign: &Json) -> Result<Character, String> {
        let Some(tool) = &self.building.after_update else { return Ok(character.clone()) };
        let once = self.settled(tool, character, campaign)?;
        if self.settled(tool, &once, campaign)? != once {
            return Err(format!("Running '{tool}' a second time changes the character again."));
        }
        if once.data != character.data {
            self.check_sheet(&once)?;
        }
        // What was wrong with a saved field before isn't this tool's doing.
        let written = written_fields(&character.state, &once.state);
        let known = self.state_faults(&written, character);
        let wrong: Vec<String> =
            self.state_faults(&written, &once).into_iter().filter(|fault| !known.contains(fault)).collect();
        if !wrong.is_empty() {
            return Err(format!("The state the rules made is wrong: {}", wrong.join("; ")));
        }
        Ok(once)
    }

    /// The sheet and state one run of `tool` leaves.
    fn settled(&self, tool: &str, character: &Character, campaign: &Json) -> Result<Character, String> {
        let (_, bridge) = self.run_tool(tool, character, campaign, (Dict::new(), 0))?;
        left_by(&bridge, character)
    }

    /// What the flow's facts tool publishes for `character`, as the `facts` root; nothing it
    /// writes is kept. `None` when the flow declares none.
    fn facts(&self, flow: &Flow, character: &Character, campaign: &Json) -> Result<Option<Value>, String> {
        let Some(tool) = &flow.facts else { return Ok(None) };
        let (result, _) = self.run_tool(tool, character, campaign, (Dict::new(), 0))?;
        Ok(Some(match result.public_context {
            Some(published @ Value::Dict(_)) => published,
            _ => Value::dict(Dict::new()),
        }))
    }

    /// Run the flow's apply tool on a copy of `character`.
    fn run_apply(
        &self,
        flow: &Flow,
        character: &Character,
        walk: &Walk,
        campaign: &Json,
        seed: &str,
        stage: Stage,
    ) -> Result<(Character, Json), Refusal> {
        let defect = |reason: String| Refusal::one(Finding::ruleset("checked_then_refused", None, reason));
        let basis = json!({
            "seed": seed,
            "package_id": self.package_id,
            "stage": stage.name(),
            "picks": walk.pick_json().map_err(unwritable("answers"))?,
        });
        let digest = sylvia_base::hash::sha256(canonical_json_bytes(&basis));
        let seed = u64::from_be_bytes(digest[..8].try_into().expect("eight bytes"));
        // Supplied by the engine, never by a caller, so the tool doesn't declare them; the
        // ruleset check's name rule reads the same list.
        let [picks, chosen] = format::APPLY_INPUTS;
        let mut extra = Dict::new();
        extra.insert(picks.into(), Value::dict(walk.pick.clone()));
        extra.insert(chosen.into(), Value::dict(walk.chosen.clone()));
        let (result, bridge) =
            self.run_tool(&flow.apply, character, campaign, (extra, seed)).map_err(defect)?;
        let next = left_by(&bridge, character).map_err(defect)?;
        // What the tool published; its variables, parameters included, stay with the run.
        let context = match &result.public_context {
            Some(Value::Dict(map)) => (**map).clone(),
            _ => Dict::new(),
        };
        Ok((next, to_json(&context).map_err(unwritable("summary"))?))
    }

    /// The sheet against the participant's schema, and the state fields this level wrote against
    /// the kind that describes its entity. A field another tool wrote earlier, declared or not, is
    /// that tool's and never refuses a level here.
    fn check_result(&self, before: &Character, character: &Character) -> Result<(), Refusal> {
        let refuse = |error: String| Refusal::one(Finding::ruleset("ruleset_result_schema", None, error));
        self.check_sheet(character).map_err(refuse)?;
        let wrong = self.state_faults(&written_fields(&before.state, &character.state), character);
        let Some((_, kind)) = self.entity.as_ref().filter(|_| !wrong.is_empty()) else { return Ok(()) };
        Err(refuse(format!("The state the rules made doesn't fit kind '{kind}': {}", wrong.join("; "))))
    }

    fn check_sheet(&self, character: &Character) -> Result<(), String> {
        let Some(participant) = &self.participant else { return Ok(()) };
        sylvia_domain::schema_admission::validate_json_value(
            &character.data,
            &participant.schema,
            "character",
        )
        .map_err(|error| {
            format!("The sheet the rules made doesn't fit the package's schema: {}", error.message())
        })
    }

    /// What is wrong with `fields` of the character's state, by the kind that describes its entity.
    fn state_faults(&self, fields: &BTreeSet<&str>, character: &Character) -> Vec<String> {
        let Some((declarations, kind)) = &self.entity else { return Vec::new() };
        let mut wrong: Vec<String> = Vec::new();
        for field in fields {
            let field = *field;
            match character.state.get(field) {
                Some(value) => wrong.extend(
                    declarations
                        .validate(kind, &[field.to_owned()], value)
                        .into_iter()
                        .map(|found| found.message),
                ),
                None if declarations.kinds[kind].required.contains(field) => {
                    wrong.push(format!("'{field}' is required and was removed"));
                }
                None => {}
            }
        }
        wrong
    }
}

/// `character` as a run left it.
fn left_by(bridge: &MemoryStateBridge, character: &Character) -> Result<Character, String> {
    let read =
        |value: Result<Value, _>| value.and_then(|value| json_safe(&value)).map_err(|error| error.message());
    let mut participant = read(bridge.get_participant(CHARACTER_ID))?;
    let state = read(bridge.get_entity(CHARACTER_ID))?;
    match participant.get_mut("data") {
        Some(data) if state.is_object() => Ok(Character { data: data.take(), state, ..character.clone() }),
        _ => Err("The tool left no character.".into()),
    }
}

/// Why choices outside a level aren't open.
const NOTHING_TO_CHOOSE: &str = "There's nothing to choose for this character now.";

/// Closes `offer` when it is for choices outside a level and `walk` found none to make. A mistake in the
/// rules can hide a choice, so then the offer stays and says so.
fn closes(stage: Stage, walk: &Walk, offer: &mut Offer) -> bool {
    let nothing = stage == Stage::BetweenLevels
        && walk.offered.is_empty()
        && !offer.findings.iter().any(Finding::refuses);
    if nothing {
        offer.open = false;
        offer.reason = Some(NOTHING_TO_CHOOSE.into());
    }
    nothing
}

/// What is wrong with `picks` as a whole: a choice on offer without an answer, and answers to
/// choices that aren't on offer. What is wrong with one answer is the walk's own finding.
fn misplaced(walk: &Walk, picks: &Json) -> Vec<Finding> {
    let mut findings = Vec::new();
    for choice in &walk.offered {
        if choice.answer(picks).is_none() && !choice.optional() {
            findings.push(Finding::player(
                "choice_missing",
                &choice.key(),
                Json::Null,
                allowed_of(choice),
                format!("Choose {}.", choice.label),
            ));
        }
    }
    if !picks.is_object() && !picks.is_null() {
        findings.push(Finding {
            code: "answer_type",
            choice: None,
            given: picks.clone(),
            allowed: Json::Null,
            reason: "Give the answers as a mapping from each choice to its answer.".into(),
        });
    }
    let offered_keys = || Json::Array(walk.offered.iter().map(|choice| Json::from(choice.key())).collect());
    for (id, given) in picks.as_object().into_iter().flatten() {
        let rows: Vec<&OfferedChoice> = walk.offered.iter().filter(|choice| &choice.id == id).collect();
        if rows.is_empty() {
            findings.push(Finding::player(
                "choice_unknown",
                id,
                given.clone(),
                offered_keys(),
                "This isn't one of the choices on offer now.",
            ));
        } else if rows.iter().any(|choice| choice.row.is_some()) {
            // A repeated choice: a mapping from each row to its answer, and only those rows.
            let Some(answers) = given.as_object() else {
                findings.push(Finding::player(
                    "answer_type",
                    id,
                    given.clone(),
                    Json::Array(rows.iter().map(|choice| Json::from(choice.key())).collect()),
                    format!(
                        "Answer {} with a mapping from each of its rows to that row's answer.",
                        rows[0].label
                    ),
                ));
                continue;
            };
            for (row, answer) in answers {
                if !rows.iter().any(|choice| choice.row.as_ref() == Some(row)) {
                    findings.push(Finding::player(
                        "choice_unknown",
                        &format!("{id}.{row}"),
                        answer.clone(),
                        offered_keys(),
                        "This isn't one of the choices on offer now.",
                    ));
                }
            }
        }
    }
    findings
}

/// The top-level fields that differ between two states: added, changed or removed.
fn written_fields<'a>(before: &'a Json, after: &'a Json) -> BTreeSet<&'a str> {
    [before, after]
        .into_iter()
        .filter_map(Json::as_object)
        .flat_map(|fields| fields.keys())
        .filter(|field| before.get(field.as_str()) != after.get(field.as_str()))
        .map(String::as_str)
        .collect()
}

/// Answers that all pass, with the offer they answer.
struct Checked {
    walk: Walk,
    offer: Offer,
}

/// The walk's running answers.
struct Walk {
    scope: Dict,
    offered: Vec<OfferedChoice>,
    findings: Vec<Finding>,
    /// The keys of the choices whose answer is allowed.
    answered: BTreeSet<String>,
    pick: Dict,
    chosen: Dict,
    /// `(into, answer)` for each answered text choice.
    texts: Vec<(String, String)>,
    /// The choices in the player's words ([`format::NAMED_FIELDS`]), in the order they are asked.
    named: Vec<Value>,
}

impl Walk {
    /// The scope with the answers so far.
    fn scope_now(&self) -> Dict {
        let mut scope = self.scope.clone();
        scope.insert("pick".into(), Value::dict(self.pick.clone()));
        scope.insert("chosen".into(), Value::dict(self.chosen.clone()));
        scope
    }

    fn pick_json(&self) -> Result<Json, String> {
        to_json(&self.pick)
    }

    /// Every choice on offer as still to make, when no answer picks anything: a level goes ahead on
    /// optional choices left alone, and outside one there would be nothing to record.
    fn undecided(&self) -> Vec<Finding> {
        if !self.texts.is_empty() || self.pick.values().any(picks_something) {
            return Vec::new();
        }
        let missing = |choice: &OfferedChoice| {
            let reason = format!("Choose {}.", choice.label);
            Finding::player("choice_missing", &choice.key(), Json::Null, allowed_of(choice), reason)
        };
        self.offered.iter().map(missing).collect()
    }
}

/// Whether `answer`, or a row of it, picks anything: an empty list leaves an optional choice alone.
fn picks_something(answer: &Value) -> bool {
    match answer {
        Value::Dict(rows) => rows.values().any(picks_something),
        Value::List(items) => !items.is_empty(),
        _ => true,
    }
}

/// A judged answer: the value `pick.<id>` holds and the option ids it chose, or a text answer.
enum Judged {
    Pick(Value, Vec<String>),
    Text(String),
}

/// A list with fewer options left than the rules give asks for the ones there are.
fn ask_for_what_is_left(choice: &mut OfferedChoice) {
    let available = choice.options.iter().filter(|option| option.available).count() as i64;
    if let Some((min, _)) = choice.count.filter(|(min, _)| choice.pick == "many" && *min > available) {
        choice.asks = Some(min);
        choice.count = Some((available, available));
    }
}

/// Whether the options on offer can answer `choice` at all: one available option for `one` and
/// `allocate`, enough of them for `many`'s least count, one slot per value for `assign`.
fn answerable(choice: &OfferedChoice) -> bool {
    let available = choice.options.iter().filter(|option| option.available).count();
    match choice.pick {
        "text" => true,
        "many" => available as i64 >= choice.count.map_or(1, |(min, _)| min),
        "assign" => available == choice.values.as_ref().map_or(0, Vec::len),
        _ => available > 0,
    }
}

/// Makes each option unavailable that can't be picked with everything it needs: something it needs
/// isn't on offer, or there is no room for all of them.
fn close_unmet_needs(choice: &mut OfferedChoice) {
    let room = choice.count.map_or(i64::MAX, |(_, max)| max);
    loop {
        let closed = choice.options.iter().position(|option| {
            option.available
                && !option.needs.is_empty()
                && picked_with(&choice.options, &option.id)
                    .is_none_or(|all| i64::try_from(all.len()).is_ok_and(|size| size > room))
        });
        let Some(index) = closed else { return };
        let needs = named_options(&choice.options, &choice.options[index].needs);
        let option = &mut choice.options[index];
        option.available = false;
        option.reason = Some(format!("Needs {needs}."));
    }
}

/// `id` and every option that has to be picked with it, or `None` when one isn't on offer.
fn picked_with(options: &[OfferedOption], id: &str) -> Option<Vec<String>> {
    let mut all = vec![id.to_owned()];
    let mut next = 0;
    while let Some(id) = all.get(next).cloned() {
        let option = options.iter().find(|option| option.id == id && option.available)?;
        for need in &option.needs {
            if !all.contains(need) {
                all.push(need.clone());
            }
        }
        next += 1;
    }
    Some(all)
}

/// The options `ids` in player words.
fn named_options(options: &[OfferedOption], ids: &[String]) -> String {
    let names: Vec<&str> = ids
        .iter()
        .map(|id| options.iter().find(|option| option.id == *id).map_or(id.as_str(), |option| &option.label))
        .collect();
    names.join(" and ")
}

/// The options `ids` as an answer names them: their labels in the order picked, each with its
/// amount where `value` gives one.
fn names_of(choice: &OfferedChoice, ids: &[String], value: &Value) -> String {
    let name = |id: &String| {
        let label = named_options(&choice.options, std::slice::from_ref(id));
        match value {
            Value::Dict(amounts) => match amounts.get(id.as_str()) {
                Some(amount) => format!("{label} {}", render(amount)),
                None => label,
            },
            _ => label,
        }
    };
    ids.iter().map(name).collect::<Vec<_>>().join(", ")
}

/// One row of the action's `named` input. The label and the text are a Ruleset's or a player's
/// words, so each is one line.
fn named_row(choice: &OfferedChoice, ids: &[String], text: &str, nothing_left: bool) -> Value {
    let more = match choice.count {
        Some((_, max)) if !nothing_left => (max - ids.len() as i64).max(0),
        _ => 0,
    };
    let values = [
        Value::str(choice.id.as_str()),
        Value::str(guide::line(&choice.label)),
        Value::list(ids.iter().map(|id| Value::str(id.as_str())).collect()),
        Value::str(guide::line(text)),
        Value::Int(more),
        Value::Bool(nothing_left),
    ];
    Value::dict(format::NAMED_FIELDS.iter().map(|field| (*field).into()).zip(values).collect())
}

fn allowed_of(choice: &OfferedChoice) -> Json {
    Json::Array(
        choice
            .options
            .iter()
            .filter(|option| option.available)
            .map(|option| Json::from(option.id.as_str()))
            .collect(),
    )
}

/// Check one answer against its offered choice.
fn judge(
    choice: &Choice,
    offered: &OfferedChoice,
    answer: &Json,
    cost: impl Fn(&str, i64) -> Result<i64, Finding>,
) -> Result<Judged, Vec<Finding>> {
    let id = choice.id.as_str();
    let allowed = allowed_of(offered);
    let wrong_type = |expected: &str| {
        vec![Finding::player(
            "answer_type",
            id,
            answer.clone(),
            allowed.clone(),
            format!("Answer {} with {expected}.", offered.label),
        )]
    };
    let option = |given: &str| -> Result<(), Finding> {
        match offered.options.iter().find(|option| option.id == given) {
            None => Err(Finding::player(
                "option_unknown",
                id,
                Json::from(given),
                allowed.clone(),
                format!("'{given}' isn't one of the options for {}.", offered.label),
            )),
            Some(option) if !option.available => Err(Finding::player(
                "option_unavailable",
                id,
                Json::from(given),
                allowed.clone(),
                option.reason.clone().unwrap_or_else(|| format!("{} isn't available.", option.label)),
            )),
            Some(_) => Ok(()),
        }
    };
    match choice.pick {
        Pick::One => {
            let Some(given) = answer.as_str() else { return Err(wrong_type("one option")) };
            option(given).map_err(|finding| vec![finding])?;
            Ok(Judged::Pick(Value::str(given), vec![given.to_owned()]))
        }
        Pick::Many => {
            let Some(items) = answer.as_array() else { return Err(wrong_type("a list of options")) };
            let mut ids: Vec<String> = Vec::new();
            let mut findings = Vec::new();
            for item in items {
                let Some(given) = item.as_str() else { return Err(wrong_type("a list of options")) };
                if ids.iter().any(|known| known == given) {
                    findings.push(Finding::player(
                        "duplicate",
                        id,
                        Json::from(given),
                        allowed.clone(),
                        format!("'{given}' is chosen twice."),
                    ));
                    continue;
                }
                if let Err(finding) = option(given) {
                    findings.push(finding);
                }
                ids.push(given.to_owned());
            }
            for option in offered.options.iter().filter(|option| option.available) {
                let without: Vec<String> =
                    option.needs.iter().filter(|need| !ids.contains(need)).cloned().collect();
                if ids.contains(&option.id) && !without.is_empty() {
                    let needs = named_options(&offered.options, &without);
                    findings.push(Finding::player(
                        "option_needs",
                        id,
                        Json::from(option.id.as_str()),
                        Json::from(without),
                        format!("{} needs {needs} too.", option.label),
                    ));
                }
            }
            let (min, max) = offered.count.unwrap_or((0, i64::MAX));
            let count = ids.len() as i64;
            if count < min || count > max {
                let wanted = if min == max { format!("{min}") } else { format!("{min} to {max}") };
                findings.push(Finding::player(
                    "count_wrong",
                    id,
                    answer.clone(),
                    serde_json::json!({"min": min, "max": max}),
                    format!("Choose {wanted} for {}, not {count}.", offered.label),
                ));
            }
            if !findings.is_empty() {
                return Err(findings);
            }
            Ok(Judged::Pick(Value::list(ids.iter().map(|id| Value::str(id.as_str())).collect()), ids))
        }
        Pick::Allocate => {
            let Some(map) = answer.as_object() else { return Err(wrong_type("points for each option")) };
            let mut findings = Vec::new();
            let mut total = 0_i64;
            let mut ids = Vec::new();
            let mut value = Dict::new();
            for (given, amount) in map {
                let Some(amount) = amount.as_i64().filter(|amount| *amount >= 0) else {
                    return Err(wrong_type("a whole number of points, 0 or more, for each option"));
                };
                if let Err(finding) = option(given.as_str()) {
                    findings.push(finding);
                    continue;
                }
                let max =
                    offered.options.iter().find(|option| option.id == *given).and_then(|option| option.max);
                if let Some(max) = max.filter(|max| amount > *max) {
                    findings.push(Finding::player(
                        "allocation_over_max",
                        id,
                        serde_json::json!({given.as_str(): amount}),
                        serde_json::json!({given.as_str(): max}),
                        format!("At most {max} on {given}."),
                    ));
                    continue;
                }
                let cost = match cost(given.as_str(), amount) {
                    Ok(cost) => cost,
                    Err(finding) => return Err(vec![finding]),
                };
                // The amounts come from a player or a model: a sum past the integer range is a
                // wrong total, never a crash.
                let Some(sum) = total.checked_add(cost) else {
                    return Err(vec![Finding::player(
                        "allocation_total",
                        id,
                        answer.clone(),
                        Json::from(offered.points.unwrap_or(0)),
                        format!("Spend exactly {} on {}.", offered.points.unwrap_or(0), offered.label),
                    )]);
                };
                total = sum;
                value.insert(given.clone(), Value::Int(amount));
                if amount > 0 {
                    ids.push(given.clone());
                }
            }
            let points = offered.points.unwrap_or(0);
            if findings.is_empty() && total != points {
                findings.push(Finding::player(
                    "allocation_total",
                    id,
                    answer.clone(),
                    Json::from(points),
                    format!("Spend exactly {points} on {}; these cost {total}.", offered.label),
                ));
            }
            if !findings.is_empty() {
                return Err(findings);
            }
            Ok(Judged::Pick(Value::dict(value), ids))
        }
        Pick::Assign => {
            let Some(map) = answer.as_object() else { return Err(wrong_type("one value for each option")) };
            let mut findings = Vec::new();
            for given in map.keys() {
                if let Err(finding) = option(given.as_str()) {
                    findings.push(finding);
                }
            }
            let slots: Vec<&OfferedOption> =
                offered.options.iter().filter(|option| option.available).collect();
            let missing: Vec<&str> = slots
                .iter()
                .filter(|slot| !map.contains_key(&slot.id))
                .map(|slot| slot.id.as_str())
                .collect();
            let values = offered.values.clone().unwrap_or_default();
            let mut remaining = values.clone();
            let mut unmatched = Vec::new();
            for given in map.values() {
                match remaining.iter().position(|value| value == given) {
                    Some(index) => {
                        remaining.remove(index);
                    }
                    None => unmatched.push(given.clone()),
                }
            }
            if findings.is_empty() && (!missing.is_empty() || !unmatched.is_empty() || !remaining.is_empty())
            {
                findings.push(Finding::player(
                    "assign_mismatch",
                    id,
                    answer.clone(),
                    serde_json::json!({"options": allowed.clone(), "values": values}),
                    format!("Give each of {} one of the values, using each value once.", offered.label),
                ));
            }
            if !findings.is_empty() {
                return Err(findings);
            }
            let value: Dict = map.iter().map(|(key, item)| (key.clone(), Value::from_json(item))).collect();
            Ok(Judged::Pick(Value::dict(value), map.keys().cloned().collect()))
        }
        Pick::Text => {
            let Some(text) = answer.as_str() else { return Err(wrong_type("text")) };
            let trimmed = text.trim();
            let length = trimmed.chars().count();
            if length == 0 || length > choice.max_length || trimmed.chars().any(char::is_control) {
                return Err(vec![Finding::player(
                    "text_invalid",
                    id,
                    answer.clone(),
                    serde_json::json!({"max_length": choice.max_length}),
                    format!("Write 1 to {} characters on one line for {}.", choice.max_length, offered.label),
                )]);
            }
            Ok(Judged::Text(trimmed.to_owned()))
        }
    }
}

/// An options list as rows: a list's items, or a mapping's values with their key as `id` when
/// they have none. A scalar becomes `{id: scalar}`.
fn option_rows(from: &Value) -> Vec<Value> {
    let row = |id: Option<&str>, item: &Value| -> Value {
        match item {
            Value::Dict(map) => {
                let mut map = (**map).clone();
                if let Some(id) = id {
                    map.entry("id".into()).or_insert_with(|| Value::str(id));
                }
                Value::dict(map)
            }
            scalar => {
                let mut map = Dict::new();
                match id {
                    Some(id) => {
                        map.insert("id".into(), Value::str(id));
                        map.insert("value".into(), scalar.clone());
                    }
                    None => {
                        map.insert("id".into(), scalar.clone());
                    }
                }
                Value::dict(map)
            }
        }
    };
    match from {
        Value::List(items) | Value::Tuple(items) => items.iter().map(|item| row(None, item)).collect(),
        Value::Dict(map) => map.iter().map(|(key, item)| row(Some(key), item)).collect(),
        _ => Vec::new(),
    }
}

/// A list of option ids an expression gave; null is an empty one.
fn option_ids(value: &Value) -> Result<Vec<String>, String> {
    match json_safe(value) {
        Ok(Json::Null) => Ok(Vec::new()),
        Ok(Json::Array(ids)) if ids.iter().all(Json::is_string) => {
            Ok(ids.iter().filter_map(Json::as_str).map(str::to_owned).collect())
        }
        _ => Err("gives no list of option ids".into()),
    }
}

fn as_int(value: &Value) -> Option<i64> {
    match value {
        Value::Int(number) => Some(*number),
        Value::Float(number) if number.fract() == 0.0 && number.is_finite() => Some(*number as i64),
        _ => None,
    }
}

fn render(value: &Value) -> String {
    match value {
        Value::None => String::new(),
        Value::Str(text) => text.to_string(),
        other => other.to_str(),
    }
}

/// A JSON mapping as engine values; anything else is an empty mapping.
fn to_dict(value: &Json) -> Dict {
    match Value::from_json(value) {
        Value::Dict(map) => (*map).clone(),
        _ => Dict::new(),
    }
}

/// Engine values as JSON, or why they can't be written (a number that isn't finite, a function).
fn to_json(dict: &Dict) -> Result<Json, String> {
    json_safe(&Value::dict(dict.clone())).map_err(|error| error.message())
}

/// A refusal for a result that can't be written: the character is never blanked instead.
fn unwritable(what: &'static str) -> impl Fn(String) -> Refusal {
    move |error| {
        Refusal::one(Finding::ruleset(
            "ruleset_unwritable",
            None,
            format!("The {what} the rules made can't be written: {error}"),
        ))
    }
}

/// A dotted field of a JSON value, `null` when absent.
fn json_get(value: &Json, path: &str) -> Json {
    json_safe(&nested_get(&Value::from_json(value), path)).unwrap_or(Json::Null)
}

/// `number` as the saved value's kind: whole when the saved value was.
fn number_like(saved: &Json, number: f64) -> Json {
    if saved.is_i64() && number.fract() == 0.0 {
        Json::from(number as i64)
    } else {
        Json::from(number)
    }
}

#[cfg(test)]
#[path = "character_building_tests.rs"]
mod tests;
