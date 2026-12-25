//! The rules about a package's controls, the actions its panels offer a player:
//! - who has each one at all (`granted_when`);
//! - which older control on its panel it stands in for (`replaces`);
//! - where each input the player picks gets its values (`choices`), and that every input the
//!   control's tool requires is filled;
//! - the player's words for each precondition of a tool a control runs (`reason`), which tell
//!   the player only of the tool's plain inputs and the character that acts.
//!
//! The owner answers "can this be done now" from these declarations and the tools' own
//! preconditions; nothing here names a ruleset, a tool or a control.

use super::finding::finding;
use super::rules::runtime_tool;
use super::PACKAGE_RECORD_PATH;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::{PackageManifest, ToolDeclaration};
use sylvia_engine::expr::parse_expression;
use sylvia_engine::ruleset::expression_names::placeholders;
use sylvia_engine::ruleset::resources::ENTITY_ROOT;
use sylvia_engine::ruleset::state_kinds::{Declarations, Root, COMBAT_KIND, STATE_KIND};

const GRANTED_WHEN_MISSING: &str = "control_granted_when_missing";
const GRANTED_WHEN_INVALID: &str = "control_granted_when_invalid";
const INPUT_UNFILLED: &str = "control_input_unfilled";
const CHOICE_INVALID: &str = "control_choice_invalid";
const REPLACES_INVALID: &str = "control_replaces_invalid";
const REASON_MISSING: &str = "precondition_reason_missing";
const REASON_READS: &str = "precondition_reason_reads";
const ACTOR_KIND: &str = "control_actor_kind";

/// The schema key of an input the engine measures before the tool runs (a distance, a sight line).
const MEASURED_FACT: &str = "x-sylvia-gm-fact";
/// What the player's selection on the panel binds a character to.
const ACTOR_SELECTION: &str = "actor";
/// The names a control's `granted_when` reads: the character's participant record and its entity.
pub const CHARACTER_ROOTS: [&str; 2] = ["actor", ENTITY_ROOT];
/// The further names a choice's values and limits read: the campaign's state, the fight and the
/// ruleset's definitions; a listed value's label also reads the value.
pub const CHOICE_ROOTS: [&str; 4] = ["state", "combat", "definitions", "value"];

/// A control as the record declares it: the parts these rules read. Admission has checked their
/// shapes (the panel declaration's schema).
#[derive(Debug, Default, serde::Deserialize)]
struct Declared {
    #[serde(default)]
    id: String,
    intent: Option<String>,
    #[serde(default)]
    params: BTreeMap<String, Json>,
    #[serde(default)]
    bindings: BTreeMap<String, Json>,
    granted_when: Option<Json>,
    /// The older control on the same panel this one stands in for.
    replaces: Option<String>,
    /// The panel's old hint of what the control costs and whose it is.
    cost: Option<Json>,
    #[serde(default)]
    choices: BTreeMap<String, Choice>,
}

/// Where one input's values come from.
#[derive(Debug, serde::Deserialize)]
struct Choice {
    from: Option<String>,
    label: Option<String>,
    /// Which values of `from` belong in the list.
    #[serde(rename = "where")]
    belongs: Option<String>,
    range: Option<Range>,
}

#[derive(Debug, serde::Deserialize)]
struct Range {
    min: String,
    max: String,
}

impl Declared {
    /// The inputs the panel binds to the selected character.
    fn acting(&self) -> BTreeSet<String> {
        let bound = self.bindings.iter().filter(|(_, selection)| selection.as_str() == Some(ACTOR_SELECTION));
        bound.map(|(input, _)| input.clone()).collect()
    }
}

/// What a control's texts may read, and how the state check reads each root.
struct Scopes {
    /// `granted_when`: the character and nothing else.
    granted: BTreeMap<&'static str, Root>,
    /// A choice's values and limits: the character, the campaign's state, the fight and the
    /// ruleset's definitions.
    choice: BTreeMap<&'static str, Root>,
    /// A listed value's label: a choice's scope and the value itself.
    label: BTreeMap<&'static str, Root>,
}

