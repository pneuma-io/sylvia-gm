//! The network [`HttpTransport`] over reqwest: HTTP/1.1, the system's proxies ([`crate::proxy`]),
//! `SSL_CERT_FILE`/`SSL_CERT_DIR` or this machine's trust ([`crate::tls`]), the provider's connect
//! and read timeouts, a 5 s keep-alive, up to 20 redirects (none for discovery clients) and a
//! cookie jar per client. A request body is sent in one piece and the pool has no wait limit.

use crate::http::{BodyStream, HttpRequest, HttpResponse, HttpTransport, TransportError};
use crate::provider::BoxFuture;
use crate::proxy::{Proxies, ProxyError, ProxySettings};
use crate::types::TimeoutConfig;
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

/// Where trusted certificates come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustSource {
    /// This machine's trust: the operating system's verifier on Windows and macOS, the system
    /// store on Linux.
    System,
    /// `SSL_CERT_FILE`: a PEM bundle, read when the client is built.
    File(PathBuf),
    /// `SSL_CERT_DIR`: every certificate in the folder.
    Folder(PathBuf),
}

impl TrustSource {
    /// `SSL_CERT_FILE` if set and non-empty, else `SSL_CERT_DIR`, else this machine's trust.
    pub fn from_environment() -> Self {
        let get = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
        if let Some(file) = get("SSL_CERT_FILE") {
            Self::File(file.into())
        } else if let Some(folder) = get("SSL_CERT_DIR") {
            Self::Folder(folder.into())
        } else {
            Self::System
        }
    }
}

/// Why a client could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    #[error(transparent)]
    Proxy(#[from] ProxyError),
    /// The certificate file is unreadable or holds no certificate, or reqwest refused the setup.
    #[error("{0}")]
    Setup(String),
}

/// What the client is built from.
#[derive(Debug, Clone)]
pub struct ClientSettings {
    pub timeouts: TimeoutConfig,
    pub proxies: ProxySettings,
    pub trust: TrustSource,
    /// Follow up to 20 redirects; discovery clients follow none.
    pub follow_redirects: bool,
}

impl ClientSettings {
    /// The process's proxies and trust.
    pub fn from_system(timeouts: TimeoutConfig) -> Self {
        Self {
            timeouts,
            proxies: ProxySettings::system(),
            trust: TrustSource::from_environment(),
            follow_redirects: true,
        }
    }

    /// One timeout for every phase, no redirects.
    pub fn plain(seconds: f64) -> Self {
        let timeouts = TimeoutConfig { connect: seconds, read: seconds, write: seconds, pool: seconds };
        Self { follow_redirects: false, ..Self::from_system(timeouts) }
    }
}

/// The roots `trust` names. A file must hold a certificate; a folder's readable certificates are
/// all trusted, and a missing or empty folder fails only at the handshake.
pub(crate) fn trust_roots(trust: &TrustSource) -> Result<crate::tls::Roots, ClientError> {
    match trust {
        TrustSource::System => Ok(crate::tls::Roots::System),
        TrustSource::File(path) => {
            let bytes = std::fs::read(path).map_err(|error| ClientError::Setup(error.to_string()))?;
            let found = crate::tls::pem_certificates(&bytes);
            if found.is_empty() {
                return Err(ClientError::Setup("[X509] no certificate or crl found".into()));
            }
            Ok(crate::tls::Roots::Only(found))
        }
        TrustSource::Folder(path) => {
            let mut found = Vec::new();
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    if let Ok(bytes) = std::fs::read(entry.path()) {
                        found.extend(crate::tls::pem_certificates(&bytes));
                    }
                }
            }
            Ok(crate::tls::Roots::Only(found))
        }
    }
}

