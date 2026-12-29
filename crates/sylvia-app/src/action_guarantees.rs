//! The host's action guarantees (docs/design/engine-actions.md, sections 5, 6 and 8), for a
//! Ruleset whose runtime declares `action_guarantees`
//! (`sylvia_engine::ruleset::action_guarantees`). A runtime that declares none runs each tool once.
//!
//! - **The completion dry run (section 5).** When a call opens a declared turn-bound pending state, the host
//!   runs that state's completion against a copy of the state the call leaves, with dice of its
//!   own, and throws the copy away. If the completion refuses, the call is refused with the
//!   completion's reason, and nothing is saved, so the Ruleset never accepts an action it will
//!   then fail to complete. A completion that stops to ask a player a mechanics choice counts as
//!   completing.
//! - **Undeclared openers (section 8).** A call that opens an entry in a declared collection but
//!   isn't declared as that kind's opener, or opens an entry of no declared kind, still runs; the
//!   outcome carries an `action_guarantee_gap` consequence for the admin audit, and the guarantee
//!   test fails on it.
//! - **Resolve first (section 6).** Before a declared turn-end or fight-end tool runs, each open
//!   state the boundary resolves is resolved by its boundary exit, last opened first, step by step
//!   until it is finished, and each state a fight end expires is ended by its abandon exit. One
//!   that can't be resolved is ended by its abandon exit if it has one. The boundary call's result
//!   lists each step (`resolved_first`), each with its own card, or with the Game Master's words
//!   when the player is shown none. A resolution that would need a player's choice refuses the
//!   boundary.
//! - **Resolve after.** A boundary call that itself opens a turn-bound state (a turn end that
//!   drops a creature into a fall) resolves it in the same call, by the same exit, so the next
//!   turn starts clean; the result lists each one (`resolved_after`). One that needs a player's
//!   choice, or whose exit refuses, can't refuse the boundary (it didn't exist before the call),
//!   so it stays open and the result names it (`left_open`, with its id, the reason, and whether it
//!   waits for the player's choice: only then is the player told, since a refused one may be a
//!   creature's that the player can't see).
//!
//! Every run goes through `PackageMechanic::run`: the same mechanic, state copies and dice as an
//! ordinary call. Its seed adds a salt naming the run, so the ordinary call's dice are unchanged.

use crate::package_mechanic::{MechanicFailure, PackageMechanic, Rolls, RunNotes, PART_NOT_WORKED_OUT};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::error::DomainError;
use sylvia_engine::ruleset::action_guarantees::{ActionGuarantees, Boundary, Exit, Lifetime, PendingKind};
use sylvia_engine::ruleset::character_building::{self, PICKS};

/// The most steps one open state takes at a boundary, and the most states one boundary finishes;
/// more means exits that never come to an end.
const MAX_STEPS: usize = 64;

/// The steps a boundary has taken, by the open state they finish.
#[derive(Default)]
struct Steps(Vec<(String, usize)>);

impl Steps {
    /// How many steps the state has taken.
    fn taken(&self, kind: &PendingKind, id: &Json) -> usize {
        let state = state_name(kind, id);
        self.0.iter().find(|(known, _)| *known == state).map_or(0, |(_, taken)| *taken)
    }

    /// Count one more, up to the most a boundary allows.
    fn take(&mut self, kind: &PendingKind, id: &Json) -> Result<(), MechanicFailure> {
        let state = state_name(kind, id);
        let place = self.0.iter().position(|(known, _)| *known == state).unwrap_or_else(|| {
            self.0.push((state.clone(), 0));
            self.0.len() - 1
        });
        self.0[place].1 += 1;
        if self.0[place].1 > MAX_STEPS || self.0.len() > MAX_STEPS {
            return Err(MechanicFailure::package_runtime(
                "Too many steps to finish what is open at one boundary",
                Some(state),
            ));
        }
        Ok(())
    }
}

/// The consequence kind of a guarantee gap.
pub const GAP: &str = "action_guarantee_gap";

