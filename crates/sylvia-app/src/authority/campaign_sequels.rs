//! Appending a later authored adventure to a campaign in play, from `application/campaign_sequels.py`
//! (`preview`, `append`, `_receipt`) and the owner's `preview_campaign_sequel`,
//! `campaign_sequel_context` and `append_campaign_sequel`.
//!
//! A preview is read-only: it checks that the campaign's GM ended the current adventure in an
//! open world, that nothing is pending or interrupted, and that the selected saved adventure
//! shares the campaign's bindings and package lock and does not repeat what the campaign already
//! holds; then it prepares the new story's identities (lane 1's `prepare_story`) and fingerprints
//! the whole basis. An append revalidates that preview under the direct-action work and the
//! campaign's lane, and the store commits the reviewed Plan with its adoption evidence
//! (`sylvia_store::sequel`). The same operation again returns its receipt.

use super::content_reads::active_dm_context;
use crate::bundled_packages::BundledPackages;
use std::collections::HashSet;
use std::sync::Arc;
use sylvia_base::{Json, JsonMap};
use sylvia_domain::authority::{owned_payload, validate_authority_identity, LifecycleState};
use sylvia_domain::campaign_sequel::{digest, json_object, prepare_story, review_payload, MAX_ADVENTURES};
use sylvia_domain::json_read::holds;
use sylvia_domain::json_read::same_value;
use sylvia_domain::json_read::{list_items, member, optional_member, python_text};
use sylvia_domain::package_library::canonical_json_bytes;
use sylvia_domain::session::{
    campaign_plan_payload_sha256, CampaignPlan, CampaignPlanFields, CampaignPlanRequest,
    PlanAcceptanceStatus, PlanValidationOutcome, SessionMessageKind,
};
use sylvia_domain::value_ops::py_type_name;
use sylvia_domain::DomainError;
use sylvia_store::{AuthorityStore, StoreError, StoreHandle, StoreResult};

fn rejected(message: &str) -> StoreError {
    super::common::rejected(message, "command_rejected")
}

fn coded(kind: &'static str, message: &str) -> StoreError {
    StoreError::Coded(sylvia_store::error::authority_coded(kind, message))
}

fn object(map: &JsonMap) -> Json {
    Json::Object(map.clone())
}

fn empty_map() -> Json {
    Json::Object(JsonMap::new())
}

fn empty_list() -> Json {
    Json::Array(Vec::new())
}

/// `len(value)`, with Python's `TypeError` for a value without one.
fn py_len(value: &Json) -> StoreResult<usize> {
    match value {
        Json::Array(items) => Ok(items.len()),
        Json::Object(map) => Ok(map.len()),
        Json::String(text) => Ok(text.chars().count()),
        other => {
            Err(DomainError::type_error(format!("object of type '{}' has no len()", py_type_name(other)))
                .into())
        }
    }
}

/// `except (OSError, ValueError)` around `selected_campaign_plan`.
fn source_unavailable(error: &DomainError) -> bool {
    error.is_value_error()
        || matches!(
            error.python_class(),
            "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "JSONDecodeError"
                | "UnicodeDecodeError"
        )
}

/// `except (TypeError, ValueError) as error: raise CommandRejected(str(error))`.
fn as_rejection(error: DomainError) -> StoreError {
    if error.is_value_error() || matches!(error, DomainError::Type(_)) {
        rejected(error.message())
    } else {
        error.into()
    }
}

/// `_receipt(plan)`.
fn receipt(plan: &CampaignPlan) -> StoreResult<JsonMap> {
    let content = object(plan.content());
    let sequel = object(json_object(member(&content, "sequel")?)?);
    let number = member(member(&sequel, "preview")?, "number")?.clone();
    let mut receipt = JsonMap::new();
    receipt.insert("plan_id".into(), Json::from(plan.fields().plan_id.as_str()));
    receipt.insert("campaign_id".into(), Json::from(plan.fields().campaign_id.as_str()));
    receipt.insert("resulting_revision".into(), Json::from(plan.fields().resulting_campaign_revision));
    receipt.insert("adventure_number".into(), number);
    Ok(receipt)
}

