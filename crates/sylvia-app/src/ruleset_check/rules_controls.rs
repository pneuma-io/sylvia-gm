//! The rules about a package's controls, the actions its panels offer a player:
//! - who has each one at all (`granted_when`);
//! - where each input the player picks gets its values (`choices`), and that every input the
//!   control's tool requires is filled;
//! - the player's words for each precondition of a tool a control runs (`reason`), which tell
//!   the player only of the tool's plain inputs and the character that acts.
//!
//! The owner answers "can this be done now" from these declarations and the tools' own
//! preconditions; nothing here names a ruleset, a tool or a control.

use super::finding::finding;
use super::panel_characters::{entity_kinds, viewers};
pub use super::panel_characters::{CHARACTER_ROOTS, CHOICE_ROOTS};
use super::rules::runtime_tool;
use super::PACKAGE_RECORD_PATH;
use crate::package_runtime::PACKAGE_RUNTIME_PATH;
use crate::player_actions::MAX_CAUTIONS;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::yaml::Data;
use sylvia_base::Json;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_library::{PackageManifest, Renderer, ToolDeclaration};
use sylvia_engine::expr::parse_expression;
use sylvia_engine::ruleset::expression_names::{placeholders, roots_read};
use sylvia_engine::ruleset::state_kinds::{Declarations, Root, COMBAT_KIND, STATE_KIND};

const GRANTED_WHEN_MISSING: &str = "control_granted_when_missing";
const GRANTED_WHEN_INVALID: &str = "control_granted_when_invalid";
const INPUT_UNFILLED: &str = "control_input_unfilled";
const CHOICE_INVALID: &str = "control_choice_invalid";
const STATUS_INVALID: &str = "control_status_invalid";
const CAUTION_INVALID: &str = "control_caution_invalid";
const HELPS_INVALID: &str = "control_helps_invalid";
const NOTE_MISPLACED: &str = "control_note_misplaced";
/// What a tool says under `player_notes`.
const NOTES: [&str; 2] = ["cautions", "helps"];
const REASON_MISSING: &str = "precondition_reason_missing";
const REASON_READS: &str = "precondition_reason_reads";
const ACTOR_KIND: &str = "control_actor_kind";

/// The schema key of an input the engine measures before the tool runs (a distance, a sight line).
const MEASURED_FACT: &str = "x-sylvia-gm-fact";
/// What the player's selection on the panel binds a character to.
const ACTOR_SELECTION: &str = "actor";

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
    /// The panel's old hint of what the control costs and whose it is.
    cost: Option<Json>,
    #[serde(default)]
    choices: BTreeMap<String, Choice>,
    status: Option<Status>,
}

/// The line a control keeps on its character.
#[derive(Debug, serde::Deserialize)]
struct Status {
    text: String,
    confirm: Option<String>,
}

/// Where one input's values come from.
#[derive(Debug, serde::Deserialize)]
struct Choice {
    from: Option<String>,
    label: Option<String>,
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

    /// The inputs the player picks: on the map or panel, or from the control's own choices.
    fn picked(&self) -> BTreeSet<String> {
        let bound = self.bindings.iter().filter(|(_, selection)| selection.as_str() != Some(ACTOR_SELECTION));
        bound.map(|(input, _)| input).chain(self.choices.keys()).cloned().collect()
    }
}