/// Run `mechanic`'s tool against `context` with the runtime's guarantees. `notes` takes those of
/// the steps it resolves first and of the tool itself.
pub(crate) fn execute(
    mechanic: &PackageMechanic,
    context: &MechanicContext,
    notes: &mut RunNotes,
) -> Result<MechanicOutcome, MechanicFailure> {
    let name = mechanic.tool_name();
    let Some(guarantees) = mechanic.guarantees() else {
        return mechanic.run_noting(name, context, None, Rolls::Campaign, notes);
    };
    let mut working = context.clone();
    let mut resolved = Vec::new();
    let mut steps = Steps::default();
    if let Some(boundary) = guarantees.boundary(name) {
        resolve_open(mechanic, &guarantees, boundary, &mut working, &mut steps, &mut resolved, notes)?;
    }
    let outcome = mechanic.run_noting(name, &working, None, Rolls::Campaign, notes)?;
    let mut gaps = Vec::new();
    let mut after_boundary = Vec::new();
    let mut left_open = Vec::new();
    if outcome.choice.is_none() {
        let mut after = applied(mechanic.namespace(), &working, &outcome);
        let opens = opened(mechanic.namespace(), &guarantees, &working.state, &after.state, name, &mut gaps);
        for (kind, id) in &opens {
            // Only a turn-bound state must be completable now: one that spans turns completes
            // later, by its own rule (an extended cast's time, a held globe's throw).
            if kind.lifetime == Lifetime::TurnBound {
                dry_run(mechanic, kind, id, &after)?;
            }
        }
        if let Some(boundary) = guarantees.boundary(name) {
            let turn_bound = opens.into_iter().filter(|(kind, _)| kind.lifetime == Lifetime::TurnBound);
            let opened_here: Vec<Open<'_>> = turn_bound.collect();
            let later = &mut after_boundary;
            resolve_after(mechanic, boundary, opened_here, &mut after, &mut steps, later, &mut left_open)?;
        }
    }
    Ok(merged(resolved, outcome, after_boundary, left_open, gaps))
}

/// Resolve, last opened first, the turn-bound states a boundary call opened itself, by the same
/// exit resolve-first uses. One whose exit needs a player's choice or refuses stays open, named
/// in `left_open`; the package's own guards then ask for it before anything else.
fn resolve_after(
    mechanic: &PackageMechanic,
    boundary: Boundary,
    opened_here: Vec<Open<'_>>,
    after: &mut MechanicContext,
    steps: &mut Steps,
    resolved: &mut Vec<(String, MechanicOutcome)>,
    left_open: &mut Vec<Json>,
) -> Result<(), MechanicFailure> {
    let namespace = mechanic.namespace();
    for (kind, id) in opened_here.into_iter().rev() {
        if kind.at(boundary) != Some(true)
            || !open_of(namespace, kind, &after.state).iter().any(|(_, open)| *open == id)
        {
            continue;
        }
        let exit = kind.boundary_exit();
        let (reason, waits_for_choice) = loop {
            let context = exit_context(after, exit, &id);
            let salt = step_salt("after", kind, &id, steps.taken(kind, &id));
            match mechanic.run(&exit.tool, &context, Some(&salt), Rolls::Campaign) {
                Ok(outcome) if outcome.choice.is_some() => {
                    break (Some("It needs a player's choice; complete it next.".to_owned()), true);
                }
                Ok(outcome) => {
                    steps.take(kind, &id)?;
                    let open = take_step(namespace, kind, &id, exit, outcome, after, resolved)?;
                    if !open {
                        break (None, false);
                    }
                }
                Err(MechanicFailure::Rejected(error)) => break (Some(error.message().to_owned()), false),
                Err(other) => return Err(other),
            }
        };
        let Some(reason) = reason else { continue };
        let mut entry = JsonMap::new();
        entry.insert("kind".into(), kind.kind.as_str().into());
        entry.insert("id".into(), id.clone());
        entry.insert("exit".into(), exit.tool.as_str().into());
        entry.insert("reason".into(), reason.into());
        entry.insert("waits_for_choice".into(), waits_for_choice.into());
        left_open.push(Json::Object(entry));
    }
    Ok(())
}

/// Commit one step of an open state's exit to `working`, and whether the state is still open after
/// it. An action can take several: a hit saves its roll and waits for the target's Reaction before
/// its damage. A step that leaves the state open must have moved it on, or it would never finish.
fn take_step(
    namespace: &str,
    kind: &PendingKind,
    id: &Json,
    exit: &Exit,
    outcome: MechanicOutcome,
    working: &mut MechanicContext,
    resolved: &mut Vec<(String, MechanicOutcome)>,
) -> Result<bool, MechanicFailure> {
    let held = |context: &MechanicContext| {
        let entries = at_path(namespace, &context.state, &kind.collection)?;
        if kind.id_field.is_some() { Some(entries) } else { entries.get(id.as_str()?) }.cloned()
    };
    let before = held(working);
    *working = applied(namespace, working, &outcome);
    resolved.push((exit.tool.clone(), outcome));
    let open = open_of(namespace, kind, &working.state).iter().any(|(_, open)| open == id);
    if open && held(working) == before {
        return Err(MechanicFailure::package_runtime(
            "A boundary exit left its pending state open",
            Some(format!("{} {}", kind.kind, id)),
        ));
    }
    Ok(open)
}

