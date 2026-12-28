//! `character_building`: how a Ruleset turns a player's choices into a character.
//!
//! A Ruleset declares, as data, the choices a new character or a new level asks for and the tool
//! that computes the character from the answers. The model, the page and the checks then all go
//! through one path: the choices are offered from this declaration, the answers are checked
//! against it, and the Ruleset's own tool applies them. Nothing here names a game, a class or a
//! feature; it reads only the declaration.
//!
//! ```yaml
//! character_building:
//!   participant_kind: player_character
//!   creation:   {facts: <tool>, choices: [...], apply: <tool>}
//!   advancement:
//!     level: <expression>            # the character's current level
//!     maximum_level: <expression>
//!     requires: [{condition: <expression>, reason: <player words>}]
//!     earned: [{set: {field, value}, condition}]   # optional: what earning `next_level` writes
//!     facts: <tool>                  # optional: read-only, publishes what the choices read
//!     choices: [...]
//!     apply: <tool>
//!     action: <public tool>          # optional: what the card and the Game Master call
//!     awarded_by: [<public tool>]    # optional: the tools that award a level
//!   between_levels:                  # optional: choices open outside a level
//!     facts: <tool>
//!     choices: [...]
//!     apply: <tool>
//!     action: <public tool>          # optional: what the card and the Game Master call
//!   derive: [{set: {field, value}, condition}]   # computed state, after every apply
//!   after_update: <tool>             # optional: run once for each character a rules update reaches
//! ```
//!
//! A choice is `{id, label, label_from, pick, when, default, recommended, last_resort, options, then, ...}`;
//! `pick` is one of [`Pick`]. A flow's `facts` tool runs before its choices are offered, on a copy of the character
//! that is thrown away; what it publishes is read as `facts` (a loop over the character's lists,
//! which an expression can't write, belongs there). This
//! module parses the declaration and reports every structural mistake as a [`Finding`] with its
//! path. Applying the answers lives with the package runtime (`sylvia-app`).

use crate::expr::parser::{parse_expression, BinaryOp, Literal, Node};
use sylvia_base::Json;

/// The section's key in a Ruleset.
pub const SECTION: &str = "character_building";

/// The longest answer a `text` choice may take.
pub const TEXT_LIMIT: usize = 200;

/// The roots an expression in the declaration may read. `option` only in option-level fields,
/// `item` only in a repeated choice ([`Each`]).
pub const EXPRESSION_ROOTS: [&str; 12] = [
    "character",
    "facts",
    "state",
    "campaign",
    "pick",
    "chosen",
    "option",
    "amount",
    "item",
    "next_level",
    "definitions",
    "ruleset",
];

/// How a choice is answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// Exactly one option.
    One,
    /// A number of distinct options, between `count.min` and `count.max`.
    Many,
    /// Points spread over options: each at most its `max`, the costs adding up to `points`.
    Allocate,
    /// Each option (a slot) gets one of `values`, each value used once.
    Assign,
    /// A short answer in the player's own words, copied into the sheet at `into` and never read
    /// by a rule.
    Text,
}

impl Pick {
    pub const ALL: [(&'static str, Self); 5] = [
        ("one", Self::One),
        ("many", Self::Many),
        ("allocate", Self::Allocate),
        ("assign", Self::Assign),
        ("text", Self::Text),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(_, pick)| *pick == self).map_or("one", |(name, _)| name)
    }
}

/// A condition that must hold, with what the player is told when it doesn't.
#[derive(Debug, Clone, PartialEq)]
pub struct Requirement {
    pub condition: String,
    /// A template: `{path}` is filled from the same context as the condition.
    pub reason: String,
}

/// Where a choice's options come from, and what each one shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// A list: a definitions table, or an expression over the character and earlier picks.
    pub from: String,
    /// The option's id, an expression over `option`.
    pub id: String,
    /// The option's player label, an expression over `option`.
    pub label: String,
    pub detail: Option<String>,
    /// A few characters the card sets at the option's edge, such as a price or a die.
    pub aside: Option<String>,
    /// Each unmet requirement makes the option unavailable, with its reason.
    pub requires: Vec<Requirement>,
    /// `many`: the ids of the options that have to be picked with this one.
    pub needs: Option<String>,
    /// `allocate`: the most points this option may take.
    pub max: Option<String>,
    /// `allocate`: what giving `amount` points to this option costs (default: `amount`).
    pub cost: Option<String>,
}

/// How many options a `many` choice takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Count {
    pub min: String,
    pub max: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Choice {
    pub id: String,
    pub label: String,
    /// The label as an expression, when it comes from the data (a table's own wording); `label`
    /// is shown when it gives nothing.
    pub label_from: Option<String>,
    pub pick: Pick,
    /// The choice exists only when this holds.
    pub when: Option<String>,
    /// The answer the player's card starts with, for them to keep or change. A caller that leaves
    /// the choice out is still told to answer it.
    pub default: Option<String>,
    /// `one`, `many` and `allocate`: the option ids the Ruleset recommends, best first. Read only when
    /// the player asks for the recommended choices, which they see before anything is applied.
    pub recommended: Option<String>,
    /// `one` and `many`: the option ids taken once no recommended one is left. The card doesn't call
    /// them recommended.
    pub last_resort: Option<String>,
    pub options: Option<Options>,
    /// `many` only.
    pub count: Option<Count>,
    /// `allocate` only: the total cost to spend, exactly.
    pub points: Option<String>,
    /// `assign` only: the list of values to place.
    pub values: Option<String>,
    /// `text` only.
    pub max_length: usize,
    /// `text` only: the sheet field the answer is copied into.
    pub into: Option<String>,
    /// Asked once this choice is answered, reading `pick.<id>` and `chosen.<id>`.
    pub then: Vec<Choice>,
    /// Asked once per row of a list rather than once.
    pub each: Option<Each>,
}

/// A choice repeated over a list: one declaration, one offered choice per row. Every field of
/// the choice reads the row as `item`. The answer is a mapping from each row's id to that row's
/// answer, so `pick.<id>` and `chosen.<id>` are keyed by row id too.
#[derive(Debug, Clone, PartialEq)]
pub struct Each {
    /// The rows: a list, or a mapping whose keys become each row's `id`.
    pub from: String,
    /// Each row's stable id, read from `item`.
    pub id: String,
}

/// A set of choices and the tool that applies their answers.
#[derive(Debug, Clone, PartialEq)]
pub struct Flow {
    /// An internal tool, with the apply tool's two parameters, that publishes what the choices
    /// read as `facts`. It runs on a copy of the character; nothing it writes is kept.
    pub facts: Option<String>,
    pub choices: Vec<Choice>,
    /// An internal tool of the Ruleset with the parameters `character` (`resolve: participant`)
    /// and `character_state` (`resolve: entity`). The engine also gives it `picks`, the checked
    /// answers by choice id, and `chosen`, the option rows they picked; they are not declared,
    /// since no caller supplies them.
    pub apply: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Advancement {
    pub flow: Flow,
    pub level: String,
    pub maximum_level: String,
    pub requires: Vec<Requirement>,
    /// What earning `next_level` writes on the character's state, for `requires` to read. Empty
    /// when a level needs no award.
    pub earned: Vec<Calculation>,
    /// The public tool that takes a level in play, from the level-up card and from the Game
    /// Master alike. Its inputs are [`ACTION_PARAMETERS`]; the engine checks `picks` before it
    /// runs, and it calls the flow's apply tool. `None` when a level can't be taken in play.
    pub action: Option<String>,
    /// The public tools that award a level, so that the card can stand where the story told it.
    pub awarded_by: Vec<String>,
}

/// Choices a character has open outside a level: one an earlier version of the rules never asked for,
/// say. The flow's `facts` say what is open now, and with nothing on offer there is no card.
#[derive(Debug, Clone, PartialEq)]
pub struct BetweenLevels {
    pub flow: Flow,
    /// The public tool that records the answers in play, with the inputs of [`Advancement::action`].
    pub action: Option<String>,
}

/// One computed state field.
#[derive(Debug, Clone, PartialEq)]
pub struct Calculation {
    pub field: String,
    pub value: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CharacterBuilding {
    pub participant_kind: String,
    pub creation: Option<Flow>,
    pub advancement: Option<Advancement>,
    pub between_levels: Option<BetweenLevels>,
    pub derive: Vec<Calculation>,
    /// An internal tool with the apply tool's two parameters. A rules update runs it for each of a
    /// campaign's characters, to move what earlier versions saved to where this one keeps it.
    /// Running it on its own result changes nothing.
    pub after_update: Option<String>,
}

impl CharacterBuilding {
    /// Every flow, by its key in the section.
    pub fn flows(&self) -> impl Iterator<Item = (&'static str, &Flow)> {
        let creation = self.creation.as_ref().map(|flow| ("creation", flow));
        let advancement = self.advancement.as_ref().map(|advancement| ("advancement", &advancement.flow));
        let between = self.between_levels.as_ref().map(|between| ("between_levels", &between.flow));
        [creation, advancement, between].into_iter().flatten()
    }

    /// The public tools that carry a flow's answers out in play, each with its flow and that flow's key.
    fn actions(&self) -> impl Iterator<Item = (&'static str, &str, &Flow)> {
        let advancement = self
            .advancement
            .as_ref()
            .and_then(|advancement| Some(("advancement", advancement.action.as_deref()?, &advancement.flow)));
        let between = self
            .between_levels
            .as_ref()
            .and_then(|between| Some(("between_levels", between.action.as_deref()?, &between.flow)));
        [advancement, between].into_iter().flatten()
    }

