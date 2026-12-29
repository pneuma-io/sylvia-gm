//! The rules about what characters have: a runtime's `character_features` and the `moment` steps
//! that raise its moments.
//!
//! A feature that names a moment, a change, a source or an id that doesn't exist would never
//! speak, and nothing in play would say so. These rules find each such name before play, with the
//! names that do exist. They also hold what a feature reads to the state the ruleset declares, a
//! given value it compares to the values the moment gives, and each `moment` step to an input that
//! can hold features, given values it can have. Nothing here names a ruleset, a class or a feature.

use super::feature_types::{self, shown, Known, Names, Shown};
use super::finding::finding;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::PackageManifest;
use sylvia_engine::expr::parse_expression;
use sylvia_engine::expr::parser::{BinaryOp, Literal, Node};
use sylvia_engine::ruleset::character_features::{
    self, entry_path, Answer, CharacterFeatures, Feature, Given, GivenType, HeldRow, Moment, Source, Unread,
    KEPT, LEVEL, MOMENT_STEP, RECORD_ROOT, ROW, SAID, SECTION,
};
use sylvia_engine::ruleset::expression_names::{hyphenated_parts, TABLES};
use sylvia_engine::ruleset::resources::ENTITY_ROOT;
use sylvia_engine::ruleset::schema_validator::suggest;
use sylvia_engine::ruleset::state_draft::FieldType;
use sylvia_engine::ruleset::state_kinds::{Declarations, Root, COMBAT_KIND, STATE_KIND};

const SECTION_INVALID: &str = "character_features_invalid";
const FEATURE_INVALID: &str = "feature_invalid";
const TEXT_MISSING: &str = "feature_text_missing";
const STEP_INVALID: &str = "moment_step_invalid";
const NEVER_RAISED: &str = "moment_never_raised";
pub(super) const DEFINITIONS: &str = "definitions";
/// What an author does about a change's text that reads a name the answer hasn't, or doesn't parse.
const TEXT_OR_FORMULA: &str = "A text that reads no name the answer has is given as that text: \
    quote it ('text') if you mean that, or correct the name.";

/// The names an answer reads besides what its moment gives, which no given value may take.
const OWN_ROOTS: [&str; 8] =
    [RECORD_ROOT, ENTITY_ROOT, LEVEL, KEPT, ROW, DEFINITIONS, STATE_KIND, COMBAT_KIND];

/// The findings about the package's features, their sources and moments, and the steps that raise
/// them.
pub(super) fn features(
    manifest: &PackageManifest,
    raw: &Data,
    declarations: Option<&Declarations>,
    runtime: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let id = manifest.package_id.as_str();
    let steps = raised(raw, runtime);
    let Some(section) = raw.get_str(SECTION) else {
        return steps
            .into_iter()
            .map(|step| {
                finding(
                    STEP_INVALID,
                    id,
                    PACKAGE_RUNTIME_PATH,
                    Some(step.at),
                    format!("the step raises a moment, and the runtime declares no {SECTION}"),
                    "Declare the moment under character_features, or remove the step.",
                )
            })
            .chain(super::rules_feature_uses::undeclared_steps(id, raw))
            .collect();
    };
    let declared = match character_features::read(section) {
        Ok(declared) => declared,
        Err(problem) => {
            return vec![finding(
            SECTION_INVALID,
            id,
            PACKAGE_RUNTIME_PATH,
            Some(format!("$.{SECTION}")),
            format!("{SECTION} can't be read: {problem}"),
            "Declare kind, sources, moments and features as the package_runtime definition describes them.",
        )]
        }
    };
    let undeclared = Declarations::default();
    let check = Check {
        id,
        declared: &declared,
        known: declarations.is_some(),
        declarations: declarations.unwrap_or(&undeclared),
        definitions: raw.get_str(DEFINITIONS),
    };
    let mut found = check.holder_kind();
    found.extend(declared.unread.iter().map(|unread| check.unread(unread)));
    for (name, source) in &declared.sources {
        found.extend(check.source(name, source));
    }
    for (name, moment) in &declared.moments {
        found.extend(check.moment(name, moment));
    }
    for (name, feature) in &declared.features {
        found.extend(check.feature(name, feature));
    }
    for step in &steps {
        found.extend(check.step(step, runtime));
    }
    found.extend(check.never_raised(&steps));
    found.extend(check.uses(raw, runtime));
    found.extend(check.replaced(manifest));
    found
}