/// The value at a collection path (`state.<field>...` or `combat.<field>...`) of a package's state.
fn at_path<'a>(namespace: &str, state: &'a JsonMap, path: &str) -> Option<&'a Json> {
    let mut parts = path.split('.');
    let root = parts.next()?;
    let mut value = state.get(&format!("{namespace}.{root}"))?;
    for part in parts {
        value = value.as_object()?.get(part)?;
    }
    Some(value)
}

/// One open state: its kind and id.
type Open<'a> = (&'a PendingKind, Json);

/// The open states of `kind` in `state`, in the order the collection holds them.
fn open_of<'a>(namespace: &str, kind: &'a PendingKind, state: &JsonMap) -> Vec<Open<'a>> {
    // An entry of the kind is open unless its `open_when` field says otherwise (a finished window
    // kept until the stack empties).
    let is_kind = |entry: &Json| {
        entry.get(&kind.kind_field).and_then(Json::as_str) == Some(kind.kind.as_str())
            && kind.open_when.as_ref().is_none_or(|open| {
                entry.get(&open.field).and_then(Json::as_str) == Some(open.equals.as_str())
            })
    };
    match (at_path(namespace, state, &kind.collection), &kind.id_field) {
        (Some(entry @ Json::Object(_)), Some(field)) if is_kind(entry) => {
            entry.get(field).filter(|id| !id.is_null()).map(|id| (kind, id.clone())).into_iter().collect()
        }
        (Some(Json::Object(entries)), None) => entries
            .iter()
            .filter(|(_, entry)| is_kind(entry))
            .map(|(id, _)| (kind, Json::String(id.clone())))
            .collect(),
        _ => Vec::new(),
    }
}

/// The states `tool` opened between `before` and `after`, for the dry run. A state opened by a
/// tool not declared as its opener, or an entry of no declared kind in a declared collection,
/// is a gap instead.
fn opened<'a>(
    namespace: &str,
    guarantees: &'a ActionGuarantees,
    before: &JsonMap,
    after: &JsonMap,
    tool: &str,
    gaps: &mut Vec<JsonMap>,
) -> Vec<Open<'a>> {
    let mut found = Vec::new();
    for kind in &guarantees.pending {
        let was = open_of(namespace, kind, before);
        for (kind, id) in open_of(namespace, kind, after) {
            if was.iter().any(|(_, known)| *known == id) {
                continue;
            }
            if kind.opened_by.iter().any(|opener| opener == tool) {
                found.push((kind, id));
            } else {
                gaps.push(gap(tool, &kind.kind, &id, "undeclared_opener"));
            }
        }
    }
    let mut collections: Vec<&str> = guarantees
        .pending
        .iter()
        .filter(|kind| kind.id_field.is_none())
        .map(|kind| kind.collection.as_str())
        .collect();
    collections.dedup();
    for collection in collections {
        let entries =
            |state: &JsonMap| at_path(namespace, state, collection).and_then(Json::as_object).cloned();
        let (was, now) = (entries(before).unwrap_or_default(), entries(after).unwrap_or_default());
        for (id, entry) in now.iter().filter(|(id, _)| !was.contains_key(*id)) {
            let declared = guarantees.pending.iter().any(|kind| {
                kind.collection == collection
                    && kind.id_field.is_none()
                    && entry.get(&kind.kind_field).and_then(Json::as_str) == Some(kind.kind.as_str())
            });
            if !declared {
                gaps.push(gap(tool, "", &Json::String(id.clone()), "undeclared_kind"));
            }
        }
    }
    found
}

fn gap(tool: &str, kind: &str, id: &Json, reason: &str) -> JsonMap {
    let mut consequence = JsonMap::new();
    consequence.insert("kind".into(), GAP.into());
    consequence.insert("tool".into(), tool.into());
    consequence.insert("pending_kind".into(), if kind.is_empty() { Json::Null } else { kind.into() });
    consequence.insert("pending_id".into(), id.clone());
    consequence.insert("reason".into(), reason.into());
    consequence
}

