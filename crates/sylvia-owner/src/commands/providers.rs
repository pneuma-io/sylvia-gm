//! Provider commands: `interfaces/commands/providers.py`.
//!
//! Also here, beside `set_chat_defaults`, three helpers from lane 5's files (ported by lane 4 at
//! the manager's request): `interfaces/_chat_start.explicit_effort` and `explicit_speed`, and
//! `interfaces/_session_reasoning.catalog_model_info`.

use super::provider_config::{
    catalog_model_info, config_error, config_path, explicit_effort, explicit_speed, model_choices, providers,
    with_sources,
};
use crate::dispatch_types::DispatchContext;
use std::path::PathBuf;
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
    remove_provider_settings, save_provider_settings, set_chat_defaults_settings, set_default_model_settings,
    SaveProvider,
};
use sylvia_provider::config::validation::{validate_provider_model, Validate};
use sylvia_provider::config::{data_from_json, default_config_path, reply_json, Data};

/// `params.get(key)` as the Python value it holds (`None` when absent).
fn param(params: &JsonMap, key: &str) -> CodedResult<Data> {
    params.get(key).map_or(Ok(Data::None), |value| data_from_json(value).map_err(config_error))
}

fn reply(value: &Data) -> CodedResult<Json> {
    reply_json(value).map_err(config_error)
}

/// `handle_model_choices`: `tuple(ctx.model_choices())`.
pub async fn handle_model_choices(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    Ok(Json::Array(model_choices(ctx).await?))
}

/// `handle_provider_settings`: `provider_settings(ctx.storage_root / "config.yaml")`.
pub async fn handle_provider_settings(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    let path = config_path(ctx);
    reply(&with_sources(|sources| provider_settings(sources, &path))?)
}

/// `handle_detect_local_providers`: probe the fixed loopback presets.
pub async fn handle_detect_local_providers(_ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    reply(&detect_local_providers(network_clients().as_ref()).await.map_err(config_error)?)
}

/// `handle_discover_provider_models`: one provider's model catalogue, searched and paged.
pub async fn handle_discover_provider_models(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let default_config = default_config_path();
    let env = Environment::current();
    let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
    let mut request = Discover {
        provider_id: param(params, "provider_id")?,
        preset_id: param(params, "preset_id")?,
        base_url: param(params, "base_url")?,
        credential: param(params, "credential")?,
        headers: param(params, "headers")?,
        query: param(params, "query")?,
        ..Discover::default()
    };
    // `params.get("offset", 0)` and `params.get("limit", 100)`: only a missing key takes the default.
    if params.contains_key("offset") {
        request.offset = param(params, "offset")?;
    }
    if params.contains_key("limit") {
        request.limit = param(params, "limit")?;
    }
    let path = config_path(ctx);
    let found =
        discover_provider_models(sources, &path, &request, network_clients().as_ref(), &now_isoformat)
            .await
            .map_err(config_error)?;
    reply(&found)
}

/// `handle_validate_provider_model`: one bounded agent-compatibility probe.
pub async fn handle_validate_provider_model(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let default_config = default_config_path();
    let env = Environment::current();
    let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
    let request = Validate {
        provider_id: param(params, "provider_id")?,
        preset_id: param(params, "preset_id")?,
        base_url: param(params, "base_url")?,
        credential: param(params, "credential")?,
        model_id: param(params, "model_id")?,
        transport: param(params, "transport")?,
        headers: param(params, "headers")?,
    };
    let path = config_path(ctx);
    let report = validate_provider_model(sources, &path, &request, network_clients().as_ref())
        .await
        .map_err(config_error)?;
    reply(&report)
}

