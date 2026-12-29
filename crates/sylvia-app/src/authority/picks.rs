//! What a control asks the player to pick (`choices`), and the picks they send.
//!
//! A choice says where one input's values come from: a list (`from`, with a `label` for each
//! value, and `where` for which of them belong), a number between two (`range`, with a `label` for what the
//! number picked is called), or words of the player's own (`text`, with the most characters). One with `per` depends on another input of the same control: its expressions read
//! that input by its name, and it is worked out once for each of that input's values. A choice that
//! gives no list, no bounds or no length for a value asks nothing there.
//!
//! The options ([`super::options`]) offer what is worked out here, and a press ([`filled`]) is held
//! to the same: only an input the control declares is taken, with a value it offers, and none it offers
//! something for may be left out.

use super::failure::Failure;
use crate::common::rejected_with;
use crate::package_mechanic::{ControlNames, PlayerActionChecker};
use crate::ruleset_check::rules_controls::CHOICE_ROOTS;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::json_read::python_text;

/// The key of a selection that holds the picks, by input.
const PICKED: &str = "choices";
/// The key of a choice that names the input it depends on.
const PER: &str = "per";

/// What a choice offers for a character now.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Offer {
    /// Each value with its label.
    Values(Vec<(Json, String)>),
    Range {
        min: Option<Json>,
        max: Option<Json>,
    },
    /// The player's own words, at most this many characters.
    Text(i64),
}

impl Offer {
    /// Whether there is nothing to pick.
    pub(super) fn is_nothing(&self) -> bool {
        match self {
            Self::Values(values) => values.is_empty(),
            Self::Range { min, max } => min.is_none() || max.is_none(),
            Self::Text(most) => *most < 1,
        }
    }

    /// What a value it offers is called: its label, the number, or the words. `None` for a value it
    /// doesn't offer.
    fn named(&self, value: &Json) -> Option<String> {
        match self {
            Self::Values(values) => {
                values.iter().find(|(offered, _)| offered == value).map(|(_, label)| label.clone())
            }
            Self::Range { min, max } => {
                let bound = |bound: &Option<Json>| bound.as_ref().and_then(Json::as_i64);
                let number = value.as_i64()?;
                (bound(min)? <= number && number <= bound(max)?).then(|| number.to_string())
            }
            Self::Text(most) => {
                let words = value.as_str()?;
                let written = !words.trim().is_empty() && !words.chars().any(char::is_control);
                let fits = i64::try_from(words.chars().count()).is_ok_and(|length| length <= *most);
                (written && fits).then(|| words.to_owned())
            }
        }
    }
}

/// The input a choice depends on.
pub(super) fn depends_on(declared: &Json) -> Option<&str> {
    declared.get(PER).and_then(Json::as_str)
}

/// `names` with the value of the input a choice depends on.
pub(super) fn with_value(names: &ControlNames, input: &str, value: &Json) -> ControlNames {
    let mut names = names.clone();
    names.insert(input, value);
    names
}

/// What a declared choice offers by `names`. A list or a length that doesn't evaluate offers
/// nothing; a `where` that doesn't evaluate leaves nothing out.
pub(super) fn offered(checker: &PlayerActionChecker, declared: &Json, names: &ControlNames) -> Offer {
    let evaluated = |within: &Json, key: &str, names: &ControlNames| {
        within.get(key).and_then(Json::as_str).and_then(|expression| checker.evaluate(expression, names))
    };
    if let Some(range) = declared.get("range") {
        return Offer::Range { min: evaluated(range, "min", names), max: evaluated(range, "max", names) };
    }
    if let Some(text) = declared.get("text") {
        return Offer::Text(evaluated(text, "max", names).and_then(|most| most.as_i64()).unwrap_or_default());
    }
    let Some(Json::Array(values)) = evaluated(declared, "from", names) else {
        return Offer::Values(Vec::new());
    };
    let [_, _, _, value_name] = CHOICE_ROOTS;
    let labelled = |value: Json| {
        let names = with_value(names, value_name, &value);
        if evaluated(declared, "where", &names) == Some(Json::Bool(false)) {
            return None;
        }
        let label = evaluated(declared, "label", &names).unwrap_or_else(|| value.clone());
        Some((value, python_text(&label)))
    };
    Offer::Values(values.into_iter().filter_map(labelled).collect())
}