/// One `moment` step: where it is, the tool it is in (none for a procedure's), and its body.
struct Step<'a> {
    at: String,
    tool: Option<&'a str>,
    body: &'a Data,
}

/// Every `moment` step of the tools and the procedures.
fn raised<'a>(raw: &'a Data, runtime: &'a [(String, &'a Data)]) -> Vec<Step<'a>> {
    let mut steps = Vec::new();
    for (tool, definition) in runtime {
        if let Some(effects) = definition.get_str("effects") {
            steps_in(effects, &format!("$.tools.{tool}.effects"), Some(tool), &mut steps);
        }
    }
    if let Some(Data::Dict(procedures)) = raw.get_str("procedures") {
        for (name, procedure) in procedures {
            if let (Data::Str(name), Some(own)) = (name, procedure.get_str("steps")) {
                steps_in(own, &format!("$.procedures.{name}.steps"), None, &mut steps);
            }
        }
    }
    steps
}

fn steps_in<'a>(value: &'a Data, at: &str, tool: Option<&'a str>, steps: &mut Vec<Step<'a>>) {
    match value {
        Data::Dict(pairs) => {
            for (key, item) in pairs {
                let Data::Str(key) = key else { continue };
                let at = format!("{at}.{key}");
                if key == MOMENT_STEP {
                    steps.push(Step { at, tool, body: item });
                } else {
                    steps_in(item, &at, tool, steps);
                }
            }
        }
        Data::List(items) => {
            for (index, item) in items.iter().enumerate() {
                steps_in(item, &format!("{at}[{index}]"), tool, steps);
            }
        }
        _ => {}
    }
}

pub(super) struct Check<'a> {
    id: &'a str,
    pub(super) declared: &'a CharacterFeatures,
    /// Whether the runtime declares its state kinds, so what a feature reads can be checked.
    pub(super) known: bool,
    pub(super) declarations: &'a Declarations,
    definitions: Option<&'a Data>,
}

