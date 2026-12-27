//! Provider commands: connections, models, chat defaults, Admin Full Audit and the provider
//! stream commands. The connection commands build the provider crate's own requests from their
//! parameters, which it checks.

use super::provider_config::{
    catalog_model_info, config_error, config_path, explicit_effort, explicit_speed, setting, with_sources,
};
use crate::commands::params::{params, protocol, rejected, resolve_strict};
use crate::dispatch_types::DispatchContext;
use std::path::PathBuf;
use std::sync::PoisonError;
use sylvia_base::{CodedError, CodedResult, Json, JsonMap};
use sylvia_provider::config::discovery::{
    detect_local_providers, discover_provider_models, network_clients, Discover,
};
use sylvia_provider::config::env::Environment;
use sylvia_provider::config::protection::PlatformSeal;
use sylvia_provider::config::provider_settings::{
    now_isoformat, provider_settings, require_configured_model, ConfigSources,
};
use sylvia_provider::config::provider_writes::{
    note_sign_in, remove_provider_settings, save_provider_settings, set_chat_defaults_settings,
    set_default_model_settings, sign_in_refused, SaveProvider,
};
use sylvia_provider::config::user_settings::read_user_settings;
use sylvia_provider::config::validation::{validate_provider_model, Validate};
use sylvia_provider::config::{default_config_path, reply_json, Data};

fn reply(value: &Data) -> CodedResult<Json> {
    reply_json(value).map_err(config_error)
}

pub(crate) async fn handle_model_choices(ctx: &DispatchContext) -> CodedResult<Json> {
    Ok(Json::Array(ctx.providers.model_choices().await?))
}

pub(crate) async fn handle_provider_settings(ctx: &DispatchContext) -> CodedResult<Json> {
    let path = config_path(ctx);
    reply(&with_sources(|sources| provider_settings(sources, &path))?)
}

/// Probe the fixed loopback presets.
pub(crate) async fn handle_detect_local_providers() -> CodedResult<Json> {
    reply(&detect_local_providers(network_clients().as_ref()).await.map_err(config_error)?)
}

/// One provider's model catalogue, searched and paged.
pub(crate) async fn handle_discover_provider_models(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let default_config = default_config_path();
    let env = Environment::current();
    let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
    let mut request = Discover {
        provider_id: setting(params, "provider_id")?,
        preset_id: setting(params, "preset_id")?,
        base_url: setting(params, "base_url")?,
        credential: setting(params, "credential")?,
        headers: setting(params, "headers")?,
        query: setting(params, "query")?,
        ..Discover::default()
    };
    // Only a missing key takes the default offset and limit.
    if params.contains_key("offset") {
        request.offset = setting(params, "offset")?;
    }
    if params.contains_key("limit") {
        request.limit = setting(params, "limit")?;
    }
    let path = config_path(ctx);
    let found =
        discover_provider_models(sources, &path, &request, network_clients().as_ref(), &now_isoformat)
            .await
            .map_err(config_error)?;
    let found = reply(&found)?;
    if let Some(service) = params.get("preset_id").and_then(Json::as_str) {
        let names = found["models"].as_array().into_iter().flatten().filter_map(|row| row["id"].as_str());
        let mut listed = ctx.listed_models.lock().unwrap_or_else(PoisonError::into_inner);
        listed.extend(names.map(|name| (service.to_owned(), name.to_owned())));
    }
    Ok(found)
}

/// One bounded agent-compatibility probe.
pub(crate) async fn handle_validate_provider_model(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let default_config = default_config_path();
    let env = Environment::current();
    let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
    let request = Validate {
        provider_id: setting(params, "provider_id")?,
        preset_id: setting(params, "preset_id")?,
        base_url: setting(params, "base_url")?,
        credential: setting(params, "credential")?,
        model_id: setting(params, "model_id")?,
        transport: setting(params, "transport")?,
        headers: setting(params, "headers")?,
    };
    let path = config_path(ctx);
    let report = validate_provider_model(sources, &path, &request, network_clients().as_ref())
        .await
        .map_err(config_error)?;
    // Settings marks what the service said of the saved key; one typed into the form isn't saved yet.
    let typed = |key: &str| match params.get(key) {
        Some(Json::String(text)) => !text.trim().is_empty(),
        Some(Json::Object(headers)) => !headers.is_empty(),
        _ => false,
    };
    if let (Some(provider_id), false) =
        (request.provider_id.as_str(), typed("credential") || typed("headers"))
    {
        match report.get_str("authentication").and_then(Data::as_str) {
            Some("passed") => note_sign_in(sources, &path, provider_id, false).map_err(config_error)?,
            Some("failed") => note_sign_in(sources, &path, provider_id, true).map_err(config_error)?,
            _ => {}
        }
    }
    reply(&report)
}