fn build_client(settings: &ClientSettings) -> Result<reqwest::Client, ClientError> {
    let proxies = Proxies::new(&settings.proxies)?;
    let seconds = |value: f64| Duration::from_secs_f64(value.max(0.0));
    let tls = crate::tls::client_config(trust_roots(&settings.trust)?).map_err(ClientError::Setup)?;
    reqwest::Client::builder()
        .http1_only()
        .no_proxy()
        .proxy(proxies.reqwest())
        .connect_timeout(seconds(settings.timeouts.connect))
        .read_timeout(seconds(settings.timeouts.read))
        .pool_idle_timeout(Duration::from_secs(5))
        .pool_max_idle_per_host(100)
        .redirect(if settings.follow_redirects {
            reqwest::redirect::Policy::limited(20)
        } else {
            reqwest::redirect::Policy::none()
        })
        .cookie_store(true)
        .use_preconfigured_tls(tls)
        .build()
        .map_err(|error| ClientError::Setup(error.to_string()))
}

/// Response headers as text: all as UTF-8 when every name and value is UTF-8, else all as
/// Latin-1.
pub fn decode_headers(raw: &[(Vec<u8>, Vec<u8>)]) -> Vec<(String, String)> {
    let all = |check: fn(&[u8]) -> bool| raw.iter().all(|(name, value)| check(name) && check(value));
    let latin1 = |bytes: &[u8]| bytes.iter().map(|byte| char::from(*byte)).collect::<String>();
    if all(|bytes| bytes.is_ascii()) || all(|bytes| std::str::from_utf8(bytes).is_ok()) {
        raw.iter()
            .map(|(name, value)| {
                (String::from_utf8_lossy(name).into_owned(), String::from_utf8_lossy(value).into_owned())
            })
            .collect()
    } else {
        raw.iter().map(|(name, value)| (latin1(name), latin1(value))).collect()
    }
}

fn transport_error(error: &reqwest::Error) -> TransportError {
    if error.is_timeout() {
        TransportError::Timeout(error.to_string())
    } else if error.is_connect() && unreachable(error) {
        TransportError::Unreachable(error.to_string())
    } else {
        TransportError::Connection(error.to_string())
    }
}

/// Whether a connect failure found no route: the name did not resolve (hyper-util's "dns error"
/// text), or the network or host is unreachable or down. OpenCode retries the same failures for
/// an hour (`model-retry.ts`); a refused connection is not one of them.
fn unreachable(error: &reqwest::Error) -> bool {
    use std::io::ErrorKind;
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(cause) = source {
        if cause.to_string() == "dns error" {
            return true;
        }
        if let Some(io) = cause.downcast_ref::<std::io::Error>() {
            if matches!(
                io.kind(),
                ErrorKind::NetworkUnreachable | ErrorKind::HostUnreachable | ErrorKind::NetworkDown
            ) {
                return true;
            }
        }
        source = cause.source();
    }
    false
}

struct NetworkBody {
    response: reqwest::Response,
}

impl BodyStream for NetworkBody {
    fn next_piece(&mut self) -> BoxFuture<'_, Option<Result<Vec<u8>, TransportError>>> {
        Box::pin(async move {
            match self.response.chunk().await {
                Ok(Some(bytes)) => Some(Ok(bytes.to_vec())),
                Ok(None) => None,
                Err(error) => Some(Err(transport_error(&error))),
            }
        })
    }
}

/// The request's headers in the order they go out: `Host` (unless given), `Content-Length: 0` for
/// a body-less `POST`, `PUT` or `PATCH`, `Accept: */*` (unless given), the request's own, then
/// the body's `Content-Length` (unless given). The recorded sessions pin this order.
pub fn wire_headers(request: &HttpRequest) -> Vec<(String, String)> {
    let names = |wanted: &str| request.headers.iter().any(|(name, _)| name.eq_ignore_ascii_case(wanted));
    let mut headers = Vec::with_capacity(request.headers.len() + 3);
    if !names("host") {
        if let Some(host) =
            crate::request_url::parse(&request.url).ok().as_ref().and_then(crate::request_url::host_header)
        {
            headers.push(("Host".to_owned(), host));
        }
    }
    let bodyless_write =
        request.body.is_empty() && matches!(request.method.as_str(), "POST" | "PUT" | "PATCH");
    if bodyless_write && !names("content-length") {
        headers.push(("Content-Length".to_owned(), "0".to_owned()));
    }
    if !names("accept") {
        headers.push(("Accept".to_owned(), "*/*".to_owned()));
    }
    headers.extend(request.headers.iter().cloned());
    if !request.body.is_empty() && !names("content-length") {
        headers.push(("Content-Length".to_owned(), request.body.len().to_string()));
    }
    headers
}

