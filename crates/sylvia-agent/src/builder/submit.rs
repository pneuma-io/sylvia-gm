//! A player message to a Builder chat, from the submit command's checks to its reply, with the
//! owner operations the Builder's tools call: the workspace, the Plan and content authorities,
//! the Rift participant authority, and candidate publication.
//!
//! The submit handler makes every check before this, resolves the provider and owns the
//! next-reply model, which this consumes when the turn ends. The Builder's tools are
//! synchronous and run on blocking threads: their owner callbacks reach the
//! store through [`BlockingStore`], one store job per `AuthorityOwner` method, while the turn
//! holds the owner's operation.

use super::campaign_repair_tools::{
    campaign_repair_tools, ChangesRun, CheckRun, DropRun, ProposeRun, RepairRuns,
};
use super::character_tools::{
    ParticipantInput, ParticipantPublisher, ParticipantReader, SourceProfileResolver,
};
use super::plan_tools::{import_repair_tools, OwnerCheck, PlanAuthority, PlanAuthoritySource, PlanPublisher};
use super::ruleset_tools::RulesetPublisher;
use super::source_tools::{
    builder_setting_source_tool, builder_source_tool, CampaignContent, LibrarySources, ReferenceSource,
    References, SettingPublisher, SourceSelection,
};
use super::title::{opening_title, TITLE_LIMIT};
use super::tools::research::Research;
use super::turn::{
    persist_builder_turn, BuilderOwner, BuilderSessionProvider, BuilderTurn, BuilderTurnTools,
    HistoryReferences,
};
use crate::provider_turn::TurnFailure;
use crate::session_loop::campaign::CampaignSessionLoop;
use crate::session_loop::{SessionFailure, SessionInputKind, SessionRunRequest};
use crate::tool_reply::Reply;
use indexmap::IndexMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use sylvia_app::builder_references::{launch_candidate, launch_references, reference_reader, ReferenceIndex};
use sylvia_app::builder_source_selection::BuilderSourceSelection;
use sylvia_app::builder_store::{domain_error, BlockingStore};
use sylvia_app::bundled_packages::BundledPackages;
use sylvia_app::campaign_library_selection::{
    participant_catalog_payload, require_completed_plan_characters,
};
use sylvia_app::campaign_plan_sources::{
    campaign_plan_sources, read_installed_setting, validate_retained_campaign_plan, CampaignPlanToolAuthority,
};
use sylvia_app::campaign_repair::{drop_private_records, repair_changes, DropRefused, RepairCopyError};
use sylvia_app::campaign_repair_apply::write_proposal;
use sylvia_app::campaign_repair_sessions::{
    check_open_repair, check_scratch, RepairContext, ORIGINAL, PRIVATE_RECORDS,
};
use sylvia_app::library_sources::{LibraryOwner, LibrarySourceReader};
use sylvia_app::reusable_participants::ReusableParticipant;
use sylvia_base::hash::sha256_hex;
use sylvia_base::{text, CodedError, Json, JsonMap};
use sylvia_domain::authority::{PackageLockEntry, PackageRole};
use sylvia_domain::campaign_plan::PackageBinding;
use sylvia_domain::package_library::{
    campaign_setting_entries, canonical_json_bytes, PackageCandidate, ParticipantArtifactDeclaration,
};
use sylvia_domain::session::{SessionContext, SessionMessage, SessionMessageKind};
use sylvia_domain::{DomainError, DomainResult};
use sylvia_provider::provider::Provider;
use sylvia_store::{StoreError, StoreHandle};

/// What the submit handler passes after its checks.
pub struct BuilderSubmitInput<'a> {
    /// The command's parameters: `allow_public_web`, `attempt_id` and `message_id` are read here,
    /// in that order, after the automatic chat title.
    pub params: &'a JsonMap,
    pub session_id: String,
    pub turn_id: String,
    pub user_text: String,
    pub builder_start: bool,
    /// `builder_question_answers`, already checked by `builder_question_answer_content`.
    pub question_answers: Option<Vec<JsonMap>>,
}

/// The handler's reply, `{"session_id", "tool_calls_made", "messages", "interruption": None}`.
#[derive(Debug, Clone)]
pub struct BuilderSubmitted {
    pub session_id: String,
    pub tool_calls_made: Vec<String>,
    pub messages: Vec<SessionMessage>,
}

fn coded(error: CodedError) -> SessionFailure {
    SessionFailure::Turn(TurnFailure::Coded(error))
}

fn store_failure(error: StoreError) -> SessionFailure {
    coded(match error.rejection() {
        Some(rejection) => rejection,
        None => CodedError::new("internal_error", error.to_string()).with_error_type("RuntimeError"),
    })
}

fn domain_failure(error: DomainError) -> SessionFailure {
    store_failure(StoreError::from(error))
}

fn protocol(message: String) -> SessionFailure {
    coded(CodedError::rejected(message).with_error_type("OwnerProtocolError"))
}

fn required_text(params: &JsonMap, key: &str) -> Result<String, SessionFailure> {
    match params.get(key) {
        Some(Json::String(value)) if !value.is_empty() => Ok(value.clone()),
        _ => Err(protocol(format!("{key} must be a nonempty string"))),
    }
}

fn optional_bool(params: &JsonMap, key: &str) -> Result<bool, SessionFailure> {
    match params.get(key) {
        None => Ok(false),
        Some(Json::Bool(value)) => Ok(*value),
        Some(_) => Err(protocol(format!("{key} must be a boolean"))),
    }
}

fn rejected(message: &str) -> DomainError {
    DomainError::command_rejected(message)
}

fn rejected_code(message: &str, code: &str) -> DomainError {
    DomainError::command_rejected_with(message, code, Vec::new())
}

fn runtime_error(message: &str) -> DomainError {
    DomainError::uncaught("RuntimeError", message)
}

/// A Builder workspace, without manufacturing a Campaign Aggregate.
pub fn builder_workspace(storage_root: &Path, context: &SessionContext) -> Result<PathBuf, CodedError> {
    let fields = context.session.fields();
    let protocol = |message: &str| CodedError::rejected(message).with_error_type("OwnerProtocolError");
    if fields.session_id.is_empty() {
        return Err(protocol("Builder session identity is unavailable"));
    }
    match &fields.campaign_id {
        None => Ok(storage_root.join("builder-chats").join(&fields.session_id)),
        Some(campaign_id) if campaign_id.is_empty() => Err(protocol("Builder campaign identity is invalid")),
        Some(campaign_id) => Ok(storage_root.join("campaigns").join(campaign_id)),
    }
}

/// Whether this chat's launch asked for a one-prompt build with web research: the
/// owner records `one_prompt: {text, research}` in the No Ruleset Plan chat's
/// `builder_launch_context` evidence.
fn one_prompt_research(context: &SessionContext) -> bool {
    evidence(context, &["builder_launch_context"], |content| {
        content.get("one_prompt").and_then(|one_prompt| one_prompt.get("research")) == Some(&Json::Bool(true))
    })
    .next()
    .is_some()
}

/// `f"{name} · {label}"[:120].strip()`: a chat name from a publication.
fn chat_name(text: &str) -> String {
    text::strip(&text.chars().take(120).collect::<String>()).to_owned()
}

/// The turn's owner, shared by every callback: the store as `AuthorityOwner`, the runtime that
/// drives its lane-taking operations from a tool's blocking thread, and the paths and packages.
struct TurnOwner {
    owner: Arc<dyn BuilderOwner>,
    store: BlockingStore,
    runtime: tokio::runtime::Handle,
    storage_root: PathBuf,
    bundled: Arc<BundledPackages>,
    session_id: String,
    campaign_id: Option<String>,
    workspace: PathBuf,
}

impl TurnOwner {
    fn handle(&self) -> &StoreHandle {
        &self.store.store
    }

    /// An owner operation that takes its lanes, awaited from a tool's synchronous callback: the
    /// tool runs on the turn (`block_in_place` on a worker) or on a blocking thread.
    /// The owner always runs on a multi-threaded runtime (`sylvia-owner`'s `main` and the
    /// WebUI host's owner process); elsewhere this must be a blocking thread.
    fn block_on<F: std::future::Future>(&self, work: F) -> F::Output {
        match self.runtime.runtime_flavor() {
            tokio::runtime::RuntimeFlavor::MultiThread => {
                tokio::task::block_in_place(|| self.runtime.block_on(work))
            }
            _ => self.runtime.block_on(work),
        }
    }