/// Save one model, then reload the provider resolver.
pub(crate) async fn handle_save_provider_settings(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let providers = &ctx.providers;
    let named = |key: &str| params.get(key).and_then(Json::as_str).unwrap_or_default().trim().to_owned();
    let chosen = (named("preset_id"), named("model_id"));
    let listed_by_service =
        ctx.listed_models.lock().unwrap_or_else(PoisonError::into_inner).contains(&chosen);
    let request = SaveProvider {
        provider_id: setting(params, "provider_id")?,
        preset_id: setting(params, "preset_id")?,
        display_name: setting(params, "display_name")?,
        base_url: setting(params, "base_url")?,
        credential: setting(params, "credential")?,
        model_id: setting(params, "model_id")?,
        model_name: setting(params, "model_name")?,
        context_window: setting(params, "context_window")?,
        max_output_tokens: setting(params, "max_output_tokens")?,
        declared_max_output_tokens: setting(params, "declared_max_output_tokens")?,
        builder_output_tokens: setting(params, "builder_output_tokens")?,
        declared_context_window: setting(params, "declared_context_window")?,
        declared_context_source: setting(params, "declared_context_source")?,
        runtime_context_window: setting(params, "runtime_context_window")?,
        runtime_context_source: setting(params, "runtime_context_source")?,
        configured_context_window: setting(params, "configured_context_window")?,
        context_observed_at: setting(params, "context_observed_at")?,
        declared_context_observed_at: setting(params, "declared_context_observed_at")?,
        runtime_context_observed_at: setting(params, "runtime_context_observed_at")?,
        configured_context_observed_at: setting(params, "configured_context_observed_at")?,
        transport: setting(params, "transport")?,
        headers: setting(params, "headers")?,
        supports_streaming: setting(params, "supports_streaming")?,
        supports_tools: setting(params, "supports_tools")?,
        listed_by_service,
        ..SaveProvider::default()
    };
    let path = config_path(ctx);
    let saved = with_sources(|sources| save_provider_settings(sources, &path, &request, &now_isoformat))?;
    providers.reload().await?;
    reply(&saved)
}

/// Remove one connection, then reload the provider resolver.
pub(crate) async fn handle_remove_provider_settings(
    ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let providers = &ctx.providers;
    let provider_id = setting(params, "provider_id")?;
    let path = config_path(ctx);
    with_sources(|sources| remove_provider_settings(sources, &path, &provider_id))?;
    providers.reload().await?;
    let mut result = JsonMap::new();
    result.insert("status".into(), Json::String("removed".into()));
    Ok(Json::Object(result))
}

pub(crate) async fn handle_set_default_model(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let (provider_id, model_id) = (setting(params, "provider_id")?, setting(params, "model_id")?);
    let path = config_path(ctx);
    reply(&with_sources(|sources| set_default_model_settings(sources, &path, &provider_id, &model_id))?)
}

/// Save the model, effort and speed new chats start from; existing
/// chats are untouched.
pub(crate) async fn handle_set_chat_defaults(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let path = config_path(ctx);
    let (provider_id, model_id) = (setting(params, "provider_id")?, setting(params, "model_id")?);
    let selection =
        with_sources(|sources| require_configured_model(sources, &path, &provider_id, &model_id))?;
    let text = |key: &str| selection.get_str(key).and_then(Data::as_str).unwrap_or_default().to_owned();
    let (provider_id, model_id) = (text("provider_id"), text("model_id"));
    let choices = ctx.providers.model_choices().await?;
    let model = catalog_model_info(&provider_id, &model_id, &choices)?;
    // Role only picks the mode default, which is never saved as a named level.
    let effort = match params.get("reasoning_effort") {
        None | Some(Json::Null) => Data::None,
        Some(value) => explicit_effort(model.as_ref(), "builder", value)?.map_or(Data::None, Data::Str),
    };
    let speed = match params.get("speed") {
        None | Some(Json::Null) => Data::None,
        Some(value) => explicit_speed(model.as_ref(), value)?.map_or(Data::None, Data::Str),
    };
    let (provider, model) = (Data::Str(provider_id), Data::Str(model_id));
    reply(&with_sources(|sources| {
        set_chat_defaults_settings(sources, &path, &provider, &model, &effort, &speed)
    })?)
}

