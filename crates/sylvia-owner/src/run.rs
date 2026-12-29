//! The owner's run loop.
//!
//! - One tokio runtime.
//! - One blocking thread reads stdin and hands frames to the loop over a channel.
//! - One task owns stdout, so replies never interleave.
//!
//! Ordinary commands run in the loop itself, one after another, so the next one starts only once the
//! previous one is answered. A page's signals about a reply under way, and Stop, don't wait for them:
//! they are answered beside whatever runs. Display reads go to [`DisplayReads`], two at a time.
//! Commands that can wait on a model run as their own tasks and answer whenever they finish.
//!
//! The desktop update's startup check runs before any saved data opens, and again under the
//! ownership lock before migrations. An interrupted update with a native update context starts
//! the recovery-only owner instead.

use crate::commands::params::field;
use crate::commands::sessions::model_settings::model_slash_command;
use crate::desktop_update::drafts::DraftStore;
use crate::desktop_update::launch::Installation;
use crate::desktop_update::service::DesktopUpdateService;
use crate::desktop_update::startup::{owner_startup_context, AuthorizedStartup};
use crate::desktop_update::storage::operation_id;
use crate::diagnostics::{Fields, LocalDiagnostics};
use crate::dispatch;
use crate::dispatch_types::{DispatchContext, DispatchResult, Failure};
use crate::display_reads::DisplayReads;
use crate::method::Method;
use crate::problem_report::{problem_report, Open, ISSUE_PAGE};
use crate::protocol::{self, Frame};
use std::collections::VecDeque;
use std::future::Future;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use sylvia_base::{CodedResult, Json, JsonMap};
use sylvia_store::launch::{acquire_owner, derive_owner_response};
use sylvia_store::StoreThread;
use tokio::sync::mpsc;

/// Read two at a time by [`DisplayReads`], beside other commands.
fn is_display_read(method: Method) -> bool {
    matches!(
        method,
        Method::DisplaySnapshot
            | Method::PlayerProjection
            | Method::PlayerProjectionPage
            | Method::PlayerProjectionUpdate
            | Method::CampaignPanels
            | Method::CampaignPortraits
    )
}

/// A page's signals about a reply that is under way, and Stop: each is answered at once, also while
/// another command is running ([`answer_beside`]).
fn is_stream_signal(method: Method) -> bool {
    matches!(
        method,
        Method::StreamHeartbeat
            | Method::ProviderStreamHeartbeat
            | Method::DisconnectStream
            | Method::DisconnectProviderStream
            | Method::ReconnectStream
            | Method::ReconnectProviderStream
            | Method::NarrationAttemptStatus
            | Method::ProviderStreamStatus
            | Method::InterruptStream
            | Method::InterruptProviderStream
    )
}

/// The request in `frame` when it is a stream signal the owner answers now.
fn stream_signal(frame: &Frame, admits: impl Fn(&Request) -> bool) -> Option<Request> {
    let Frame::Message(request) = frame else { return None };
    let id = request.get("id").and_then(Json::as_str).filter(|id| !id.is_empty());
    validate(request, id)
        .ok()
        .filter(|request| request.method.is_some_and(is_stream_signal) && admits(request))
}

/// Run a command that is answered in its turn. The commands that arrive meanwhile wait behind it,
/// in order, except a stream signal, which is answered beside it: a page that beats, comes back or
/// presses Stop is heard however long the command takes.
async fn answer_beside(
    work: impl Future<Output = Json>,
    frames: &mut mpsc::UnboundedReceiver<Frame>,
    waiting: &mut VecDeque<Frame>,
    admits: impl Fn(&Request) -> bool,
    mut answer: impl FnMut(Request),
) -> Json {
    tokio::pin!(work);
    let mut open = true;
    loop {
        let frame = tokio::select! {
            reply = &mut work => return reply,
            frame = frames.recv(), if open => frame,
        };
        match frame {
            Some(frame) => match stream_signal(&frame, &admits) {
                Some(signal) => answer(signal),
                None => waiting.push_back(frame),
            },
            None => open = false,
        }
    }
}

/// Commands that may wait on a model or its server, and the portrait image read (one file, off the loop): each
/// runs as its own task and answers when it finishes.
fn is_worker(method: Method) -> bool {
    matches!(
        method,
        Method::StartDmSession
            | Method::SubmitSessionInput
            | Method::ManualRetrySession
            | Method::ReadyCampaignCatalog
            | Method::StartReadyCampaign
            | Method::CustomizeReadyCampaign
            | Method::SendCharacterChatMessage
            | Method::PortraitImage
            | Method::OpeningSize
    )
}

/// What an updated application answers before its startup is confirmed.
fn answered_unconfirmed(method: Method) -> bool {
    matches!(
        method,
        Method::DesktopUpdateConfirmStartup
            | Method::DesktopUpdateState
            | Method::Shutdown
            | Method::LoadDesktopDrafts
            | Method::SaveDesktopDrafts
            | Method::CampaignIndex
            | Method::BuilderChatIndex
            | Method::ProviderSettings
            | Method::ModelChoices
            | Method::DisplaySnapshot
            | Method::PlayerProjection
            | Method::PlayerProjectionPage
            | Method::PlayerProjectionUpdate
            | Method::CampaignPanels
            | Method::CampaignPortraits
            | Method::PortraitImage
            | Method::CancelDisplayLoad
            | Method::RecordLocalFault
            | Method::ProblemReport
            | Method::OpenIssuePage
    )
}

/// What the owner answers while update preparation has reserved the app.
fn answered_reserved(method: Method) -> bool {
    matches!(
        method,
        Method::Shutdown
            | Method::DesktopUpdateState
            | Method::DesktopUpdateAbort
            | Method::DesktopUpdateReserve
            | Method::DesktopUpdateShutdown
            | Method::DesktopUpdatePrepare
            | Method::DesktopUpdateDefer
            | Method::DesktopUpdateHandoff
            | Method::LoadDesktopDrafts
            | Method::SaveDesktopDrafts
            | Method::CancelDisplayLoad
            | Method::CampaignIndex
            | Method::BuilderChatIndex
            | Method::ProblemReport
            | Method::OpenIssuePage
    )
}

/// The desktop update state the run loop's gates read, taken before each request.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UpdateGates {
    /// This owner was started to confirm an update restart, and hasn't yet.
    pub startup_unconfirmed: bool,
    /// The update operation that has reserved the app.
    pub reserved_operation: Option<String>,
}

impl UpdateGates {
    /// The refusal written before admitting `method`, if any; an unknown method is refused too.
    /// The startup gate is checked first.
    pub fn refusal(&self, request_id: &str, method: Option<Method>) -> Option<Json> {
        if self.startup_unconfirmed && !method.is_some_and(answered_unconfirmed) {
            let error = protocol::plain_error(
                "update_startup_unconfirmed",
                "Wait for the updated application to confirm startup.",
            );
            return Some(protocol::error_reply(Some(request_id), error));
        }
        if self.reserved_operation.is_some() && !method.is_some_and(answered_reserved) {
            let error = protocol::plain_error(
                "update_in_progress",
                "Update preparation has reserved this app. Finish or cancel it before changing saved work.",
            );
            return Some(protocol::error_reply(Some(request_id), error));
        }
        None
    }
}

/// The session a model-bound command generates for, checked before it runs as a task. `/model`
/// is only a settings command.
pub fn generation_session(method: Method, params: &JsonMap) -> CodedResult<Option<String>> {
    if !matches!(method, Method::SubmitSessionInput | Method::ManualRetrySession | Method::StartDmSession) {
        return Ok(None);
    }
    if method == Method::SubmitSessionInput {
        if let (Some(Json::String(user_text)), Some(Json::Null) | None) =
            (params.get("user_text"), params.get("ooc_text"))
        {
            if model_slash_command(user_text)?.is_some() {
                return Ok(None);
            }
        }
    }
    field(params, "session_id").map(Some)
}

/// The fixed reply text of an internal error.
const INTERNAL_ERROR_MESSAGE: &str = "Sylvia encountered an internal error, not a confirmed provider failure. \
Previously saved work is kept. Try the action again; if it repeats, report this error with the action you were taking.";