    /// The automatic chat title, from a tool's blocking thread: the owner's operation, the
    /// session lane, then the store's rename.
    fn rename(&self, title: &str) -> DomainResult<()> {
        self.block_on(self.handle().rename_builder_chat(&self.session_id, title, true))
            .map(drop)
            .map_err(domain_error)
    }

    fn creation_catalog(&self) -> Result<Vec<JsonMap>, StoreError> {
        let owner = Arc::clone(&self.owner);
        self.store.run(move |store| owner.campaign_creation_catalog(store))
    }

    fn participant_catalog(&self) -> DomainResult<Vec<ReusableParticipant>> {
        let owner = Arc::clone(&self.owner);
        self.store.run(move |store| owner.reusable_participant_catalog(store)).map_err(domain_error)
    }

    /// Publishes once; identical Builder retries return the already retained package.
    fn publish_package_candidate(
        &self,
        archive: &[u8],
        install_id: &str,
        expected_closure_sha256: &str,
    ) -> DomainResult<PackageCandidate> {
        let conflict = |message: &str| DomainError::authority("IdempotencyConflict", message);
        let candidate_id = format!("candidate-{install_id}");
        let existing = match LibraryOwner::package_candidate(&self.store, &candidate_id).map_err(domain_error)
        {
            Ok(existing) => {
                if existing.closure_sha256() != expected_closure_sha256 {
                    return Err(conflict("Builder publication identity payload does not match"));
                }
                Some(existing)
            }
            Err(error)
                if error.python_class() == "CommandRejected"
                    && error.code() == Some("candidate_unavailable") =>
            {
                None
            }
            Err(error) => return Err(error),
        };
        let candidate = match existing {
            Some(existing) => existing,
            None => {
                let (session_id, archive, install_id) =
                    (self.session_id.clone(), archive.to_vec(), install_id.to_owned());
                self.store
                    .run(move |store| {
                        sylvia_app::authority::package_candidates::publish_builder_package_candidate(
                            store,
                            &session_id,
                            &archive,
                            &install_id,
                        )
                    })
                    .map_err(domain_error)?
            }
        };
        if candidate.closure_sha256() != expected_closure_sha256 {
            return Err(conflict("Builder publication result does not match materialized closure"));
        }
        Ok(candidate)
    }

    fn publish_ruleset_candidate(
        &self,
        archive: &[u8],
        install_id: &str,
        expected_closure_sha256: &str,
    ) -> DomainResult<JsonMap> {
        let candidate = self.publish_package_candidate(archive, install_id, expected_closure_sha256)?;
        let session_id = self.session_id.clone();
        let session =
            self.store.run(move |store| store.session_context(&session_id)).map_err(domain_error)?;
        if session.session.campaign_id().is_none() {
            let inspection = self
                .block_on(sylvia_app::authority::package_candidates::inspect_package_candidate(
                    self.handle(),
                    candidate.candidate_id(),
                ))
                .map_err(domain_error)?;
            let packages = inspection.get("packages").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
            let primary = packages
                .iter()
                .find(|item| item.get("role").is_some_and(|role| role == "primary"))
                .ok_or_else(|| DomainError::uncaught("StopIteration", ""))?;
            let label = sylvia_domain::json_read::python_text(primary.get("label").unwrap_or(&Json::Null));
            self.rename(&chat_name(&format!("{label} · Ruleset")))?;
        }
        Ok(safe_candidate_projection(&candidate))
    }
}

/// What a tool result may show of a package candidate.
fn safe_candidate_projection(candidate: &PackageCandidate) -> JsonMap {
    let packages: Vec<Json> = candidate
        .package_lock()
        .entries()
        .iter()
        .map(|entry| serde_json::json!({"id": entry.package_id(), "version": entry.version(), "content_sha256": entry.sha256()}))
        .collect();
    let mut projection = JsonMap::new();
    projection.insert("candidate_id".into(), candidate.candidate_id().into());
    projection.insert("status".into(), candidate.status().as_str().into());
    projection.insert("closure_sha256".into(), candidate.closure_sha256().into());
    projection.insert("packages".into(), Json::Array(packages));
    projection.insert("validation_report".into(), Json::Object(candidate.validation_report().clone()));
    projection.insert("activation".into(), "not_performed".into());
    projection
}

/// The agent's [`PlanAuthority`] for an owner-read [`CampaignPlanToolAuthority`]: the same
/// fields, its Setting read through the turn's store.
fn plan_authority(
    store: &BlockingStore,
    sources: CampaignPlanToolAuthority<'_, BlockingStore>,
) -> PlanAuthority {
    let (reader, setting, paths) = (store.clone(), sources.setting.clone(), sources.setting_paths.clone());
    let objects = |items: Vec<Json>| {
        items.into_iter().map(|item| item.as_object().cloned().unwrap_or_default()).collect()
    };
    PlanAuthority {
        ruleset: sources.ruleset,
        setting: sources.setting,
        closure_sha256: sources.closure_sha256,
        setting_paths: sources.setting_paths,
        read_setting: Arc::new(move |path: &str| {
            read_installed_setting(&reader, &setting, &paths, path).map_err(domain_error)
        }),
        setting_knowledge_ids: sources.setting_knowledge_ids,
        participant_schemas: objects(sources.participant_schemas),
        setting_character_schema: sources.setting_character_schema,
        state_schemas: objects(sources.state_schemas),
    }
}

/// An owner-read [`ReferenceIndex`] as the agent's [`References`].
fn references(store: &BlockingStore, index: ReferenceIndex) -> References {
    let (reader, paths) = (store.clone(), index.paths.clone());
    References { paths, read: Arc::new(move |path: &str| index.read(&reader, path).map_err(domain_error)) }
}

/// `BuilderSourceSelection(owner, storage_root, context, catalog)`, kept across the turn: its
/// selection is rebuilt over the store for each call, with the state it carries.
struct SharedSelection {
    turn: Arc<TurnOwner>,
    context: SessionContext,
    /// `references`, `selectable`.
    state: Mutex<(Option<JsonMap>, bool)>,
}

impl SharedSelection {
    fn with<R>(
        &self,
        call: impl FnOnce(&mut BuilderSourceSelection<'_, BlockingStore>) -> Result<R, StoreError>,
    ) -> DomainResult<R> {
        let turn = &self.turn;
        let catalog: Box<dyn Fn() -> Result<Vec<JsonMap>, StoreError>> = Box::new(|| turn.creation_catalog());
        let mut selection = BuilderSourceSelection::new(
            &turn.store,
            &turn.bundled,
            &turn.storage_root,
            &self.context,
            catalog,
        )
        .map_err(domain_error)?;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        selection.references = state.0.clone();
        let result = call(&mut selection).map_err(domain_error);
        *state = (selection.references.clone(), selection.selectable);
        result
    }

    fn selectable(&self) -> bool {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1
    }

    fn references(&self) -> Option<JsonMap> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0.clone()
    }

    fn candidate(&self) -> DomainResult<Option<PackageCandidate>> {
        self.with(|selection| selection.candidate())
    }

    fn reader(&self) -> DomainResult<Option<References>> {
        let index = self.with(|selection| Ok(selection.reader()?.map(|reader| reader.into_index())))?;
        Ok(index.map(|index| references(&self.turn.store, index)))
    }
}

/// A successful source selection's answer, with the references it captured.
fn selected(references: JsonMap) -> Json {
    Reply::done(vec![("references", Json::Object(references))]).into()
}

impl SourceSelection for SharedSelection {
    fn select(&self, ruleset_id: &str) -> Result<Json, DomainError> {
        self.with(|selection| selection.select(ruleset_id)).map(selected)
    }

    fn select_setting(&self, candidate_id: Option<&str>, setting_id: &str) -> Result<Json, DomainError> {
        self.with(|selection| selection.select_setting(candidate_id, setting_id)).map(selected)
    }
}

/// `LibrarySourceReader(owner, ruleset_id, setting_id)`, over the turn's store.
struct LibraryReader {
    store: BlockingStore,
    ruleset_id: String,
    setting_id: Option<String>,
}

impl LibraryReader {
    fn reader(&self) -> LibrarySourceReader<'_, BlockingStore> {
        LibrarySourceReader {
            owner: &self.store,
            ruleset_id: self.ruleset_id.clone(),
            setting_id: self.setting_id.clone(),
        }
    }
}

