//! The desktop updater's HTTPS transport, on the downloads' client (`sylvia_provider::download`).
//!
//! Every request is first an [`official_request`]. Redirects are followed one at a time through
//! [`redirect_target`], so each location is checked in its exact form before anything is sent to
//! it, at most 5 times and the same location at most twice. The final location is checked again.
//! The trust is this machine's (`download::Trust::System`: the operating system's verifier on
//! Windows, the system store on Linux), and the proxies are the system's, read again for each
//! request. Requests send the updater's three headers with a 20-second limit on connecting and on each read; the
//! cancellation stops the request's connection while it opens and while the body is read.

use super::locations::{check_final_location, official_request, redirect_target, update_failed};
use super::manifest::OFFICIAL_RELEASES;
use super::transport::{check_cancelled, Cancel, Response, Transport};
use super::update_error;
use std::time::Duration;
use sylvia_base::{CodedError, CodedResult};
use sylvia_provider::download::Trust;
use sylvia_provider::download::{self, Failure, Interrupt, Redirects, Settings};
use sylvia_provider::proxy::ProxySettings;

/// The limit on connecting and on each read.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The most redirects one request follows, and the most times one location may repeat.
const MAX_REDIRECTIONS: usize = 5;
const MAX_REPEATS: usize = 2;

fn network_unavailable() -> CodedError {
    update_error("network_unavailable", "The update connection failed. You can retry safely.")
}

/// The updater's HTTPS transport.
pub struct HttpsTransport {
    /// Always present until the transport is dropped.
    runtime: Option<tokio::runtime::Runtime>,
    trust: Trust,
    /// The proxies, read again for each request.
    proxies: Box<dyn Fn() -> ProxySettings + Send + Sync>,
}

/// The owner lets go of its update service on its own async runtime when it closes, and an
/// ordinary drop of a runtime there panics (it would wait for the runtime's threads). This one
/// is shut down without waiting, which is allowed anywhere; no request is running by then,
/// since a response borrows the transport.
impl Drop for HttpsTransport {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_background();
        }
    }
}

impl HttpsTransport {
    fn runtime(&self) -> &tokio::runtime::Runtime {
        self.runtime.as_ref().expect("the runtime lives until the transport is dropped")
    }

    /// The transport with this machine's trust and proxies.
    pub fn new() -> Self {
        Self::with_settings(Trust::System, Box::new(ProxySettings::system))
    }

    /// The transport with the given trust and proxies (tests give their own).
    pub fn with_settings(trust: Trust, proxies: Box<dyn Fn() -> ProxySettings + Send + Sync>) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("sylvia-update-https")
            .enable_all()
            .build()
            .expect("the update transport's runtime starts");
        Self { runtime: Some(runtime), trust, proxies }
    }
}

impl Default for HttpsTransport {
    fn default() -> Self {
        Self::new()
    }
}

struct HttpsResponse<'a> {
    runtime: &'a tokio::runtime::Runtime,
    response: download::Response,
    headers: Vec<(String, String)>,
}

impl Response for HttpsResponse<'_> {
    fn headers(&self) -> &[(String, String)] {
        &self.headers
    }

    fn read(&mut self, maximum: usize) -> std::io::Result<Vec<u8>> {
        // Every read failure becomes `network_unavailable` in the transport's `read`.
        self.runtime
            .block_on(self.response.read(maximum))
            .map_err(|failure| std::io::Error::other(format!("{failure:?}")))
    }
}

/// A final status outside 2xx: 429, or 403 with `X-RateLimit-Remaining: 0`, is rate limited.
fn http_error(code: u16, headers: &[(String, String)]) -> CodedError {
    let remaining =
        headers.iter().find(|(name, _)| name.eq_ignore_ascii_case("X-RateLimit-Remaining")).map(|(_, v)| v);
    if code == 429 || (code == 403 && remaining.is_some_and(|value| value == "0")) {
        return update_error("rate_limited", "The release service is rate limited. Try again later.");
    }
    update_error("service_unavailable", "The official release service is unavailable. Try again later.")
}

/// The updater's request headers. The release index is GitHub's REST API, which answers
/// `415 Unsupported Media Type` to `Accept: application/octet-stream`, so it asks for GitHub's
/// JSON media type; an asset download asks for the file's bytes.
pub fn request_headers(url: &str) -> Vec<(String, String)> {
    let accept =
        if url == OFFICIAL_RELEASES { "application/vnd.github+json" } else { "application/octet-stream" };
    vec![
        ("User-Agent".into(), "Sylvia-GM-updater/1".into()),
        ("Accept-Encoding".into(), "identity".into()),
        ("Accept".into(), accept.into()),
    ]
}

impl Transport for HttpsTransport {
    fn open<'a>(&'a self, url: &str, cancel: &Cancel) -> CodedResult<Box<dyn Response + 'a>> {
        official_request(url)?;
        check_cancelled(cancel)?;
        let settings = Settings {
            timeout: TIMEOUT,
            headers: request_headers(url),
            redirects: Redirects::Checked(redirect_target),
            max_redirections: MAX_REDIRECTIONS,
            max_repeats: MAX_REPEATS,
            trust: self.trust.clone(),
            proxies: (self.proxies)(),
        };
        let interrupt = Interrupt(cancel.flag());
        match self.runtime().block_on(download::open(&settings, url, &interrupt)) {
            Ok(response) => {
                check_final_location(&response.url)?;
                let headers = response.headers.clone();
                Ok(Box::new(HttpsResponse { runtime: self.runtime(), response, headers }))
            }
            Err(Failure::Http { code, headers }) => {
                check_cancelled(cancel)?;
                Err(http_error(code, &headers))
            }
            Err(Failure::Network(_)) => {
                check_cancelled(cancel)?;
                Err(network_unavailable())
            }
            // A location the redirect rule refused.
            Err(Failure::Refused(error)) => Err(error),
            // A response that is not HTTP, or a setting that cannot be used.
            Err(Failure::Protocol(_) | Failure::Invalid(_)) => Err(update_failed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_release_index_asks_for_json_and_assets_for_their_bytes() {
        let accept = |url: &str| {
            request_headers(url).into_iter().find(|(name, _)| name == "Accept").map(|(_, value)| value)
        };
        assert_eq!(accept(OFFICIAL_RELEASES).as_deref(), Some("application/vnd.github+json"));
        let asset = "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/sylvia-gm-0.4.2-windows-x86_64-setup.exe";
        assert_eq!(accept(asset).as_deref(), Some("application/octet-stream"));
        for url in [OFFICIAL_RELEASES, asset] {
            let names: Vec<String> = request_headers(url).into_iter().map(|(name, _)| name).collect();
            assert_eq!(names, ["User-Agent", "Accept-Encoding", "Accept"]);
        }
    }

    #[test]
    fn rate_limits_are_recognised() {
        assert_eq!(http_error(429, &[]).code, "rate_limited");
        assert_eq!(http_error(403, &[("x-ratelimit-remaining".into(), "0".into())]).code, "rate_limited");
        assert_eq!(
            http_error(403, &[("X-RateLimit-Remaining".into(), "1".into())]).code,
            "service_unavailable"
        );
        assert_eq!(http_error(500, &[]).code, "service_unavailable");
    }
}