/// Exit code of a clean shutdown.
pub const EXIT_OK: i32 = 0;
/// Exit code when startup fails.
pub const EXIT_STARTUP_FAILED: i32 = 2;

/// Where replies go. Once the owner is closing nothing more is written.
#[derive(Clone)]
pub struct Replies {
    sender: mpsc::UnboundedSender<Json>,
    closing: Arc<AtomicBool>,
}

impl Replies {
    /// Write one reply unless the owner is closing.
    pub fn send(&self, reply: Json) {
        if !self.closing.load(Ordering::SeqCst) {
            let _ = self.sender.send(reply);
        }
    }
}

/// A command running as its own task, counted until it is dropped.
struct Admitted(Arc<AtomicUsize>);

impl Admitted {
    fn new(running: &Arc<AtomicUsize>) -> Self {
        running.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(running))
    }

    /// Runs the command and writes its answer. The command has finished before it is answered:
    /// whoever has the answer finds it done.
    async fn answer(self, work: impl std::future::Future<Output = Json>, write: impl FnOnce(Json)) {
        let reply = work.await;
        drop(self);
        write(reply);
    }
}

impl Drop for Admitted {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Serve one owner session over the given streams and return the process exit code.
pub async fn run<R, W>(input: R, output: W) -> i32
where
    R: BufRead + Send + 'static,
    W: Write + Send + 'static,
{
    let (frame_sender, mut frames) = mpsc::unbounded_channel::<Frame>();
    let (mode_sender, mode) = std::sync::mpsc::channel::<InputMode>();
    std::thread::Builder::new()
        .name("sylvia-owner-stdin".into())
        .spawn(move || read_frames(input, &frame_sender, &mode))
        .expect("the stdin reader thread starts");

    let (reply_sender, replies) = mpsc::unbounded_channel::<Json>();
    let writer = tokio::task::spawn_blocking(move || write_replies(output, replies));
    let replies = Replies { sender: reply_sender, closing: Arc::new(AtomicBool::new(false)) };

    let code = serve(&mut frames, &replies, &mode_sender).await;
    // Dropping the last sender lets the writer drain what is queued and stop.
    drop(replies);
    let _ = writer.await;
    code
}

/// How the stdin thread reads after the launch envelope: owner messages, or the raw lines the
/// recovery-only owner reads as its own bounded requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InputMode {
    Owner,
    Recovery,
}

fn read_frames(
    mut input: impl BufRead,
    frames: &mpsc::UnboundedSender<Frame>,
    mode: &std::sync::mpsc::Receiver<InputMode>,
) {
    let first = protocol::read_message(&mut input);
    let last = matches!(first, Frame::End | Frame::Fatal(_));
    if frames.send(first).is_err() || last {
        return;
    }
    // The serve loop decides, from the launch envelope, how the rest is read.
    let Ok(mode) = mode.recv() else { return };
    loop {
        let (frame, last) = match mode {
            InputMode::Owner => {
                let frame = protocol::read_message(&mut input);
                let last = matches!(frame, Frame::End | Frame::Fatal(_));
                (frame, last)
            }
            InputMode::Recovery => {
                let line = protocol::read_raw_line(&mut input);
                let last = !matches!(line, crate::desktop_update::recovery_service::RecoveryLine::Line(_));
                (Frame::Raw(line), last)
            }
        };
        if frames.send(frame).is_err() || last {
            return;
        }
    }
}

fn write_replies(mut output: impl Write, mut replies: mpsc::UnboundedReceiver<Json>) {
    while let Some(reply) = replies.blocking_recv() {
        if protocol::write_message(&mut output, &reply).is_err() {
            return;
        }
    }
}

/// The owner's shared state while it serves.
struct Owner {
    context: DispatchContext,
    diagnostics: Arc<LocalDiagnostics>,
    /// Opened on first use.
    drafts: Mutex<Option<Arc<DraftStore>>>,
    /// Made on first use.
    updates: Mutex<Option<Arc<DesktopUpdateService>>>,
    /// The native update context, when the launch gave a valid one.
    update_installation: Option<Installation>,
    /// The update restart this owner was started to confirm.
    update_startup: Mutex<Option<AuthorizedStartup>>,
    update_start_confirmed: AtomicBool,
    /// Set once the owner is closing; the updater's reservation check reads it.
    closing: Arc<AtomicBool>,
}

impl Owner {
    /// The gates' view of the update state.
    fn gates(&self) -> UpdateGates {
        UpdateGates {
            startup_unconfirmed: self.update_startup.lock().expect("update startup lock").is_some()
                && !self.update_start_confirmed.load(Ordering::SeqCst),
            reserved_operation: self.context.leases.desktop_update_operation(),
        }
    }

    /// The update service, made on first use with the run loop's reservation callbacks.
    fn updates(&self) -> Arc<DesktopUpdateService> {
        let mut slot = self.updates.lock().expect("updates lock");
        if let Some(service) = &*slot {
            return Arc::clone(service);
        }
        let (leases, closing) = (self.context.leases.clone(), Arc::clone(&self.closing));
        let reserved: crate::desktop_update::service::Reserved = Arc::new(move |identity: &str| {
            !closing.load(Ordering::SeqCst) && leases.desktop_update_operation().as_deref() == Some(identity)
        });
        let leases = self.context.leases.clone();
        let release: crate::desktop_update::service::Release =
            Arc::new(move |identity: &str| leases.abort_desktop_update(identity));
        // The store's coherent online backup, called from the update controller's blocking
        // worker.
        let store = self.context.store.clone();
        let backup: crate::desktop_update::service::Backup = Arc::new(move |target: &Path| {
            let target = target.to_path_buf();
            store
                .call_blocking(move |store| store.backup_database(&target))
                .map_err(crate::commands::params::store_error)
        });
        let service = Arc::new(DesktopUpdateService::new(
            &self.context.storage_root,
            self.update_installation.clone(),
            Some(backup),
            Some(reserved),
            Some(release),
        ));
        *slot = Some(Arc::clone(&service));
        service
    }
}

/// An interrupted update met a native update context, so this owner serves only update
/// recovery. It opens no store, migrates nothing and reads no campaign. A failure ends it
/// without a reply.
async fn serve_recovery(
    frames: &mut mpsc::UnboundedReceiver<Frame>,
    replies: &Replies,
    envelope: JsonMap,
) -> i32 {
    use crate::desktop_update::recovery_service::{
        recovery_launch, recovery_step, RecoveryLine, RecoveryStep,
    };
    let Some(Ok(launched)) = blocking(move || recovery_launch(&envelope)).await else {
        return startup_failed();
    };
    replies.send(launched.ready);
    let service = Arc::new(launched.service);
    loop {
        let line = match frames.recv().await {
            Some(Frame::Raw(line)) => line,
            _ => RecoveryLine::End,
        };
        let step_service = Arc::clone(&service);
        match blocking(move || recovery_step(&step_service, line)).await {
            Some(RecoveryStep::Reply(reply)) => replies.send(reply),
            Some(RecoveryStep::Closed(reply)) => {
                replies.send(reply);
                return EXIT_OK;
            }
            Some(RecoveryStep::End) => return EXIT_OK,
            Some(RecoveryStep::Failed) | None => return startup_failed(),
        }
    }
}

/// The fixed refusal when the update startup check fails.
fn update_recovery_refusal() -> Json {
    let mut error = JsonMap::new();
    error.insert("code".into(), "update_recovery_required".into());
    error.insert(
        "message".into(),
        "The interrupted update must be reconciled before opening saved data.".into(),
    );
    let mut reply = JsonMap::new();
    reply.insert("ok".into(), false.into());
    reply.insert("type".into(), "update_recovery_required".into());
    reply.insert("error".into(), Json::Object(error));
    Json::Object(reply)
}