impl LibrarySources for LibraryReader {
    fn candidates(&self, query: &str) -> Result<Vec<JsonMap>, DomainError> {
        self.reader().candidates(query).map_err(domain_error)
    }
    fn files(&self, candidate_id: &str) -> Result<JsonMap, DomainError> {
        self.reader().files(candidate_id).map_err(domain_error)
    }
    fn read(&self, candidate_id: &str, path: &str) -> Result<JsonMap, DomainError> {
        self.reader().read(candidate_id, path).map_err(domain_error)
    }
    fn record(&self, candidate_id: &str, prefix: &str) -> Result<JsonMap, DomainError> {
        self.reader().record(candidate_id, prefix).map_err(domain_error)
    }
}

/// A campaign repair chat's `check_campaign_repair`, `propose_campaign_repair` and
/// `drop_private_records`, run on its workspace against the repair's original export and its copy
/// of the GM's private records, with a passing proposal saved beside the backup; none for any
/// other chat. One check runs at a time, since each uses the repair's scratch folder. A chat whose
/// repair is over keeps the tools, and each says so.
fn campaign_repair_tools_for(
    turn: &Arc<TurnOwner>,
    context: &SessionContext,
) -> DomainResult<Vec<super::tools::ToolSpec>> {
    let Some(repair) = evidence(context, &["campaign_repair_context"], |_| true)
        .next()
        .and_then(|content| RepairContext::read(&Json::from(content.clone())))
    else {
        return Ok(Vec::new());
    };
    let folder = Arc::new(repair.folder(&turn.storage_root));
    let still_open = {
        let (root, repair) = (turn.storage_root.clone(), repair.clone());
        Arc::new(move || {
            if repair.is_open(&root) {
                Ok(())
            } else {
                Err("This repair is over: it was applied or cancelled, so there is no copy left to \
                     check. Fix with Builder starts a new one"
                    .to_owned())
            }
        })
    };
    let scratch = check_scratch(&turn.storage_root, &repair.repair_id, "chat");
    let checking: CheckRun = {
        let (turn, folder, running) = (Arc::clone(turn), Arc::clone(&folder), Arc::new(Mutex::new(())));
        let (still_open, entry) = (Arc::clone(&still_open), repair.entry.clone());
        Arc::new(move || {
            still_open()?;
            let _one = running.lock().unwrap_or_else(PoisonError::into_inner);
            turn.block_on(check_open_repair(turn.handle(), &entry, &turn.workspace, &folder, &scratch))
                .map_err(|error| error.to_string())
        })
    };
    let changes: ChangesRun = {
        let (turn, folder) = (Arc::clone(turn), Arc::clone(&folder));
        Arc::new(move || {
            repair_changes(&folder.join(ORIGINAL), &turn.workspace, &folder.join(PRIVATE_RECORDS))
                .map_err(|error| error.to_string())
        })
    };
    let propose: ProposeRun = {
        let (folder, still_open) = (Arc::clone(&folder), Arc::clone(&still_open));
        Arc::new(move |proposal| {
            still_open()?;
            write_proposal(&folder, proposal).map_err(|error| error.to_string())
        })
    };
    let drop: DropRun = Arc::new(move |lines| {
        still_open().map_err(|over| DropRefused::Copy(RepairCopyError::Over(over)))?;
        drop_private_records(&folder.join(PRIVATE_RECORDS), lines)
    });
    campaign_repair_tools(RepairRuns { check: checking, changes, drop, propose })
        .map_err(|error| DomainError::uncaught("RuntimeError", error.message))
}

/// `next(...)` over the chat's evidence: the first evidence content whose `kind` is one of `kinds`
/// and that `also` accepts.
fn evidence<'a>(
    context: &'a SessionContext,
    kinds: &[&str],
    also: impl Fn(&JsonMap) -> bool,
) -> impl Iterator<Item = &'a JsonMap> {
    let kinds: Vec<String> = kinds.iter().map(|kind| (*kind).to_owned()).collect();
    context.messages.iter().filter_map(move |message| {
        let content = message.content();
        let kind = content.get("kind").and_then(Json::as_str);
        (message.kind() == SessionMessageKind::Evidence
            && kind.is_some_and(|kind| kinds.iter().any(|wanted| wanted == kind))
            && also(content))
        .then_some(content)
    })
}

/// `value.get(key, default)` when `value` is a mapping, else `default`.
fn member<'a>(value: Option<&'a Json>, key: &str) -> Option<&'a Json> {
    value.and_then(Json::as_object).and_then(|map| map.get(key))
}

/// The participant subflow's Ruleset and Setting choices: its link's selections, or the parent
/// Interview's saved answers.
fn participant_selections(
    store: &BlockingStore,
    context: &SessionContext,
) -> DomainResult<(Option<Json>, Option<Json>)> {
    let campaign = context.session.campaign_id().is_some();
    let link = evidence(context, &["creation_subflow_link", "builder_launch_context"], |content| {
        campaign || content.get("kind").is_some_and(|kind| kind == "builder_launch_context")
    })
    .next()
    .ok_or_else(|| DomainError::uncaught("StopIteration", ""))?;
    let (mut ruleset_selection, mut setting_selection) = (None, None);
    if let Some(Json::Object(selections)) = link.get("selections") {
        let empty = Json::Object(JsonMap::new());
        let ruleset = selections.get("ruleset").unwrap_or(&empty);
        let setting = selections.get("setting").unwrap_or(&empty);
        let ruleset_value = if ruleset.is_object() { ruleset.get("value").unwrap_or(&empty) } else { &empty };
        let setting_value = if setting.is_object() { setting.get("value").unwrap_or(&empty) } else { &empty };
        if let Json::Object(value) = ruleset_value {
            ruleset_selection = value.get("candidate_id").cloned();
        }
        if let Json::Object(value) = setting_value {
            setting_selection = value.get("setting_id").cloned();
        }
    }
    if let Some(Json::String(parent_session_id)) = link.get("parent_session_id") {
        let parent_id = parent_session_id.clone();
        let parent = store.run(move |store| store.session_context(&parent_id)).map_err(domain_error)?;
        let state = parent
            .messages
            .iter()
            .rfind(|message| {
                message.kind() == SessionMessageKind::Evidence
                    && message.content().get("kind").is_some_and(|kind| kind == "campaign_interview_state")
            })
            .map(|message| message.content().clone())
            .unwrap_or_default();
        let answers = state.get("answers");
        let interview_value = |answer: &str| -> Option<Json> {
            let message_id = member(answers, answer)?;
            let message =
                parent.messages.iter().find(|message| message_id.as_str() == Some(message.message_id()))?;
            message.content().get("interview_value").cloned()
        };
        if let Some(Json::Object(value)) = interview_value("ruleset") {
            ruleset_selection = value.get("candidate_id").cloned();
        }
        if let Some(Json::Object(value)) = interview_value("setting") {
            setting_selection = value.get("setting_id").cloned();
        }
    }
    Ok((ruleset_selection, setting_selection))
}

/// The chat's character publication destination: the Ruleset package, its declarations, the
/// Setting and the Setting's character data schema.
#[derive(Clone, Default)]
struct ParticipantDestination {
    package: Option<PackageLockEntry>,
    declarations: Vec<ParticipantArtifactDeclaration>,
    campaign_setting: Option<PackageBinding>,
    setting_schema: Option<JsonMap>,
}

/// The exact bundled Rift package identity and participant schema.
fn rift_participant_authority(
    bundled: &BundledPackages,
) -> DomainResult<(PackageLockEntry, ParticipantArtifactDeclaration)> {
    let binding = bundled.bundled_rift_authority()?.ruleset.clone();
    let entry = PackageLockEntry::new(
        binding.package_id,
        binding.version,
        binding.content_sha256,
        PackageRole::Primary,
        0,
        Vec::new(),
        Vec::new(),
    )?;
    Ok((entry, bundled.bundled_rift_participant_declaration()?))
}

/// One schema among the chat's declarations: the named one, or the only one.
fn one_declaration<'a>(
    declarations: &'a [ParticipantArtifactDeclaration],
    schema_id: Option<&str>,
) -> DomainResult<&'a ParticipantArtifactDeclaration> {
    let matching: Vec<_> = declarations
        .iter()
        .filter(|item| schema_id.is_none_or(|schema_id| item.schema_id == schema_id))
        .collect();
    match matching.as_slice() {
        [declaration] => Ok(declaration),
        _ => Err(rejected("Choose one of this Ruleset's participant schema IDs")),
    }
}

fn identity_text(value: Option<&Json>) -> String {
    value.map_or_else(|| "None".to_owned(), sylvia_domain::json_read::python_text)
}

