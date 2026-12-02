//! What the provider code reads from a URL, as one named predicate per check: ChatGPT sign-in
//! links, the endpoint facts that bind reasoning and speed controls and replay flags to a
//! documented host, the loopback presets local discovery may probe, the base URL a person may
//! save, the OpenCode routes, and the endpoint an audit trace may show.
//!
//! `tests/hostile_urls.rs` pins what each predicate accepts and refuses.

pub use crate::pyurl::UrlError;
use crate::pyurl::{urlsplit, urlunsplit, SplitUrl};

/// `chatgpt_account.sign_in_link`: only `https` on `auth.openai.com` or `auth.chatgpt.com`,
/// without user information, on the default port.
pub fn chatgpt_sign_in_link(url: &str) -> bool {
    let Ok(parsed) = urlsplit(url) else { return false };
    let host = parsed.hostname();
    let Ok(port) = parsed.port() else { return false };
    parsed.scheme == "https"
        && matches!(host.as_deref(), Some("auth.openai.com" | "auth.chatgpt.com"))
        && parsed.username().is_none_or(str::is_empty)
        && parsed.password().is_none_or(str::is_empty)
        && matches!(port, None | Some(443))
}

/// The facts the provider code reads from a base URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The scheme, lowercase.
    pub scheme: String,
    /// The authority exactly as written (user information, host and port).
    pub authority: String,
    /// The host, lowercase, without brackets; `None` when there is none.
    pub host: Option<String>,
    /// The path as written.
    pub path: String,
    /// The port, read only when asked (`Err` for a port that cannot be read).
    port: Result<Option<u16>, UrlError>,
}

impl Endpoint {
    /// `https` on the default port. The port is evaluated only for `https`, so only then can a
    /// bad port fail.
    pub fn secure(&self) -> Result<bool, UrlError> {
        Ok(self.scheme == "https" && matches!(self.port.clone()?, None | Some(443)))
    }
}

/// The endpoint facts of `base_url`. `Err` where the URL cannot be read.
pub fn endpoint(base_url: &str) -> Result<Endpoint, UrlError> {
    let parts = urlsplit(base_url)?;
    Ok(Endpoint {
        host: parts.hostname(),
        port: parts.port(),
        scheme: parts.scheme,
        authority: parts.netloc,
        path: parts.path,
    })
}

/// Local discovery probes a preset only on a loopback host (`127.0.0.1`, `localhost`, `::1`).
pub fn loopback_preset(base_url: &str) -> Result<bool, UrlError> {
    Ok(matches!(endpoint(base_url)?.host.as_deref(), Some("127.0.0.1" | "localhost" | "::1")))
}

/// Why a base URL cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseUrlRefusal {
    /// The URL cannot be read (Python's `ValueError` from `urlsplit`).
    Unreadable(UrlError),
    /// Not a plain HTTP(S) API base URL.
    NotPlain,
}

/// A base URL a person may save: `http` or `https`, a host, no user information, no query and no
/// fragment.
pub fn plain_base_url(candidate: &str) -> Result<(), BaseUrlRefusal> {
    let parsed = urlsplit(candidate).map_err(BaseUrlRefusal::Unreadable)?;
    if !matches!(parsed.scheme.as_str(), "http" | "https")
        || parsed.hostname().is_none_or(|host| host.is_empty())
        || parsed.username().is_some()
        || parsed.password().is_some()
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
    {
        return Err(BaseUrlRefusal::NotPlain);
    }
    Ok(())
}

/// `is_opencode_inference(base_url)`: the documented OpenCode gateway.
pub fn opencode_inference(base_url: &str) -> Result<bool, UrlError> {
    let url = endpoint(base_url)?;
    let trimmed = url.path.trim_end_matches('/');
    Ok(url.scheme == "https"
        && url.authority == "opencode.ai"
        && (url.path.starts_with("/inference/") || trimmed == "/zen/v1" || trimmed == "/zen/go/v1"))
}

/// `base_url` with its path replaced, everything else as written.
pub fn with_path(base_url: &str, path: &str) -> Result<String, UrlError> {
    let url = urlsplit(base_url)?;
    Ok(urlunsplit(&SplitUrl { path: path.to_owned(), ..url }))
}

/// The endpoint an audit trace shows: scheme, host, port and path only, or `unavailable`.
pub fn audit_endpoint(raw: &str) -> String {
    let Ok(parts) = urlsplit(raw) else { return "unavailable".into() };
    if parts.scheme.is_empty() || parts.netloc.is_empty() {
        return "unavailable".into();
    }
    let mut host = parts.hostname().unwrap_or_default();
    if host.contains(':') && !host.starts_with('[') {
        host = format!("[{host}]");
    }
    let authority = match parts.port() {
        Ok(Some(port)) => format!("{host}:{port}"),
        _ => host,
    };
    // `urlunsplit((scheme, authority, path, "", ""))`.
    let path = if !parts.path.is_empty() && !parts.path.starts_with('/') {
        format!("/{}", parts.path)
    } else {
        parts.path.clone()
    };
    format!("{}://{authority}{path}", parts.scheme)
}