/// After `ready`, warm the package runtimes a player is likely to open first (the active
/// campaigns' Rulesets and the bundled SRD Lite), so the first campaign open doesn't wait for a
/// cold parse. Neither `ready` nor any command waits for it: the store thread only reads the
/// bytes, a short job per package queued like any command's, and the parses run one at a time on
/// a thread of their own at idle priority, so they take only CPU the player and the owner leave
/// unused, with no store work held. A plain thread, so a parse still running when
/// the owner exits never holds the exit up. A campaign opened during a parse waits only for the
/// rest of it (`package_runtime`'s cache shares a parse in flight), and replies are unchanged.
fn warm_package_runtimes(
    store: &sylvia_store::StoreHandle,
    bundled: &Arc<sylvia_app::bundled_packages::BundledPackages>,
) {
    use sylvia_app::package_runtime::WarmupPriority;
    use sylvia_app::runtime_warmup::{newer_bundled, read_runtime, runtimes_to_warm, that_fit, warm};
    let (store, bundled) = (store.clone(), Arc::clone(bundled));
    tokio::spawn(async move {
        let listed = Arc::clone(&bundled);
        let Ok(packages) = store.call(move |store| runtimes_to_warm(store, &listed)).await else {
            return;
        };
        let mut runtimes = Vec::new();
        for package in packages {
            let wanted = package.clone();
            if let Ok(Some(bytes)) = store.call(move |store| read_runtime(store, &wanted)).await {
                runtimes.push((package, bytes));
            }
        }
        if !runtimes.is_empty() {
            let _ = std::thread::Builder::new().name("runtime-warmup".into()).spawn(move || {
                let priority = crate::background_priority::lower_current_thread()
                    .map(|lowered| Arc::new(lowered) as Arc<dyn WarmupPriority>);
                let runtimes = that_fit(&[], runtimes);
                warm(&runtimes, priority.as_ref());
                // An older campaign's options also read the newer rules this app ships.
                let newer = that_fit(&runtimes, newer_bundled(&runtimes, &bundled));
                warm(&newer, priority.as_ref());
            });
        }
    });
}

impl sylvia_app::package_runtime::WarmupPriority for crate::background_priority::Lowered {
    fn raise(&self) -> bool {
        crate::background_priority::Lowered::raise(self)
    }

    fn lower(&self) {
        crate::background_priority::Lowered::lower(self);
    }
}

/// After `ready`, read the bundled Rulesets, Setting and Plans New Campaign lists, so the
/// Interview's first catalog doesn't wait for them. Pure reads into the bundle's own caches, on an
/// idle-priority thread of their own, with no store work; a catalog asked for meanwhile reads them
/// itself and replies the same.
fn warm_bundled_content(bundled: &Arc<sylvia_app::bundled_packages::BundledPackages>) {
    let bundled = Arc::clone(bundled);
    let _ = std::thread::Builder::new().name("bundled-content-warmup".into()).spawn(move || {
        crate::background_priority::lower_current_thread();
        let _ = bundled.bundled_campaign_content_catalog();
    });
}

/// Run blocking store work (opening, closing) off the runtime's worker threads.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(work).await.ok()
}