/// The submit handler's Builder branch.
pub async fn submit_builder_input(
    owner: Arc<dyn BuilderOwner>,
    session_loop: &CampaignSessionLoop,
    provider: Arc<dyn Provider>,
    context: SessionContext,
    input: BuilderSubmitInput<'_>,
) -> Result<BuilderSubmitted, SessionFailure> {
    let store = owner.store().clone();
    let session_id = input.session_id.clone();
    let campaign_id = context.session.campaign_id().map(str::to_owned);
    // The chat's automatic title.
    let mut fallback_title = None;
    let mut request_title = false;
    if campaign_id.is_none() {
        let chats = {
            let _operation = store.operation().map_err(store_failure)?;
            store.call(|store| store.builder_chat_index()).await.map_err(store_failure)?
        };
        let current = chats.iter().find(|chat| chat.session().session_id() == session_id);
        if current.is_some_and(|chat| chat.display_name() == "New chat") && input.question_answers.is_none() {
            let title = opening_title(&input.user_text);
            if !title.is_empty() {
                store.rename_builder_chat(&session_id, &title, true).await.map_err(store_failure)?;
                fallback_title = Some(title);
                let spoken = super::title::normalized(&input.user_text).chars().count();
                request_title = spoken > TITLE_LIMIT
                    && !context.messages.iter().any(|message| {
                        matches!(message.kind(), SessionMessageKind::User | SessionMessageKind::Talk)
                            || message
                                .content()
                                .get("kind")
                                .is_some_and(|kind| kind == "builder_title_preference")
                    });
            }
        }
    }
    let allow_public_web = optional_bool(input.params, "allow_public_web")?;
    let mut request = SessionRunRequest::new(
        session_id.clone(),
        input.turn_id.clone(),
        required_text(input.params, "attempt_id")?,
        required_text(input.params, "message_id")?,
        input.user_text.clone(),
    );
    request.input_kind =
        if input.builder_start { SessionInputKind::BuilderStart } else { SessionInputKind::User };
    request.builder_question_answers = input.question_answers.clone();
    // The rest of the turn's owner work, before the run, on a blocking thread.
    let turn = Arc::new(TurnOwner {
        owner: Arc::clone(&owner),
        store: BlockingStore::new(store.clone()),
        runtime: tokio::runtime::Handle::current(),
        storage_root: owner.storage_root().to_path_buf(),
        bundled: Arc::clone(owner.bundled()),
        session_id: session_id.clone(),
        campaign_id: campaign_id.clone(),
        workspace: builder_workspace(owner.storage_root(), &context).map_err(coded)?,
    });
    let assembled = {
        let (turn, context) = (Arc::clone(&turn), context.clone());
        let (builder_start, message_id, user_text) =
            (input.builder_start, request.message_id.clone(), request.user_text.clone());
        let _operation = store.operation().map_err(store_failure)?;
        tokio::task::spawn_blocking(move || {
            assemble_turn(
                &turn,
                &context,
                message_id,
                user_text,
                request_title,
                allow_public_web,
                builder_start,
            )
        })
        .await
        .map_err(|error| domain_failure(runtime_error(&error.to_string())))?
        .map_err(domain_failure)?
    };
    let (builder_turn, history_references) = assembled;
    let result = Arc::new(Mutex::new(None));
    let session_provider = Arc::new(BuilderSessionProvider {
        provider,
        workspace: turn.workspace.clone(),
        turn: builder_turn,
        result: Arc::clone(&result),
        prepare: history_references,
    });
    let persist: crate::session_loop::campaign::BuilderPersist = {
        let (owner, result, session_id) = (Arc::clone(&owner), Arc::clone(&result), session_id.clone());
        Box::new(move || {
            Box::pin(async move {
                let prepared = result.lock().unwrap_or_else(PoisonError::into_inner).clone();
                let Some(prepared) = prepared else {
                    return Err(CodedError::new(
                        "internal_error",
                        "Builder provider completed without a result",
                    )
                    .with_error_type("RuntimeError"));
                };
                persist_builder_turn(owner.as_ref(), &session_id, &prepared).await.map(Some)
            })
        })
    };
    let appended = session_loop.run_builder(request, session_provider, persist).await?;
    let prepared = result.lock().unwrap_or_else(PoisonError::into_inner).clone();
    let Some(prepared) = prepared else {
        return Err(coded(
            CodedError::new("internal_error", "Builder provider completed without a result")
                .with_error_type("RuntimeError"),
        ));
    };
    if let Some(suggested) = &prepared.suggested_title {
        // Publication-derived names and explicit user renames take precedence.
        let chats = {
            let _operation = store.operation().map_err(store_failure)?;
            store.call(|store| store.builder_chat_index()).await.map_err(store_failure)?
        };
        let current = chats.iter().find(|chat| chat.session().session_id() == session_id);
        if current.is_some_and(|chat| Some(chat.display_name()) == fallback_title.as_deref()) {
            store.rename_builder_chat(&session_id, suggested, true).await.map_err(store_failure)?;
        }
    }
    Ok(BuilderSubmitted {
        session_id: session_id.clone(),
        tool_calls_made: prepared.tool_calls_made,
        messages: appended,
    })
}