/// A JSON body's `Content-Length`, then `Content-Type: application/json`, each unless the request
/// already names it.
pub fn json_content_headers(headers: &mut Vec<(String, String)>, length: usize) {
    for (name, value) in
        [("Content-Length", length.to_string()), ("Content-Type", "application/json".to_owned())]
    {
        if !headers.iter().any(|(given, _)| given.eq_ignore_ascii_case(name)) {
            headers.push((name.to_owned(), value));
        }
    }
}

/// The network transport. Cheap to share; one connection pool and cookie jar per instance.
pub struct NetworkTransport {
    settings: ClientSettings,
    client: Mutex<reqwest::Client>,
}

impl NetworkTransport {
    pub fn new(settings: ClientSettings) -> Result<Self, ClientError> {
        let client = build_client(&settings)?;
        Ok(Self { settings, client: Mutex::new(client) })
    }

    fn client(&self) -> reqwest::Client {
        self.client.lock().expect("client lock").clone()
    }
}

impl HttpTransport for NetworkTransport {
    fn send(&self, request: HttpRequest) -> BoxFuture<'_, Result<HttpResponse, TransportError>> {
        let client = self.client();
        Box::pin(async move {
            let method = reqwest::Method::from_bytes(request.method.as_bytes())
                .map_err(|error| TransportError::Connection(error.to_string()))?;
            let mut headers = reqwest::header::HeaderMap::new();
            for (name, value) in wire_headers(&request) {
                let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
                    .map_err(|error| TransportError::Connection(error.to_string()))?;
                let value = reqwest::header::HeaderValue::from_bytes(value.as_bytes())
                    .map_err(|error| TransportError::Connection(error.to_string()))?;
                headers.append(name, value);
            }
            let response = client
                .request(method, &request.url)
                .headers(headers)
                .body(request.body)
                .send()
                .await
                .map_err(|error| transport_error(&error))?;
            let raw: Vec<(Vec<u8>, Vec<u8>)> = response
                .headers()
                .iter()
                .map(|(name, value)| (name.as_str().as_bytes().to_vec(), value.as_bytes().to_vec()))
                .collect();
            Ok(HttpResponse {
                status: response.status().as_u16(),
                headers: decode_headers(&raw),
                body: Box::new(NetworkBody { response }),
            })
        })
    }

    fn recycle(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            // A new pool and cookie jar, with the proxies and trust read again; the old client
            // stays if the new one can't be built.
            let fresh = ClientSettings {
                proxies: ProxySettings::system(),
                trust: TrustSource::from_environment(),
                ..self.settings.clone()
            };
            if let Ok(client) = build_client(&fresh) {
                *self.client.lock().expect("client lock") = client;
            }
        })
    }
}

/// A request failure from [`httpx_get`]: its class (`ConnectError`, `ReadTimeout`, ...; the
/// Builder's web search names it to the model) and the client's own text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpxError {
    pub class: &'static str,
    pub message: String,
}

/// Why [`httpx_get`] failed: the request, or building the client (a proxy setting or certificate
/// file it cannot use).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpxFailure {
    Http(HttpxError),
    Client(String),
}