async fn serve(
    frames: &mut mpsc::UnboundedReceiver<Frame>,
    replies: &Replies,
    mode: &std::sync::mpsc::Sender<InputMode>,
) -> i32 {
    // The first message must be a valid launch envelope. Any failure here ends the owner
    // without a reply ("Sylvia GM owner startup failed" on stderr).
    let launching: Instant;
    let launched = match frames.recv().await {
        Some(Frame::Message(envelope)) => {
            launching = Instant::now();
            let launch_envelope = envelope.clone();
            match blocking(move || launch(&launch_envelope)).await {
                Some(Ok(launched)) => launched,
                Some(Err(LaunchFailure::Update { recovery })) => {
                    if recovery {
                        let _ = mode.send(InputMode::Recovery);
                        return serve_recovery(frames, replies, envelope).await;
                    }
                    // No authority acquisition, schema migration or provider work occurred.
                    replies.send(update_recovery_refusal());
                    return EXIT_STARTUP_FAILED;
                }
                _ => {
                    // An existing profile on a drive the store refuses fails its pre-migration
                    // backup here; say which kind of drive.
                    let database = envelope
                        .get("database_path")
                        .and_then(Json::as_str)
                        .and_then(|text| resolve_database_path(Path::new(text)));
                    // Saved data a newer Sylvia GM wrote is refused by the store's identity
                    // check; say that, so the player updates instead of suspecting damage.
                    if database.as_deref().is_some_and(sylvia_store::saved_data_is_newer) {
                        let code = crate::startup_refusal::SAVED_DATA_NEWER_VERSION;
                        replies.send(crate::startup_refusal::newer_version_reply());
                        eprintln!("Sylvia GM owner startup refused: {code}");
                        return EXIT_STARTUP_FAILED;
                    }
                    if let Some((code, filesystem)) =
                        database.and_then(|database| crate::startup_refusal::for_database(&database))
                    {
                        replies.send(crate::startup_refusal::reply(code, filesystem.as_deref()));
                        eprintln!("Sylvia GM owner startup refused: {code}");
                        return EXIT_STARTUP_FAILED;
                    }
                    return startup_failed();
                }
            }
        }
        _ => return startup_failed(),
    };
    let _ = mode.send(InputMode::Owner);
    let Launched { context, response_hex, store_thread, installation, startup, opened } = launched;
    let diagnostics = Arc::new(LocalDiagnostics::new(&context.storage_root));
    diagnostics.record_startup_step("startup_open_store", opened);
    // A provider's coded warnings, such as a tool result Claude Code would not show the GM.
    let warned = Arc::clone(&diagnostics);
    sylvia_provider::log::set_warning_sink(Arc::new(move |code: &str| {
        warned.record("provider_warning", Fields { error_code: Some(code), ..Fields::default() });
    }));
    let owner = Arc::new(Owner {
        diagnostics,
        context,
        drafts: Mutex::new(None),
        updates: Mutex::new(None),
        update_installation: installation,
        update_startup: Mutex::new(startup),
        update_start_confirmed: AtomicBool::new(false),
        closing: Arc::clone(&replies.closing),
    });
    // Prepare storage, preinstall the bundled SRD and Riichi packages, then migrate any former
    // campaign-creation content chats. Each step's duration goes to local diagnostics, a failed
    // step's included.
    let bundled = Arc::clone(&owner.context.bundled);
    let storage_root = owner.context.storage_root.clone();
    let step_diagnostics = Arc::clone(&owner.diagnostics);
    let prepared = owner
        .context
        .store
        .call(move |store| {
            let timed = |step: &str, work: &mut dyn FnMut() -> sylvia_store::StoreResult<()>| {
                let started = Instant::now();
                let result = work();
                step_diagnostics.record_startup_step(step, started.elapsed());
                result
            };
            timed("startup_prepare_storage", &mut || store.prepare_new_campaign_storage())?;
            let mut installed = None;
            timed("startup_preinstall_srd", &mut || {
                installed = crate::preinstall::preinstall_bundled_srd(store, &bundled)?;
                Ok(())
            })?;
            if let Some(install) = installed {
                let step = match install.validation {
                    crate::preinstall::SrdValidation::Pinned => "startup_srd_validation_pinned",
                    crate::preinstall::SrdValidation::Full => "startup_srd_validation_full",
                };
                step_diagnostics.record_startup_step(step, install.validating);
            }
            timed("startup_preinstall_riichi", &mut || {
                crate::preinstall::preinstall_bundled_riichi(store, &bundled)
            })?;
            timed("startup_builder_chats", &mut || {
                crate::creation_catalog::migrate_legacy_builder_chats(store, &bundled, &storage_root)
                    .map(drop)
            })
        })
        .await;
    if prepared.is_err() {
        // A new profile on a drive the store refuses fails its first pre-migration backup here:
        // recorded and reported as that kind of drive, not as an internal error.
        let refusal =
            crate::startup_refusal::for_database(&owner.context.storage_root.join("authority.sqlite3"));
        let code = refusal.as_ref().map_or("internal_error", |(code, _)| code);
        owner.diagnostics.record(
            "owner_failed",
            Fields { outcome: Some("error"), error_code: Some(code), ..Fields::default() },
        );
        if let Some((code, filesystem)) = &refusal {
            replies.send(crate::startup_refusal::reply(code, filesystem.as_deref()));
        }
        close_owner(owner, store_thread).await;
        if let Some((code, _)) = refusal {
            eprintln!("Sylvia GM owner startup refused: {code}");
            return EXIT_STARTUP_FAILED;
        }
        return startup_failed();
    }
    // A testing launch records Full Audit from the start, in memory only, as the command does.
    if std::env::var_os("SYLVIA_GM_TEST_FULL_AUDIT").is_some_and(|value| value == "1") {
        owner.context.store.narration().set_admin_full_audit(true);
    }
    // Finish Builder source purges a crash interrupted. A failure ends the launch as the
    // preparation's does.
    let storage_root = owner.context.storage_root.clone();
    let reconciling = Instant::now();
    let reconciled = owner
        .context
        .store
        .call(move |store| {
            let live: std::collections::HashSet<String> =
                store.campaign_index_entries()?.into_iter().map(|entry| entry.campaign_id).collect();
            sylvia_store::builder_sources::reconcile_builder_source_purges(
                &storage_root,
                &live,
                &mut |operation, campaign| {
                    sylvia_app::authority::lifecycle::campaign_purge_receipt_exists(
                        store, operation, campaign,
                    )
                },
            )
        })
        .await;
    owner.diagnostics.record_startup_step("startup_purge_reconcile", reconciling.elapsed());
    if reconciled.is_err() {
        owner.diagnostics.record(
            "owner_failed",
            Fields { outcome: Some("error"), error_code: Some("internal_error"), ..Fields::default() },
        );
        close_owner(owner, store_thread).await;
        return startup_failed();
    }
    let mut ready = JsonMap::new();
    ready.insert("ok".into(), Json::Bool(true));
    ready.insert("type".into(), Json::String("ready".into()));
    ready.insert("response_hex".into(), Json::String(response_hex));
    owner.diagnostics.record_startup_step("startup_total", launching.elapsed());
    // Before any command can parse: the bundled SRD runtime's hash from the compiled-in pin.
    crate::preinstall::trust_pinned_srd_runtime(crate::preinstall::srd_pin().as_ref());
    replies.send(Json::Object(ready));
    warm_package_runtimes(&owner.context.store, &owner.context.bundled);
    warm_bundled_content(&owner.context.bundled);

    let display_reads = {
        let written = replies.clone();
        let cancelled = replies.clone();
        DisplayReads::new(
            Arc::new(move |reply| written.send(reply)),
            Arc::new(move |request_id: &str| {
                let error = protocol::plain_error(
                    "display_load_cancelled",
                    "This display load is no longer selected",
                );
                cancelled.send(protocol::error_reply(Some(request_id), error));
            }),
        )
    };
    let mut workers = tokio::task::JoinSet::new();
    let running = Arc::new(AtomicUsize::new(0));
    // Answers to stream signals. They are not admitted work, so an update does not wait for them.
    let mut signals = tokio::task::JoinSet::new();
    let answer_signal = |signals: &mut tokio::task::JoinSet<()>, request: Request| {
        let (owner, replies) = (Arc::clone(&owner), replies.clone());
        signals.spawn(async move {
            let Request { id, name, method, params, .. } = request;
            replies.send(execute_request(&owner, &id, &name, method, &params).await);
        });
    };
    // What arrived while a command was answered in its turn.
    let mut waiting = VecDeque::new();

    let code = loop {
        let frame = match waiting.pop_front() {
            Some(frame) => Some(frame),
            None => tokio::select! {
                frame = frames.recv() => frame,
                Some(_) = workers.join_next(), if !workers.is_empty() => continue,
                Some(_) = signals.join_next(), if !signals.is_empty() => continue,
            },
        };
        let request = match frame {
            None | Some(Frame::End) => break EXIT_OK,
            Some(Frame::Fatal(_)) => {
                owner.diagnostics.record(
                    "owner_failed",
                    Fields {
                        outcome: Some("error"),
                        error_code: Some("internal_error"),
                        ..Fields::default()
                    },
                );
                break EXIT_STARTUP_FAILED;
            }
            Some(Frame::Invalid(message)) => {
                send_invalid(replies, None, message);
                continue;
            }
            Some(Frame::Message(request)) => request,
            // Raw lines are read only for the recovery-only owner, never in this loop.
            Some(Frame::Raw(_)) => continue,
        };
        let id = request.get("id").and_then(Json::as_str).filter(|id| !id.is_empty());
        let Request { id, name, method, params, load_id } = match validate(&request, id) {
            Ok(request) => request,
            Err(message) => {
                send_invalid(replies, id, &message);
                continue;
            }
        };

        if let Some(refusal) = owner.gates().refusal(&id, method) {
            replies.send(refusal);
            continue;
        }
        let Some(method) = method else {
            let reply = execute_request(&owner, &id, &name, None, &params).await;
            replies.send(reply);
            continue;
        };
        match method {
            Method::DesktopUpdateReserve | Method::DesktopUpdateAbort | Method::DesktopUpdateShutdown => {
                // Workers still running count as admitted work.
                let busy = running.load(Ordering::SeqCst) > 0 || !display_reads.idle();
                let (reply, closed) = update_lifecycle(&owner, &id, method, &params, busy);
                replies.send(reply);
                if closed {
                    // An idle owner closes; no provider cancellation or replay.
                    break EXIT_OK;
                }
            }
            Method::Shutdown => {
                let mut result = JsonMap::new();
                result.insert("status".into(), Json::String("closed".into()));
                replies.send(protocol::ok_reply(&id, Json::Object(result)));
                break EXIT_OK;
            }
            Method::CancelDisplayLoad => {
                display_reads.cancel(load_id.as_deref().expect("validated"));
                let mut result = JsonMap::new();
                result.insert("status".into(), Json::String("cancelled".into()));
                replies.send(protocol::ok_reply(&id, Json::Object(result)));
            }
            _ if is_display_read(method) => {
                let owner = Arc::clone(&owner);
                let request_id = id.clone();
                display_reads.submit(
                    id,
                    load_id,
                    Box::pin(async move {
                        execute_request(&owner, &request_id, &name, Some(method), &params).await
                    }),
                );
            }
            _ if is_stream_signal(method) => {
                answer_signal(&mut signals, Request { id, name, method: Some(method), params, load_id });
            }
            _ if is_worker(method) => {
                if let Err(error) = generation_session(method, &params) {
                    // Refused before it runs: a `request_rejected` record, and a reply with
                    // only code and message.
                    owner.diagnostics.record(
                        "request_rejected",
                        Fields {
                            operation: Some(&name),
                            outcome: Some("error"),
                            error_code: Some("command_rejected"),
                            error_type: Some(error.error_type.unwrap_or("CommandRejected")),
                            message: Some(&error.message),
                            ..Fields::default()
                        },
                    );
                    replies.send(protocol::error_reply(
                        Some(&id),
                        protocol::plain_error(&error.code, &error.message),
                    ));
                    continue;
                }
                let owner = Arc::clone(&owner);
                let replies = replies.clone();
                let admitted = Admitted::new(&running);
                workers.spawn(async move {
                    let work = execute_request(&owner, &id, &name, Some(method), &params);
                    admitted.answer(work, |reply| replies.send(reply)).await;
                });
            }
            _ => {
                let reply = answer_beside(
                    execute_request(&owner, &id, &name, Some(method), &params),
                    frames,
                    &mut waiting,
                    |signal| owner.gates().refusal(&signal.id, signal.method).is_none(),
                    |signal| answer_signal(&mut signals, signal),
                )
                .await;
                replies.send(reply);
            }
        }
    };

    // Stop writing, let running display reads finish, give workers five seconds, then the
    // last diagnostics write.
    replies.closing.store(true, Ordering::SeqCst);
    let updates = owner.updates.lock().expect("updates lock").clone();
    if let Some(updates) = updates {
        updates.close().await;
    }
    display_reads.close().await;
    // Refuse new work, cancel each provider stream and interrupt each tracked narration, then
    // drain the running operations, interrupt every live narration attempt, clear the owner's
    // memory and close the store. It runs outside any held operation, before the workers are
    // joined.
    owner.context.leases.shutdown().await;
    // Shutdown continues whatever closing the store answers.
    let _ = sylvia_app::authority::owner_close::close_owner(&owner.context.store).await;
    let deadline = tokio::time::sleep(Duration::from_secs(5));
    tokio::pin!(deadline);
    while !workers.is_empty() {
        tokio::select! {
            _ = workers.join_next() => {}
            () = &mut deadline => break,
        }
    }
    // Workers still running after five seconds are abandoned.
    workers.abort_all();
    while workers.join_next().await.is_some() {}
    signals.shutdown().await;
    close_owner(owner, store_thread).await;
    code
}