/// The Builder branch's work from `campaign_plan_authority` to `stream_builder_turn`'s
/// arguments: each owner callback the turn's tools call.
#[expect(clippy::too_many_lines, reason = "one sequence of steps, not yet split into smaller functions")]
fn assemble_turn(
    turn: &Arc<TurnOwner>,
    context: &SessionContext,
    message_id: String,
    user_text: String,
    request_title: bool,
    allow_public_web: bool,
    builder_start: bool,
) -> DomainResult<(BuilderTurn, Option<HistoryReferences>)> {
    let store = &turn.store;
    let session = context.session.fields();
    let campaign = turn.campaign_id.clone();
    let plan_skill = matches!(session.selected_skill.as_deref(), None | Some("BUILD CAMPAIGN PLAN"));
    let mut campaign_plan_authority: Option<PlanAuthority> = None;
    // A No Ruleset Plan chat: an independent Builder chat launched from a
    // structured No Ruleset Interview, whose launch context says so. Its Plan, world file and
    // setup proposal are written into its own workspace; the owner copies the Plan files into
    // the Draft at the Start.
    let no_ruleset_plan_chat = campaign.is_none()
        && plan_skill
        && evidence(context, &["builder_launch_context"], |content| {
            content.get("no_ruleset_plan") == Some(&Json::Bool(true))
        })
        .next()
        .is_some();
    if let (Some(campaign_id), true) = (&campaign, plan_skill) {
        let id = campaign_id.clone();
        let lock = store.run(move |store| store.current_package_lock(&id)).map_err(domain_error)?;
        campaign_plan_authority = campaign_plan_sources(store, &lock.package_lock, None)
            .map_err(domain_error)?
            .map(|sources| plan_authority(store, sources));
    }
    let purpose = evidence(context, &["creation_subflow_link", "builder_launch_context"], |content| {
        content
            .get("purpose")
            .and_then(Json::as_str)
            .is_some_and(|purpose| matches!(purpose, "player_character" | "companion"))
    })
    .next()
    .and_then(|content| content.get("purpose").and_then(Json::as_str).map(str::to_owned));
    let (mut ruleset_selection, mut setting_selection) = (None, None);
    if purpose.is_some() {
        (ruleset_selection, setting_selection) = participant_selections(store, context)?;
    }
    let mut destination = ParticipantDestination::default();
    let rift = if purpose.is_some()
        && ruleset_selection == Some(Json::from(sylvia_app::campaign_rift::RIFT_RULESET_ID))
    {
        Some(turn.bundled.bundled_rift_authority()?.clone())
    } else {
        None
    };
    if let Some(rift) = &rift {
        if setting_selection == Some(Json::from(rift.setting.package_id.as_str())) {
            let (package, declaration) = rift_participant_authority(&turn.bundled)?;
            destination.package = Some(package);
            destination.declarations = vec![declaration];
            destination.campaign_setting = Some(rift.setting.clone());
        }
    }
    let saved_references = launch_references(context)?;
    let selection = Arc::new(SharedSelection {
        turn: Arc::clone(turn),
        context: context.clone(),
        state: Mutex::new((None, false)),
    });
    {
        // `BuilderSourceSelection(owner, storage_root, context, catalog)`.
        let catalog: Box<dyn Fn() -> Result<Vec<JsonMap>, StoreError>> = Box::new(|| turn.creation_catalog());
        let initial = BuilderSourceSelection::new(store, &turn.bundled, &turn.storage_root, context, catalog)
            .map_err(domain_error)?;
        *selection.state.lock().unwrap_or_else(PoisonError::into_inner) =
            (initial.references.clone(), initial.selectable);
    }
    let mut library_sources: Option<Arc<dyn LibrarySources>> = None;
    if let Some(saved) = &saved_references {
        // Independent chats always retain their original package and Setting choices.
        destination = ParticipantDestination::default();
        let candidate = launch_candidate(store, context).map_err(domain_error)?;
        let packages = saved.get("packages").and_then(Json::as_array).map_or(&[][..], Vec::as_slice);
        let setting_reference =
            packages.iter().find(|item| item.get("prefix").is_some_and(|prefix| prefix == "setting"));
        if let (Some(candidate), None) = (&candidate, &campaign) {
            let primary = candidate
                .package_lock()
                .entries()
                .iter()
                .find(|entry| entry.role() == PackageRole::Primary)
                .ok_or_else(|| DomainError::uncaught("StopIteration", ""))?;
            library_sources = Some(Arc::new(LibraryReader {
                store: store.clone(),
                ruleset_id: primary.package_id().to_owned(),
                setting_id: setting_reference.map(|setting| identity_text(setting.get("id"))),
            }));
        }
        if let (Some(candidate), Some(setting_reference)) = (&candidate, setting_reference) {
            let setting_id = identity_text(setting_reference.get("id"));
            if plan_skill {
                campaign_plan_authority =
                    campaign_plan_sources(store, candidate.package_lock(), Some(&setting_id))
                        .map_err(domain_error)?
                        .map(|sources| plan_authority(store, sources));
            }
            if purpose.is_some() {
                let package = candidate
                    .package_lock()
                    .entries()
                    .iter()
                    .find(|entry| entry.role() == PackageRole::Primary)
                    .cloned();
                if let Some(package) = &package {
                    destination.declarations = sylvia_app::campaign_library_selection::SelectionOwner::exact_participant_declarations(
                        store,
                        package.package_id(),
                        package.version(),
                        package.sha256(),
                    )
                    .map_err(domain_error)?;
                }
                destination.package = package;
                let binding = PackageBinding {
                    package_id: setting_id.clone(),
                    version: identity_text(setting_reference.get("version")),
                    content_sha256: identity_text(setting_reference.get("content_sha256")),
                };
                destination.setting_schema =
                    campaign_plan_sources(store, candidate.package_lock(), Some(&binding.package_id))
                        .map_err(domain_error)?
                        .and_then(|sources| sources.setting_character_schema);
                destination.campaign_setting = Some(binding);
            }
        }
    }
    // The last successful `open_character_draft` receipt names the character being repaired.
    let mut repair_character: Option<(String, String)> = None;
    for content in evidence(context, &["builder_tool_result"], |content| {
        content.get("tool_name").is_some_and(|name| name == "open_character_draft")
    }) {
        let Some(Json::Object(receipt)) = content.get("result") else { continue };
        if receipt.get("success") != Some(&Json::Bool(true)) {
            continue;
        }
        if let (Some(Json::String(artifact)), Some(Json::String(digest))) =
            (receipt.get("source_artifact_id"), receipt.get("source_content_sha256"))
        {
            repair_character = Some((artifact.clone(), digest.clone()));
        }
    }
    let repair_character = Arc::new(Mutex::new(repair_character));
    let destination = Arc::new(destination);
    let pinned = saved_references.as_ref().and_then(|saved| saved.get("character_profile")).cloned();
    let resolve_source_profile: SourceProfileResolver = {
        let (turn, repair_character, pinned) =
            (Arc::clone(turn), Arc::clone(&repair_character), pinned.clone());
        Arc::new(move |requested: Option<&Json>| -> Result<Option<JsonMap>, DomainError> {
            resolve_profile(&turn, &repair_character, pinned.as_ref(), requested)
        })
    };
    let workspace = turn.workspace.clone();
    let storage_root = turn.storage_root.clone();
    let profile_tools = if campaign.is_none() {
        let session_id = turn.session_id.clone();
        let save_root = storage_root.clone();
        let save: super::character_profile_tools::ProfileSave = Arc::new(move |data: &[u8]| {
            // Save unbound content without selecting or mutating a campaign.
            let canonical =
                canonical_json_bytes(&sylvia_app::character_profiles::validate_character_profile(data)?);
            let saved = sylvia_app::character_profiles::save_character_profile(
                &save_root,
                &format!("{session_id}:{}", sha256_hex(&canonical)),
                data,
            )?;
            Ok(saved.catalog_payload().as_object().cloned().unwrap_or_default())
        });
        let session_id = turn.session_id.clone();
        let import_root = storage_root.clone();
        let import: super::character_profile_tools::ProfileImport = Arc::new(move |data: &[u8]| {
            sylvia_app::character_card_import::save_character_card_import(
                &import_root,
                &format!("{session_id}:card:{}", sha256_hex(data)),
                data,
                None,
            )
        });
        let read_root = storage_root.clone();
        let read: super::character_profile_tools::ProfileRead =
            Arc::new(move |identity: &str, digest: &str| {
                sylvia_app::character_profiles::load_character_profile(&read_root, identity, Some(digest))
            });
        super::character_profile_tools::character_profile_tools(&workspace, save, read, Some(import))
            .map_err(|error| DomainError::uncaught("RuntimeError", error.message))?
    } else {
        Vec::new()
    };
    let publish_ruleset_candidate: RulesetPublisher = {
        let turn = Arc::clone(turn);
        Arc::new(move |archive: &[u8], install_id: &str, expected: &str| {
            turn.publish_ruleset_candidate(archive, install_id, expected)
        })
    };
    let has_declarations = !destination.declarations.is_empty();
    let publish_participant: ParticipantPublisher = {
        let (turn, destination, purpose, resolve) = (
            Arc::clone(turn),
            Arc::clone(&destination),
            purpose.clone(),
            Arc::clone(&resolve_source_profile),
        );
        Arc::new(move |input: &ParticipantInput| {
            publish_participant(&turn, &destination, purpose.as_deref(), &resolve, input)
        })
    };
    let read_participant: ParticipantReader = {
        let (turn, destination, purpose, repair) =
            (Arc::clone(turn), Arc::clone(&destination), purpose.clone(), Arc::clone(&repair_character));
        Arc::new(move |artifact_id: &str, expected: &str, schema_id: Option<&str>| {
            read_participant(
                &turn,
                &destination,
                purpose.as_deref(),
                &repair,
                artifact_id,
                expected,
                schema_id,
            )
        })
    };
    let reuse_participant: ParticipantReader = {
        let (turn, destination, purpose) = (Arc::clone(turn), Arc::clone(&destination), purpose.clone());
        Arc::new(move |artifact_id: &str, expected: &str, schema_id: Option<&str>| {
            reuse_participant(&turn, &destination, purpose.as_deref(), artifact_id, expected, schema_id)
        })
    };
    let completing_required_characters = evidence(context, &["builder_launch_context"], |content| {
        content.get("purpose").is_some_and(|purpose| purpose == "plan")
            && content.get("interview_step").is_some_and(|step| step == "participants")
    })
    .next()
    .is_some();
    let fixed_plan = campaign_plan_authority.clone();
    let selected_plan_authority: Arc<dyn Fn() -> DomainResult<Option<PlanAuthority>> + Send + Sync> = {
        let (selection, fixed) = (Arc::clone(&selection), fixed_plan.clone());
        Arc::new(move || selected_plan(&selection, fixed.as_ref()))
    };
    let check_plan: OwnerCheck = {
        let (turn, selection, selected) =
            (Arc::clone(turn), Arc::clone(&selection), Arc::clone(&selected_plan_authority));
        Arc::new(move || {
            let source = selection.candidate()?;
            let selected_authority = selected()?;
            let (Some(source), Some(authority)) = (&source, &selected_authority) else {
                return Err(rejected("Plan checking needs this chat's saved Setting"));
            };
            sylvia_app::plan_snapshot_materializer::check_plan_draft(
                &turn.store,
                &turn.workspace,
                source.candidate_id(),
                &app_sources(&turn.store, authority),
                completing_required_characters,
            )
            .map_err(domain_error)
        })
    };
    let check_setting: SettingPublisher = {
        let (turn, selection) = (Arc::clone(turn), Arc::clone(&selection));
        Arc::new(move |package_id: &str, version: &str, title: &str| {
            let source = selection.candidate()?;
            let (Some(source), None) = (source, &turn.campaign_id) else {
                return Err(rejected("Setting checking needs this chat's saved Ruleset"));
            };
            sylvia_app::setting_materializer::check_setting_draft(
                &turn.store,
                &turn.workspace,
                source.candidate_id(),
                package_id,
                version,
                title,
            )
            .map_err(domain_error)
        })
    };
    let publish_plan: PlanPublisher = {
        let (turn, selection, selected) =
            (Arc::clone(turn), Arc::clone(&selection), Arc::clone(&selected_plan_authority));
        Arc::new(move || publish_plan(&turn, &selection, &selected, completing_required_characters))
    };
    let publish_setting: SettingPublisher = {
        let (turn, selection) = (Arc::clone(turn), Arc::clone(&selection));
        Arc::new(move |package_id: &str, version: &str, title: &str| {
            publish_setting(&turn, &selection, package_id, version, title)
        })
    };
    let repair_context = evidence(context, &["import_repair_context"], |_| true).next().cloned();
    let repair_tools = match (&repair_context, &campaign) {
        (Some(repair), None) => {
            let checking = {
                let (turn, repair) = (Arc::clone(turn), repair.clone());
                Arc::new(move || run_import_repair(&turn, Some(&repair), false)) as OwnerCheck
            };
            let publishing = {
                let (turn, repair) = (Arc::clone(turn), repair.clone());
                Arc::new(move || run_import_repair(&turn, Some(&repair), true)) as OwnerCheck
            };
            import_repair_tools(checking, publishing)
                .map_err(|error| DomainError::uncaught("RuntimeError", error.message))?
        }
        _ => Vec::new(),
    };
    let mut repair_tools = repair_tools;
    if campaign.is_none() {
        repair_tools.extend(campaign_repair_tools_for(turn, context)?);
    }
    let selectable = selection.selectable();
    let saved_candidate = saved_references
        .as_ref()
        .is_some_and(|saved| saved.get("candidate_id").is_some_and(|id| !id.is_null()));
    let setting_tools = (selectable || saved_candidate) && campaign.is_none();
    let continuation_reader: super::turn::ContinuationReader = {
        let (store, session_id) = (turn.store.clone(), turn.session_id.clone());
        let (provider_id, model_id) = (session.provider_id.clone(), session.model_id.clone());
        Arc::new(move |response_id: &str| {
            let (session_id, response_id, provider_id, model_id) =
                (session_id.clone(), response_id.to_owned(), provider_id.clone(), model_id.clone());
            store
                .run(move |store| {
                    store.provider_continuation(&session_id, &response_id, &provider_id, &model_id)
                })
                .ok()
                .flatten()
                .and_then(|value| value.as_object().cloned())
        })
    };
    let content_refresh: super::source_tools::ContentRefresh = {
        let turn = Arc::clone(turn);
        Arc::new(move || campaign_content_items(&turn))
    };
    let mut tools = BuilderTurnTools {
        participant_declarations: destination.declarations.clone(),
        setting_character_schema: destination.setting_schema.clone(),
        participant_schemas: destination
            .declarations
            .iter()
            .map(|declaration| (declaration.schema_id.clone(), declaration.schema.clone()))
            .collect::<IndexMap<_, _>>(),
        resolve_source_profile: Some(resolve_source_profile),
        publish_ruleset_candidate: Some(publish_ruleset_candidate),
        publish_participant: has_declarations.then_some(publish_participant),
        reuse_participant: has_declarations.then_some(reuse_participant),
        read_participant: has_declarations.then_some(read_participant),
        campaign_plan_authority: if selectable {
            Some(PlanAuthoritySource::Deferred(Arc::clone(&selected_plan_authority)))
        } else {
            campaign_plan_authority.clone().map(|authority| PlanAuthoritySource::Fixed(Box::new(authority)))
        },
        publish_campaign_plan: campaign.is_none().then_some(publish_plan),
        publish_campaign_setting: setting_tools.then(|| Arc::clone(&publish_setting)),
        check_campaign_plan: ((campaign_plan_authority.is_some() || selectable) && campaign.is_none())
            .then_some(check_plan),
        check_campaign_setting: setting_tools.then_some(check_setting),
        repair_tools,
        profile_tools,
        no_ruleset_plan_tools: if no_ruleset_plan_chat {
            super::no_ruleset_tools::no_ruleset_plan_tools(&turn.workspace)
                .map_err(|error| DomainError::uncaught("RuntimeError", error.message))?
        } else {
            Vec::new()
        },
        campaign_content_authority: Some(CampaignContent {
            items: Vec::new(),
            refresh: Some(content_refresh),
        }),
        references: None,
        source_tools: if selectable {
            vec![
                builder_source_tool(Arc::clone(&selection) as Arc<dyn SourceSelection>)
                    .map_err(|error| DomainError::uncaught("RuntimeError", error.message))?,
                builder_setting_source_tool(Arc::clone(&selection) as Arc<dyn SourceSelection>)
                    .map_err(|error| DomainError::uncaught("RuntimeError", error.message))?,
            ]
        } else {
            Vec::new()
        },
        library_sources,
        ..BuilderTurnTools::default()
    };
    // `references=(source_selection.reader if source_selection.selectable else
    // reference_reader(owner, provider_input.history))`: the reader is read when called; the
    // fixed references are read from the history when the provider starts. There too,
    // `stream_builder_turn` reads the Plan authority once for its character declarations
    // (`initial_plan.character_declarations`, used when the chat has none of its own).
    if selectable {
        let selection = Arc::clone(&selection);
        tools.references = Some(Arc::new(move || selection.reader()) as ReferenceSource);
    }
    let history_references: Option<HistoryReferences> = {
        let (store, selection, fixed) = (turn.store.clone(), Arc::clone(&selection), fixed_plan.clone());
        Some(Arc::new(move |history: &SessionContext, turn: &mut BuilderTurn| {
            if !selectable {
                let index = reference_reader(&store, history)
                    .map_err(domain_error)?
                    .map(|reader| reader.into_index());
                let fixed = index.map(|index| Arc::new(references(&store, index)));
                turn.tools.references = Some(Arc::new(move || {
                    Ok(fixed.as_ref().map(|fixed| References {
                        paths: fixed.paths.clone(),
                        read: Arc::clone(&fixed.read),
                    }))
                }) as ReferenceSource);
            }
            let initial_plan =
                if selectable { selected_plan(&selection, fixed.as_ref())? } else { fixed.clone() };
            turn.tools.plan_characters = match initial_plan {
                Some(plan) => Some((
                    app_sources(&store, &plan).character_declarations()?,
                    plan.setting_character_schema.clone(),
                )),
                None => None,
            };
            Ok(())
        }))
    };
    let builder_turn = BuilderTurn {
        message_id,
        user_text,
        request_title,
        continuation_reader: Some(continuation_reader),
        tools,
        allow_public_web,
        research: (no_ruleset_plan_chat && one_prompt_research(context)).then(Research::public),
        application_start: builder_start,
        ids: None,
    };
    Ok((builder_turn, history_references))
}

