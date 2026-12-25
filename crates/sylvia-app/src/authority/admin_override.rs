//! A GM admin override (`gm_admin_override`): an out-of-rules change the GM makes on purpose, with
//! a reason, shown to the player as a labelled card (`docs/design/gm-admin-overrides.md`).
//!
//! Under the session's campaign work and the campaign's owner lane, on the store thread: the
//! open TURN, each path resolved against the GM's state view, the checks in the design note's
//! order (the value is there, not engine-private, the same type, the Ruleset's declared state
//! schema), then one commit with the card. Ruleset-owned values are saved as an action under the
//! Ruleset that owns them, with any record changes in its transaction; record changes alone are
//! saved as a continuity batch. A refusal changes nothing and saves only its refused card.

use super::actions::ActionError;
use crate::common::rejected;
use std::collections::{BTreeMap, BTreeSet};
use sylvia_base::hash::sha256_hex;
use sylvia_base::Json;
use sylvia_domain::admin_override::{
    field_words, value_words, AdminChange, AdminOverride, AdminOverrideEntry, ChangeLine, OverrideOutcome,
    SetValue, ADMIN_OVERRIDE_TOOL_NAME, REASON_MAX_CHARS, RECORD_ATTRIBUTES, RECORD_ROOT, RULESET_VALUES,
    STATE_ROOT,
};
use sylvia_domain::authority::{
    owned_payload, ActionStatus, CampaignContinuityCommand, MechanicOutcome, StateMutation, WriterRole,
};
use sylvia_domain::session::{LabelledEntry, LabelledEntryContent};
use sylvia_domain::DomainError;
use sylvia_store::admin_overrides::{SessionEntry, StateEntry};
use sylvia_store::{AuthorityStore, StoreError, StoreHandle};

/// One `gm_admin_override` call from a DM session.
#[derive(Debug, Clone, PartialEq)]
pub struct AdminOverrideRequest {
    pub session_id: String,
    /// The provider's id for the tool call, so a retried call is the same override.
    pub call_id: String,
    pub arguments: AdminOverride,
}

/// The override applied or refused. A refusal is saved as its refused card and is not an error
/// here: the caller tells the GM.
pub async fn admin_override(
    store: &StoreHandle,
    owner_id: &str,
    request: &AdminOverrideRequest,
) -> Result<AdminOverrideEntry, ActionError> {
    let _operation = store.operation()?;
    let _work = store.session_campaign_work(&request.session_id).await?;
    let session_id = request.session_id.clone();
    let campaign_id = store
        .call(move |store| {
            let context = store.session_context(&session_id)?;
            let session = &context.session;
            match session.campaign_id() {
                Some(campaign) if session.role() == WriterRole::Dm => Ok(campaign.to_owned()),
                _ => Err(rejected("Admin overrides belong to a campaign's GM session")),
            }
        })
        .await?;
    let _lane = store.lanes().owner.acquire_reentrant(&campaign_id).await;
    let (owned, owner) = (request.clone(), owner_id.to_owned());
    store.call(move |store| Ok(run(store, &owner, &campaign_id, &owned))).await?
}

/// A refusal in the GM's words, or a failure to pass on unchanged.
enum Stop {
    Refused(String),
    Failed(ActionError),
}

impl From<StoreError> for Stop {
    fn from(error: StoreError) -> Self {
        Self::Failed(error.into())
    }
}

impl From<DomainError> for Stop {
    fn from(error: DomainError) -> Self {
        Self::Failed(error.into())
    }
}

fn refuse<T>(message: impl Into<String>) -> Result<T, Stop> {
    Err(Stop::Refused(message.into()))
}