    /// Every choice of every flow, depth first, with its flow name.
    pub fn all_choices(&self) -> Vec<(&'static str, &Choice)> {
        fn walk<'a>(flow: &'static str, choices: &'a [Choice], out: &mut Vec<(&'static str, &'a Choice)>) {
            for choice in choices {
                out.push((flow, choice));
                walk(flow, &choice.then, out);
            }
        }
        let mut out = Vec::new();
        for (name, flow) in self.flows() {
            walk(name, &flow.choices, &mut out);
        }
        out
    }
}

/// A mistake in the declaration: what is wrong, where, and what to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub code: &'static str,
    /// The dotted path under `character_building`, such as `advancement.choices[2].options.from`.
    pub path: String,
    pub message: String,
    pub guidance: String,
}

impl Finding {
    fn new(code: &'static str, path: &str, message: impl Into<String>, guidance: impl Into<String>) -> Self {
        Self { code, path: format!("{SECTION}{path}"), message: message.into(), guidance: guidance.into() }
    }
}

struct Reader {
    findings: Vec<Finding>,
}

/// Whether `text` can key an answer: a lower-case letter, then lower-case letters, digits and
/// underscores, up to 64 in all. Choice ids and a repeated choice's row ids.
pub fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && text.len() <= 64
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn is_field_path(text: &str) -> bool {
    !text.is_empty()
        && text.split('.').all(|part| {
            let mut chars = part.chars();
            chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
                && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
        })
}

/// A piece of a reason template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemplatePart<'a> {
    Text(&'a str),
    /// A `{path}` placeholder: a plain field path, filled when the reason is shown.
    Field(&'a str),
}

/// A reason template's pieces. Only a plain field path between braces is a placeholder; any other
/// text, braces included, is literal. Admission and the page read templates through this alone.
pub fn template_parts(text: &str) -> Vec<TemplatePart<'_>> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut search = 0;
    while let Some(offset) = text[search..].find('{') {
        let open = search + offset;
        let Some(length) = text[open + 1..].find('}') else { break };
        let inner = &text[open + 1..open + 1 + length];
        if is_field_path(inner) {
            if start < open {
                parts.push(TemplatePart::Text(&text[start..open]));
            }
            parts.push(TemplatePart::Field(inner));
            start = open + length + 2;
            search = start;
        } else {
            search = open + 1;
        }
    }
    if start < text.len() {
        parts.push(TemplatePart::Text(&text[start..]));
    }
    parts
}

/// The known key nearest to `key`, for "did you mean".
fn nearest<'a>(key: &str, known: &[&'a str]) -> Option<&'a str> {
    use super::schema_validator::levenshtein;
    known
        .iter()
        .copied()
        .min_by_key(|candidate| levenshtein(key, candidate))
        .filter(|c| levenshtein(key, c) <= 3)
}

impl Reader {
    fn report(
        &mut self,
        code: &'static str,
        path: &str,
        message: impl Into<String>,
        guidance: impl Into<String>,
    ) {
        self.findings.push(Finding::new(code, path, message, guidance));
    }

