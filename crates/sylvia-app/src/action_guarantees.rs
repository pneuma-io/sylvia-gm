//! The host's action guarantees (docs/design/engine-actions.md, sections 5, 6 and 8), for a
//! Ruleset whose runtime declares `action_guarantees`
//! (`sylvia_engine::ruleset::action_guarantees`). A runtime that declares none runs each tool once,
//! exactly as before.
//!
//! - **The completion dry run (section 5).** When a call opens a declared pending state, the host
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
//!   state the boundary resolves is resolved by its boundary exit, last opened first, and each
//!   state a fight end expires is ended by its abandon exit. One that can't be resolved is ended
//!   by its abandon exit if it has one. The boundary call's result lists each resolution
//!   (`resolved_first`). A resolution that would need a player's choice refuses the boundary.
//!
//! Every run goes through [`PackageMechanic::run`]: the same mechanic, state copies and dice as an
//! ordinary call. Its seed adds a salt naming the run, so the ordinary call's dice are unchanged.

use crate::package_mechanic::{MechanicFailure, PackageMechanic};
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{MechanicContext, MechanicOutcome};
use sylvia_domain::error::DomainError;
use sylvia_engine::ruleset::action_guarantees::{ActionGuarantees, Boundary, Exit, PendingKind};

/// The most states one boundary resolves; more means a boundary exit that leaves its state open.
const MAX_RESOLUTIONS: usize = 32;

/// The consequence kind of a guarantee gap.
pub const GAP: &str = "action_guarantee_gap";

/// Run `mechanic`'s tool against `context` with the runtime's guarantees.
pub(crate) fn execute(
    mechanic: &PackageMechanic,
    context: &MechanicContext,
) -> Result<MechanicOutcome, MechanicFailure> {
    let name = mechanic.tool_name();
    let Some(guarantees) = mechanic.guarantees() else { return mechanic.run(name, context, None) };
    let mut working = context.clone();
    let mut resolved = Vec::new();
    if let Some(boundary) = guarantees.boundary(name) {
        resolve_open(mechanic, &guarantees, boundary, &mut working, &mut resolved)?;
    }
    let outcome = mechanic.run(name, &working, None)?;
    let mut gaps = Vec::new();
    if outcome.choice.is_none() {
        let after = applied(mechanic.namespace(), &working, &outcome);
        for (kind, id) in
            opened(mechanic.namespace(), &guarantees, &working.state, &after.state, name, &mut gaps)
        {
            dry_run(mechanic, kind, &id, &after)?;
        }
    }
    Ok(merged(resolved, outcome, gaps))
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
    let is_kind =
        |entry: &Json| entry.get(&kind.kind_field).and_then(Json::as_str) == Some(kind.kind.as_str());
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

fn salt(what: &str, kind: &PendingKind, id: &Json) -> String {
    format!("{what}:{}:{}", kind.kind, sylvia_base::pyjson::dumps(id, sylvia_base::pyjson::Dump::CANONICAL))
}

/// The completion's dry run: a refusal refuses the opener with the completion's reason.
fn dry_run(
    mechanic: &PackageMechanic,
    kind: &PendingKind,
    id: &Json,
    after: &MechanicContext,
) -> Result<(), MechanicFailure> {
    let context = exit_context(after, &kind.complete, id);
    match mechanic.run(&kind.complete.tool, &context, Some(&salt("dry_run", kind, id))) {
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
    resolved: &mut Vec<(String, MechanicOutcome)>,
) -> Result<(), MechanicFailure> {
    let namespace = mechanic.namespace();
    let ends = match boundary {
        Boundary::TurnEnd => "the turn",
        Boundary::FightEnd => "the fight",
    };
    for _ in 0..MAX_RESOLUTIONS {
        let open: Vec<(Open<'_>, bool)> = guarantees
            .pending
            .iter()
            .filter_map(|kind| kind.at(boundary).map(|resolve| (kind, resolve)))
            .filter(|(kind, resolve)| *resolve || kind.abandon.is_some())
            .flat_map(|(kind, resolve)| {
                open_of(namespace, kind, &working.state).into_iter().map(move |open| (open, resolve))
            })
            .collect();
        let Some(((kind, id), resolve)) = open.last().cloned() else { return Ok(()) };
        let mut exits: Vec<&Exit> = Vec::new();
        if resolve {
            exits.push(kind.boundary_exit());
        }
        exits.extend(kind.abandon.as_ref());
        let mut refusal = None;
        let mut done = false;
        for exit in exits {
            let context = exit_context(working, exit, &id);
            match mechanic.run(&exit.tool, &context, Some(&salt("boundary", kind, &id))) {
                Ok(outcome) if outcome.choice.is_some() => {
                    return Err(rejected(&format!(
                        "The open {} needs a player's choice before {ends} can end; resolve it first.",
                        kind.kind
                    )));
                }
                Ok(outcome) => {
                    *working = applied(namespace, working, &outcome);
                    resolved.push((exit.tool.clone(), outcome));
                    done = true;
                    break;
                }
                Err(MechanicFailure::Rejected(error)) => {
                    refusal.get_or_insert(MechanicFailure::Rejected(error));
                }
                Err(other) => return Err(other),
            }
        }
        if !done {
            return Err(refusal.expect("an exit ran and refused"));
        }
        if open_of(namespace, kind, &working.state).iter().any(|(_, open)| *open == id) {
            return Err(MechanicFailure::package_runtime(
                "A boundary exit left its pending state open",
                Some(format!("{} {}", kind.kind, id)),
            ));
        }
    }
    Err(MechanicFailure::package_runtime("Too many pending states to resolve at one boundary", None))
}

/// `context` after `outcome`: its state roots and participants' data replaced as the outcome
/// commits them.
fn applied(namespace: &str, context: &MechanicContext, outcome: &MechanicOutcome) -> MechanicContext {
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

/// The boundary's resolutions and the call's own outcome, as one outcome: each state root and
/// participant as last written, every consequence, and the resolutions listed in the result.
fn merged(
    resolved: Vec<(String, MechanicOutcome)>,
    outcome: MechanicOutcome,
    gaps: Vec<JsonMap>,
) -> MechanicOutcome {
    if resolved.is_empty() && gaps.is_empty() {
        return outcome;
    }
    let mut merged = MechanicOutcome {
        result: outcome.result.clone(),
        choice: outcome.choice.clone(),
        ..Default::default()
    };
    let mut listed = Vec::new();
    for (tool, step) in
        resolved.iter().map(|(tool, step)| (tool, step)).chain(std::iter::once((&String::new(), &outcome)))
    {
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
        if !tool.is_empty() {
            let mut entry = JsonMap::new();
            entry.insert("tool".into(), tool.as_str().into());
            entry.insert("result_card".into(), step.result.get("result_card").cloned().unwrap_or(Json::Null));
            listed.push(Json::Object(entry));
        }
    }
    merged.consequences.extend(gaps);
    if !listed.is_empty() {
        merged.result.insert("resolved_first".into(), Json::Array(listed));
    }
    merged
}
