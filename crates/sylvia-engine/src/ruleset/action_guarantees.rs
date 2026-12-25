//! A runtime's `action_guarantees` section: the pending states its tools open, how each one is
//! completed, abandoned and ends, and the tool that measures the facts a call may leave out
//! (docs/design/engine-actions.md, sections 4 to 6 and 8).
//!
//! The section is optional; a Ruleset that declares it opts in to the host's guarantees: a call
//! that opens a declared pending state is accepted only if a dry run of that state's completion
//! succeeds, and each kind is resolved, kept or ended at a turn and a fight boundary as its
//! lifetime says. [`ActionGuarantees::parse`] reads the section for the host; [`validate`] is the
//! build-time check, run with the rest of the Ruleset validation whenever a runtime is loaded.
//!
//! ```yaml
//! action_guarantees:
//!   format: 1
//!   facts:
//!     tool: measure_srd_action_facts
//!     supports: [distance, sight, cover]
//!   boundaries:
//!     turn_start: [{tool: begin_combat_turn, holder: actor}]
//!     turn_end: [end_combat_turn]
//!     fight_end: [end_combat_encounter]
//!   pending:
//!     - kind: spell_cast
//!       collection: state.pending_srd_actions
//!       kind_field: kind
//!       opened_by: [begin_srd_spell_action]
//!       complete: {tool: complete_srd_pending_action, id_parameter: pending_action_id}
//!       abandon: {tool: release_srd_unresolved_spell_cast, id_parameter: pending_action_id}
//!       lifetime: turn_bound
//!     - kind: extended_casting
//!       collection: state.pending_srd_actions
//!       kind_field: owner_kind
//!       opened_by: [begin_srd_spell_cast]
//!       complete: {tool: complete_srd_pending_action, id_parameter: pending_action_id}
//!       abandon: {tool: release_srd_unresolved_spell_cast, id_parameter: pending_action_id}
//!       lifetime: spans_turns
//!       expires: [concentration broken, another action, a turn without continuing]
//!       at_fight_end: carries_on
//!       out_of_combat: continues
//! ```
//!
//! A kind with no abandon exit says why instead (`abandon: null`, `no_abandon_reason: ...`).
//!
//! A `collection` is a path from a state root (`state.` for the Ruleset's lasting state, or
//! `combat.`). Its open entries are the values of a mapping keyed by their ids, or, with
//! `id_field`, the one object held there, its id in that field (a state of which only one can be
//! open, `null` when none is). `resolve` names the exit the host runs at a turn or fight boundary,
//! when it isn't `complete` (a state completed over several calls). `open_when: {field, equals}`
//! counts an entry as open only while that field holds that value. `boundaries` names the tools
//! that end a turn and a fight: before one runs, the host resolves what its lifetime says. Its
//! `turn_start` names the tools that begin a turn and, for each, the input that names whose
//! turn it is: when one runs, the engine refreshes that holder's `turn_start` resources
//! (`resources.rs`, `exec/spending.rs`).

use super::data_ops::{get, keys, text, to_str};
use sylvia_base::yaml::Data;

/// The only format this host reads.
const FORMAT: i64 = 1;

/// One tool call that ends a pending state: the tool, and the parameter that names the entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Exit {
    pub tool: String,
    pub id_parameter: String,
}

/// What happens to a pending state at a turn and a fight boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lifetime {
    /// The action belongs to the current turn and waits only on its reaction window: the turn
    /// or fight ends only after it is resolved, as if completed (Daniel, 5 Dec 2026).
    TurnBound,
    /// The state lasts across turns and ends by its own rule.
    SpansTurns { expires: Vec<String>, at_fight_end: FightEnd, out_of_combat: OutOfCombat },
}

/// A spans-turns state when its fight ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FightEnd {
    /// It carries on outside combat (an extended cast, a held globe).
    CarriesOn,
    /// It is resolved before the fight ends.
    ResolvesFirst,
    /// It ends without resolving, by its abandon exit's accounting.
    Expires,
    /// It is left open; nothing at the boundary depends on it (a journey in transit).
    LeftOpen,
}

/// A spans-turns state outside combat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutOfCombat {
    /// It continues by elapsed time or rounds.
    Continues,
    /// It resolves at once.
    ResolvesAtOnce,
    /// It is never opened outside combat.
    NotOpened,
}

