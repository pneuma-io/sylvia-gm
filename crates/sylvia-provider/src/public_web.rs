//! Fetching a public web page for Builder's campaign research (#722): `GET` only, to the public
//! internet only, with bounded time, size and redirects.
//!
//! The address check: every host name is resolved here and refused unless every address it
//! names is globally routable ([`is_public_ip`]); the connection then goes to an address that
//! passed, so a second DNS answer can't swap in a private one. An address written in the URL is
//! checked the same way. Redirects are followed here, one at a time, and every hop is checked
//! again. When the player's proxy settings send a URL through a proxy, the proxy makes the
//! connection: the host is still resolved here and refused if it isn't public, but the proxy's own
//! lookup can't be pinned.
//!
//! No cookies, no stored credentials, no request body; ports 80 and 443 only.

use crate::net::{ClientSettings, TrustSource};
use crate::proxy::{ProxyMap, ProxySource};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

/// How a fetch finds a host's addresses.
#[derive(Clone, Default)]
pub enum Resolution {
    /// The system resolver; only public addresses are accepted.
    #[default]
    System,
    /// Fixed answers, for tests only: each named host resolves to its listed socket addresses
    /// (a local fixture server, port included), which are accepted even though they aren't
    /// public. Any other host is refused. Nothing in the product constructs this.
    Fixed(Arc<HashMap<String, Vec<SocketAddr>>>),
}

/// What one fetch may do.
#[derive(Clone)]
pub struct FetchLimits {
    pub timeout: Duration,
    pub max_bytes: usize,
    pub max_redirects: usize,
    pub user_agent: String,
    /// `Accept`, sent as it is.
    pub accept: String,
}

impl FetchLimits {
    /// Builder research's limits: 20 seconds, 5 MB, five redirects.
    pub fn research(user_agent: &str) -> Self {
        Self {
            timeout: Duration::from_secs(20),
            max_bytes: 5 * 1024 * 1024,
            max_redirects: 5,
            user_agent: user_agent.to_owned(),
            accept: "text/html,application/xhtml+xml,application/json;q=0.9,text/plain;q=0.8,*/*;q=0.1"
                .into(),
        }
    }
}

/// Where a fetch goes and how.
#[derive(Clone, Default)]
pub struct PublicWeb {
    pub resolution: Resolution,
    /// The player's proxy settings; `None` reads the system's at each fetch.
    pub proxies: Option<ProxySource>,
}

/// A fetched response.
#[derive(Debug, Clone)]
pub struct PublicResponse {
    /// The URL after redirects.
    pub final_url: String,
    pub status: u16,
    /// The `Content-Type` header, if any.
    pub content_type: Option<String>,
    pub body: Vec<u8>,
    /// The body stopped at the size limit.
    pub truncated: bool,
}

/// Why a fetch was refused or failed, worded for the model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PublicFetchError {
    #[error("{0}")]
    Refused(String),
    #[error("{0}")]
    Failed(String),
}

fn refused(message: impl Into<String>) -> PublicFetchError {
    PublicFetchError::Refused(message.into())
}

fn failed(message: impl Into<String>) -> PublicFetchError {
    PublicFetchError::Failed(message.into())
}

/// Whether an address is on the public internet: not private, loopback, link-local, shared
/// (carrier-grade NAT), multicast, unspecified, reserved, documentation or benchmarking space,
/// and for IPv6 inside global unicast `2000::/3` and not a form that embeds a non-public IPv4
/// address.
pub fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    !(a == 0
        || a == 10
        || a == 127
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 172 && (16..=31).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 0 && c == 2)
        || (a == 192 && b == 88 && c == 99)
        || (a == 192 && b == 168)
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || a >= 224)
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let segments = address.segments();
    let embedded = |high: u16, low: u16| {
        let [h1, h2] = high.to_be_bytes();
        let [l1, l2] = low.to_be_bytes();
        Ipv4Addr::new(h1, h2, l1, l2)
    };
    // IPv4-mapped (::ffff:a.b.c.d) and IPv4-compatible (::a.b.c.d) forms.
    if segments[..5].iter().all(|segment| *segment == 0) && matches!(segments[5], 0 | 0xffff) {
        return segments[5] == 0xffff && is_public_v4(embedded(segments[6], segments[7]));
    }
    // NAT64 (64:ff9b::/96) carries an IPv4 address in its last 32 bits.
    if segments[0] == 0x64 && segments[1] == 0xff9b && segments[2..6].iter().all(|segment| *segment == 0) {
        return is_public_v4(embedded(segments[6], segments[7]));
    }
    // 6to4 (2002::/16) carries one in bits 16 to 48.
    if segments[0] == 0x2002 {
        return is_public_v4(embedded(segments[1], segments[2]));
    }
    // Teredo (2001::/32) and documentation (2001:db8::/32).
    if segments[0] == 0x2001 && (segments[1] == 0 || segments[1] == 0x0db8) {
        return false;
    }
    // Global unicast only: this leaves out ::, ::1, fc00::/7, fe80::/10, fec0::/10 and ff00::/8.
    (segments[0] & 0xe000) == 0x2000
}