/// `preview(owner, campaign_id, session_id, source_id)`: the exact, read-only review, with the
/// source snapshot matching the retained content.
fn preview(
    store: &AuthorityStore,
    bundled: &BundledPackages,
    campaign_id: &str,
    session_id: &str,
    source_id: &str,
) -> StoreResult<JsonMap> {
    let context = active_dm_context(store, session_id)?;
    if context.session.campaign_id() != Some(campaign_id) {
        return Err(rejected("Choose the active campaign GM session"));
    }
    let snapshot = store.snapshot(campaign_id)?;
    if snapshot.state.lifecycle != LifecycleState::Active {
        return Err(rejected("Restore this campaign before appending an adventure"));
    }
    let previous = match store.accepted_campaign_plan(campaign_id)? {
        Some(plan) if matches!(plan.content().get("campaign_plan"), Some(Json::Object(_))) => plan,
        _ => return Err(rejected("This campaign has no structured accepted adventure")),
    };
    let Some(ending) = store.session_history_page(session_id, None, 50)?.campaign_ending else {
        return Err(rejected("Complete the current authored adventure before adding the next one"));
    };
    let ending = object(&ending);
    if member(&ending, "open_world")? != &Json::Bool(true) {
        return Err(rejected("This ending does not support later adventures with this party"));
    }
    if store.pending_mechanics_action(campaign_id)?.is_some() {
        return Err(super::common::rejected(
            "Campaign is awaiting a mechanics choice",
            "mechanics_choice_pending",
        ));
    }
    if store.interruptions(campaign_id)?.iter().any(|item| item.retryable)
        || store.pending_player_response(campaign_id)?.is_some()
    {
        return Err(rejected("Resolve the interrupted GM reply before appending an adventure"));
    }
    let rows = store.campaign_adventures(campaign_id)?;
    if rows.len() >= MAX_ADVENTURES {
        return Err(rejected("This campaign has reached the authored adventure limit"));
    }
    // `AuthorityOwner.open` gives the owner `content_storage_root=database_path.resolve().parent`.
    let Some(root) = store.database_path().parent() else {
        return Err(rejected("The local adventure library is unavailable"));
    };
    let source = match bundled.selected_campaign_plan(root, source_id, None) {
        Ok(source) => source,
        Err(error) if source_unavailable(&error) => {
            return Err(rejected("The selected adventure or its exact source closure is unavailable"))
        }
        Err(error) => return Err(error.into()),
    };
    let previous_content = object(previous.content());
    let original = object(json_object(member(&previous_content, "campaign_plan")?)?);
    let source_plan = object(&source.plan.payload);
    if !same_value(member(&source_plan, "bindings")?, member(&original, "bindings")?)
        || previous.fields().package_lock_id != store.current_package_lock(campaign_id)?.lock_id
    {
        return Err(rejected(
            "The adventure uses a different Setting or Ruleset snapshot. \
             Author a compatible copy in Builder; appending cannot update campaign rules.",
        ));
    }
    let source_sha256 = Json::from(source.content_sha256.as_str());
    for row in &rows {
        let content = object(row.content());
        let empty = empty_map();
        let sequel = object(json_object(optional_member(&content, "sequel")?.unwrap_or(&empty))?);
        let preview = optional_member(&sequel, "preview")?.unwrap_or(&empty);
        if optional_member(preview, "source_sha256")?.is_some_and(|value| same_value(value, &source_sha256)) {
            return Err(rejected("This exact authored adventure has already been appended"));
        }
    }
    let party = member(&source_plan, "starting_party")?;
    let (empty, none) = (empty_map(), Json::Null);
    let old_party = optional_member(&original, "starting_party")?.unwrap_or(&empty);
    let player = member(party, "player_character")?;
    if member(player, "mode")?.as_str() == Some("fixed")
        && !same_value(player, optional_member(old_party, "player_character")?.unwrap_or(&none))
    {
        return Err(rejected("This adventure requires a different fixed Player Character"));
    }
    let nothing = empty_list();
    let old_required = optional_member(old_party, "required_companions")?.unwrap_or(&nothing);
    for item in list_items(member(party, "required_companions")?)? {
        if !holds(&item, old_required)? {
            return Err(rejected("This adventure requires companions not admitted by the current Plan"));
        }
    }
    let number = rows.len() as i64 + 1;
    let (prepared, mapping) = prepare_story(&source.plan.payload, number).map_err(|error| {
        if error.is_value_error() {
            rejected(error.message())
        } else {
            error.into()
        }
    })?;
    let prepared = object(&prepared);
    let (mut used, mut private_facts) = (HashSet::new(), HashSet::new());
    for row in &rows {
        let content = object(row.content());
        let old = object(json_object(member(&content, "campaign_plan")?)?);
        for item in list_items(optional_member(&old, "secrets")?.unwrap_or(&nothing))? {
            match &item {
                Json::String(text) => {
                    private_facts.insert(text.clone());
                }
                Json::Object(map) if map.contains_key("fact") => {
                    private_facts.insert(python_text(&map["fact"]));
                }
                _ => {}
            }
        }
        for field in ["structure", "objectives", "secrets"] {
            for item in list_items(optional_member(&old, field)?.unwrap_or(&nothing))? {
                if item.is_object() {
                    used.insert(python_text(member(&item, "id")?));
                }
            }
        }
        let old_ending = optional_member(&old, "ending")?.unwrap_or(&empty);
        for item in list_items(optional_member(old_ending, "outcomes")?.unwrap_or(&nothing))? {
            used.insert(python_text(member(&item, "id")?));
        }
    }
    if mapping.values().any(|value| value.as_str().is_some_and(|identity| used.contains(identity))) {
        return Err(rejected("Prepared identities still collide; author distinct IDs in Builder"));
    }
    let blank = Json::from("");
    for item in list_items(optional_member(&source_plan, "secrets")?.unwrap_or(&nothing))? {
        let fact = match &item {
            Json::String(text) => text.clone(),
            other => python_text(optional_member(other, "fact")?.unwrap_or(&blank)),
        };
        if private_facts.contains(&fact) {
            return Err(rejected(
                "This source repeats a retained private fact as a new secret. \
                 Adapt that declaration in Builder so earlier knowledge is not locked again.",
            ));
        }
    }
    let mut basis = JsonMap::new();
    basis.insert("campaign_id".into(), Json::from(campaign_id));
    basis.insert("session_id".into(), Json::from(session_id));
    basis.insert("expected_revision".into(), Json::from(snapshot.state.revision));
    basis.insert(
        "latest_message_sequence".into(),
        Json::from(context.messages.last().map_or(0, |message| message.sequence())),
    );
    basis.insert("previous_plan_id".into(), Json::from(previous.fields().plan_id.as_str()));
    basis.insert("previous_plan_sha256".into(), Json::from(previous.fields().content_sha256.as_str()));
    basis.insert("source_id".into(), Json::from(source_id));
    basis.insert("source_sha256".into(), source_sha256.clone());
    basis.insert("source_plan_sha256".into(), Json::from(digest(&source_plan)));
    basis.insert(
        "source_markdown_sha256".into(),
        Json::from(digest(&Json::from(source.plan.readable_markdown.as_str()))),
    );
    basis.insert("number".into(), Json::from(number));
    let basis = Json::Object(basis);
    let mut acts = Vec::new();
    let structure = list_items(member(&prepared, "structure")?)?;
    for (index, item) in structure.iter().enumerate() {
        let mut earlier = 0usize;
        for row in &rows {
            let content = object(row.content());
            earlier +=
                py_len(member(&object(json_object(member(&content, "campaign_plan")?)?), "structure")?)?;
        }
        let mut act = JsonMap::new();
        act.insert("id".into(), member(item, "id")?.clone());
        act.insert("number".into(), Json::from(earlier + index + 1));
        act.insert("title".into(), member(item, "title")?.clone());
        acts.push(Json::Object(act));
    }
    let participants = snapshot
        .state
        .participants
        .iter()
        .map(|item| {
            let mut participant = JsonMap::new();
            participant.insert("id".into(), Json::from(item.participant_id()));
            participant.insert(
                "name".into(),
                item.data().get("name").cloned().unwrap_or_else(|| Json::from(item.participant_id())),
            );
            Json::Object(participant)
        })
        .collect();
    let preview_sha256 = digest(&basis);
    let mut review = JsonMap::new();
    review.insert("basis".into(), basis);
    review.insert("preview_sha256".into(), Json::from(preview_sha256));
    review.insert("title".into(), Json::from(source.title.as_str()));
    review.insert("summary".into(), Json::from(source.summary.as_str()));
    review.insert("identity_mapping".into(), Json::Object(mapping));
    review.insert("acts".into(), Json::Array(acts));
    review.insert("participants".into(), Json::Array(participants));
    review.insert(
        "current_scene".into(),
        snapshot.continuity.current_scene.clone().map_or(Json::Null, Json::Object),
    );
    review.insert(
        "retained_facts".into(),
        Json::Array(snapshot.continuity.facts.iter().cloned().map(Json::Object).collect()),
    );
    review.insert("ending".into(), ending);
    review.insert(
        "boundaries".into(),
        Json::Array(list_items(optional_member(&original, "boundaries")?.unwrap_or(&nothing))?),
    );
    review.insert("source_plan".into(), source_plan.clone());
    review.insert("source_markdown".into(), Json::from(source.plan.readable_markdown.as_str()));
    review.insert("source_initial_state".into(), member(&source_plan, "initial_state")?.clone());
    review.insert("source_bindings".into(), member(&source_plan, "bindings")?.clone());
    review.insert(
        "warning".into(),
        Json::from(
            "Starting characters, location, facts and mechanical setup are preparation only. \
             They will not reset this campaign. Review contradictions in Builder before appending. \
             Already narrated events and futures must remain true.",
        ),
    );
    Ok(review)
}

