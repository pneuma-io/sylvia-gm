//! The URLs provider requests go to, read with the `url` crate (WHATWG, as reqwest reads them).
//!
//! The OpenAI and Anthropic SDKs take the configured base URL, add a trailing slash to its path
//! and query, then append the endpoint (`chat/completions`). So a query in the base URL swallows
//! the endpoint (`http://h/v1?key=1` sends to `http://h/v1?key=1/chat/completions`); that stays,
//! because that is where the SDK sends it.

pub use url::Url;

/// A URL a request cannot go to; the text says why.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidUrl(pub String);

/// Why `url` can't be used as written, before any parsing. Each of these is a URL the parser would
/// quietly rewrite into another one (so the request, and its API key, could go to a host other
/// than the one written), and the old code refused it when the provider was built:
/// - an ASCII control character anywhere (httpx refused it; the parser drops tab, CR and LF);
/// - a space at the start or end (the parser trims it), or in the authority;
/// - a backslash anywhere (the parser reads it as `/`, ending the host early);
/// - an authority that isn't ASCII, or has a bracket outside an IPv6 host
///   ([`sylvia_base::weburl::written_authority_problem`]: CPython's `urlsplit` refused NFKC
///   look-alikes of `/ ? # @ :` and unbalanced brackets).
pub fn problem(url: &str) -> Option<InvalidUrl> {
    if let Some((index, character)) = url.chars().enumerate().find(|(_, c)| c.is_ascii_control()) {
        return Some(InvalidUrl(format!(
            "Invalid non-printable ASCII character in URL, {character:?} at position {index}."
        )));
    }
    let invalid = |why: &str| Some(InvalidUrl(format!("Invalid URL {url:?}: {why}")));
    if url != url.trim() {
        return invalid("it starts or ends with a space");
    }
    if url.contains('\\') {
        return invalid("it holds a backslash");
    }
    // A scheme must be followed by `//`: the parser reads `https:/host` and `https:host` as a
    // host, where httpx read no host (and sent nothing).
    if let Some((scheme, rest)) = url.split_once(':') {
        let mut characters = scheme.chars();
        let is_scheme = characters.next().is_some_and(|first| first.is_ascii_alphabetic())
            && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        if is_scheme && !rest.starts_with("//") {
            return invalid("its scheme is not followed by //");
        }
    }
    let after_scheme = url.split_once("://").map_or("", |(_, rest)| rest);
    if after_scheme[..after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len())].contains(' ') {
        return invalid("its authority holds a space");
    }
    // httpx refused a host of four dot-separated numbers that isn't an IPv4 address, whatever the
    // scheme (`127.0.0.01`, `127.0.0.300`).
    let host = sylvia_base::weburl::written_authority(url).map(|written| written.host).unwrap_or_default();
    let parts: Vec<&str> = host.split('.').collect();
    let ipv4_like = parts.len() == 4
        && parts.iter().all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()));
    if ipv4_like && host.parse::<std::net::Ipv4Addr>().is_err() {
        return invalid("its host is not a valid IPv4 address");
    }
    match sylvia_base::weburl::written_authority_problem(url)? {
        sylvia_base::weburl::AuthorityProblem::Bracket => {
            Some(InvalidUrl(sylvia_base::weburl::INVALID_IPV6.into()))
        }
        problem => invalid(problem.message()),
    }
}

/// `url` read for a request: refused for any [`problem`], else as the parser reads it, but only
/// when the parser keeps the host as written (apart from ASCII case). A host the parser would
/// rewrite (percent-escapes decoded, IPv4 shorthand such as `127.1` widened, IDNA) is refused, so
/// a request never goes to a host other than the one written.
pub fn parse(url: &str) -> Result<Url, InvalidUrl> {
    if let Some(problem) = problem(url) {
        return Err(problem);
    }
    let parsed = Url::parse(url).map_err(|error| match error {
        url::ParseError::InvalidIpv6Address => InvalidUrl(format!("Invalid IPv6 address: {url:?}")),
        other => InvalidUrl(format!("Invalid URL {url:?}: {other}")),
    })?;
    host_kept(url, &parsed)?;
    Ok(parsed)
}

