//! The choices the Ruleset recommends for a level.
//!
//! A choice may name the options it recommends, best first (`recommended`). [`Rules::recommend`]
//! answers every choice a level needs from them: the first ones the character can still take, or every
//! option when no more are left than the level needs. A choice with a `default` keeps it. A choice
//! without enough recommended options is the player's: it stays open until they answer it. Nothing is
//! applied here.

use super::{Character, Json, OfferedChoice, OfferedOption, Rules, Stage};
use crate::character_building::card::Card;
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::JsonMap;
use sylvia_engine::ruleset::character_building::Choice;

/// One choice of a recommendation, in player words.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RecommendedChoice {
    /// [`OfferedChoice::key`].
    pub key: String,
    pub label: String,
    pub options: Vec<String>,
    pub from: AnswerFrom,
}

/// Where a recommendation's answer to a choice comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AnswerFrom {
    /// The choice's own `default`.
    Default,
    /// The choice's `recommended` options.
    Recommended,
    /// No recommended option was left, so the choice's `last_resort` was read too.
    LastResort,
    /// These were the only options left.
    Only,
    /// The player.
    Player,
}

/// A level's card answered with what the Ruleset recommends.
#[derive(Debug, Clone, PartialEq)]
pub struct Recommendation {
    pub card: Card,
    pub choices: Vec<RecommendedChoice>,
    /// The choices that are the player's: the ones left open, and the ones they answered.
    pub yours: Vec<OfferedChoice>,
}

impl Rules {
    /// Whether any choice of a level names options it recommends.
    pub fn recommends(&self) -> bool {
        fn any(choices: &[Choice]) -> bool {
            choices.iter().any(|choice| choice.recommended.is_some() || any(&choice.then))
        }
        self.declaration().advancement.as_ref().is_some_and(|advancement| any(&advancement.flow.choices))
    }

    /// The card for `character` with the player's `picks`, and the recommended answers to everything
    /// they leave out.
    pub fn recommend(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
    ) -> Recommendation {
        let mut card = self.card(stage, character, picks, campaign);
        // Each answer can open, close or narrow the choices after it, so they are given one at a time.
        let mut given = BTreeMap::new();
        loop {
            let mut open = card.offer.choices.iter().filter(|choice| card.missing.contains(&choice.key()));
            let answer = open.find_map(|choice| {
                let key = Some(choice.key()).filter(|key| !given.contains_key(key))?;
                let (answer, from) = match choice.answer(picks) {
                    Some(answer) => (answer.clone(), AnswerFrom::Player),
                    None => recommended_answer(choice)?,
                };
                Some((with_answer(&card.picks, choice, answer), key, from))
            });
            let Some((picks, key, from)) = answer else { break };
            given.insert(key, from);
            card = self.card(stage, character, &picks, campaign);
        }
        let answered = |choice: &&OfferedChoice| !card.missing.contains(&choice.key());
        let from = |choice: &OfferedChoice| match given.get(&choice.key()) {
            Some(from) => *from,
            None if choice.answer(picks).is_some() => AnswerFrom::Player,
            None => AnswerFrom::Default,
        };
        let choices = card.offer.choices.iter().filter(answered);
        let choices = choices
            .map(|choice| RecommendedChoice {
                key: choice.key(),
                label: choice.label.clone(),
                options: names(choice, choice.answer(&card.picks)),
                from: from(choice),
            })
            .filter(|choice| !choice.options.is_empty())
            .collect();
        let yours = card.offer.choices.iter();
        let yours = yours.filter(|choice| !answered(choice) || from(choice) == AnswerFrom::Player);
        let yours = yours.cloned().collect();
        Recommendation { choices, yours, card }
    }

    /// The card with every choice answered: `picks`, then what the Ruleset recommends, then the first answer a
    /// choice left to the player takes. For trying a level, never for showing one.
    pub(crate) fn answered(
        &self,
        stage: Stage,
        character: &Character,
        picks: &Json,
        campaign: &Json,
    ) -> Card {
        let mut card = self.recommend(stage, character, picks, campaign).card;
        let mut given = BTreeSet::new();
        loop {
            let mut open = card.offer.choices.iter().filter(|choice| card.missing.contains(&choice.key()));
            let answer = open.find_map(|choice| {
                let key = Some(choice.key()).filter(|key| !given.contains(key))?;
                Some((with_answer(&card.picks, choice, choice.answers().into_iter().next()?), key))
            });
            let Some((picks, key)) = answer else { return card };
            given.insert(key);
            card = self.recommend(stage, character, &picks, campaign).card;
        }
    }

    /// The card answered again without the Ruleset's recommendations: a choice takes the answer `step` steps of
    /// `steps` into its own, so that the last step takes each one's last. The first step answers what the card leaves
    /// open. The others change its defaults too, and fill what may stay empty. For trying a level, as
    /// [`Self::answered`].
    pub(crate) fn answered_otherwise(
        &self,
        stage: Stage,
        character: &Character,
        campaign: &Json,
        (step, steps): (usize, usize),
    ) -> Card {
        let fill = |together: bool| {
            let mut card = self.card(stage, character, &json!({}), campaign);
            let mut given = BTreeSet::new();
            loop {
                let (mut picks, before) = (card.picks.clone(), given.len());
                for choice in &card.offer.choices {
                    let mut answers = choice.answers();
                    let asked = step > 1 || card.missing.contains(&choice.key());
                    if !asked || answers.is_empty() || !given.insert(choice.key()) {
                        continue;
                    }
                    let at = (2 * step * (answers.len() - 1) + steps) / (2 * steps);
                    picks = with_answer(&picks, choice, answers.swap_remove(at));
                    if !together {
                        break;
                    }
                }
                if given.len() == before {
                    return card;
                }
                card = self.card(stage, character, &picks, campaign);
            }
        };
        // Answers given together may take the same option. One at a time each sees the ones before it.
        Some(fill(true)).filter(|card| card.ready).unwrap_or_else(|| fill(false))
    }
}

