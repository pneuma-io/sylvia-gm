//! URLs for Sylvia's security checks, read with the `url` crate (the WHATWG URL Standard, as
//! browsers and reqwest read them).
//!
//! The WHATWG parser normalises what it reads. It lowercases the scheme and host, drops a default
//! port, resolves dot segments (also when written `%2e`), applies IDNA, rewrites IPv4 shorthand
//! (`127.1`, `0x7f.0.0.1`), skips extra slashes after `https:`, treats `\` as `/`, and removes tabs
//! and newlines. A check that looked only at the parsed URL could therefore accept a string whose
//! written form it would refuse. Every check here is anchored to the text as written:
//!
//! - [`has_unsafe_characters`] refuses, before any parsing, the characters no checked URL may
//!   hold: ASCII controls (tab, CR and LF among them), space, DEL and backslash;
//! - [`exact`] is the strictest form: the URL must serialise back to exactly the input, so nothing
//!   was normalised away;
//! - [`written_authority`] gives the user information, host and port as written, and
//!   [`exact_host`] gives the host only when the parser kept it as written (apart from ASCII case);
//! - [`percent_decode_strict`] and [`has_bare_percent`] read a path's escapes strictly.

pub use url::Url;

/// A URL that cannot be read; the text says why.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct UrlError(pub String);

/// Whether `raw` holds a character no checked URL may: an ASCII control character (tab, CR and
/// LF among them), space, DEL or a backslash.
pub fn has_unsafe_characters(raw: &str) -> bool {
    raw.chars().any(|c| c <= ' ' || c == '\u{7f}' || c == '\\')
}

/// The text of [`UrlError`] for an IPv6 host whose brackets or address the parser refuses (the
/// text Sylvia has always shown for it).
pub const INVALID_IPV6: &str = "Invalid IPv6 URL";

/// `raw` read as an absolute URL.
pub fn parse(raw: &str) -> Result<Url, UrlError> {
    Url::parse(raw).map_err(|error| match error {
        url::ParseError::InvalidIpv6Address => UrlError(INVALID_IPV6.into()),
        other => UrlError(other.to_string()),
    })
}

/// `raw` read as an absolute URL that is already in the parser's canonical form: no unsafe
/// characters, and the URL serialises back to exactly `raw`. `None` otherwise.
pub fn exact(raw: &str) -> Option<Url> {
    if has_unsafe_characters(raw) {
        return None;
    }
    let url = Url::parse(raw).ok()?;
    (url.as_str() == raw).then_some(url)
}

/// The authority of a URL as written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenAuthority<'a> {
    /// The text before the last `@`, if there is one.
    pub userinfo: Option<&'a str>,
    /// The host, with its brackets for an IPv6 address.
    pub host: &'a str,
    /// The text after the host's `:`, if there is one.
    pub port: Option<&'a str>,
}

/// The authority of `raw` as written: `scheme://` (a scheme of ASCII letters, digits, `+`, `-`
/// and `.`, starting with a letter), then everything up to the first `/`, `?`, `#` or `\`.
/// `None` when `raw` does not start that way, or an IPv6 host's brackets do not close.
pub fn written_authority(raw: &str) -> Option<WrittenAuthority<'_>> {
    let (scheme, rest) = raw.split_once("://")?;
    let mut characters = scheme.chars();
    let scheme_ok = characters.next().is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
    if !scheme_ok {
        return None;
    }
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(at) => (Some(&authority[..at]), &authority[at + 1..]),
        None => (None, authority),
    };
    let (host, port) = if hostport.starts_with('[') {
        let close = hostport.find(']')?;
        let after = &hostport[close + 1..];
        let port = match after.strip_prefix(':') {
            Some(port) => Some(port),
            None if after.is_empty() => None,
            None => return None,
        };
        (&hostport[..=close], port)
    } else {
        match hostport.rfind(':') {
            Some(colon) => (&hostport[..colon], Some(&hostport[colon + 1..])),
            None => (hostport, None),
        }
    };
    Some(WrittenAuthority { userinfo, host, port })
}

/// The host `url` names (lowercase, IPv6 in brackets), but only when it is the host as written
/// in `raw` apart from ASCII case: never one the parser percent-decoded, IDNA-mapped, rewrote
/// from IPv4 shorthand, took from after extra slashes, or cleaned of tabs and newlines.
pub fn exact_host(raw: &str, url: &Url) -> Option<String> {
    let written = written_authority(raw)?;
    let parsed = url.host_str()?;
    (!parsed.is_empty() && written.host.is_ascii() && written.host.to_ascii_lowercase() == parsed)
        .then(|| parsed.to_owned())
}

/// Whether `text` has a `%` not followed by two hexadecimal digits.
pub fn has_bare_percent(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.iter().enumerate().any(|(index, byte)| {
        *byte == b'%'
            && !(bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
                && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit))
    })
}

/// `text` with its `%XX` escapes decoded, read as strict UTF-8. A `%` that does not start an
/// escape is kept. `Err` when the decoded bytes are not UTF-8.
pub fn percent_decode_strict(text: &str) -> Result<String, UrlError> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escape = bytes[index] == b'%'
            && bytes.get(index + 1).is_some_and(u8::is_ascii_hexdigit)
            && bytes.get(index + 2).is_some_and(u8::is_ascii_hexdigit);
        if escape {
            let hex = std::str::from_utf8(&bytes[index + 1..index + 3]).expect("two ASCII digits");
            decoded.push(u8::from_str_radix(hex, 16).expect("two hexadecimal digits"));
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).map_err(|_| UrlError("the escapes are not UTF-8".into()))
}