/// The override on the store thread: decided, then committed with its card or refused with its
/// refused card.
fn run(
    store: &AuthorityStore,
    owner_id: &str,
    campaign_id: &str,
    request: &AdminOverrideRequest,
) -> Result<AdminOverrideEntry, ActionError> {
    let arguments = &request.arguments;
    let identity = sha256_hex(
        serde_json::to_vec(&serde_json::json!({
            "session_id": request.session_id,
            "call_id": request.call_id,
            "arguments": arguments,
        }))
        .unwrap_or_default(),
    );
    let short = &identity[..24];
    let message_id = format!("admin-override-{short}");
    // The card is saved with the change, so a saved card means this call already ran: a retried
    // call answers with it and changes nothing more.
    let saved = store.session_context(&request.session_id)?.messages.into_iter().find_map(|message| {
        (message.message_id() == message_id)
            .then(|| LabelledEntryContent::read(&Json::from(message.content().clone())))
            .flatten()
    });
    if let Some(LabelledEntryContent { entry: LabelledEntry::AdminOverride(entry), .. }) = saved {
        return Ok(entry);
    }
    let reason = arguments.reason.trim().to_owned();
    let mut entry = AdminOverrideEntry {
        reason_kind: arguments.reason_kind,
        reason: reason.clone(),
        outcome: OverrideOutcome::Applied,
        changes: Vec::new(),
        refusal: None,
        action_id: None,
        campaign_revision: None,
    };
    match apply(store, owner_id, campaign_id, request, &reason, short, &message_id, &mut entry) {
        Ok(()) => Ok(entry),
        Err(Stop::Failed(error)) => Err(error),
        Err(Stop::Refused(refusal)) => {
            entry.outcome = OverrideOutcome::Refused;
            entry.changes.clear();
            entry.refusal = Some(refusal);
            entry.action_id = None;
            entry.campaign_revision = None;
            let content = LabelledEntryContent::new(LabelledEntry::AdminOverride(entry.clone()));
            store.append_labelled_entry(&SessionEntry {
                session_id: &request.session_id,
                message_id: &message_id,
                entry: &content,
            })?;
            Ok(entry)
        }
    }
}

/// One Ruleset-owned key being changed: its identity, owner and the whole new value.
struct KeyChange {
    namespace: String,
    key: String,
    owner: String,
    before: Json,
    after: Json,
}

/// One Campaign State record being changed: its saved payload with the new attributes.
struct RecordChange {
    record_id: String,
    payload: Json,
}

