//! Where the desktop updater may go: the release location a signed manifest names, the requests
//! the transport sends, the redirects it follows and the final location it reads from.
//!
//! Every URL check of the updater lives here, as one named predicate each, with the hostile-URL
//! table that pins what each one accepts and refuses (`tests` below).

use super::manifest::OFFICIAL_RELEASES;
use super::update_error;
use sylvia_base::pyurl::{has_bare_percent, unquote_strict, urlsplit};
use sylvia_base::{CodedError, CodedResult, Json};

/// The hosts a redirect may lead to (`_REDIRECT_HOSTS`).
pub const REDIRECT_HOSTS: [&str; 2] = ["github.com", "release-assets.githubusercontent.com"];

fn untrusted_origin() -> CodedError {
    update_error("untrusted_origin", "The update does not use an official release location.")
}

fn invalid_location() -> CodedError {
    update_error("untrusted_origin", "The update location is invalid.")
}

fn unsafe_redirect() -> CodedError {
    update_error("unsafe_redirect", "The update service returned an unsafe redirect.")
}

/// The controller's report of a failure that is not an `UpdateError`.
pub fn update_failed() -> CodedError {
    update_error("update_failed", "The update operation failed. The current application is unchanged.")
}

/// `release_url(value, version, distribution)`: an exact official GitHub release download.
pub fn release_url(value: &Json, version: &str, distribution: Option<&str>) -> CodedResult<String> {
    let Json::String(value) = value else {
        return Err(untrusted_origin());
    };
    if value.chars().count() > 2048 || value.chars().any(|c| (c as u32) <= 32) || value.contains('\\') {
        return Err(untrusted_origin());
    }
    let parsed = urlsplit(value).map_err(|_| invalid_location())?;
    let path = unquote_strict(&parsed.path).map_err(|_| invalid_location())?;
    let expected = format!("/pneuma-io/sylvia-gm/releases/download/v{version}/");
    let tail = path.strip_prefix(&expected);
    if parsed.scheme != "https"
        || parsed.netloc != "github.com"
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
        || has_bare_percent(&parsed.path)
        || tail.is_none()
        || path.contains('\\')
        || path.chars().any(|c| (c as u32) < 32)
        || tail.is_some_and(|tail| tail.contains('/') || matches!(tail, "" | "." | ".."))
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
    let parsed = urlsplit(url).map_err(|_| invalid_location())?;
    let path = unquote_strict(&parsed.path).map_err(|_| invalid_location())?;
    let prefix = "/pneuma-io/sylvia-gm/releases/download/";
    let tail = path.strip_prefix(prefix).unwrap_or(&path);
    let pieces: Vec<&str> = tail.split('/').collect();
    if parsed.scheme != "https"
        || parsed.netloc != "github.com"
        || !parsed.query.is_empty()
        || !parsed.fragment.is_empty()
        || has_bare_percent(&parsed.path)
        || !path.starts_with(prefix)
        || path.contains('\\')
        || url.contains('\\')
        || url.chars().any(|c| (c as u32) <= 32)
        || path.chars().any(|c| (c as u32) < 32)
        || pieces.len() != 2
        || pieces.iter().any(|piece| matches!(*piece, "" | "." | ".."))
    {
        return Err(update_error("untrusted_origin", "Only official Sylvia release requests are allowed."));
    }
    Ok(())
}

/// `OfficialRedirects.redirect_request`'s check of `new_url`: HTTPS to a release host only,
/// and on `github.com` an official request.
pub fn check_redirect(new_url: &str) -> CodedResult<()> {
    let parsed = urlsplit(new_url).map_err(|_| unsafe_redirect())?;
    if parsed.scheme != "https"
        || !REDIRECT_HOSTS.contains(&parsed.netloc.as_str())
        || !parsed.fragment.is_empty()
        || new_url.contains('\\')
        || new_url.chars().any(|c| (c as u32) <= 32)
    {
        return Err(unsafe_redirect());
    }
    if parsed.netloc == "github.com" {
        official_request(new_url)?;
    }
    Ok(())
}

/// `HttpsTransport.open`'s check of the final location after redirects.
pub fn check_final_location(url: &str) -> CodedResult<()> {
    let untrusted = || update_error("unsafe_redirect", "The final update location is not trusted.");
    // Python lets a `ValueError` from `urlsplit` here escape the transport; the controller then
    // reports its generic failure. Every redirect was checked already, so it cannot happen.
    let parsed = urlsplit(url).map_err(|_| update_failed())?;
    if parsed.scheme != "https"
        || !(REDIRECT_HOSTS.contains(&parsed.netloc.as_str()) || parsed.netloc == "api.github.com")
    {
        return Err(untrusted());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
