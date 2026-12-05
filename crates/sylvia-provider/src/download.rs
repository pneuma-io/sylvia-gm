//! One HTTPS `GET`, with redirects followed one hop at a time, for the downloads outside the
//! model providers: the desktop updater's release metadata and assets, and the dictation model.
//!
//! - **TLS:** reqwest over rustls, trusting this machine ([`Trust::System`]). On Windows (and
//!   macOS) the operating system verifies each chain (`rustls-platform-verifier`): its own chain
//!   building and every root installed on the machine, so antivirus that scans HTTPS with its own
//!   root keeps working, as it did with Python's `ssl.create_default_context()`. On Linux the
//!   system store is read (`rustls-native-certs`, which also honours `SSL_CERT_FILE` and
//!   `SSL_CERT_DIR`), with the bundled webpki roots only when the system has none.
//! - **Proxies:** the system's, chosen per hop as Python's `urllib` chose them
//!   ([`SystemProxies`]): the environment's `https_proxy` and `no_proxy`, else (Windows) the
//!   Internet Settings proxy and its override list. Credentials in the proxy URL go as Basic
//!   proxy authentication on the `CONNECT` tunnel. reqwest's own proxy lookup is off.
//! - **Redirects:** reqwest follows none. Each `Location` goes through the caller's
//!   [`Redirects`] rule, which decides the next URL *and* checks it, before anything is sent there.
//!   The same location may repeat `max_repeats` times, and at most `max_redirections` are followed.
//!   Past either limit, or for a redirect without a location, the redirect status is the answer.

use crate::proxy::SystemProxies;
#[cfg(any(test, feature = "test-trust"))]
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use sylvia_base::CodedError;
use url::Url;

/// What a request ended with.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// A final status outside 2xx (a redirect past the limits or without a location included).
    Http {
        /// The status.
        code: u16,
        /// The response headers.
        headers: Vec<(String, String)>,
    },
    /// The connection, TLS, a timeout or the interrupt.
    Network(String),
    /// The response could not be read as HTTP.
    Protocol(String),
    /// The URL or a proxy setting cannot be used.
    Invalid(String),
    /// The caller's redirect rule refused the location.
    Refused(CodedError),
}

/// How redirects are followed.
#[derive(Clone, Copy)]
pub enum Redirects {
    /// `rule(current_url, location)` gives the next URL, already checked, or refuses.
    Checked(fn(&str, &str) -> Result<String, CodedError>),
    /// Any `http` or `https` location, resolved against the current URL.
    Follow,
}

/// The client's fixed settings.
#[derive(Clone)]
pub struct Settings {
    /// The limit on connecting, and on each read.
    pub timeout: Duration,
    /// The request headers.
    pub headers: Vec<(String, String)>,
    /// How redirects are followed.
    pub redirects: Redirects,
    /// The most redirects one request follows.
    pub max_redirections: usize,
    /// The most times one location may be redirected to.
    pub max_repeats: usize,
    /// Where trusted certificates come from.
    pub trust: Trust,
    /// The proxies.
    pub proxies: SystemProxies,
}

/// Where the downloads' trusted roots come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trust {
    /// This machine's trust ([`system_verifier`] says which kind).
    System,
    /// Only the PEM certificates in this file (a test's own certificate authority). Test builds
    /// only (the `test-trust` feature), so no shipped caller can pin downloads to a file.
    #[cfg(any(test, feature = "test-trust"))]
    Only(PathBuf),
}

/// The verifier [`Trust::System`] uses on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SystemVerifier {
    /// The operating system's own verifier (Windows, macOS).
    Platform,
    /// The system certificate store (Linux).
    SystemStore,
    /// The bundled webpki roots, because the system store has no certificate (Linux).
    Bundled,
}

fn crypto() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn tls_builder() -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>, String> {
    rustls::ClientConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|error| error.to_string())
}

/// Which verifier [`Trust::System`] uses here.
pub fn system_verifier() -> SystemVerifier {
    system_tls().map_or(SystemVerifier::Bundled, |(_, kind)| kind)
}

