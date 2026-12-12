//! The campaign library: the campaign rail, rename, archive, trash, restore and purge, exports and
//! recovery imports, and the reusable library entries. Python: `interfaces/commands/campaigns.py`.

use super::common::{
    campaign_plan_payload, campaign_plan_text, domain_failure, model_guidance_value, os_failure, rejected,
};
use crate::commands::params::{
    optional_bool, optional_text, protocol, required, required_artifact_id, required_nonnegative_int,
    resolve_strict, store_error,
};
use crate::dispatch_types::DispatchContext;
use sylvia_base::{CodedResult, Json, JsonMap};

/// `except (OSError, UnicodeError, ValueError, json.JSONDecodeError)` around the reusable Plan's
/// generalization and snapshot.
fn plan_generalization_caught(class: Option<&str>) -> bool {
    matches!(
        class,
        Some(
            "ValueError"
                | "OwnerProtocolError"
                | "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "JSONDecodeError"
                | "UnicodeError"
                | "UnicodeDecodeError"
                | "UnicodeEncodeError"
        )
    )
}

fn plan_generalization_failed() -> sylvia_base::CodedError {
    sylvia_base::CodedError::new(
        "reusable_campaign_plan_invalid",
        "Derived Campaign Plan could not be generalized safely",
    )
    .with_error_type("CommandRejected")
}

