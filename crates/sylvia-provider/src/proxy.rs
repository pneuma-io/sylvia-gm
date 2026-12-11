//! The proxy every outgoing request uses: the `http_proxy`, `https_proxy`, `all_proxy` and
//! `no_proxy` environment variables, or, on Windows when none of them is set, the Internet
//! Settings proxy and its bypass list. hyper-util's matcher, the one reqwest uses, decides which
//! URLs go through it.

use hyper_util::client::proxy::matcher::Matcher;
use std::sync::Arc;
use url::Url;

/// Proxy settings as read, each empty when unset.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxySettings {
    pub http: String,
    pub https: String,
    pub all: String,
    /// Comma-separated hosts, domains (with their subdomains), IP addresses and networks that
    /// connect directly; `*` for every host.
    pub no: String,
    /// Windows' `<local>`: host names without a dot connect directly.
    pub bypass_local: bool,
}

impl ProxySettings {
    /// This process's settings.
    pub fn system() -> Self {
        let environment = Self::from_environment(|name| std::env::var(name).ok());
        if environment != Self::default() {
            return environment;
        }
        internet_settings()
            .map_or(environment, |(server, bypass)| Self::from_internet_settings(&server, &bypass))
    }

    /// The four variables, each by its lower-case name first, then its upper-case one, as curl
    /// reads them. A variable set to nothing counts as unset.
    pub fn from_environment(variable: impl Fn(&str) -> Option<String>) -> Self {
        let read = |name: &str| variable(name).or_else(|| variable(&name.to_uppercase())).unwrap_or_default();
        Self {
            http: read("http_proxy"),
            https: read("https_proxy"),
            all: read("all_proxy"),
            no: read("no_proxy"),
            bypass_local: false,
        }
    }

    /// Windows' Internet Settings: `ProxyServer` (`host:port` for every protocol, or
    /// `http=host:port;https=host:port;…`) and `ProxyOverride` (`;`-separated, with `*.domain`,
    /// `10.*` and `<local>` entries). Loopback always connects directly, as Windows does.
    pub fn from_internet_settings(server: &str, bypass: &str) -> Self {
        let mut settings = Self::default();
        if server.contains('=') {
            for entry in server.split(';') {
                match entry.trim().split_once('=') {
                    Some(("http", address)) => settings.http = address.to_owned(),
                    Some(("https", address)) => settings.https = address.to_owned(),
                    _ => {}
                }
            }
        } else {
            settings.http = server.trim().to_owned();
            settings.https = settings.http.clone();
        }
        let mut no = vec!["localhost".to_owned(), "127.0.0.0/8".to_owned(), "::1".to_owned()];
        for entry in bypass.split(';').map(str::trim).filter(|entry| !entry.is_empty()) {
            if entry.eq_ignore_ascii_case("<local>") {
                settings.bypass_local = true;
            } else {
                no.push(
                    ipv4_wildcard_network(entry).unwrap_or_else(|| entry.trim_start_matches("*.").to_owned()),
                );
            }
        }
        settings.no = no.join(",");
        settings
    }
}

/// `10.*` or `192.168.*.*` as the network it names (`10.0.0.0/8`).
fn ipv4_wildcard_network(entry: &str) -> Option<String> {
    let parts: Vec<&str> = entry.split('.').collect();
    let fixed = parts.iter().position(|part| *part == "*")?;
    if fixed == 0 || fixed > 3 || parts[fixed..].iter().any(|part| *part != "*") {
        return None;
    }
    let mut octets = [0u8; 4];
    for (octet, part) in octets.iter_mut().zip(&parts[..fixed]) {
        *octet = part.parse().ok()?;
    }
    Some(format!("{}/{}", std::net::Ipv4Addr::from(octets), fixed * 8))
}

