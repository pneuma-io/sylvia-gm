//! Where the desktop updater may go: the release location a signed manifest names, the requests
//! the transport sends, the redirects it follows and the final location it reads from.
//!
//! Every URL check of the updater lives here, as one named predicate each, with the hostile-URL
//! table that pins what each one accepts and refuses (`tests` below). Each check reads the URL
//! with the `url` crate, and only in its exact form ([`sylvia_base::weburl::exact`]): no ASCII
//! control character, space, DEL or backslash, and a URL that serialises back to exactly the
//! text checked. So the parser's normalisation (case, default port, dot segments and `%2e`, IDNA,
//! IPv4 shorthand, extra slashes, tabs and newlines) can never turn a location the rules refuse
//! into one they accept, and the URL requested is byte for byte the URL checked.

use super::manifest::OFFICIAL_RELEASES;
use super::update_error;
use sylvia_base::weburl::{exact, has_bare_percent, has_unsafe_characters, percent_decode_strict, Url};
use sylvia_base::{CodedError, CodedResult, Json};

/// The hosts a redirect may lead to.
pub const REDIRECT_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];

/// The longest release location a manifest may name, in characters.
const MAX_RELEASE_URL: usize = 2048;

/// Where every release asset is downloaded from.
const DOWNLOADS: &str = "/pneuma-io/sylvia-gm/releases/download/";

fn untrusted_origin() -> CodedError {
    update_error("untrusted_origin", "The update does not use an official release location.")
}

fn invalid_location() -> CodedError {
    update_error("untrusted_origin", "The update location is invalid.")
}

fn unofficial_request() -> CodedError {
    update_error("untrusted_origin", "Only official Sylvia release requests are allowed.")
}

fn unsafe_redirect() -> CodedError {
    update_error("unsafe_redirect", "The update service returned an unsafe redirect.")
}

/// The controller's report of a failure that is not an `UpdateError`.
pub fn update_failed() -> CodedError {
    update_error("update_failed", "The update operation failed. The current application is unchanged.")
}

/// `raw` in its exact form ([`exact`]). `Err(unreadable())` when the parser refuses it, and
/// `Err(refused())` when it holds an unsafe character or the parser would change it.
fn exact_url(raw: &str, unreadable: fn() -> CodedError, refused: fn() -> CodedError) -> CodedResult<Url> {
    if has_unsafe_characters(raw) || !raw.contains("://") {
        return Err(refused());
    }
    if Url::parse(raw).is_err() {
        return Err(unreadable());
    }
    exact(raw).ok_or_else(refused)
}

/// `https` on `host` itself: no user information, no port.
fn https_on(url: &Url, hosts: &[&str]) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.host_str().is_some_and(|host| hosts.contains(&host))
}

/// The path of an official download, its escapes decoded strictly: `Err(invalid_location())`
/// when they are not UTF-8, `None` when the path is not safe to read (a bare `%`, a backslash or a
/// control character once decoded).
fn download_path(url: &Url) -> CodedResult<Option<String>> {
    let raw = url.path();
    let path = percent_decode_strict(raw).map_err(|_| invalid_location())?;
    let safe = !has_bare_percent(raw) && !path.contains('\\') && !path.chars().any(|c| (c as u32) < 32);
    Ok(safe.then_some(path))
}

/// `release_url(value, version, distribution)`: one exact official GitHub release download of
/// this version, for this distribution.
pub fn release_url(value: &Json, version: &str, distribution: Option<&str>) -> CodedResult<String> {
    let Json::String(value) = value else {
        return Err(untrusted_origin());
    };
    if value.chars().count() > MAX_RELEASE_URL {
        return Err(untrusted_origin());
    }
    let url = exact_url(value, invalid_location, untrusted_origin)?;
    let Some(path) = download_path(&url)? else { return Err(untrusted_origin()) };
    let expected = format!("{DOWNLOADS}v{version}/");
    let tail = path.strip_prefix(&expected);
    if !https_on(&url, &["github.com"])
        || url.query().is_some()
        || url.fragment().is_some()
        || tail.is_none_or(|tail| tail.contains('/') || matches!(tail, "" | "." | ".."))
    {
        return Err(untrusted_origin());
    }
    let suffix = match distribution {
        Some("installed") => Some("-setup.exe"),
        Some("portable") => Some("-portable.zip"),
        _ => None,
    };
    if let Some(suffix) = suffix {
        if !path.to_lowercase().ends_with(suffix) {
            return Err(update_error(
                "wrong_distribution",
                "The update artifact does not match this distribution.",
            ));
        }
    }
    Ok(value.clone())
}

/// `official_request(url)`: the fixed release index, or one asset download of one release.
pub fn official_request(url: &str) -> CodedResult<()> {
    if url == OFFICIAL_RELEASES {
        return Ok(());
    }
    let parsed = exact_url(url, invalid_location, unofficial_request)?;
    let Some(path) = download_path(&parsed)? else { return Err(unofficial_request()) };
    let pieces: Option<Vec<&str>> = path.strip_prefix(DOWNLOADS).map(|tail| tail.split('/').collect());
    if !https_on(&parsed, &["github.com"])
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || pieces.is_none_or(|pieces| {
            pieces.len() != 2 || pieces.iter().any(|piece| matches!(*piece, "" | "." | ".."))
        })
    {
        return Err(unofficial_request());
    }
    Ok(())
}

/// A redirect's new location: `https` to an allow-listed release host, with no fragment, and on
/// `github.com` an official request.
pub fn check_redirect(new_url: &str) -> CodedResult<()> {
    let url = exact_url(new_url, unsafe_redirect, unsafe_redirect)?;
    if !https_on(&url, &REDIRECT_HOSTS) || url.fragment().is_some() {
        return Err(unsafe_redirect());
    }
    if url.host_str() == Some("github.com") {
        official_request(new_url)?;
    }
    Ok(())
}

/// Where a redirect from `current` (an exact URL the transport requested) leads, from the
/// `Location` header as received: an absolute URL as it is, or a path on `current`'s origin
/// (`/...`, not `//...`). Anything else, or an unsafe character, is refused. The result is then
/// checked with [`check_redirect`], so it is requested exactly as checked.
pub fn redirect_target(current: &str, location: &str) -> CodedResult<String> {
    if has_unsafe_characters(location) || location.is_empty() {
        return Err(unsafe_redirect());
    }
    let target = if location.starts_with('/') && !location.starts_with("//") {
        let current = Url::parse(current).map_err(|_| unsafe_redirect())?;
        format!("{}{location}", current.origin().ascii_serialization())
    } else if sylvia_base::weburl::written_authority(location).is_some() {
        location.to_owned()
    } else {
        return Err(unsafe_redirect());
    };
    check_redirect(&target)?;
    Ok(target)
}

/// The final location a response was read from: `https` on a release host or the API host.
pub fn check_final_location(url: &str) -> CodedResult<()> {
    let untrusted = || update_error("unsafe_redirect", "The final update location is not trusted.");
    if Url::parse(url).is_err() {
        // Every location was checked before it was requested, so this cannot happen.
        return Err(update_failed());
    }
    let Some(parsed) = exact(url) else { return Err(untrusted()) };
    if !https_on(&parsed, &["github.com", "release-assets.githubusercontent.com", "api.github.com"]) {
        return Err(untrusted());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