/// `context` with only the parameters an exit takes: the state's id.
fn exit_context(context: &MechanicContext, exit: &Exit, id: &Json) -> MechanicContext {
    let mut parameters = JsonMap::new();
    parameters.insert(exit.id_parameter.clone(), id.clone());
    MechanicContext { parameters, choice_resolution: None, ..context.clone() }
}

/// One open state: its kind and its id.
fn state_name(kind: &PendingKind, id: &Json) -> String {
    format!("{}:{}", kind.kind, sylvia_base::json::dumps(id, sylvia_base::json::Dump::CANONICAL))
}

fn salt(what: &str, kind: &PendingKind, id: &Json) -> String {
    format!("{what}:{}", state_name(kind, id))
}

/// A boundary's step of an open state, after `taken` others: each step has dice of its own.
fn step_salt(what: &str, kind: &PendingKind, id: &Json, taken: usize) -> String {
    format!("{}:{taken}", salt(what, kind, id))
}

/// The completion's dry run: a refusal refuses the opener with the completion's reason.
fn dry_run(
    mechanic: &PackageMechanic,
    kind: &PendingKind,
    id: &Json,
    after: &MechanicContext,
) -> Result<(), MechanicFailure> {
    let context = exit_context(after, &kind.complete, id);
    match mechanic.run(&kind.complete.tool, &context, Some(&salt("dry_run", kind, id)), Rolls::Isolated) {
        Ok(_) => Ok(()),
        Err(MechanicFailure::Failed { class, message, cause }) => Err(MechanicFailure::Failed {
            class,
            message: "Package mechanic execution failed".into(),
            cause: Some(format!(
                "the dry run of {} for its {}: {message}{}",
                kind.complete.tool,
                kind.kind,
                cause.map(|cause| format!(": {cause}")).unwrap_or_default()
            )),
        }),
        Err(other) => Err(other),
    }
}

fn rejected(reason: &str) -> MechanicFailure {
    match DomainError::ruleset_precondition_rejected(reason, &[]) {
        Ok(error) => MechanicFailure::Rejected(error),
        Err(error) => {
            MechanicFailure::Failed { class: "ValueError", message: error.message().into(), cause: None }
        }
    }
}