/// `handle_save_reusable_campaign_plan`: a current reviewed campaign-local Derived Plan saved as a
/// generalized reusable sibling (lane 1's `save_reusable_rift_plan`, with its retained package
/// snapshot), as the Plan's catalog payload.
///
/// As in Python, `title` is read inside the `try` that turns a `ValueError` into
/// `reusable_campaign_plan_invalid`, so a missing title is answered that way (`OwnerProtocolError`
/// is a `ValueError`), not as a protocol error.
pub async fn handle_save_reusable_campaign_plan(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    use sylvia_domain::session::SessionMessageKind;
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let builder_session_id = required(params, "builder_session_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_construction_revision")?;
    let context = ctx.store.session_context(&builder_session_id).await.map_err(store_error)?;
    if context.session.campaign_id() != Some(campaign_id.as_str()) {
        return Err(rejected("Reusable Campaign Plan source session is unavailable"));
    }
    let state = context
        .messages
        .iter()
        .rev()
        .find(|message| {
            message.kind() == SessionMessageKind::Evidence
                && message.content().get("kind") == Some(&Json::String("campaign_interview_state".into()))
        })
        .map(|message| message.content().clone());
    let derived =
        state.as_ref().and_then(|state| state.get("subflows")).is_some_and(|subflows| match subflows {
            Json::Array(items) => items.iter().any(|subflow| {
                subflow.get("used") == Some(&Json::Bool(true))
                    && matches!(
                        subflow.get("purpose").and_then(Json::as_str),
                        Some("plan" | "campaign_customization")
                    )
            }),
            _ => false,
        });
    let reviewable = state.as_ref().is_some_and(|state| {
        state.get("current_step") == Some(&Json::String("review".into()))
            && state
                .get("construction_revision")
                .is_some_and(|revision| revision == &Json::from(expected_revision))
            && state.get("active_subflow").is_none_or(Json::is_null)
    });
    // A structured No Ruleset Draft's Plan made in Builder (#571, #718) is in its independent Plan
    // chat, not in a used subflow: it is read and validated from there.
    let made_in_builder = !derived
        && reviewable
        && sylvia_app::authority::guided::is_structured_no_ruleset_draft(&ctx.store, &builder_session_id)
            .await
            .map_err(store_error)?
        && sylvia_app::authority::guided::saved_interview_answer(&ctx.store, &builder_session_id, "plan")
            .await
            .map_err(store_error)?
            .is_some_and(|answer| answer.get("plan_mode") == Some(&Json::from("builder")));
    if !reviewable || !(derived || made_in_builder) {
        return Err(sylvia_base::CodedError::new(
            "reusable_campaign_plan_source_unavailable",
            "Only a current reviewed campaign-local Derived Plan can be saved for reuse",
        )
        .with_error_type("CommandRejected"));
    }
    // The Plan's world file (#722) comes from the same place as the Plan.
    let (payload, markdown, world) = if made_in_builder {
        let made = super::guided::made_no_ruleset_plan(ctx, &campaign_id, &builder_session_id).await?;
        let world = made.world_file()?;
        (made.plan.payload, made.plan.readable_markdown, world)
    } else {
        let Some(payload) = campaign_plan_payload(&ctx.storage_root, &campaign_id)? else {
            return Err(rejected("Derived structured Campaign Plan is unavailable"));
        };
        let world = super::one_prompt::workspace_world(&ctx.storage_root, &campaign_id)?;
        (payload, campaign_plan_text(&ctx.storage_root, &campaign_id)?, world)
    };
    // `try:` from here: the title, the retained snapshot and the generalization.
    let title = match required(params, "title") {
        Ok(title) => title,
        Err(_) => return Err(plan_generalization_failed()),
    };
    if sylvia_app::campaign_plan_sources::is_no_ruleset_plan(&Json::Object(payload.clone())) {
        // A No Ruleset Plan (#718) has no packages to snapshot; its world file is saved with it
        // (#722).
        let (root, bundled) = (ctx.storage_root.clone(), std::sync::Arc::clone(&ctx.bundled));
        let saved = tokio::task::spawn_blocking(move || {
            sylvia_app::reusable_plans::save_reusable_no_ruleset_plan(
                &root,
                &bundled,
                &operation_id,
                &title,
                &payload,
                &markdown,
                world.as_ref(),
            )
        })
        .await
        .map_err(|error| sylvia_base::CodedError::new("internal_error", error.to_string()))?;
        return match saved {
            Ok(plan) => crate::owner_json::json_value(&Json::Object(plan.catalog_payload())),
            Err(error)
                if error.is_value_error() || plan_generalization_caught(Some(error.python_class())) =>
            {
                Err(plan_generalization_failed())
            }
            Err(error) => Err(error.rejection().unwrap_or_else(|| {
                sylvia_base::CodedError::new("internal_error", error.message())
                    .with_error_type(error.python_class())
            })),
        };
    }
    let snapshot = {
        let _operation = ctx.store.operation().map_err(store_error)?;
        let (bundled, payload) = (std::sync::Arc::clone(&ctx.bundled), Json::Object(payload.clone()));
        ctx.store
            .call(move |store| sylvia_app::plan_snapshot::retained_plan_snapshot(store, &bundled, &payload))
            .await
    };
    let snapshot = match snapshot {
        Ok(snapshot) => snapshot,
        Err(sylvia_store::StoreError::Coded(error)) if plan_generalization_caught(error.error_type) => {
            return Err(plan_generalization_failed())
        }
        // `OSError` and the other exceptions the store reports by text.
        Err(sylvia_store::StoreError::Other(_)) => return Err(plan_generalization_failed()),
        Err(error) => return Err(store_error(error)),
    };
    let saved = sylvia_app::reusable_plans::save_reusable_rift_plan(
        &ctx.storage_root,
        &ctx.bundled,
        &operation_id,
        &title,
        &payload,
        &markdown,
        Some(&snapshot),
    );
    match saved {
        Ok(plan) => crate::owner_json::json_value(&Json::Object(plan.catalog_payload())),
        Err(error) if error.is_value_error() || plan_generalization_caught(Some(error.python_class())) => {
            Err(plan_generalization_failed())
        }
        Err(error) => Err(error.rejection().unwrap_or_else(|| {
            sylvia_base::CodedError::new("internal_error", error.message())
                .with_error_type(error.python_class())
        })),
    }
}