/// `AuthorityOwner.preview_campaign_sequel(campaign_id=..., session_id=..., source_id=...)`: a
/// candidate and its continuity review, under the operation and the campaign's lane, adopting
/// nothing.
pub async fn preview_campaign_sequel(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    campaign_id: &str,
    session_id: &str,
    source_id: &str,
) -> StoreResult<JsonMap> {
    let _operation = store.operation()?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    let (campaign_id, session_id, source_id) =
        (campaign_id.to_owned(), session_id.to_owned(), source_id.to_owned());
    let bundled = Arc::clone(bundled);
    store
        .call(move |store| {
            let review = preview(store, &bundled, &campaign_id, &session_id, &source_id)?;
            Ok(owned_payload(&Json::Object(review))?)
        })
        .await
}

/// `AuthorityOwner.campaign_sequel_context(campaign_id=..., session_id=...)`: the selected
/// campaign's facts for an independent, read-only authoring prompt.
pub async fn campaign_sequel_context(
    store: &StoreHandle,
    campaign_id: &str,
    session_id: &str,
) -> StoreResult<JsonMap> {
    let _operation = store.operation()?;
    let _lane = store.lanes().owner.acquire(campaign_id).await;
    let (campaign_id, session_id) = (campaign_id.to_owned(), session_id.to_owned());
    store
        .call(move |store| {
            let context = active_dm_context(store, &session_id)?;
            if context.session.campaign_id() != Some(campaign_id.as_str()) {
                return Err(rejected("The selected GM does not belong to this campaign"));
            }
            let snapshot = store.snapshot(&campaign_id)?;
            // `self.accepted_campaign_plan(campaign_id)`, the owner's read, refuses a missing one.
            let Some(accepted) = store.accepted_campaign_plan(&campaign_id)? else {
                return Err(rejected("Accepted Campaign Plan is unavailable"));
            };
            let mut payload = JsonMap::new();
            payload.insert("campaign_name".into(), Json::from(snapshot.state.display_name.as_str()));
            payload.insert(
                "accepted_plan".into(),
                accepted.content().get("campaign_plan").cloned().unwrap_or(Json::Null),
            );
            payload.insert(
                "current_scene".into(),
                snapshot.continuity.current_scene.clone().map_or(Json::Null, Json::Object),
            );
            payload.insert(
                "facts".into(),
                Json::Array(snapshot.continuity.facts.iter().cloned().map(Json::Object).collect()),
            );
            payload.insert(
                "plan_progress".into(),
                Json::Array(snapshot.continuity.plan_progress.iter().cloned().map(Json::Object).collect()),
            );
            payload.insert(
                "participants".into(),
                Json::Array(
                    snapshot
                        .state
                        .participants
                        .iter()
                        .map(|item| {
                            let mut participant = JsonMap::new();
                            participant.insert("id".into(), Json::from(item.participant_id()));
                            participant.insert("data".into(), object(item.data()));
                            Json::Object(participant)
                        })
                        .collect(),
                ),
            );
            payload.insert(
                "ending".into(),
                store
                    .session_history_page(&session_id, None, 50)?
                    .campaign_ending
                    .map_or(Json::Null, Json::Object),
            );
            let recent = store.session_history_page(&session_id, None, 64)?;
            let mut history = Vec::new();
            for item in &recent.messages {
                if matches!(
                    item.kind(),
                    SessionMessageKind::User
                        | SessionMessageKind::Talk
                        | SessionMessageKind::CanonicalReference
                        | SessionMessageKind::Steering
                ) {
                    let text = String::from_utf8(canonical_json_bytes(&object(item.content())))
                        .map_err(|error| StoreError::Other(error.to_string()))?;
                    let mut entry = JsonMap::new();
                    entry.insert("kind".into(), Json::from(item.kind().as_str()));
                    entry.insert("excerpt".into(), Json::from(text.chars().take(4000).collect::<String>()));
                    history.push(Json::Object(entry));
                }
            }
            payload.insert("recent_history".into(), Json::Array(history));
            let mut references = Vec::new();
            for row in store.campaign_adventures(&campaign_id)? {
                let content = object(row.content());
                let empty = empty_map();
                let sequel = optional_member(&content, "sequel")?.unwrap_or(&empty);
                let mut reference = JsonMap::new();
                reference.insert("plan_id".into(), Json::from(row.fields().plan_id.as_str()));
                reference.insert("content_sha256".into(), Json::from(row.fields().content_sha256.as_str()));
                reference.insert(
                    "source_id".into(),
                    optional_member(sequel, "source_id")?.cloned().unwrap_or(Json::Null),
                );
                references.push(Json::Object(reference));
            }
            payload.insert("source_references".into(), Json::Array(references));
            Ok(owned_payload(&Json::Object(payload))?)
        })
        .await
}

