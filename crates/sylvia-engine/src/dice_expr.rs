//! The two dice-expression grammars Ruleset effects use.
//!
//! - [`parse_dice_expr`] reads the `dice`, `dice_pool` and `random_table` expressions (`"d20"`,
//!   `"2d6"`, `"d20 + 5"`, `"3d4 - 1"`). It never fails: a part it cannot read falls back to one
//!   die, twenty sides, no modifier.
//! - [`roll_initiative_expr`] reads initiative: a fixed number or dice, with a modifier after the
//!   last `+`. A part it cannot read is refused with the integer parser's message.
//!
//! A die or side count written beyond `i64` is only compared with limits, so it counts as the
//! bound on its side; a modifier beyond `i64` is refused with the 64-bit range message.

use crate::dice::Dice;
use crate::error::{int_range_error, EngineError, EngineResult};
use sylvia_base::text::{parse_int, strip, IntParseError};
use sylvia_base::Json;

/// An integer that is only compared with limits: beyond `i64` it is the bound on its side.
fn bound(text: &str) -> EngineResult<i64> {
    parse_int(text).or_else(|error| error.bound_for_comparison().map_err(|e| EngineError::value(e.message)))
}

/// A stored integer: `fallback` for text that is not an integer, `None` beyond `i64`.
fn stored_or(parsed: Result<i64, IntParseError>, fallback: i64) -> Option<i64> {
    match parsed {
        Ok(value) => Some(value),
        Err(IntParseError::Invalid(_)) => Some(fallback),
        Err(IntParseError::OutOfRange { .. }) => None,
    }
}

/// [`stored_or`] of the negated integer, exact for `2**63`, whose negation is `i64::MIN`.
fn negated_or(text: &str, fallback: i64) -> Option<i64> {
    match parse_int(text) {
        Ok(value) => value.checked_neg(),
        Err(IntParseError::OutOfRange { negative: false }) => {
            stored_or(parse_int(&format!("-{}", text.strip_prefix('+').unwrap_or(text))), fallback)
        }
        other => stored_or(other, fallback),
    }
}

/// A parsed dice expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiceParts {
    /// At least 1; a count written beyond `i64` is `i64::MAX`, above every limit.
    pub count: i64,
    /// At least 2, read as `count` is.
    pub sides: i64,
    /// `None` when the modifier was written beyond `i64`.
    modifier_delta: Option<i64>,
}

impl DiceParts {
    /// The flat modifier, refused when it was written beyond `i64`.
    pub fn modifier_delta(&self) -> EngineResult<i64> {
        self.modifier_delta.ok_or_else(int_range_error)
    }

    pub fn to_dict(&self) -> EngineResult<Json> {
        let mut map = sylvia_base::JsonMap::new();
        map.insert("count".into(), self.count.into());
        map.insert("sides".into(), self.sides.into());
        map.insert("modifier_delta".into(), self.modifier_delta()?.into());
        Ok(Json::Object(map))
    }
}

pub fn parse_dice_expr(expr: &str) -> DiceParts {
    let lowered = strip(expr).to_lowercase();
    let mut expr = lowered.as_str();
    let mut modifier_delta = Some(0);
    if let Some((left, right)) = expr.split_once('+') {
        expr = strip(left);
        modifier_delta = stored_or(parse_int(strip(right)), 0);
    } else if let Some((left, right)) = expr.split_once(" - ") {
        expr = strip(left);
        modifier_delta = negated_or(strip(right), 0);
    }
    let (count, sides_text) = match expr.strip_prefix('d') {
        Some(rest) => (1, rest),
        None => match expr.split_once('d') {
            Some((count_text, sides_text)) => (bound(count_text).unwrap_or(1), sides_text),
            None => (1, "20"),
        },
    };
    let sides = bound(sides_text).unwrap_or(20);
    DiceParts { count: count.max(1), sides: sides.max(2), modifier_delta }
}

/// The initiative total and the roll's `to_dict()`, or no roll for a fixed value. A modifier or
/// total beyond `i64` is refused.
pub fn roll_initiative_expr(dice: &mut Dice, expr: &str) -> EngineResult<(i64, Option<Json>)> {
    let mut expr = strip(expr);
    let mut modifier = 0;
    if let Some((left, right)) = expr.rsplit_once('+') {
        expr = strip(left);
        modifier = stored_or(parse_int(strip(right)), 0).ok_or_else(int_range_error)?;
    }
    let lowered = expr.to_lowercase();
    let bound_or = |text: &str, empty: i64| if text.is_empty() { Ok(empty) } else { bound(text) };
    let (count, sides) = match lowered.strip_prefix('d') {
        Some(rest) => (1, bound_or(rest, 20)?),
        None => match lowered.split_once('d') {
            Some((count_text, sides_text)) => (bound_or(count_text, 1)?, bound_or(sides_text, 20)?),
            None => {
                let value = stored_or(parse_int(expr), 0).ok_or_else(int_range_error)?;
                return Ok((value.checked_add(modifier).ok_or_else(int_range_error)?, None));
            }
        },
    };
    let result = dice.roll(sides, count, modifier)?;
    let total = result.total.checked_add(result.modifier).ok_or_else(int_range_error)?;
    Ok((total, Some(result.to_dict())))
}