/// One kind of pending state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingKind {
    pub kind: String,
    /// The state path whose entries, one per open state, are keyed by their id.
    pub collection: String,
    /// The entry field that holds `kind`.
    pub kind_field: String,
    pub opened_by: Vec<String>,
    /// The field holding the id when the collection is one object rather than a mapping.
    pub id_field: Option<String>,
    /// An entry is open only while this field holds this value (a Ruleset that keeps finished
    /// entries until its stack empties, as SRD Lite's `status: completed` does).
    pub open_when: Option<OpenWhen>,
    pub complete: Exit,
    /// The exit run at a boundary, when it isn't `complete`.
    pub resolve: Option<Exit>,
    /// `None` only with a reason: some states have no exit but completion (a fall always lands).
    pub abandon: Option<Exit>,
    pub no_abandon_reason: Option<String>,
    pub lifetime: Lifetime,
}

/// The field and value that mark an entry open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenWhen {
    pub field: String,
    pub equals: String,
}

/// The tool that measures facts a call may leave out, and the facts it answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactSource {
    pub tool: String,
    pub supports: Vec<String>,
}

/// A tool that begins a turn, and the input that names whose turn it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnStart {
    pub tool: String,
    pub holder: String,
}

/// The tools that begin a turn, end one and end a fight.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Boundaries {
    pub turn_start: Vec<TurnStart>,
    pub turn_end: Vec<String>,
    pub fight_end: Vec<String>,
}

/// Which boundary a tool ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    TurnEnd,
    FightEnd,
}

/// A runtime's `action_guarantees`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ActionGuarantees {
    pub facts: Option<FactSource>,
    pub boundaries: Boundaries,
    pub pending: Vec<PendingKind>,
}

impl PendingKind {
    /// The exit run at a boundary.
    pub fn boundary_exit(&self) -> &Exit {
        self.resolve.as_ref().unwrap_or(&self.complete)
    }

    /// What happens to an open state of this kind when `boundary` is reached: `Some(true)` to
    /// resolve it first, `Some(false)` to end it by its abandon exit, `None` to leave it open.
    pub fn at(&self, boundary: Boundary) -> Option<bool> {
        match (&self.lifetime, boundary) {
            (Lifetime::TurnBound, _) => Some(true),
            (Lifetime::SpansTurns { .. }, Boundary::TurnEnd) => None,
            (Lifetime::SpansTurns { at_fight_end, .. }, Boundary::FightEnd) => match at_fight_end {
                FightEnd::ResolvesFirst => Some(true),
                FightEnd::Expires => Some(false),
                FightEnd::CarriesOn | FightEnd::LeftOpen => None,
            },
        }
    }
}

impl ActionGuarantees {
    /// The boundary a tool ends, if it ends one (a fight end also ends a turn).
    pub fn boundary(&self, tool: &str) -> Option<Boundary> {
        if self.boundaries.fight_end.iter().any(|name| name == tool) {
            Some(Boundary::FightEnd)
        } else if self.boundaries.turn_end.iter().any(|name| name == tool) {
            Some(Boundary::TurnEnd)
        } else {
            None
        }
    }

    /// The kinds a tool opens.
    pub fn opened_by<'a>(&'a self, tool: &'a str) -> impl Iterator<Item = &'a PendingKind> + 'a {
        self.pending.iter().filter(move |kind| kind.opened_by.iter().any(|name| name == tool))
    }

    /// The section of a resolved runtime (`None` when it declares none), or the first problem
    /// [`validate`] would report. `tools` are the runtime's resolved tools.
    pub fn parse(section: &Data, tools: &[(Data, Data)]) -> Result<Self, String> {
        let mut problems = Vec::new();
        let parsed = parse(section, tools, &mut problems);
        match problems.into_iter().next() {
            Some(problem) => Err(problem),
            None => Ok(parsed),
        }
    }
}

/// The build-time check: every problem with a runtime's `action_guarantees`, as Ruleset
/// validation errors. `tools` are the runtime's resolved tools.
pub fn validate(section: &Data, tools: &[(Data, Data)]) -> Vec<String> {
    let mut problems = Vec::new();
    parse(section, tools, &mut problems);
    problems
}

fn identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// A path from a state root: `state.<field>...` or `combat.<field>...`.
fn collection_path(value: &str) -> bool {
    let mut parts = value.split('.');
    matches!(parts.next(), Some("state" | "combat")) && value.contains('.') && parts.all(identifier)
}

