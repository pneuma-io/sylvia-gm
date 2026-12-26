//! The campaign library: the campaign rail, rename, archive, trash, restore and purge, exports and
//! recovery imports, and the reusable library entries.

use super::common::{campaign_plan_payload, campaign_plan_text, domain_failure, os_failure};
use crate::commands::params::{
    params, protocol, refused, rejected, resolve_strict, store_error, ArtifactId, Later,
};
use crate::dispatch_types::DispatchContext;
use sylvia_app::character_deletion::{delete_character_profile, picture_original, release_import_original};
use sylvia_app::character_pictures::{choose, release_choice, shown_looks};
use sylvia_app::character_profiles::load_character_profile;
use sylvia_app::reusable_participants::kept_picture;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_domain::DomainError;

/// The failures of a reusable Plan's generalization and snapshot that mean it cannot be
/// generalized safely: bad values and file, text and JSON errors.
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
    refused("reusable_campaign_plan_invalid", "Derived Campaign Plan could not be generalized safely")
}

params! {
    pub(crate) struct SaveReusableCampaignPlan {
        operation_id: String, campaign_id: String, builder_session_id: String,
        expected_construction_revision: i64, title: Later<String>,
    }
}

/// A current reviewed campaign-local Derived Plan saved as a generalized reusable sibling, with
/// its retained package snapshot, answered as the Plan's catalog payload.
///
/// `title` is read with the generalization, so a missing title is answered as
/// `reusable_campaign_plan_invalid`, not as a protocol error.
pub(crate) async fn handle_save_reusable_campaign_plan(
    ctx: &DispatchContext,
    p: SaveReusableCampaignPlan,
) -> CodedResult<Json> {
    use sylvia_domain::session::SessionMessageKind;
    let SaveReusableCampaignPlan {
        operation_id,
        campaign_id,
        builder_session_id,
        expected_construction_revision: expected_revision,
        title,
    } = p;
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
    // A structured No Ruleset Draft's Plan made in Builder is in its independent Plan chat, not in a
    // used subflow: it is read and validated from there.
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
        return Err(refused(
            "reusable_campaign_plan_source_unavailable",
            "Only a current reviewed campaign-local Derived Plan can be saved for reuse",
        ));
    }
    // The Plan's world file comes from the same place as the Plan.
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
    // From here a failure of the title, the retained snapshot or the generalization is answered
    // as a Plan that cannot be generalized.
    let Ok(title) = title.get() else { return Err(plan_generalization_failed()) };
    if sylvia_app::campaign_plan_sources::is_no_ruleset_plan(&Json::Object(payload.clone())) {
        // A No Ruleset Plan has no packages to snapshot; its world file is saved with it.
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
        // File errors and the other failures the store reports by text.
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

/// A library deletion's bad value or file, text or JSON error is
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
    refused("reusable_library_delete_rejected", message)
}

params! {
    pub(crate) struct DeleteReusableLibraryEntry {
        kind: String, artifact_id: String, expected_content_sha256: String, confirmation: String,
    }
}

/// Whether a campaign was started with the picture `art_id` names.
async fn in_a_campaign(ctx: &DispatchContext, art_id: &str) -> CodedResult<bool> {
    match picture_original(art_id) {
        Some(digest) => {
            let digest = digest.to_owned();
            ctx.store.call(move |store| store.started_with(&digest)).await.map_err(store_error)
        }
        None => Ok(false),
    }
}

/// Remove the kept file of a picture something that showed it is gone from, unless still needed.
async fn release_picture(ctx: &DispatchContext, art_id: &str) -> CodedResult<()> {
    let needed = in_a_campaign(ctx, art_id).await?;
    if let Some(digest) = picture_original(art_id) {
        release_import_original(&ctx.storage_root, digest, needed)
            .map_err(|error| library_delete_failure(&error))?;
    }
    Ok(())
}

/// Drop the player's choice about a character's picture once neither the library nor a campaign has them.
async fn release_picture_choice(ctx: &DispatchContext, character: &str) -> CodedResult<()> {
    let id = character.to_owned();
    let played = ctx.store.call(move |store| store.started_with(&id)).await.map_err(store_error)?;
    release_choice(&ctx.storage_root, character, played).map_err(|error| library_delete_failure(&error))
}

