//! A flow's answers carried out in a campaign by the Ruleset's own action: a level taken
//! (`advancement.action`), or a choice made outside one (`between_levels.action`).
//!
//! The action runs as any other: on the campaign's state, with the campaign's dice, in the
//! ordinary transaction. The engine does the two things a Ruleset can't. Before the action it
//! checks the picks against the choices on offer ([`Rules::begin_level`]), so a wrong or missing
//! answer changes nothing. After it, [`Level::finish`] adds what every built character gets: the
//! text answers, the derived fields and the check against the package's schemas. An action that
//! leaves the character as it was (the player kept the current level) finishes nothing. What was picked
//! has to be on the character afterwards ([`Level::unsaved`]).

use super::{
    picks_something, to_dict, Character, Checked, Disagreement, OfferedChoice, Refusal, Rules, Stage, FIGHT,
};
use serde_json::json;
use sylvia_base::{Json, JsonMap};
use sylvia_engine::exec::bridge::{json_safe, MemoryStateBridge};
use sylvia_engine::exec::StateBridge;
use sylvia_engine::expr::{Dict, Value};
use sylvia_engine::ruleset::character_building::{ACTION_INPUTS, ACTION_PARAMETERS};

/// Why a level wasn't taken.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum NotTaken {
    /// The answers, or the character, aren't ready for it. The first line is for the player; all
    /// of them are for the Game Master.
    Refused(Vec<String>),
    /// The Ruleset is at fault.
    Defect(String),
}

/// A level whose picks passed, until its action has run.
pub(crate) struct Level<'a> {
    rules: &'a Rules,
    stage: Stage,
    id: String,
    before: Character,
    campaign: Json,
    checked: Checked,
}

impl Rules {
    /// The character `id` as the campaign holds them, or why these rules can't level them.
    pub(crate) fn character_of(
        &self,
        id: &str,
        state: &JsonMap,
        participants: &JsonMap,
    ) -> Result<Character, &'static str> {
        let participant = participants.get(id).ok_or("That character isn't in this campaign.")?;
        let text = |key: &str| participant.get(key).and_then(Json::as_str).unwrap_or_default().to_owned();
        if text("kind") != self.building.participant_kind {
            return Err("These rules don't give levels to that kind of character.");
        }
        let held = state
            .get(&format!("{}.entities", self.package_id))
            .and_then(|entities| entities.get(id))
            .ok_or("That character isn't in play yet.")?;
        Ok(Character {
            kind: text("kind"),
            schema_id: text("schema_id"),
            data: participant.get("data").cloned().unwrap_or_else(|| json!({})),
            state: held.clone(),
        })
    }

    /// Check the picks in `parameters` for the character they name, in the campaign as it stands.
    pub(crate) fn begin_level(
        &self,
        stage: Stage,
        parameters: &JsonMap,
        state: &JsonMap,
        participants: &JsonMap,
    ) -> Result<Level<'_>, NotTaken> {
        let refuse = |line: &str| Err(NotTaken::Refused(vec![line.to_owned()]));
        let [character, character_state, picks] = ACTION_PARAMETERS;
        let id = |name: &str| parameters.get(name).and_then(Json::as_str);
        let (Some(id), Some(state_id)) = (id(character), id(character_state)) else {
            return refuse("Name the character.");
        };
        if id != state_id {
            return refuse("Input 'character' and input 'character_state' must name the same character.");
        }
        let before = match self.character_of(id, state, participants) {
            Ok(before) => before,
            Err(reason) => return refuse(reason),
        };
        let campaign = campaign_of(&self.package_id, state);
        let empty = json!({});
        let picks = parameters.get(picks).unwrap_or(&empty);
        match self.checked(stage, &before, picks, &campaign) {
            Ok(checked) => Ok(Level { rules: self, stage, id: id.to_owned(), before, campaign, checked }),
            Err(findings) => match findings.iter().find(|finding| finding.is_ruleset_defect()) {
                Some(defect) => Err(NotTaken::Defect(format!("{}: {}", defect.code, defect.reason))),
                None => Err(NotTaken::Refused(self.guide(stage, &before, picks, &campaign, &findings))),
            },
        }
    }
}

/// The `campaign` root for a campaign's state: the package's `state`, with the fight in it.
pub(crate) fn campaign_of(package_id: &str, state: &JsonMap) -> Json {
    let root = |key: &str| state.get(&format!("{package_id}.{key}")).filter(|value| value.is_object());
    let mut campaign = root("state").cloned().unwrap_or_else(|| json!({}));
    if let Some(fight) = root(FIGHT) {
        campaign[FIGHT] = fight.clone();
    }
    campaign
}