/// A download client that could not be built (a bad proxy setting): every request fails as a
/// connection error.
struct UnavailableTransport(String);

impl sylvia_provider::http::HttpTransport for UnavailableTransport {
    fn send(
        &self,
        _request: sylvia_provider::http::HttpRequest,
    ) -> sylvia_provider::provider::BoxFuture<
        '_,
        Result<sylvia_provider::http::HttpResponse, sylvia_provider::http::TransportError>,
    > {
        let message = self.0.clone();
        Box::pin(async move { Err(sylvia_provider::http::TransportError::Connection(message)) })
    }
}

/// The installer's system: the download client (the install timeouts, no redirects followed) and
/// the free-space reading.
pub(crate) fn claude_install_system() -> sylvia_provider::claude::install::InstallSystem {
    let mut settings =
        sylvia_provider::net::ClientSettings::from_system(sylvia_provider::claude::install::INSTALL_TIMEOUTS);
    settings.follow_redirects = false;
    let transport: std::sync::Arc<dyn sylvia_provider::http::HttpTransport> =
        match sylvia_provider::net::NetworkTransport::new(settings) {
            Ok(transport) => std::sync::Arc::new(transport),
            Err(error) => std::sync::Arc::new(UnavailableTransport(error.to_string())),
        };
    sylvia_provider::claude::install::InstallSystem::new(
        transport,
        std::sync::Arc::new(|path: &std::path::Path| crate::desktop_update::storage::disk_free(path)),
    )
}

/// One action on an account whose refused sign-in Settings may be marking. Signing in again signs
/// the refused one out first, so that "signed in" afterwards means the new sign-in, and a
/// cancelled attempt leaves the account truly signed out. An account reported as signed out has
/// nothing left to be refused.
fn account_action<E>(
    sources: ConfigSources<'_>,
    storage_root: &std::path::Path,
    provider_id: &str,
    action: &Json,
    run: impl Fn(&Json) -> Result<JsonMap, E>,
) -> Result<JsonMap, E> {
    let path = storage_root.join("config.yaml");
    let refused = || {
        read_user_settings(sources.seal, &path).is_ok_and(|document| sign_in_refused(&document, provider_id))
    };
    if action.as_str() == Some("login") && refused() {
        // If this fails, the sign-in below still runs, and says so if it fails too.
        let _ = run(&Json::String("logout".into()));
    }
    let result = run(action)?;
    if result.get("signed_in") == Some(&Json::Bool(false)) && refused() {
        // Unwritten, the mark stays until the next answer; the account's own state is still told.
        let _ = note_sign_in(sources, &path, provider_id, false);
    }
    Ok(result)
}

/// Sylvia's own Claude Code copy and its sign-in. The provider resolver reloads after
/// `add_model`; a connection error is the owner's protocol refusal with its text. The action
/// installs, signs in and runs the binary, so it runs on a blocking thread.
pub(crate) async fn handle_claude_connection(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_provider::config::claude_settings::{claude_settings_action, ClaudeSettingsError};
    let action = params.get("action").cloned().unwrap_or(Json::Null);
    let adding = action.as_str() == Some("add_model");
    let options = params.get("options").cloned().unwrap_or(Json::Null);
    let storage_root = ctx.storage_root.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let default_config = default_config_path();
        let env = Environment::current();
        let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
        account_action(sources, &storage_root, "claude_runtime", &action, |action| {
            claude_settings_action(
                sources,
                &storage_root,
                action,
                &options,
                &claude_install_system,
                &now_isoformat,
            )
        })
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    let result = match outcome {
        Ok(result) => result,
        Err(ClaudeSettingsError::Connection(message)) => return Err(protocol(&message)),
        Err(ClaudeSettingsError::Config(failure)) => return Err(config_error(failure)),
        Err(ClaudeSettingsError::Internal(message)) => {
            return Err(CodedError::new("internal_error", message).with_error_type("Exception"))
        }
    };
    if adding {
        ctx.providers.reload().await?;
    }
    Ok(Json::Object(result))
}