/// `Err` when `parsed` names a host other than the one written in `raw` (apart from ASCII case).
fn host_kept(raw: &str, parsed: &Url) -> Result<(), InvalidUrl> {
    let written = sylvia_base::weburl::written_authority(raw).map(|written| written.host).unwrap_or_default();
    match parsed.host_str() {
        // An empty written host with a parsed one is extra slashes skipped (`https:///host`).
        Some(host) if !written.eq_ignore_ascii_case(host) => {
            Err(InvalidUrl(format!("Invalid URL {raw:?}: its host would be read as {host:?}")))
        }
        _ => Ok(()),
    }
}

/// `url` in the form a request sends.
pub fn normalise(url: &str) -> Result<String, InvalidUrl> {
    parse(url).map(String::from)
}

/// The SDK's request URL for an endpoint path such as `/chat/completions`. A base with any
/// [`problem`], or one httpx refused (an IPv6 host the parser refuses, a port that is not digits),
/// fails here, so the provider is not built. A base httpx accepted but the parser cannot use
/// (empty, relative, a port of digits out of range) is joined as text, so building the provider
/// succeeds and its first request fails, as the SDK's did.
pub fn sdk_endpoint(base_url: &str, endpoint: &str) -> Result<String, InvalidUrl> {
    if let Some(problem) = problem(base_url) {
        return Err(problem);
    }
    // httpx's port: everything after the first `:` of the host and port (not inside brackets).
    let digits_port = || {
        let after_scheme = base_url.split_once("://").map_or("", |(_, rest)| rest);
        let authority = &after_scheme[..after_scheme.find(['/', '?', '#']).unwrap_or(after_scheme.len())];
        let hostport = authority.rsplit_once('@').map_or(authority, |(_, hostport)| hostport);
        let port = match hostport.rsplit_once(']') {
            Some((_, after)) => after.strip_prefix(':'),
            None => hostport.split_once(':').map(|(_, port)| port),
        };
        port.is_some_and(|port| !port.is_empty() && port.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let mut url = match Url::parse(base_url) {
        Ok(url) => {
            host_kept(base_url, &url)?;
            url
        }
        // httpx refused a relative URL whose path starts with `//` or `:`.
        Err(url::ParseError::RelativeUrlWithoutBase)
            if base_url.starts_with("//") || base_url.starts_with(':') =>
        {
            return Err(InvalidUrl(format!(
                "Invalid URL {base_url:?}: a relative URL cannot start with // or :"
            )));
        }
        Err(url::ParseError::RelativeUrlWithoutBase) => return Ok(joined(base_url, endpoint)),
        Err(url::ParseError::InvalidPort) if digits_port() => return Ok(joined(base_url, endpoint)),
        Err(_) => return Err(parse(base_url).unwrap_err()),
    };
    let mut raw = url.path().to_owned();
    if let Some(query) = url.query() {
        raw.push('?');
        raw.push_str(query);
    }
    if !raw.ends_with('/') {
        raw.push('/');
    }
    raw.push_str(endpoint.trim_start_matches('/'));
    let (path, query) = match raw.split_once('?') {
        Some((path, query)) => (path.to_owned(), Some(query.to_owned())),
        None => (raw, None),
    };
    url.set_path(&path);
    url.set_query(query.as_deref());
    Ok(url.into())
}

/// `base` and `endpoint` joined as text, as the SDK joins a raw path: a `/` between them.
fn joined(base: &str, endpoint: &str) -> String {
    let mut raw = base.to_owned();
    if !raw.ends_with('/') {
        raw.push('/');
    }
    raw + endpoint.trim_start_matches('/')
}

/// The `Host` header for `url`: the host (IPv6 in brackets) and any port other than the
/// scheme's default.
pub fn host_header(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}