impl Check<'_> {
    pub(super) fn finding(
        &self,
        code: &str,
        path: String,
        message: String,
        guidance: &str,
    ) -> RulesetDiagnostic {
        finding(code, self.id, PACKAGE_RUNTIME_PATH, Some(path), message, guidance)
    }

    /// A feature whose declaration can't be read, which no character would ever have.
    fn unread(&self, Unread { feature, at, problem }: &Unread) -> RulesetDiagnostic {
        let mut path = format!("$.{SECTION}.features.{feature}");
        let mut what = feature.clone();
        if !at.is_empty() {
            path = format!("{path}.{at}");
            what = format!("{feature}: {at} can't be read");
        }
        let guidance = if at.starts_with("held_by") {
            "Write each entry as {<source>: <id>}, with the least level where one is needed, and one entry \
             for each source."
        } else {
            "Declare the feature as the package_runtime definition describes it."
        };
        self.finding(FEATURE_INVALID, path, format!("{what}: {problem}"), guidance)
    }

    /// The kind that holds features is a declared entity kind.
    fn holder_kind(&self) -> Vec<RulesetDiagnostic> {
        let kind = &self.declared.kind;
        let entity = ![STATE_KIND, COMBAT_KIND].contains(&kind.as_str())
            && self.declarations.kinds.contains_key(kind.as_str());
        if entity {
            return Vec::new();
        }
        vec![self.finding(
            SECTION_INVALID,
            format!("$.{SECTION}.kind"),
            format!("features are held by kind '{kind}', which state_kinds doesn't declare as an entity"),
            "Name the state kind of the characters and creatures that hold features.",
        )]
    }

    /// The roots every expression of the section may read, and how the state check reads each.
    pub(super) fn holder_scope(&self) -> BTreeMap<&str, Root> {
        let (record, entity) = match (self.known, self.declarations.kinds.contains_key(&self.declared.kind)) {
            (true, true) => (Root::ParticipantRecord, Root::Kind(self.declared.kind.clone())),
            (true, false) => (Root::ParticipantRecord, Root::Unchecked),
            (false, _) => (Root::Unchecked, Root::Unchecked),
        };
        BTreeMap::from([(RECORD_ROOT, record), (ENTITY_ROOT, entity)])
    }

    /// An expression that parses and reads only `scope`, and only fields that are declared.
    pub(super) fn expression(
        &self,
        code: &str,
        whose: &str,
        text: &str,
        at: &str,
        scope: &BTreeMap<&str, Root>,
    ) -> Vec<RulesetDiagnostic> {
        if let Err(error) = parse_expression(text) {
            return vec![self.finding(
                code,
                at.to_owned(),
                format!("{whose}: {text:?} doesn't parse: {}", error.message),
                "Write an expression. Text of its own is quoted ('text').",
            )];
        }
        let (fields, outside) = self.declarations.reads(text, at, scope);
        let names: Vec<&str> = scope.keys().copied().collect();
        let mut found: Vec<RulesetDiagnostic> = outside
            .into_iter()
            .map(|root| {
                self.finding(
                    code,
                    at.to_owned(),
                    format!(
                        "{whose}: {text:?} reads '{root}', which nothing here gives.{} It can read: {}",
                        meant(&root, &names),
                        names.join(", ")
                    ),
                    "Correct the name. Text of its own is quoted ('text').",
                )
            })
            .collect();
        found.extend(fields.into_iter().map(|field| {
            self.finding(
                field.code,
                field.path,
                field.message,
                "Declare the field in its kind, or correct the name.",
            )
        }));
        found
    }

    fn source(&self, name: &str, source: &Source) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.sources.{name}");
        let whose = format!("source '{name}'");
        let mut found = Vec::new();
        if name == LEVEL {
            found.push(self.finding(
                SECTION_INVALID,
                at.clone(),
                format!("a source can't be called '{LEVEL}': held_by says the least level with that key"),
                "Give the source another name.",
            ));
        }
        let scope = self.holder_scope();
        found.extend(self.expression(SECTION_INVALID, &whose, &source.from, &format!("{at}.from"), &scope));
        let names = known(&scope);
        let row = feature_types::row(&source.from, &names, self.declarations);
        let mut of_row = scope.clone();
        of_row.insert(ROW, Root::Unchecked);
        let own = [("id", Some(&source.id)), (LEVEL, source.level.as_ref())];
        for (key, text) in own {
            if let Some(text) = text {
                found.extend(self.expression(SECTION_INVALID, &whose, text, &format!("{at}.{key}"), &of_row));
            }
        }
        let mut names = names;
        names.extend(row.map(|row| (ROW, Known::Shape(row))));
        let read = [
            ("from", Some(&source.from), feature_types::LISTS, "reads the list of what the holder has"),
            ("id", Some(&source.id), feature_types::TEXTS, "is a row's id, a text"),
            (LEVEL, source.level.as_ref(), feature_types::NUMBERS, "is how far the holder is, a number"),
        ];
        for (key, text, fits, meaning) in read {
            let Some(text) = text else { continue };
            let written = Json::from(text.as_str());
            let of = shown(&written, &names, self.declarations);
            // A row's id is a text, whether or not its declaration is known.
            let id = (key == LEVEL && text.trim() == source.id.trim()).then_some("the row's id, a text");
            if let Some(is) = id.or_else(|| of.iter().find_map(|value| value.unfit(fits))) {
                found.push(self.finding(
                    SECTION_INVALID,
                    format!("{at}.{key}"),
                    format!("{whose}: {key} {meaning}, and {text:?} is {is}"),
                    "Read a value of that type.",
                ));
            }
        }
        if let Some(table) = &source.names {
            if self.ids(table).is_none() {
                found.push(self.finding(
                    SECTION_INVALID,
                    format!("{at}.names"),
                    format!("{whose} takes its ids from definitions '{table}', which isn't a table"),
                    "Name the definitions table whose keys are the ids that exist, or leave names out.",
                ));
            }
        }
        found
    }

    /// The keys of a definitions table.
    fn ids(&self, table: &str) -> Option<Vec<&str>> {
        match self.definitions?.get_str(table)? {
            Data::Dict(rows) => Some(rows.iter().filter_map(|(key, _)| text(Some(key))).collect()),
            _ => None,
        }
    }

    fn moment(&self, name: &str, moment: &Moment) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.moments.{name}");
        let mut found = Vec::new();
        for given in moment.gives.keys().filter(|given| OWN_ROOTS.contains(&given.as_str())) {
            found.push(self.finding(
                SECTION_INVALID,
                format!("{at}.gives.{given}"),
                format!("moment '{name}' gives '{given}', a name every feature reads something else by"),
                "Give the value another name.",
            ));
        }
        if moment.changes.contains_key(SAID) {
            found.push(self.finding(
                SECTION_INVALID,
                format!("{at}.changes.{SAID}"),
                format!(
                    "moment '{name}' has a change called '{SAID}', which is the result's list of who spoke"
                ),
                "Give the change another name.",
            ));
        }
        found
    }

    fn feature(&self, name: &str, feature: &Feature) -> Vec<RulesetDiagnostic> {
        let at = format!("$.{SECTION}.features.{name}");
        let mut found = Vec::new();
        if feature.text.is_none() {
            found.push(self.finding(
                TEXT_MISSING,
                at.clone(),
                format!("{name}: it has no text, so the player reads only its name"),
                "Add text: what it does, in a sentence the player reads.",
            ));
        }
        for (index, by) in feature.held_by.iter().enumerate() {
            let at = entry_path(&format!("{at}.held_by"), index, feature.held_by.len());
            found.extend(by.row.as_ref().and_then(|row| self.held_by(name, row, &at)));
        }
        for (index, answer) in feature.answers.iter().enumerate() {
            let at = entry_path(&format!("{at}.answers"), index, feature.answers.len());
            found.extend(self.answer(name, answer, &at));
        }
        found
    }

    fn held_by(&self, feature: &str, by: &HeldRow, at: &str) -> Option<RulesetDiagnostic> {
        let sources: Vec<&str> = self.declared.sources.keys().map(String::as_str).collect();
        let Some(source) = self.declared.sources.get(&by.source) else {
            return Some(self.finding(
                FEATURE_INVALID,
                at.to_owned(),
                format!(
                    "{feature}: no source is called '{}'.{} The sources are: {}",
                    by.source,
                    meant(&by.source, &sources),
                    sources.join(", ")
                ),
                "Name one of the declared sources.",
            ));
        };
        if by.level.is_some() && source.level.is_none() {
            return Some(self.finding(
                FEATURE_INVALID,
                format!("{at}.{LEVEL}"),
                format!("{feature}: it needs a level of '{}', and that source declares no level", by.source),
                "Declare the source's level, or leave the level out.",
            ));
        }
        let ids = self.ids(source.names.as_deref()?)?;
        (!ids.contains(&by.id.as_str())).then(|| {
            self.finding(
                FEATURE_INVALID,
                format!("{at}.{}", by.source),
                format!("{feature}: no {} is called '{}'.{}", by.source, by.id, meant(&by.id, &ids)),
                "Name an id the source's table holds.",
            )
        })
    }

    fn answer(&self, feature: &str, answer: &Answer, at: &str) -> Vec<RulesetDiagnostic> {
        let Some(moment) = self.declared.moments.get(&answer.at) else {
            let moments: Vec<&str> = self.declared.moments.keys().map(String::as_str).collect();
            return vec![self.finding(
                FEATURE_INVALID,
                format!("{at}.at"),
                format!(
                    "{feature}: no moment is called '{}'.{} The moments are: {}",
                    answer.at,
                    meant(&answer.at, &moments),
                    moments.join(", ")
                ),
                "Name one of the declared moments.",
            )];
        };
        let mut scope = self.holder_scope();
        scope.insert(LEVEL, Root::Unchecked);
        let keeps = |feature: &Feature| feature.used.as_ref().map(|used| used.keeps.clone());
        if let Some(keeps) =
            self.declared.features.get(feature).and_then(keeps).filter(|kept| !kept.is_empty())
        {
            scope.insert(KEPT, Root::Of(keeps));
        }
        scope.insert(DEFINITIONS, Root::Unchecked);
        let kind = |name: &str| if self.known { Root::Kind(name.to_owned()) } else { Root::Unchecked };
        scope.insert(STATE_KIND, kind(STATE_KIND));
        scope.insert(COMBAT_KIND, kind(COMBAT_KIND));
        for given in moment.gives.keys() {
            scope.insert(given, Root::Unchecked);
        }
        let mut found = Vec::new();
        if let Some(when) = &answer.when {
            let at = format!("{at}.when");
            found.extend(self.expression(FEATURE_INVALID, feature, when, &at, &scope));
            found.extend(self.compared(feature, &answer.at, moment, when, &at));
        }
        for (change, value) in &answer.changes {
            let at = format!("{at}.changes.{change}");
            if !moment.changes.contains_key(change) {
                let takes: Vec<String> = moment
                    .changes
                    .iter()
                    .map(|(name, combine)| format!("{name} ({})", combine.name()))
                    .collect();
                let names: Vec<&str> = moment.changes.keys().map(String::as_str).collect();
                found.push(self.finding(
                    FEATURE_INVALID,
                    at,
                    format!(
                        "{feature}: '{}' can't change '{change}'.{} It takes: {}",
                        answer.at,
                        meant(change, &names),
                        takes.join(", ")
                    ),
                    "Change something the moment takes, or declare the change in the moment.",
                ));
                continue;
            }
            found.extend(self.wrong_kind(feature, answer, (change, value), &at, &scope));
            let mut texts = Vec::new();
            expressions(value, &at, &mut texts);
            for (at, text) in texts {
                let mut read = self.expression(FEATURE_INVALID, feature, text, &at, &scope);
                for finding in read.iter_mut().filter(|finding| finding.code == FEATURE_INVALID) {
                    finding.guidance = Some(TEXT_OR_FORMULA.to_owned());
                }
                found.extend(read);
                found.extend(self.subtracts(feature, text, &at, &scope));
                found.extend(self.compared(feature, &answer.at, moment, text, &at));
            }
        }
        found
    }

    /// A change that is never what the moment takes, so the feature would say nothing.
    fn wrong_kind(
        &self,
        feature: &str,
        answer: &Answer,
        (change, value): (&String, &Json),
        at: &str,
        scope: &BTreeMap<&str, Root>,
    ) -> Option<RulesetDiagnostic> {
        let moment = self.declared.moments.get(&answer.at)?;
        let combine = *moment.changes.get(change)?;
        let mut names = known(scope);
        names.insert(LEVEL, Known::Types(vec![FieldType::Integer]));
        for (name, given) in &moment.gives {
            names.insert(name, Known::Types(feature_types::given(given).to_vec()));
        }
        let fits = feature_types::taken(combine);
        let is = shown(value, &names, self.declarations).iter().find_map(|value| value.unfit(fits))?;
        Some(self.finding(
            FEATURE_INVALID,
            at.to_owned(),
            format!(
                "{feature}: '{change}' takes {} at '{}' ({}), and this is {is}",
                feature_types::words(fits[0]),
                answer.at,
                combine.name()
            ),
            "Give what the change takes, or correct how the moment combines it.",
        ))
    }

    /// A change that is a word with hyphens and also a subtraction, because each part of it is a name
    /// the answer has.
    fn subtracts(
        &self,
        feature: &str,
        text: &str,
        at: &str,
        scope: &BTreeMap<&str, Root>,
    ) -> Option<RulesetDiagnostic> {
        let value = |part: &&str| scope.contains_key(part) && !TABLES.contains(part);
        hyphenated_parts(text)?.iter().all(value).then(|| {
            self.finding(
                FEATURE_INVALID,
                at.to_owned(),
                format!("{feature}: {text:?} is a subtraction here, because each of its parts is a value"),
                "Quote it ('text') if you mean the word, or put spaces round the minus sign.",
            )
        })
    }

    /// Each comparison of a given value with a text it can never be: the feature would never
    /// speak.
    fn compared(
        &self,
        feature: &str,
        moment: &str,
        declared: &Moment,
        expression: &str,
        at: &str,
    ) -> Vec<RulesetDiagnostic> {
        let Ok(node) = parse_expression(expression) else { return Vec::new() };
        let mut pairs = BTreeSet::new();
        comparisons(&node, &mut pairs);
        pairs
            .into_iter()
            .filter_map(|(given, text)| {
                let message = match declared.gives.get(&given)? {
                    Given::OneOf(values) if !values.contains(&text) => {
                        let values: Vec<&str> = values.iter().map(String::as_str).collect();
                        format!(
                            "{feature}: '{given}' is never '{text}' at '{moment}'.{} It is one of: {}",
                            meant(&text, &values),
                            values.join(", ")
                        )
                    }
                    Given::Type(kind @ (GivenType::Number | GivenType::Boolean)) => format!(
                        "{feature}: '{given}' is a {} at '{moment}', and is compared with the text '{text}'",
                        if *kind == GivenType::Number { "number" } else { "true or false value" }
                    ),
                    _ => return None,
                };
                Some(self.finding(
                    FEATURE_INVALID,
                    at.to_owned(),
                    message,
                    "Compare it with a value the moment gives, or add the value to the moment.",
                ))
            })
            .collect()
    }

    /// One step: a declared moment, raised for an input that can hold features, given what the
    /// moment says it gives.
    fn step(&self, step: &Step<'_>, runtime: &[(String, &Data)]) -> Vec<RulesetDiagnostic> {
        let named = |key: &str| text(step.body.get_str(key)).unwrap_or_default();
        let name = named("name");
        let Some(moment) = self.declared.moments.get(name) else {
            let moments: Vec<&str> = self.declared.moments.keys().map(String::as_str).collect();
            return vec![self.finding(
                STEP_INVALID,
                format!("{}.name", step.at),
                format!(
                    "the step raises '{name}', which isn't a declared moment.{} The moments are: {}",
                    meant(name, &moments),
                    moments.join(", ")
                ),
                "Raise a declared moment, or declare it under character_features.",
            )];
        };
        let mut found = Vec::new();
        // What a procedure is passed isn't declared, so only a tool's holder can be checked.
        let tool = step.tool.and_then(|tool| runtime.iter().find(|(name, _)| name == tool));
        if let Some((_, definition)) = tool {
            let holder = named("holder");
            let input = match definition.get_str("parameters") {
                Some(Data::List(inputs)) => {
                    inputs.iter().find(|input| text(input.get_str("name")) == Some(holder))
                }
                _ => None,
            };
            let holds = input.is_some_and(|input| {
                text(input.get_str("resolve")) == Some("entity")
                    && text(input.get_str("kind")) == Some(self.declared.kind.as_str())
            });
            if !holds {
                found.push(self.finding(
                    STEP_INVALID,
                    format!("{}.holder", step.at),
                    match input {
                        None => format!("the holder '{holder}' isn't an input of the tool"),
                        Some(_) => format!(
                            "the holder '{holder}' isn't an entity of kind '{}', which holds the features",
                            self.declared.kind
                        ),
                    },
                    "Name the tool's entity input whose features speak, with its kind.",
                ));
            }
        }
        let given: Vec<&str> = match step.body.get_str("gives") {
            Some(Data::Dict(given)) => given.iter().filter_map(|(name, _)| text(Some(name))).collect(),
            _ => Vec::new(),
        };
        let wanted: Vec<&str> = moment.gives.keys().map(String::as_str).collect();
        for extra in given.iter().filter(|name| !wanted.contains(name)) {
            found.push(self.finding(
                STEP_INVALID,
                format!("{}.gives.{extra}", step.at),
                format!("moment '{name}' gives no '{extra}'.{}", meant(extra, &wanted)),
                "Give only what the moment declares, or declare the value in the moment.",
            ));
        }
        found.extend(self.given(step, moment, tool.map(|(_, definition)| *definition)));
        for missing in wanted.iter().filter(|name| !given.contains(name)) {
            found.push(self.finding(
                STEP_INVALID,
                format!("{}.gives", step.at),
                format!("the step leaves out '{missing}', which moment '{name}' says it gives"),
                "Give the value. When this tool has none, give one of the same type that says so (0, false, or \
                 a text the moment lists): a feature that adds to null, or measures it, can't be worked out.",
            ));
        }
        found
    }

    /// Each value a step gives that the moment says it never is: a feature that asks for one it knows
    /// would not speak there.
    fn given(&self, step: &Step<'_>, moment: &Moment, tool: Option<&Data>) -> Vec<RulesetDiagnostic> {
        let Some(Data::Dict(gives)) = step.body.get_str("gives") else { return Vec::new() };
        let inputs = match tool.and_then(|tool| tool.get_str("parameters")) {
            Some(Data::List(inputs)) => inputs.as_slice(),
            _ => &[],
        };
        let names = self.inputs(inputs);
        let mut found = Vec::new();
        for (name, value) in gives {
            let Some((name, declared)) =
                text(Some(name)).and_then(|name| Some((name, moment.gives.get(name)?)))
            else {
                continue;
            };
            let Ok(value) = value.to_loaded().to_json() else { continue };
            let fits = feature_types::given(declared);
            let wrong = shown(&value, &names, self.declarations)
                .iter()
                .find_map(|value| never_given(value, declared, fits, inputs));
            found.extend(wrong.map(|wrong| {
                self.finding(
                    STEP_INVALID,
                    format!("{}.gives.{name}", step.at),
                    format!("the step gives '{name}' {wrong}"),
                    "Give a value the moment declares, or declare this one in the moment.",
                )
            }));
        }
        found
    }

    /// What is known of the names a tool's steps read: its inputs, and the state they hold.
    fn inputs<'d>(&self, inputs: &'d [Data]) -> Names<'d> {
        let mut names = Names::new();
        if !self.known {
            return names;
        }
        names.insert(STATE_KIND, Known::State(Root::Kind(STATE_KIND.to_owned())));
        names.insert(COMBAT_KIND, Known::State(Root::Kind(COMBAT_KIND.to_owned())));
        for input in inputs {
            let Some(name) = text(input.get_str("name")) else { continue };
            let known = match (text(input.get_str("resolve")), text(input.get_str("kind"))) {
                (Some("entity"), Some(kind)) => Known::State(Root::Kind(kind.to_owned())),
                (Some(_), _) => continue,
                (None, _) => {
                    let kind = text(input.get_str("type")).unwrap_or_default();
                    Known::Types(feature_types::of_input(kind).to_vec())
                }
            };
            names.insert(name, known);
        }
        names
    }

    /// Each moment no step raises, with the features that therefore never speak.
    fn never_raised(&self, steps: &[Step<'_>]) -> Vec<RulesetDiagnostic> {
        let raised: BTreeSet<&str> =
            steps.iter().filter_map(|step| text(step.body.get_str("name"))).collect();
        self.declared
            .moments
            .keys()
            .filter(|moment| !raised.contains(moment.as_str()))
            .map(|moment| {
                let silent: Vec<&str> = self
                    .declared
                    .features
                    .iter()
                    .filter(|(_, feature)| feature.answers.iter().any(|answer| answer.at == *moment))
                    .map(|(name, _)| name.as_str())
                    .collect();
                let silent = match silent.as_slice() {
                    [] => String::new(),
                    silent => format!(", so these never speak: {}", silent.join(", ")),
                };
                self.finding(
                    NEVER_RAISED,
                    format!("$.{SECTION}.moments.{moment}"),
                    format!("no tool raises moment '{moment}'{silent}"),
                    "Raise it with a moment step where the rules reach it, or remove it.",
                )
            })
            .collect()
    }
}