/// Why an `http://` or `https://` asset reference is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetRefusal {
    /// The reference cannot be read as a URL; the text says why.
    Unreadable(String),
    /// It has no host, or it carries user information.
    HostOrCredentials,
}

/// A remote asset reference (one that starts `http://` or `https://`): no unsafe character, a
/// host as written, and no user name or password. The reference is kept as inert text (saved
/// profiles and cards hold it); this only refuses ones that name no host or carry credentials,
/// or that a reader could take apart differently (a backslash ends the host for a browser, but not
/// as written). A reference the parser refuses for its port or an `[v…]` host is still accepted
/// when its written authority is all ASCII and its brackets hold an IPv6 or IPvFuture address, as
/// saved profiles hold such references.
pub fn http_asset_reference(uri: &str) -> Result<(), AssetRefusal> {
    if has_unsafe_characters(uri) {
        return Err(AssetRefusal::Unreadable(
            "the reference holds a space, a backslash or a control character".into(),
        ));
    }
    let parsed = parse(uri);
    let Some(written) = written_authority(uri) else {
        return Err(match parsed {
            Err(error) => AssetRefusal::Unreadable(error.0),
            Ok(_) => AssetRefusal::HostOrCredentials,
        });
    };
    let credentials = written.userinfo.is_some_and(|userinfo| !matches!(userinfo, "" | ":"));
    if written.host.is_empty() || credentials {
        return Err(AssetRefusal::HostOrCredentials);
    }
    match parsed {
        Ok(url) => {
            let parsed_credentials =
                !url.username().is_empty() || url.password().is_some_and(|password| !password.is_empty());
            if url.host_str().is_none_or(str::is_empty) || parsed_credentials {
                return Err(AssetRefusal::HostOrCredentials);
            }
            Ok(())
        }
        Err(error) => {
            if written_host_reads(uri) {
                Ok(())
            } else {
                Err(AssetRefusal::Unreadable(error.0))
            }
        }
    }
}

/// What is wrong with the authority of `raw` as written, in the two ways the old reader
/// (CPython's `urlsplit`) refused before anything else looked at it:
/// - a non-ASCII character anywhere in it, refused whole here. The old reader refused one whose
///   NFKC form held `/ ? # @ :` (`_checknetloc`: `／`, `＠`, `﹫`, `℀` and the like).
/// - a bracket outside a leading bracketed host (`_check_bracketed_netloc`).
///
/// `None` when neither applies, or `raw` has no `scheme://`.
pub fn written_authority_problem(raw: &str) -> Option<AuthorityProblem> {
    let (_, rest) = raw.split_once("://")?;
    let authority = &rest[..rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len())];
    if !authority.is_ascii() {
        return Some(AuthorityProblem::NotAscii);
    }
    let (userinfo, hostport) = authority.rsplit_once('@').unwrap_or(("", authority));
    let brackets_ok = !userinfo.contains(['[', ']'])
        && match hostport.strip_prefix('[') {
            Some(inner) => inner.split_once(']').is_some_and(|(address, after)| {
                !address.contains('[')
                    && !after.contains(['[', ']'])
                    && (after.is_empty() || after.starts_with(':'))
            }),
            None => !hostport.contains(['[', ']']),
        };
    (!brackets_ok).then_some(AuthorityProblem::Bracket)
}

/// What [`written_authority_problem`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthorityProblem {
    /// A character that is not ASCII.
    NotAscii,
    /// A bracket outside a leading bracketed host ([`INVALID_IPV6`], as the old reader said).
    Bracket,
}

impl AuthorityProblem {
    /// The text Sylvia shows for it.
    pub fn message(self) -> &'static str {
        match self {
            Self::NotAscii => "the authority holds a character that is not ASCII",
            Self::Bracket => INVALID_IPV6,
        }
    }
}

/// Whether the host of `uri`, as written, is one a reader takes the same way: an all-ASCII
/// authority with brackets only around a whole IPv6 or IPvFuture address (then only a `:port`
/// after it), or else ASCII letters, digits and `-._~!$&'()*+,;=%` up to the first `:`.
fn written_host_reads(uri: &str) -> bool {
    if written_authority_problem(uri).is_some() {
        return false;
    }
    let Some((_, rest)) = uri.split_once("://") else { return false };
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    let hostport = authority.rsplit_once('@').map_or(authority, |(_, hostport)| hostport);
    match hostport.strip_prefix('[') {
        Some(inner) => match inner.split_once(']') {
            Some((address, after)) => {
                (address.parse::<std::net::Ipv6Addr>().is_ok() || ip_future(address))
                    && (after.is_empty() || after.starts_with(':'))
                    && !after.contains(['[', ']'])
            }
            None => false,
        },
        None => {
            let host = hostport.split_once(':').map_or(hostport, |(host, _)| host);
            !hostport.contains(['[', ']'])
                && !host.is_empty()
                && host
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=%".contains(&byte))
        }
    }
}

/// An IPvFuture address: `v`, hexadecimal digits, `.`, then at least one more character.
fn ip_future(host: &str) -> bool {
    let Some(rest) = host.strip_prefix('v') else { return false };
    let digits = rest.bytes().take_while(u8::is_ascii_hexdigit).count();
    digits > 0 && rest[digits..].strip_prefix('.').is_some_and(|after| !after.is_empty())
}

#[cfg(test)]
mod tests;