/// Resolves through the system or the fixed answers, keeping only acceptable addresses.
struct PublicResolver {
    resolution: Resolution,
}

impl Resolve for PublicResolver {
    fn resolve(&self, name: Name) -> Resolving {
        let resolution = self.resolution.clone();
        let host = name.as_str().to_owned();
        Box::pin(async move {
            let addresses = resolve_host(&resolution, &host).await.map_err(|error| error.to_string())?;
            let addrs: Addrs = Box::new(addresses.into_iter());
            Ok(addrs)
        })
    }
}

/// A host's addresses, refused unless every one is acceptable: a name that resolves to a public
/// and a private address is refused, so the connection can't be steered to the private one.
async fn resolve_host(resolution: &Resolution, host: &str) -> Result<Vec<SocketAddr>, PublicFetchError> {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    match resolution {
        Resolution::Fixed(answers) => answers
            .get(&host)
            .cloned()
            .filter(|found| !found.is_empty())
            .ok_or_else(|| refused(format!("{host} is not reachable in this test"))),
        Resolution::System => {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0))
                .await
                .map_err(|_| failed(format!("Could not find the address of {host}")))?
                .collect();
            if found.is_empty() {
                return Err(failed(format!("Could not find the address of {host}")));
            }
            if let Some(private) = found.iter().find(|address| !is_public_ip(address.ip())) {
                return Err(refused(format!(
                    "{host} resolves to {}, which is not a public internet address",
                    private.ip()
                )));
            }
            Ok(found)
        }
    }
}

/// A URL's own checks, before any connection: `http` or `https`, no user name or password,
/// ports 80 and 443 only, and an address written in it must be acceptable.
pub fn check_url(url: &Url, resolution: &Resolution) -> Result<(), PublicFetchError> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err(refused("Only http and https addresses can be fetched"));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(refused("Addresses with a user name or password are not fetched"));
    }
    if !matches!(url.port(), None | Some(80 | 443)) && matches!(resolution, Resolution::System) {
        return Err(refused("Only the standard web ports (80 and 443) can be fetched"));
    }
    let literal = match url.host() {
        None => return Err(refused("The address has no host")),
        Some(url::Host::Domain(_)) => None,
        Some(url::Host::Ipv4(v4)) => Some(IpAddr::V4(v4)),
        Some(url::Host::Ipv6(v6)) => Some(IpAddr::V6(v6)),
    };
    if let Some(ip) = literal {
        let allowed = match resolution {
            Resolution::System => is_public_ip(ip),
            Resolution::Fixed(answers) => answers.values().flatten().any(|found| found.ip() == ip),
        };
        if !allowed {
            return Err(refused(format!("{ip} is not a public internet address")));
        }
    }
    Ok(())
}

fn client(
    web: &PublicWeb,
    limits: &FetchLimits,
    proxy: Option<&crate::proxy::ProxyTarget>,
) -> Result<reqwest::Client, PublicFetchError> {
    let trust = TrustSource::from_environment();
    let roots = crate::net::trust_roots(&trust).map_err(|error| failed(format!("{error:?}")))?;
    let tls = crate::tls::client_config(roots).map_err(failed)?;
    let mut builder = reqwest::Client::builder()
        .http1_only()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(limits.timeout)
        .timeout(limits.timeout)
        .use_preconfigured_tls(tls);
    match proxy {
        Some(target) => {
            let mut proxy_url = Url::parse(&target.url).map_err(|error| failed(error.to_string()))?;
            if let Some((user, password)) = &target.auth {
                let _ = proxy_url.set_username(user);
                let _ = proxy_url.set_password(Some(password));
            }
            let proxy = reqwest::Proxy::all(proxy_url.as_str()).map_err(|error| failed(error.to_string()))?;
            builder = builder.proxy(proxy);
        }
        None => {
            builder = builder.dns_resolver(Arc::new(PublicResolver { resolution: web.resolution.clone() }));
        }
    }
    builder.build().map_err(|error| failed(error.to_string()))
}