impl OfferedChoice {
    /// Answers that between them take every option left: each one, or as many in a row as the choice needs.
    fn answers(&self) -> Vec<Json> {
        let left: Vec<&OfferedOption> = self.options.iter().filter(|option| option.available).collect();
        let ids: Vec<&str> = left.iter().map(|option| option.id.as_str()).collect();
        match self.pick {
            "one" => ids.iter().map(|id| json!(id)).collect(),
            "many" => {
                let need = self.count.map_or(0, |(least, most)| least.max(1).min(most));
                let need = usize::try_from(need).unwrap_or(0).min(ids.len());
                let starts = if need == ids.len() || need == 0 { need.min(1) } else { ids.len() };
                let from = |start: usize| ids.iter().cycle().skip(start).take(need).collect::<Vec<_>>();
                (0..starts).map(|start| json!(from(start))).collect()
            }
            "allocate" => points(self, &left).into_iter().collect(),
            "assign" => {
                let values = self.values.iter().flatten().cloned();
                vec![Json::Object(ids.iter().map(|id| (*id).to_owned()).zip(values).collect())]
            }
            "text" => vec![json!("Name".chars().take(self.max_length.unwrap_or(0)).collect::<String>())],
            _ => Vec::new(),
        }
    }
}

/// The recommended answer to `choice`, and where it comes from. `None` when too few recommended
/// options are left.
fn recommended_answer(choice: &OfferedChoice) -> Option<(Json, AnswerFrom)> {
    let left: Vec<&OfferedOption> = choice.options.iter().filter(|option| option.available).collect();
    let need = match choice.pick {
        "one" => 1,
        "many" => usize::try_from(choice.count?.0).ok()?,
        "allocate" => return Some((points(choice, &left)?, AnswerFrom::Recommended)),
        _ => return None,
    };
    let (ids, from) = if left.len() == need {
        (left.iter().map(|option| option.id.as_str()).collect(), AnswerFrom::Only)
    } else {
        let ids = best(choice, &left, need)?;
        let last = |id: &&str| choice.last_resort.iter().any(|last| last == id);
        let from = if ids.iter().any(last) { AnswerFrom::LastResort } else { AnswerFrom::Recommended };
        (ids, from)
    };
    Some((if choice.pick == "one" { json!(ids[0]) } else { json!(ids) }, from))
}

/// The first `need` recommended options that are left, each with the options it is picked with, and
/// the last resorts after them.
fn best<'a>(choice: &OfferedChoice, left: &[&'a OfferedOption], need: usize) -> Option<Vec<&'a str>> {
    let mut taken: Vec<&str> = Vec::new();
    for id in choice.recommended.iter().chain(&choice.last_resort) {
        let Some(option) = left.iter().find(|option| option.id == *id) else { continue };
        let with = option.needs.iter().chain([&option.id]);
        let with = with.filter_map(|id| left.iter().find(|option| option.id == *id));
        let new: BTreeSet<&str> =
            with.map(|option| option.id.as_str()).filter(|id| !taken.contains(id)).collect();
        if taken.len() + new.len() <= need {
            taken.extend(new);
        }
        if taken.len() == need {
            return Some(taken);
        }
    }
    None
}

/// Every point on the recommended options in turn, each as high as it goes.
fn points(choice: &OfferedChoice, left: &[&OfferedOption]) -> Option<Json> {
    let mut points = choice.points?;
    let mut placed = JsonMap::new();
    for id in &choice.recommended {
        let Some(option) = left.iter().find(|option| option.id == *id) else { continue };
        let here = option.max.unwrap_or(points).min(points);
        if here > 0 && !placed.contains_key(id) {
            placed.insert(id.clone(), here.into());
            points -= here;
        }
    }
    (points == 0).then_some(Json::Object(placed))
}

fn with_answer(picks: &Json, choice: &OfferedChoice, answer: Json) -> Json {
    let mut picks = picks.clone();
    match &choice.row {
        None => picks[&choice.id] = answer,
        Some(row) => picks[&choice.id][row] = answer,
    }
    picks
}

/// The options `answer` takes, by name, each with the points on it.
fn names(choice: &OfferedChoice, answer: Option<&Json>) -> Vec<String> {
    let name = |id: &str| {
        let option = choice.options.iter().find(|option| option.id == id);
        option.map_or_else(|| id.to_owned(), |option| option.label.clone())
    };
    match answer {
        Some(Json::String(id)) => vec![name(id)],
        Some(Json::Array(ids)) => ids.iter().filter_map(Json::as_str).map(name).collect(),
        Some(Json::Object(placed)) => {
            placed.iter().map(|(id, points)| format!("{} +{points}", name(id))).collect()
        }
        _ => Vec::new(),
    }
}