/// `except (OSError, ValueError, json.JSONDecodeError)` around a library deletion: Python's
/// `reusable_library_delete_rejected`, with the error's text or a fixed one.
fn library_delete_failure(error: &sylvia_domain::DomainError) -> sylvia_base::CodedError {
    let caught = error.is_value_error()
        || matches!(
            error.python_class(),
            "ValueError"
                | "OSError"
                | "FileNotFoundError"
                | "FileExistsError"
                | "PermissionError"
                | "IsADirectoryError"
                | "NotADirectoryError"
                | "JSONDecodeError"
                | "UnicodeError"
                | "UnicodeDecodeError"
                | "UnicodeEncodeError"
        );
    if !caught {
        return error.rejection().unwrap_or_else(|| {
            sylvia_base::CodedError::new("internal_error", error.message())
                .with_error_type(error.python_class())
        });
    }
    let message =
        if error.message().is_empty() { "Saved library entry could not be deleted" } else { error.message() };
    sylvia_base::CodedError::new("reusable_library_delete_rejected", message)
        .with_error_type("CommandRejected")
}

/// `handle_delete_reusable_library_entry`: one saved local Character, Companion or Campaign Plan
/// deleted after its fences, through lane 1's `reusable_participants` and `reusable_plans`.
pub async fn handle_delete_reusable_library_entry(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let kind = required(params, "kind")?;
    let artifact_id = required(params, "artifact_id")?;
    let expected_content_sha256 = required(params, "expected_content_sha256")?;
    let confirmation = required(params, "confirmation")?;
    let deleted = match kind.as_str() {
        "player_character" | "companion" => sylvia_app::reusable_participants::delete_reusable_participant(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        "campaign_plan" => sylvia_app::reusable_plans::delete_reusable_campaign_plan(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        _ => {
            return Err(sylvia_base::CodedError::new(
                "reusable_library_kind_unsupported",
                "Only saved local Characters, Companions, and Campaign Plans can be deleted here",
            )
            .with_error_type("CommandRejected"))
        }
    }
    .map_err(|error| library_delete_failure(&error))?;
    let mut value = JsonMap::new();
    value.insert("artifact_id".into(), artifact_id.into());
    value.insert("deleted".into(), deleted.into());
    Ok(Json::Object(value))
}

/// The reply of the lifecycle commands: `_json_value(CampaignLifecycleResult)`, the dataclass
/// fields in declaration order.
fn lifecycle_value(result: &sylvia_domain::authority::CampaignLifecycleResult) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.as_str().into());
    value.insert("lifecycle".into(), result.lifecycle.as_str().into());
    value.insert("writer".into(), result.writer.as_str().into());
    value.insert("resulting_revision".into(), result.resulting_revision.into());
    value.insert("session_id".into(), result.session_id.clone().into());
    Json::Object(value)
}

/// `handle_rename_campaign`: `ctx.bus.rename_campaign(...)`.
pub async fn handle_rename_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let display_name = required(params, "display_name")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let result = sylvia_app::authority::lifecycle::rename_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        &display_name,
        expected_revision,
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

/// `handle_archive_campaign`: `ctx.bus.archive_campaign(...)`.
pub async fn handle_archive_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let designated_session_id = optional_text(params, "designated_session_id")?;
    let result = sylvia_app::authority::lifecycle::archive_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        expected_revision,
        designated_session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

/// `handle_restore_archived_campaign`: `ctx.bus.restore_archived_campaign(...)`, whose session
/// parameter is `session_id`.
pub async fn handle_restore_archived_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let session_id = optional_text(params, "session_id")?;
    let result = sylvia_app::authority::lifecycle::restore_archived_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        expected_revision,
        session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

/// `handle_trash_campaign`: `ctx.bus.trash_campaign(...)`.
pub async fn handle_trash_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let designated_session_id = optional_text(params, "designated_session_id")?;
    let result = sylvia_app::authority::lifecycle::trash_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        expected_revision,
        designated_session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

/// `handle_restore_trashed_campaign`: `ctx.bus.restore_trashed_campaign(...)`.
pub async fn handle_restore_trashed_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let result = sylvia_app::authority::lifecycle::restore_trashed_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        expected_revision,
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

