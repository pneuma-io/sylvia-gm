//! The release service the comparison sessions' owner uses instead of GitHub (`session-updates`,
//! a test-only feature; check.sh refuses a shipped graph that enables it).
//!
//! Once a build trusts a release key (#615), an update check reads the official release index.
//! A recorded session must never reach the network, so the owner check.sh builds for these
//! sessions answers from memory: with `SYLVIA_GM_SESSION_UPDATES=no-releases`, the release index
//! is empty (`[]`), so a check finds this build current; any other request, or no setting, is
//! refused as the official service being unavailable.

use super::manifest::OFFICIAL_RELEASES;
use super::transport::{Cancel, Response, Transport};
use super::update_error;
use sylvia_base::CodedResult;

/// The setting that chooses the session's release service.
pub const VARIABLE: &str = "SYLVIA_GM_SESSION_UPDATES";

/// The in-memory release service.
pub struct SessionReleases {
    no_releases: bool,
}

impl SessionReleases {
    /// The service [`VARIABLE`] chooses.
    pub fn from_environment() -> Self {
        Self { no_releases: std::env::var(VARIABLE).as_deref() == Ok("no-releases") }
    }
}

struct Body {
    headers: Vec<(String, String)>,
    data: Vec<u8>,
}

impl Response for Body {
    fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    fn read(&mut self, maximum: usize) -> std::io::Result<Vec<u8>> {
        let take = maximum.min(self.data.len());
        Ok(self.data.drain(..take).collect())
    }
}

impl Transport for SessionReleases {
    fn open<'a>(&'a self, url: &str, _cancel: &Cancel) -> CodedResult<Box<dyn Response + 'a>> {
        if self.no_releases && url == OFFICIAL_RELEASES {
            let data = b"[]".to_vec();
            return Ok(Box::new(Body {
                headers: vec![("Content-Length".into(), data.len().to_string())],
                data,
            }));
        }
        Err(update_error(
            "service_unavailable",
            "The official release service is unavailable. Try again later.",
        ))
    }
}