/// `handle_save_provider_settings`: save one model, then reload the provider resolver.
pub async fn handle_save_provider_settings(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let providers = providers(ctx)?;
    let request = SaveProvider {
        provider_id: param(params, "provider_id")?,
        preset_id: param(params, "preset_id")?,
        display_name: param(params, "display_name")?,
        base_url: param(params, "base_url")?,
        credential: param(params, "credential")?,
        model_id: param(params, "model_id")?,
        model_name: param(params, "model_name")?,
        context_window: param(params, "context_window")?,
        max_output_tokens: param(params, "max_output_tokens")?,
        declared_max_output_tokens: param(params, "declared_max_output_tokens")?,
        builder_output_tokens: param(params, "builder_output_tokens")?,
        declared_context_window: param(params, "declared_context_window")?,
        declared_context_source: param(params, "declared_context_source")?,
        runtime_context_window: param(params, "runtime_context_window")?,
        runtime_context_source: param(params, "runtime_context_source")?,
        configured_context_window: param(params, "configured_context_window")?,
        context_observed_at: param(params, "context_observed_at")?,
        declared_context_observed_at: param(params, "declared_context_observed_at")?,
        runtime_context_observed_at: param(params, "runtime_context_observed_at")?,
        configured_context_observed_at: param(params, "configured_context_observed_at")?,
        transport: param(params, "transport")?,
        headers: param(params, "headers")?,
        supports_streaming: param(params, "supports_streaming")?,
        supports_tools: param(params, "supports_tools")?,
        gm_context: param(params, "gm_context")?,
        ..SaveProvider::default()
    };
    let path = config_path(ctx);
    let saved = with_sources(|sources| save_provider_settings(sources, &path, &request, &now_isoformat))?;
    providers.reload().await?;
    reply(&saved)
}

/// `handle_remove_provider_settings`: remove one connection, then reload the provider resolver.
pub async fn handle_remove_provider_settings(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let providers = providers(ctx)?;
    let provider_id = param(params, "provider_id")?;
    let path = config_path(ctx);
    with_sources(|sources| remove_provider_settings(sources, &path, &provider_id))?;
    providers.reload().await?;
    let mut result = JsonMap::new();
    result.insert("status".into(), Json::String("removed".into()));
    Ok(Json::Object(result))
}

/// `handle_set_default_model`.
pub async fn handle_set_default_model(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let (provider_id, model_id) = (param(params, "provider_id")?, param(params, "model_id")?);
    let path = config_path(ctx);
    reply(&with_sources(|sources| set_default_model_settings(sources, &path, &provider_id, &model_id))?)
}