impl Scopes {
    /// The scopes of one control, whose character's entity is of `actor_kind` when it is known.
    /// Without declared kinds every root is read unchecked, so only the roots matter.
    fn new(actor_kind: Option<&str>, declared: bool) -> Self {
        let kind = |name: Option<&str>| match (declared, name) {
            (true, Some(name)) => Root::Kind(name.to_owned()),
            _ => Root::Unchecked,
        };
        let participant = if declared { Root::ParticipantRecord } else { Root::Unchecked };
        let [record, entity] = CHARACTER_ROOTS;
        let [state, combat, definitions, value] = CHOICE_ROOTS;
        let granted = BTreeMap::from([(record, participant), (entity, kind(actor_kind))]);
        let mut choice = granted.clone();
        choice.insert(state, kind(Some(STATE_KIND)));
        choice.insert(combat, kind(Some(COMBAT_KIND)));
        choice.insert(definitions, Root::Unchecked);
        let mut label = choice.clone();
        label.insert(value, Root::Unchecked);
        Self { granted, choice, label }
    }
}

/// Each participant artifact's kind and the state kind its entity is, when it names one
/// (`entity_kind`; its entity-state schema owns the kind's shape).
fn entity_kinds(record: &Json) -> Vec<(String, String)> {
    record["participant_artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|artifact| {
            Some((artifact["kind"].as_str()?.to_owned(), artifact["entity_kind"].as_str()?.to_owned()))
        })
        .collect()
}

/// The participant kinds a surface's source shows, when it names them; `None` when it names
/// none, so every participant's characters may see its controls.
fn shown_participants(source: &Json, shown: &mut Option<Vec<String>>) {
    if let Some(items) = source.as_array() {
        items.iter().for_each(|item| shown_participants(item, shown));
        return;
    }
    if source.get("kind").and_then(Json::as_str) == Some("participants") {
        let kinds = source.get("kinds").and_then(Json::as_array).into_iter().flatten();
        shown.get_or_insert_with(Vec::new).extend(kinds.filter_map(Json::as_str).map(str::to_owned));
    }
    for value in source.as_object().into_iter().flat_map(|fields| fields.values()) {
        shown_participants(value, shown);
    }
}

/// The findings about every control of the package's panels.
pub(super) fn controls(
    id: &str,
    manifest: &PackageManifest,
    record: &Json,
    declarations: Option<&Declarations>,
    runtime: &[(String, &Data)],
) -> Vec<RulesetDiagnostic> {
    let empty = Declarations::default();
    let read = declarations.unwrap_or(&empty);
    let artifacts = entity_kinds(record);
    let mut found = Vec::new();
    // Each tool a control runs, with the inputs every one of its controls binds to the character.
    let mut reached: Vec<(&str, BTreeSet<String>)> = Vec::new();
    for (surface_index, surface) in manifest.ui_surfaces.iter().enumerate() {
        let mut shown = None;
        if let Some(source) = &surface.source {
            shown_participants(&Json::from(source.clone()), &mut shown);
        }
        // The entity kinds of the characters who can see this surface's controls.
        let mut viewers: Vec<&str> = artifacts
            .iter()
            .filter(|(kind, _)| shown.as_ref().is_none_or(|shown| shown.contains(kind)))
            .map(|(_, entity)| entity.as_str())
            .collect();
        viewers.sort_unstable();
        viewers.dedup();
        for (action_index, action) in surface.actions.iter().enumerate() {
            let path = format!("$.ui_surfaces[{surface_index}].actions[{action_index}]");
            let action: Declared = serde_json::from_value(Json::from(action.clone())).unwrap_or_default();
            let intent = action.intent.as_deref();
            let tool = intent.and_then(|name| manifest.tools.iter().find(|tool| tool.name == name));
            let runtime_tool = intent.and_then(|name| runtime_tool(runtime, name));
            let bound_kind = runtime_tool.and_then(|tool| actor_kind(&action, tool));
            let scopes: Vec<Scopes> = if viewers.is_empty() {
                vec![Scopes::new(bound_kind.as_deref(), declarations.is_some())]
            } else {
                viewers.iter().map(|kind| Scopes::new(Some(kind), declarations.is_some())).collect()
            };
            let control = Control { id, action: &action, path: &path, read, scopes: &scopes };
            found.extend(control.granted_when());
            found.extend(control.replaces(&surface.actions));
            if let Some(bound) = &bound_kind {
                found.extend(control.actor_kind(bound, &viewers));
            }
            if let Some(tool) = tool {
                found.extend(control.inputs(tool));
                let acting = action.acting();
                match reached.iter_mut().find(|(name, _)| *name == tool.name) {
                    Some((_, every)) => every.retain(|input| acting.contains(input)),
                    None => reached.push((&tool.name, acting)),
                }
            }
        }
    }
    for (name, acting) in reached {
        if let Some(tool) = runtime_tool(runtime, name) {
            found.extend(reasons(id, name, tool));
            found.extend(reason_reads(id, name, tool, &acting));
        }
    }
    found
}

