//! URL checks shared across crates. Today: the remote asset references a character profile or
//! a character card may carry.

use crate::pyurl::urlsplit;

/// Why an `http://` or `https://` asset reference is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetRefusal {
    /// The reference cannot be read as a URL; the text says why.
    Unreadable(String),
    /// It has no host, or it carries user information.
    HostOrCredentials,
}

/// A remote asset reference (one that starts `http://` or `https://`): a host, and no user
/// name or password.
pub fn http_asset_reference(uri: &str) -> Result<(), AssetRefusal> {
    let parsed = urlsplit(uri).map_err(|error| AssetRefusal::Unreadable(error.0))?;
    let present = |part: Option<&str>| part.is_some_and(|part| !part.is_empty());
    if parsed.hostname().is_none() || present(parsed.username()) || present(parsed.password()) {
        return Err(AssetRefusal::HostOrCredentials);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
