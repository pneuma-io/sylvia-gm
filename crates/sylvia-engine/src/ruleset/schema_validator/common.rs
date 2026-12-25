//! What the section validators share: the accepted keys and triggers, the identifier
//! patterns, the value readers and the expression check, the numeric and template value
//! checks, and the "Did you mean" suggestion.

use crate::error::{EngineError, EngineResult};
use crate::expr::parse_expression;
use crate::expr::text_cache::TextCache;
use crate::ruleset::data_ops::{self, anchored_match, is_int, keys, keys_equal};
use sylvia_base::text::strip;
use sylvia_base::yaml::Data;

pub(super) type Errors = Vec<String>;

/// One problem validation found: its message, and the runtime path of the part it is about
/// (`$.tools.<name>`, `$.procedures.<name>`, or the section, such as `$.definition_row_schemas`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesetProblem {
    pub path: String,
    pub message: String,
}

/// `errors`, each about the part at `path`.
pub(super) fn at(path: String, errors: Errors) -> impl Iterator<Item = RulesetProblem> {
    errors.into_iter().map(move |message| RulesetProblem { path: path.clone(), message })
}

pub const VALID_PARAM_TYPES: &[&str] =
    &["entity_id", "string", "integer", "number", "boolean", "array", "object", "enum", "entity_id_list"];

/// Declares [`EffectKind`] from its variants and names, in name order.
macro_rules! effect_kinds {
    ($($variant:ident = $name:literal,)+) => {
        /// A Ruleset effect: the key that names its handler.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum EffectKind {
            $($variant,)+
        }

        impl EffectKind {
            pub const ALL: [Self; [$($name),+].len()] = [$(Self::$variant),+];

            pub const fn name(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)+
                }
            }
        }
    };
}

effect_kinds! {
    AdvanceInitiative = "advance_initiative",
    AdvanceTime = "advance_time",
    Aoe = "aoe",
    ApplyAbilityDamage = "apply_ability_damage",
    ApplyCondition = "apply_condition",
    ApplyDamage = "apply_damage",
    Call = "call",
    ClockCreate = "clock_create",
    ClockTick = "clock_tick",
    Condition = "condition",
    CountSuccesses = "count_successes",
    CreateEntity = "create_entity",
    Decrement = "decrement",
    Defer = "defer",
    Dice = "dice",
    DryRun = "dry_run",
    Feature = "feature",
    ForEach = "for_each",
    Heal = "heal",
    HungerDice = "hunger_dice",
    Increment = "increment",
    Initiative = "initiative",
    ListPop = "list_pop",
    ListPush = "list_push",
    Log = "log",
    Moment = "moment",
    Narrate = "narrate",
    Period = "period",
    PlayEffect = "play_effect",
    Publish = "publish",
    RandomTable = "random_table",
    RegisterInitiativeTrigger = "register_initiative_trigger",
    RemoveCondition = "remove_condition",
    RequestChoice = "request_choice",
    Require = "require",
    Reroll = "reroll",
    SaveThrow = "save_throw",
    Set = "set",
    SetFlag = "set_flag",
    SetParticipant = "set_participant",
    ShotEffect = "shot_effect",
    Shuffle = "shuffle",
    Sort = "sort",
    SpatialMutation = "spatial_mutation",
    SpatialQuery = "spatial_query",
    TableLookup = "table_lookup",
    TransitionScene = "transition_scene",
    Trigger = "trigger",
}

impl EffectKind {
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.name() == name)
    }

    /// Whether a look may run the step: a check before an action (a deterministic preflight), or the
    /// `do` steps of a `dry_run`. The latter keep the map's evidence, so none may move a body.
    pub fn only_looks(self) -> bool {
        matches!(
            self,
            Self::Set
                | Self::Require
                | Self::Call
                | Self::Condition
                | Self::DryRun
                | Self::ForEach
                | Self::Sort
                | Self::ListPush
                | Self::ListPop
                | Self::TableLookup
                | Self::SpatialQuery
                | Self::Moment
                | Self::Feature
                | Self::Period
        )
    }
}

const EFFECT_NAMES: [&str; EffectKind::ALL.len()] = {
    let mut names = [""; EffectKind::ALL.len()];
    let mut index = 0;
    while index < names.len() {
        names[index] = EffectKind::ALL[index].name();
        index += 1;
    }
    names
};

/// Every effect's name, in sorted order.
pub const VALID_EFFECT_KEYS: &[&str] = &EFFECT_NAMES;