#[expect(clippy::too_many_arguments, reason = "the request's parts, passed once from run")]
fn apply(
    store: &AuthorityStore,
    owner_id: &str,
    campaign_id: &str,
    request: &AdminOverrideRequest,
    reason: &str,
    short: &str,
    message_id: &str,
    entry: &mut AdminOverrideEntry,
) -> Result<(), Stop> {
    if reason.is_empty() {
        return refuse("Give the reason for the override.");
    }
    if reason.chars().count() > REASON_MAX_CHARS {
        return refuse(format!("Keep the reason to {REASON_MAX_CHARS} characters."));
    }
    let values = match &request.arguments.change {
        AdminChange::Set { values } => values,
        AdminChange::ReverseTurns { .. } => {
            return refuse("Reversing turns isn't available yet; set the values back instead.")
        }
    };
    if values.is_empty() {
        return refuse("Name at least one value to set.");
    }
    let paths: BTreeSet<&Vec<String>> = values.iter().map(|value| &value.path).collect();
    if paths.len() != values.len() {
        return refuse("Each path may appear only once in one override.");
    }
    let Some(turn_id) = store.current_open_turn(campaign_id)? else {
        return refuse("An override needs the GM's open turn.");
    };
    if store.pending_mechanics_action(campaign_id)?.is_some() {
        return refuse("A mechanics choice is waiting; resolve it before an override.");
    }
    let basis = store.action_basis(campaign_id, &turn_id)?;
    let mut keys: BTreeMap<String, KeyChange> = BTreeMap::new();
    let mut records: BTreeMap<String, RecordChange> = BTreeMap::new();
    let mut lines = Vec::with_capacity(values.len());
    let mut state_entries: Option<Vec<StateEntry>> = None;
    let mut continuity = None;
    for value in values {
        let new = parse_value(value)?;
        match value.path.as_slice() {
            [root, owned, identity, rest @ ..] if root == STATE_ROOT && owned == RULESET_VALUES => {
                if basis.package_lock.entries().is_empty() {
                    return refuse("This campaign has no Ruleset values; use a campaign_record path.");
                }
                if !keys.contains_key(identity) {
                    let entries = match &mut state_entries {
                        Some(entries) => entries,
                        None => state_entries.insert(store.campaign_state_entries(campaign_id)?),
                    };
                    let change = ruleset_key(store, &basis, entries, identity, &value.path)?;
                    keys.insert(identity.clone(), change);
                }
                let change = keys.get_mut(identity).expect("inserted above");
                let name = entity_name(&change.before, rest).unwrap_or_else(|| identity.clone());
                let subject = subject(&name, rest);
                let (before, after) = set_at(&mut change.after, rest, new, false, &value.path, &subject)?;
                lines.push(line(&value.path, &subject, before, after));
            }
            [root, other, ..] if root == STATE_ROOT && other != RULESET_VALUES => {
                return refuse(
                    "This is a Campaign File note, not a rules value: correct it with update_campaign_file \
                     (update_scene, update_plan_progress, record_memory, record_entity).",
                );
            }
            [root, record_id, attributes, rest @ ..]
                if root == RECORD_ROOT && attributes == RECORD_ATTRIBUTES =>
            {
                if !records.contains_key(record_id) {
                    let view = match &mut continuity {
                        Some(view) => view,
                        None => continuity.insert(store.campaign_continuity_view(campaign_id)?),
                    };
                    let Some(record) = view
                        .records
                        .iter()
                        .filter(|record| {
                            record.kind == "entity"
                                && record.status == "active"
                                && record.record_id == *record_id
                        })
                        .max_by_key(|record| record.admitted_revision)
                    else {
                        return refuse(format!("No Campaign State record has the id {record_id}."));
                    };
                    let payload = Json::from(record.payload.clone());
                    if !payload.get(RECORD_ATTRIBUTES).is_some_and(Json::is_object) {
                        return refuse(format!("The record {record_id} has no attributes to change."));
                    }
                    records.insert(record_id.clone(), RecordChange { record_id: record_id.clone(), payload });
                }
                let change = records.get_mut(record_id).expect("inserted above");
                let name = change
                    .payload
                    .get("name")
                    .and_then(Json::as_str)
                    .map_or_else(|| record_id.clone(), str::to_owned);
                let attributes = change.payload.get_mut(RECORD_ATTRIBUTES).expect("checked above");
                let subject = subject(&name, rest);
                let (before, after) = set_at(attributes, rest, new, true, &value.path, &subject)?;
                lines.push(line(&value.path, &subject, before, after));
            }
            [root, ..] if root == "participants" || root == "characters" => {
                return refuse(character_file_refusal(store, campaign_id)?);
            }
            _ => {
                return refuse(
                    "A path starts with campaign_state, ruleset_owned_values, <namespace.key> for a Ruleset \
                     value, or campaign_record, <record id>, attributes for a Campaign State record.",
                )
            }
        }
    }
    for change in keys.values() {
        check_schema(store, &basis, change)?;
    }
    let revision = basis.campaign.revision;
    let first_record_revision = if keys.is_empty() { revision } else { revision + 1 };
    let commands: Vec<CampaignContinuityCommand> = records
        .values()
        .enumerate()
        .map(|(index, change)| {
            Ok(CampaignContinuityCommand {
                campaign_id: campaign_id.to_owned(),
                operation_id: format!("admin-{short}-{}", index + 1),
                session_id: request.session_id.clone(),
                expected_revision: first_record_revision + i64::try_from(index).unwrap_or(i64::MAX),
                kind: "entity".to_owned(),
                record_id: change.record_id.clone(),
                status: "active".to_owned(),
                payload: owned_payload(&change.payload)?,
                basis_message_ids: Vec::new(),
                turn_id: turn_id.clone(),
            })
        })
        .collect::<Result<_, DomainError>>()?;
    entry.changes = lines;
    let record_count = i64::try_from(commands.len()).unwrap_or(i64::MAX);
    if keys.is_empty() {
        entry.campaign_revision = Some(revision + record_count);
        let content = LabelledEntryContent::new(LabelledEntry::AdminOverride(entry.clone()));
        let card = SessionEntry { session_id: &request.session_id, message_id, entry: &content };
        store.commit_campaign_continuity_with_entry(&commands, &card)?;
        return Ok(());
    }
    let owners: BTreeSet<&str> = keys.values().map(|change| change.owner.as_str()).collect();
    let [owner] = owners.into_iter().collect::<Vec<_>>()[..] else {
        return refuse("One override can change the values of one Ruleset at a time.");
    };
    let Some(package) = basis.package_lock.entries().iter().find(|item| item.package_id() == owner) else {
        return refuse("The Ruleset that owns this value is not in the campaign's rules.");
    };
    let action_id = format!("admin-{short}");
    entry.action_id = Some(action_id.clone());
    entry.campaign_revision = Some(revision + 1 + record_count);
    let parameters = owned_payload(&serde_json::to_value(&request.arguments).unwrap_or(Json::Null))?;
    let command = sylvia_domain::authority::ActionCommand {
        campaign_id: campaign_id.to_owned(),
        action_id: action_id.clone(),
        idempotency_key: action_id.clone(),
        owner_id: owner_id.to_owned(),
        writer: WriterRole::Dm,
        expected_revision: revision,
        turn_id: turn_id.clone(),
        package_id: owner.to_owned(),
        tool_name: ADMIN_OVERRIDE_TOOL_NAME.to_owned(),
        parameters: parameters.clone(),
        initiating_session_id: Some(request.session_id.clone()),
    };
    let payload_hash = super::actions::semantic_hash(&command, &parameters, package);
    let result = owned_payload(&serde_json::json!({ "admin_override": entry.clone() }))?;
    let outcome = MechanicOutcome {
        result,
        mutations: keys
            .values()
            .map(|change| StateMutation {
                namespace: change.namespace.clone(),
                key: change.key.clone(),
                value: change.after.clone(),
            })
            .collect(),
        ..MechanicOutcome::default()
    };
    let commit = sylvia_store::actions::CommitAction {
        campaign_id: campaign_id.to_owned(),
        action_id: action_id.clone(),
        idempotency_key: action_id,
        payload_hash,
        expected_revision: revision,
        writer: WriterRole::Dm,
        turn_id,
        package_id: owner.to_owned(),
        package_version: package.version().to_owned(),
        package_sha256: package.sha256().to_owned(),
        tool_name: ADMIN_OVERRIDE_TOOL_NAME.to_owned(),
        parameters,
        outcome,
        status: ActionStatus::Committed,
        choice_resolution: None,
        campaign_file_commands: commands,
    };
    let content = LabelledEntryContent::new(LabelledEntry::AdminOverride(entry.clone()));
    let card = SessionEntry { session_id: &request.session_id, message_id, entry: &content };
    store.commit_action_with_entry(&commit, &card)?;
    Ok(())
}