/// The names of a resolved tool's parameters.
fn parameter_names(tool: &Data) -> Vec<String> {
    match get(tool, "parameters") {
        Some(Data::List(parameters)) => parameters
            .iter()
            .filter_map(|parameter| text(get(parameter, "name")).map(str::to_owned))
            .collect(),
        _ => Vec::new(),
    }
}

fn find_tool<'a>(tools: &'a [(Data, Data)], name: &str) -> Option<&'a Data> {
    tools.iter().find(|(key, _)| matches!(key, Data::Str(key) if key == name)).map(|(_, tool)| tool)
}

fn texts(value: Option<&Data>) -> Option<Vec<String>> {
    match value {
        Some(Data::List(items)) => items.iter().map(|item| text(Some(item)).map(str::to_owned)).collect(),
        _ => None,
    }
}

fn parse_exit(value: &Data, path: &str, tools: &[(Data, Data)], problems: &mut Vec<String>) -> Option<Exit> {
    let tool = text(get(value, "tool"));
    let id_parameter = text(get(value, "id_parameter"));
    let (Some(tool), Some(id_parameter)) = (tool, id_parameter) else {
        problems.push(format!("{path} needs a tool and an id_parameter"));
        return None;
    };
    match find_tool(tools, tool) {
        None => problems.push(format!("{path}.tool '{tool}' is not a tool of this runtime")),
        Some(definition) if !parameter_names(definition).iter().any(|name| name == id_parameter) => {
            problems.push(format!("{path}.id_parameter '{id_parameter}' is not a parameter of '{tool}'"));
        }
        Some(_) => {}
    }
    Some(Exit { tool: tool.to_owned(), id_parameter: id_parameter.to_owned() })
}

fn parse_lifetime(value: &Data, path: &str, problems: &mut Vec<String>) -> Option<Lifetime> {
    match text(get(value, "lifetime")) {
        Some("turn_bound") => {
            for key in ["expires", "at_fight_end", "out_of_combat"] {
                if get(value, key).is_some() {
                    problems.push(format!("{path}.{key} applies only to a spans_turns kind"));
                }
            }
            Some(Lifetime::TurnBound)
        }
        Some("spans_turns") => {
            let expires = texts(get(value, "expires")).filter(|rules| !rules.is_empty());
            if expires.is_none() {
                problems.push(format!("{path}.expires must list the rules that end it"));
            }
            let at_fight_end = match text(get(value, "at_fight_end")) {
                Some("carries_on") => Some(FightEnd::CarriesOn),
                Some("resolves_first") => Some(FightEnd::ResolvesFirst),
                Some("expires") => Some(FightEnd::Expires),
                Some("left_open") => Some(FightEnd::LeftOpen),
                _ => {
                    problems.push(format!(
                        "{path}.at_fight_end must be carries_on, resolves_first, expires or left_open"
                    ));
                    None
                }
            };
            let out_of_combat = match text(get(value, "out_of_combat")) {
                Some("continues") => Some(OutOfCombat::Continues),
                Some("resolves_at_once") => Some(OutOfCombat::ResolvesAtOnce),
                Some("not_opened") => Some(OutOfCombat::NotOpened),
                _ => {
                    problems.push(format!(
                        "{path}.out_of_combat must be continues, resolves_at_once or not_opened"
                    ));
                    None
                }
            };
            Some(Lifetime::SpansTurns {
                expires: expires?,
                at_fight_end: at_fight_end?,
                out_of_combat: out_of_combat?,
            })
        }
        _ => {
            problems.push(format!("{path}.lifetime must be turn_bound or spans_turns"));
            None
        }
    }
}