/// The ChatGPT connection's actions, a connection error replied as a protocol refusal. The
/// resolver reloads after `add_model`,
/// and after any action that refreshed the saved models' effort or speed options.
pub(crate) async fn handle_chatgpt_connection(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_provider::config::chatgpt_settings::{chatgpt_settings_action, ChatGPTSettingsError};
    use sylvia_provider::config::host_browser::open_in_browser;
    let action = params.get("action").cloned().unwrap_or(Json::Null);
    let adding = action.as_str() == Some("add_model");
    let model = params.get("model").cloned().unwrap_or(Json::Null);
    let storage_root = ctx.storage_root.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let default_config = default_config_path();
        let env = Environment::current();
        let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
        account_action(sources, &storage_root, "chatgpt_subscription", &action, |action| {
            chatgpt_settings_action(
                sources,
                &storage_root,
                action,
                &model,
                None,
                &open_in_browser,
                &now_isoformat,
            )
        })
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    let result = match outcome {
        Ok(result) => result,
        Err(ChatGPTSettingsError::Codex(error)) if error.is_connection_error() => {
            return Err(protocol(error.message()))
        }
        Err(ChatGPTSettingsError::Codex(error)) => {
            return Err(CodedError::new("internal_error", error.message()).with_error_type(error.class_name()))
        }
        Err(ChatGPTSettingsError::Config(failure)) => return Err(config_error(failure)),
    };
    let refreshed = crate::commands::params::flag(result.get("saved_models_refreshed"));
    if adding || refreshed {
        ctx.providers.reload().await?;
    }
    Ok(Json::Object(result))
}