/// A selection without its picks, and the picks.
pub(super) fn taken(selection: &Json) -> Result<(Json, JsonMap), Failure> {
    let mut rest = selection.clone();
    let picks = match rest.as_object_mut().and_then(|selection| selection.shift_remove(PICKED)) {
        None => JsonMap::new(),
        Some(Json::Object(picks)) => picks,
        Some(_) => return Err(invalid()),
    };
    Ok((rest, picks))
}

/// Puts the picks in a control's `parameters`, and gives what each is called, in the order the control
/// declares them. A pick for an input the control declares no choice for is refused, and so is a value
/// it doesn't offer, or a missing pick where it offers something.
pub(super) fn filled(
    action: &JsonMap,
    checker: Option<&PlayerActionChecker>,
    names: &ControlNames,
    mut picks: JsonMap,
    parameters: &mut JsonMap,
) -> Result<Vec<String>, Failure> {
    let declared = action.get("choices").and_then(Json::as_object);
    if picks.keys().any(|input| declared.is_none_or(|declared| !declared.contains_key(input))) {
        return Err(invalid());
    }
    // What a pick depends on is known first, whether it is a pick itself or the panel's.
    let (first, then): (Vec<_>, Vec<_>) =
        declared.into_iter().flatten().partition(|(_, declared)| depends_on(declared).is_none());
    let mut called = Vec::new();
    for (input, declared) in first.into_iter().chain(then) {
        let known = match depends_on(declared) {
            None => Some(names.clone()),
            Some(other) => parameters.get(other).map(|chosen| with_value(names, other, chosen)),
        };
        let known = checker.zip(known.as_ref());
        let offers = known.map(|(checker, names)| offered(checker, declared, names));
        let Some(value) = picks.shift_remove(input) else {
            if offers.is_some_and(|offers| !offers.is_nothing()) {
                return Err(missing(input));
            }
            continue;
        };
        let name = offers.and_then(|offer| offer.named(&value)).ok_or_else(invalid)?;
        let name = known
            .and_then(|(checker, names)| number_called(checker, declared, &value, names))
            .unwrap_or(name);
        if parameters.insert(input.clone(), value).is_some() {
            return Err(invalid());
        }
        if !name.is_empty() {
            called.push(name);
        }
    }
    Ok(called)
}

/// What a number picked is called by its choice's `label`; `None` when it has none, or when that can't be
/// worked out. Empty words name nothing, as for none of something.
fn number_called(
    checker: &PlayerActionChecker,
    declared: &Json,
    value: &Json,
    names: &ControlNames,
) -> Option<String> {
    let label = declared.get("range").and(declared.get("label"))?.as_str()?;
    let [_, _, _, value_name] = CHOICE_ROOTS;
    checker.evaluate(label, &with_value(names, value_name, value)).map(|name| python_text(&name))
}

/// The key a value has among the values of the input another choice depends on, as the page writes it.
pub(super) fn value_key(value: &Json) -> String {
    match value {
        Json::Bool(value) => value.to_string(),
        value => python_text(value),
    }
}

/// The page says the same beside the button (`control-picks.js`).
fn missing(input: &str) -> Failure {
    let named = input.replace(['_', '-'], " ").to_lowercase();
    let named = named.strip_prefix("selected ").unwrap_or(&named);
    rejected_with(format!("Choose the {named} first."), "panel_action_invalid")
}

fn invalid() -> Failure {
    rejected_with("That pick isn't one of the choices now", "panel_action_invalid")
}