    /// `value` when it is a mapping; otherwise reported.
    fn object<'a>(&mut self, value: &'a Json, path: &str, what: &str) -> Option<&'a Json> {
        match value {
            map if map.is_object() => Some(map),
            _ => {
                self.report(
                    "character_building_shape",
                    path,
                    format!("{what} must be a mapping."),
                    "Write it as a mapping of its fields.",
                );
                None
            }
        }
    }

    fn known_keys(&mut self, map: &Json, path: &str, known: &[&str]) {
        for key in map.as_object().into_iter().flat_map(|fields| fields.keys()) {
            if !known.contains(&key.as_str()) {
                let guidance = match nearest(key, known) {
                    Some(near) => format!(
                        "No part reads '{key}'. Did you mean '{near}'? Known fields: {}.",
                        known.join(", ")
                    ),
                    None => format!("No part reads '{key}'. Known fields: {}.", known.join(", ")),
                };
                self.report(
                    "character_building_unknown_key",
                    &format!("{path}.{key}"),
                    format!("'{key}' is not a field here."),
                    guidance,
                );
            }
        }
    }

    fn text(&mut self, map: &Json, key: &str, path: &str, required: bool) -> Option<String> {
        match map.get(key) {
            None | Some(Json::Null) if !required => None,
            Some(Json::String(text)) if !text.trim().is_empty() => Some(text.clone()),
            _ => {
                self.report(
                    "character_building_field",
                    &format!("{path}.{key}"),
                    format!("'{key}' must be non-empty text."),
                    format!("Give '{key}' as text."),
                );
                None
            }
        }
    }

    /// An expression: text, or a number or boolean written as YAML.
    fn expression(&mut self, map: &Json, key: &str, path: &str, required: bool) -> Option<String> {
        let text = match map.get(key) {
            None | Some(Json::Null) if !required => return None,
            Some(Json::String(text)) if !text.trim().is_empty() => text.clone(),
            Some(Json::Number(number)) => number.to_string(),
            Some(Json::Bool(flag)) => flag.to_string(),
            _ => {
                self.report(
                    "character_building_field",
                    &format!("{path}.{key}"),
                    format!("'{key}' must be an expression."),
                    format!("Give '{key}' as an expression, such as \"character.level\"."),
                );
                return None;
            }
        };
        self.check_expression(&text, &format!("{path}.{key}"));
        Some(text)
    }

    fn check_expression(&mut self, text: &str, path: &str) {
        match parse_expression(text) {
            Err(error) => self.report(
                "character_building_expression_invalid",
                path,
                format!("The expression doesn't parse: {}", error.message),
                "Correct the expression in the Ruleset expression language.",
            ),
            Ok(node) => {
                let mut roots = Vec::new();
                field_roots(&node, &mut roots);
                for root in roots {
                    if !EXPRESSION_ROOTS.contains(&root.as_str()) && !root.starts_with('_') {
                        self.report(
                            "character_building_expression_root",
                            path,
                            format!("The expression reads '{root}', which isn't available here."),
                            format!("Read one of: {}.", EXPRESSION_ROOTS.join(", ")),
                        );
                    }
                }
                for literal in literal_id_comparisons(&node) {
                    self.report(
                        "character_building_literal_id",
                        path,
                        format!("The expression compares a choice or an option to the literal '{literal}'."),
                        "What differs between options belongs in the table the options come from: add a column (for example a true/false field) and read it, instead of naming an option.",
                    );
                }
            }
        }
    }

    fn template(&mut self, text: &str, path: &str) {
        for part in template_parts(text) {
            if let TemplatePart::Field(field) = part {
                self.check_expression(field, path);
            }
        }
    }

    fn requirements(&mut self, map: &Json, key: &str, path: &str) -> Vec<Requirement> {
        let Some(value) = map.get(key) else { return Vec::new() };
        let Json::Array(items) = value else {
            self.report(
                "character_building_shape",
                &format!("{path}.{key}"),
                format!("'{key}' must be a list."),
                "List each requirement as {condition, reason}.",
            );
            return Vec::new();
        };
        let mut out = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = format!("{path}.{key}[{index}]");
            let Some(item) = self.object(item, &at, "A requirement") else { continue };
            self.known_keys(item, &at, &["condition", "reason"]);
            let condition = self.expression(item, "condition", &at, true);
            let reason = self.text(item, "reason", &at, true);
            if let Some(reason) = &reason {
                self.template(reason, &format!("{at}.reason"));
            }
            if let (Some(condition), Some(reason)) = (condition, reason) {
                out.push(Requirement { condition, reason });
            }
        }
        out
    }

    fn options(&mut self, value: &Json, path: &str, pick: Pick) -> Option<Options> {
        let map = self.object(value, path, "'options'")?;
        self.known_keys(
            map,
            path,
            &["from", "id", "label", "detail", "aside", "requires", "needs", "max", "cost"],
        );
        let from = self.expression(map, "from", path, true);
        let id = self.expression(map, "id", path, false).unwrap_or_else(|| "option.id".into());
        let label = self.expression(map, "label", path, true);
        let detail = self.expression(map, "detail", path, false);
        let aside = self.expression(map, "aside", path, false);
        let requires = self.requirements(map, "requires", path);
        let needs = self.expression(map, "needs", path, false);
        if pick != Pick::Many && needs.is_some() {
            self.report(
                "character_building_field",
                &format!("{path}.needs"),
                "'needs' applies only to a many choice.",
                "Remove 'needs', or make the choice 'pick: many'.",
            );
        }
        let max = self.expression(map, "max", path, false);
        let cost = self.expression(map, "cost", path, false);
        if pick != Pick::Allocate {
            for key in ["max", "cost"] {
                if map.get(key).is_some() {
                    self.report(
                        "character_building_field",
                        &format!("{path}.{key}"),
                        format!("'{key}' applies only to an allocate choice."),
                        format!("Remove '{key}', or make the choice 'pick: allocate'."),
                    );
                }
            }
        }
        Some(Options { from: from?, id, label: label?, detail, aside, requires, needs, max, cost })
    }

    fn choices(&mut self, value: Option<&Json>, path: &str, seen: &mut Vec<String>) -> Vec<Choice> {
        let Some(value) = value else { return Vec::new() };
        let Json::Array(items) = value else {
            self.report(
                "character_building_shape",
                path,
                "Choices must be a list.",
                "List each choice as a mapping.",
            );
            return Vec::new();
        };
        let mut out = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = format!("{path}[{index}]");
            if let Some(choice) = self.choice(item, &at, seen) {
                out.push(choice);
            }
        }
        out
    }

    fn choice(&mut self, value: &Json, path: &str, seen: &mut Vec<String>) -> Option<Choice> {
        let map = self.object(value, path, "A choice")?;
        self.known_keys(
            map,
            path,
            &[
                "id",
                "label",
                "label_from",
                "pick",
                "when",
                "default",
                "recommended",
                "last_resort",
                "options",
                "count",
                "points",
                "values",
                "max_length",
                "into",
                "then",
                "each",
            ],
        );
        let id = self.text(map, "id", path, true);
        if let Some(id) = &id {
            if !is_identifier(id) {
                self.report(
                    "character_building_choice_id",
                    &format!("{path}.id"),
                    format!("'{id}' isn't a usable choice id."),
                    "Use lower-case letters, digits and underscores, starting with a letter.",
                );
            } else if seen.contains(id) {
                self.report("character_building_choice_id", &format!("{path}.id"), format!("The choice id '{id}' is used twice in this flow."), "Give every choice in a flow its own id, nested choices included: answers are keyed by it.");
            } else {
                seen.push(id.clone());
            }
        }
        let label = self.text(map, "label", path, true);
        let label_from = self.expression(map, "label_from", path, false);
        let pick = match map.get("pick") {
            Some(Json::String(name)) => match Pick::ALL.iter().find(|(known, _)| known == name) {
                Some((_, pick)) => Some(*pick),
                None => {
                    let names: Vec<&str> = Pick::ALL.iter().map(|(name, _)| *name).collect();
                    self.report(
                        "character_building_pick",
                        &format!("{path}.pick"),
                        format!("No part answers a choice by '{name}'."),
                        format!("Use one of: {}.", names.join(", ")),
                    );
                    None
                }
            },
            _ => {
                self.report(
                    "character_building_pick",
                    &format!("{path}.pick"),
                    "'pick' is required.",
                    "Say how the choice is answered: one, many, allocate, assign or text.",
                );
                None
            }
        };
        let when = self.expression(map, "when", path, false);
        let default = self.expression(map, "default", path, false);
        let recommended = self.expression(map, "recommended", path, false);
        let last_resort = self.expression(map, "last_resort", path, false);
        if path.starts_with(".between_levels.") {
            for key in ["default", "recommended", "last_resort"] {
                if map.get(key).is_some_and(|value| !value.is_null()) {
                    self.report(
                        "character_building_field",
                        &format!("{path}.{key}"),
                        format!("A choice outside a level doesn't take '{key}': the player is told nothing was picked for them."),
                        format!("Remove '{key}'."),
                    );
                }
            }
        }
        let pick = pick?;
        let expects = |key: &str| match key {
            "options" => pick != Pick::Text,
            "count" => pick == Pick::Many,
            "points" => pick == Pick::Allocate,
            "values" => pick == Pick::Assign,
            "max_length" | "into" => pick == Pick::Text,
            "recommended" => matches!(pick, Pick::One | Pick::Many | Pick::Allocate),
            "last_resort" => matches!(pick, Pick::One | Pick::Many),
            _ => true,
        };
        for key in
            ["options", "count", "points", "values", "max_length", "into", "recommended", "last_resort"]
        {
            let present = map.get(key).is_some_and(|value| !value.is_null());
            let required = expects(key) && matches!(key, "options" | "count" | "points" | "values" | "into");
            if present && !expects(key) {
                self.report(
                    "character_building_field",
                    &format!("{path}.{key}"),
                    format!("A '{}' choice doesn't take '{key}'.", pick.name()),
                    format!("Remove '{key}'."),
                );
            } else if !present && required {
                self.report(
                    "character_building_field",
                    &format!("{path}.{key}"),
                    format!("A '{}' choice needs '{key}'.", pick.name()),
                    format!("Add '{key}'."),
                );
            }
        }
        let options = match map.get("options") {
            Some(value) if expects("options") => self.options(value, &format!("{path}.options"), pick),
            _ => None,
        };
        if recommended.is_some() && options.as_ref().is_some_and(|options| options.cost.is_some()) {
            self.report(
                "character_building_field",
                &format!("{path}.recommended"),
                "A choice whose points have a 'cost' doesn't take 'recommended'.",
                "Remove 'recommended', so that the player places these points.",
            );
        }
        let count = match map.get("count") {
            Some(range) if range.is_object() && pick == Pick::Many => {
                let at = format!("{path}.count");
                self.known_keys(range, &at, &["min", "max"]);
                let min = self.expression(range, "min", &at, true);
                let max = self.expression(range, "max", &at, true);
                Some(Count { min: min.unwrap_or_default(), max: max.unwrap_or_default() })
            }
            Some(_) if pick == Pick::Many => self
                .expression(map, "count", path, true)
                .map(|exact| Count { min: exact.clone(), max: exact }),
            _ => None,
        };
        let points = if pick == Pick::Allocate { self.expression(map, "points", path, true) } else { None };
        let values = if pick == Pick::Assign { self.expression(map, "values", path, true) } else { None };
        let max_length = match map.get("max_length") {
            None => 80,
            Some(Json::Number(number)) => match number.as_u64().and_then(|n| usize::try_from(n).ok()) {
                Some(n) if (1..=TEXT_LIMIT).contains(&n) => n,
                _ => {
                    self.report(
                        "character_building_field",
                        &format!("{path}.max_length"),
                        format!("'max_length' must be 1 to {TEXT_LIMIT}."),
                        "Give a whole number of characters.",
                    );
                    80
                }
            },
            Some(_) => {
                self.report(
                    "character_building_field",
                    &format!("{path}.max_length"),
                    "'max_length' must be a number.",
                    "Give a whole number of characters.",
                );
                80
            }
        };
        let into = if pick == Pick::Text {
            let into = self.text(map, "into", path, true);
            if let Some(into) = &into {
                if !is_field_path(into) {
                    self.report(
                        "character_building_field",
                        &format!("{path}.into"),
                        format!("'{into}' isn't a field path."),
                        "Name the sheet field, such as \"name\".",
                    );
                }
            }
            into
        } else {
            None
        };
        let then = self.choices(map.get("then"), &format!("{path}.then"), seen);
        let each = match map.get("each") {
            None | Some(Json::Null) => None,
            Some(value) => {
                let at = format!("{path}.each");
                let each = self.object(value, &at, "'each'");
                each.and_then(|each| {
                    self.known_keys(each, &at, &["from", "id"]);
                    let from = self.expression(each, "from", &at, true);
                    let id = self.expression(each, "id", &at, true);
                    Some(Each { from: from?, id: id? })
                })
            }
        };
        if each.is_some() && (pick == Pick::Text || !then.is_empty()) {
            self.report(
                "character_building_field",
                &format!("{path}.each"),
                "A repeated choice can't be a text answer or lead to further choices.",
                "Answer it by one, many, allocate or assign, and declare any further choice as its own repeated choice over the same rows.",
            );
        }
        if pick == Pick::Text && !then.is_empty() {
            self.report(
                "character_building_field",
                &format!("{path}.then"),
                "A text answer can't lead to further choices.",
                "Rules never read a text answer; move the nested choices elsewhere.",
            );
        }
        Some(Choice {
            id: id?,
            label: label?,
            label_from,
            pick,
            when,
            default,
            recommended,
            last_resort,
            options,
            count,
            points,
            values,
            max_length,
            into,
            then,
            each,
        })
    }

    fn flow(&mut self, map: &Json, path: &str) -> Option<Flow> {
        let mut seen = Vec::new();
        let facts = self.text(map, "facts", path, false);
        let choices = self.choices(map.get("choices"), &format!("{path}.choices"), &mut seen);
        let apply = self.text(map, "apply", path, true);
        Some(Flow { facts, choices, apply: apply? })
    }

    /// The names listed under `key`.
    fn names(&mut self, map: &Json, key: &str, path: &str) -> Vec<String> {
        match map.get(key) {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Array(items)) if items.iter().all(Json::is_string) => {
                items.iter().filter_map(Json::as_str).map(str::to_owned).collect()
            }
            Some(_) => {
                self.report(
                    "character_building_shape",
                    &format!("{path}.{key}"),
                    format!("'{key}' must be a list of names."),
                    format!("Write '{key}' as a list, such as [award_level]."),
                );
                Vec::new()
            }
        }
    }

    /// Whether `requires` reads each state field that `earned` sets. An award nothing reads could
    /// never open a level.
    fn award_is_read(&mut self, earned: &[Calculation], requires: &[Requirement]) {
        for (index, award) in earned.iter().enumerate() {
            let field = &award.field;
            if !requires.iter().any(|requirement| reads_state_field(&requirement.condition, field)) {
                self.report(
                    "award_unread",
                    &format!(".advancement.earned[{index}].set.field"),
                    format!("Earning a level sets '{field}', but no condition in advancement.requires reads it, so the award could never open a level."),
                    format!("Read state.{field} in a condition of advancement.requires, or set the field that condition reads."),
                );
            }
        }
    }

    /// The calculations listed under `key`: `[{set: {field, value}, condition}]`.
    fn calculations(&mut self, map: &Json, key: &str, path: &str) -> Vec<Calculation> {
        let path = format!("{path}.{key}");
        let items = match map.get(key) {
            None | Some(Json::Null) => return Vec::new(),
            Some(Json::Array(items)) => items,
            Some(_) => {
                self.report(
                    "character_building_shape",
                    &path,
                    format!("'{key}' must be a list."),
                    "List each calculation as {set: {field, value}, condition}.",
                );
                return Vec::new();
            }
        };
        let mut out = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let at = format!("{path}[{index}]");
            let Some(item) = self.object(item, &at, "A calculation") else { continue };
            self.known_keys(item, &at, &["set", "condition"]);
            let condition = self.expression(item, "condition", &at, false);
            let set = item.get("set").and_then(|set| self.object(set, &format!("{at}.set"), "'set'"));
            let Some(set) = set else { continue };
            self.known_keys(set, &format!("{at}.set"), &["field", "value"]);
            let field = self.text(set, "field", &format!("{at}.set"), true);
            let value = self.expression(set, "value", &format!("{at}.set"), true);
            if let Some(field) = &field {
                if !is_field_path(field) {
                    self.report(
                        "character_building_field",
                        &format!("{at}.set.field"),
                        format!("'{field}' isn't a field path."),
                        "Name a state field, such as \"max_hp\".",
                    );
                }
            }
            if let (Some(field), Some(value)) = (field, value) {
                out.push(Calculation { field, value, condition });
            }
        }
        out
    }
}