impl Level<'_> {
    /// `parameters` as the action's run reads them: the checked picks, without text answers, in
    /// place of the caller's, and the engine's own inputs.
    pub(crate) fn inputs(&self, parameters: &Dict, confirm: bool) -> Dict {
        let mut given = parameters.clone();
        let [_, _, picks] = ACTION_PARAMETERS;
        let [chosen, asked, named] = ACTION_INPUTS;
        given.insert(picks.into(), Value::dict(self.checked.walk.pick.clone()));
        given.insert(chosen.into(), Value::dict(self.checked.walk.chosen.clone()));
        given.insert(asked.into(), Value::Bool(confirm));
        given.insert(named.into(), Value::list(self.checked.walk.named.clone()));
        given
    }

    /// Finish the character the action left in `bridge`, and return the saved values the rules
    /// compute differently. `Err` is a Ruleset defect.
    pub(crate) fn finish(&self, bridge: &mut MemoryStateBridge) -> Result<Vec<Disagreement>, String> {
        let next = self.held(bridge)?;
        if next == self.before {
            return Ok(Vec::new());
        }
        let (next, disagreements) = self
            .rules
            .finish(self.stage, &self.before, next, &self.checked.walk, &self.campaign)
            .map_err(|refusal: Refusal| {
                refusal
                    .findings
                    .iter()
                    .map(|finding| format!("{}: {}", finding.code, finding.reason))
                    .collect::<Vec<_>>()
                    .join("; ")
            })?;
        bridge
            .replace_character(
                &self.id,
                &Value::dict(to_dict(&next.data)),
                &Value::dict(to_dict(&next.state)),
            )
            .map_err(|error| error.message())?;
        Ok(disagreements)
    }

    /// The first pick that isn't on the character in `bridge` once the action has run, by its choice's key: the
    /// player would believe they chose. `answered` says that the player answered a question of the action's own,
    /// so they may have taken a choice made outside a level back. `Err` is a Ruleset defect.
    ///
    /// A choice made outside a level was saved when it isn't asked exactly as before. A level's was when the level
    /// leaves nothing more to choose there outside it: see [`owes`].
    pub(crate) fn unsaved(
        &self,
        bridge: &mut MemoryStateBridge,
        answered: bool,
    ) -> Result<Option<String>, String> {
        let after = self.held(bridge)?;
        let outside = |character: &Character| {
            self.rules.offer(Stage::BetweenLevels, character, &json!({}), &self.campaign).choices
        };
        let picked = |choice: &&OfferedChoice| self.answer(choice).is_some_and(picks_something);
        let mut picked = self.checked.walk.offered.iter().filter(picked);
        let unsaved = match self.stage {
            Stage::BetweenLevels if !answered => {
                let asked = outside(&after);
                picked.find(|choice| asked.contains(choice))
            }
            // The player who kept the current level was given nothing.
            Stage::Advancement if after != self.before => {
                let (owed, asked) = (outside(&self.before), outside(&after));
                picked.find(|choice| {
                    let picks = self.answer(choice).map(option_ids).unwrap_or_default();
                    asked.iter().any(|open| {
                        let earlier = owed.iter().find(|earlier| earlier.key() == open.key());
                        same_place(choice, open) && owes(open, earlier, &picks)
                    })
                })
            }
            _ => None,
        };
        Ok(unsaved.map(OfferedChoice::key))
    }

    /// The checked answer to `choice`: for a repeated one, its row's.
    fn answer(&self, choice: &OfferedChoice) -> Option<&Value> {
        match (self.checked.walk.pick.get(&choice.id), &choice.row) {
            (Some(Value::Dict(rows)), Some(row)) => rows.get(row),
            (answer, _) => answer,
        }
    }

    /// The character as `bridge` holds them now.
    fn held(&self, bridge: &mut MemoryStateBridge) -> Result<Character, String> {
        let read = |value: Result<Value, _>| {
            value.and_then(|value| json_safe(&value)).map_err(|error| error.message())
        };
        let participant = read(bridge.get_participant(&self.id))?;
        Ok(Character {
            data: participant.get("data").cloned().unwrap_or_else(|| json!({})),
            state: read(bridge.get_entity(&self.id))?,
            ..self.before.clone()
        })
    }
}

/// Whether a choice of a level and one outside it ask for the same thing: the same row, or for choices without rows
/// the same id.
fn same_place(level: &OfferedChoice, outside: &OfferedChoice) -> bool {
    match (&level.row, &outside.row) {
        (None, None) => level.id == outside.id,
        (level, outside) => level == outside,
    }
}

/// Whether the choice `open` after a level still has one of the level's `picks` to give. It has to be a choice the
/// level opened, or one that takes more than `earlier`, before the level: a choice that may be made again offers
/// the same options whatever was saved.
fn owes(open: &OfferedChoice, earlier: Option<&OfferedChoice>, picks: &[&str]) -> bool {
    let most = |choice: &OfferedChoice| choice.count.map_or(1, |(_, most)| most);
    earlier.is_none_or(|earlier| most(open) > most(earlier))
        && open.options.iter().any(|option| option.available && picks.contains(&option.id.as_str()))
}

/// The option ids in an answer.
fn option_ids(answer: &Value) -> Vec<&str> {
    match answer {
        Value::Str(id) => vec![id],
        Value::List(ids) => ids.iter().flat_map(option_ids).collect(),
        _ => Vec::new(),
    }
}

/// The consequence kind of a saved value the rules compute differently.
pub(crate) const DISAGREEMENT: &str = "character_disagreement";

/// `disagreement` as a consequence, for the admin audit.
pub(crate) fn consequence(character: &Json, disagreement: &Disagreement) -> JsonMap {
    let mut consequence = JsonMap::new();
    consequence.insert("kind".into(), DISAGREEMENT.into());
    consequence.insert("character".into(), character.clone());
    consequence.insert("field".into(), disagreement.field.as_str().into());
    consequence.insert("saved".into(), disagreement.saved.clone());
    consequence.insert("rules".into(), disagreement.rules.clone());
    consequence.insert("reason".into(), disagreement.reason.as_deref().map_or(Json::Null, Json::from));
    consequence
}