/// The new value, from the JSON text the model sent.
fn parse_value(value: &SetValue) -> Result<Json, Stop> {
    serde_json::from_str(&value.value_json).or_else(|_| {
        refuse(format!(
            "value_json for {} is not JSON; send numbers as 12, text as \"text\".",
            value.path.join("/")
        ))
    })
}

/// The saved key a Ruleset path names, checked for existence and visibility, with its owner.
fn ruleset_key(
    store: &AuthorityStore,
    basis: &sylvia_store::action_execution::ActionBasis,
    entries: &[StateEntry],
    identity: &str,
    path: &[String],
) -> Result<KeyChange, Stop> {
    let Some(found) = entries.iter().find(|item| format!("{}.{}", item.namespace, item.key) == identity)
    else {
        return refuse(format!("Nothing is saved at {}.", path.join("/")));
    };
    let private = super::snapshots::engine_private_keys(store, &basis.package_lock)?;
    if private.contains(identity) {
        return refuse(
            "This value belongs to the Ruleset's engine and isn't visible to the GM, so it can't be \
             overridden.",
        );
    }
    let owner = match &found.owner_package_id {
        Some(owner) => owner.clone(),
        None => {
            let matching: Vec<&str> = basis
                .package_lock
                .entries()
                .iter()
                .map(|item| item.package_id())
                .filter(|id| found.namespace == *id || found.namespace.starts_with(&format!("{id}.")))
                .collect();
            let [only] = matching[..] else {
                return refuse(format!("No single Ruleset owns {}.", path.join("/")));
            };
            only.to_owned()
        }
    };
    let before = basis.state.get(identity).cloned().unwrap_or(Json::Null);
    Ok(KeyChange {
        namespace: found.namespace.clone(),
        key: found.key.clone(),
        owner,
        after: before.clone(),
        before,
    })
}

/// The name a card uses for the entity a Ruleset path reaches into: the `name` of the record at
/// the path's first step, when it has one.
fn entity_name(root: &Json, rest: &[String]) -> Option<String> {
    let first = rest.first()?;
    if rest.len() < 2 {
        return None;
    }
    root.get(first)?.get("name")?.as_str().map(str::to_owned)
}

/// The slot `steps` names inside `node`: record fields by name, list items by position. A new
/// last field is made only when `new_leaf` allows it.
fn slot<'a>(node: &'a mut Json, steps: &[String], new_leaf: bool) -> Option<&'a mut Json> {
    let Some((step, rest)) = steps.split_first() else { return Some(node) };
    let child = if node.is_array() {
        let position = step.parse::<usize>().ok()?;
        node.as_array_mut()?.get_mut(position)?
    } else {
        let fields = node.as_object_mut()?;
        if rest.is_empty() && new_leaf && !fields.contains_key(step) {
            fields.insert(step.clone(), Json::Null);
        }
        fields.get_mut(step)?
    };
    slot(child, rest, new_leaf)
}

/// Whether `after` keeps `before`'s type: a whole number stays whole, and `null` may become
/// anything.
fn same_type(before: &Json, after: &Json) -> bool {
    match before {
        Json::Null => true,
        Json::Bool(_) => after.is_boolean(),
        Json::String(_) => after.is_string(),
        Json::Array(_) => after.is_array(),
        Json::Number(number) if number.is_f64() => after.is_number(),
        Json::Number(_) => after.is_i64() || after.is_u64(),
        _ => after.is_object(),
    }
}