/// Whether `expression` reads the state field at `field`, whole, in part or within a larger read.
pub fn reads_state_field(expression: &str, field: &str) -> bool {
    let mut read = Vec::new();
    if let Ok(node) = parse_expression(expression) {
        state_fields(&node, &mut read);
    }
    let within = |outer: &str, inner: &str| {
        outer.is_empty()
            || inner.strip_prefix(outer).is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
    };
    read.iter().any(|name| within(name, field) || within(field, name))
}

/// The path under `state` of every state field read, such as `marks` or `resources.marks`; empty
/// for a read of the whole state. A path stops at an index the expression works out.
fn state_fields(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Literal(_) => {}
        Node::Field(segments) => {
            if let Some((_, index)) = segments.first().filter(|(name, _)| name == "state") {
                let mut path = Vec::new();
                if index.is_none() {
                    for (name, index) in &segments[1..] {
                        path.push(name.as_str());
                        if index.is_some() {
                            break;
                        }
                    }
                }
                out.push(path.join("."));
            }
            for index in segments.iter().filter_map(|(_, index)| index.as_ref()) {
                state_fields(index, out);
            }
        }
        Node::Unary(_, operand) => state_fields(operand, out),
        Node::Binary(_, left, right) => {
            state_fields(left, out);
            state_fields(right, out);
        }
        Node::Call(_, args) => args.iter().for_each(|arg| state_fields(arg, out)),
    }
}

/// The first segment of every field read.
fn field_roots(node: &Node, out: &mut Vec<String>) {
    match node {
        Node::Literal(_) => {}
        Node::Field(segments) => {
            if let Some((name, _)) = segments.first() {
                if !out.contains(name) {
                    out.push(name.clone());
                }
            }
            for (_, index) in segments {
                if let Some(index) = index {
                    field_roots(index, out);
                }
            }
        }
        Node::Unary(_, operand) => field_roots(operand, out),
        Node::Binary(_, left, right) => {
            field_roots(left, out);
            field_roots(right, out);
        }
        Node::Call(_, args) => args.iter().for_each(|arg| field_roots(arg, out)),
    }
}

/// Whether a field read is a choice's answer or an option's identity: `pick.x`, `picks.x`, or a
/// path under `option`, `chosen` or `row` ending in `id`.
fn names_a_choice(node: &Node) -> bool {
    let Node::Field(segments) = node else { return false };
    let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
    match names.as_slice() {
        ["pick" | "picks", _, ..] => true,
        [root, .., "id"] => matches!(*root, "option" | "chosen" | "row" | "item"),
        _ => false,
    }
}

/// The text literals an expression compares a choice's answer or an option's id to.
pub fn literal_id_comparisons(node: &Node) -> Vec<String> {
    let mut out = Vec::new();
    let mut pending = vec![node];
    while let Some(current) = pending.pop() {
        match current {
            Node::Binary(op, left, right) => {
                if matches!(
                    op,
                    BinaryOp::Eq | BinaryOp::Ne | BinaryOp::In | BinaryOp::NotIn | BinaryOp::Contains
                ) {
                    for (a, b) in [(left, right), (right, left)] {
                        if let (Node::Literal(Literal::Str(text)), true) = (a.as_ref(), names_a_choice(b)) {
                            out.push(text.clone());
                        }
                    }
                }
                pending.push(left);
                pending.push(right);
            }
            Node::Unary(_, operand) => pending.push(operand),
            Node::Call(_, args) => {
                // A function given both a choice's answer and a text literal (`occurrences`,
                // `without`, `indices`) compares them just as `==` would.
                if args.iter().any(names_a_choice) {
                    out.extend(args.iter().filter_map(|arg| match arg {
                        Node::Literal(Literal::Str(text)) => Some(text.clone()),
                        _ => None,
                    }));
                }
                pending.extend(args.iter());
            }
            Node::Field(segments) => {
                pending.extend(segments.iter().filter_map(|(_, index)| index.as_deref()));
            }
            Node::Literal(_) => {}
        }
    }
    out
}

/// Parse a Ruleset's `character_building` section. `tools` are the Ruleset's tool names, so an
/// `apply` naming no tool is reported. Every mistake is reported, not just the first.
pub fn parse(section: &Json, tools: &[String]) -> Result<CharacterBuilding, Vec<Finding>> {
    let mut reader = Reader { findings: Vec::new() };
    let Some(map) = reader.object(section, "", "'character_building'") else {
        return Err(reader.findings);
    };
    let known = ["participant_kind", "creation", "advancement", "between_levels", "derive", "after_update"];
    reader.known_keys(map, "", &known);
    let participant_kind = reader.text(map, "participant_kind", "", true);
    let creation = match map.get("creation") {
        None | Some(Json::Null) => None,
        Some(value) => reader.object(value, ".creation", "'creation'").and_then(|creation| {
            reader.known_keys(creation, ".creation", &["facts", "choices", "apply"]);
            reader.flow(creation, ".creation")
        }),
    };
    let advancement = match map.get("advancement") {
        None | Some(Json::Null) => None,
        Some(value) => reader.object(value, ".advancement", "'advancement'").and_then(|advancement| {
            reader.known_keys(
                advancement,
                ".advancement",
                &[
                    "level",
                    "maximum_level",
                    "requires",
                    "earned",
                    "facts",
                    "choices",
                    "apply",
                    "action",
                    "awarded_by",
                ],
            );
            let level = reader.expression(advancement, "level", ".advancement", true);
            let maximum_level = reader.expression(advancement, "maximum_level", ".advancement", true);
            let requires = reader.requirements(advancement, "requires", ".advancement");
            let earned = reader.calculations(advancement, "earned", ".advancement");
            reader.award_is_read(&earned, &requires);
            let flow = reader.flow(advancement, ".advancement");
            let action = reader.text(advancement, "action", ".advancement", false);
            let awarded_by = reader.names(advancement, "awarded_by", ".advancement");
            Some(Advancement {
                flow: flow?,
                level: level?,
                maximum_level: maximum_level?,
                requires,
                earned,
                action,
                awarded_by,
            })
        }),
    };
    let between_levels = match map.get("between_levels") {
        None | Some(Json::Null) => None,
        Some(value) => reader.object(value, ".between_levels", "'between_levels'").and_then(|between| {
            reader.known_keys(between, ".between_levels", &["facts", "choices", "apply", "action"]);
            let flow = reader.flow(between, ".between_levels");
            let action = reader.text(between, "action", ".between_levels", false);
            Some(BetweenLevels { flow: flow?, action })
        }),
    };
    let after_update = reader.text(map, "after_update", "", false);
    if let Some(tool) = after_update.as_ref().filter(|tool| !tools.contains(tool)) {
        reader.report(
            "character_building_apply_tool",
            ".after_update",
            format!("No tool '{tool}' is declared."),
            "Name an internal tool of this Ruleset that takes character and character_state.",
        );
    }
    if ["creation", "advancement", "after_update"].iter().all(|key| map.get(key).is_none()) {
        reader.report(
            "character_building_empty",
            "",
            "None of creation, advancement and after_update is declared.",
            "Declare 'creation', 'advancement' or 'after_update', or remove the section.",
        );
    }
    let derive = reader.calculations(map, "derive", "");
    let building = CharacterBuilding {
        participant_kind: participant_kind.unwrap_or_default(),
        creation,
        advancement,
        between_levels,
        derive,
        after_update,
    };
    for (path, flow) in building.flows() {
        for (key, tool) in [("apply", Some(&flow.apply)), ("facts", flow.facts.as_ref())] {
            match tool {
                Some(tool) if !tools.contains(tool) => reader.report(
                    "character_building_apply_tool",
                    &format!(".{path}.{key}"),
                    format!("No tool '{tool}' is declared."),
                    "Name an internal tool of this Ruleset that takes character and character_state.",
                ),
                _ => {}
            }
        }
    }
    for (path, action, _) in building.actions() {
        if !tools.iter().any(|tool| tool == action) {
            reader.report(
                "character_building_action",
                &format!(".{path}.action"),
                format!("No tool '{action}' is declared."),
                "Name a public tool of this Ruleset that takes character, character_state and picks, and calls the apply tool.",
            );
        }
    }
    let awards = building.advancement.iter().flat_map(|advancement| &advancement.awarded_by);
    for (index, award) in awards.enumerate().filter(|(_, award)| !tools.contains(award)) {
        reader.report(
            "character_building_award_tool",
            &format!(".advancement.awarded_by[{index}]"),
            format!("No tool '{award}' is declared."),
            "Name the public tools of this Ruleset that award a level.",
        );
    }
    if reader.findings.is_empty() {
        Ok(building)
    } else {
        Err(reader.findings)
    }
}