/// A selected [`PlanAuthority`] as the app's sources, read through the turn's store: the
/// materializers' expected authority.
fn app_sources<'a>(
    store: &'a BlockingStore,
    authority: &PlanAuthority,
) -> CampaignPlanToolAuthority<'a, BlockingStore> {
    CampaignPlanToolAuthority::from_owner(
        store,
        authority.ruleset.clone(),
        authority.setting.clone(),
        authority.closure_sha256.clone(),
        authority.setting_paths.clone(),
        authority.setting_knowledge_ids.clone(),
        authority.participant_schemas.iter().cloned().map(Json::Object).collect(),
        authority.setting_character_schema.clone(),
        authority.state_schemas.iter().cloned().map(Json::Object).collect(),
    )
}

/// `selected_plan_authority()` for a selectable chat: an explicit plain-chat Setting
/// immediately.
fn selected_sources<'a>(
    store: &'a BlockingStore,
    selection: &SharedSelection,
) -> DomainResult<Option<CampaignPlanToolAuthority<'a, BlockingStore>>> {
    let references = selection.references();
    let packages = references
        .as_ref()
        .and_then(|references| references.get("packages"))
        .and_then(Json::as_array)
        .cloned()
        .unwrap_or_default();
    let setting =
        packages.into_iter().find(|item| item.get("prefix").is_some_and(|prefix| prefix == "setting"));
    let source = selection.candidate()?;
    let (Some(setting), Some(source)) = (setting, source) else { return Ok(None) };
    let setting_id = identity_text(setting.get("id"));
    campaign_plan_sources(store, source.package_lock(), Some(&setting_id)).map_err(domain_error)
}