pub const VALID_TRIGGERS: &[&str] = &[
    "on_combat_start",
    "on_combat_end",
    "on_turn_start",
    "on_turn_end",
    "on_hp_zero",
    "on_hp_restored",
    "on_damage_taken",
    "on_condition_applied",
    "on_condition_removed",
    "on_ally_down",
    "on_critical",
    "on_rest",
    "on_level_up",
    "on_spell_cast",
    "on_death",
];

pub(super) const BRANCHES: [&str; 5] = ["on_true", "on_false", "do", "consequence", "on_refusal"];

pub(super) fn is_effect_key(key: &Data) -> bool {
    matches!(key, Data::Str(text) if VALID_EFFECT_KEYS.contains(&text.as_str()))
}

// ── Patterns (all ASCII classes) ────────────────────────────────────────────────────────

pub(super) fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

pub(super) fn ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

/// `[A-Za-z_][A-Za-z0-9_]*`, the whole text.
pub(super) fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(ident_start) && chars.all(ident_char)
}

/// `[A-Za-z_][A-Za-z0-9_]{0,63}`, the whole text.
pub(super) fn is_short_identifier(text: &str) -> bool {
    is_identifier(text) && text.chars().count() <= 64
}

/// `_[A-Za-z0-9_]+`, the whole text.
pub(super) fn is_private_identifier(text: &str) -> bool {
    text.len() > 1 && text.starts_with('_') && text.chars().all(ident_char)
}

/// `[A-Za-z0-9][A-Za-z0-9._:-]*`, the whole text.
pub(super) fn is_choice_identity(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphanumeric())
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

/// `state\.[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*`, the whole text.
pub(super) fn is_state_path(text: &str) -> bool {
    text.strip_prefix("state.").is_some_and(|rest| rest.split('.').all(is_identifier))
}

/// A spatial template: `{name}` or `{a.b.c}`.
pub(super) fn is_spatial_template(text: &str) -> bool {
    text.strip_prefix('{')
        .and_then(|rest| rest.strip_suffix('}'))
        .is_some_and(|inner| inner.split('.').all(is_identifier))
}

/// `^[a-z_][a-z0-9_]*$` (`$` also matches before a final newline).
pub(super) fn is_snake_tool_name(text: &str) -> bool {
    anchored_match(text, |candidate| {
        let mut chars = candidate.chars();
        chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    })
}

/// `^[a-z][a-z0-9]*(?:-[a-z0-9]+)*$` (`$` also matches before a final newline).
pub(super) fn is_kebab(text: &str) -> bool {
    anchored_match(text, |candidate| {
        let mut parts = candidate.split('-');
        let first = parts.next().unwrap_or("");
        let mut first_chars = first.chars();
        first_chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && first_chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            && parts.all(|part| {
                !part.is_empty() && part.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
            })
    })
}

/// `on_[a-z][a-z0-9_]*`, the whole text.
pub(super) fn is_trigger_name(text: &str) -> bool {
    text.strip_prefix("on_").is_some_and(|rest| {
        let mut chars = rest.chars();
        chars.next().is_some_and(|c| c.is_ascii_lowercase())
            && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    })
}

pub(super) fn get<'a>(value: &'a Data, name: &str) -> Option<&'a Data> {
    data_ops::get(value, name)
}

pub(super) fn text(value: Option<&Data>) -> Option<&str> {
    data_ops::text(value)
}

/// Text that is non-empty once stripped.
pub(super) fn nonblank(value: Option<&Data>) -> bool {
    text(value).is_some_and(|text| !strip(text).is_empty())
}

/// The items iterating the value yields.
pub(super) fn iterate(value: &Data) -> EngineResult<Vec<Data>> {
    Ok(match value {
        Data::List(items) | Data::Tuple(items) | Data::Set(items) => items.clone(),
        Data::Dict(pairs) => keys(pairs),
        Data::Str(text) => text.chars().map(|c| Data::Str(c.to_string())).collect(),
        Data::Bytes(bytes) => bytes.iter().map(|b| Data::Int(i64::from(*b))).collect(),
        other => {
            return Err(EngineError::type_error(format!(
                "'{}' object is not iterable",
                data_ops::type_name(other)
            )))
        }
    })
}

/// Parses only, behind a cache of up to 1024 texts that parsed (a failure is checked again
/// next time).
pub(super) fn expression_error(expression: &str) -> Option<String> {
    static VALIDATED: TextCache<()> = TextCache::new(1024);
    VALIDATED
        .get_or_try(expression, |text| parse_expression(text).map(|_| ()))
        .err()
        .map(|error| error.message)
}