/// Where an apply tool compares a choice's answer or an option's id to a literal: in the tool, and
/// in every tool and procedure it runs, however deep: by `call`, by `defer`, by a `trigger`
/// (every procedure that answers it) and by an initiative trigger's procedure. Every text in them that parses as an
/// expression is read, which covers each position the executor evaluates (conditions,
/// pre-conditions, `require`, `aoe` filters, evaluated values, amounts, call parameters) without
/// keeping a list of them; a text that doesn't parse can't branch, and the other checks report it.
pub fn apply_tool_literal_ids(ruleset: &sylvia_base::yaml::Data, tool: &str) -> Vec<Finding> {
    use sylvia_base::yaml::Data;
    /// What the apply tool runs besides its own effects.
    enum Runs {
        /// A tool or a procedure by name: `call`, `defer` (`call` or `tool`), and an initiative
        /// trigger's `procedure` or `procedure_name`.
        Named(String),
        /// Every procedure whose `trigger` is this: the `trigger` effect.
        Trigger(String),
    }
    fn named(value: Option<&Data>, keys: &[&str]) -> Option<String> {
        match value? {
            Data::Str(name) => Some(name.clone()),
            body @ Data::Dict(_) => keys.iter().find_map(|key| match body.get_str(key) {
                Some(Data::Str(name)) => Some(name.clone()),
                _ => None,
            }),
            _ => None,
        }
    }
    fn walk(value: &Data, at: &str, out: &mut Vec<Finding>, runs: &mut Vec<Runs>) {
        match value {
            Data::Str(text) => {
                if let Ok(node) = parse_expression(text) {
                    for literal in literal_id_comparisons(&node) {
                        out.push(Finding {
                            code: "character_building_literal_id",
                            path: at.to_owned(),
                            message: format!(
                                "The apply tool compares a choice or an option to the literal '{literal}'."
                            ),
                            guidance: "What differs between options belongs in the table the options come \
                                       from: add a column and read it, instead of naming an option."
                                .into(),
                        });
                    }
                }
            }
            Data::Dict(pairs) => {
                runs.extend(named(value.get_str("call"), &["name"]).map(Runs::Named));
                if let Some(body @ Data::Dict(_)) = value.get_str("defer") {
                    runs.extend(named(Some(body), &["call", "tool"]).map(Runs::Named));
                }
                if let Some(body @ Data::Dict(_)) = value.get_str("register_initiative_trigger") {
                    runs.extend(named(Some(body), &["procedure", "procedure_name"]).map(Runs::Named));
                }
                runs.extend(named(value.get_str("trigger"), &["name", "trigger"]).map(Runs::Trigger));
                for (key, item) in pairs {
                    let key = match key {
                        Data::Str(key) => key.clone(),
                        _ => continue,
                    };
                    walk(item, &format!("{at}.{key}"), out, runs);
                }
            }
            Data::List(items) | Data::Tuple(items) => {
                for (index, item) in items.iter().enumerate() {
                    walk(item, &format!("{at}[{index}]"), out, runs);
                }
            }
            _ => {}
        }
    }
    let section = |key: &str| -> &[(Data, Data)] {
        match ruleset.get_str(key) {
            Some(Data::Dict(pairs)) => pairs,
            _ => &[],
        }
    };
    let find = |key: &str, name: &str| {
        section(key).iter().find(|(k, _)| matches!(k, Data::Str(k) if k == name)).map(|(_, value)| value)
    };
    let mut out = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    let mut pending = vec![Runs::Named(tool.to_owned())];
    while let Some(runs) = pending.pop() {
        // A name is a tool, else a procedure; a trigger is every procedure that answers it.
        let targets: Vec<(String, &Data)> = match runs {
            Runs::Named(name) => find("tools", &name)
                .map(|value| (format!("tools.{name}"), value))
                .or_else(|| find("procedures", &name).map(|value| (format!("procedures.{name}"), value)))
                .into_iter()
                .collect(),
            Runs::Trigger(trigger) => section("procedures")
                .iter()
                .filter(|(_, value)| matches!(value.get_str("trigger"), Some(Data::Str(t)) if *t == trigger))
                .filter_map(|(name, value)| match name {
                    Data::Str(name) => Some((format!("procedures.{name}"), value)),
                    _ => None,
                })
                .collect(),
        };
        for (at, value) in targets {
            if seen.contains(&at) {
                continue;
            }
            seen.push(at.clone());
            let mut runs = Vec::new();
            match value {
                // A procedure's own `trigger` says when it runs, not what it runs.
                Data::Dict(pairs) if at.starts_with("procedures.") => {
                    for (key, item) in pairs {
                        match key {
                            Data::Str(key) if key != "trigger" => {
                                walk(item, &format!("{at}.{key}"), &mut out, &mut runs);
                            }
                            _ => {}
                        }
                    }
                }
                _ => walk(value, &at, &mut out, &mut runs),
            }
            pending.extend(runs);
        }
    }
    out
}

/// The parameters every apply tool declares. The engine adds `picks` and `chosen`.
pub const APPLY_PARAMETERS: [&str; 2] = ["character", "character_state"];

/// The inputs the engine passes an apply tool besides its parameters: the checked answers by
/// choice id, and the option rows they picked.
pub const APPLY_INPUTS: [&str; 2] = ["picks", "chosen"];

/// The inputs a flow's `action` takes, all required and no others: the character, its state,
/// and the player's answers by choice id.
pub const ACTION_PARAMETERS: [&str; 3] = ["character", "character_state", PICKS];

/// The action's answers: the one object input a caller supplies whose fields no schema names,
/// since the engine checks them against the choices on offer.
pub const PICKS: &str = "picks";

/// What the engine gives the action besides its parameters: `chosen`, the option rows the picks
/// chose; `confirm`, true when the Game Master proposes the level, so that the tool asks the player
/// first, and false when the player took it themselves; and `named`, the choices in the player's
/// words ([`NAMED_FIELDS`]), for that question.
pub const ACTION_INPUTS: [&str; 3] = ["chosen", "confirm", "named"];

/// What each row of `named` holds, one row per choice in the card's order: the choice's id; its
/// label; the ids of the options picked; their names as one text, empty when none was picked; how
/// many more it could have taken; and whether nothing was left on offer to answer it.
pub const NAMED_FIELDS: [&str; 6] = ["choice", "label", "options", "text", "more", "nothing_left"];

/// The flows whose answers a public tool can carry out in play.
const ACTION_FLOWS: [&str; 2] = ["advancement", "between_levels"];

/// The tools a Ruleset's `character_building` flows name as their `action`, as written, each with its
/// flow's key.
pub fn action_tools(ruleset: &sylvia_base::yaml::Data) -> Vec<(&'static str, String)> {
    ruleset.get_str(SECTION).map_or_else(Vec::new, flow_actions)
}

/// [`action_tools`], from the `character_building` section itself.
pub fn flow_actions(section: &sylvia_base::yaml::Data) -> Vec<(&'static str, String)> {
    let named = |flow: &'static str| match section.get_str(flow)?.get_str("action") {
        Some(sylvia_base::yaml::Data::Str(name)) => Some((flow, name.clone())),
        _ => None,
    };
    ACTION_FLOWS.into_iter().filter_map(named).collect()
}