/// Close the store, then write diagnostics for the last time. The store thread ends once every
/// handle is dropped; a handler task still holding one gets five seconds.
async fn close_owner(owner: Arc<Owner>, store_thread: StoreThread) {
    let diagnostics = Arc::clone(&owner.diagnostics);
    drop(owner);
    let joined = blocking(move || store_thread.join());
    let _ = tokio::time::timeout(Duration::from_secs(5), joined).await;
    let _ = blocking(move || diagnostics.close()).await;
}

/// `desktop_update_reserve`, `desktop_update_abort` and `desktop_update_shutdown`, answered
/// without a diagnostics record. Returns the reply and whether the owner now closes. `busy`:
/// a worker or display read is still running.
fn update_lifecycle(
    owner: &Owner,
    request_id: &str,
    method: Method,
    params: &JsonMap,
    busy: bool,
) -> (Json, bool) {
    let outcome = (|| -> Result<&'static str, sylvia_base::CodedError> {
        if params.len() != 1 || !params.contains_key("operation_id") {
            return Err(sylvia_base::CodedError::rejected("Unsupported update lifecycle request"));
        }
        let identity = operation_id(&params["operation_id"])?;
        let updates = owner.updates.lock().expect("updates lock").clone();
        if method == Method::DesktopUpdateAbort {
            if let Some(updates) = &updates {
                updates.abort_preparation(&identity)?;
            }
            owner.context.leases.abort_desktop_update(&identity)?;
            return Ok("aborted");
        }
        if busy || updates.as_ref().is_some_and(|updates| updates.preparing()) {
            return Err(sylvia_base::CodedError::new(
                "update_busy",
                "Finish admitted work and loading before updating",
            ));
        }
        if method == Method::DesktopUpdateReserve {
            owner.context.leases.begin_desktop_update(&identity)?;
            return Ok("reserved");
        }
        let reserved = owner.context.leases.desktop_update_operation();
        if reserved.as_deref() == Some(identity.as_str()) {
            if let Some(updates) = &updates {
                updates.arm_shutdown(&identity)?;
            }
            return Ok("closed");
        }
        Err(sylvia_base::CodedError::new("stale_update_operation", "This update reservation is stale"))
    })();
    match outcome {
        Ok(status) => {
            let mut result = JsonMap::new();
            result.insert("status".into(), status.into());
            (protocol::ok_reply(request_id, Json::Object(result)), status == "closed")
        }
        Err(error) => (
            protocol::error_reply(Some(request_id), protocol::plain_error(&error.code, &error.message)),
            false,
        ),
    }
}

/// Only an owner started to confirm an update restart
/// answers it. The native host must name the same version, target and distribution. The
/// first confirmation discards the updater's boot-time recovery projection.
async fn confirm_update_startup(owner: &Owner, params: &JsonMap) -> DispatchResult {
    let confirmed = {
        let mut startup = owner.update_startup.lock().expect("update startup lock");
        let Some(startup) = startup.as_mut().filter(|_| params.len() == 1 && params.contains_key("host"))
        else {
            return Err(Failure::protocol("No update startup is awaiting confirmation"));
        };
        let mut expected = JsonMap::new();
        expected.insert("version".into(), startup.version.clone().into());
        expected.insert("target".into(), startup.installation.target.clone().into());
        expected.insert("distribution".into(), startup.installation.distribution.clone().into());
        if params["host"] != Json::Object(expected) {
            return Err(Failure::protocol("The native startup context changed"));
        }
        startup.confirm().map_err(Failure::from)?
    };
    let already = owner.update_start_confirmed.swap(confirmed, Ordering::SeqCst);
    if confirmed && !already {
        let updates = owner.updates.lock().expect("updates lock").clone();
        if let Some(updates) = updates {
            updates.startup_completed().await;
        }
    }
    let mut result = JsonMap::new();
    result.insert("status".into(), if confirmed { "confirmed" } else { "waiting_for_helper" }.into());
    Ok(Json::Object(result))
}

/// Run one command and build its reply. Every reply is recorded in local diagnostics, and an
/// error reply carries the record's identity as `diagnostic_id`. `method` is `None` for a name
/// the owner doesn't know.
async fn execute_request(
    owner: &Arc<Owner>,
    request_id: &str,
    name: &str,
    method: Option<Method>,
    params: &JsonMap,
) -> Json {
    let started = Instant::now();
    let outcome = match method {
        None => Err(dispatch::unsupported(name)),
        Some(Method::DesktopUpdateConfirmStartup) => confirm_update_startup(owner, params).await,
        Some(
            method @ (Method::DesktopUpdateState
            | Method::DesktopUpdateCheck
            | Method::DesktopUpdateDownload
            | Method::DesktopUpdateCancel
            | Method::DesktopUpdateDefer
            | Method::DesktopUpdatePrepare
            | Method::DesktopUpdateHandoff),
        ) => {
            let action = method.name().trim_start_matches("desktop_update_");
            owner.updates().handle(action, params).map(Json::Object).map_err(Failure::from)
        }
        Some(Method::LoadDesktopDrafts) => {
            drafts(owner, if params.is_empty() { Drafts::Load } else { Drafts::Unsupported })
        }
        Some(Method::SaveDesktopDrafts) => drafts(
            owner,
            match params.get("drafts") {
                Some(drafts) if params.len() == 1 => Drafts::Save(drafts),
                _ => Drafts::Unsupported,
            },
        ),
        Some(Method::RecordLocalFault) => {
            owner.diagnostics.client_fault(params.get("category"), params.get("delta")).map_err(Failure::from)
        }
        Some(Method::PreviewLocalReport) => {
            let empty = Json::String(String::new());
            owner
                .diagnostics
                .preview(
                    params.get("kind"),
                    Some(params.get("reproduction").unwrap_or(&empty)),
                    Some(params.get("feedback").unwrap_or(&empty)),
                )
                .map_err(Failure::from)
        }
        Some(Method::CancelLocalReport) => {
            field::<String>(params, "preview_id").map_err(Failure::from).map(|preview_id| {
                owner.diagnostics.cancel(&preview_id);
                let mut result = JsonMap::new();
                result.insert("status".into(), "cancelled".into());
                Json::Object(result)
            })
        }
        Some(Method::SaveLocalReport) => save_local_report(owner, params),
        Some(Method::ProblemReport) => {
            let text = |key: &str| params.get(key).and_then(Json::as_str);
            let open = Open {
                campaign_id: text("campaign_id"),
                session_id: text("session_id"),
                message: text("message"),
            };
            let report = problem_report(&owner.diagnostics, &owner.context, open).await;
            Ok(serde_json::json!({"text": report.text(), "issue_page": ISSUE_PAGE}))
        }
        Some(Method::OpenIssuePage) => open_issue_page().await,
        Some(method) => {
            // A task of its own, so a handler's panic is an internal error, not a dead owner.
            let mut context = owner.context.clone();
            let warned = Arc::clone(owner);
            context.record_provider_warning = Arc::new(move |code: &str| {
                warned.diagnostics.record(
                    "provider_warning",
                    Fields { operation: Some(method.name()), error_code: Some(code), ..Fields::default() },
                );
            });
            let params = params.clone();
            match tokio::spawn(async move { dispatch::dispatch(&context, method, &params).await }).await {
                Ok(outcome) => outcome,
                Err(_) => Err(Failure::Internal { error_type: "RuntimeError" }),
            }
        }
    };
    let submitted = (method == Some(Method::SubmitSessionInput))
        .then(|| params.get("message_id").and_then(Json::as_str))
        .flatten();
    let (mut reply, error) = reply_for(request_id, outcome, submitted);
    let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
    let (error_code, error_type) = match &error {
        Some((code, error_type)) => (Some(code.as_str()), Some(*error_type)),
        None => (None, None),
    };
    let diagnostic_id = owner.diagnostics.record(
        "command_completed",
        Fields {
            operation: Some(name),
            outcome: Some(if error.is_some() { "error" } else { "ok" }),
            error_code,
            error_type,
            message: reply["error"]["message"].as_str().filter(|_| error.is_some()),
            duration_ms: Some(duration_ms),
            count_delta: None,
        },
    );
    if error.is_some() {
        if let Some(object) = reply.get_mut("error").and_then(Json::as_object_mut) {
            object.insert("diagnostic_id".into(), diagnostic_id.into());
        }
    }
    reply
}