fn parse_kind(
    value: &Data,
    path: &str,
    tools: &[(Data, Data)],
    problems: &mut Vec<String>,
) -> Option<PendingKind> {
    if !matches!(value, Data::Dict(_)) {
        problems.push(format!("{path} must be a mapping"));
        return None;
    }
    let kind = text(get(value, "kind")).filter(|kind| identifier(kind));
    if kind.is_none() {
        problems.push(format!("{path}.kind must be a lower-case identifier"));
    }
    let collection = text(get(value, "collection")).filter(|path| collection_path(path));
    if collection.is_none() {
        problems.push(format!("{path}.collection must be a path from state. or combat."));
    }
    let id_field = match get(value, "id_field") {
        None | Some(Data::None) => None,
        Some(field) => {
            let field = text(Some(field)).filter(|field| identifier(field));
            if field.is_none() {
                problems.push(format!("{path}.id_field must be an identifier"));
            }
            field
        }
    };
    let kind_field = text(get(value, "kind_field")).filter(|field| identifier(field));
    if kind_field.is_none() {
        problems.push(format!("{path}.kind_field must be an identifier"));
    }
    let opened_by = texts(get(value, "opened_by")).filter(|names| !names.is_empty());
    match &opened_by {
        None => problems.push(format!("{path}.opened_by must list at least one tool")),
        Some(names) => {
            for name in names.iter().filter(|name| find_tool(tools, name).is_none()) {
                problems
                    .push(format!("{path}.opened_by names '{name}', which is not a tool of this runtime"));
            }
        }
    }
    let complete = match get(value, "complete") {
        Some(exit @ Data::Dict(_)) => parse_exit(exit, &format!("{path}.complete"), tools, problems),
        _ => {
            problems.push(format!("{path}.complete is required"));
            None
        }
    };
    let open_when = match get(value, "open_when") {
        None | Some(Data::None) => None,
        Some(open @ Data::Dict(_)) => {
            let field = text(get(open, "field")).filter(|field| identifier(field));
            let equals = text(get(open, "equals"));
            match (field, equals) {
                (Some(field), Some(equals)) => {
                    Some(OpenWhen { field: field.to_owned(), equals: equals.to_owned() })
                }
                _ => {
                    problems.push(format!("{path}.open_when needs an identifier field and a text value"));
                    None
                }
            }
        }
        Some(_) => {
            problems.push(format!("{path}.open_when needs an identifier field and a text value"));
            None
        }
    };
    let resolve = match get(value, "resolve") {
        None | Some(Data::None) => None,
        Some(exit @ Data::Dict(_)) => parse_exit(exit, &format!("{path}.resolve"), tools, problems),
        Some(_) => {
            problems.push(format!("{path}.resolve must be an exit"));
            None
        }
    };
    let reason = text(get(value, "no_abandon_reason")).map(str::trim).filter(|reason| !reason.is_empty());
    let abandon = match get(value, "abandon") {
        Some(exit @ Data::Dict(_)) => {
            if reason.is_some() {
                problems.push(format!("{path} has an abandon exit, so it needs no no_abandon_reason"));
            }
            parse_exit(exit, &format!("{path}.abandon"), tools, problems)
        }
        None | Some(Data::None) if reason.is_some() => None,
        _ => {
            problems.push(format!("{path} needs an abandon exit, or abandon: null with a no_abandon_reason"));
            None
        }
    };
    let lifetime = parse_lifetime(value, path, problems);
    Some(PendingKind {
        kind: kind?.to_owned(),
        collection: collection?.to_owned(),
        kind_field: kind_field?.to_owned(),
        opened_by: opened_by?,
        id_field: id_field.map(str::to_owned),
        open_when,
        complete: complete?,
        resolve,
        abandon,
        no_abandon_reason: reason.map(str::to_owned),
        lifetime: lifetime?,
    })
}

/// `boundaries.turn_start`: each a tool of the runtime and one of its inputs.
fn parse_turn_starts(
    value: Option<&Data>,
    tools: &[(Data, Data)],
    problems: &mut Vec<String>,
) -> Vec<TurnStart> {
    const PATH: &str = "action_guarantees.boundaries.turn_start";
    let items = match value {
        None | Some(Data::None) => return Vec::new(),
        Some(Data::List(items)) => items,
        Some(_) => {
            problems.push(format!("{PATH} must list {{tool, holder}} entries"));
            return Vec::new();
        }
    };
    let mut starts = Vec::new();
    for (index, item) in items.iter().enumerate() {
        let path = format!("{PATH}[{index}]");
        let pairs = match item {
            Data::Dict(pairs) => pairs,
            _ => {
                problems.push(format!("{path} needs a tool and a holder"));
                continue;
            }
        };
        for key in keys(pairs).iter().map(to_str) {
            if !["tool", "holder"].contains(&key.as_str()) {
                problems.push(format!("{path}.{key} is not a known key"));
            }
        }
        let (Some(tool), Some(holder)) = (text(get(item, "tool")), text(get(item, "holder"))) else {
            problems.push(format!("{path} needs a tool and a holder"));
            continue;
        };
        match find_tool(tools, tool) {
            None => problems.push(format!("{path}.tool '{tool}' is not a tool of this runtime")),
            Some(definition) if !parameter_names(definition).iter().any(|name| name == holder) => {
                problems.push(format!("{path}.holder '{holder}' is not a parameter of '{tool}'"));
            }
            Some(_) => {}
        }
        if starts.iter().any(|start: &TurnStart| start.tool == tool) {
            problems.push(format!("{path}.tool '{tool}' is named twice"));
            continue;
        }
        starts.push(TurnStart { tool: tool.to_owned(), holder: holder.to_owned() });
    }
    starts
}