/// The kind of the entity a control's tool takes its character as: the kind of the entity
/// parameter the panel binds to the selected character.
fn actor_kind(action: &Declared, tool: &Data) -> Option<String> {
    let bound = action.acting();
    let Some(Data::List(parameters)) = tool.get_str("parameters") else { return None };
    parameters.iter().find_map(|parameter| {
        let name = text(parameter.get_str("name"))?;
        let entity = text(parameter.get_str("resolve")) == Some("entity");
        (entity && bound.contains(name)).then(|| text(parameter.get_str("kind")).map(str::to_owned))?
    })
}

fn keys<V>(map: &BTreeMap<String, V>) -> Vec<&str> {
    map.keys().map(String::as_str).collect()
}

fn text(value: Option<&Data>) -> Option<&str> {
    match value {
        Some(Data::Str(text)) => Some(text),
        _ => None,
    }
}

/// One control and where its findings go.
struct Control<'a> {
    id: &'a str,
    action: &'a Declared,
    path: &'a str,
    read: &'a Declarations,
    /// One scope for each entity kind of the characters who can see the control.
    scopes: &'a [Scopes],
}

impl Control<'_> {
    fn label(&self) -> String {
        format!("control '{}'", self.action.id)
    }

    fn finding(&self, code: &str, at: &str, message: String, guidance: &str) -> RulesetDiagnostic {
        finding(code, self.id, PACKAGE_RECORD_PATH, Some(at.to_owned()), message, guidance)
    }

    fn granted_when(&self) -> Vec<RulesetDiagnostic> {
        let Some(granted) = &self.action.granted_when else {
            return vec![self.finding(
                GRANTED_WHEN_MISSING,
                self.path,
                format!("{} doesn't say who has it, so every character is offered it", self.label()),
                if self.action.cost.is_some() {
                    "Replace its cost hint with granted_when: the condition on the character under \
                     which it has this control at all, such as the class, resource or item the hint \
                     names; write \"true\" when every character has it. What using it costs goes in \
                     its tool's spends."
                } else {
                    "Add granted_when: the condition on the character under which it has this \
                     control at all; write \"true\" when every character has it."
                },
            )];
        };
        let at = format!("{}.granted_when", self.path);
        let text = granted.as_str().unwrap_or_default();
        self.expression(text, &at, |scopes| &scopes.granted, GRANTED_WHEN_INVALID, "granted_when")
    }

    /// The older control this one stands in for is another on the same `panel`, which stands in for
    /// none itself and is used for a character when this one is; and this one says who has it.
    fn replaces(&self, panel: &[JsonMap]) -> Vec<RulesetDiagnostic> {
        let Some(older) = self.action.replaces.as_deref() else { return Vec::new() };
        let at = format!("{}.replaces", self.path);
        let invalid = |message: String, guidance: &str| {
            vec![self.finding(REPLACES_INVALID, &at, format!("{}: {message}", self.label()), guidance)]
        };
        if older == self.action.id {
            return invalid(
                "it replaces itself".to_owned(),
                "Name the older control this one stands in for, or remove replaces.",
            );
        }
        let Some(named) =
            panel.iter().find(|control| control.get("id").and_then(Json::as_str) == Some(older))
        else {
            return invalid(
                format!("it replaces '{older}', which isn't a control on this panel"),
                "Name a control on the same panel, or remove replaces.",
            );
        };
        if named.contains_key("replaces") {
            return invalid(
                format!("it replaces '{older}', which itself replaces another control"),
                "Let each newer control name the oldest one, which replaces none.",
            );
        }
        if self.action.granted_when.is_none() {
            return invalid(
                format!("it replaces '{older}' and doesn't say who has it, so it never takes that place"),
                "Add granted_when: the condition on the character under which it has this control.",
            );
        }
        let named: Declared = serde_json::from_value(Json::from(named.clone())).unwrap_or_default();
        // A control that only gives the player words is listed under each character.
        let own = |control: &Declared| control.intent.is_none() || !control.acting().is_empty();
        if own(&named) != own(self.action) {
            return invalid(
                format!("it replaces '{older}', and only one of the two is used for a character"),
                "Bind the character in both or in neither, or remove replaces.",
            );
        }
        Vec::new()
    }

    /// The tool input the panel binds the character to has the kind of every character who can
    /// see the control.
    fn actor_kind(&self, bound: &str, viewers: &[&str]) -> Vec<RulesetDiagnostic> {
        viewers
            .iter()
            .filter(|viewer| **viewer != bound)
            .map(|viewer| {
                self.finding(
                    ACTOR_KIND,
                    &format!("{}.bindings", self.path),
                    format!(
                        "{}: its tool takes the character as kind '{bound}', and characters of kind '{viewer}' can \
                         see it",
                        self.label()
                    ),
                    "Give the tool's character input the kind of the characters the panel shows, or show the \
                     panel only to characters of that kind (its participants source's kinds).",
                )
            })
            .collect()
    }

    /// The findings about one expression of the control: it doesn't parse, it reads a name outside
    /// `scope`, or it reads a field its root's kind doesn't declare.
    fn expression(
        &self,
        text: &str,
        at: &str,
        scope: impl Fn(&Scopes) -> &BTreeMap<&'static str, Root>,
        code: &str,
        what: &str,
    ) -> Vec<RulesetDiagnostic> {
        let mut found: Vec<RulesetDiagnostic> = Vec::new();
        for scopes in self.scopes {
            for finding in self.expression_in(text, at, scope(scopes), code, what) {
                if !found.contains(&finding) {
                    found.push(finding);
                }
            }
        }
        found
    }

    /// [`Self::expression`] in one character kind's scope.
    fn expression_in(
        &self,
        text: &str,
        at: &str,
        scope: &BTreeMap<&'static str, Root>,
        code: &str,
        what: &str,
    ) -> Vec<RulesetDiagnostic> {
        let names = || scope.keys().copied().collect::<Vec<_>>().join(", ");
        if parse_expression(text).is_err() {
            return vec![self.finding(
                code,
                at,
                format!("{}: its {what} {text:?} doesn't parse", self.label()),
                "Write it as an expression that compares a value, such as a level with a number.",
            )];
        }
        let (fields, outside) = self.read.reads(text, at, scope);
        let mut found: Vec<RulesetDiagnostic> = outside
            .into_iter()
            .map(|root| {
                self.finding(
                    code,
                    at,
                    format!(
                        "{}: its {what} {text:?} reads '{root}', which it can't: it reads only {}",
                        self.label(),
                        names()
                    ),
                    "Read the value through one of the names the message lists, or correct the name.",
                )
            })
            .collect();
        found.extend(fields.into_iter().map(|field| {
            finding(
                field.code,
                self.id,
                PACKAGE_RECORD_PATH,
                Some(field.path),
                field.message,
                "Declare the field in its kind, or correct the name.",
            )
        }));
        found
    }

    /// Every required input of the control's tool is filled, and each choice is well formed.
    fn inputs(&self, tool: &ToolDeclaration) -> Vec<RulesetDiagnostic> {
        let action = self.action;
        let (params, bindings, choices) =
            (keys(&action.params), keys(&action.bindings), keys(&action.choices));
        let properties = tool.input_schema.get("properties");
        let required = tool.input_schema.get("required").and_then(Json::as_array).into_iter().flatten();
        let mut found: Vec<RulesetDiagnostic> = required
            .filter_map(Json::as_str)
            .filter(|input| {
                let measured = properties
                    .and_then(|properties| properties.get(*input))
                    .is_some_and(|property| property.get(MEASURED_FACT).is_some_and(|fact| !fact.is_null()));
                !measured && ![&params, &bindings, &choices].iter().any(|filled| filled.contains(input))
            })
            .map(|input| {
                self.finding(
                    INPUT_UNFILLED,
                    self.path,
                    format!(
                        "{}: tool '{}' requires input '{input}', and the control fills it from no params, binding \
                         or choice, so the tool always refuses it",
                        self.label(),
                        tool.name
                    ),
                    "Fill the input: a fixed value in params, a binding to the panel's selection, or a choices entry \
                     that says where its values come from.",
                )
            })
            .collect();
        for (input, choice) in &action.choices {
            let at = format!("{}.choices.{input}", self.path);
            found.extend(self.choice(tool, input, choice, &at, properties, [&params, &bindings]));
        }
        found
    }

    fn choice(
        &self,
        tool: &ToolDeclaration,
        input: &str,
        choice: &Choice,
        at: &str,
        properties: Option<&Json>,
        filled: [&Vec<&str>; 2],
    ) -> Vec<RulesetDiagnostic> {
        let invalid = |message: String, guidance: &str| self.finding(CHOICE_INVALID, at, message, guidance);
        let label = self.label();
        if !properties.is_some_and(|properties| properties.get(input).is_some()) {
            return vec![invalid(
                format!(
                    "{label}: a choice is given for '{input}', which isn't an input of tool '{}'",
                    tool.name
                ),
                "Name one of the tool's own inputs, or remove the choice.",
            )];
        }
        if filled.iter().any(|filled| filled.contains(&input)) {
            return vec![invalid(
                format!("{label}: input '{input}' is filled twice, by a choice and by params or a binding"),
                "Fill each input one way: remove it from params or bindings, or remove the choice.",
            )];
        }
        let mut found = Vec::new();
        match (choice.from.as_deref(), &choice.range) {
            (Some(from), None) => {
                let values = format!("{at}.from");
                found.extend(self.expression(from, &values, |s| &s.choice, CHOICE_INVALID, "choice's values"));
                for (key, about_value) in [("label", &choice.label), ("where", &choice.belongs)] {
                    if let Some(about_value) = about_value.as_deref() {
                        found.extend(self.expression(
                            about_value,
                            &format!("{at}.{key}"),
                            |s| &s.label,
                            CHOICE_INVALID,
                            &format!("choice's {key}"),
                        ));
                    }
                }
            }
            (None, Some(range)) => {
                if choice.label.is_some() {
                    found.push(invalid(
                        format!("{label}: the choice for '{input}' is a range, which has no label for its values"),
                        "Remove label: a range's values are numbers.",
                    ));
                }
                if choice.belongs.is_some() {
                    found.push(invalid(
                        format!("{label}: the choice for '{input}' is a range, and where belongs to a list"),
                        "Remove where, and put the limits in the range's min and max.",
                    ));
                }
                for (limit, limit_text) in [("min", &range.min), ("max", &range.max)] {
                    found.extend(self.expression(
                        limit_text,
                        &format!("{at}.range.{limit}"),
                        |s| &s.choice,
                        CHOICE_INVALID,
                        "range limit",
                    ));
                }
            }
            _ => found.push(invalid(
                format!("{label}: the choice for '{input}' gives both or neither of from and range"),
                "Give from (the list of values, with label for each) or range (a number between min and max).",
            )),
        }
        found
    }
}

