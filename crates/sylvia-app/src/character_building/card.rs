//! The player's card: the choices open now, with the answers given so far.
//!
//! The card holds the player's answers and asks again after each one, so no rule lives on the page.
//! [`Rules::card`] takes whatever the page holds and gives back answers that still stand: one whose
//! choice or option is gone (another class was picked, say) is dropped, and a choice the Ruleset
//! gives a `default` starts with it. The page draws `choices`, marks `missing`, and offers its button
//! when `ready`. Pressing it goes through the Ruleset's action, which checks everything again.

use super::{Character, Json, Offer, OfferedChoice, Rules, Stage, Walk};
use serde::Serialize;
use sylvia_base::JsonMap;

/// How many times the answers are read again while they settle: each time opens or closes at most
/// the choices one answer deeper.
const ROUNDS: usize = 16;

/// What the player's card shows.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Card {
    #[serde(flatten)]
    pub offer: Offer,
    /// The answers that stand, by choice id, as the action takes them.
    pub picks: Json,
    /// The choices ([`OfferedChoice::key`]) without a complete answer.
    pub missing: Vec<String>,
    /// Whether the action would take `picks` now.
    pub ready: bool,
}

impl Card {
    /// Closes the card, with `reason` for the player.
    pub(crate) fn close(&mut self, reason: &str) {
        self.offer.open = false;
        self.offer.reason = Some(reason.to_owned());
        self.offer.choices.clear();
        self.picks = Json::Object(JsonMap::new());
        self.missing.clear();
        self.ready = false;
    }
}

impl Rules {
    /// The card for `character` with the answers so far. Never fails: a closed offer says why.
    pub fn card(&self, stage: Stage, character: &Character, picks: &Json, campaign: &Json) -> Card {
        let (scope, mut offer) = self.open(stage, character, campaign);
        let mut picks = picks.as_object().cloned().unwrap_or_default();
        let Some(scope) = scope else {
            return Card { offer, picks: Json::Object(JsonMap::new()), missing: Vec::new(), ready: false };
        };
        let opened = offer.findings.len();
        let mut walk = None;
        for _ in 0..ROUNDS {
            offer.findings.truncate(opened);
            let walked =
                self.walk_open(stage, scope.clone(), &Json::Object(picks.clone()), &mut offer.findings);
            let next = standing(&walked, &picks);
            walk = Some(walked);
            if next == picks {
                break;
            }
            picks = next;
        }
        let picks = Json::Object(picks);
        let mut walk = walk.expect("the answers are read at least once");
        if super::closes(stage, &walk, &mut offer) {
            return Card { offer, picks, missing: Vec::new(), ready: false };
        }
        let mut findings = std::mem::take(&mut walk.findings);
        findings.extend(super::misplaced(&walk, &picks));
        let missing: Vec<String> = walk
            .offered
            .iter()
            .map(OfferedChoice::key)
            .filter(|key| findings.iter().any(|finding| finding.choice.as_ref() == Some(key)))
            .collect();
        let broken = offer.findings.iter().any(super::Finding::refuses);
        if broken {
            offer.reason = Some(mistaken(stage).into());
        }
        let decided = stage != Stage::BetweenLevels || walk.undecided().is_empty();
        offer.choices = walk.offered;
        Card { offer, picks, ready: findings.is_empty() && decided && !broken, missing }
    }
}

/// What the player reads when the Ruleset itself is at fault.
pub(crate) fn mistaken(stage: Stage) -> &'static str {
    match stage {
        Stage::BetweenLevels => "These rules have a mistake, so this can't be chosen now.",
        Stage::Creation | Stage::Advancement => "These rules have a mistake, so this level can't be taken.",
    }
}

/// The answers in `picks` that `walk` still offers, with the defaults of choices never answered.
fn standing(walk: &Walk, picks: &JsonMap) -> JsonMap {
    let mut kept = JsonMap::new();
    for choice in &walk.offered {
        let given = picks.get(&choice.id).and_then(|given| match &choice.row {
            None => Some(given),
            Some(row) => given.get(row),
        });
        let Some(answer) = given.or(choice.default.as_ref()).and_then(|answer| fitting(choice, answer))
        else {
            continue;
        };
        match &choice.row {
            None => {
                kept.insert(choice.id.clone(), answer);
            }
            Some(row) => {
                let rows = kept.entry(choice.id.clone()).or_insert_with(|| Json::Object(JsonMap::new()));
                if let Json::Object(rows) = rows {
                    rows.insert(row.clone(), answer);
                }
            }
        }
    }
    kept
}

/// The part of `answer` that `choice` can still take; `None` when nothing of it is left.
fn fitting(choice: &OfferedChoice, answer: &Json) -> Option<Json> {
    let option = |id: &str| choice.options.iter().find(|option| option.available && option.id == id);
    match (choice.pick, answer) {
        ("one", Json::String(id)) => option(id).map(|_| answer.clone()),
        ("many", Json::Array(ids)) => {
            let most = usize::try_from(choice.count.map_or(0, |(_, most)| most)).unwrap_or(0);
            let ids = ids.iter().filter(|id| id.as_str().is_some_and(|id| option(id).is_some()));
            Some(Json::Array(ids.take(most).cloned().collect()))
        }
        ("allocate", Json::Object(points)) => {
            let points = points.iter().filter_map(|(id, points)| {
                let points = points.as_i64()?.min(option(id)?.max.unwrap_or(i64::MAX));
                (points > 0).then(|| (id.clone(), Json::from(points)))
            });
            Some(Json::Object(points.collect()))
        }
        ("assign", Json::Object(slots)) => {
            let slots = slots.iter().filter(|(id, _)| option(id).is_some());
            Some(Json::Object(slots.map(|(id, value)| (id.clone(), value.clone())).collect()))
        }
        ("text", Json::String(text)) => {
            let text: String = text.chars().take(choice.max_length.unwrap_or(0)).collect();
            Some(Json::String(text))
        }
        _ => None,
    }
}