/// The reply for an outcome, and for an error its diagnostics code and exception class.
fn reply_for(
    request_id: &str,
    outcome: DispatchResult,
    submitted_message_id: Option<&str>,
) -> (Json, Option<(String, &'static str)>) {
    let internal = |error_type: &'static str| {
        eprintln!("Sylvia GM owner command failed: internal_error");
        let error = protocol::plain_error("internal_error", INTERNAL_ERROR_MESSAGE);
        (protocol::error_reply(Some(request_id), error), Some(("internal_error".to_owned(), error_type)))
    };
    match outcome {
        Err(Failure::Provider(error)) => {
            let reply = sylvia_provider::reply::provider_error_reply(&error, submitted_message_id);
            if reply.code == "internal_error" {
                // An internal error that escaped a provider is the owner's internal error.
                return internal(error.kind.class_name());
            }
            let error_reply = sylvia_base::CodedError::new(reply.code, reply.message).to_reply_error();
            (
                protocol::error_reply(Some(request_id), error_reply),
                Some((reply.code.to_owned(), error.kind.class_name())),
            )
        }
        Ok(result) => (protocol::ok_reply(request_id, result), None),
        Err(Failure::Rejected(error)) => {
            let code = error.code.clone();
            let error_type = error.error_type.unwrap_or("CommandRejected");
            (protocol::error_reply(Some(request_id), error.to_reply_error()), Some((code, error_type)))
        }
        Err(Failure::Internal { error_type }) => internal(error_type),
    }
}

enum Drafts<'a> {
    Load,
    Save(&'a Json),
    /// Parameters other than none (load) or only `drafts` (save).
    Unsupported,
}

/// The draft store opens on first use, before the request's parameters are checked.
fn drafts(owner: &Owner, request: Drafts<'_>) -> DispatchResult {
    let store = {
        let mut slot = owner.drafts.lock().expect("drafts lock");
        match &*slot {
            Some(store) => Arc::clone(store),
            None => {
                let store = Arc::new(DraftStore::new(&owner.context.storage_root).map_err(Failure::from)?);
                *slot = Some(Arc::clone(&store));
                store
            }
        }
    };
    match request {
        Drafts::Load => store.load().map_err(Failure::from),
        Drafts::Save(drafts) => store.save(drafts).map_err(Failure::from),
        Drafts::Unsupported => Err(Failure::protocol("Unsupported draft storage request")),
    }
}

/// Opens the project's issue page in the player's browser: that address and no other.
async fn open_issue_page() -> DispatchResult {
    let opened = blocking(|| sylvia_provider::config::host_browser::open_in_browser(ISSUE_PAGE)).await;
    Ok(serde_json::json!({"opened": matches!(opened, Some(Ok(true))), "issue_page": ISSUE_PAGE}))
}

/// The destination must be an absolute file path.
fn save_local_report(owner: &Owner, params: &JsonMap) -> DispatchResult {
    let destination = PathBuf::from(field::<String>(params, "destination_path")?);
    if !destination.is_absolute() || crate::util::path_name(&destination).is_empty() {
        return Err(Failure::protocol("Choose a local report file."));
    }
    let preview_id: String = field(params, "preview_id")?;
    owner.diagnostics.save(&preview_id, &destination).map_err(Failure::from)
}

fn startup_failed() -> i32 {
    // Never include the launch envelope, credential or database path.
    eprintln!("Sylvia GM owner startup failed");
    EXIT_STARTUP_FAILED
}

/// Validate the envelope, derive the external handshake reply, open the store (it takes the
/// owner lock and runs the migrations on its thread, then issues the internal handshake) and
/// complete the internal handshake. A failure after the store opened closes it again.
///
/// Before any of that, the desktop update's startup check reads the update folder only. It runs
/// again under the ownership lock, before migrations; the second run's context is the one kept.
fn launch(envelope: &JsonMap) -> Result<Launched, LaunchFailure> {
    // A context the recovery-only owner serves.
    let recovery = envelope.get("desktop_update_context").is_some_and(|context| !context.is_null());
    let update_refused = |error: &sylvia_base::CodedError| LaunchFailure::Update {
        recovery: recovery && error.code == "update_recovery_required",
    };
    let checked = Arc::new(Mutex::new(
        owner_startup_context(envelope, resolve_database_path).map_err(|e| update_refused(&e))?,
    ));
    if envelope.get("type").and_then(Json::as_str) != Some("launch") {
        return Err(LaunchFailure::Other);
    }
    let text = |key: &str| envelope.get(key).and_then(Json::as_str).filter(|value| !value.is_empty());
    let secret_hex = text("secret_hex").ok_or(LaunchFailure::Other)?;
    let database_path = resolve_database_path(Path::new(text("database_path").ok_or(LaunchFailure::Other)?))
        .ok_or(LaunchFailure::Other)?;
    let owner_id = text("owner_id").ok_or(LaunchFailure::Other)?.to_owned();
    let storage_root = database_path.parent().map(Path::to_path_buf).ok_or(LaunchFailure::Other)?;
    std::fs::create_dir_all(&storage_root).map_err(|_| LaunchFailure::Other)?;
    let response_hex = derive_owner_response(secret_hex).map_err(|_| LaunchFailure::Other)?;
    let (hook_envelope, hook_checked) = (envelope.clone(), Arc::clone(&checked));
    let before_migration: sylvia_store::store::BeforeMigration = Box::new(move || {
        let context = owner_startup_context(&hook_envelope, resolve_database_path)?;
        *hook_checked.lock().expect("startup context lock") = context;
        Ok(())
    });
    let opening = Instant::now();
    let acquired = acquire_owner(&database_path, Some(before_migration)).map_err(|error| match error {
        sylvia_store::StoreError::Coded(error) if crate::desktop_update::storage::is_update_error(&error) => {
            update_refused(&error)
        }
        _ => LaunchFailure::Other,
    })?;
    let opened = opening.elapsed();
    let (store, store_thread, mut handshake) = (acquired.store, acquired.thread, acquired.handshake);
    let verified = derive_owner_response(&acquired.credential.secret_hex)
        .and_then(|internal| handshake.verify(&internal));
    if verified.is_err() {
        drop(store);
        store_thread.join();
        return Err(LaunchFailure::Other);
    }
    // Without a disconnect grace, starting or disconnecting a narration attempt is refused.
    if store.narration().set_disconnect_grace(crate::leases::DEFAULT_DISCONNECT_GRACE_SECONDS).is_err() {
        return Err(LaunchFailure::Other);
    }
    let bundled = Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
        sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::bundled_root()),
    ));
    let context = DispatchContext::new(owner_id, storage_root, store, bundled);
    let (installation, startup) = std::mem::take(&mut *checked.lock().expect("startup context lock"));
    Ok(Launched { context, response_hex, store_thread, installation, startup, opened })
}

/// A launched owner: its dispatch context, the external handshake reply, the store thread,
/// what the launch said about updates, and how long opening the store took.
struct Launched {
    context: DispatchContext,
    response_hex: String,
    store_thread: StoreThread,
    installation: Option<Installation>,
    startup: Option<AuthorizedStartup>,
    opened: Duration,
}

/// Why a launch failed.
enum LaunchFailure {
    /// The update startup check refused. `recovery`: serve the recovery-only owner instead of
    /// replying with the refusal.
    Update { recovery: bool },
    /// Anything else: "Sylvia GM owner startup failed", with no reply.
    Other,
}