fn parse(section: &Data, tools: &[(Data, Data)], problems: &mut Vec<String>) -> ActionGuarantees {
    let mut parsed = ActionGuarantees::default();
    let Data::Dict(pairs) = section else {
        if !matches!(section, Data::None) {
            problems.push("'action_guarantees' section must be a mapping or null".into());
        }
        return parsed;
    };
    for key in keys(pairs).iter().map(to_str) {
        if !["format", "facts", "boundaries", "pending"].contains(&key.as_str()) {
            problems.push(format!("action_guarantees.{key} is not a known key"));
        }
    }
    if get(section, "format") != Some(&Data::Int(FORMAT)) {
        problems.push(format!("action_guarantees.format must be {FORMAT}"));
    }
    match get(section, "facts") {
        None | Some(Data::None) => {}
        Some(facts) => {
            let tool = text(get(facts, "tool"));
            let supports = texts(get(facts, "supports"))
                .filter(|names| !names.is_empty() && names.iter().all(|name| identifier(name)));
            match tool {
                None => problems.push("action_guarantees.facts.tool is required".into()),
                Some(tool) if find_tool(tools, tool).is_none() => {
                    problems
                        .push(format!("action_guarantees.facts.tool '{tool}' is not a tool of this runtime"));
                }
                Some(_) => {}
            }
            if supports.is_none() {
                problems.push("action_guarantees.facts.supports must list the facts it measures".into());
            }
            if let (Some(tool), Some(supports)) = (tool, supports) {
                parsed.facts = Some(FactSource { tool: tool.to_owned(), supports });
            }
        }
    }
    match get(section, "boundaries") {
        None | Some(Data::None) => {}
        Some(boundaries @ Data::Dict(pairs)) => {
            for key in keys(pairs).iter().map(to_str) {
                if !["turn_start", "turn_end", "fight_end"].contains(&key.as_str()) {
                    problems.push(format!("action_guarantees.boundaries.{key} is not a known key"));
                }
            }
            for (key, slot) in [
                ("turn_end", &mut parsed.boundaries.turn_end),
                ("fight_end", &mut parsed.boundaries.fight_end),
            ] {
                match get(boundaries, key) {
                    None | Some(Data::None) => {}
                    value => match texts(value) {
                        Some(names) => {
                            for name in names.iter().filter(|name| find_tool(tools, name).is_none()) {
                                problems.push(format!(
                                    "action_guarantees.boundaries.{key} names '{name}', which is not a tool of this runtime"
                                ));
                            }
                            *slot = names;
                        }
                        None => problems.push(format!("action_guarantees.boundaries.{key} must list tools")),
                    },
                }
            }
            parsed.boundaries.turn_start = parse_turn_starts(get(boundaries, "turn_start"), tools, problems);
        }
        Some(_) => problems.push("action_guarantees.boundaries must be a mapping".into()),
    }
    match get(section, "pending") {
        None | Some(Data::None) => {}
        Some(Data::List(kinds)) => {
            for (index, value) in kinds.iter().enumerate() {
                let path = format!("action_guarantees.pending[{index}]");
                if let Some(kind) = parse_kind(value, &path, tools, problems) {
                    if parsed.pending.iter().any(|seen| seen.kind == kind.kind) {
                        problems.push(format!("{path}.kind '{}' is declared twice", kind.kind));
                    } else {
                        parsed.pending.push(kind);
                    }
                }
            }
        }
        Some(_) => problems.push("action_guarantees.pending must be a list".into()),
    }
    parsed
}