/// `handle_set_chat_defaults`: save the model, effort and speed new chats start from; existing
/// chats are untouched.
pub async fn handle_set_chat_defaults(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let path = config_path(ctx);
    let (provider_id, model_id) = (param(params, "provider_id")?, param(params, "model_id")?);
    let selection =
        with_sources(|sources| require_configured_model(sources, &path, &provider_id, &model_id))?;
    let text = |key: &str| selection.get_str(key).and_then(Data::as_str).unwrap_or_default().to_owned();
    let (provider_id, model_id) = (text("provider_id"), text("model_id"));
    let choices = model_choices(ctx).await?;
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
/// connection error, as Python's installer fails when its `httpx.Client` cannot be made.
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

/// The installer's system: the download client (`httpx.Client(timeout=httpx.Timeout(30.0,
/// read=60.0), follow_redirects=False)`) and the free-space reading.
pub(crate) fn claude_install_system() -> sylvia_provider::claude_install::InstallSystem {
    let mut settings =
        sylvia_provider::net::ClientSettings::from_system(sylvia_provider::claude_install::INSTALL_TIMEOUTS);
    settings.follow_redirects = false;
    let transport: std::sync::Arc<dyn sylvia_provider::http::HttpTransport> =
        match sylvia_provider::net::NetworkTransport::new(settings) {
            Ok(transport) => std::sync::Arc::new(transport),
            Err(
                sylvia_provider::proxy::ProxyError::Value(message)
                | sylvia_provider::proxy::ProxyError::Internal(message),
            ) => std::sync::Arc::new(UnavailableTransport(message)),
        };
    sylvia_provider::claude_install::InstallSystem::new(
        transport,
        std::sync::Arc::new(|path: &std::path::Path| crate::desktop_update::storage::disk_free(path)),
    )
}

/// `handle_claude_connection`: Sylvia's own Claude Code copy and its sign-in
/// (`claude_settings_action`). `add_model` needs the provider resolver, which is reloaded after
/// it; a `ProviderConnectionError` is the owner's protocol refusal with its text. The action
/// installs, signs in and runs the binary, so it runs on a blocking thread.
pub async fn handle_claude_connection(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_provider::config::claude_settings::{claude_settings_action, ClaudeSettingsError};
    let action = params.get("action").cloned().unwrap_or(Json::Null);
    let adding = action.as_str() == Some("add_model");
    let resolver = if adding { Some(std::sync::Arc::clone(providers(ctx)?)) } else { ctx.providers.clone() };
    let options = params.get("options").cloned().unwrap_or(Json::Null);
    let storage_root = ctx.storage_root.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let default_config = default_config_path();
        let env = Environment::current();
        let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
        claude_settings_action(
            sources,
            &storage_root,
            &action,
            &options,
            &claude_install_system,
            &now_isoformat,
        )
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    let result = match outcome {
        Ok(result) => result,
        Err(ClaudeSettingsError::Connection(message)) => {
            return Err(CodedError::rejected(message).with_error_type("OwnerProtocolError"))
        }
        Err(ClaudeSettingsError::Config(failure)) => return Err(config_error(failure)),
        Err(ClaudeSettingsError::Internal(message)) => {
            return Err(CodedError::new("internal_error", message).with_error_type("Exception"))
        }
    };
    if adding {
        if let Some(resolver) = resolver {
            resolver.reload().await?;
        }
    }
    Ok(Json::Object(result))
}

/// `handle_chatgpt_connection`: `chatgpt_settings_action(storage_root, action, model)`, with a
/// `CodexConnectionError` replied as `OwnerProtocolError`. The resolver reloads after `add_model`,
/// and after any action that refreshed the saved models' effort or speed options.
pub async fn handle_chatgpt_connection(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    use sylvia_provider::config::chatgpt_settings::{chatgpt_settings_action, ChatGPTSettingsError};
    use sylvia_provider::config::host_browser::open_in_browser;
    let action = params.get("action").cloned().unwrap_or(Json::Null);
    let adding = action.as_str() == Some("add_model");
    let resolver = if adding { Some(std::sync::Arc::clone(providers(ctx)?)) } else { ctx.providers.clone() };
    let model = params.get("model").cloned().unwrap_or(Json::Null);
    let storage_root = ctx.storage_root.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        let default_config = default_config_path();
        let env = Environment::current();
        let sources = ConfigSources { default_config: &default_config, seal: &PlatformSeal, env: &env };
        chatgpt_settings_action(
            sources,
            &storage_root,
            &action,
            &model,
            None,
            &open_in_browser,
            &now_isoformat,
        )
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    let result = match outcome {
        Ok(result) => result,
        Err(ChatGPTSettingsError::Codex(error)) if error.is_connection_error() => {
            return Err(CodedError::rejected(error.message()).with_error_type("OwnerProtocolError"))
        }
        Err(ChatGPTSettingsError::Codex(error)) => {
            return Err(CodedError::new("internal_error", error.message()).with_error_type(error.class_name()))
        }
        Err(ChatGPTSettingsError::Config(failure)) => return Err(config_error(failure)),
    };
    let refreshed = crate::commands::params::flag(result.get("saved_models_refreshed"));
    if adding || refreshed {
        if let Some(resolver) = resolver {
            resolver.reload().await?;
        }
    }
    Ok(Json::Object(result))
}

/// `handle_open_provider_setup`: `open_provider_setup(params.get("preset_id"))`, which opens
/// only a shipped service's setup page.
pub async fn handle_open_provider_setup(_ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let preset_id = param(params, "preset_id")?;
    let opened = tokio::task::spawn_blocking(move || {
        sylvia_provider::config::provider_settings::open_provider_setup(&preset_id)
    })
    .await
    .map_err(|error| CodedError::new("internal_error", error.to_string()))?;
    reply(&opened.map_err(config_error)?)
}

/// `_MAX_ADMIN_AUDIT_VIEW_BYTES` (`owner_process.py`): the largest record the live view carries.
const MAX_ADMIN_AUDIT_VIEW_BYTES: usize = 256 * 1024;

/// `CommandRejected(message)`.
fn command_rejected(message: &str) -> CodedError {
    CodedError::rejected(message)
}

/// `OwnerProtocolError(message)`.
fn protocol(message: &str) -> CodedError {
    CodedError::rejected(message).with_error_type("OwnerProtocolError")
}

/// `handle_admin_full_audit_status`: `AuthorityOwner.admin_full_audit_status()`.
pub async fn handle_admin_full_audit_status(ctx: &DispatchContext, _params: &JsonMap) -> CodedResult<Json> {
    let _operation = super::operation(ctx)?;
    Ok(Json::Object(ctx.store.narration().admin_full_audit_status()))
}

/// `handle_set_admin_full_audit`: `set_admin_full_audit(_optional_bool(params, "enabled"))`.
pub async fn handle_set_admin_full_audit(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let enabled = crate::commands::params::optional_bool(params, "enabled")?;
    let _operation = super::operation(ctx)?;
    Ok(Json::Object(ctx.store.narration().set_admin_full_audit(enabled)))
}

/// `handle_admin_full_audit_record`: one exact trace, `{"index", "trace"}`, unless its compact
/// ASCII encoding is over the live-view limit, which answers with its size instead.
pub async fn handle_admin_full_audit_record(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let index = crate::commands::params::required_nonnegative_int(params, "index")?;
    // `admin_full_audit_record(index)`: `with self._operation(), self._narration_lock:`.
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

/// The `errno` Python gives an `OSError`: on Windows CPython's `winerror_to_errno` for the
/// codes whose errno `audit_export_save_error` tests (any other code is `EINVAL`), elsewhere the
/// raw error number.
fn python_errno(error: &std::io::Error) -> Option<i32> {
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

/// `audit_export_save_error(error)`: the save failure explained without paths or payloads.
fn audit_export_save_error(error: &std::io::Error) -> String {
    let errno = python_errno(error);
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

/// One value as `json.dumps(value, ensure_ascii=False, allow_nan=False, indent=2)`, each line
/// after the first indented four more spaces, as the export writes its list items.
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

/// `export_admin_full_audit`'s document: the enabled flag, the traces and the safe mechanics
/// diagnostics, written exactly as Python's streaming writer writes them.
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

/// `handle_export_admin_full_audit`: one immutable audit snapshot, written atomically to the
/// selected file (a temporary file beside it, fsynced, then renamed over it).
pub async fn handle_export_admin_full_audit(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let text = crate::commands::params::required(params, "destination_path")?;
    let selected = std::path::PathBuf::from(&text);
    let Some(name) = selected.file_name().map(|name| name.to_string_lossy().into_owned()) else {
        return Err(protocol("Audit export destination must be an absolute file path"));
    };
    if !selected.is_absolute() {
        return Err(protocol("Audit export destination must be an absolute file path"));
    }
    let parent = selected.parent().unwrap_or(&selected);
    let parent = crate::commands::params::resolve_strict(parent)
        .map_err(|error| command_rejected(&audit_export_save_error(&error)))?;
    let destination = parent.join(&name);
    // `not destination.exists() or destination.is_file()`.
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
    // after both, as Python's `with` block ends before the write.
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

/// `handle_interrupt_provider_stream`: cancel only the live Builder or provider attempt.
pub async fn handle_interrupt_provider_stream(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = crate::commands::params::required(params, "campaign_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    ctx.leases.interrupt_provider_work(&campaign_id, &attempt_id)?;
    let mut reply = JsonMap::new();
    reply.insert("status".into(), "interrupted".into());
    Ok(Json::Object(reply))
}

/// `handle_disconnect_provider_stream`: `{"disconnect_deadline": ...}`.
pub async fn handle_disconnect_provider_stream(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = crate::commands::params::required(params, "campaign_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    let generation = crate::commands::params::optional_nonnegative_int(params, "attachment_generation")?;
    let deadline = ctx.leases.disconnect_provider_work(&campaign_id, &attempt_id, generation)?;
    let mut reply = JsonMap::new();
    reply.insert("disconnect_deadline".into(), crate::owner_json::float_value(deadline)?);
    Ok(Json::Object(reply))
}

/// `handle_provider_stream_heartbeat`: `{"attachment_deadline", "attachment_generation"}`, or,
/// with no lease, the stream's [`untracked_provider_stream`] answer (#785).
pub async fn handle_provider_stream_heartbeat(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = crate::commands::params::required(params, "campaign_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    let generation = crate::commands::params::optional_nonnegative_int(params, "attachment_generation")?;
    match ctx.leases.heartbeat_provider_work(&campaign_id, &attempt_id, generation)? {
        Some((deadline, generation)) => {
            crate::commands::sessions::run_control::attachment_value(deadline, generation)
        }
        None => untracked_provider_stream(ctx, &campaign_id, &attempt_id, generation).await,
    }
}

/// A provider stream heartbeat or reconnect with no lease (#785). The loop saves the accepted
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
    let unavailable = || {
        CodedError::rejected("Provider stream attachment is unavailable").with_error_type("CommandRejected")
    };
    if ctx.leases.provider_grace_expired(session_id, attempt_id) {
        return Err(unavailable());
    }
    let activity = crate::commands::sessions::common::campaign_loop(ctx)?
        .builder_activity(session_id, Some(attempt_id))
        .await?;
    match activity.as_ref().and_then(|activity| activity.get("status")).and_then(Json::as_str) {
        // Saved or live but not tracked yet, or not saved yet.
        None | Some("active" | "unavailable") if expected_generation.is_none() => Ok(unattached(None)),
        None | Some("active" | "unavailable") => Err(unavailable()),
        Some(outcome) => Ok(unattached(Some(outcome))),
    }
}

/// `handle_provider_stream_status`: the loop's saved Builder activity when it is not active,
/// else the lease's status. A live admitted run can precede its lease or outlive its release, so
/// only saved terminal evidence completes it.
pub async fn handle_provider_stream_status(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let session_id = crate::commands::params::required(params, "campaign_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    let activity = crate::commands::sessions::common::campaign_loop(ctx)?
        .builder_activity(&session_id, Some(&attempt_id))
        .await?;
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

/// `handle_reconnect_provider_stream`: `{"attachment_generation": ...}`, or, with no lease, the
/// stream's [`untracked_provider_stream`] answer (#785).
pub async fn handle_reconnect_provider_stream(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let campaign_id = crate::commands::params::required(params, "campaign_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    let generation = crate::commands::params::optional_nonnegative_int(params, "attachment_generation")?;
    let Some(generation) = ctx.leases.reconnect_provider_work(&campaign_id, &attempt_id, generation)? else {
        return untracked_provider_stream(ctx, &campaign_id, &attempt_id, generation).await;
    };
    let mut reply = JsonMap::new();
    reply.insert("attachment_generation".into(), generation.into());
    Ok(Json::Object(reply))
}

/// `handle_inspect_provider_thinking`: `{"text": owner.inspect_provider_thinking(...)}`, the
/// selected response's readable thinking or `null`.
pub async fn handle_inspect_provider_thinking(ctx: &DispatchContext, params: &JsonMap) -> CodedResult<Json> {
    let session_id = crate::commands::params::required(params, "session_id")?;
    let attempt_id = crate::commands::params::required(params, "attempt_id")?;
    let response_id = crate::commands::params::required(params, "response_id")?;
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

    /// `tests/vectors/admin_full_audit_vectors.json`, from `generate_admin_full_audit_vectors.py`:
    /// the export document Python writes for two traces (nested values, Unicode, escapes, empty
    /// containers, a float) and one diagnostic, the document with nothing captured, and the live
    /// view's byte count for each record. The `admin-commands` session covers the commands
    /// themselves, with nothing captured.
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

    /// `audit_export_save_error`: each errno and Windows code Python names, and the fallback.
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