/// Resolve or end what `boundary` says about each open state, last opened first.
fn resolve_open(
    mechanic: &PackageMechanic,
    guarantees: &ActionGuarantees,
    boundary: Boundary,
    working: &mut MechanicContext,
    steps: &mut Steps,
    resolved: &mut Vec<(String, MechanicOutcome)>,
    notes: &mut RunNotes,
) -> Result<(), MechanicFailure> {
    let namespace = mechanic.namespace();
    let ends = match boundary {
        Boundary::TurnEnd => "the turn",
        Boundary::FightEnd => "the fight",
    };
    loop {
        let open: Vec<(Open<'_>, bool)> = guarantees
            .pending
            .iter()
            .filter_map(|kind| kind.at(boundary).map(|resolve| (kind, resolve)))
            .filter(|(kind, resolve)| *resolve || kind.abandon.is_some())
            .flat_map(|(kind, resolve)| {
                open_of(namespace, kind, &working.state).into_iter().map(move |open| (open, resolve))
            })
            .collect();
        if open.is_empty() {
            return Ok(());
        }
        // The last opened comes first. One waiting on another state is refused until that one is
        // finished, so each is tried before any is ended unresolved.
        let finishes =
            open.iter().rev().filter(|(_, resolve)| *resolve).map(|(open, _)| (open, open.0.boundary_exit()));
        let ends_it =
            open.iter().rev().filter_map(|(open, _)| open.0.abandon.as_ref().map(|exit| (open, exit)));
        let mut refusal = None;
        let mut moved = false;
        for ((kind, id), exit) in finishes.chain(ends_it) {
            let context = exit_context(working, exit, id);
            let salt = step_salt("boundary", kind, id, steps.taken(kind, id));
            match mechanic.run_noting(&exit.tool, &context, Some(&salt), Rolls::Campaign, notes) {
                Ok(outcome) if outcome.choice.is_some() => {
                    return Err(rejected(&format!(
                        "The open {} needs a player's choice before {ends} can end; resolve it first.",
                        kind.kind
                    )));
                }
                Ok(outcome) => {
                    steps.take(kind, id)?;
                    take_step(namespace, kind, id, exit, outcome, working, resolved)?;
                    moved = true;
                    break;
                }
                Err(MechanicFailure::Rejected(error)) => {
                    refusal.get_or_insert(MechanicFailure::Rejected(error));
                }
                Err(other) => return Err(other),
            }
        }
        if !moved {
            return Err(refusal.expect("an exit ran and refused"));
        }
    }
}

/// `context` after `outcome`: its state roots and participants' data replaced as the outcome
/// commits them.
pub(crate) fn applied(
    namespace: &str,
    context: &MechanicContext,
    outcome: &MechanicOutcome,
) -> MechanicContext {
    let mut next = context.clone();
    for mutation in &outcome.mutations {
        let key = if mutation.namespace == namespace {
            format!("{namespace}.{}", mutation.key)
        } else {
            format!("{}.{}", mutation.namespace, mutation.key)
        };
        next.state.insert(key, mutation.value.clone());
    }
    for mutation in &outcome.participant_mutations {
        if let Some(Json::Object(participant)) = next.participants.get_mut(&mutation.participant_id) {
            participant.insert("data".into(), Json::Object(mutation.data.clone()));
        }
    }
    next
}

/// The boundary's resolutions, the call's own outcome and the resolutions after it, as one
/// outcome: each state root and participant as last written, every consequence, and the
/// resolutions listed in the result (`resolved_first`, `resolved_after`, `left_open`).
fn merged(
    resolved: Vec<(String, MechanicOutcome)>,
    outcome: MechanicOutcome,
    after: Vec<(String, MechanicOutcome)>,
    left_open: Vec<Json>,
    gaps: Vec<JsonMap>,
) -> MechanicOutcome {
    if resolved.is_empty() && after.is_empty() && left_open.is_empty() && gaps.is_empty() {
        return outcome;
    }
    let mut merged = MechanicOutcome {
        result: outcome.result.clone(),
        choice: outcome.choice.clone(),
        ..Default::default()
    };
    let (mut first, mut later) = (Vec::new(), Vec::new());
    let steps = resolved
        .iter()
        .map(|(tool, step)| (Some(tool), step, true))
        .chain(std::iter::once((None, &outcome, false)))
        .chain(after.iter().map(|(tool, step)| (Some(tool), step, false)));
    for (tool, step, before) in steps {
        for mutation in &step.mutations {
            merged
                .mutations
                .retain(|known| !(known.namespace == mutation.namespace && known.key == mutation.key));
            merged.mutations.push(mutation.clone());
        }
        for mutation in &step.participant_mutations {
            merged.participant_mutations.retain(|known| known.participant_id != mutation.participant_id);
            merged.participant_mutations.push(mutation.clone());
        }
        merged.consequences.extend(step.consequences.iter().cloned());
        if let Some(words) = step.result.get(PART_NOT_WORKED_OUT) {
            merged.result.insert(PART_NOT_WORKED_OUT.into(), words.clone());
        }
        if let Some(tool) = tool {
            let mut entry = JsonMap::new();
            entry.insert("tool".into(), tool.as_str().into());
            let card = step.result.get("result_card").cloned().unwrap_or(Json::Null);
            // A step the player isn't shown still tells the Game Master what it did.
            if let (Json::Null, Some(words)) = (&card, step.result.get("narrative_directives")) {
                if words.as_array().is_some_and(|words| !words.is_empty()) {
                    entry.insert("narrative_directives".into(), words.clone());
                }
            }
            entry.insert("result_card".into(), card);
            if before { &mut first } else { &mut later }.push(Json::Object(entry));
        }
    }
    merged.consequences.extend(gaps);
    for (key, listed) in [("resolved_first", first), ("resolved_after", later), ("left_open", left_open)] {
        if !listed.is_empty() {
            merged.result.insert(key.into(), Json::Array(listed));
        }
    }
    merged
}

/// One side of a fact: the value of the input it names. A side naming several inputs takes the one
/// the call gives; when the call gives more than one, the names it gave (`Err`).
fn fact_side(fact: &JsonMap, key: &str, parameters: &JsonMap) -> Result<Json, Vec<String>> {
    let given = |input: &str| parameters.get(input).filter(|value| !value.is_null());
    match fact.get(key) {
        Some(Json::String(input)) => Ok(given(input).cloned().unwrap_or(Json::Null)),
        Some(Json::Array(inputs)) => {
            let present: Vec<&str> =
                inputs.iter().filter_map(Json::as_str).filter(|input| given(input).is_some()).collect();
            match present.as_slice() {
                [] => Ok(Json::Null),
                [one] => Ok(given(one).cloned().unwrap_or(Json::Null)),
                many => Err(many.iter().map(|input| (*input).to_owned()).collect()),
            }
        }
        _ => Ok(Json::Null),
    }
}

/// The facts a call's inputs declare (`x-sylvia-gm-fact`, section 4 of the design), measured
/// before the call runs: each measured value replaces whatever the model gave, and is listed in
/// `derived_facts` with any value it overrode. A fact that can't be measured keeps the model's
/// value; if the model gave none and the input is required, the call is refused, naming the
/// input and the measuring tool's reason. Without the runtime's `facts` tool, or without fact
/// inputs, the parameters are unchanged.
pub fn measure_facts(
    mechanic: &PackageMechanic,
    schema: &JsonMap,
    context: &MechanicContext,
) -> Result<(JsonMap, Vec<Json>), MechanicFailure> {
    let mut parameters = context.parameters.clone();
    let Some(Json::Object(properties)) = schema.get("properties") else {
        return Ok((parameters, Vec::new()));
    };
    let facts: Vec<(&String, &JsonMap)> = properties
        .iter()
        .filter_map(|(name, child)| match child.get("x-sylvia-gm-fact") {
            Some(Json::Object(fact)) => Some((name, fact)),
            _ => None,
        })
        .collect();
    let tool = mechanic
        .guarantees()
        .and_then(|guarantees| guarantees.facts.as_ref().map(|facts| facts.tool.clone()));
    let (Some(tool), false) = (tool, facts.is_empty()) else { return Ok((parameters, Vec::new())) };
    // A fact whose side names several inputs and the call gives more than one of them is not
    // measured: Sylvia doesn't pick one silently (the GM's value stands).
    let mut ambiguous: Vec<(&String, Vec<String>)> = Vec::new();
    let mut requests: Vec<Json> = Vec::new();
    for (name, fact) in &facts {
        match (fact_side(fact, "from", &parameters), fact_side(fact, "to", &parameters)) {
            (Ok(from), Ok(to)) => {
                let mut request = JsonMap::new();
                request.insert("input".into(), name.as_str().into());
                request.insert("fact".into(), fact.get("fact").cloned().unwrap_or(Json::Null));
                request.insert("from".into(), from);
                request.insert("to".into(), to);
                request.insert("aggregate".into(), fact.get("aggregate").cloned().unwrap_or(Json::Null));
                requests.push(Json::Object(request));
            }
            (Err(given), _) | (_, Err(given)) => ambiguous.push((*name, given)),
        }
    }
    let mut asked = JsonMap::new();
    asked.insert("requests".into(), Json::Array(requests));
    let measuring = MechanicContext { parameters: asked, choice_resolution: None, ..context.clone() };
    // A measuring tool that fails measures nothing, but never silently: each fact it was asked
    // for says so (`measurement_failed`, with a model-safe reason), the GM's values stand, and a
    // required fact the GM didn't give is refused.
    let (answers, failed): (Vec<Json>, Option<String>) =
        match mechanic.run(&tool, &measuring, Some("facts"), Rolls::Isolated) {
            Ok(outcome) => (
                outcome
                    .result
                    .get("context")
                    .and_then(|context| context.get("facts"))
                    .and_then(Json::as_array)
                    .cloned()
                    .unwrap_or_default(),
                None,
            ),
            Err(MechanicFailure::Rejected(error)) => (Vec::new(), Some(error.message().to_owned())),
            Err(_) => (Vec::new(), Some("the Ruleset's measuring tool failed".to_owned())),
        };
    let required: Vec<&str> = match schema.get("required") {
        Some(Json::Array(names)) => names.iter().filter_map(Json::as_str).collect(),
        _ => Vec::new(),
    };
    let mut derived = Vec::new();
    for (name, _) in &facts {
        if let Some((_, given)) = ambiguous.iter().find(|(known, _)| known == name) {
            let mut entry = JsonMap::new();
            entry.insert("input".into(), name.as_str().into());
            entry.insert("not_measured".into(), "ambiguous".into());
            entry.insert("inputs".into(), given.iter().map(|input| Json::from(input.as_str())).collect());
            derived.push(Json::Object(entry));
            let supplied = parameters.get(name.as_str()).is_some_and(|value| !value.is_null());
            if !supplied && required.contains(&name.as_str()) {
                return Err(rejected(&format!(
                    "Sylvia can't measure input '{name}' (the call gives more than one of {}); give it.",
                    given.join(", ")
                )));
            }
            continue;
        }
        if let Some(reason) = &failed {
            let mut entry = JsonMap::new();
            entry.insert("input".into(), name.as_str().into());
            entry.insert("not_measured".into(), "measurement_failed".into());
            entry.insert("reason".into(), reason.as_str().into());
            derived.push(Json::Object(entry));
            let supplied = parameters.get(name.as_str()).is_some_and(|value| !value.is_null());
            if !supplied && required.contains(&name.as_str()) {
                return Err(rejected(&format!(
                    "Sylvia can't measure input '{name}' ({}); give it.",
                    reason.trim().trim_end_matches('.')
                )));
            }
            continue;
        }
        let answer =
            answers.iter().find(|answer| answer.get("input").and_then(Json::as_str) == Some(name.as_str()));
        let value = answer.and_then(|answer| answer.get("value")).filter(|value| !value.is_null());
        let given = parameters.get(name.as_str()).filter(|value| !value.is_null()).cloned();
        match value {
            Some(value) => {
                let mut entry = JsonMap::new();
                entry.insert("input".into(), name.as_str().into());
                entry.insert("value".into(), value.clone());
                if let Some(given) = given.filter(|given| given != value) {
                    entry.insert("given".into(), given);
                }
                // Where the value came from: the measuring tool's own word ("map", "record"),
                // or "measured".
                let source = answer
                    .and_then(|answer| answer.get("source"))
                    .and_then(Json::as_str)
                    .filter(|source| !source.trim().is_empty())
                    .unwrap_or("measured");
                entry.insert("source".into(), source.into());
                derived.push(Json::Object(entry));
                parameters.insert((*name).clone(), value.clone());
            }
            None if given.is_none() && required.contains(&name.as_str()) => {
                let why = answer
                    .and_then(|answer| answer.get("reason"))
                    .and_then(Json::as_str)
                    .filter(|reason| !reason.trim().is_empty())
                    .unwrap_or("it can't be measured here");
                return Err(rejected(&format!(
                    "Sylvia can't measure input '{name}' ({}); give it.",
                    why.trim().trim_end_matches('.')
                )));
            }
            None => {}
        }
    }
    Ok((parameters, derived))
}

/// The package half of the build-time check (section 8 of the design): every problem with a
/// package whose runtime declares `action_guarantees`, against its public tools' input schemas.
/// A runtime without the section has none. The runtime half (the section itself) is checked
/// with the rest of the Ruleset.
pub fn package_problems(
    package_id: &str,
    tools: &[sylvia_domain::package_library::ToolDeclaration],
    runtime_bytes: &[u8],
) -> Vec<String> {
    package_problems_at(package_id, tools, runtime_bytes).into_iter().map(|problem| problem.message).collect()
}

/// One of [`package_problems`], with where it is: a public input's schema in the package record,
/// or an exit or boundary in the runtime's `action_guarantees` section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageProblem {
    /// `package-record.json` or `runtime/ruleset.yaml`.
    pub file: &'static str,
    pub path: String,
    pub message: String,
}