/// `new` set at `steps` inside `root`, returning the value before and after. A refused type
/// names the value as the card does (`subject`): the player reads the refusal too.
fn set_at(
    root: &mut Json,
    steps: &[String],
    new: Json,
    new_leaf: bool,
    path: &[String],
    subject: &str,
) -> Result<(Json, Json), Stop> {
    let Some(slot) = slot(root, steps, new_leaf) else {
        return refuse(format!("Nothing is saved at {}.", path.join("/")));
    };
    if !same_type(slot, &new) {
        return refuse(format!("{subject} holds {}; the new value must be the same type.", kind_words(slot)));
    }
    let before = std::mem::replace(slot, new.clone());
    Ok((before, new))
}

fn kind_words(value: &Json) -> &'static str {
    match value {
        Json::Null => "nothing",
        Json::Bool(_) => "true or false",
        Json::String(_) => "text",
        Json::Array(_) => "a list",
        Json::Number(number) if number.is_f64() => "a number",
        Json::Number(_) => "a whole number",
        _ => "a record",
    }
}

/// The value a path names, in words: "Ren Durp: HP", or the name alone.
fn subject(name: &str, rest: &[String]) -> String {
    let field = rest
        .iter()
        .rev()
        .find(|step| step.parse::<usize>().is_err())
        .map(|step| field_words(step))
        .filter(|words| !words.is_empty() && rest.len() > 1);
    match field {
        Some(field) => format!("{name}: {field}"),
        None => name.to_owned(),
    }
}

/// One change in words: "Ren Durp: HP 12 → 9999".
fn line(path: &[String], subject: &str, before: Json, after: Json) -> ChangeLine {
    let text = format!("{subject} {} → {}", value_words(&before), value_words(&after));
    ChangeLine { path: path.to_vec(), before, after, text }
}

/// The Ruleset's declared state schema for a changed key, checked against its whole new value.
fn check_schema(
    store: &AuthorityStore,
    basis: &sylvia_store::action_execution::ActionBasis,
    change: &KeyChange,
) -> Result<(), Stop> {
    let Some(package) = basis.package_lock.entries().iter().find(|item| item.package_id() == change.owner)
    else {
        return Ok(());
    };
    let manifest = store.exact_package_manifest(package.package_id(), package.version(), package.sha256())?;
    let identity = format!("{}.{}", change.namespace, change.key);
    let declarations: Vec<_> = manifest
        .state_schemas
        .iter()
        .filter(|item| format!("{}.{}", manifest.package_id, item.key) == identity)
        .cloned()
        .collect();
    if declarations.is_empty() {
        return Ok(());
    }
    let payload = serde_json::json!({"initial_state": {"mechanics": [
        {"namespace": change.namespace, "key": change.key, "value": change.after}
    ]}});
    match crate::plan_state_admission::validate_starting_declarations(
        payload.as_object().expect("an object"),
        &manifest.package_id,
        &manifest.version,
        &declarations,
    ) {
        Ok(()) => Ok(()),
        Err(DomainError::Diagnosed { diagnostics, .. }) if !diagnostics.is_empty() => {
            let words: Vec<String> = diagnostics
                .iter()
                .map(|diagnostic| {
                    let message = diagnostic.message.replace("Starting field", "Saved field");
                    match &diagnostic.path {
                        Some(path) => format!("{path}: {message}"),
                        None => message,
                    }
                })
                .collect();
            refuse(format!("The Ruleset refuses the new value. {}", words.join(" ")))
        }
        Err(error) => refuse(format!("The Ruleset refuses the new value. {error}")),
    }
}

/// The refusal for a Character File path, naming the Ruleset's tools that change characters.
fn character_file_refusal(store: &AuthorityStore, campaign_id: &str) -> Result<String, Stop> {
    let basis = store.package_catalog_basis(campaign_id)?;
    let mut tools: Vec<String> = basis
        .declarations
        .iter()
        .filter(|(_, tool)| tool.capability.ends_with(".advancement"))
        .map(|(_, tool)| tool.name.clone())
        .collect();
    if basis
        .declarations
        .iter()
        .any(|(_, tool)| tool.input_schema.contains_key("x-sylvia-gm-character-update"))
    {
        tools.push("update_campaign_file's update_character note".to_owned());
    }
    tools.dedup();
    let named = if tools.is_empty() { "the Ruleset's character tools".to_owned() } else { tools.join(", ") };
    Ok(format!(
        "A character's Character File changes only through the Ruleset's own tools: {named}. Use one of them, \
         then an override for any live value it leaves."
    ))
}