/// Open a shipped service's setup page, and only that.
pub(crate) async fn handle_open_provider_setup(
    _ctx: &DispatchContext,
    params: &JsonMap,
) -> CodedResult<Json> {
    let preset_id = setting(params, "preset_id")?;
    let opened = tokio::task::spawn_blocking(move || {
        sylvia_provider::config::provider_settings::open_provider_setup(&preset_id)
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    reply(&opened.map_err(config_error)?)
}

/// The largest record the Admin Full Audit live view carries, in bytes.
const MAX_ADMIN_AUDIT_VIEW_BYTES: usize = 256 * 1024;

fn command_rejected(message: &str) -> CodedError {
    CodedError::rejected(message)
}

pub(crate) async fn handle_admin_full_audit_status(ctx: &DispatchContext) -> CodedResult<Json> {
    let _operation = super::operation(ctx)?;
    Ok(Json::Object(ctx.store.narration().admin_full_audit_status()))
}

params! {
    pub(crate) struct SetAdminFullAudit { enabled: bool }
}

pub(crate) async fn handle_set_admin_full_audit(
    ctx: &DispatchContext,
    p: SetAdminFullAudit,
) -> CodedResult<Json> {
    let enabled = p.enabled;
    let _operation = super::operation(ctx)?;
    Ok(Json::Object(ctx.store.narration().set_admin_full_audit(enabled)))
}

params! {
    pub(crate) struct AdminFullAuditRecord { index: i64 }
}

/// One exact trace, `{"index", "trace"}`, unless its compact
/// ASCII encoding is over the live-view limit, which answers with its size instead.
pub(crate) async fn handle_admin_full_audit_record(
    ctx: &DispatchContext,
    p: AdminFullAuditRecord,
) -> CodedResult<Json> {
    let index = p.index;
    // Under the owner's operation and the narration lock.
    let _operation = super::operation(ctx)?;
    let trace = ctx.store.narration().with(|inner| {
        usize::try_from(index).ok().and_then(|index| inner.inspector_trace.get(index).cloned())
    });
    let Some(trace) = trace else {
        return Err(command_rejected("Admin Full Audit record is unavailable"));
    };
    let mut record = JsonMap::new();
    record.insert("index".into(), index.into());
    record.insert("trace".into(), trace);
    let record = Json::Object(record);
    let encoded = record_view_bytes(&record);
    if encoded > MAX_ADMIN_AUDIT_VIEW_BYTES {
        let mut reply = JsonMap::new();
        reply.insert("index".into(), index.into());
        reply.insert("trace".into(), Json::Null);
        reply.insert("unavailable_reason".into(), "record_too_large_for_live_view".into());
        reply.insert("bytes".into(), encoded.into());
        return Ok(Json::Object(reply));
    }
    Ok(record)
}

/// An error's errno: on Windows the C runtime's mapping for the codes whose errno
/// `audit_export_save_error` tests (any other code is `EINVAL`), elsewhere the raw error number.
fn errno_of(error: &std::io::Error) -> Option<i32> {
    let raw = error.raw_os_error()?;
    if !cfg!(windows) {
        return Some(raw);
    }
    Some(match raw {
        2 | 3 | 15 | 18 | 53 | 67 | 161 | 206 => 2,
        5 | 16 | 19..=36 | 65 | 82 | 83 | 108 | 132 | 158 | 167 | 10013 => 13,
        112 => 28,
        267 => 20,
        _ => 22,
    })
}

/// The save failure explained without paths or payloads.
fn audit_export_save_error(error: &std::io::Error) -> String {
    let errno = errno_of(error);
    let winerror = if cfg!(windows) { error.raw_os_error() } else { None };
    // ENOSPC; EACCES, EPERM, EROFS; ENOENT, ENOTDIR, ENODEV (Linux and Windows numbering).
    let (enospc, permission, unavailable): (&[i32], &[i32], &[i32]) = (&[28], &[13, 1, 30], &[2, 20, 19]);
    let has = |set: &[i32]| errno.is_some_and(|errno| set.contains(&errno));
    let windows = |set: &[i32]| winerror.is_some_and(|code| set.contains(&code));
    if has(enospc) || windows(&[39, 112]) {
        return "Audit export could not be saved: not enough space. Free space or choose another drive."
            .into();
    }
    if has(permission) || windows(&[5, 32, 33]) {
        return "Audit export could not be saved: the destination is not writable. \
                Choose a writable folder or close applications using the destination file."
            .into();
    }
    if has(unavailable) || windows(&[3, 15, 21]) {
        return "Audit export could not be saved: the destination is unavailable. \
                Choose an available folder or drive."
            .into();
    }
    "Audit export file could not be saved. Try another destination.".into()
}

/// One value as indented JSON (two spaces, not ASCII-escaped), each line after the first indented
/// four more spaces, as the export writes its list items.
fn audit_export_item(value: &Json) -> Vec<u8> {
    let options = sylvia_base::json::Dump {
        ensure_ascii: false,
        item_separator: ",",
        key_separator: ": ",
        indent: Some(2),
        ..sylvia_base::json::Dump::DEFAULT
    };
    let encoded = sylvia_base::json::dumps(value, options);
    format!("    {}", encoded.replace('\n', "\n    ")).into_bytes()
}

/// The audit export document: the enabled flag, the traces and the safe mechanics diagnostics,
/// in the export's fixed layout.
fn audit_export_document(enabled: bool, traces: &[Json], diagnostics: &[Json]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(b"{\n  \"enabled\": ");
    out.extend_from_slice(if enabled { b"true" } else { b"false" });
    out.extend_from_slice(format!(",\n  \"trace_count\": {},\n  \"traces\": [", traces.len()).as_bytes());
    for (index, trace) in traces.iter().enumerate() {
        out.extend_from_slice(if index == 0 { b"\n" } else { b",\n" });
        out.extend_from_slice(&audit_export_item(trace));
    }
    if !traces.is_empty() {
        out.extend_from_slice(b"\n  ");
    }
    out.extend_from_slice(b"],\n  \"safe_mechanics_diagnostics\": [");
    for (index, diagnostic) in diagnostics.iter().enumerate() {
        out.extend_from_slice(if index == 0 { b"\n" } else { b",\n" });
        out.extend_from_slice(&audit_export_item(diagnostic));
    }
    if !diagnostics.is_empty() {
        out.extend_from_slice(b"\n  ");
    }
    out.extend_from_slice(b"]\n}\n");
    out
}

/// `NamedTemporaryFile(prefix=f".{name}.", suffix=".tmp", dir=folder, delete=False)`: a new
/// file that did not exist, opened for writing.
fn audit_temporary_file(folder: &std::path::Path, name: &str) -> std::io::Result<(PathBuf, std::fs::File)> {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789_";
    for _ in 0..100 {
        let mut random = [0u8; 8];
        getrandom::getrandom(&mut random).expect("the operating system's random source is available");
        let tail: String =
            random.iter().map(|byte| LETTERS[*byte as usize % LETTERS.len()] as char).collect();
        let path = folder.join(format!(".{name}.{tail}.tmp"));
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "No usable temporary file name found"))
}

params! {
    pub(crate) struct ExportAdminFullAudit { destination_path: String }
}

/// One immutable audit snapshot, written atomically to the
/// selected file (a temporary file beside it, fsynced, then renamed over it).
pub(crate) async fn handle_export_admin_full_audit(
    ctx: &DispatchContext,
    p: ExportAdminFullAudit,
) -> CodedResult<Json> {
    let text = p.destination_path;
    let selected = std::path::PathBuf::from(&text);
    let Some(name) = selected.file_name().map(|name| name.to_string_lossy().into_owned()) else {
        return Err(protocol("Audit export destination must be an absolute file path"));
    };
    if !selected.is_absolute() {
        return Err(protocol("Audit export destination must be an absolute file path"));
    }
    let parent = selected.parent().unwrap_or(&selected);
    let parent =
        resolve_strict(parent).map_err(|error| command_rejected(&audit_export_save_error(&error)))?;
    let destination = parent.join(&name);
    // A missing destination is written as a new regular file.
    let regular_file = match std::fs::metadata(&destination) {
        Ok(metadata) => metadata.is_file(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => true,
        Err(error) => return Err(command_rejected(&audit_export_save_error(&error))),
    };
    if !regular_file {
        return Err(protocol(
            "Audit export destination is not a regular file. Choose a file in a writable folder.",
        ));
    }
    // The snapshot, under the owner's operation and one narration lock; the file is written
    // after both are released.
    let operation = super::operation(ctx)?;
    let (enabled, traces, diagnostics) = ctx.store.narration().with(|inner| {
        (inner.admin_full_audit_enabled, inner.inspector_trace.clone(), inner.mechanics_diagnostics.clone())
    });
    drop(operation);
    let document = audit_export_document(enabled, &traces, &diagnostics);
    let written = tokio::task::spawn_blocking(move || -> std::io::Result<u64> {
        use std::io::Write;
        // `destination.parent.mkdir(parents=False, exist_ok=True)`.
        if let Err(error) = std::fs::create_dir(&parent) {
            if !(error.kind() == std::io::ErrorKind::AlreadyExists && parent.is_dir()) {
                return Err(error);
            }
        }
        let (temporary, mut file) = audit_temporary_file(&parent, &name)?;
        let outcome = (|| {
            file.write_all(&document)?;
            file.flush()?;
            file.sync_all()?;
            let size = file.metadata()?.len();
            drop(file);
            std::fs::rename(&temporary, &destination)?;
            Ok(size)
        })();
        if outcome.is_err() {
            // Best-effort cleanup must not replace the original save failure.
            let _ = std::fs::remove_file(&temporary);
        }
        outcome
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    let size = written.map_err(|error| command_rejected(&audit_export_save_error(&error)))?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "exported".into());
    reply.insert("trace_count".into(), traces.len().into());
    reply.insert("bytes".into(), size.into());
    Ok(Json::Object(reply))
}

/// The live view's size check: `len(json.dumps(_json_value(record), ensure_ascii=True,
/// separators=(",", ":"), allow_nan=False).encode("utf-8"))`.
fn record_view_bytes(record: &Json) -> usize {
    let options = sylvia_base::json::Dump {
        item_separator: ",",
        key_separator: ":",
        ..sylvia_base::json::Dump::DEFAULT
    };
    sylvia_base::json::dump_bytes(record, options).len()
}

params! {
    pub(crate) struct ProviderStream { campaign_id: String, attempt_id: String }
}

/// Cancel only the live Builder or provider attempt.
pub(crate) async fn handle_interrupt_provider_stream(
    ctx: &DispatchContext,
    p: ProviderStream,
) -> CodedResult<Json> {
    ctx.leases.interrupt_provider_work(&p.campaign_id, &p.attempt_id)?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "interrupted".into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct ProviderStreamAttachment {
        campaign_id: String, attempt_id: String, attachment_generation: Option<i64>,
    }
}

/// Signal a disconnect: `{"disconnect_deadline"}`.
pub(crate) async fn handle_disconnect_provider_stream(
    ctx: &DispatchContext,
    p: ProviderStreamAttachment,
) -> CodedResult<Json> {
    let deadline =
        ctx.leases.disconnect_provider_work(&p.campaign_id, &p.attempt_id, p.attachment_generation)?;
    let mut reply = JsonMap::new();
    reply.insert("disconnect_deadline".into(), crate::owner_json::float_value(deadline)?);
    Ok(Json::Object(reply))
}

/// `{"attachment_deadline", "attachment_generation"}`, or, with no lease, the stream's
/// [`untracked_provider_stream`] answer.
pub(crate) async fn handle_provider_stream_heartbeat(
    ctx: &DispatchContext,
    p: ProviderStreamAttachment,
) -> CodedResult<Json> {
    let ProviderStreamAttachment { campaign_id, attempt_id, attachment_generation: generation } = p;
    match ctx.leases.heartbeat_provider_work(&campaign_id, &attempt_id, generation)? {
        Some((deadline, generation)) => {
            crate::commands::sessions::run_control::attachment_value(deadline, generation)
        }
        None => untracked_provider_stream(ctx, &campaign_id, &attempt_id, generation).await,
    }
}

/// A provider stream heartbeat or reconnect with no lease. The loop saves the accepted
/// input before it tracks the lease, and the terminal record before it releases it, so the saved
/// activity tells a stream's start from its end: an ended stream says so with its saved status,
/// and one not admitted yet is pending while the renderer has not claimed an attachment (no
/// generation). An unknown session, a stream whose disconnect grace ran out, and anything else
/// stay refusals.
async fn untracked_provider_stream(
    ctx: &DispatchContext,
    session_id: &str,
    attempt_id: &str,
    expected_generation: Option<i64>,
) -> CodedResult<Json> {
    let unattached = crate::commands::sessions::run_control::unattached_value;
    let unavailable = || rejected("Provider stream attachment is unavailable");
    if ctx.leases.provider_grace_expired(session_id, attempt_id) {
        return Err(unavailable());
    }
    let activity = ctx.campaign_loop.builder_activity(session_id, Some(attempt_id)).await?;
    match activity.as_ref().and_then(|activity| activity.get("status")).and_then(Json::as_str) {
        // Saved or live but not tracked yet, or not saved yet.
        None | Some("active" | "unavailable") if expected_generation.is_none() => Ok(unattached(None)),
        None | Some("active" | "unavailable") => Err(unavailable()),
        Some(outcome) => Ok(unattached(Some(outcome))),
    }
}

/// The loop's saved Builder activity when it is not active,
/// else the lease's status. A live admitted run can precede its lease or outlive its release, so
/// only saved terminal evidence completes it.
pub(crate) async fn handle_provider_stream_status(
    ctx: &DispatchContext,
    p: ProviderStream,
) -> CodedResult<Json> {
    let (session_id, attempt_id) = (p.campaign_id, p.attempt_id);
    let activity = ctx.campaign_loop.builder_activity(&session_id, Some(&attempt_id)).await?;
    if let Some(activity) = &activity {
        if activity.get("status").and_then(Json::as_str) != Some("active") {
            return crate::owner_json::json_value(&Json::Object(activity.clone()));
        }
    }
    let mut status = ctx.leases.provider_work_status(&session_id, &attempt_id);
    if activity.is_some() && status == "completed" {
        status = "active";
    }
    let mut reply = JsonMap::new();
    reply.insert("status".into(), status.into());
    Ok(Json::Object(reply))
}

/// `{"attachment_generation"}`, or, with no lease, the stream's [`untracked_provider_stream`]
/// answer.
pub(crate) async fn handle_reconnect_provider_stream(
    ctx: &DispatchContext,
    p: ProviderStreamAttachment,
) -> CodedResult<Json> {
    let ProviderStreamAttachment { campaign_id, attempt_id, attachment_generation: generation } = p;
    let Some(generation) = ctx.leases.reconnect_provider_work(&campaign_id, &attempt_id, generation)? else {
        return untracked_provider_stream(ctx, &campaign_id, &attempt_id, generation).await;
    };
    let mut reply = JsonMap::new();
    reply.insert("attachment_generation".into(), generation.into());
    Ok(Json::Object(reply))
}

params! {
    pub(crate) struct InspectProviderThinking { session_id: String, attempt_id: String, response_id: String }
}

/// `{"text"}`: the selected response's readable thinking or `null`.
pub(crate) async fn handle_inspect_provider_thinking(
    ctx: &DispatchContext,
    p: InspectProviderThinking,
) -> CodedResult<Json> {
    let InspectProviderThinking { session_id, attempt_id, response_id } = p;
    let text = sylvia_app::authority::turn_reads::inspect_provider_thinking(
        &ctx.store,
        &session_id,
        &attempt_id,
        &response_id,
    )
    .await
    .map_err(crate::commands::params::store_error)?;
    let mut reply = JsonMap::new();
    reply.insert("text".into(), text.map_or(Json::Null, Json::String));
    Ok(Json::Object(reply))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Signing in again with a refused sign-in signs it out first, so the account never answers
    /// "signed in" for the refused one while the new sign-in waits, or after it is cancelled.
    #[test]
    fn a_refused_sign_in_is_signed_out_before_the_new_one_starts() {
        let mut suffix = [0u8; 8];
        getrandom::getrandom(&mut suffix).unwrap();
        let folder = std::env::temp_dir().join(format!("sylvia-sign-in-again-{}", hex::encode(suffix)));
        std::fs::create_dir(&folder).unwrap();
        let default_config = default_config_path();
        let env = Environment::default();
        let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
        let path = folder.join("config.yaml");
        let signed_in = std::cell::Cell::new(true);
        let asked = std::cell::RefCell::new(Vec::new());
        let act = |action: &str| {
            account_action(sources, &folder, "claude_runtime", &Json::String(action.into()), |action| {
                let action = action.as_str().unwrap().to_owned();
                if action == "logout" {
                    signed_in.set(false);
                }
                asked.borrow_mut().push(action);
                let mut status = JsonMap::new();
                status.insert("signed_in".into(), Json::Bool(signed_in.get()));
                Ok::<_, ()>(status)
            })
            .unwrap()
        };
        let marked = || sign_in_refused(&read_user_settings(&PlatformSeal, &path).unwrap(), "claude_runtime");
        act("login");
        assert_eq!(asked.take(), ["login"], "a working sign-in is left alone");
        note_sign_in(sources, &path, "claude_runtime", true).unwrap();
        act("status");
        assert!(marked(), "the account can't tell that its sign-in was refused");
        act("login");
        assert_eq!(asked.take(), ["status", "logout", "login"]);
        assert!(!marked(), "signed out: nothing is left to be refused");
        std::fs::remove_dir_all(&folder).unwrap();
    }

    /// `tests/vectors/admin_full_audit_vectors.json`: the recorded export document for two
    /// traces (nested values, Unicode, escapes, empty containers, a float) and one diagnostic,
    /// the document with nothing captured, and the live view's byte count for each record. The
    /// `admin-commands` session covers the commands themselves, with nothing captured.
    #[test]
    fn audit_export_and_record_size_match_python() {
        let path = crate::util::source_root()
            .join("crates/sylvia-owner/tests/vectors/admin_full_audit_vectors.json");
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let vectors: Json = serde_json::from_str(&text).unwrap();
        let traces = vectors["traces"].as_array().unwrap();
        let diagnostics = vectors["diagnostics"].as_array().unwrap();
        assert_eq!(
            String::from_utf8(audit_export_document(true, traces, diagnostics)).unwrap(),
            vectors["document"].as_str().unwrap()
        );
        assert_eq!(
            String::from_utf8(audit_export_document(false, &[], &[])).unwrap(),
            vectors["empty_document"].as_str().unwrap()
        );
        for (index, trace) in traces.iter().enumerate() {
            let record = serde_json::json!({"index": index, "trace": trace});
            assert_eq!(
                record_view_bytes(&record) as u64,
                vectors["record_bytes"][index].as_u64().unwrap(),
                "record {index}"
            );
        }
    }

    /// Each errno and Windows code the export save names, and the fallback.
    #[test]
    fn audit_export_save_errors_follow_python() {
        let message = |raw: i32| audit_export_save_error(&std::io::Error::from_raw_os_error(raw));
        let space = "Audit export could not be saved: not enough space. Free space or choose another drive.";
        let writable = "Audit export could not be saved: the destination is not writable. \
                        Choose a writable folder or close applications using the destination file.";
        let unavailable = "Audit export could not be saved: the destination is unavailable. \
                           Choose an available folder or drive.";
        let other = "Audit export file could not be saved. Try another destination.";
        let cases: &[(i32, &str)] = if cfg!(windows) {
            &[
                (112, space),
                (39, space),
                (5, writable),
                (32, writable),
                (19, writable),
                (2, unavailable),
                (3, unavailable),
                (267, unavailable),
                (21, writable),
                (87, other),
            ]
        } else {
            &[
                (28, space),
                (13, writable),
                (1, writable),
                (30, writable),
                (2, unavailable),
                (20, unavailable),
                (19, unavailable),
                (22, other),
            ]
        };
        for (raw, want) in cases {
            assert_eq!(message(*raw), *want, "code {raw}");
        }
    }
}