fn selected_plan(
    selection: &SharedSelection,
    fixed: Option<&PlanAuthority>,
) -> DomainResult<Option<PlanAuthority>> {
    if !selection.selectable() {
        return Ok(fixed.cloned());
    }
    let store = &selection.turn.store;
    Ok(selected_sources(store, selection)?.map(|sources| plan_authority(store, sources)))
}

fn resolve_profile(
    turn: &TurnOwner,
    repair_character: &Mutex<Option<(String, String)>>,
    pinned: Option<&Json>,
    requested: Option<&Json>,
) -> Result<Option<JsonMap>, DomainError> {
    if let Some(requested) = requested {
        let valid = requested.as_object().is_some_and(|map| {
            map.len() == 2
                && map.contains_key("artifact_id")
                && map.contains_key("content_sha256")
                && map.values().all(|value| value.as_str().is_some_and(|text| !text.is_empty()))
        });
        if !valid {
            return Err(rejected_code(
                "Supply the source profile's exact identity and hash",
                "character_profile_invalid",
            ));
        }
    }
    let mut provenance: Option<JsonMap> = None;
    if let Some(pinned) = pinned {
        provenance =
            sylvia_app::character_profiles::profile_from_snapshot(pinned)?.provenance().as_object().cloned();
    } else if let Some((artifact, digest)) =
        repair_character.lock().unwrap_or_else(PoisonError::into_inner).clone()
    {
        let original = turn
            .participant_catalog()?
            .into_iter()
            .find(|item| item.artifact_id == artifact && item.content_sha256 == digest);
        let Some(original) = original else {
            return Err(rejected_code("Reopen the saved character before repairing it", "stale_character"));
        };
        provenance = original.source_profile;
    }
    let Some(requested) = requested.and_then(Json::as_object) else { return Ok(provenance) };
    if let Some(provenance) = &provenance {
        let mut same = true;
        for (key, value) in requested {
            let Some(known) = provenance.get(key) else {
                return Err(DomainError::uncaught("KeyError", text::repr(key)));
            };
            if value != known {
                same = false;
                break;
            }
        }
        if same {
            return Ok(Some(provenance.clone()));
        }
    }
    if pinned.is_some() {
        return Err(rejected_code(
            "The profile differs from this chat's original source",
            "stale_character_profile",
        ));
    }
    let profile = sylvia_app::character_profiles::load_character_profile(
        &turn.storage_root,
        &identity_text(requested.get("artifact_id")),
        Some(&identity_text(requested.get("content_sha256"))),
    )?;
    Ok(profile.provenance().as_object().cloned())
}

fn character_label(role: &str) -> &'static str {
    if role == "player_character" {
        "Character"
    } else {
        "Companion"
    }
}

fn publish_participant(
    turn: &TurnOwner,
    destination: &ParticipantDestination,
    purpose: Option<&str>,
    resolve: &SourceProfileResolver,
    input: &ParticipantInput,
) -> Result<JsonMap, DomainError> {
    let (Some(package), Some(setting)) = (&destination.package, &destination.campaign_setting) else {
        return Err(rejected("Participant publication is unavailable"));
    };
    if Some(input.role.as_str()) != purpose {
        return Err(rejected("Participant publication is unavailable"));
    }
    let declaration = one_declaration(&destination.declarations, input.schema_id.as_deref())?;
    let source_profile = resolve(input.source_profile.as_ref())?.map(Json::Object);
    let content_basis = canonical_json_bytes(&serde_json::json!({
        "session_id": turn.session_id,
        "role": input.role,
        "summary": input.summary,
        "authored_profile": input.authored_profile,
        "participant": input.participant,
        "entity_state": input.entity_state,
        "setting_data": input.setting_data,
        "source_profile": source_profile,
    }));
    let suffix: String = sha256_hex(&content_basis).chars().take(24).collect();
    let setting_data = input.setting_data.clone().map(Json::Object);
    let saved = sylvia_app::reusable_participants::save_reusable_participant(
        &turn.storage_root,
        &format!("builder-participant-{suffix}"),
        &input.role,
        &input.summary,
        &Json::from(input.authored_profile.as_str()),
        &Json::Object(input.participant.clone()),
        &Json::Object(input.entity_state.clone()),
        package,
        declaration,
        setting,
        setting_data.as_ref(),
        destination.setting_schema.as_ref(),
        source_profile.as_ref(),
    )?;
    if turn.campaign_id.is_none() {
        turn.rename(&chat_name(&format!("{} · {}", saved.name, character_label(&input.role))))?;
    }
    participant_catalog_payload(&turn.store, &saved).map_err(domain_error)
}

/// The library character for this chat's role.
fn role_source(
    turn: &TurnOwner,
    purpose: Option<&str>,
    artifact_id: &str,
) -> DomainResult<ReusableParticipant> {
    turn.participant_catalog()?
        .into_iter()
        .find(|item| item.artifact_id == artifact_id && Some(item.role.as_str()) == purpose)
        .ok_or_else(|| rejected("The source character is unavailable for this role"))
}

fn read_participant(
    turn: &TurnOwner,
    destination: &ParticipantDestination,
    purpose: Option<&str>,
    repair_character: &Mutex<Option<(String, String)>>,
    artifact_id: &str,
    expected_content_sha256: &str,
    schema_id: Option<&str>,
) -> Result<JsonMap, DomainError> {
    // Read an exact library source for explicit adaptation, without publishing it.
    if destination.package.is_none() || destination.campaign_setting.is_none() {
        return Err(rejected("Character editing needs this chat's saved Setting"));
    }
    let source = role_source(turn, purpose, artifact_id)?;
    if source.content_sha256 != expected_content_sha256 {
        return Err(rejected_code("The source character changed; refresh the catalog", "stale_character"));
    }
    let declaration = one_declaration(&destination.declarations, schema_id)?;
    *repair_character.lock().unwrap_or_else(PoisonError::into_inner) =
        Some((source.artifact_id.clone(), source.content_sha256.clone()));
    let entity_state =
        sylvia_app::compatible_character_copy::authored_character_state(&source.entity_state, declaration)?;
    let mut answer = JsonMap::new();
    answer.insert("schema_id".into(), declaration.schema_id.clone().into());
    answer.insert("summary".into(), source.summary.into());
    answer.insert("authored_profile".into(), source.authored_profile.map_or(Json::Null, Json::from));
    answer.insert("participant".into(), Json::Object(source.participant));
    answer.insert("entity_state".into(), Json::Object(entity_state));
    answer.insert("setting_data".into(), Json::Object(source.setting_data));
    Ok(answer)
}

fn reuse_participant(
    turn: &TurnOwner,
    destination: &ParticipantDestination,
    purpose: Option<&str>,
    artifact_id: &str,
    expected_content_sha256: &str,
    schema_id: Option<&str>,
) -> Result<JsonMap, DomainError> {
    let (Some(package), Some(setting)) = (&destination.package, &destination.campaign_setting) else {
        return Err(rejected("Character reuse needs this chat's saved Setting"));
    };
    let source = role_source(turn, purpose, artifact_id)?;
    let declaration = one_declaration(&destination.declarations, schema_id)?;
    let copy_basis = canonical_json_bytes(&serde_json::json!({
        "session_id": turn.session_id,
        "source": artifact_id,
        "content_sha256": expected_content_sha256,
        "setting": setting.as_payload(),
        "schema_id": declaration.schema_id,
    }));
    let operation_id =
        format!("builder-character-copy-{}", sha256_hex(&copy_basis).chars().take(32).collect::<String>());
    let saved = sylvia_app::compatible_character_copy::copy_compatible_character(
        &turn.storage_root,
        &source,
        expected_content_sha256,
        &sylvia_app::compatible_character_copy::CopyDestination {
            operation_id: &operation_id,
            package,
            declaration,
            campaign_setting: setting,
            setting_character_schema: destination.setting_schema.as_ref(),
        },
    )?;
    if turn.campaign_id.is_none() {
        turn.rename(&chat_name(&format!("{} · {}", saved.name, character_label(&saved.role))))?;
    }
    let mut answer = participant_catalog_payload(&turn.store, &saved).map_err(domain_error)?;
    answer.insert("source_artifact_id".into(), source.artifact_id.into());
    Ok(answer)
}