/// What an expression is known to read by the roots of its scope.
fn known<'a>(scope: &BTreeMap<&'a str, Root>) -> Names<'a> {
    scope.iter().map(|(name, root)| (*name, Known::State(root.clone()))).collect()
}

/// Why a value a step gives is never what the moment declares, after "the step gives '...'".
fn never_given(value: &Shown, declared: &Given, fits: &[FieldType], inputs: &[Data]) -> Option<String> {
    if let Some(is) = value.unfit(fits) {
        return Some(format!("{is}, and the moment declares {}", feature_types::words(fits[0])));
    }
    let Given::OneOf(values) = declared else { return None };
    let values: Vec<&str> = values.iter().map(String::as_str).collect();
    let listed = values.join(", ");
    if let Some(given) = value.text.as_deref().filter(|given| !values.contains(given)) {
        let near = meant(given, &values);
        return Some(format!("the text '{given}', which it never is.{near} It is one of: {listed}"));
    }
    let input = inputs.iter().find(|input| text(input.get_str("name")) == value.name.as_deref())?;
    let Some(Data::List(options)) = input.get_str("enum_values") else { return None };
    let more =
        options.iter().filter_map(|option| text(Some(option))).find(|option| !values.contains(option))?;
    let near = meant(more, &values);
    Some(format!("an input that can be '{more}', which it never is.{near} It is one of: {listed}"))
}