/// `~` becomes the home folder, then the path is made absolute with links resolved as far as
/// it exists.
fn resolve_database_path(path: &Path) -> Option<PathBuf> {
    let text = path.to_string_lossy();
    let expanded = match text.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with(['/', '\\']) => {
            let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
            PathBuf::from(home).join(rest.trim_start_matches(['/', '\\']))
        }
        _ => path.to_path_buf(),
    };
    let absolute =
        if expanded.is_absolute() { expanded } else { std::env::current_dir().ok()?.join(expanded) };
    // Resolve the longest existing ancestor, then append the rest unchanged.
    let mut existing = absolute.as_path();
    let mut rest = Vec::new();
    loop {
        if let Ok(resolved) = std::fs::canonicalize(existing) {
            let mut resolved = PathBuf::from(plain(&resolved));
            for part in rest.iter().rev() {
                resolved.push(part);
            }
            return Some(resolved);
        }
        rest.push(existing.file_name()?.to_os_string());
        existing = existing.parent()?;
    }
}

/// A path without Windows' `\\?\` prefix.
fn plain(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else {
        text.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(text)
    }
}

/// An admitted request. `method` is `None` for a name the owner doesn't know, which is
/// answered "Unsupported owner method" like any command's refusal.
struct Request {
    id: String,
    name: String,
    method: Option<Method>,
    params: JsonMap,
    /// The display load identity of a display read or `cancel_display_load`.
    load_id: Option<String>,
}

/// The checks made before admitting a request, with the messages of the
/// `invalid_owner_request` reply.
fn validate(request: &JsonMap, id: Option<&str>) -> Result<Request, String> {
    let id = id.ok_or("Owner request id must be a nonempty string")?.to_owned();
    let name = request
        .get("method")
        .and_then(Json::as_str)
        .filter(|method| !method.is_empty())
        .ok_or("method must be a nonempty string")?
        .to_owned();
    let params = match request.get("params") {
        None => JsonMap::new(),
        Some(Json::Object(params)) => params.clone(),
        Some(_) => return Err("Owner request params must be an object".into()),
    };
    let method = Method::parse(&name);
    let load_id = match method {
        Some(Method::CancelDisplayLoad) => {
            match params.get("load_id").and_then(Json::as_str).filter(|value| !value.is_empty()) {
                Some(load_id) => Some(Json::String(load_id.to_owned())),
                None => return Err("load_id must be a nonempty string".into()),
            }
        }
        Some(method) if is_display_read(method) => {
            params.get("load_id").filter(|value| !value.is_null()).cloned()
        }
        _ => None,
    };
    let load_id = match load_id {
        None => None,
        // Measured in characters, not bytes.
        Some(Json::String(text)) if (1..=128).contains(&text.chars().count()) => Some(text),
        Some(_) => return Err("Display load identity must be a bounded string".into()),
    };
    Ok(Request { id, name, method, params, load_id })
}