/// An integer (`bool` included) or a template.
pub(super) fn int_or_template(value: Option<&Data>) -> bool {
    match value {
        Some(Data::Str(text)) => is_spatial_template(text),
        Some(value) => is_int(value),
        None => false,
    }
}

/// A bool or a template.
pub(super) fn bool_or_template(value: Option<&Data>) -> bool {
    match value {
        Some(Data::Bool(_)) => true,
        Some(Data::Str(text)) => is_spatial_template(text),
        _ => false,
    }
}

pub(super) fn template(value: Option<&Data>) -> bool {
    text(value).is_some_and(is_spatial_template)
}

pub(super) fn finite_number(value: &Data) -> Option<f64> {
    match value {
        Data::Int(_) | Data::Float(_) => data_ops::number(value).filter(|n| n.is_finite()),
        _ => None,
    }
}

/// A positive number or a template.
pub(super) fn positive_number_or_template(value: Option<&Data>) -> bool {
    match value {
        Some(Data::Str(text)) => is_spatial_template(text),
        Some(value) => finite_number(value).is_some_and(|n| n > 0.0),
        None => false,
    }
}

/// A coordinate of `dimensions` numbers (integers when `integer`), or templates.
pub(super) fn coordinate(value: Option<&Data>, dimensions: usize, integer: bool) -> bool {
    match value {
        Some(Data::Str(text)) => is_spatial_template(text),
        Some(Data::List(items)) if items.len() == dimensions => items.iter().all(|item| match item {
            Data::Str(text) => is_spatial_template(text),
            Data::Int(_) => true,
            Data::Float(number) => !integer && number.is_finite(),
            _ => false,
        }),
        _ => false,
    }
}

/// The closed `{"key", "value", "missing_matches"}` metadata filter.
pub(super) fn metadata_filter_ok(selector: &Data) -> bool {
    matches!(selector, Data::Dict(pairs) if keys_equal(pairs, &["key", "value", "missing_matches"]))
        && matches!(selector.get_str("key"), Some(Data::Str(_)))
        && matches!(selector.get_str("value"), Some(Data::Str(_)))
        && bool_or_template(selector.get_str("missing_matches"))
}

/// Every effect dict, depth first.
pub(super) fn iter_effects(effects: &Data, out: &mut Vec<Data>) {
    let Data::List(items) = effects else { return };
    for effect in items {
        if !matches!(effect, Data::Dict(_)) {
            continue;
        }
        out.push(effect.clone());
        for branch in BRANCHES {
            if let Some(nested) = effect.get_str(branch) {
                iter_effects(nested, out);
            }
        }
        for handler in VALID_EFFECT_KEYS {
            if let Some(body @ Data::Dict(_)) = effect.get_str(handler) {
                for branch in BRANCHES {
                    if let Some(nested) = body.get_str(branch) {
                        iter_effects(nested, out);
                    }
                }
            }
        }
    }
}

/// The closest option within an edit distance of 3, as display text.
///
/// The recorded rules take the first minimum in an order that varies between runs; ties here
/// go to the first in sorted order of display text (`differences.md`). An option without a
/// length raises the `TypeError` the distance does.
pub fn suggest(target: &Data, options: &[Data]) -> EngineResult<Option<String>> {
    // Only a name has a closest name; any other value gets no suggestion (VE1).
    let Data::Str(target) = target else { return Ok(None) };
    let characters = |text: &str| -> Vec<Data> { text.chars().map(|c| Data::Str(c.to_string())).collect() };
    let target_items = characters(target);
    let mut scored = Vec::with_capacity(options.len());
    for option in options {
        let Data::Str(option) = option else { continue };
        scored.push((levenshtein_items(&target_items, &characters(option)), option.clone()));
    }
    scored.sort();
    Ok(scored.into_iter().next().filter(|(distance, _)| *distance <= 3).map(|(_, text)| text))
}

/// Edit distance over code points.
pub fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<Data> = a.chars().map(|c| Data::Str(c.to_string())).collect();
    let b: Vec<Data> = b.chars().map(|c| Data::Str(c.to_string())).collect();
    levenshtein_items(&a, &b)
}

/// Edit distance over the items iteration yields (characters, bytes as ints, tuple items).
fn levenshtein_items(a: &[Data], b: &[Data]) -> usize {
    let (a, b) = if a.len() < b.len() { (b, a) } else { (a, b) };
    if b.is_empty() {
        return a.len();
    }
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut current = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let insert = previous[j + 1] + 1;
            let delete = current[j] + 1;
            let substitute = previous[j] + usize::from(ca != cb);
            current.push(insert.min(delete).min(substitute));
        }
        previous = current;
    }
    previous[b.len()]
}