fn publish_plan(
    turn: &TurnOwner,
    selection: &SharedSelection,
    selected: &Arc<dyn Fn() -> DomainResult<Option<PlanAuthority>> + Send + Sync>,
    completing_required_characters: bool,
) -> Result<(sylvia_app::campaign_plan_materializer::CampaignPlanDraft, Json), DomainError> {
    let selected_authority = selected()?;
    let (Some(authority), None) = (&selected_authority, &turn.campaign_id) else {
        return Err(rejected("Independent Campaign Plan saving is unavailable"));
    };
    let Some(source) = selection.candidate()? else {
        return Err(rejected("Plan publication needs this chat's saved Setting"));
    };
    let expected = app_sources(&turn.store, authority);
    let materialized = sylvia_app::plan_snapshot_materializer::materialize_plan_snapshot_draft(
        &turn.store,
        &turn.workspace,
        source.candidate_id(),
        &expected,
    )
    .map_err(domain_error)?;
    let mut effective = source.clone();
    if materialized.closure_sha256 != source.closure_sha256() {
        let suffix: String =
            sha256_hex(format!("{}:{}", turn.session_id, materialized.closure_sha256).as_bytes())
                .chars()
                .take(32)
                .collect();
        // Runtime admission precedes saving a selectable Plan.
        effective = turn.publish_package_candidate(
            &materialized.archive,
            &format!("builder-plan-snapshot-{suffix}"),
            &materialized.closure_sha256,
        )?;
    }
    let plan = &materialized.plan;
    if completing_required_characters {
        require_completed_plan_characters(&turn.store, effective.candidate_id(), plan)
            .map_err(domain_error)?;
    }
    let validate = |payload: &Json, text: &str| {
        validate_retained_campaign_plan(&turn.store, &turn.bundled, payload, text, None).map_err(domain_error)
    };
    let saved = sylvia_app::reusable_plans::save_reusable_campaign_plan(
        &turn.storage_root,
        &turn.bundled,
        &format!("builder-plan-{}-{}", turn.session_id, plan.content_sha256),
        &Json::Object(plan.payload.clone()),
        &plan.readable_markdown,
        &validate,
        Some(&materialized.archive),
        None,
        None,
    )?;
    let published = sylvia_app::campaign_plan_materializer::publish_campaign_plan_files(
        &turn.workspace,
        saved.plan.clone(),
    )?;
    turn.rename(&chat_name(&format!("{} · Campaign Plan", saved.title)))?;
    Ok((published, Json::Object(saved.catalog_payload())))
}

fn publish_setting(
    turn: &TurnOwner,
    selection: &SharedSelection,
    package_id: &str,
    version: &str,
    title: &str,
) -> Result<JsonMap, DomainError> {
    let source = selection.candidate()?;
    let (Some(source), None) = (source, &turn.campaign_id) else {
        return Err(rejected("Setting publication needs this chat's saved Ruleset"));
    };
    let materialized = sylvia_app::setting_materializer::materialize_setting_draft(
        &turn.store,
        &turn.workspace,
        source.candidate_id(),
        package_id,
        version,
        title,
    )
    .map_err(domain_error)?;
    let suffix: String =
        sha256_hex(format!("{}:{}", turn.session_id, materialized.closure_sha256).as_bytes())
            .chars()
            .take(32)
            .collect();
    let installed = turn.publish_package_candidate(
        &materialized.archive,
        &format!("builder-setting-{suffix}"),
        &materialized.closure_sha256,
    )?;
    let settings = campaign_setting_entries(installed.package_lock());
    let setting =
        settings.first().ok_or_else(|| DomainError::uncaught("IndexError", "tuple index out of range"))?;
    turn.rename(&chat_name(&format!("{title} · Campaign Setting")))?;
    let mut answer = JsonMap::new();
    answer.insert("kind".into(), "campaign_setting".into());
    answer.insert("id".into(), setting.package_id().into());
    answer.insert("version".into(), setting.version().into());
    answer.insert("content_sha256".into(), setting.sha256().into());
    answer.insert("title".into(), title.into());
    answer.insert("candidate_id".into(), installed.candidate_id().into());
    Ok(answer)
}

fn run_import_repair(
    turn: &TurnOwner,
    repair_context: Option<&JsonMap>,
    publishing: bool,
) -> Result<JsonMap, DomainError> {
    let (Some(repair_context), None) = (repair_context, &turn.campaign_id) else {
        return Err(rejected("This chat has no selected import repair"));
    };
    let kind = match repair_context.get("import_kind").and_then(Json::as_str) {
        Some("plan") => sylvia_app::import_repair::RepairKind::Plan,
        _ => sylvia_app::import_repair::RepairKind::Package,
    };
    let materialized =
        sylvia_app::import_repair::materialize_repair_draft(&turn.workspace, kind, &turn.bundled)?;
    if !publishing {
        let mut answer = JsonMap::new();
        answer.insert("status".into(), "valid_draft".into());
        answer.insert("published".into(), false.into());
        answer.insert("state_changed".into(), false.into());
        answer.insert("closure_sha256".into(), materialized.closure_sha256.into());
        return Ok(answer);
    }
    let suffix: String =
        sha256_hex(format!("{}:{}", turn.session_id, materialized.closure_sha256).as_bytes())
            .chars()
            .take(32)
            .collect();
    let installed = turn.publish_package_candidate(
        &materialized.archive,
        &format!("builder-repair-{suffix}"),
        &materialized.closure_sha256,
    )?;
    let receipt = match &materialized.plan {
        Some(plan) => {
            let snapshot = &materialized.archive;
            let validate = |payload: &Json, text: &str| {
                sylvia_app::plan_snapshot::validate_plan_snapshot(snapshot, payload, text)
            };
            let saved = sylvia_app::reusable_plans::save_reusable_campaign_plan(
                &turn.storage_root,
                &turn.bundled,
                &format!("builder-repair-{}-{}", turn.session_id, plan.content_sha256),
                &Json::Object(plan.payload.clone()),
                &plan.readable_markdown,
                &validate,
                Some(snapshot),
                materialized.setup_id.as_deref(),
                materialized.interview_contribution.as_ref(),
            )?;
            saved.catalog_payload()
        }
        None => {
            let mut receipt = JsonMap::new();
            receipt.insert("kind".into(), "package".into());
            receipt.insert("candidate_id".into(), installed.candidate_id().into());
            receipt.insert("closure_sha256".into(), installed.closure_sha256().into());
            receipt
        }
    };
    let mut answer = JsonMap::new();
    answer.insert("status".into(), "published".into());
    answer.insert("published".into(), true.into());
    for (key, value) in receipt {
        answer.insert(key, value);
    }
    Ok(answer)
}

/// Bundled, installed and saved local content for Builder discovery.
fn campaign_content_items(turn: &TurnOwner) -> Result<Vec<JsonMap>, DomainError> {
    let mut items = turn.creation_catalog().map_err(domain_error)?;
    let key = |kind: &Json, id: &Json, version: &Json| {
        (
            sylvia_domain::json_read::python_text(kind),
            sylvia_domain::json_read::python_text(id),
            sylvia_domain::json_read::python_text(version),
        )
    };
    let empty = Json::from("");
    let mut known: Vec<(String, String, String)> = items
        .iter()
        .map(|item| {
            key(
                item.get("kind").unwrap_or(&Json::Null),
                item.get("id").unwrap_or(&Json::Null),
                item.get("version").unwrap_or(&empty),
            )
        })
        .collect();
    for candidate in LibraryOwner::package_candidates(&turn.store).map_err(domain_error)? {
        let settings: Vec<(String, String, String)> = campaign_setting_entries(candidate.package_lock())
            .iter()
            .map(|entry| {
                (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned())
            })
            .collect();
        for entry in candidate.package_lock().entries() {
            let identity =
                (entry.package_id().to_owned(), entry.version().to_owned(), entry.sha256().to_owned());
            let kind = if settings.contains(&identity) {
                "campaign_setting"
            } else if entry.role() == PackageRole::Primary {
                "ruleset"
            } else {
                "package"
            };
            let wanted = (kind.to_owned(), entry.package_id().to_owned(), entry.version().to_owned());
            if known.contains(&wanted) {
                continue;
            }
            known.push(wanted);
            let mut item = JsonMap::new();
            item.insert("kind".into(), kind.into());
            item.insert("id".into(), entry.package_id().into());
            item.insert("version".into(), entry.version().into());
            item.insert("title".into(), entry.package_id().into());
            item.insert("candidate_id".into(), candidate.candidate_id().into());
            item.insert("status".into(), candidate.status().as_str().into());
            items.push(item);
        }
    }
    Ok(items)
}