#[cfg(test)]
mod tests {
    use super::*;
    use sylvia_base::yaml;

    /// A resolved runtime's tools and its section, from YAML.
    fn runtime(yaml: &str) -> (Vec<(Data, Data)>, Data) {
        let data = yaml::safe_load(yaml).unwrap().to_data().unwrap().unwrap();
        let tools = match get(&data, "tools") {
            Some(Data::Dict(pairs)) => pairs.clone(),
            _ => Vec::new(),
        };
        (tools, get(&data, "action_guarantees").cloned().unwrap_or(Data::None))
    }

    const TOOLS: &str = "
tools:
  begin_cast: {parameters: [{name: caster, type: string}], effects: []}
  complete_pending: {parameters: [{name: pending_action_id, type: string}], effects: []}
  release_pending: {parameters: [{name: pending_action_id, type: string}], effects: []}
  measure_facts: {parameters: [], effects: []}
";

    #[test]
    fn a_complete_declaration_parses() {
        let (tools, section) = runtime(&format!(
            "{TOOLS}
action_guarantees:
  format: 1
  facts: {{tool: measure_facts, supports: [distance, sight]}}
  pending:
    - kind: spell_cast
      collection: state.pending_srd_actions
      kind_field: kind
      opened_by: [begin_cast]
      complete: {{tool: complete_pending, id_parameter: pending_action_id}}
      abandon: {{tool: release_pending, id_parameter: pending_action_id}}
      lifetime: turn_bound
    - kind: scene_fall
      collection: state.pending_srd_actions
      kind_field: kind
      opened_by: [begin_cast]
      complete: {{tool: complete_pending, id_parameter: pending_action_id}}
      abandon: null
      no_abandon_reason: a fall always lands
      lifetime: spans_turns
      expires: [it lands]
      at_fight_end: resolves_first
      out_of_combat: resolves_at_once
"
        ));
        assert_eq!(validate(&section, &tools), Vec::<String>::new());
        let parsed = ActionGuarantees::parse(&section, &tools).unwrap();
        assert_eq!(parsed.facts.as_ref().unwrap().supports, ["distance", "sight"]);
        assert_eq!(parsed.opened_by("begin_cast").count(), 2);
        assert_eq!(parsed.pending[0].lifetime, Lifetime::TurnBound);
        assert_eq!(parsed.pending[1].abandon, None);
        assert!(matches!(
            parsed.pending[1].lifetime,
            Lifetime::SpansTurns {
                at_fight_end: FightEnd::ResolvesFirst,
                out_of_combat: OutOfCombat::ResolvesAtOnce,
                ..
            }
        ));
    }

    #[test]
    fn no_section_declares_nothing() {
        let (tools, section) = runtime(TOOLS);
        assert_eq!(validate(&section, &tools), Vec::<String>::new());
        assert_eq!(ActionGuarantees::parse(&section, &tools).unwrap(), ActionGuarantees::default());
    }

    #[test]
    fn each_missing_or_wrong_part_is_reported() {
        let (tools, section) = runtime(&format!(
            "{TOOLS}
action_guarantees:
  format: 2
  extra: true
  facts: {{tool: nowhere, supports: []}}
  pending:
    - kind: spell_cast
      collection: state.pending_srd_actions
      kind_field: kind
      opened_by: [begin_cast, missing_tool]
      complete: {{tool: complete_pending, id_parameter: wrong_id}}
      lifetime: turn_bound
      at_fight_end: carries_on
    - kind: extended
      collection: state.pending_srd_actions
      kind_field: owner_kind
      opened_by: [begin_cast]
      complete: {{tool: complete_pending, id_parameter: pending_action_id}}
      abandon: {{tool: release_pending, id_parameter: pending_action_id}}
      lifetime: spans_turns
"
        ));
        let problems = validate(&section, &tools);
        for expected in [
            "action_guarantees.extra is not a known key",
            "action_guarantees.format must be 1",
            "action_guarantees.facts.tool 'nowhere' is not a tool of this runtime",
            "action_guarantees.facts.supports must list the facts it measures",
            "action_guarantees.pending[0].opened_by names 'missing_tool', which is not a tool of this runtime",
            "action_guarantees.pending[0].complete.id_parameter 'wrong_id' is not a parameter of 'complete_pending'",
            "action_guarantees.pending[0] needs an abandon exit, or abandon: null with a no_abandon_reason",
            "action_guarantees.pending[0].at_fight_end applies only to a spans_turns kind",
            "action_guarantees.pending[1].expires must list the rules that end it",
            "action_guarantees.pending[1].at_fight_end must be carries_on, resolves_first, expires or left_open",
            "action_guarantees.pending[1].out_of_combat must be continues, resolves_at_once or not_opened",
        ] {
            assert!(problems.iter().any(|problem| problem == expected), "missing {expected:?} in {problems:#?}");
        }
        assert_eq!(problems.len(), 11, "{problems:#?}");
        assert!(ActionGuarantees::parse(&section, &tools).is_err());
    }