#[cfg(any(windows, target_os = "macos"))]
fn system_tls() -> Result<(rustls::ClientConfig, SystemVerifier), String> {
    let verifier = rustls_platform_verifier::Verifier::new(crypto()).map_err(|error| error.to_string())?;
    let config =
        tls_builder()?.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth();
    Ok((config, SystemVerifier::Platform))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_tls() -> Result<(rustls::ClientConfig, SystemVerifier), String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let kind = if roots.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        SystemVerifier::Bundled
    } else {
        SystemVerifier::SystemStore
    };
    Ok((tls_builder()?.with_root_certificates(roots).with_no_client_auth(), kind))
}

/// The rustls configuration for `trust`: TLS 1.2 and 1.3, ALPN `http/1.1`.
fn tls_config(trust: &Trust) -> Result<rustls::ClientConfig, String> {
    let mut config = match trust {
        Trust::System => system_tls()?.0,
        #[cfg(any(test, feature = "test-trust"))]
        Trust::Only(path) => {
            use rustls::pki_types::pem::PemObject;
            let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
            let mut roots = rustls::RootCertStore::empty();
            for certificate in rustls::pki_types::CertificateDer::pem_slice_iter(&bytes) {
                roots
                    .add(certificate.map_err(|error| error.to_string())?)
                    .map_err(|error| error.to_string())?;
            }
            tls_builder()?.with_root_certificates(roots).with_no_client_auth()
        }
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// Stops the request's connection when set, while it opens and while the body is read.
#[derive(Clone, Default, Debug)]
pub struct Interrupt(pub Arc<AtomicBool>);

impl Interrupt {
    fn is_set(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

async fn until_interrupted(interrupt: &Interrupt) {
    while !interrupt.is_set() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Run one network step with the timeout and the interrupt.
async fn step<T>(
    future: impl std::future::Future<Output = T>,
    timeout: Duration,
    interrupt: &Interrupt,
) -> Result<T, Failure> {
    tokio::select! {
        result = tokio::time::timeout(timeout, future) => result.map_err(|_| Failure::Network("timed out".into())),
        () = until_interrupted(interrupt) => Err(Failure::Network("interrupted".into())),
    }
}

/// An open response.
pub struct Response {
    /// The URL it was read from.
    pub url: String,
    /// The status.
    pub status: u16,
    /// The headers in the order received, values read as Latin-1.
    pub headers: Vec<(String, String)>,
    response: reqwest::Response,
    pending: Vec<u8>,
    done: bool,
    length_known: bool,
    timeout: Duration,
    interrupt: Interrupt,
}

impl Response {
    /// Up to `maximum` bytes of the body, fewer only at its end; empty once it has ended. A body
    /// that ends before its declared length just ends, so the caller's length check decides.
    pub async fn read(&mut self, maximum: usize) -> Result<Vec<u8>, Failure> {
        while self.pending.len() < maximum && !self.done {
            match step(self.response.chunk(), self.timeout, &self.interrupt).await? {
                Ok(Some(chunk)) => self.pending.extend_from_slice(&chunk),
                Ok(None) => self.done = true,
                Err(error) if self.length_known && ended_early(&error) => self.done = true,
                Err(error) if error.is_timeout() => return Err(Failure::Network(error.to_string())),
                Err(error) => return Err(Failure::Protocol(error.to_string())),
            }
        }
        let take = maximum.min(self.pending.len());
        Ok(self.pending.drain(..take).collect())
    }
}

/// Whether a body error is the connection closing before the declared length.
fn ended_early(error: &reqwest::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    while let Some(cause) = source {
        if cause.downcast_ref::<hyper::Error>().is_some_and(hyper::Error::is_incomplete_message)
            || cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof)
        {
            return true;
        }
        source = cause.source();
    }
    false
}

/// An error and its causes, for a log line.
fn describe(error: &reqwest::Error) -> String {
    let mut text = error.to_string();
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// Whether the response could not be read as HTTP (a malformed status line or header).
fn parse_error(error: &reqwest::Error) -> bool {
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    while let Some(cause) = source {
        if cause.downcast_ref::<hyper::Error>().is_some_and(hyper::Error::is_parse) {
            return true;
        }
        source = cause.source();
    }
    false
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

/// The host as a proxy's bypass rules read it: the host, and the port when one is written.
fn bypass_host(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_owned(),
    }
}

/// The client for one hop: its proxy (or none), the trust, HTTP/1.1, no redirects.
fn client(settings: &Settings, url: &Url) -> Result<reqwest::Client, Failure> {
    let route = settings.proxies.route(url.scheme(), &bypass_host(url)).map_err(Failure::Invalid)?;
    let mut builder = reqwest::Client::builder()
        .http1_only()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(settings.timeout)
        .read_timeout(settings.timeout)
        .no_proxy();
    if let Some(route) = route {
        let mut proxy =
            reqwest::Proxy::all(&route.url).map_err(|error| Failure::Invalid(error.to_string()))?;
        if let Some((user, password)) = &route.credentials {
            proxy = proxy.basic_auth(user, password);
        }
        builder = builder.proxy(proxy);
    }
    builder = builder.use_preconfigured_tls(tls_config(&settings.trust).map_err(Failure::Network)?);
    builder.build().map_err(|error| Failure::Network(error.to_string()))
}

/// `GET url`, following redirects by `settings.redirects`.
pub async fn open(settings: &Settings, url: &str, interrupt: &Interrupt) -> Result<Response, Failure> {
    let mut current = url.to_owned();
    let mut visited: Vec<(String, usize)> = Vec::new();
    loop {
        let response = exchange(settings, &current, interrupt).await?;
        if (200..300).contains(&response.status) {
            return Ok(response);
        }
        let (code, headers) = (response.status, response.headers.clone());
        let location = headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("location"))
            .map(|(_, value)| value.clone());
        let (true, Some(location)) = (matches!(code, 301 | 302 | 303 | 307 | 308), location) else {
            return Err(Failure::Http { code, headers });
        };
        let next = match settings.redirects {
            Redirects::Checked(rule) => rule(&current, &location).map_err(Failure::Refused)?,
            Redirects::Follow => {
                let base = Url::parse(&current).map_err(|error| Failure::Invalid(error.to_string()))?;
                let next = base.join(&location).map_err(|error| Failure::Invalid(error.to_string()))?;
                if !matches!(next.scheme(), "http" | "https") {
                    return Err(Failure::Http { code, headers });
                }
                next.into()
            }
        };
        let repeats = visited.iter().find(|(seen, _)| *seen == next).map_or(0, |(_, count)| *count);
        if repeats >= settings.max_repeats || visited.len() >= settings.max_redirections {
            return Err(Failure::Http { code, headers });
        }
        match visited.iter_mut().find(|(seen, _)| *seen == next) {
            Some(entry) => entry.1 += 1,
            None => visited.push((next.clone(), 1)),
        }
        current = next;
    }
}

/// One request and its response head.
async fn exchange(settings: &Settings, url: &str, interrupt: &Interrupt) -> Result<Response, Failure> {
    let parsed = Url::parse(url).map_err(|error| Failure::Invalid(error.to_string()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(Failure::Invalid(format!("unsupported scheme {}", parsed.scheme())));
    }
    let client = client(settings, &parsed)?;
    let mut request = client.get(parsed);
    for (name, value) in &settings.headers {
        request = request.header(name, value);
    }
    let response = step(request.send(), settings.timeout, interrupt).await?.map_err(|error| {
        if error.is_builder() {
            Failure::Invalid(describe(&error))
        } else if parse_error(&error) {
            Failure::Protocol(describe(&error))
        } else {
            Failure::Network(describe(&error))
        }
    })?;
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| (latin1(name.as_str().as_bytes()), latin1(value.as_bytes())))
        .collect();
    let length_known = headers.iter().any(|(name, _)| name.eq_ignore_ascii_case("content-length"));
    Ok(Response {
        url: url.to_owned(),
        status: response.status().as_u16(),
        headers,
        response,
        pending: Vec::new(),
        done: false,
        length_known,
        timeout: settings.timeout,
        interrupt: interrupt.clone(),
    })
}