params! {
    pub(crate) struct ShowCharacterPicture { artifact_id: String, shown: bool }
}

/// The player takes a saved character's picture off, or puts it back: how the character looks now.
pub(crate) async fn handle_show_character_picture(
    ctx: &DispatchContext,
    p: ShowCharacterPicture,
) -> CodedResult<Json> {
    let storage_root = ctx.storage_root.clone();
    let looks = tokio::task::spawn_blocking(move || {
        let character = load_character_profile(&storage_root, &p.artifact_id, None)?;
        choose(&storage_root, &p.artifact_id, p.shown)?;
        let mut looks = serde_json::json!({"artifact_id": p.artifact_id});
        shown_looks(&storage_root, &character).add_to(&mut looks);
        Ok(looks)
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    looks.map_err(|error: DomainError| store_error(sylvia_store::StoreError::from(error)))
}

/// One saved local Character, Companion, character card or Campaign Plan deleted after its fences.
pub(crate) async fn handle_delete_reusable_library_entry(
    ctx: &DispatchContext,
    p: DeleteReusableLibraryEntry,
) -> CodedResult<Json> {
    let DeleteReusableLibraryEntry { kind, artifact_id, expected_content_sha256, confirmation } = p;
    let picture = kept_picture(&ctx.storage_root, &artifact_id);
    let deleted = match kind.as_str() {
        "player_character" | "companion" => sylvia_app::reusable_participants::delete_reusable_participant(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        "character_profile" => {
            let picture = load_character_profile(&ctx.storage_root, &artifact_id, None)
                .ok()
                .and_then(|character| character.looks().portrait);
            let shown = match &picture {
                Some(art) => in_a_campaign(ctx, art).await?,
                None => false,
            };
            delete_character_profile(
                &ctx.storage_root,
                &artifact_id,
                &expected_content_sha256,
                &confirmation,
                shown,
            )
        }
        "campaign_plan" => sylvia_app::reusable_plans::delete_reusable_campaign_plan(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        "lorebook" => sylvia_app::character_deletion::delete_lorebook(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        "imported_chat" => sylvia_app::chat_library::delete_chat(
            &ctx.storage_root,
            &artifact_id,
            &expected_content_sha256,
            &confirmation,
        ),
        _ => {
            return Err(refused(
                "reusable_library_kind_unsupported",
                "Only saved local Characters, Companions, and Campaign Plans can be deleted here",
            ))
        }
    }
    .map_err(|error| library_delete_failure(&error))?;
    if let Some(picture) = picture {
        release_picture(ctx, &picture).await?;
    }
    if kind == "character_profile" {
        release_picture_choice(ctx, &artifact_id).await?;
    }
    let mut value = JsonMap::new();
    value.insert("artifact_id".into(), artifact_id.into());
    value.insert("deleted".into(), deleted.into());
    Ok(Json::Object(value))
}

params! {
    pub(crate) struct SavedLorebook { artifact_id: String, content_sha256: String }
}

/// One saved lorebook with its entries, for the player to read.
pub(crate) async fn handle_saved_lorebook(ctx: &DispatchContext, p: SavedLorebook) -> CodedResult<Json> {
    let storage_root = ctx.storage_root.clone();
    tokio::task::spawn_blocking(move || {
        let saved = sylvia_app::lorebook_library::load_lorebook(
            &storage_root,
            &p.artifact_id,
            Some(&p.content_sha256),
        )?;
        let mut payload = saved.catalog_payload();
        payload["entries"] = serde_json::to_value(&saved.lorebook.entries).expect("texts and flags");
        Ok(payload)
    })
    .await
    .map_err(|error| sylvia_base::CodedError::new("internal_error", error.to_string()))?
    .map_err(|error: sylvia_domain::DomainError| refused("lorebook_unavailable", error.message()))
}

params! {
    pub(crate) struct ReadImportedChat { artifact_id: String, content_sha256: String, from: i64 }
}

/// Some of a saved chat's messages, from number `from` on, for the player to read.
pub(crate) async fn handle_read_imported_chat(
    ctx: &DispatchContext,
    p: ReadImportedChat,
) -> CodedResult<Json> {
    let storage_root = ctx.storage_root.clone();
    tokio::task::spawn_blocking(move || {
        let from = usize::try_from(p.from).unwrap_or(0);
        sylvia_app::chat_library::chat_page(&storage_root, &p.artifact_id, &p.content_sha256, from)
    })
    .await
    .map_err(|error| sylvia_base::CodedError::new("internal_error", error.to_string()))?
    .map_err(|error| refused("imported_chat_unavailable", error.message()))
}

/// The reply of the lifecycle commands: the result's fields in declaration order.
fn lifecycle_value(result: &sylvia_domain::authority::CampaignLifecycleResult) -> Json {
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.as_str().into());
    value.insert("lifecycle".into(), result.lifecycle.as_str().into());
    value.insert("writer".into(), result.writer.as_str().into());
    value.insert("resulting_revision".into(), result.resulting_revision.into());
    value.insert("session_id".into(), result.session_id.clone().into());
    Json::Object(value)
}

params! {
    pub(crate) struct RenameCampaign {
        operation_id: String, campaign_id: String, display_name: String, expected_revision: i64,
    }
}

pub(crate) async fn handle_rename_campaign(ctx: &DispatchContext, p: RenameCampaign) -> CodedResult<Json> {
    let result = sylvia_app::authority::lifecycle::rename_campaign(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        &p.display_name,
        p.expected_revision,
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

params! {
    pub(crate) struct CampaignLifecycle {
        operation_id: String, campaign_id: String, expected_revision: i64,
        designated_session_id: Option<String>,
    }
}

pub(crate) async fn handle_archive_campaign(
    ctx: &DispatchContext,
    p: CampaignLifecycle,
) -> CodedResult<Json> {
    let result = sylvia_app::authority::lifecycle::archive_campaign(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        p.expected_revision,
        p.designated_session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

params! {
    pub(crate) struct RestoreArchivedCampaign {
        operation_id: String, campaign_id: String, expected_revision: i64, session_id: Option<String>,
    }
}

/// Its session parameter is `session_id`.
pub(crate) async fn handle_restore_archived_campaign(
    ctx: &DispatchContext,
    p: RestoreArchivedCampaign,
) -> CodedResult<Json> {
    let result = sylvia_app::authority::lifecycle::restore_archived_campaign(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        p.expected_revision,
        p.session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

pub(crate) async fn handle_trash_campaign(ctx: &DispatchContext, p: CampaignLifecycle) -> CodedResult<Json> {
    let result = sylvia_app::authority::lifecycle::trash_campaign(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        p.expected_revision,
        p.designated_session_id.as_deref(),
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

params! {
    pub(crate) struct RestoreTrashedCampaign { operation_id: String, campaign_id: String, expected_revision: i64 }
}

pub(crate) async fn handle_restore_trashed_campaign(
    ctx: &DispatchContext,
    p: RestoreTrashedCampaign,
) -> CodedResult<Json> {
    let result = sylvia_app::authority::lifecycle::restore_trashed_campaign(
        &ctx.store,
        &p.operation_id,
        &p.campaign_id,
        p.expected_revision,
    )
    .await
    .map_err(store_error)?;
    Ok(lifecycle_value(&result))
}

params! {
    pub(crate) struct PurgeCampaign {
        campaign_id: String, operation_id: String, expected_revision: i64, confirmation: String,
    }
}

/// Purge a campaign with the Builder sources' filesystem half: the campaign workspace's sources
/// are quarantined after the store's preflight, restored if the purge fails, and deleted once it
/// commits (or, for a replay, the quarantine this exact earlier purge left).
pub(crate) async fn handle_purge_campaign(ctx: &DispatchContext, p: PurgeCampaign) -> CodedResult<Json> {
    use sylvia_store::builder_sources::{
        finalize_builder_source_purge, finalize_existing_builder_source_purge,
        restore_builder_sources_after_failed_purge, stage_builder_sources_for_purge, BuilderSourcePurgeStage,
    };
    let PurgeCampaign { campaign_id, operation_id, expected_revision, confirmation } = p;
    let workspace = ctx.storage_root.join("campaigns").join(&campaign_id);
    let stage: std::sync::Arc<std::sync::Mutex<Option<BuilderSourcePurgeStage>>> = Default::default();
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
    let pictures = sylvia_app::portraits::party_pictures(&ctx.store, &campaign_id).await;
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
    for picture in pictures {
        release_picture(ctx, &picture.art_id).await?;
        if let Some(character) = &picture.character {
            release_picture_choice(ctx, character).await?;
        }
    }
    let mut value = JsonMap::new();
    value.insert("campaign_id".into(), result.campaign_id.as_str().into());
    value.insert("resulting_revision".into(), result.resulting_revision.into());
    Ok(Json::Object(value))
}

/// A disposable `.plan-export-*` folder under the storage root, removed when dropped.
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

/// The file is truncated before the export, so a failed export leaves it empty.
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

params! {
    pub(crate) struct ExportCampaignPlanFile {
        export_id: ArtifactId, plan_id: String, expected_content_sha256: String,
    }
}

/// One library or built-in Campaign Plan, by its exact digest, written as a portable `.sylvia-gm-plan`
/// bundle to `exports/<export_id>`. A reusable Plan with its own package snapshot exports as saved; any
/// other Plan is first saved, with its retained sources, into a disposable library under the storage
/// root, then exported from there.
pub(crate) async fn handle_export_campaign_plan_file(
    ctx: &DispatchContext,
    p: ExportCampaignPlanFile,
) -> CodedResult<Json> {
    use sylvia_app::builder_references::OwnerError;
    use sylvia_app::campaign_plan_sources::validate_retained_campaign_plan;
    use sylvia_app::plan_bundle::export_plan_bundle;
    use sylvia_app::plan_snapshot::{retained_plan_snapshot, validate_plan_snapshot};
    use sylvia_app::reusable_plans::{load_reusable_campaign_plan, save_reusable_campaign_plan};
    let (export_id, plan_id, expected) = (p.export_id.0, p.plan_id, p.expected_content_sha256);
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
                            .map_err(store_error)?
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

params! {
    pub(crate) struct ExportCampaign {
        export_id: ArtifactId, operation_id: Later<String>, campaign_id: Later<String>,
        include_thinking: Later<bool>,
    }
}

/// One portable archive published at `exports/<export_id>.sylvia-gm-campaign` under the storage
/// root. The file command (`as_file`) also answers with the archive's resolved path.
pub(crate) async fn handle_export_campaign(
    ctx: &DispatchContext,
    p: ExportCampaign,
    as_file: bool,
) -> CodedResult<Json> {
    let exports = ctx.storage_root.join("exports");
    let target = exports.join(format!("{}.sylvia-gm-campaign", p.export_id.0));
    // A failure to make the folder is an internal error.
    std::fs::create_dir_all(&exports).map_err(|error| {
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type("OSError")
    })?;
    let operation_id = p.operation_id.get()?;
    let campaign_id = p.campaign_id.get()?;
    let include_thinking = p.include_thinking.get()?;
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
    if !as_file {
        return Ok(Json::Object(value));
    }
    // A failure to resolve the written archive is an internal error.
    let resolved = resolve_strict(&target).map_err(|error| {
        sylvia_base::CodedError::new("internal_error", error.to_string()).with_error_type("OSError")
    })?;
    let mut reply = JsonMap::new();
    reply.insert("export".into(), Json::Object(value));
    reply.insert("artifact_path".into(), resolved.to_string_lossy().into_owned().into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct RecoverCampaign { export_id: ArtifactId, recovery_id: String }
}

/// Recover `exports/<export_id>.sylvia-gm-campaign` under the storage root.
pub(crate) async fn handle_recover_campaign(ctx: &DispatchContext, p: RecoverCampaign) -> CodedResult<Json> {
    let source = ctx.storage_root.join("exports").join(format!("{}.sylvia-gm-campaign", p.export_id.0));
    recover_campaign(ctx, &p.recovery_id, &source).await
}

params! {
    pub(crate) struct RecoverCampaignFile { source_path: String, recovery_id: Later<String> }
}

/// Recover a chosen file, which must resolve to an existing `.sylvia-gm-campaign` file.
pub(crate) async fn handle_recover_campaign_file(
    ctx: &DispatchContext,
    p: RecoverCampaignFile,
) -> CodedResult<Json> {
    // A path that does not resolve is an internal error of its kind.
    let source = resolve_strict(std::path::Path::new(&p.source_path)).map_err(|error| {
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
    recover_campaign(ctx, &p.recovery_id.get()?, &source).await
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