/// The texts of a change's value that are expressions, each with its path.
fn expressions<'a>(value: &'a Json, at: &str, out: &mut Vec<(String, &'a str)>) {
    match value {
        Json::String(text) if !matches!(text.as_str(), "true" | "false" | "null") => {
            out.push((at.to_owned(), text));
        }
        Json::Array(items) => {
            for (index, item) in items.iter().enumerate() {
                expressions(item, &format!("{at}[{index}]"), out);
            }
        }
        Json::Object(fields) => {
            for (key, item) in fields {
                expressions(item, &format!("{at}.{key}"), out);
            }
        }
        _ => {}
    }
}

/// Each `name == 'text'` or `name != 'text'` of an expression, for a plain name.
fn comparisons(node: &Node, out: &mut BTreeSet<(String, String)>) {
    match node {
        Node::Binary(op, left, right) => {
            if matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
                match (&**left, &**right) {
                    (Node::Field(path), Node::Literal(Literal::Str(text)))
                    | (Node::Literal(Literal::Str(text)), Node::Field(path)) => {
                        if let [(name, None)] = path.as_slice() {
                            out.insert((name.clone(), text.clone()));
                        }
                    }
                    _ => {}
                }
            }
            comparisons(left, out);
            comparisons(right, out);
        }
        Node::Unary(_, operand) => comparisons(operand, out),
        Node::Call(_, arguments) => arguments.iter().for_each(|argument| comparisons(argument, out)),
        Node::Literal(_) | Node::Field(_) => {}
    }
}

/// " Did you mean '...'?" when one of `names` is close to `name`.
pub(super) fn meant(name: &str, names: &[&str]) -> String {
    let options: Vec<Data> = names.iter().map(|name| Data::Str((*name).to_owned())).collect();
    match suggest(&Data::Str(name.to_owned()), &options) {
        Ok(Some(near)) => format!(" Did you mean '{near}'?"),
        _ => String::new(),
    }
}

pub(super) fn text(value: Option<&Data>) -> Option<&str> {
    match value {
        Some(Data::Str(text)) => Some(text),
        _ => None,
    }
}
