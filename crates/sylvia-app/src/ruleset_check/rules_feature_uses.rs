//! The rules about using a feature: the tool that uses them, what each use is limited to and how
//! long it lasts, and the steps that end one or give a use back.
//!
//! What a use needs, costs and does is written into that tool before the rules run
//! (`sylvia_engine::ruleset::feature_uses`), so the rules about tools check those. These hold what
//! only the engine reads: a use no one can reach, a limit that never comes back, a time the clock
//! can't tell.

use super::finding::finding;
use super::rules_controls::for_a_character;
use super::rules_features::{meant, text, Check, DEFINITIONS};
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::BTreeSet;
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::ruleset::character_features::{
    saved_fields, Clock, Count, Feature, Lasts, Use, Uses, FEATURES_IN_EFFECT, KEPT, LEVEL, SECTION, WHILE,
};
use sylvia_engine::ruleset::state_kinds::{Root, COMBAT_KIND, STATE_KIND};

pub(super) const USE_INVALID: &str = "feature_use_invalid";
const FEATURE_STEP: &str = "feature";
const PERIOD_STEP: &str = "period";
/// The root a pick's label reads the listed value by, as a control's choice does.
const PICKED_VALUE: &str = "value";

impl Check<'_> {
    /// The findings about uses. `runtime` is every tool, `raw` the whole runtime.
    pub(super) fn uses(&self, raw: &Data, runtime: &[(String, &Data)]) -> Vec<RulesetDiagnostic> {
        let mut found = Vec::new();
        let used: Vec<&str> = self
            .declared
            .features
            .iter()
            .filter(|(_, feature)| feature.used.is_some())
            .map(|(name, _)| name.as_str())
            .collect();
        match &self.declared.uses {
            Some(uses) => {
                found.extend(self.using_tool(uses, &used, runtime));
                if let Some((_, tool)) = runtime.iter().find(|(name, _)| *name == uses.tool) {
                    found.extend(self.picks(uses, tool));
                }
            }
            None if !used.is_empty() => found.push(self.wrong(
                format!("$.{SECTION}"),
                format!("no tool uses features, so these can't be used: {}", used.join(", ")),
                "Name the tool under uses, with the inputs that say who uses which feature.",
            )),
            None => {}
        }
        if let Some(clock) = &self.declared.clock {
            found.extend(self.clock(clock));
        }
        for (name, feature) in &self.declared.features {
            found.extend(self.feature_use(name, feature));
        }
        found.extend(self.kept_fields());
        let steps = use_steps(raw);
        found.extend(steps.iter().filter_map(|step| self.use_step(step)));
        found.extend(self.never_begun(&steps));
        found.extend(self.never_started(&steps));
        found
    }

    /// A use that `replaces` a control names an ordinary one, on a panel that also has a control for
    /// each feature: the two are shown in one place.
    pub(super) fn replaced(&self, manifest: &PackageManifest) -> Vec<RulesetDiagnostic> {
        let mut found = Vec::new();
        for (name, feature) in &self.declared.features {
            let Some(older) = feature.used.as_ref().and_then(|used| used.replaces.as_deref()) else {
                continue;
            };
            // Of each panel that has it: whether it stands for others itself, whether the panel has a control
            // for each feature, and whether the older one is used for a character, as those are.
            let panels = manifest.ui_surfaces.iter().filter_map(|panel| {
                let each = |key: &str| panel.actions.iter().any(|action| action.contains_key(key));
                let named = panel
                    .actions
                    .iter()
                    .find(|action| action.get("id").and_then(Json::as_str) == Some(older))?;
                Some((
                    named.contains_key("per_feature") || named.contains_key("replaces"),
                    each("per_feature"),
                    for_a_character(named),
                ))
            });
            let panels: Vec<(bool, bool, bool)> = panels.collect();
            let problem = if panels.is_empty() {
                format!("it replaces '{older}', and no panel has a control with that id")
            } else if panels.iter().any(|(newer, ..)| *newer) {
                format!("it replaces '{older}', which isn't an older control: it stands for others itself")
            } else if !panels.iter().any(|(_, for_each, _)| *for_each) {
                format!("it replaces '{older}', and that control's panel has none for each feature to take its place")
            } else if panels.iter().any(|(.., own)| !*own) {
                format!("it replaces '{older}', which isn't used for a character, so both would be shown")
            } else {
                continue;
            };
            found.push(self.wrong(
                format!("$.{SECTION}.features.{name}.use.replaces"),
                problem,
                "Name the control this feature's own takes the place of, on a panel with a per_feature control, or \
                 leave replaces out.",
            ));
        }
        found
    }

    fn wrong(&self, path: String, message: String, guidance: &str) -> RulesetDiagnostic {
        self.finding(USE_INVALID, path, message, guidance)
    }

    /// The tool exists, takes who uses which feature, and lists the features that can be used.
    fn using_tool(&self, uses: &Uses, used: &[&str], runtime: &[(String, &Data)]) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.uses");
        let Some((_, tool)) = runtime.iter().find(|(name, _)| *name == uses.tool) else {
            let tools: Vec<&str> = runtime.iter().map(|(name, _)| name.as_str()).collect();
            return vec![self.wrong(
                format!("{at}.tool"),
                format!("no tool is called '{}'.{}", uses.tool, meant(&uses.tool, &tools)),
                "Name the tool that uses features.",
            )];
        };
        let input = |name: &str| match tool.get_str("parameters") {
            Some(Data::List(inputs)) => inputs.iter().find(|input| text(input.get_str("name")) == Some(name)),
            _ => None,
        };
        let mut found = Vec::new();
        let holds = input(&uses.holder).is_some_and(|input| {
            text(input.get_str("resolve")) == Some("entity")
                && text(input.get_str("kind")) == Some(self.declared.kind.as_str())
        });
        if !holds {
            found.push(self.wrong(
                format!("{at}.holder"),
                format!(
                    "'{}' is no input of '{}' that names an entity of kind '{}'",
                    uses.holder, uses.tool, self.declared.kind
                ),
                "Name the tool's entity input for the one who uses the feature, with its kind.",
            ));
        }
        let Some(feature) = input(&uses.feature) else {
            found.push(self.wrong(
                format!("{at}.feature"),
                format!("'{}' is no input of '{}'", uses.feature, uses.tool),
                "Name the tool's input that says which feature.",
            ));
            return found;
        };
        let listed: BTreeSet<&str> = match feature.get_str("enum_values") {
            Some(Data::List(values)) => values.iter().filter_map(|value| text(Some(value))).collect(),
            _ => BTreeSet::new(),
        };
        let wanted: BTreeSet<&str> = used.iter().copied().collect();
        if listed != wanted {
            let names = |of: Vec<&&str>| of.into_iter().copied().collect::<Vec<_>>().join(", ");
            let missing = names(wanted.difference(&listed).collect());
            let extra = names(listed.difference(&wanted).collect());
            let mut message = format!(
                "the input '{}' of '{}' must be an enum of the features with a use",
                uses.feature, uses.tool
            );
            if !missing.is_empty() {
                message.push_str(&format!("; it leaves out: {missing}"));
            }
            if !extra.is_empty() {
                message.push_str(&format!("; these have none: {extra}"));
            }
            found.push(self.wrong(
                format!("$.tools.{}.parameters", uses.tool),
                message,
                "List exactly the ids of the features that have a use in enum_values.",
            ));
        }
        found
    }

    /// Each pick is an optional input of the tool, with values the holder's campaign can give.
    fn picks(&self, uses: &Uses, tool: &Data) -> Vec<RulesetDiagnostic> {
        let inputs: Vec<(&str, bool)> = match tool.get_str("parameters") {
            Some(Data::List(inputs)) => inputs
                .iter()
                .filter_map(|input| {
                    let optional = matches!(input.get_str("required"), Some(Data::Bool(false)));
                    Some((text(input.get_str("name"))?, optional))
                })
                .collect(),
            _ => Vec::new(),
        };
        let open: Vec<&str> =
            inputs.iter().filter(|(_, optional)| *optional).map(|(name, _)| *name).collect();
        let mut scope = self.holder_scope();
        let kind = |name: &str| if self.known { Root::Kind(name.to_owned()) } else { Root::Unchecked };
        scope.extend([(STATE_KIND, kind(STATE_KIND)), (COMBAT_KIND, kind(COMBAT_KIND))]);
        scope.insert(DEFINITIONS, Root::Unchecked);
        let mut found = Vec::new();
        // An input a feature fills is one the others leave out.
        let unfillable = |name: &str, input: &str, at: &str| {
            (!open.contains(&input)).then(|| {
                self.wrong(
                    at.to_owned(),
                    format!(
                        "{name}: '{input}' is no input of '{}' that may be left out.{}",
                        uses.tool,
                        meant(input, &open)
                    ),
                    "Name an input of the tool, and give that input required: false: only the features that \
                     need it fill it.",
                )
            })
        };
        for (name, feature) in &self.declared.features {
            if let Some(used) = &feature.used {
                for input in used.chosen.keys() {
                    let at = format!("$.{SECTION}.features.{name}.use.chosen.{input}");
                    found.extend(unfillable(name, input, &at));
                    if used.picks.contains_key(input) {
                        found.push(self.wrong(
                            at,
                            format!("{name}: '{input}' is both picked and chosen on the panel"),
                            "Keep one: picks when the button asks for it, chosen when the panel gives it.",
                        ));
                    }
                }
            }
            for (input, pick) in feature.used.iter().flat_map(|used| &used.picks) {
                let at = format!("$.{SECTION}.features.{name}.use.picks.{input}");
                found.extend(unfillable(name, input, &at));
                let label = pick.label.as_deref().map(|label| ("label", label));
                let texts: Vec<(&str, &str)> = match (&pick.from, &pick.range, &pick.text) {
                    (Some(from), None, None) => [("from", from.as_str())].into_iter().chain(label).collect(),
                    (None, Some(range), None) => {
                        let limits = [("range.min", range.min.as_str()), ("range.max", range.max.as_str())];
                        limits.into_iter().chain(label).collect()
                    }
                    (None, None, Some(text)) if pick.label.is_none() => vec![("text.max", &text.max)],
                    _ => {
                        found.push(self.wrong(
                            at,
                            format!(
                                "{name}: the pick '{input}' needs one of from, range and text, and no label with \
                                 text"
                            ),
                            "Give from (the list of values, with label for each), range (a number between min and \
                             max) or text (the player's own words, at most max characters).",
                        ));
                        continue;
                    }
                };
                let mut scope = scope.clone();
                if let Some(other) = &pick.per {
                    let first = feature.used.as_ref().and_then(|used| used.picks.get(other));
                    if !first.is_some_and(|first| first.per.is_none() && first.from.is_some()) {
                        found.push(self.wrong(
                            format!("{at}.per"),
                            format!("{name}: '{other}' is no pick of this use from a list of its own"),
                            "Name another pick of the same use that has from and no per.",
                        ));
                    }
                    scope.insert(other, Root::Unchecked);
                }
                for (key, expression) in texts {
                    let mut scope = scope.clone();
                    if key == "label" {
                        scope.insert(PICKED_VALUE, Root::Unchecked);
                    }
                    let at = format!("{at}.{key}");
                    found.extend(self.expression(USE_INVALID, name, expression, &at, &scope));
                }
            }
        }
        found
    }

    fn clock(&self, clock: &Clock) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.clock");
        let mut found = Vec::new();
        let kind = |name: &str| if self.known { Root::Kind(name.to_owned()) } else { Root::Unchecked };
        let scope = [(STATE_KIND, kind(STATE_KIND)), (COMBAT_KIND, kind(COMBAT_KIND))].into();
        for (key, read) in [("now", &clock.now), ("turn_of", &clock.turn_of)] {
            if let Some(read) = read {
                found.extend(self.expression(USE_INVALID, "the clock", read, &format!("{at}.{key}"), &scope));
            }
        }
        if let (Some(field), Some(kind)) =
            (&clock.turns, self.declarations.kinds.get(self.declared.kind.as_str()))
        {
            if !kind.properties.contains_key(field.as_str()) {
                found.push(self.wrong(
                    format!("{at}.turns"),
                    format!("kind '{}' declares no field '{field}' that counts turns", self.declared.kind),
                    "Name the field that counts the turns its holder has started.",
                ));
            }
        }
        found
    }

    fn feature_use(&self, name: &str, feature: &Feature) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.features.{name}");
        let mut found = Vec::new();
        for during in feature.held_by.iter().filter_map(|by| by.during.as_deref()) {
            let lasting: Vec<&str> = self
                .declared
                .features
                .iter()
                .filter(|(_, feature)| feature.lasts().is_some())
                .map(|(name, _)| name.as_str())
                .collect();
            if !lasting.contains(&during) {
                found.push(self.wrong(
                    format!("{at}.held_by"),
                    format!(
                        "{name}: '{during}' is never in effect, so a feature held {WHILE} it is would never speak.{} \
                         These last: {}",
                        meant(during, &lasting),
                        if lasting.is_empty() { "none".to_owned() } else { lasting.join(", ") }
                    ),
                    "Name a feature that lasts, or say how long that one does.",
                ));
            }
        }
        let own = if feature.used.is_some() { format!("{at}.use") } else { at.clone() };
        found.extend(self.lasts(name, feature, &own));
        let Some(used) = &feature.used else {
            if feature.answers.is_empty() && feature.lasts().is_none() {
                found.push(self.wrong(
                    at,
                    format!("{name}: it answers no moment and has no use, so it does nothing"),
                    "Say what it does: answers for a moment, or a use.",
                ));
            }
            return found;
        };
        let at = format!("{at}.use");
        if used.steps.is_empty() && used.lasts.is_none() {
            found.push(self.wrong(
                at.clone(),
                format!("{name}: using it takes no steps and lasts no time, so it does nothing"),
                "Give it steps, or say how long it lasts.",
            ));
        }
        found.extend(self.limit(name, used, &at));
        found.extend(self.keeps(name, used, &at));
        found
    }

    /// What a use remembers is something it was given, for a time, in a field that can hold it.
    fn keeps(&self, name: &str, used: &Use, at: &str) -> Vec<RulesetDiagnostic> {
        let at = format!("{at}.keeps");
        let given: Vec<&str> = used.picks.keys().chain(used.chosen.keys()).map(String::as_str).collect();
        let mut found: Vec<RulesetDiagnostic> = used
            .keeps
            .iter()
            .filter(|input| !given.contains(&input.as_str()))
            .map(|input| {
                self.wrong(
                    at.clone(),
                    format!(
                        "{name}: '{input}' is nothing this use picks or is given.{} It has: {}",
                        meant(input, &given),
                        if given.is_empty() { "none".to_owned() } else { given.join(", ") }
                    ),
                    "Name one of its picks or chosen.",
                )
            })
            .collect();
        if used.keeps.is_empty() {
            return found;
        }
        if used.lasts.is_none() {
            found.push(self.wrong(
                at.clone(),
                format!("{name}: it lasts no time, so nothing is left to remember its picks"),
                "Say how long it lasts, or leave keeps out: its steps read what was picked by name.",
            ));
        }
        let held = self.declarations.kinds.get(self.declared.kind.as_str());
        let rows = held.and_then(|kind| kind.properties.get(FEATURES_IN_EFFECT)?.items.as_deref());
        if rows.is_some_and(|row| !row.properties.is_empty() && !row.properties.contains_key(KEPT)) {
            found.push(self.wrong(
                at,
                format!(
                    "{name}: the rows of {FEATURES_IN_EFFECT} on kind '{}' declare no '{KEPT}', where the engine \
                     saves what it remembers",
                    self.declared.kind
                ),
                "Declare kept as an object beside feature and from.",
            ));
        }
        found
    }

    fn limit(&self, name: &str, used: &Use, at: &str) -> Vec<RulesetDiagnostic> {
        let Some(limit) = &used.limit else { return Vec::new() };
        let mut found = self.count(name, &limit.times, &format!("{at}.limit.times"));
        if !self.declared.periods.contains_key(&limit.per) {
            let periods: Vec<&str> = self.declared.periods.keys().map(String::as_str).collect();
            found.push(self.wrong(
                format!("{at}.limit.per"),
                format!(
                    "{name}: no period is called '{}'.{} The periods are: {}",
                    limit.per,
                    meant(&limit.per, &periods),
                    if periods.is_empty() { "none".to_owned() } else { periods.join(", ") }
                ),
                "Name one of the section's periods, or declare it.",
            ));
        }
        found
    }

    fn lasts(&self, name: &str, feature: &Feature, at: &str) -> Vec<RulesetDiagnostic> {
        let Some(lasts) = feature.lasts() else { return Vec::new() };
        let clock = self.declared.clock.as_ref();
        let turns = clock.is_some_and(|clock| clock.turns.is_some());
        let whose = turns && clock.is_some_and(|clock| clock.turn_of.is_some());
        let (amount, told, needs) = match lasts {
            Lasts::Minutes(amount) => (
                Some(amount),
                clock.is_some_and(|clock| {
                    clock.now.is_some() && clock.minute.is_some_and(|minute| minute > 0)
                }),
                "now and minute",
            ),
            Lasts::Turns(amount) => (Some(amount), turns, "turns"),
            Lasts::TurnEnds(amount) => (Some(amount), whose, "turns and turn_of"),
            Lasts::ThisTurn(_) => (None, whose, "turns and turn_of"),
        };
        let at = format!("{at}.lasts");
        let mut found = amount.map_or_else(Vec::new, |amount| self.count(name, amount, &at));
        if !told {
            found.push(self.wrong(
                at,
                format!("{name}: the section's clock has no {needs}, so nothing says when this ends"),
                "Declare it under clock.",
            ));
        }
        found
    }

    /// A count above zero, or an expression over the holder.
    fn count(&self, name: &str, count: &Count, at: &str) -> Vec<RulesetDiagnostic> {
        match count {
            Count::Number(number) if *number < 1 => vec![self.wrong(
                at.to_owned(),
                format!("{name}: {number} is no count of uses or time"),
                "Write a whole number above 0, or an expression over the one who uses it.",
            )],
            Count::Number(_) => Vec::new(),
            Count::Expression(expression) => {
                let mut scope = self.holder_scope();
                scope.insert(LEVEL, Root::Unchecked);
                scope.insert(DEFINITIONS, Root::Unchecked);
                self.expression(USE_INVALID, name, expression, at, &scope)
            }
        }
    }

    /// The holders' kind declares the fields the engine keeps uses and effects in.
    fn kept_fields(&self) -> Vec<RulesetDiagnostic> {
        let Some(kind) = self.declarations.kinds.get(self.declared.kind.as_str()) else { return Vec::new() };
        saved_fields(self.declared)
            .filter(|field| !kind.properties.contains_key(*field))
            .map(|field| {
                self.wrong(
                    format!("$.state_kinds.{}", self.declared.kind),
                    format!("kind '{}' declares no '{field}', where the engine saves what was used", self.declared.kind),
                    "Declare feature_uses as an object of integers, and features_in_effect as a list of objects.",
                )
            })
            .collect()
    }

    /// A `feature` or `period` step names something declared. A name with a placeholder is known
    /// only in play.
    fn use_step(&self, step: &UseStep<'_>) -> Option<RulesetDiagnostic> {
        let (key, what, names): (_, _, Vec<&str>) = if step.period {
            ("name", "period", self.declared.periods.keys().map(String::as_str).collect())
        } else {
            ("feature", "feature", self.declared.features.keys().map(String::as_str).collect())
        };
        let name = text(step.body.get_str(key))?;
        (!name.contains('{') && !names.contains(&name)).then(|| {
            self.wrong(
                format!("{}.{key}", step.at),
                format!("no {what} is called '{name}'.{}", meant(name, &names)),
                "Name one that character_features declares.",
            )
        })
    }

    /// Each period a use is limited to that no step begins: the use would never come back.
    fn never_begun(&self, steps: &[UseStep<'_>]) -> Vec<RulesetDiagnostic> {
        let begun: Vec<&str> = steps
            .iter()
            .filter(|step| step.period)
            .filter_map(|step| text(step.body.get_str("name")))
            .collect();
        if begun.iter().any(|name| name.contains('{')) {
            return Vec::new();
        }
        self.declared
            .periods
            .keys()
            .filter(|period| !begun.contains(&period.as_str()))
            .map(|period| {
                self.wrong(
                    format!("$.{SECTION}.periods.{period}"),
                    format!("no step begins the period '{period}', so a use limited to it never comes back"),
                    "Begin it with a period step where the rules reach it, or remove it.",
                )
            })
            .collect()
    }

    /// Each lasting feature with no use that no step starts: it would never be in effect.
    fn never_started(&self, steps: &[UseStep<'_>]) -> Vec<RulesetDiagnostic> {
        let of = |step: &UseStep<'_>, key: &str| text(step.body.get_str(key)).unwrap_or_default().to_owned();
        let started: Vec<String> = steps
            .iter()
            .filter(|step| !step.period)
            .filter(|step| of(step, "action") == "start" || of(step, "action").contains('{'))
            .map(|step| of(step, "feature"))
            .collect();
        if started.iter().any(|name| name.contains('{')) {
            return Vec::new();
        }
        self.declared
            .features
            .iter()
            .filter(|(name, feature)| {
                feature.used.is_none() && feature.lasts().is_some() && !started.contains(name)
            })
            .map(|(name, _)| {
                self.wrong(
                    format!("$.{SECTION}.features.{name}.lasts"),
                    format!("{name}: nobody uses it and no step starts it, so it is never in effect"),
                    "Start it with a feature step where the rules reach it, or give it a use.",
                )
            })
            .collect()
    }
}

/// The `feature` and `period` steps of a runtime that declares no features.
pub(super) fn undeclared_steps(id: &str, raw: &Data) -> Vec<RulesetDiagnostic> {
    use_steps(raw)
        .into_iter()
        .map(|step| {
            finding(
                USE_INVALID,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(step.at),
                format!("the step is about a feature or a period, and the runtime declares no {SECTION}"),
                "Declare it under character_features, or remove the step.",
            )
        })
        .collect()
}

/// Every `feature` and `period` step of the tools and the procedures.
fn use_steps(raw: &Data) -> Vec<UseStep<'_>> {
    let mut steps = Vec::new();
    for (key, own) in [("tools", "effects"), ("procedures", "steps")] {
        let Some(Data::Dict(all)) = raw.get_str(key) else { continue };
        for (name, definition) in all {
            if let (Data::Str(name), Some(own_steps)) = (name, definition.get_str(own)) {
                steps_named(own_steps, &format!("$.{key}.{name}.{own}"), &mut steps);
            }
        }
    }
    steps
}

/// One `feature` or `period` step.
struct UseStep<'a> {
    at: String,
    period: bool,
    body: &'a Data,
}

fn steps_named<'a>(value: &'a Data, at: &str, steps: &mut Vec<UseStep<'a>>) {
    match value {
        Data::Dict(pairs) => {
            for (key, item) in pairs {
                let Data::Str(key) = key else { continue };
                let at = format!("{at}.{key}");
                if matches!(key.as_str(), FEATURE_STEP | PERIOD_STEP) && matches!(item, Data::Dict(_)) {
                    steps.push(UseStep { at, period: key == PERIOD_STEP, body: item });
                } else {
                    steps_named(item, &at, steps);
                }
            }
        }
        Data::List(items) => {
            for (index, item) in items.iter().enumerate() {
                steps_named(item, &format!("{at}[{index}]"), steps);
            }
        }
        _ => {}
    }
}