    /// Ruleset validation reports the section's problems with the rest, and nothing for a
    /// runtime without one.
    #[test]
    fn ruleset_validation_runs_the_check() {
        let base = format!(
            "sylvia_gm_runtime: {{format: 1, state_namespace: test.ns}}
{TOOLS}"
        );
        let without = crate::ruleset::schema_validator::validate_ruleset(&base).unwrap();
        let with = crate::ruleset::schema_validator::validate_ruleset(&format!(
            "{base}action_guarantees: {{format: 1, pending: [{{kind: x}}]}}
"
        ))
        .unwrap();
        let added: Vec<&String> = with.iter().filter(|error| !without.contains(error)).collect();
        assert!(added.iter().any(|error| error.as_str()
            == "action_guarantees.pending[0].collection must be a path from state. or combat."));
        assert!(added.iter().all(|error| error.starts_with("action_guarantees.")), "{added:#?}");
        assert_eq!(with.len(), without.len() + added.len());
    }

    #[test]
    fn a_kind_is_declared_once() {
        let kind = "
    - kind: spell_cast
      collection: state.pending_srd_actions
      kind_field: kind
      opened_by: [begin_cast]
      complete: {tool: complete_pending, id_parameter: pending_action_id}
      abandon: {tool: release_pending, id_parameter: pending_action_id}
      lifetime: turn_bound";
        let (tools, section) =
            runtime(&format!("{TOOLS}\naction_guarantees:\n  format: 1\n  pending:{kind}{kind}\n"));
        assert_eq!(
            validate(&section, &tools),
            ["action_guarantees.pending[1].kind 'spell_cast' is declared twice"]
        );
    }

    const BOUNDARY_TOOLS: &str = "
  end_turn: {parameters: [], effects: []}
  end_fight: {parameters: [], effects: []}
  begin_retreat: {parameters: [{name: target_state, type: string}], effects: []}
  finish_retreat: {parameters: [{name: target_state, type: string}], effects: []}
";

    /// Boundaries, a one-object state with its `id_field`, and a separate boundary exit.
    #[test]
    fn boundaries_one_object_states_and_resolve_exits_parse() {
        let (tools, section) = runtime(&format!(
            "{TOOLS}{BOUNDARY_TOOLS}
action_guarantees:
  format: 1
  boundaries: {{turn_end: [end_turn], fight_end: [end_fight]}}
  pending:
    - kind: reaction_retreat
      collection: state.reaction_retreat
      kind_field: spell
      id_field: target
      open_when: {{field: stage, equals: moving}}
      opened_by: [begin_cast]
      complete: {{tool: begin_retreat, id_parameter: target_state}}
      resolve: {{tool: finish_retreat, id_parameter: target_state}}
      abandon: null
      no_abandon_reason: the spell compels it
      lifetime: turn_bound
    - kind: held_globe
      collection: combat.held_globes
      kind_field: kind
      opened_by: [begin_cast]
      complete: {{tool: complete_pending, id_parameter: pending_action_id}}
      abandon: {{tool: release_pending, id_parameter: pending_action_id}}
      lifetime: spans_turns
      expires: [one minute]
      at_fight_end: expires
      out_of_combat: continues
"
        ));
        assert_eq!(validate(&section, &tools), Vec::<String>::new());
        let parsed = ActionGuarantees::parse(&section, &tools).unwrap();
        assert_eq!(parsed.boundary("end_turn"), Some(Boundary::TurnEnd));
        assert_eq!(parsed.boundary("end_fight"), Some(Boundary::FightEnd));
        assert_eq!(parsed.boundary("begin_cast"), None);
        let (retreat, globe) = (&parsed.pending[0], &parsed.pending[1]);
        assert_eq!(retreat.id_field.as_deref(), Some("target"));
        assert_eq!(retreat.open_when, Some(OpenWhen { field: "stage".into(), equals: "moving".into() }));
        assert_eq!(globe.open_when, None);
        assert_eq!(retreat.boundary_exit().tool, "finish_retreat");
        assert_eq!(globe.boundary_exit().tool, "complete_pending");
        assert_eq!(retreat.at(Boundary::TurnEnd), Some(true));
        assert_eq!(globe.at(Boundary::TurnEnd), None);
        assert_eq!(globe.at(Boundary::FightEnd), Some(false));
    }