fn send_invalid(replies: &Replies, id: Option<&str>, message: &str) {
    let error = protocol::plain_error("invalid_owner_request", message);
    replies.send(protocol::error_reply(id, error));
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use sylvia_provider::error::{ErrorKind, ProviderError};

    #[tokio::test]
    async fn a_command_has_finished_when_its_answer_is_written() {
        let running = Arc::new(AtomicUsize::new(0));
        let (one, other) = (Admitted::new(&running), Admitted::new(&running));
        let mut seen = None;
        one.answer(
            async {
                assert_eq!(running.load(Ordering::SeqCst), 2);
                Json::Null
            },
            |_| seen = Some(running.load(Ordering::SeqCst)),
        )
        .await;
        assert_eq!(seen, Some(1), "only the other command is still running");
        // A command that is stopped before it answers doesn't count for ever.
        drop(other);
        assert_eq!(running.load(Ordering::SeqCst), 0);
    }

    /// What a resolver was asked to resolve: the session's model and its two efforts.
    type Resolved = Arc<Mutex<Vec<(String, String, Option<String>, Option<String>)>>>;

    /// A resolver that records each session it is asked for, then has no provider for it.
    struct RecordingResolver(Resolved);

    impl crate::services::ProviderResolver for RecordingResolver {
        fn resolve<'a>(
            &'a self,
            session: &'a sylvia_domain::session::SessionRecord,
        ) -> futures_util::future::BoxFuture<
            'a,
            sylvia_base::CodedResult<Arc<dyn sylvia_provider::provider::Provider>>,
        > {
            let fields = session.fields();
            self.0.lock().unwrap().push((
                fields.provider_id.clone(),
                fields.model_id.clone(),
                fields.reasoning_effort.clone(),
                fields.reasoning_effort_once.clone(),
            ));
            Box::pin(async { Err(sylvia_base::CodedError::rejected("No provider in this test")) })
        }

        fn model_choices(&self) -> futures_util::future::BoxFuture<'_, sylvia_base::CodedResult<Vec<Json>>> {
            Box::pin(async { Ok(Vec::new()) })
        }

        fn reload(&self) -> futures_util::future::BoxFuture<'_, sylvia_base::CodedResult<()>> {
            Box::pin(async { Ok(()) })
        }
    }

    /// The lifecycle seed's store: a GM session `dm-1` and a Builder chat `builder-1`.
    fn reasoning_store(name: &str) -> (sylvia_store::StoreHandle, sylvia_store::StoreThread, PathBuf) {
        use std::io::Read;
        let folder = std::env::temp_dir().join(format!("sylvia-next-reply-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(
            std::fs::File::open(
                crate::util::source_root().join("crates/sylvia-app/tests/vectors/lifecycle/seed.sqlite3.gz"),
            )
            .unwrap(),
        )
        .read_to_end(&mut bytes)
        .unwrap();
        let database = folder.join("authority.sqlite3");
        std::fs::write(&database, bytes).unwrap();
        let (store, thread) = sylvia_store::StoreHandle::spawn(move || {
            sylvia_store::AuthorityStore::open_for_application_owner(&database, None)
        })
        .unwrap();
        (store, thread, folder)
    }

    async fn reasoning(
        store: &sylvia_store::StoreHandle,
        session_id: &str,
    ) -> (Option<String>, Option<String>) {
        let session = store.session_context(session_id).await.unwrap().session;
        (session.fields().reasoning_effort.clone(), session.fields().reasoning_effort_once.clone())
    }

    /// A 0.4.1 profile can hold a next-reply model (in `config.yaml`'s
    /// `session_model_once`) and a next-reply effort (the session row's `reasoning_effort_once`).
    /// Nothing sets either any more. The next reply uses both, and they are cleared before it runs,
    /// so the reply after it uses the chat's own model and effort. Each reply here is refused at
    /// resolution, which also uses the choice up, as a refused reply did in 0.4.1.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_041_next_reply_choice_applies_to_one_more_reply_then_is_cleared() {
        let (store, thread, folder) = reasoning_store("leftover");
        let session_id = "builder-1";
        // The 0.4.1 profile: the chat's own effort `low`, a next-reply effort `high`, and a
        // next-reply model.
        store.update_agent_session_reasoning(session_id, Some("low"), Some("high")).await.unwrap();
        let config = folder.join("config.yaml");
        std::fs::write(
            &config,
            "providers:\n  openai:\n    enabled: true\n    preset_id: openai\n    models:\n    - {id: gpt-next}\n\
             session_model_once: {builder-1: {provider_id: openai, model_id: openai/gpt-next}}\n",
        )
        .unwrap();
        let saved = store.session_context(session_id).await.unwrap().session.fields().clone();
        let resolved = Resolved::default();
        let bundled = Arc::new(sylvia_app::bundled_packages::BundledPackages::new(
            sylvia_app::bundled_packages::BundledSources::from_repository_root(&crate::util::source_root()),
        ));
        let mut context =
            DispatchContext::new("next-reply-leftover".into(), folder.clone(), store.clone(), bundled);
        context.providers = Arc::new(RecordingResolver(Arc::clone(&resolved)));
        let request = |message_id: &str| {
            params(
                json!({"session_id": session_id, "user_text": "Look around.", "message_id": message_id, "turn_id": "t-1"}),
            )
        };
        let (low, high) = (Some("low".to_owned()), Some("high".to_owned()));

        let reply =
            dispatch::dispatch(&context, crate::method::Method::SubmitSessionInput, &request("m-1")).await;
        assert!(reply.is_err(), "refused at resolution: {reply:?}");
        assert_eq!(
            resolved.lock().unwrap().clone(),
            vec![("openai".to_owned(), "openai/gpt-next".to_owned(), low.clone(), high.clone())],
            "the next reply uses the next-reply model and effort"
        );
        assert_eq!(reasoning(&store, session_id).await, (low.clone(), None), "the effort is cleared");
        let config_text = std::fs::read_to_string(&config).unwrap();
        assert!(!config_text.contains("session_model_once"), "the model is cleared:\n{config_text}");

        let _ =
            dispatch::dispatch(&context, crate::method::Method::SubmitSessionInput, &request("m-2")).await;
        assert_eq!(
            resolved.lock().unwrap()[1],
            (saved.provider_id.clone(), saved.model_id.clone(), low.clone(), None),
            "the reply after it uses the chat's own model and effort"
        );
        drop(context);
        drop(store);
        thread.join();
        let _ = std::fs::remove_dir_all(&folder);
    }

    fn params(value: Json) -> JsonMap {
        value.as_object().cloned().unwrap()
    }

    fn message(error: sylvia_base::CodedError) -> String {
        error.message
    }

    #[test]
    fn model_commands_parse() {
        assert_eq!(model_slash_command("/MODEL gpt --global").unwrap(), Some((Some("gpt".into()), "global")));
        assert_eq!(model_slash_command("  /model\u{1c}").unwrap(), Some((None, "current")));
        assert_eq!(model_slash_command("/models x").unwrap(), None);
        assert_eq!(model_slash_command("I look around").unwrap(), None);
        assert_eq!(
            message(model_slash_command("/model a b c d").unwrap_err()),
            "Model command accepts one model and one optional mode"
        );
        assert_eq!(message(model_slash_command("/model a b").unwrap_err()), "Model command is ambiguous");
        assert_eq!(
            message(model_slash_command("/model --soon").unwrap_err()),
            "Model command mode is unsupported"
        );
        // The next-reply mode is gone.
        assert_eq!(
            message(model_slash_command("/model gpt --once").unwrap_err()),
            "Model command mode is unsupported"
        );
    }

    #[test]
    fn only_model_bound_commands_reserve_their_session() {
        let submit = params(json!({"session_id": "s", "user_text": "hello", "ooc_text": null}));
        assert_eq!(generation_session(Method::SubmitSessionInput, &submit).unwrap(), Some("s".into()));
        let slash = params(json!({"session_id": "s", "user_text": "/model x"}));
        assert_eq!(generation_session(Method::SubmitSessionInput, &slash).unwrap(), None);
        let slash_with_ooc = params(json!({"session_id": "s", "user_text": "/model x", "ooc_text": "aside"}));
        assert_eq!(
            generation_session(Method::SubmitSessionInput, &slash_with_ooc).unwrap(),
            Some("s".into())
        );
        assert_eq!(generation_session(Method::ReadyCampaignCatalog, &JsonMap::new()).unwrap(), None);
        assert_eq!(
            message(generation_session(Method::StartDmSession, &JsonMap::new()).unwrap_err()),
            "session_id must be a nonempty string"
        );
    }

    #[test]
    fn update_gates_refuse_outside_their_methods() {
        assert_eq!(UpdateGates::default().refusal("r", Some(Method::SubmitSessionInput)), None);
        let startup = UpdateGates { startup_unconfirmed: true, reserved_operation: None };
        assert_eq!(startup.refusal("r", Some(Method::CampaignIndex)), None);
        assert_eq!(
            startup.refusal("r", Some(Method::SubmitSessionInput)).unwrap().to_string(),
            r#"{"id":"r","ok":false,"error":{"code":"update_startup_unconfirmed","message":"Wait for the updated application to confirm startup."}}"#
        );
        let reserved = UpdateGates { startup_unconfirmed: false, reserved_operation: Some("op".into()) };
        assert_eq!(reserved.refusal("r", Some(Method::BuilderChatIndex)), None);
        assert_eq!(
            reserved.refusal("r", Some(Method::ModelChoices)).unwrap()["error"]["code"],
            "update_in_progress"
        );
        assert_eq!(startup.refusal("r", None).unwrap()["error"]["code"], "update_startup_unconfirmed");
        assert_eq!(reserved.refusal("r", None).unwrap()["error"]["code"], "update_in_progress");
    }

    #[test]
    fn provider_errors_take_the_provider_sentence_and_record_their_class() {
        let error = ProviderError::connection("refused", None).with_accepted_message_id("m1");
        let (reply, recorded) = reply_for("r", Err(Failure::Provider(error.clone())), Some("m1"));
        assert_eq!(reply["error"]["code"], "provider_error");
        assert!(reply["error"]["message"]
            .as_str()
            .unwrap()
            .starts_with("Your message was saved. Sylvia could not connect"));
        assert_eq!(reply["error"]["diagnostics"], json!([]));
        assert_eq!(recorded, Some(("provider_error".to_owned(), "ProviderConnectionError")));
        let (other, _) = reply_for("r", Err(Failure::Provider(error)), None);
        assert!(other["error"]["message"].as_str().unwrap().starts_with("Sylvia could not connect"));
        let compaction = ProviderError::new(ErrorKind::ContextCompaction, "Could not compact");
        let (reply, recorded) = reply_for("r", Err(Failure::Provider(compaction)), None);
        assert_eq!(reply["error"]["code"], "context_compaction_failed");
        assert_eq!(reply["error"]["message"], "Could not compact");
        assert_eq!(recorded.unwrap().0, "context_compaction_failed");
    }

    #[test]
    fn an_internal_error_from_a_provider_is_the_internal_reply() {
        let escaped = ProviderError::new(ErrorKind::Internal, "unexpected keyword argument 'reasoning'");
        let (reply, recorded) = reply_for("r", Err(Failure::Provider(escaped)), Some("m1"));
        assert_eq!(reply["error"], json!({"code": "internal_error", "message": INTERNAL_ERROR_MESSAGE}));
        assert_eq!(recorded, Some(("internal_error".to_owned(), "Exception")));
    }

    #[test]
    fn an_internal_fault_has_the_fixed_reply_and_no_diagnostics_list() {
        let (reply, recorded) = reply_for("r", Err(Failure::Internal { error_type: "KeyError" }), None);
        assert_eq!(reply["error"], json!({"code": "internal_error", "message": INTERNAL_ERROR_MESSAGE}));
        assert_eq!(recorded, Some(("internal_error".to_owned(), "KeyError")));
    }

    fn request_frame(id: &str, method: Method) -> Frame {
        let mut request = JsonMap::new();
        request.insert("id".into(), id.into());
        request.insert("method".into(), method.name().into());
        Frame::Message(request)
    }

    /// While a command takes minutes, every signal that arrives is answered then, and the other
    /// commands wait behind it in the order they came.
    #[tokio::test(start_paused = true)]
    async fn stream_signals_are_answered_beside_a_slow_command() {
        let (sender, mut frames) = mpsc::unbounded_channel();
        let started = tokio::time::Instant::now();
        let page = tokio::spawn(async move {
            for (id, method) in [
                ("beat", Method::StreamHeartbeat),
                ("index", Method::CampaignIndex),
                ("back", Method::ReconnectStream),
                ("stop", Method::InterruptStream),
                ("refused", Method::StreamHeartbeat),
                ("say", Method::SubmitSessionInput),
            ] {
                tokio::time::sleep(Duration::from_secs(20)).await;
                sender.send(request_frame(id, method)).unwrap();
            }
        });
        let mut waiting = VecDeque::new();
        let mut answered = Vec::new();
        let slow = async {
            tokio::time::sleep(Duration::from_secs(300)).await;
            Json::from("done")
        };
        let reply = answer_beside(
            slow,
            &mut frames,
            &mut waiting,
            |signal| signal.id != "refused",
            |signal| answered.push((signal.id, started.elapsed().as_secs())),
        )
        .await;
        page.await.unwrap();
        assert_eq!(reply, "done");
        assert_eq!(started.elapsed().as_secs(), 300, "a closed pipe doesn't cut the command short");
        assert_eq!(answered, [("beat".to_owned(), 20), ("back".to_owned(), 60), ("stop".to_owned(), 80)]);
        let ids: Vec<_> = waiting
            .iter()
            .map(|frame| match frame {
                Frame::Message(request) => request["id"].as_str().unwrap(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(ids, ["index", "refused", "say"]);
    }
}
