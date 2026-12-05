//! What the provider code reads from a URL, as one named predicate per check: ChatGPT sign-in
//! links, the endpoint facts that bind reasoning and speed controls and replay flags to a
//! documented host, the loopback presets local discovery may probe, the base URL a person may
//! save, the OpenCode routes, and the endpoint an audit trace may show.
//!
//! URLs are read with the `url` crate (WHATWG), as the request itself is. Every host comparison
//! uses the host only when the parser kept it as written ([`exact_host`]), so percent-escapes,
//! IDNA, IPv4 shorthand, extra slashes or a stray tab can never make a URL look like a documented
//! host. Paths are compared as written, and only when the parser kept them so.
//!
//! `tests/hostile_urls.rs` pins what each predicate accepts and refuses.

pub use sylvia_base::weburl::UrlError;
use sylvia_base::weburl::{exact_host, has_unsafe_characters, parse, written_authority, Url, INVALID_IPV6};

/// `https` with this exact host as written, and no user information or explicit port other than
/// 443.
fn written_https(raw: &str, url: &Url) -> Option<String> {
    let written = written_authority(raw)?;
    let port_ok = written.port.is_none_or(|port| matches!(port, "" | "443"));
    (url.scheme() == "https" && written.userinfo.is_none() && port_ok).then(|| exact_host(raw, url)).flatten()
}

/// A ChatGPT sign-in link: `https` on `auth.openai.com` or `auth.chatgpt.com` as written, with no
/// user information, on the default port, and no unsafe character anywhere.
pub fn chatgpt_sign_in_link(url: &str) -> bool {
    if has_unsafe_characters(url) {
        return false;
    }
    let Ok(parsed) = parse(url) else { return false };
    matches!(written_https(url, &parsed).as_deref(), Some("auth.openai.com" | "auth.chatgpt.com"))
}

/// The facts the provider code reads from a base URL. A URL the parser cannot read has none:
/// no host, no path, not secure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    /// The scheme, lowercase.
    pub scheme: String,
    /// The authority exactly as written (user information, host and port).
    pub authority: String,
    /// The host as written, lowercase, without brackets; `None` when there is none, or the parser
    /// would read a different one.
    pub host: Option<String>,
    /// The path as written, when the parser keeps it so; `None` otherwise.
    pub path: Option<String>,
    /// The port as written, if any.
    port: Option<String>,
}

impl Endpoint {
    fn unknown() -> Self {
        Self { scheme: String::new(), authority: String::new(), host: None, path: None, port: None }
    }

    /// `https` on the default port (none written, or 443). The port is read only for `https`,
    /// so only then can a port that is not a number in range fail, with the text Sylvia has always
    /// shown for it.
    pub fn secure(&self) -> Result<bool, UrlError> {
        if self.scheme != "https" {
            return Ok(false);
        }
        let Some(port) = self.port.as_deref().filter(|port| !port.is_empty()) else { return Ok(true) };
        if !port.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(UrlError(format!(
                "Port could not be cast to integer value as {}",
                crate::pyobj::py_repr_str(port)
            )));
        }
        let digits = port.trim_start_matches('0');
        if digits.len() > 5 || digits.parse::<u32>().unwrap_or(0) > 65_535 {
            return Err(UrlError("Port out of range 0-65535".into()));
        }
        Ok(digits == "443")
    }
}

/// The endpoint facts of `base_url`. `Err` for a base the provider would refuse to build
/// ([`crate::request_url::problem`]) and for an IPv6 host the parser refuses ([`INVALID_IPV6`]),
/// as before; any other URL that cannot be read has no facts.
pub fn endpoint(base_url: &str) -> Result<Endpoint, UrlError> {
    // A base the provider would refuse to build ([`crate::request_url::problem`]) is the error
    // it always was here (review F2).
    if let Some(problem) = crate::request_url::problem(base_url) {
        return Err(UrlError(problem.0));
    }
    if has_unsafe_characters(base_url) {
        return Ok(Endpoint::unknown());
    }
    let url = match parse(base_url) {
        Ok(url) => url,
        Err(error) if error.0 == INVALID_IPV6 => return Err(error),
        Err(_) => {
            // No facts, but an `https` port that is not a number in range still fails when
            // `secure` reads it, as it always has.
            let https =
                base_url.split_once("://").is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("https"));
            let bad_port = written_authority(base_url)
                .and_then(|written| written.port)
                .filter(|port| !port.is_empty() && port.parse::<u16>().is_err());
            return Ok(match bad_port {
                Some(port) if https => {
                    Endpoint { scheme: "https".into(), port: Some(port.to_owned()), ..Endpoint::unknown() }
                }
                _ => Endpoint::unknown(),
            });
        }
    };
    let Some(written) = written_authority(base_url) else { return Ok(Endpoint::unknown()) };
    let (_, after_scheme) = base_url.split_once("://").expect("a written authority has a scheme");
    let authority = &after_scheme[..after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len())];
    let rest = &after_scheme[authority.len()..];
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let path_kept = path == url.path() || (path.is_empty() && url.path() == "/");
    // A URL with user information names no documented host: the facts never depend on how the
    // parser splits user information from the host.
    let host = exact_host(base_url, &url).filter(|_| written.userinfo.is_none()).map(|host| {
        match host.strip_prefix('[') {
            Some(inner) => inner.trim_end_matches(']').to_owned(),
            None => host,
        }
    });
    Ok(Endpoint {
        scheme: url.scheme().to_owned(),
        authority: authority.to_owned(),
        host,
        path: path_kept.then(|| path.to_owned()),
        port: written.port.map(str::to_owned),
    })
}