/// `handle_purge_campaign`: `application_owner.purge_campaign(...)` with the Builder sources'
/// filesystem half: the campaign workspace's sources are quarantined after the store's preflight,
/// restored if the purge fails, and deleted once it commits (or, for a replay, the quarantine
/// this exact earlier purge left).
pub async fn handle_purge_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_store::builder_sources::{
        finalize_builder_source_purge, finalize_existing_builder_source_purge,
        restore_builder_sources_after_failed_purge, stage_builder_sources_for_purge, BuilderSourcePurgeStage,
    };
    let campaign_id = required(params, "campaign_id")?;
    let operation_id = required(params, "operation_id")?;
    let workspace = ctx.storage_root.join("campaigns").join(&campaign_id);
    let stage: std::sync::Arc<std::sync::Mutex<Option<BuilderSourcePurgeStage>>> = Default::default();
    let expected_revision = required_nonnegative_int(params, "expected_revision")?;
    let confirmation = required(params, "confirmation")?;
    let mut prepare = {
        let (stage, workspace, campaign_id, operation_id) =
            (std::sync::Arc::clone(&stage), workspace.clone(), campaign_id.clone(), operation_id.clone());
        move || {
            let staged = stage_builder_sources_for_purge(&workspace, &campaign_id, &operation_id)?;
            *stage.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(staged);
            Ok(())
        }
    };
    let mut rollback = {
        let stage = std::sync::Arc::clone(&stage);
        move || match stage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref() {
            Some(staged) => restore_builder_sources_after_failed_purge(staged),
            None => Ok(()),
        }
    };
    let result = sylvia_app::authority::lifecycle::purge_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        expected_revision,
        &confirmation,
        Some(&mut prepare),
        Some(&mut rollback),
    )
    .await
    .map_err(store_error)?;
    let staged = stage.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    match staged {
        None => finalize_existing_builder_source_purge(&workspace, &campaign_id, &operation_id),
        Some(staged) => finalize_builder_source_purge(&staged),
    }
    .map_err(store_error)?;
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.as_str().into());
    value.insert("resulting_revision".into(), result.resulting_revision.into());
    Ok(Json::Object(value))
}

/// `tempfile.TemporaryDirectory(prefix=".plan-export-", dir=storage_root)`: removed when dropped.
struct PlanExportFolder(std::path::PathBuf);