/// A response [`httpx_get`] read whole.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpxResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpxResponse {
    /// The body decoded by the `Content-Type` charset, else UTF-8, with replacement.
    pub fn text(&self) -> String {
        let content_type = self
            .headers
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
            .map(|(_, value)| value.as_str());
        crate::httpx_text::TextDecoder::for_content_type(content_type).decode(&self.body, true)
    }

    /// `HTTPStatusError` for any final status outside 2xx.
    pub fn raise_for_status(&self) -> Result<(), HttpxError> {
        if (200..300).contains(&self.status) {
            return Ok(());
        }
        Err(HttpxError { class: "HTTPStatusError", message: format!("status {}", self.status) })
    }
}

/// A query value percent-encoded, with spaces as `+`.
fn quote_plus(text: &str) -> String {
    text.split(' ').map(crate::httpx_text::quote).collect::<Vec<_>>().join("+")
}

/// The class of a request or body failure.
fn httpx_class(error: &reqwest::Error) -> &'static str {
    let mut texts = Vec::new();
    let mut incomplete = false;
    let mut source: Option<&(dyn std::error::Error + 'static)> = std::error::Error::source(error);
    while let Some(cause) = source {
        // The peer closed before the response, or before its declared body length.
        if cause.downcast_ref::<hyper::Error>().is_some_and(hyper::Error::is_incomplete_message)
            || cause
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::UnexpectedEof)
        {
            incomplete = true;
        }
        texts.push(cause.to_string());
        source = cause.source();
    }
    if error.is_redirect() {
        "TooManyRedirects"
    } else if texts.iter().any(|text| text.contains("unsuccessful tunnel")) {
        // The proxy refused the tunnel (hyper-util's tunnel error text).
        "ProxyError"
    } else if error.is_timeout() {
        if error.is_connect() {
            "ConnectTimeout"
        } else {
            "ReadTimeout"
        }
    } else if error.is_connect() {
        "ConnectError"
    } else if incomplete {
        "RemoteProtocolError"
    } else {
        "ReadError"
    }
}

/// `GET url?query` on a new client from `settings`, the body read whole. A status outside 2xx is
/// not an error here (see [`HttpxResponse::raise_for_status`]).
pub async fn httpx_get(
    settings: &ClientSettings,
    url: &str,
    query: &[(&str, &str)],
    headers: &[(String, String)],
) -> Result<HttpxResponse, HttpxFailure> {
    let client = build_client(settings).map_err(|error| HttpxFailure::Client(error.to_string()))?;
    let mut target = url.to_owned();
    if !query.is_empty() {
        let encoded: Vec<String> =
            query.iter().map(|(name, value)| format!("{}={}", quote_plus(name), quote_plus(value))).collect();
        target.push(if target.contains('?') { '&' } else { '?' });
        target.push_str(&encoded.join("&"));
    }
    let request = HttpRequest {
        method: "GET".into(),
        url: target.clone(),
        headers: headers.to_vec(),
        body: Vec::new(),
    };
    let mut wire = reqwest::header::HeaderMap::new();
    for (name, value) in wire_headers(&request) {
        let invalid =
            |text: String| HttpxFailure::Http(HttpxError { class: "LocalProtocolError", message: text });
        let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
            .map_err(|error| invalid(error.to_string()))?;
        let value = reqwest::header::HeaderValue::from_bytes(value.as_bytes())
            .map_err(|error| invalid(error.to_string()))?;
        wire.append(name, value);
    }
    let failed = |error: reqwest::Error| {
        HttpxFailure::Http(HttpxError { class: httpx_class(&error), message: error.to_string() })
    };
    let response = client.get(&target).headers(wire).send().await.map_err(failed)?;
    let status = response.status().as_u16();
    let raw: Vec<(Vec<u8>, Vec<u8>)> = response
        .headers()
        .iter()
        .map(|(name, value)| (name.as_str().as_bytes().to_vec(), value.as_bytes().to_vec()))
        .collect();
    let body = response.bytes().await.map_err(failed)?.to_vec();
    Ok(HttpxResponse { status, headers: decode_headers(&raw), body })
}
