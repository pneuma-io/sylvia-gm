//! Proxy choice against 0.4.1's, from `tests/vectors/proxy_vectors.json`: each scenario's
//! environment (Linux or Windows naming) or Windows Internet Settings, and the proxy 0.4.1 chose
//! for each target URL, or its refusal to build the client.

use serde_json::Value;
use sylvia_provider::proxy::{Proxies, ProxySettings};
use url::Url;

fn vectors() -> Value {
    serde_json::from_str(include_str!("vectors/proxy_vectors.json")).expect("proxy vectors")
}

/// The settings a scenario gives: its environment, or on Windows without proxy variables, its
/// Internet Settings (`ProxyEnable`, `ProxyServer`).
fn settings(scenario: &Value) -> ProxySettings {
    let windows = scenario["platform"] == "windows";
    let environment: Vec<(String, String)> = scenario["environment"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, value)| (name.clone(), value.as_str().unwrap().to_owned()))
        .collect();
    let read = ProxySettings::from_environment(|wanted| {
        environment
            .iter()
            .rev()
            .find(|(name, _)| if windows { name.eq_ignore_ascii_case(wanted) } else { name == wanted })
            .map(|(_, value)| value.clone())
    });
    match scenario["registry"].as_array() {
        Some(pair) if windows && read == ProxySettings::default() && pair[0].as_u64() != Some(0) => {
            ProxySettings::from_internet_settings(pair[1].as_str().unwrap(), "")
        }
        _ => read,
    }
}

/// Where the choice departs from 0.4.1's (differences D46, port difference 93), and why.
fn departure(scenario: &Value, target: &str) -> Option<&'static str> {
    let host = Url::parse(target).unwrap().host_str().unwrap().to_owned();
    let environment = scenario["environment"].as_object().unwrap();
    let variable = |name: &str| environment.get(name).and_then(Value::as_str).unwrap_or("");
    let no_proxy = format!("{},{}", variable("NO_PROXY"), variable("no_proxy"));
    let internet_settings = scenario["platform"] == "windows"
        && !environment.keys().any(|name| name.to_lowercase().ends_with("_proxy"))
        && scenario["registry"].is_array();
    if internet_settings && matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]") {
        return Some("the Internet Settings proxy never takes loopback, as Windows does");
    }
    if no_proxy.contains("192.168.0.0/16") && host.starts_with("192.168.") {
        return Some("a NO_PROXY network covers every address in it");
    }
    if no_proxy.contains(".example.com") && host == "example.com" {
        return Some("a NO_PROXY domain covers itself whether or not it starts with a dot, as curl reads it");
    }
    if no_proxy.contains("://example.com") && host == "example.com" {
        return Some("a NO_PROXY entry is a host, domain, address or network, not a URL");
    }
    if environment.contains_key("REQUEST_METHOD") {
        return Some("Sylvia is not a CGI program, so REQUEST_METHOD does not hide HTTP_PROXY");
    }
    None
}

/// Internet Settings naming a SOCKS proxy, which 0.4.1 refused and Sylvia now ignores.
fn names_socks(scenario: &Value) -> bool {
    scenario["registry"][1].as_str().is_some_and(|server| server.contains("socks="))
}

#[test]
fn proxy_choice_matches_0_4_1_except_its_departures() {
    let vectors = vectors();
    let targets: Vec<&str> =
        vectors["targets"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).collect();
    let scenarios = vectors["scenarios"].as_array().unwrap();
    assert!(scenarios.len() >= 50);
    let mut differing = Vec::new();
    for scenario in scenarios {
        let context =
            format!("{} {} {}", scenario["platform"], scenario["environment"], scenario["registry"]);
        let proxies = match (Proxies::new(&settings(scenario)), scenario.get("error")) {
            (Ok(proxies), None) => proxies,
            (Err(_), Some(_)) => continue,
            (Ok(_), Some(_)) if names_socks(scenario) => continue,
            (ours, theirs) => {
                differing.push(format!("{context}: ours {:?}, 0.4.1 {theirs:?}", ours.err()));
                continue;
            }
        };
        for target in &targets {
            let ours = proxies.for_url(&Url::parse(target).unwrap()).map(|url| {
                let mut url = url;
                let _ = url.set_username("");
                let _ = url.set_password(None);
                url.to_string()
            });
            let theirs = scenario["chosen"][*target].as_str().map(|url| Url::parse(url).unwrap().to_string());
            if ours != theirs && departure(scenario, target).is_none() {
                differing.push(format!("{target} for {context}: ours {ours:?}, 0.4.1 {theirs:?}"));
            }
        }
    }
    assert!(differing.is_empty(), "{differing:#?}");
}