/// A tool that controls run.
struct Reached<'a> {
    name: &'a str,
    /// The inputs every one of its controls binds to the character.
    acting: BTreeSet<String>,
    /// The inputs the player picks on any of them.
    picked: BTreeSet<String>,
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
    let mut reached: Vec<Reached<'_>> = Vec::new();
    for (surface_index, surface) in manifest.ui_surfaces.iter().enumerate() {
        // The entity kinds of the characters who can see this surface's controls.
        let viewers = viewers(&artifacts, &surface.source.clone().map_or(Json::Null, Json::from));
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
            found.extend(control.status(surface.renderer_kind()));
            if let Some(bound) = &bound_kind {
                found.extend(control.actor_kind(bound, &viewers));
            }
            if let Some(tool) = tool {
                found.extend(control.inputs(tool));
                let (acting, picked) = (action.acting(), action.picked());
                match reached.iter_mut().find(|other| other.name == tool.name) {
                    Some(other) => {
                        other.acting.retain(|input| acting.contains(input));
                        other.picked.extend(picked);
                    }
                    None => reached.push(Reached { name: &tool.name, acting, picked }),
                }
            }
        }
    }
    for Reached { name, acting, picked } in reached {
        if let Some(tool) = runtime_tool(runtime, name) {
            found.extend(reasons(id, name, tool));
            found.extend(reason_reads(id, name, tool, &acting));
            found.extend(misplaced_notes(id, name, tool));
            found.extend(cautions(id, name, tool, &picked));
            found.extend(helps(id, name, tool));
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

    /// The words of the line it keeps on its character, read as a choice's values are.
    fn status(&self, renderer: Option<Renderer>) -> Vec<RulesetDiagnostic> {
        let Some(status) = &self.action.status else { return Vec::new() };
        if !matches!(renderer, Some(Renderer::Party | Renderer::UnitList | Renderer::Inventory)) {
            return vec![self.finding(
                STATUS_INVALID,
                &format!("{}.status", self.path),
                format!("{} keeps a line on its character, which this panel's controls can't", self.label()),
                "Move the control to a party, unit_list or inventory panel, or leave status out.",
            )];
        }
        let words = [("text", Some(&status.text)), ("confirm", status.confirm.as_ref())];
        words
            .into_iter()
            .filter_map(|(key, words)| Some((key, words?)))
            .flat_map(|(key, words)| {
                let at = format!("{}.status.{key}", self.path);
                self.expression(words, &at, |scopes| &scopes.choice, STATUS_INVALID, &format!("status {key}"))
            })
            .collect()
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
                if let Some(label_text) = choice.label.as_deref() {
                    found.extend(self.expression(
                        label_text,
                        &format!("{at}.label"),
                        |s| &s.label,
                        CHOICE_INVALID,
                        "choice's label",
                    ));
                }
            }
            (None, Some(range)) => {
                if choice.label.is_some() {
                    found.push(invalid(
                        format!("{label}: the choice for '{input}' is a range, which has no label for its values"),
                        "Remove label: a range's values are numbers.",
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

/// Each note a tool gives inside `player_controls`: a key there that isn't a control's takes the tool's
/// buttons off the panels, and nothing on the panel says why.
fn misplaced_notes(id: &str, name: &str, tool: &Data) -> Vec<RulesetDiagnostic> {
    let controls = tool.get_str("metadata").and_then(|metadata| metadata.get_str("player_controls"));
    let misplaced =
        NOTES.iter().filter(|note| controls.is_some_and(|controls| controls.get_str(note).is_some()));
    misplaced
        .map(|note| {
            finding(
                NOTE_MISPLACED,
                id,
                PACKAGE_RUNTIME_PATH,
                Some(format!("$.tools.{name}.metadata.player_controls.{note}")),
                format!(
                    "tool '{name}': {note} is inside player_controls, so the tool's buttons aren't shown"
                ),
                "Move it to player_notes, beside player_controls in the tool's metadata.",
            )
        })
        .collect()
}

/// Each line a tool has the player read before using it: its shape, that `per` is an input, that
/// `when` parses, and that it reads no input still to pick.
fn cautions(id: &str, name: &str, tool: &Data, picked: &BTreeSet<String>) -> Vec<RulesetDiagnostic> {
    let notes = tool.get_str("metadata").and_then(|metadata| metadata.get_str("player_notes"));
    let Some(declared) = notes.and_then(|notes| notes.get_str("cautions")) else {
        return Vec::new();
    };
    let at = format!("$.tools.{name}.metadata.player_notes.cautions");
    let invalid = |at: String, message: String, guidance: &str| {
        finding(CAUTION_INVALID, id, PACKAGE_RUNTIME_PATH, Some(at), message, guidance)
    };
    let items = match declared {
        Data::List(items) if items.len() <= MAX_CAUTIONS => items,
        _ => {
            return vec![invalid(
                at,
                format!("tool '{name}': its cautions aren't a list of at most {MAX_CAUTIONS}"),
                "Give a list of {per, when, text}.",
            )]
        }
    };
    let inputs = input_names(tool);
    let mut found = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let at = format!("{at}[{index}]");
        let field = |key: &str| text(item.get_str(key)).filter(|words| !words.trim().is_empty());
        let known = matches!(item, Data::Dict(fields)
            if fields.iter().all(|(key, _)| matches!(text(Some(key)), Some("per" | "when" | "text"))));
        let (Some(when), Some(words), true) = (field("when"), field("text"), known) else {
            found.push(invalid(
                at,
                format!("tool '{name}': a caution needs when and text, and may have per, all text"),
                "Say when the player reads the line (when, a condition) and its words (text).",
            ));
            continue;
        };
        if let Some(per) = item.get_str("per") {
            if !text(Some(per)).is_some_and(|per| inputs.contains(per)) {
                found.push(invalid(
                    format!("{at}.per"),
                    format!("tool '{name}': a caution is given per value of something that isn't one of its inputs"),
                    "Name one of the tool's own inputs, or remove per for a line about the control as a whole.",
                ));
                continue;
            }
        }
        let Some(mut read) = roots_read(when) else {
            found.push(invalid(
                format!("{at}.when"),
                format!("tool '{name}': the caution's when {when:?} doesn't parse"),
                "Write it as an expression that compares a value, such as a level with a number.",
            ));
            continue;
        };
        read.extend(placeholders(words).iter().filter_map(|path| path.split('.').next()).map(str::to_owned));
        let per = text(item.get_str("per"));
        for input in picked.iter().filter(|input| Some(input.as_str()) != per && read.contains(*input)) {
            found.push(invalid(
                at.clone(),
                format!("tool '{name}': the caution reads '{input}', which the player hasn't picked when it is shown"),
                "Name that input in per to have the line for each of its values, or leave it out.",
            ));
        }
    }
    found
}

fn input_names(tool: &Data) -> BTreeSet<&str> {
    match tool.get_str("parameters") {
        Some(Data::List(parameters)) => {
            parameters.iter().filter_map(|parameter| text(parameter.get_str("name"))).collect()
        }
        _ => BTreeSet::new(),
    }
}

/// What a tool says of helping its target: its shape, and that `when` parses and reads nothing but the
/// ruleset's definitions and the input `per` names.
fn helps(id: &str, name: &str, tool: &Data) -> Option<RulesetDiagnostic> {
    let declared = tool.get_str("metadata")?.get_str("player_notes")?.get_str("helps")?;
    let invalid = |message: String, guidance: &str| {
        let at = format!("$.tools.{name}.metadata.player_notes.helps");
        Some(finding(HELPS_INVALID, id, PACKAGE_RUNTIME_PATH, Some(at), message, guidance))
    };
    let per = declared.get_str("per").map(|per| text(Some(per)).unwrap_or_default());
    let known = matches!(declared, Data::Dict(fields)
        if fields.iter().all(|(key, _)| matches!(text(Some(key)), Some("per" | "when"))));
    let read = text(declared.get_str("when")).and_then(roots_read);
    let (true, Some(read)) = (known, read) else {
        return invalid(
            format!("tool '{name}': helps needs a condition that parses in when, and may have per"),
            "Say when using the tool helps its target (when; 'true' for always).",
        );
    };
    if per.is_some_and(|per| !input_names(tool).contains(per)) {
        return invalid(
            format!("tool '{name}': helps is given per value of something that isn't one of its inputs"),
            "Name one of the tool's own inputs, or remove per when the tool always helps or never does.",
        );
    }
    let other = read.iter().find(|root| *root != "definitions" && Some(root.as_str()) != per)?;
    invalid(
        format!("tool '{name}': helps reads '{other}'"),
        "Read only the ruleset's definitions and the input named in per: it is worked out before the player picks a target.",
    )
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