/// `ProxyServer` and `ProxyOverride` from the current user's Internet Settings, when
/// `ProxyEnable` is on.
#[cfg(windows)]
fn internet_settings() -> Option<(String, String)> {
    read_internet_settings(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
}

#[cfg(not(windows))]
fn internet_settings() -> Option<(String, String)> {
    None
}

/// The proxy values of one current-user registry key; public so a test can read a scratch key.
#[cfg(windows)]
pub fn read_internet_settings(subkey: &str) -> Option<(String, String)> {
    use sylvia_base::winreg::{Key, Root, Value, View};
    let key = Key::open(Root::CurrentUser, subkey, View::Default).ok()?;
    let text = |name: &str| match key.query_value_ex(name) {
        Ok(Value::Sz(units) | Value::ExpandSz(units)) => String::from_utf16_lossy(&units),
        _ => String::new(),
    };
    if !matches!(key.query_value_ex("ProxyEnable"), Ok(Value::Dword(enabled)) if enabled != 0) {
        return None;
    }
    let server = text("ProxyServer");
    (!server.is_empty()).then(|| (server, text("ProxyOverride")))
}

/// A proxy setting Sylvia can't use.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The {setting} proxy setting is not an http:// or https:// proxy address Sylvia can use.")]
pub struct ProxyError {
    pub setting: &'static str,
}

/// The proxies requests use.
#[derive(Clone)]
pub struct Proxies {
    matcher: Arc<Matcher>,
    http: Option<Url>,
    https: Option<Url>,
    bypass_local: bool,
}

impl Proxies {
    /// Check `settings` and build the matcher.
    pub fn new(settings: &ProxySettings) -> Result<Self, ProxyError> {
        let all = proxy_url("all_proxy", &settings.all)?;
        let http = proxy_url("http_proxy", &settings.http)?.or_else(|| all.clone());
        let https = proxy_url("https_proxy", &settings.https)?.or(all);
        let address = |url: &Option<Url>| url.as_ref().map(Url::to_string).unwrap_or_default();
        let matcher =
            Matcher::builder().http(address(&http)).https(address(&https)).no(settings.no.clone()).build();
        Ok(Self { matcher: Arc::new(matcher), http, https, bypass_local: settings.bypass_local })
    }

    /// No proxy at all.
    pub fn none() -> Self {
        Self::new(&ProxySettings::default()).expect("no settings")
    }

    /// The proxy for `url`, credentials included, or `None` to connect directly.
    pub fn for_url(&self, url: &Url) -> Option<Url> {
        let host = url.host_str()?;
        if self.bypass_local && !host.contains(['.', ':']) {
            return None;
        }
        self.matcher.intercept(&url.as_str().parse().ok()?)?;
        match url.scheme() {
            "https" => self.https.clone(),
            _ => self.http.clone(),
        }
    }

    /// The same choice as a reqwest proxy, for a client built with `no_proxy()`.
    pub fn reqwest(&self) -> reqwest::Proxy {
        let proxies = self.clone();
        reqwest::Proxy::custom(move |url| proxies.for_url(url))
    }
}

/// A setting's proxy address; `http://` when it names no scheme.
fn proxy_url(setting: &'static str, value: &str) -> Result<Option<Url>, ProxyError> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    let written = if value.contains("://") { value.to_owned() } else { format!("http://{value}") };
    match Url::parse(&written) {
        Ok(url)
            if matches!(url.scheme(), "http" | "https")
                && url.host_str().is_some_and(|host| !host.is_empty()) =>
        {
            Ok(Some(url))
        }
        _ => Err(ProxyError { setting }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chosen(settings: &ProxySettings, target: &str) -> Option<String> {
        Proxies::new(settings).unwrap().for_url(&Url::parse(target).unwrap()).map(String::from)
    }

    fn environment(pairs: &[(&str, &str)]) -> ProxySettings {
        ProxySettings::from_environment(|name| {
            pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| (*value).to_owned())
        })
    }

    #[test]
    fn each_variable_is_honoured() {
        let settings = environment(&[("HTTP_PROXY", "plain:3128"), ("HTTPS_PROXY", "http://secure:8443")]);
        assert_eq!(chosen(&settings, "http://example.com/").as_deref(), Some("http://plain:3128/"));
        assert_eq!(chosen(&settings, "https://example.com/").as_deref(), Some("http://secure:8443/"));
        let all = environment(&[("ALL_PROXY", "http://all:1080")]);
        assert_eq!(chosen(&all, "https://api.openai.com/v1").as_deref(), Some("http://all:1080/"));
        assert_eq!(chosen(&all, "http://127.0.0.1:1234/v1").as_deref(), Some("http://all:1080/"));
    }

    #[test]
    fn lower_case_names_win() {
        let settings = environment(&[("https_proxy", "http://lower:1"), ("HTTPS_PROXY", "http://upper:1")]);
        assert_eq!(chosen(&settings, "https://example.com/").as_deref(), Some("http://lower:1/"));
    }

    #[test]
    fn no_proxy_takes_hosts_domains_addresses_and_networks() {
        let settings = environment(&[
            ("ALL_PROXY", "http://p:1"),
            ("NO_PROXY", "localhost, example.com,10.0.0.0/8,::1"),
        ]);
        for direct in [
            "http://localhost:11434/v1",
            "https://example.com/x",
            "https://sub.example.com/x",
            "http://10.2.3.4:8080/v1",
            "http://[::1]:1234/v1",
        ] {
            assert_eq!(chosen(&settings, direct), None, "{direct}");
        }
        assert!(chosen(&settings, "https://notexample.com/x").is_some());
        assert!(
            chosen(&environment(&[("ALL_PROXY", "http://p:1"), ("NO_PROXY", "*")]), "https://a.b/").is_none()
        );
    }

    #[test]
    fn credentials_stay_with_the_proxy() {
        let settings = environment(&[("HTTP_PROXY", "http://us%40er:p%3Ass@p:1")]);
        let proxy =
            Proxies::new(&settings).unwrap().for_url(&Url::parse("http://example.com/").unwrap()).unwrap();
        assert_eq!((proxy.username(), proxy.password()), ("us%40er", Some("p%3Ass")));
    }

    #[test]
    fn an_unusable_proxy_is_refused() {
        for (name, value) in
            [("HTTP_PROXY", "socks5://p:1"), ("ALL_PROXY", "ftp://p:1"), ("HTTPS_PROXY", "http://")]
        {
            assert!(Proxies::new(&environment(&[(name, value)])).is_err(), "{name}={value}");
        }
    }

    #[test]
    fn the_internet_settings_proxy_and_its_bypass_list_are_honoured() {
        let single = ProxySettings::from_internet_settings("corp:8080", "*.intranet.example;10.*;<local>");
        assert_eq!(chosen(&single, "https://api.openai.com/v1").as_deref(), Some("http://corp:8080/"));
        for direct in [
            "http://127.0.0.1:1234/v1",
            "http://localhost:11434/v1",
            "http://[::1]:1234/v1",
            "https://wiki.intranet.example/",
            "http://10.1.2.3/",
            "http://gpu-box:11434/v1",
        ] {
            assert_eq!(chosen(&single, direct), None, "{direct}");
        }
        let split = ProxySettings::from_internet_settings("http=plain:80;https=secure:443;socks=s:1080", "");
        assert_eq!(chosen(&split, "http://example.com/").as_deref(), Some("http://plain/"));
        assert_eq!(chosen(&split, "https://example.com/").as_deref(), Some("http://secure:443/"));
    }
}