    #[test]
    fn wrong_boundaries_and_paths_are_reported() {
        let (tools, section) = runtime(&format!(
            "{TOOLS}{BOUNDARY_TOOLS}
action_guarantees:
  format: 1
  boundaries: {{turn_end: [missing_tool], later: [end_turn]}}
  pending:
    - kind: spell_cast
      collection: lasting_state.pending_srd_actions
      kind_field: kind
      id_field: 3
      open_when: {{field: status}}
      opened_by: [begin_cast]
      complete: {{tool: complete_pending, id_parameter: pending_action_id}}
      resolve: {{tool: finish_retreat, id_parameter: pending_action_id}}
      abandon: {{tool: release_pending, id_parameter: pending_action_id}}
      lifetime: turn_bound
"
        ));
        let problems = validate(&section, &tools);
        for expected in [
            "action_guarantees.boundaries.later is not a known key",
            "action_guarantees.boundaries.turn_end names 'missing_tool', which is not a tool of this runtime",
            "action_guarantees.pending[0].collection must be a path from state. or combat.",
            "action_guarantees.pending[0].id_field must be an identifier",
            "action_guarantees.pending[0].open_when needs an identifier field and a text value",
            "action_guarantees.pending[0].resolve.id_parameter 'pending_action_id' is not a parameter of 'finish_retreat'",
        ] {
            assert!(problems.iter().any(|problem| problem == expected), "missing {expected:?} in {problems:#?}");
        }
        assert_eq!(problems.len(), 6, "{problems:#?}");
    }

    /// The tools of the turn-start tests: one that begins a sailor's watch, one that ends it.
    const WATCH_TOOLS: &str = "
  stand_watch: {parameters: [{name: sailor, type: string}], effects: []}
  end_watch: {parameters: [], effects: []}
";

    /// A turn start names its tool and the input that says whose turn it is.
    #[test]
    fn a_turn_start_names_a_tool_and_one_of_its_inputs() {
        let (tools, section) = runtime(&format!(
            "{TOOLS}{WATCH_TOOLS}
action_guarantees:
  format: 1
  boundaries:
    turn_start: [{{tool: stand_watch, holder: sailor}}]
    fight_end: [end_watch]
"
        ));
        assert_eq!(validate(&section, &tools), Vec::<String>::new());
        let parsed = ActionGuarantees::parse(&section, &tools).unwrap();
        let start = TurnStart { tool: "stand_watch".into(), holder: "sailor".into() };
        assert_eq!(parsed.boundaries.turn_start, [start]);
        let (tools, section) = runtime(&format!(
            "{TOOLS}{WATCH_TOOLS}
action_guarantees:
  format: 1
  boundaries:
    turn_start:
      - {{tool: stand_watch, holder: captain}}
      - {{tool: missing_tool, holder: captain}}
      - {{tool: end_watch}}
      - {{tool: stand_watch, holder: sailor, when: always}}
"
        ));
        let problems = validate(&section, &tools);
        for expected in [
            "action_guarantees.boundaries.turn_start[0].holder 'captain' is not a parameter of 'stand_watch'",
            "action_guarantees.boundaries.turn_start[1].tool 'missing_tool' is not a tool of this runtime",
            "action_guarantees.boundaries.turn_start[2] needs a tool and a holder",
            "action_guarantees.boundaries.turn_start[3].when is not a known key",
            "action_guarantees.boundaries.turn_start[3].tool 'stand_watch' is named twice",
        ] {
            assert!(
                problems.iter().any(|problem| problem == expected),
                "missing {expected:?} in {problems:#?}"
            );
        }
        assert_eq!(problems.len(), 5, "{problems:#?}");
    }
}
