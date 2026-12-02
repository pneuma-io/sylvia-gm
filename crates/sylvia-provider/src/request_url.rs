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

/// `url` read for a request. ASCII control characters are refused rather than silently removed
/// or escaped.
pub fn parse(url: &str) -> Result<Url, InvalidUrl> {
    if let Some((index, character)) = url.chars().enumerate().find(|(_, c)| c.is_ascii_control()) {
        return Err(InvalidUrl(format!(
            "Invalid non-printable ASCII character in URL, {character:?} at position {index}."
        )));
    }
    Url::parse(url).map_err(|error| match error {
        url::ParseError::InvalidIpv6Address => InvalidUrl(format!("Invalid IPv6 address: {url:?}")),
        other => InvalidUrl(format!("Invalid URL {url:?}: {other}")),
    })
}

/// `url` in the form a request sends.
pub fn normalise(url: &str) -> Result<String, InvalidUrl> {
    parse(url).map(String::from)
}

/// The SDK's request URL for an endpoint path such as `/chat/completions`. A base the parser
/// cannot read (an empty or relative one, a bad port) is joined as text, so building the provider
/// succeeds and its first request fails, as the SDK's does; only an IPv6 host the parser refuses
/// fails here.
pub fn sdk_endpoint(base_url: &str, endpoint: &str) -> Result<String, InvalidUrl> {
    let mut url = match Url::parse(base_url) {
        Ok(url) if !base_url.chars().any(|c| c.is_ascii_control()) => url,
        Err(url::ParseError::InvalidIpv6Address) => return Err(parse(base_url).unwrap_err()),
        _ => {
            let mut raw = base_url.to_owned();
            if !raw.ends_with('/') {
                raw.push('/');
            }
            return Ok(raw + endpoint.trim_start_matches('/'));
        }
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

/// The `Host` header for `url`: the host (IPv6 in brackets) and any port other than the
/// scheme's default.
pub fn host_header(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    Some(match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    })
}