/// `GET url` on the public internet, following up to `limits.max_redirects` redirects and
/// checking every hop. A status outside 2xx is returned, not an error.
pub async fn public_get(
    web: &PublicWeb,
    limits: &FetchLimits,
    url: &str,
) -> Result<PublicResponse, PublicFetchError> {
    let proxies = match &web.proxies {
        Some(source) => ProxyMap::from_source(source),
        None => ProxyMap::from_source(&ClientSettings::plain(1.0).proxies),
    }
    .map_err(|error| failed(format!("The proxy settings could not be read: {error:?}")))?;
    let mut current = Url::parse(url.trim()).map_err(|_| refused("The address is not a valid URL"))?;
    current.set_fragment(None);
    for _hop in 0..=limits.max_redirects {
        check_url(&current, &web.resolution)?;
        let proxy = match web.resolution {
            Resolution::System => proxies.proxy_for(&current).cloned(),
            Resolution::Fixed(_) => None,
        };
        if proxy.is_some() {
            // The proxy connects; the host is still checked here first.
            if let Some(url::Host::Domain(host)) = current.host() {
                resolve_host(&web.resolution, host).await?;
            }
        }
        let response = client(web, limits, proxy.as_ref())?
            .get(current.as_str())
            .header(reqwest::header::USER_AGENT, &limits.user_agent)
            .header(reqwest::header::ACCEPT, &limits.accept)
            .send()
            .await
            .map_err(|error| describe(&error, &current))?;
        let status = response.status();
        if status.is_redirection() {
            let Some(location) = response.headers().get(reqwest::header::LOCATION) else {
                return Err(failed(format!("{current} redirected without saying where")));
            };
            let location = location.to_str().map_err(|_| failed("The redirect address is not readable"))?;
            let mut next = current.join(location).map_err(|_| failed("The redirect address is not valid"))?;
            next.set_fragment(None);
            current = next;
            continue;
        }
        let content_type = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .map(str::to_owned);
        let (body, truncated) = read_limited(response, limits.max_bytes, &current).await?;
        return Ok(PublicResponse {
            final_url: current.to_string(),
            status: status.as_u16(),
            content_type,
            body,
            truncated,
        });
    }
    Err(failed(format!("More than {} redirects", limits.max_redirects)))
}

async fn read_limited(
    mut response: reqwest::Response,
    max_bytes: usize,
    url: &Url,
) -> Result<(Vec<u8>, bool), PublicFetchError> {
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| describe(&error, url))? {
        let room = max_bytes.saturating_sub(body.len());
        if chunk.len() > room {
            body.extend_from_slice(&chunk[..room]);
            return Ok((body, true));
        }
        body.extend_from_slice(&chunk);
    }
    Ok((body, false))
}

fn describe(error: &reqwest::Error, url: &Url) -> PublicFetchError {
    // A refusal from the resolver reaches here inside the connect error: keep its wording.
    let mut source: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(current) = source {
        let text = current.to_string();
        if text.contains("is not a public internet address") || text.contains("not reachable in this test") {
            return refused(text);
        }
        source = current.source();
    }
    if error.is_timeout() {
        return failed(format!("{url} did not answer in time"));
    }
    if error.is_connect() {
        return failed(format!("Could not connect to {}", url.host_str().unwrap_or("the host")));
    }
    failed(format!("Fetching {url} failed"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(text: &str) -> bool {
        is_public_ip(text.parse().unwrap())
    }

    #[test]
    fn public_addresses_are_accepted() {
        for address in ["8.8.8.8", "1.1.1.1", "151.101.1.69", "2606:4700::6810:84e5", "2a00:1450:4009::200e"]
        {
            assert!(public(address), "{address}");
        }
    }

    #[test]
    fn every_non_public_range_is_refused() {
        for address in [
            "0.0.0.0",
            "10.1.2.3",
            "100.64.0.1",
            "100.127.255.255",
            "127.0.0.1",
            "169.254.169.254",
            "172.16.0.1",
            "172.31.255.255",
            "192.0.0.8",
            "192.0.2.1",
            "192.88.99.1",
            "192.168.1.1",
            "198.18.0.1",
            "198.51.100.7",
            "203.0.113.9",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.0.1",
            "::7f00:1",
            "64:ff9b::a00:1",
            "2002:c0a8:101::1",
            "2001::1",
            "2001:db8::1",
        ] {
            assert!(!public(address), "{address}");
        }
        assert!(public("::ffff:8.8.8.8"));
        assert!(public("64:ff9b::808:808"));
        assert!(public("2002:808:808::1"));
        assert!(!public("100.64.0.0"));
        assert!(public("100.128.0.1"));
        assert!(public("172.32.0.1"));
    }

    #[test]
    fn urls_are_checked_before_connecting() {
        let system = Resolution::System;
        let check = |text: &str| check_url(&Url::parse(text).unwrap(), &system);
        assert!(check("https://example.org/wiki/Page").is_ok());
        assert!(check("http://example.org:80/").is_ok());
        for bad in [
            "ftp://example.org/",
            "file:///etc/passwd",
            "https://user:pass@example.org/",
            "https://example.org:8080/",
            "http://127.0.0.1/",
            "http://[::1]/",
            "http://192.168.1.1/admin",
            "http://169.254.169.254/latest/meta-data/",
        ] {
            assert!(matches!(check(bad), Err(PublicFetchError::Refused(_))), "{bad}");
        }
    }

    #[tokio::test]
    async fn localhost_is_refused_after_resolution() {
        let error = resolve_host(&Resolution::System, "localhost").await.unwrap_err();
        assert!(matches!(error, PublicFetchError::Refused(_)), "{error:?}");
    }
}