/// Every precondition of a tool a control runs has the player's words for when it fails.
fn reasons(id: &str, name: &str, tool: &Data) -> Vec<RulesetDiagnostic> {
    let Some(Data::List(conditions)) = tool.get_str("pre_conditions") else { return Vec::new() };
    conditions
        .iter()
        .enumerate()
        .filter(|(_, condition)| {
            matches!(condition, Data::Dict(_))
                && !text(condition.get_str("reason")).is_some_and(|reason| !reason.trim().is_empty())
        })
        .map(|(index, condition)| {
            let shown = text(condition.get_str("condition")).unwrap_or_default();
            finding(
                REASON_MISSING,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(format!("$.tools.{name}.pre_conditions[{index}]")),
                format!(
                    "tool '{name}', which a control runs: the precondition {shown:?} has no reason, so a player \
                     can't be told why the control is unavailable"
                ),
                "Add reason: why the action can't be taken now, in the player's words and the game's own terms \
                 (error stays the Game Master's words).",
            )
        })
        .collect()
}

/// Each `reason` that tells the player of something they may not know: it reads anything but
/// the tool's plain inputs, a field of the character that acts, and the ruleset's definitions.
fn reason_reads(id: &str, name: &str, tool: &Data, acting: &BTreeSet<String>) -> Vec<RulesetDiagnostic> {
    let Some(Data::List(conditions)) = tool.get_str("pre_conditions") else { return Vec::new() };
    let known = |placeholder: &str| {
        let (root, field) = placeholder.split_once('.').unwrap_or((placeholder, ""));
        let Some(Data::List(parameters)) = tool.get_str("parameters") else { return false };
        let input = parameters.iter().find(|parameter| text(parameter.get_str("name")) == Some(root));
        match input {
            Some(input) if text(input.get_str("resolve")).is_some() => {
                acting.contains(root) && !field.is_empty()
            }
            Some(_) => true,
            None => root == "definitions",
        }
    };
    let mut found = Vec::new();
    for (index, condition) in conditions.iter().enumerate() {
        let reason = text(condition.get_str("reason")).unwrap_or_default();
        for placeholder in placeholders(reason).into_iter().filter(|placeholder| !known(placeholder)) {
            found.push(finding(
                REASON_READS,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(format!("$.tools.{name}.pre_conditions[{index}].reason")),
                format!(
                    "tool '{name}', which a control runs: the reason tells the player '{{{placeholder}}}', which \
                     may be hidden from them"
                ),
                "Name only the tool's plain inputs, a field of the character that acts, or a value under \
                 definitions; say the rest in words, such as \"The target is out of reach.\"",
            ));
        }
    }
    found
}