/// One `append_campaign_sequel` request, as the owner command passes it.
#[derive(Debug, Clone)]
pub struct CampaignSequelAppend {
    pub campaign_id: String,
    pub session_id: String,
    pub operation_id: String,
    pub source_id: String,
    /// The JSON value given: Python checks it is a nonnegative `int` (not a `bool`).
    pub expected_revision: Json,
    pub preview_sha256: String,
    pub review: Json,
}

/// `AuthorityOwner.append_campaign_sequel(...)` (`campaign_sequels.append`): the reviewed
/// preparation appended through the current GM owner, once, without granting Builder live
/// authority. An exact retry returns the same receipt; the same operation with other content is
/// an `IdempotencyConflict`.
pub async fn append_campaign_sequel(
    store: &StoreHandle,
    bundled: &Arc<BundledPackages>,
    command: &CampaignSequelAppend,
) -> StoreResult<JsonMap> {
    let _operation = store.operation()?;
    let expected_revision = match &command.expected_revision {
        Json::Number(number) if number.is_i64() && number.as_i64().is_some_and(|value| value >= 0) => {
            number.as_i64()
        }
        Json::Number(number) if number.is_u64() => None,
        _ => return Err(rejected("Expected campaign revision must be a nonnegative integer")),
    };
    validate_authority_identity(&command.operation_id, "Adventure append request", false)
        .map_err(as_rejection)?;
    validate_authority_identity(&command.preview_sha256, "Adventure preview SHA-256", true)
        .map_err(as_rejection)?;
    let accepted_review = review_payload(&command.review).map_err(as_rejection)?;
    let mut request = JsonMap::new();
    request.insert("operation_id".into(), Json::from(command.operation_id.as_str()));
    request.insert("source_id".into(), Json::from(command.source_id.as_str()));
    request.insert("expected_revision".into(), command.expected_revision.clone());
    request.insert("preview_sha256".into(), Json::from(command.preview_sha256.as_str()));
    request.insert("review".into(), Json::Object(accepted_review));
    request.insert("session_id".into(), Json::from(command.session_id.as_str()));
    let request = Json::Object(owned_payload(&Json::Object(request))?);
    let mut identity = JsonMap::new();
    identity.insert("campaign".into(), Json::from(command.campaign_id.as_str()));
    identity.insert("operation".into(), Json::from(command.operation_id.as_str()));
    let plan_id = format!("campaign-sequel-{}", &digest(&Json::Object(identity))[..32]);
    let hit_id = plan_id.clone();
    if let Some(hit) = store.call(move |store| store.campaign_plan_hit(&hit_id)).await? {
        let content = object(hit.content());
        let stored = member(&object(json_object(member(&content, "sequel")?)?), "request")?.clone();
        if hit.fields().campaign_id != command.campaign_id || !same_value(&stored, &request) {
            return Err(coded(
                "IdempotencyConflict",
                "Adventure append request was reused with different content",
            ));
        }
        return Ok(owned_payload(&Json::Object(receipt(&hit)?))?);
    }
    let campaign_id = command.campaign_id.clone();
    let _work = store
        .lanes()
        .work
        .begin_direct_action(&command.campaign_id, || {
            let campaign_id = campaign_id.clone();
            async move { store.call(move |store| store.campaign_lifecycle(&campaign_id)).await }
        })
        .await?;
    let _lane = store.lanes().owner.acquire(&command.campaign_id).await;
    let command = command.clone();
    let bundled = Arc::clone(bundled);
    store
        .call(move |store| {
            let current = Json::Object(preview(
                store,
                &bundled,
                &command.campaign_id,
                &command.session_id,
                &command.source_id,
            )?);
            let basis = member(&current, "basis")?.clone();
            let basis_revision = member(&basis, "expected_revision")?;
            let stale =
                expected_revision.is_none_or(|revision| !same_value(&Json::from(revision), basis_revision));
            if stale
                || !same_value(
                    &Json::from(command.preview_sha256.as_str()),
                    member(&current, "preview_sha256")?,
                )
            {
                return Err(coded(
                    "StaleRevision",
                    "Campaign, narration or selected adventure changed; review again",
                ));
            }
            let expected_revision = expected_revision.unwrap_or_default();
            let Some(previous) = store.accepted_campaign_plan(&command.campaign_id)? else {
                return Err(StoreError::Other("AssertionError".into()));
            };
            let number = match member(&basis, "number")? {
                Json::Number(number) if number.is_i64() => number.as_i64().unwrap_or_default(),
                other => {
                    return Err(StoreError::Other(format!(
                        "prepare_story needs an integer, not {}",
                        py_type_name(other)
                    )))
                }
            };
            let source_plan = member(&current, "source_plan")?.clone();
            let (prepared, mapping) = prepare_story(json_object(&source_plan)?, number)?;
            let previous_content = object(previous.content());
            let previous_story = object(json_object(member(&previous_content, "campaign_plan")?)?);
            let prepared_view = object(&prepared);
            let nothing = empty_list();
            let mut boundaries =
                list_items(optional_member(&previous_story, "boundaries")?.unwrap_or(&nothing))?;
            boundaries
                .extend(list_items(optional_member(&prepared_view, "boundaries")?.unwrap_or(&nothing))?);
            let mut payload = prepared;
            payload.insert("boundaries".into(), Json::Array(sylvia_store::sequel::unique(boundaries)?));
            let mut sequel = JsonMap::new();
            sequel.insert("previous_plan_id".into(), Json::from(previous.fields().plan_id.as_str()));
            sequel.insert("source_id".into(), Json::from(command.source_id.as_str()));
            sequel.insert("source_plan".into(), source_plan);
            sequel.insert("identity_mapping".into(), Json::Object(mapping));
            sequel.insert("preview".into(), basis);
            sequel.insert("request".into(), request);
            let mut content = JsonMap::new();
            content.insert("campaign_plan".into(), Json::Object(payload));
            content.insert("campaign_plan_markdown".into(), member(&current, "source_markdown")?.clone());
            content.insert("sequel".into(), Json::Object(sequel));
            let content = Json::Object(owned_payload(&Json::Object(content))?);
            let content_sha256 = digest(&content);
            let evidence_id = format!("{plan_id}-review");
            let package_lock_id = previous.fields().package_lock_id.clone();
            let payload_sha256 = campaign_plan_payload_sha256(&CampaignPlanRequest {
                plan_id: plan_id.clone(),
                campaign_id: command.campaign_id.clone(),
                source_session_id: command.session_id.clone(),
                expected_revision,
                expected_package_lock_id: package_lock_id.clone(),
                content_sha256: content_sha256.clone(),
                content: content.clone(),
                provenance_evidence_ids: vec![evidence_id.clone()],
                validation_outcome: PlanValidationOutcome::Valid,
                acceptance_status: PlanAcceptanceStatus::Accepted,
            })?;
            let plan = CampaignPlan::new(CampaignPlanFields {
                plan_id,
                campaign_id: command.campaign_id.clone(),
                package_lock_id,
                source_session_id: command.session_id.clone(),
                content_sha256,
                content,
                provenance_evidence_ids: vec![evidence_id],
                validation_outcome: PlanValidationOutcome::Valid,
                acceptance_status: PlanAcceptanceStatus::Accepted,
                plan_revision: previous.fields().plan_revision + 1,
                resulting_campaign_revision: expected_revision + 1,
                payload_sha256,
            })?;
            let committed = store.commit_campaign_sequel(&plan)?;
            Ok(owned_payload(&Json::Object(receipt(&committed)?))?)
        })
        .await
}