impl PlanExportFolder {
    fn new(storage_root: &std::path::Path) -> std::io::Result<Self> {
        const CHARACTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
        loop {
            let mut random = [0u8; 8];
            getrandom::getrandom(&mut random).expect("the system random source");
            let name: String =
                random.iter().map(|byte| CHARACTERS[usize::from(*byte) % CHARACTERS.len()] as char).collect();
            let path = storage_root.join(format!(".plan-export-{name}"));
            match std::fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for PlanExportFolder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// `target.open("wb")` then `target.write(data)`: the file is truncated before the export, so a
/// failed export leaves it empty, as Python's does.
fn write_plan_target(
    target: &std::path::Path,
    export: impl FnOnce() -> sylvia_domain::DomainResult<(Vec<u8>, JsonMap)>,
) -> CodedResult<JsonMap> {
    use std::io::Write;
    let mut stream = std::fs::File::create(target).map_err(|error| os_failure(&error))?;
    let (bytes, receipt) = export().map_err(domain_failure)?;
    stream.write_all(&bytes).map_err(|error| os_failure(&error))?;
    Ok(receipt)
}

/// `handle_export_campaign_plan_file`: one library or built-in Campaign Plan, by its exact
/// digest, written as a portable `.sylvia-gm-plan` bundle to `exports/<export_id>`. A reusable
/// Plan with its own package snapshot exports as saved; any other Plan is first saved, with its
/// retained sources, into a disposable library under the storage root, then exported from there.
pub async fn handle_export_campaign_plan_file(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_app::builder_references::OwnerError;
    use sylvia_app::campaign_plan_sources::validate_retained_campaign_plan;
    use sylvia_app::plan_bundle::export_plan_bundle;
    use sylvia_app::plan_snapshot::{retained_plan_snapshot, validate_plan_snapshot};
    use sylvia_app::reusable_plans::{load_reusable_campaign_plan, save_reusable_campaign_plan};
    let export_id = required_artifact_id(params, "export_id")?;
    let plan_id = required(params, "plan_id")?;
    let expected = required(params, "expected_content_sha256")?;
    let (storage_root, bundled) = (ctx.storage_root.clone(), std::sync::Arc::clone(&ctx.bundled));
    let operation = crate::commands::operation(ctx)?;
    let (target, receipt) = ctx
        .store
        .call(move |store| -> sylvia_store::StoreResult<CodedResult<(std::path::PathBuf, JsonMap)>> {
            let catalog =
                crate::creation_catalog::campaign_creation_catalog(&storage_root, store, &bundled, true)?;
            let mut selected = catalog.into_iter().find(|item| {
                item.get("kind").and_then(Json::as_str) == Some("campaign_plan")
                    && item.get("id").and_then(Json::as_str) == Some(plan_id.as_str())
            });
            Ok((|| -> CodedResult<(std::path::PathBuf, JsonMap)> {
                if selected.is_none() {
                    // A retained built-in saved reference exports without joining the public
                    // catalogue; its exact digest still gates the export.
                    if let Some(retained) = bundled.bundled_plan(&plan_id).map_err(domain_failure)? {
                        if retained.setup_id.is_some() {
                            let mut payload = retained.catalog_payload();
                            payload.shift_remove("reusable");
                            payload.insert("bundled".into(), true.into());
                            selected = Some(payload);
                        }
                    }
                }
                let selected = match selected {
                    Some(item)
                        if item.get("content_sha256").and_then(Json::as_str) == Some(expected.as_str()) =>
                    {
                        item
                    }
                    _ => {
                        return Err(sylvia_base::CodedError::rejected(
                            "Selected Campaign Plan changed; refresh its library entry",
                        ))
                    }
                };
                if selected.get("ruleset") == Some(&Json::Null)
                    && selected.get("campaign_setting") == Some(&Json::Null)
                {
                    // A Plan file carries the Plan's package snapshot; a No Ruleset Plan has none.
                    return Err(sylvia_base::CodedError::rejected(
                        "No Ruleset Campaign Plans can't be exported as a Plan file yet",
                    ));
                }
                let exports = storage_root.join("exports");
                let target = exports.join(format!("{export_id}.sylvia-gm-plan"));
                std::fs::create_dir_all(&exports).map_err(|error| os_failure(&error))?;
                let reusable = crate::commands::params::flag(selected.get("reusable"));
                let saved = if reusable {
                    let validate = |payload: &Json, text: &str| {
                        validate_retained_campaign_plan(store, &bundled, payload, text, None)
                            .map_err(|error| error.as_domain())
                    };
                    load_reusable_campaign_plan(&storage_root, &plan_id, Some(&validate), &bundled)
                } else {
                    bundled.selected_campaign_plan(&storage_root, &plan_id, None)
                }
                .map_err(domain_failure)?;
                if reusable && saved.package_snapshot.is_some() {
                    let receipt = write_plan_target(&target, || {
                        export_plan_bundle(&storage_root, &saved.artifact_id, &saved.content_sha256, &bundled)
                    })?;
                    return Ok((target, receipt));
                }
                // Capture an older Plan's retained sources without changing its library entry.
                let snapshot = match &saved.package_snapshot {
                    Some(snapshot) => snapshot.clone(),
                    None => {
                        retained_plan_snapshot(store, &bundled, &Json::Object(saved.plan.payload.clone()))
                            .map_err(crate::commands::params::store_error)?
                    }
                };
                let folder = PlanExportFolder::new(&storage_root).map_err(|error| os_failure(&error))?;
                let validate = |payload: &Json, text: &str| validate_plan_snapshot(&snapshot, payload, text);
                let portable = save_reusable_campaign_plan(
                    &folder.0,
                    &bundled,
                    &format!("portable-{plan_id}"),
                    &Json::Object(saved.plan.payload.clone()),
                    &saved.plan.readable_markdown,
                    &validate,
                    Some(&snapshot),
                    selected.get("setup_id").and_then(Json::as_str),
                    saved.interview_contribution.as_ref(),
                )
                .map_err(domain_failure)?;
                let receipt = write_plan_target(&target, || {
                    export_plan_bundle(&folder.0, &portable.artifact_id, &portable.content_sha256, &bundled)
                })?;
                Ok((target, receipt))
            })())
        })
        .await
        .map_err(store_error)??;
    drop(operation);
    let resolved = resolve_strict(&target).map_err(|error| os_failure(&error))?;
    let mut reply = JsonMap::new();
    reply.insert("export".into(), Json::Object(receipt));
    reply.insert("artifact_path".into(), resolved.to_string_lossy().into_owned().into());
    Ok(Json::Object(reply))
}

/// `handle_export_campaign`, for both `export_campaign` and `export_campaign_file`: one portable
/// archive published at `exports/<export_id>.sylvia-gm-campaign` under the storage root. The
/// file command also answers with the archive's resolved path.
pub async fn handle_export_campaign(
    ctx: &DispatchContext,
    method: crate::method::Method,
    params: &JsonMap,
) -> CodedResult<Json> {
    let export_id = required_artifact_id(params, "export_id")?;
    let exports = ctx.storage_root.join("exports");
    let target = exports.join(format!("{export_id}.sylvia-gm-campaign"));
    // Python's `mkdir(parents=True, exist_ok=True)`: a failure is an uncaught `OSError`.
    std::fs::create_dir_all(&exports).map_err(|error| {
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type("OSError")
    })?;
    let operation_id = required(params, "operation_id")?;
    let campaign_id = required(params, "campaign_id")?;
    let include_thinking = optional_bool(params, "include_thinking")?;
    let result = sylvia_app::authority::portable::export_campaign(
        &ctx.store,
        &operation_id,
        &campaign_id,
        &target,
        include_thinking,
    )
    .await
    .map_err(store_error)?;
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.into());
    value.insert("captured_revision".into(), result.captured_revision.into());
    value.insert("archive_sha256".into(), result.archive_sha256.into());
    value.insert("byte_count".into(), result.byte_count.into());
    if method != crate::method::Method::ExportCampaignFile {
        return Ok(Json::Object(value));
    }
    // `str(target.resolve(strict=True))`; a failure is an uncaught `OSError`.
    let resolved = resolve_strict(&target).map_err(|error| {
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type("OSError")
    })?;
    let mut reply = JsonMap::new();
    reply.insert("export".into(), Json::Object(value));
    reply.insert("artifact_path".into(), resolved.to_string_lossy().into_owned().into());
    Ok(Json::Object(reply))
}

/// `handle_recover_campaign`: recover `exports/<export_id>.sylvia-gm-campaign` under the storage
/// root.
pub async fn handle_recover_campaign(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let export_id = required_artifact_id(params, "export_id")?;
    let source = ctx.storage_root.join("exports").join(format!("{export_id}.sylvia-gm-campaign"));
    let recovery_id = required(params, "recovery_id")?;
    recover_campaign(ctx, &recovery_id, &source).await
}

/// `handle_recover_campaign_file`: recover a chosen file, which must resolve to an existing
/// `.sylvia-gm-campaign` file.
pub async fn handle_recover_campaign_file(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let source_path = required(params, "source_path")?;
    // `Path(...).resolve(strict=True)`: a failure is an uncaught `OSError` of its kind.
    let source = resolve_strict(std::path::Path::new(&source_path)).map_err(|error| {
        let class = match error.kind() {
            std::io::ErrorKind::NotFound => "FileNotFoundError",
            std::io::ErrorKind::PermissionDenied => "PermissionError",
            _ => "OSError",
        };
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type(class)
    })?;
    if source.extension().is_none_or(|extension| extension != "sylvia-gm-campaign") || !source.is_file() {
        return Err(protocol("Selected recovery source is not a Sylvia GM campaign archive"));
    }
    let recovery_id = required(params, "recovery_id")?;
    recover_campaign(ctx, &recovery_id, &source).await
}

async fn recover_campaign(
    ctx: &DispatchContext,
    recovery_id: &str,
    source: &std::path::Path,
) -> CodedResult<Json> {
    let result = sylvia_app::authority::portable::recover_campaign(&ctx.store, recovery_id, source)
        .await
        .map_err(store_error)?;
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.into());
    value.insert("captured_revision".into(), result.captured_revision.into());
    value.insert("archive_sha256".into(), result.archive_sha256.into());
    value.insert("byte_count".into(), result.byte_count.into());
    Ok(Json::Object(value))
}

/// `_json_value(CampaignSessionIndexEntry)`.
fn session_entry_value(entry: &sylvia_store::authority::CampaignSessionIndexEntry) -> Json {
    let mut value = JsonMap::new();
    value.insert("session_id".into(), entry.session_id.clone().into());
    value.insert("role".into(), entry.role.clone().into());
    value.insert("status".into(), entry.status.clone().into());
    value.insert("provider_id".into(), entry.provider_id.clone().into());
    value.insert("model_id".into(), entry.model_id.clone().into());
    value.insert("selected_skill".into(), entry.selected_skill.clone().into());
    value.insert(
        "model_guidance".into(),
        entry.model_guidance.as_ref().map_or(Json::Null, model_guidance_value),
    );
    Json::Object(value)
}

/// `_json_value(CampaignIndexEntry)`: the dataclass fields in declaration order.
pub(super) fn campaign_entry_value(entry: &sylvia_store::authority::CampaignIndexEntry) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), entry.campaign_id.clone().into());
    value.insert("display_name".into(), entry.display_name.clone().into());
    value.insert("lifecycle".into(), entry.lifecycle.clone().into());
    value.insert("writer".into(), entry.writer.clone().into());
    value.insert("revision".into(), entry.revision.into());
    value.insert("ruleset_summary".into(), entry.ruleset_summary.clone().into());
    value.insert("package_summary".into(), entry.package_summary.clone().into());
    value.insert("package_count".into(), entry.package_count.into());
    value.insert("playable".into(), entry.playable.into());
    value.insert("availability".into(), entry.availability.clone().into());
    value.insert("ruleset_id".into(), entry.ruleset_id.clone().into());
    value.insert("ruleset_label".into(), entry.ruleset_label.clone().into());
    value.insert("campaign_setting_id".into(), entry.campaign_setting_id.clone().into());
    value.insert("campaign_setting_label".into(), entry.campaign_setting_label.clone().into());
    value.insert("session_activity_ordinal".into(), entry.session_activity_ordinal.into());
    value.insert("turn_id".into(), entry.turn_id.clone().into());
    value.insert("turn_status".into(), entry.turn_status.clone().into());
    value.insert("session_id".into(), entry.session_id.clone().into());
    value.insert("session_status".into(), entry.session_status.clone().into());
    value.insert("provider_id".into(), entry.provider_id.clone().into());
    value.insert("model_id".into(), entry.model_id.clone().into());
    value.insert("sessions".into(), Json::Array(entry.sessions.iter().map(session_entry_value).collect()));
    Json::Object(value)
}

/// `handle_campaign_index`: `ctx.bus.campaign_index()`, the application owner's campaign rail,
/// as `_json_value` writes it. Parameters are not read.
pub async fn handle_campaign_index(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    let _operation = crate::commands::operation(ctx)?;
    let entries = ctx.store.call(|store| store.campaign_index_entries()).await.map_err(store_error)?;
    Ok(Json::Array(entries.iter().map(campaign_entry_value).collect()))
}
