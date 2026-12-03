//! The model download of `prepare_model`: one `GET` per model file on the downloads' HTTPS client
//! (`sylvia_provider::download`), with the caller's `User-Agent` and timeout.
//!
//! - **Trust:** the bundled webpki roots, or `SSL_CERT_FILE` / `SSL_CERT_DIR` when set, as the
//!   provider connections trust.
//! - **Proxies:** the system's, read at the first download of the process (as Python's
//!   `urlopen` built its opener once).
//! - **Redirects:** `http` and `https` locations are followed, at most 10, the same location at
//!   most 4 times. The files are checked against their pinned size and SHA-256 afterwards.
//!
//! A failure to connect, a timeout or a status outside 2xx is [`FetchError::Os`], which
//! `prepare_model` reports as `download`; a response that is not HTTP is [`FetchError::Other`].

use super::{Fetch, FetchError, Response};
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use sylvia_provider::download::{self, Failure, Interrupt, Redirects, Settings};
use sylvia_provider::net::TrustSource;
use sylvia_provider::proxy::SystemProxies;

/// The most redirects one download follows, and the most times one location may repeat.
const MAX_REDIRECTIONS: usize = 10;
const MAX_REPEATS: usize = 4;

fn classify(failure: &Failure) -> FetchError {
    match failure {
        Failure::Http { .. } | Failure::Network(_) => FetchError::Os,
        Failure::Protocol(_) | Failure::Invalid(_) | Failure::Refused(_) => FetchError::Other,
    }
}

/// The process's model download.
pub struct ModelDownload {
    runtime: Arc<tokio::runtime::Runtime>,
    trust: TrustSource,
    /// The proxies, read at the first download.
    proxies: OnceLock<SystemProxies>,
    read_proxies: Box<dyn Fn() -> SystemProxies>,
}

impl Default for ModelDownload {
    fn default() -> Self {
        Self::with_settings(TrustSource::from_environment(), Box::new(SystemProxies::system))
    }
}

impl ModelDownload {
    /// A download with this trust and these proxies (tests give their own).
    pub fn with_settings(trust: TrustSource, proxies: Box<dyn Fn() -> SystemProxies>) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("sylvia-dictation-download")
            .enable_all()
            .build()
            .expect("the download runtime starts");
        Self { runtime: Arc::new(runtime), trust, proxies: OnceLock::new(), read_proxies: proxies }
    }
}

struct Download {
    runtime: Arc<tokio::runtime::Runtime>,
    response: download::Response,
}

impl Response for Download {
    fn read(&mut self, limit: usize) -> Result<Vec<u8>, FetchError> {
        self.runtime.block_on(self.response.read(limit)).map_err(|failure| classify(&failure))
    }
}

impl Fetch for ModelDownload {
    fn open(&mut self, url: &str, user_agent: &str, timeout_s: u64) -> Result<Box<dyn Response>, FetchError> {
        let proxies = self.proxies.get_or_init(|| (self.read_proxies)()).clone();
        let settings = Settings {
            timeout: Duration::from_secs(timeout_s),
            headers: vec![("User-Agent".into(), user_agent.into())],
            redirects: Redirects::Follow,
            max_redirections: MAX_REDIRECTIONS,
            max_repeats: MAX_REPEATS,
            trust: self.trust.clone(),
            proxies,
        };
        match self.runtime.block_on(download::open(&settings, url, &Interrupt::default())) {
            Ok(response) => Ok(Box::new(Download { runtime: Arc::clone(&self.runtime), response })),
            Err(failure) => Err(classify(&failure)),
        }
    }
}