/// Local discovery probes a preset only on a loopback host as written: `127.0.0.1`,
/// `localhost` or `[::1]`.
pub fn loopback_preset(base_url: &str) -> Result<bool, UrlError> {
    Ok(matches!(endpoint(base_url)?.host.as_deref(), Some("127.0.0.1" | "localhost" | "::1")))
}

/// Whether a base URL names a model server on this machine or its local network, by its host
/// as written (#261): `localhost` or a name ending `.localhost`, `.local` (mDNS) or `.lan`; a
/// loopback, private or link-local IPv4 address; or the IPv6 loopback, a unique-local
/// (`fc00::/7`) or a link-local (`fe80::/10`) address. A connection failure there suggests
/// checking that the server is running. Any other host, and a URL that cannot be read, is not
/// local.
pub fn local_server(base_url: &str) -> bool {
    let Some(host) = endpoint(base_url).ok().and_then(|endpoint| endpoint.host) else {
        return false;
    };
    if host == "localhost" || [".localhost", ".local", ".lan"].iter().any(|suffix| host.ends_with(suffix)) {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(address)) => {
            address.is_loopback() || address.is_private() || address.is_link_local()
        }
        Ok(std::net::IpAddr::V6(address)) => {
            let first = address.segments()[0];
            address.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
        Err(_) => false,
    }
}

/// Why a base URL cannot be saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BaseUrlRefusal {
    /// The parser cannot read the URL; the text says why.
    Unreadable(UrlError),
    /// Not a plain HTTP(S) API base URL.
    NotPlain,
}

/// A base URL a person may save: `http` or `https`, a host as written, no user information, no
/// query, no fragment, and no unsafe character.
pub fn plain_base_url(candidate: &str) -> Result<(), BaseUrlRefusal> {
    if has_unsafe_characters(candidate) || !candidate.contains("://") {
        return Err(BaseUrlRefusal::NotPlain);
    }
    let url = parse(candidate).map_err(BaseUrlRefusal::Unreadable)?;
    let Some(written) = written_authority(candidate) else { return Err(BaseUrlRefusal::NotPlain) };
    if !matches!(url.scheme(), "http" | "https")
        || written.userinfo.is_some()
        || exact_host(candidate, &url).is_none()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(BaseUrlRefusal::NotPlain);
    }
    Ok(())
}

/// `is_opencode_inference(base_url)`: the documented OpenCode gateway, exactly as written.
pub fn opencode_inference(base_url: &str) -> Result<bool, UrlError> {
    let url = endpoint(base_url)?;
    let Some(path) = url.path.as_deref() else { return Ok(false) };
    let trimmed = path.trim_end_matches('/');
    Ok(url.scheme == "https"
        && url.authority == "opencode.ai"
        && (path.starts_with("/inference/") || trimmed == "/zen/v1" || trimmed == "/zen/go/v1"))
}

/// `base_url` with its path replaced: the scheme lowercase, the authority, query and fragment as
/// written.
pub fn with_path(base_url: &str, path: &str) -> Result<String, UrlError> {
    let url = endpoint(base_url)?;
    let (_, after_scheme) = base_url.split_once("://").ok_or_else(|| UrlError("no authority".into()))?;
    let rest = &after_scheme[url.authority.len()..];
    let rest = &rest[rest.find(['?', '#']).unwrap_or(rest.len())..];
    // The query and fragment as written, each only when it is not empty.
    let (query, fragment) = match rest.split_once('#') {
        Some((query, fragment)) => (query, fragment),
        None => (rest, ""),
    };
    let query = query.strip_prefix('?').unwrap_or(query);
    let mut url_text = format!("{}://{}{path}", url.scheme, url.authority);
    if !query.is_empty() {
        url_text.push('?');
        url_text.push_str(query);
    }
    if !fragment.is_empty() {
        url_text.push('#');
        url_text.push_str(fragment);
    }
    Ok(url_text)
}

/// The endpoint an audit trace shows: scheme, host, port and path only, or `unavailable`.
pub fn audit_endpoint(raw: &str) -> String {
    // Shows less, never more: also nothing for an authority the old reader refused (review F3).
    if has_unsafe_characters(raw) || sylvia_base::weburl::written_authority_problem(raw).is_some() {
        return "unavailable".into();
    }
    let (Ok(url), Some(written)) = (parse(raw), written_authority(raw)) else { return "unavailable".into() };
    // The host only as written (no IDNA or percent-decoding), and only when the user information
    // cannot be confused with it.
    let brackets = written.userinfo.is_some_and(|userinfo| userinfo.contains(['[', ']']));
    let Some(host) = exact_host(raw, &url).filter(|_| !brackets) else { return "unavailable".into() };
    // A port is shown when one is written (443 included), and the path as written.
    let port = match (written.port, url.port_or_known_default()) {
        (Some(text), Some(port)) if !text.is_empty() => format!(":{port}"),
        _ => String::new(),
    };
    let (_, after_scheme) = raw.split_once("://").expect("a written authority has a scheme");
    let rest = &after_scheme[after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len())..];
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    format!("{}://{host}{port}{path}", url.scheme())
}