/// [`package_problems`] with the file and path of each.
pub fn package_problems_at(
    package_id: &str,
    tools: &[sylvia_domain::package_library::ToolDeclaration],
    runtime_bytes: &[u8],
) -> Vec<PackageProblem> {
    let Ok(runtime) = crate::package_runtime::parse_runtime(package_id, runtime_bytes) else {
        return Vec::new();
    };
    let Some(section) = runtime
        .section("action_guarantees")
        .filter(|section| !matches!(section, sylvia_base::yaml::Data::None))
    else {
        return Vec::new();
    };
    let runtime_tools = runtime.authored_tools();
    let Ok(guarantees) = ActionGuarantees::parse(section, runtime_tools) else { return Vec::new() };
    let mut problems: Vec<PackageProblem> = Vec::new();
    let record = |path: String, message: String| PackageProblem {
        file: crate::ruleset_check::PACKAGE_RECORD_PATH,
        path,
        message,
    };
    let runtime_at = |path: String, message: String| PackageProblem {
        file: crate::package_runtime::PACKAGE_RUNTIME_PATH,
        path,
        message,
    };
    let public = |name: &str| tools.iter().any(|tool| tool.name == name);
    let card_actions = runtime
        .section(character_building::SECTION)
        .map(character_building::flow_actions)
        .unwrap_or_default();
    for (index, tool) in tools.iter().enumerate() {
        let Some(Json::Object(properties)) = tool.input_schema.get("properties") else { continue };
        for (name, child) in properties {
            let Json::Object(child) = child else { continue };
            let label = format!("{}.{name}", tool.name);
            let at = format!("$.tools[{index}].input_schema.properties.{name}");
            let hidden = child.get("x-sylvia-gm-model-hidden") == Some(&Json::Bool(true))
                || child.get("x-sylvia-gm-derived").is_some_and(|value| !value.is_null());
            if hidden {
                continue;
            }
            match (child.get("x-sylvia-gm-fact"), child.get("x-sylvia-gm-role")) {
                (Some(Json::Object(fact)), _) => {
                    let measured = fact.get("fact").and_then(Json::as_str).unwrap_or_default();
                    match &guarantees.facts {
                        None => problems.push(record(
                            at.clone(),
                            format!("{label} is a fact, but the runtime declares no facts tool"),
                        )),
                        Some(facts) if !facts.supports.iter().any(|supported| supported == measured) => {
                            problems.push(record(
                                at.clone(),
                                format!(
                                    "{label} is the fact '{measured}', which the facts tool doesn't list"
                                ),
                            ));
                        }
                        Some(_) => {}
                    }
                    if let Some(aggregate) = fact.get("aggregate").filter(|value| !value.is_null()) {
                        if !matches!(aggregate.as_str(), Some("max" | "min" | "all" | "any" | "filter")) {
                            problems.push(record(
                                at.clone(),
                                format!(
                                    "{label}'s fact aggregate {aggregate} isn't max, min, all, any or filter"
                                ),
                            ));
                        }
                    }
                    for side in ["from", "to"] {
                        // A side names one input, or several of which a call gives one.
                        let named: Vec<&str> = match fact.get(side) {
                            Some(Json::String(input)) => vec![input.as_str()],
                            Some(Json::Array(inputs)) => inputs.iter().filter_map(Json::as_str).collect(),
                            _ => Vec::new(),
                        };
                        for input in named.into_iter().filter(|input| !properties.contains_key(*input)) {
                            problems.push(record(
                                at.clone(),
                                format!("{label}'s fact {side} '{input}' is not an input of {}", tool.name),
                            ));
                        }
                    }
                }
                (None, Some(_)) => {}
                _ => problems.push(record(
                    at.clone(),
                    format!(
                        "{label} has no role: mark it x-sylvia-gm-fact, or x-sylvia-gm-role choice or ruling"
                    ),
                )),
            }
            let object = Json::from("object");
            let bare =
                |schema: &JsonMap| schema.get("type") == Some(&object) && !schema.contains_key("properties");
            let items_bare = child.get("items").and_then(Json::as_object).is_some_and(&bare);
            // The engine checks a card's answers against the choices on offer, and says what each allows.
            let checked_answers =
                name == PICKS && card_actions.iter().any(|(_, action)| *action == tool.name);
            if !checked_answers && (bare(child) || items_bare) {
                problems.push(record(at.clone(), format!("{label} is a bare object; give its shape")));
            }
        }
    }
    let exits = guarantees.pending.iter().enumerate().flat_map(|(index, kind)| {
        [
            ("complete", Some(&kind.complete)),
            ("abandon", kind.abandon.as_ref()),
            ("resolve", kind.resolve.as_ref()),
        ]
        .into_iter()
        .filter_map(move |(key, exit)| exit.map(|exit| (index, kind, key, exit)))
    });
    for (index, kind, key, exit) in exits {
        if !public(&exit.tool) {
            problems.push(runtime_at(
                format!("$.action_guarantees.pending[{index}].{key}.tool"),
                format!("the {} exit {} is not a public tool", kind.kind, exit.tool),
            ));
        }
    }
    let boundaries =
        [("turn_end", &guarantees.boundaries.turn_end), ("fight_end", &guarantees.boundaries.fight_end)];
    for (key, names) in boundaries {
        for (index, tool) in names.iter().enumerate() {
            if !public(tool) {
                problems.push(runtime_at(
                    format!("$.action_guarantees.boundaries.{key}[{index}]"),
                    format!("the boundary tool {tool} is not a public tool"),
                ));
            }
        }
    }
    problems
}