/// The tools a Ruleset's `character_building` flows name as their `apply` tool, as written.
pub fn apply_tools(ruleset: &sylvia_base::yaml::Data) -> Vec<String> {
    use sylvia_base::yaml::Data;
    let Some(section) = ruleset.get_str(SECTION) else { return Vec::new() };
    ["creation", "advancement", "between_levels"]
        .into_iter()
        .filter_map(|flow| section.get_str(flow))
        .filter_map(|flow| match flow.get_str("apply") {
            Some(Data::Str(name)) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

/// Every finding about a Ruleset's `character_building` section and its apply tools (their
/// parameters, and no branch on a choice). `ruleset` is the whole resolved Ruleset; a Ruleset
/// without the section has none. The ruleset check (`check_package`) reports these.
pub fn check(ruleset: &sylvia_base::yaml::Data) -> Vec<Finding> {
    use sylvia_base::yaml::Data;
    let Some(section) = ruleset.get_str(SECTION).filter(|section| !matches!(section, Data::None)) else {
        return Vec::new();
    };
    let tools: &[(Data, Data)] = match ruleset.get_str("tools") {
        Some(Data::Dict(pairs)) => pairs,
        _ => &[],
    };
    let Ok(section) = section.to_loaded().to_json() else {
        return vec![Finding::new(
            "character_building_shape",
            "",
            "The section must be plain data.",
            "Write the section as mappings, lists, text and numbers.",
        )];
    };
    let names: Vec<String> = tools
        .iter()
        .filter_map(|(name, _)| match name {
            Data::Str(name) => Some(name.clone()),
            _ => None,
        })
        .collect();
    let building = match parse(&section, &names) {
        Ok(building) => building,
        Err(findings) => return findings,
    };
    let mut findings = Vec::new();
    for (name, flow) in building.flows() {
        for (key, tool_name) in [("apply", Some(&flow.apply)), ("facts", flow.facts.as_ref())] {
            let Some(tool_name) = tool_name else { continue };
            findings.extend(tool_parameters(ruleset, tools, tool_name, &format!(".{name}.{key}")));
        }
        // Only the apply tool reads the picks; the facts tool runs before there are any.
        findings.extend(apply_tool_literal_ids(ruleset, &flow.apply));
    }
    let mut taken: Vec<&str> = Vec::new();
    for (path, action, flow) in building.actions() {
        findings.extend(action_shape(ruleset, tools, action, path, flow));
        if taken.contains(&action) {
            findings.push(Finding::new(
                "character_building_action",
                &format!(".{path}.action"),
                format!("The tool '{action}' is the action of another flow too, so its answers would be checked against that flow's choices."),
                "Give each flow an action of its own.",
            ));
        }
        taken.push(action);
    }
    if let Some(tool) = &building.after_update {
        findings.extend(tool_parameters(ruleset, tools, tool, ".after_update"));
    }
    findings
}

/// The findings for a flow's `action` that isn't one: inputs other than [`ACTION_PARAMETERS`], or
/// answers that never reach the apply tool.
fn action_shape(
    ruleset: &sylvia_base::yaml::Data,
    tools: &[(sylvia_base::yaml::Data, sylvia_base::yaml::Data)],
    name: &str,
    path: &str,
    flow: &Flow,
) -> Vec<Finding> {
    use sylvia_base::yaml::Data;
    let report = |message: String, guidance: String| {
        Finding::new("character_building_action", &format!(".{path}.action"), message, guidance)
    };
    if *name == flow.apply || flow.facts.as_deref() == Some(name) {
        return vec![report(
            format!("The tool '{name}' is also this flow's apply or facts tool."),
            "Give the action a public tool of its own, which calls the apply tool.".into(),
        )];
    }
    let mut findings = Vec::new();
    let text = |item: &Data, key: &str| match item.get_str(key) {
        Some(Data::Str(text)) => Some(text.clone()),
        _ => None,
    };
    let parameters = parameters_of(ruleset, tools, name);
    let names: Vec<String> = parameters.iter().filter_map(|item| text(item, "name")).collect();
    let mut sorted: Vec<&str> = names.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let wanted = [("resolve", "participant"), ("resolve", "entity"), ("type", "object")];
    let declared_as = |parameter: &str, key: &str, value: &str| {
        parameters.iter().any(|item| {
            text(item, "name").as_deref() == Some(parameter)
                && text(item, key).as_deref() == Some(value)
                && !matches!(item.get_str("required"), Some(Data::Bool(false)))
        })
    };
    if sorted != ACTION_PARAMETERS
        || !ACTION_PARAMETERS.iter().zip(wanted).all(|(name, (key, value))| declared_as(name, key, value))
    {
        findings.push(report(
            format!(
                "The tool '{name}' takes {}. It is given the character and the player's answers, and nothing else.",
                if names.is_empty() { "no inputs".into() } else { names.join(", ") }
            ),
            "Give it exactly these parameters, all required: character (resolve: participant), character_state (resolve: entity) and picks (type: object).".into(),
        ));
    }
    let body = tools
        .iter()
        .find(|(key, _)| matches!(key, Data::Str(key) if key == name))
        .and_then(|(_, tool)| tool.get_str("effects"));
    if !body.is_some_and(|effects| calls_with(effects, &flow.apply, &APPLY_INPUTS)) {
        findings.push(report(
            format!("The tool '{name}' never calls '{}' with the checked answers, so they would change nothing.", flow.apply),
            format!(
                "Call it from the action's effects: call: {}, params: {{character: '{{_character_id}}', character_state: '{{_character_state_id}}', picks: '{{picks}}', chosen: '{{chosen}}'}}.",
                flow.apply
            ),
        ));
    }
    findings
}

/// Whether an effect under `node` calls `tool` and passes it every one of `inputs`.
fn calls_with(node: &sylvia_base::yaml::Data, tool: &str, inputs: &[&str]) -> bool {
    use sylvia_base::yaml::Data;
    match node {
        Data::Dict(pairs) => {
            matches!(node.get_str("call"), Some(Data::Str(name)) if name == tool)
                && inputs
                    .iter()
                    .all(|input| node.get_str("params").and_then(|params| params.get_str(input)).is_some())
                || pairs.iter().any(|(_, value)| calls_with(value, tool, inputs))
        }
        Data::List(items) | Data::Tuple(items) => items.iter().any(|item| calls_with(item, tool, inputs)),
        _ => false,
    }
}

/// A tool's parameters, each written in the tool or named by its id in the
/// `parameter_declarations` of the Ruleset.
fn parameters_of(
    ruleset: &sylvia_base::yaml::Data,
    tools: &[(sylvia_base::yaml::Data, sylvia_base::yaml::Data)],
    name: &str,
) -> Vec<sylvia_base::yaml::Data> {
    use sylvia_base::yaml::Data;
    let declared = |id: &str| match ruleset.get_str("parameter_declarations") {
        Some(Data::Dict(pairs)) => pairs
            .iter()
            .find(|(key, _)| matches!(key, Data::Str(key) if key == id))
            .map(|(_, declaration)| declaration.clone()),
        _ => None,
    };
    let tool = tools.iter().find(|(key, _)| matches!(key, Data::Str(key) if key == name));
    match tool.and_then(|(_, tool)| tool.get_str("parameters")) {
        Some(Data::List(items)) => items
            .iter()
            .filter_map(|item| match item {
                Data::Str(id) => declared(id),
                _ => Some(item.clone()),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// The findings for a flow tool missing one of [`APPLY_PARAMETERS`].
fn tool_parameters(
    ruleset: &sylvia_base::yaml::Data,
    tools: &[(sylvia_base::yaml::Data, sylvia_base::yaml::Data)],
    name: &str,
    path: &str,
) -> Vec<Finding> {
    use sylvia_base::yaml::Data;
    if !tools.iter().any(|(key, _)| matches!(key, Data::Str(key) if key == name)) {
        return Vec::new();
    }
    let parameters = parameters_of(ruleset, tools, name);
    let has = |expected: &str| {
        parameters
            .iter()
            .any(|item| matches!(item.get_str("name"), Some(Data::Str(name)) if name == expected))
    };
    APPLY_PARAMETERS
        .iter()
        .filter(|expected| !has(expected))
        .map(|expected| {
            Finding::new(
                "character_building_apply_tool",
                path,
                format!("The tool '{name}' has no parameter '{expected}'."),
                "Give it the parameters character (resolve: participant) and character_state (resolve: entity).",
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_plain_field_path_between_braces_is_a_placeholder() {
        use TemplatePart::{Field, Text};
        assert_eq!(
            template_parts("Rank {next_level} costs {t[next_level].price}; has {state.marks}."),
            [
                Text("Rank "),
                Field("next_level"),
                Text(" costs {t[next_level].price}; has "),
                Field("state.marks"),
                Text(".")
            ]
        );
        assert_eq!(template_parts("{a}{b}"), [Field("a"), Field("b")]);
        assert_eq!(template_parts("{ open"), [Text("{ open")]);
        // Admission checks a placeholder's root and leaves literal braces alone.
        let mut section = minimal();
        section["advancement"]["requires"][0]["reason"] = json!("Needs {secret.level} and {not a path}.");
        assert!(codes(&section).iter().any(|(code, path)| *code == "character_building_expression_root"
            && path == "character_building.advancement.requires[0].reason"));
    }

    #[test]
    fn the_check_reports_the_section_and_its_apply_tools() {
        let yaml = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.admission}
character_building:
  participant_kind: wanderer
  advancement:
    level: state.rank
    maximum_level: '3'
    choices:
    - {id: path, label: Path, pick: one, options: {from: definitions.paths, label: option.name}}
    apply: advance
  creation: {choices: [], apply: create}
tools:
  advance:
    parameters:
    - {name: character, resolve: participant}
    effects:
    - condition: picks.path == 'warrior'
      on_true: [{set: {field: _x, value: '1'}}]
      on_false: []
";
        let findings = |text: &str| {
            let data = sylvia_base::yaml::safe_load(text).unwrap().to_data().unwrap().unwrap();
            check(&data)
                .iter()
                .map(|finding| format!("{}: {} {}", finding.path, finding.message, finding.guidance))
                .collect::<Vec<_>>()
                .join("\n")
        };
        let joined = findings(yaml);
        assert!(joined.contains("character_building.creation.apply: No tool 'create'"), "{joined}");
        let joined = findings(&yaml.replace("apply: create", "apply: advance"));
        assert!(joined.contains("has no parameter 'character_state'"), "{joined}");
        let with_facts = findings(
            &yaml
                .replace("apply: create", "apply: advance")
                .replace("    apply: advance\n", "    facts: advance\n    apply: advance\n"),
        );
        assert!(
            with_facts.contains("character_building.advancement.facts: The tool 'advance' has no parameter"),
            "{with_facts}"
        );
        assert!(
            joined.contains("tools.advance.effects[0].condition") && joined.contains("'warrior'"),
            "{joined}"
        );
    }

    /// `advancement.action` takes the character and the picks and nothing else, and reaches the apply
    /// tool with the checked answers.
    #[test]
    fn the_level_action_is_held_to_its_shape() {
        let yaml = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.admission}
character_building:
  participant_kind: wanderer
  advancement:
    level: state.rank
    maximum_level: '3'
    choices:
    - {id: path, label: Path, pick: one, options: {from: definitions.paths, label: option.name}}
    apply: advance
    action: take_rank
tools:
  advance:
    parameters: [{name: character, resolve: participant}, {name: character_state, resolve: entity}]
    effects: []
  take_rank:
    parameters:
    - {name: character, resolve: participant}
    - {name: character_state, resolve: entity}
    - {name: picks, type: object}
    effects:
    - condition: confirm
      on_true: []
      on_false:
      - call: advance
        params: {character: '{_character_id}', character_state: '{_character_state_id}', picks: '{picks}', chosen: '{chosen}'}
";
        let findings = |text: &str| {
            let data = sylvia_base::yaml::safe_load(text).unwrap().to_data().unwrap().unwrap();
            check(&data).into_iter().map(|found| (found.code, found.path, found.message)).collect::<Vec<_>>()
        };
        assert_eq!(findings(yaml), []);
        let with = |from: &str, to: &str| {
            let changed = yaml.replace(from, to);
            assert_ne!(changed, yaml, "{from}");
            findings(&changed)
        };
        for (from, to, said) in [
            ("action: take_rank", "action: take_rnk", "No tool 'take_rnk' is declared."),
            ("action: take_rank", "action: advance", "is also this flow's apply or facts tool"),
            (
                "{name: picks, type: object}",
                "{name: picks, type: string}",
                "takes character, character_state, picks",
            ),
            (
                "{name: picks, type: object}",
                "{name: build, type: object}",
                "takes character, character_state, build",
            ),
            (
                "{name: picks, type: object}",
                "{name: picks, type: object}\n    - {name: note, type: string}",
                "takes character, character_state, picks, note",
            ),
            (", chosen: '{chosen}'", "", "never calls 'advance' with the checked answers"),
            ("call: advance", "call: survey", "never calls 'advance' with the checked answers"),
        ] {
            let found = with(from, to);
            assert!(
                found.iter().any(|(code, path, message)| *code == "character_building_action"
                    && path == "character_building.advancement.action"
                    && message.contains(said)),
                "{to}: {found:?}"
            );
        }
    }

    /// `between_levels` is a flow with an action of its own, held to the same shape as the level's.
    #[test]
    fn a_choice_asked_when_missing_is_a_flow_with_an_action_of_its_own() {
        let mut section = minimal();
        section["between_levels"] = json!({
            "facts": "apply_creation",
            "choices": [{"id": "gift", "label": "Gift", "pick": "many", "count": {"min": "0", "max": "1"},
                         "options": {"from": "facts.gifts", "label": "option.name"}}],
            "apply": "apply_creation", "action": "apply_level"
        });
        let building = parse(&section, &tools()).unwrap();
        assert_eq!(building.flows().map(|(name, _)| name).last(), Some("between_levels"));
        assert_eq!(building.between_levels.as_ref().unwrap().action.as_deref(), Some("apply_level"));
        let gift = building.all_choices().pop().unwrap();
        assert_eq!((gift.0, gift.1.id.as_str()), ("between_levels", "gift"));
        for (key, value, code) in [
            ("action", "nothing", "character_building_action"),
            ("apply", "nothing", "character_building_apply_tool"),
            ("awarded_by", "apply_level", "character_building_unknown_key"),
        ] {
            let mut wrong = section.clone();
            wrong["between_levels"][key] = json!(value);
            let found = parse(&wrong, &tools()).unwrap_err();
            assert!(
                found.iter().any(|found| found.code == code
                    && found.path == format!("character_building.between_levels.{key}")),
                "{key}: {found:?}"
            );
        }
        section["between_levels"]["choices"][0]["default"] = json!("'ring'");
        let found = parse(&section, &tools()).unwrap_err();
        assert_eq!(found[0].path, "character_building.between_levels.choices[0].default");
    }

    /// What only the player's card reads: where a choice starts, an option's edge, and the tools whose
    /// result the card follows.
    #[test]
    fn the_card_keys_are_read() {
        let section = |default: &str, aside: &str, award: &str| {
            let mut section = minimal();
            section["advancement"]["choices"][1]["default"] = json!(default);
            section["advancement"]["choices"][1]["options"]["aside"] = json!(aside);
            section["advancement"]["awarded_by"] = json!([award]);
            section
        };
        let building = parse(&section("facts", "text(option.id)", "apply_creation"), &tools()).unwrap();
        let advancement = building.advancement.unwrap();
        assert_eq!(advancement.awarded_by, ["apply_creation"]);
        assert_eq!(advancement.flow.choices[1].default.as_deref(), Some("facts"));
        let at = |key: &str| format!("character_building.advancement.{key}");
        assert_eq!(
            codes(&section("pick.path ==", "text(option.id)", "apply_creation")),
            [("character_building_expression_invalid", at("choices[1].default"))]
        );
        assert_eq!(
            codes(&section("facts", "text(sheet.id)", "apply_creation")),
            [("character_building_expression_root", at("choices[1].options.aside"))]
        );
        let mut recommending = section("facts", "text(option.id)", "apply_creation");
        recommending["advancement"]["choices"][1]["recommended"] = json!("definitions.advised");
        let advised = parse(&recommending, &tools()).unwrap().advancement.unwrap();
        assert_eq!(advised.flow.choices[1].recommended.as_deref(), Some("definitions.advised"));
        recommending["advancement"]["choices"][1]["last_resort"] = json!("definitions.poor");
        let last = parse(&recommending, &tools()).unwrap().advancement.unwrap();
        assert_eq!(last.flow.choices[1].last_resort.as_deref(), Some("definitions.poor"));
        let mut bought = minimal();
        bought["advancement"]["choices"] = json!([{
            "id": "drills", "label": "Drills", "pick": "allocate", "points": "4",
            "recommended": "definitions.advised",
            "options": {"from": "definitions.drills", "label": "option.id", "cost": "amount * 2"},
        }]);
        assert_eq!(codes(&bought), [("character_building_field", at("choices[0].recommended"))]);
        assert_eq!(
            codes(&section("facts", "text(option.id)", "award_ranks")),
            [("character_building_award_tool", at("awarded_by[0]"))]
        );
    }

    #[test]
    fn a_flow_reads_facts_from_a_declared_tool_and_labels_from_data() {
        let mut section = minimal();
        section["advancement"]["facts"] = json!("apply_creation");
        section["advancement"]["choices"][1]["label_from"] = json!("facts.spell_label");
        let building = parse(&section, &tools()).unwrap();
        let flow = &building.advancement.unwrap().flow;
        assert_eq!(flow.facts.as_deref(), Some("apply_creation"));
        assert_eq!(flow.choices[1].label_from.as_deref(), Some("facts.spell_label"));
        section["advancement"]["facts"] = json!("gather");
        section["advancement"]["choices"][1]["label_from"] = json!("sheet.label");
        let found = codes(&section);
        assert!(
            found.contains(&("character_building_apply_tool", "character_building.advancement.facts".into()))
        );
        assert!(found.contains(&(
            "character_building_expression_root",
            "character_building.advancement.choices[1].label_from".into()
        )));
    }

    fn tools() -> Vec<String> {
        vec!["apply_level".into(), "apply_creation".into()]
    }

    fn minimal() -> Json {
        json!({
            "participant_kind": "player",
            "advancement": {
                "level": "character.level",
                "maximum_level": "5",
                "requires": [{"condition": "state.earned >= next_level", "reason": "Earn the level first."}],
                "choices": [
                    {"id": "path", "label": "Path", "pick": "one",
                     "options": {"from": "definitions.paths", "label": "option.name",
                                 "requires": [{"condition": "option.min_level <= next_level", "reason": "From level {option.min_level}."}]},
                     "then": [{"id": "boost", "label": "Boost", "pick": "allocate", "points": "chosen.path.points",
                               "options": {"from": "definitions.stats", "label": "option.name", "max": "2"}}]},
                    {"id": "spells", "label": "Spells", "pick": "many", "count": {"min": "0", "max": "2"},
                     "options": {"from": "definitions.spells", "label": "option.name"}}
                ],
                "apply": "apply_level"
            },
            "derive": [{"set": {"field": "max_hp", "value": "character.level * 4"}}]
        })
    }

    #[test]
    fn a_complete_declaration_parses() {
        let building = parse(&minimal(), &tools()).unwrap();
        let advancement = building.advancement.as_ref().unwrap();
        assert_eq!(advancement.flow.choices.len(), 2);
        assert_eq!(advancement.flow.choices[0].then[0].pick, Pick::Allocate);
        assert_eq!(advancement.flow.choices[1].count, Some(Count { min: "0".into(), max: "2".into() }));
        assert_eq!(building.all_choices().len(), 3);
        assert_eq!(building.derive.len(), 1);
    }

    fn codes(section: &Json) -> Vec<(&'static str, String)> {
        parse(section, &tools()).unwrap_err().into_iter().map(|f| (f.code, f.path)).collect()
    }

    /// The update's tool stands alone: a Ruleset with no choices to offer may still move what an
    /// earlier version saved.
    #[test]
    fn the_tool_an_update_runs_is_declared_beside_the_flows_or_alone() {
        let alone = json!({"participant_kind": "player", "after_update": "apply_level"});
        assert_eq!(parse(&alone, &tools()).unwrap().after_update.as_deref(), Some("apply_level"));
        let mut section = minimal();
        section["after_update"] = json!("mend");
        assert_eq!(
            codes(&section),
            [("character_building_apply_tool", "character_building.after_update".to_owned())]
        );
        section["after_update"] = json!(["apply_level"]);
        assert_eq!(
            codes(&section),
            [("character_building_field", "character_building.after_update".to_owned())]
        );
        let yaml = "
character_building: {participant_kind: player, after_update: mend}
tools:
  mend: {parameters: [{name: character, resolve: participant}], effects: []}
";
        let data = sylvia_base::yaml::safe_load(yaml).unwrap().to_data().unwrap().unwrap();
        let findings = check(&data);
        assert_eq!(findings.len(), 1, "{findings:?}");
        assert_eq!(findings[0].path, "character_building.after_update");
        assert!(findings[0].message.contains("character_state"), "{}", findings[0].message);
    }

    #[test]
    fn an_award_sets_a_field_the_requirements_read() {
        let award = |field: &str, condition: &str| {
            let mut section = minimal();
            section["advancement"]["earned"] = json!([{"set": {"field": field, "value": "next_level"}}]);
            section["advancement"]["requires"][0]["condition"] = json!(condition);
            section
        };
        let building = parse(&award("earned", "state.earned >= next_level"), &tools()).unwrap();
        assert_eq!(building.advancement.unwrap().earned.len(), 1);
        for (field, condition) in [
            ("awards.level", "max(state.awards.level, 1) >= next_level"),
            ("awards", "state.awards.level >= next_level"),
            ("awards.level", "lookup(state.awards, 'level') >= next_level"),
            ("earned", "definitions.table[state.earned] != null"),
        ] {
            assert!(parse(&award(field, condition), &tools()).is_ok(), "{field} read by {condition}");
        }
        for (field, condition) in [
            ("marks", "state.earned >= next_level"),
            ("earned", "state.earned_twice >= next_level"),
            ("earned", "campaign.earned >= next_level"),
        ] {
            let findings = parse(&award(field, condition), &tools()).unwrap_err();
            assert_eq!(findings.len(), 1, "{findings:?}");
            assert_eq!(findings[0].code, "award_unread");
            assert_eq!(findings[0].path, "character_building.advancement.earned[0].set.field");
            assert_eq!(
                findings[0].message,
                format!("Earning a level sets '{field}', but no condition in advancement.requires reads it, so the award could never open a level.")
            );
            assert_eq!(
                findings[0].guidance,
                format!("Read state.{field} in a condition of advancement.requires, or set the field that condition reads.")
            );
        }
    }

    #[test]
    fn a_choice_repeats_over_a_list_and_reads_each_row_as_item() {
        let mut section = minimal();
        section["advancement"]["choices"][1] = json!({
            "id": "gift", "label": "Gift", "label_from": "item.label", "pick": "many",
            "each": {"from": "definitions.ranks[next_level].gifts", "id": "item.id"},
            "count": {"min": "item.choose", "max": "item.choose"},
            "options": {"from": "item.options", "label": "option.name"}
        });
        let building = parse(&section, &tools()).unwrap();
        let gift = &building.advancement.unwrap().flow.choices[1];
        let each = gift.each.as_ref().unwrap();
        assert_eq!(
            (each.from.as_str(), each.id.as_str()),
            ("definitions.ranks[next_level].gifts", "item.id")
        );
        // A repeated choice leads to no further choices: those are repeated choices of their own.
        let mut nested = section.clone();
        nested["advancement"]["choices"][1]["then"] =
            json!([{"id": "more", "label": "More", "pick": "one", "options": {"from": "item.options"}}]);
        assert!(codes(&nested).contains(&(
            "character_building_field",
            "character_building.advancement.choices[1].each".into()
        )));
        // A row is told apart by its table's columns, never by naming it.
        let mut named = section.clone();
        named["advancement"]["choices"][1]["when"] = json!("item.id == 'tongue'");
        assert!(codes(&named).iter().any(|(code, _)| *code == "character_building_literal_id"));
        // Both parts are required.
        let mut partial = section;
        partial["advancement"]["choices"][1]["each"] = json!({"from": "definitions.gifts"});
        assert!(codes(&partial).contains(&(
            "character_building_field",
            "character_building.advancement.choices[1].each.id".into()
        )));
    }

    #[test]
    fn only_a_choice_of_several_can_have_options_that_need_others() {
        let mut section = minimal();
        section["advancement"]["choices"][1] = json!({
            "id": "gift", "label": "Gift", "pick": "many", "count": {"min": "1", "max": "2"},
            "options": {"from": "definitions.gifts", "label": "option.name", "needs": "option.builds_on"}
        });
        let building = parse(&section, &tools()).unwrap();
        let gift = &building.advancement.unwrap().flow.choices[1];
        assert_eq!(gift.options.as_ref().unwrap().needs.as_deref(), Some("option.builds_on"));
        let gift = &mut section["advancement"]["choices"][1];
        gift["pick"] = json!("one");
        gift.as_object_mut().unwrap().remove("count");
        assert_eq!(
            codes(&section),
            [(
                "character_building_field",
                "character_building.advancement.choices[1].options.needs".to_owned()
            )]
        );
    }

    #[test]
    fn an_unknown_key_names_the_nearest_part() {
        let mut section = minimal();
        section["advancement"]["choices"][0]["optoins"] = json!({});
        let findings = parse(&section, &tools()).unwrap_err();
        let unknown = findings.iter().find(|f| f.code == "character_building_unknown_key").unwrap();
        assert_eq!(unknown.path, "character_building.advancement.choices[0].optoins");
        assert!(unknown.guidance.contains("Did you mean 'options'?"), "{}", unknown.guidance);
    }

    #[test]
    fn a_branch_on_an_option_id_is_refused_wherever_it_is_written() {
        for (pointer, expression) in [
            ("/advancement/choices/0/then/0/when", "pick.path == 'warrior'"),
            ("/advancement/choices/0/options/requires/0/condition", "option.id != 'warrior'"),
            ("/advancement/choices/1/count/max", "1 + len(occurrences(pick.spells, 'fireball'))"),
            ("/advancement/choices/1/count/min", "max(0, 1 - ('warrior' in pick.path))"),
            ("/advancement/choices/1/options/from", "definitions.spells[chosen.path.id == 'mage']"),
            ("/advancement/requires/0/condition", "option.id not in 'x'"),
        ] {
            let mut section = minimal();
            let (parent, key) = pointer.rsplit_once('/').unwrap();
            section
                .pointer_mut(parent)
                .unwrap()
                .as_object_mut()
                .unwrap()
                .insert(key.into(), json!(expression));
            let found = codes(&section);
            assert!(
                found.iter().any(|(code, _)| *code == "character_building_literal_id"),
                "{pointer}: {found:?}"
            );
        }
        let mut section = minimal();
        section["advancement"]["choices"][0]["then"][0]["when"] = json!("pick.path == 'warrior'");
        assert!(codes(&section).iter().any(|(code, path)| *code == "character_building_literal_id"
            && path == "character_building.advancement.choices[0].then[0].when"));
        // A column compared to a literal is data, not a branch on an option.
        let mut section = minimal();
        section["advancement"]["choices"][0]["then"][0]["when"] = json!("chosen.path.kind == 'martial'");
        assert!(parse(&section, &tools()).is_ok());
    }

    #[test]
    fn kind_specific_fields_are_checked() {
        let mut section = minimal();
        section["advancement"]["choices"][1]["points"] = json!("3");
        section["advancement"]["choices"][0]["then"][0].as_object_mut().unwrap().remove("points");
        let found = codes(&section);
        assert!(
            found.contains(&(
                "character_building_field",
                "character_building.advancement.choices[1].points".into()
            )),
            "{found:?}"
        );
        assert!(
            found.contains(&(
                "character_building_field",
                "character_building.advancement.choices[0].then[0].points".into()
            )),
            "{found:?}"
        );
    }

    #[test]
    fn ids_are_unique_through_a_flow_and_the_apply_tool_exists() {
        let mut section = minimal();
        section["advancement"]["choices"][1]["id"] = json!("boost");
        section["advancement"]["apply"] = json!("missing_tool");
        let found = codes(&section);
        assert!(
            found.contains(&(
                "character_building_choice_id",
                "character_building.advancement.choices[1].id".into()
            )),
            "{found:?}"
        );
        assert!(
            found.contains(&("character_building_apply_tool", "character_building.advancement.apply".into())),
            "{found:?}"
        );
    }

    #[test]
    fn a_text_choice_is_copied_and_never_read() {
        let mut section = minimal();
        section["creation"] = json!({"apply": "apply_creation", "choices": [
            {"id": "name", "label": "Name", "pick": "text", "into": "name", "max_length": 60}]});
        assert!(parse(&section, &tools()).is_ok());
        section["creation"]["choices"][0]["max_length"] = json!(500);
        assert!(codes(&section).iter().any(|(code, _)| *code == "character_building_field"));
        section["creation"]["choices"][0]["max_length"] = json!(60);
        section["creation"]["choices"][0]["options"] = json!({"from": "[]", "label": "option.name"});
        assert!(codes(&section)
            .iter()
            .any(|(code, path)| *code == "character_building_field" && path.ends_with("choices[0].options")));
    }

    #[test]
    fn expressions_read_only_their_roots() {
        let mut section = minimal();
        section["derive"][0]["set"]["value"] = json!("campaign_state.level * 4");
        assert!(codes(&section).iter().any(|(code, _)| *code == "character_building_expression_root"));
    }

    #[test]
    fn the_apply_tool_may_not_branch_on_a_choice_in_it_or_anything_it_runs() {
        let yaml = r"
sylvia_gm_runtime: {format: 1, state_namespace: practice.calls}
character_building:
  participant_kind: wanderer
  creation: {choices: [], apply: create}
parameter_declarations:
  param_sheet: {name: character, resolve: participant}
  param_state: {name: character_state, resolve: entity}
tools:
  create:
    parameters:
    - param_sheet
    - param_state
    pre_conditions:
    - {condition: picks.path != 'rogue', error: Not a rogue.}
    effects:
    - require: {condition: 'picks.path in definitions.paths', error: Unknown.}
    - require: {condition: picks.path != 'bard', error: Not a bard.}
    - set: {field: _y, value: 'definitions.paths[picks.path].points'}
    - call: grant
    - defer: {tool: later}
    - trigger: on_rest
    - trigger: {name: on_dusk}
    - register_initiative_trigger: {id: watch, procedure_name: tick}
  later:
    parameters: []
    effects:
    - require: {condition: picks.path != 'cleric', error: Not a cleric.}
  grant:
    parameters: []
    effects:
    - call: finish
      params: {flag: picks.path == 'monk'}
    - call: grant
  finish:
    parameters: []
    effects:
    - condition: chosen.path.id == 'druid'
      on_true: []
      on_false: []
  unrelated:
    parameters: []
    effects:
    - condition: picks.path == 'ignored'
      on_true: []
      on_false: []
procedures:
  rest_first:
    trigger: on_rest
    effects:
    - condition: picks.path == 'ranger'
      on_true: []
      on_false: []
  rest_second:
    trigger: on_rest
    effects:
    - set: {field: _z, value: 'picks.path == ''wizard'''}
  dusk:
    trigger: on_dusk
    effects:
    - require: {condition: 'chosen.path.id != ''sorcerer''', error: No.}
  tick:
    trigger: on_dawn
    effects:
    - require: {condition: picks.path != 'paladin', error: No.}
  dawn_only:
    trigger: on_dawn
    effects:
    - require: {condition: picks.path != 'ignored', error: No.}
";
        let data = sylvia_base::yaml::safe_load(yaml).unwrap().to_data().unwrap().unwrap();
        let mut found: Vec<String> = check(&data).into_iter().map(|finding| finding.path).collect();
        found.sort();
        assert_eq!(
            found,
            [
                "procedures.dusk.effects[0].require.condition",
                "procedures.rest_first.effects[0].condition",
                "procedures.rest_second.effects[0].set.value",
                "procedures.tick.effects[0].require.condition",
                "tools.create.effects[1].require.condition",
                "tools.create.pre_conditions[0].condition",
                "tools.finish.effects[0].condition",
                "tools.grant.effects[0].params.flag",
                "tools.later.effects[0].require.condition",
            ]
        );
    }
}
