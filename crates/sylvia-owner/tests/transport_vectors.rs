//! The downloads' HTTPS client (`sylvia_provider::download`, behind the desktop updater's
//! `HttpsTransport` and dictation's model download) against the scenarios recorded from Python's
//! `urllib` by `vectors/generate_urllib_vectors.py` (CPython 3.12.11, OpenSSL 3.0).
//!
//! The pure proxy rules (`no_proxy`, the registry override list and its wildcards, reading a
//! proxy setting) are compared directly. Every scenario is replayed against a local CONNECT
//! proxy and TLS server that follow the same script as the generator's: the real
//! `HttpsTransport` (through `metadata_bytes`) and the real `prepare_model` (through
//! `ModelDownload`) are the clients. Their outcomes must be Python's, except the rows in
//! [`CHANGED`]; and each connection they make must be the one Python made: the same `CONNECT`
//! target with the same proxy credentials, then the same request line (or, for plain HTTP, the
//! same request line to the proxy). Header lines are reqwest's, so only the updater's own headers
//! are compared. The test certificate authority and server certificates are made here from fixed,
//! public, test-only seeds; nothing is committed.

use serde_json::{json, Value as J};
use sha2::{Digest, Sha256};
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use sylvia_owner::desktop_update::https::HttpsTransport;
use sylvia_owner::desktop_update::manifest::OFFICIAL_RELEASES;
use sylvia_owner::desktop_update::transport::{metadata_bytes, Cancel};
use sylvia_owner::dictation::download::ModelDownload;
use sylvia_owner::dictation::{
    prepare_model, Failure as SpeechFailure, Fetch, Model, ModelFactory, ModelSpec, Raised, Runtime, Sound,
};
use sylvia_provider::download::{system_verifier, SystemVerifier, Trust};
use sylvia_provider::proxy::{
    bypass_environment, bypass_override, parse_proxy, wildcard, ProxySource, SystemProxies,
};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Scenarios whose outcome deliberately differs from Python's, with the outcome and how many
/// connections are made. A redirect location is used only exactly as received: Python quoted a
/// space or non-ASCII character in it and followed it, and answered a `javascript:` location with
/// the redirect's own status.
const CHANGED: [(&str, &str, usize); 3] = [
    ("redirect with a space", "unsafe_redirect", 1),
    ("redirect with non-ASCII", "unsafe_redirect", 1),
    ("redirect to javascript", "unsafe_redirect", 1),
];

fn vectors() -> &'static J {
    static VECTORS: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    VECTORS.get_or_init(|| {
        serde_json::from_str(include_str!("vectors/urllib_vectors.json")).expect("valid JSON")
    })
}

const HOSTS: [&str; 6] = [
    "api.github.com",
    "github.com",
    "release-assets.githubusercontent.com",
    "huggingface.co",
    "cdn-lfs.huggingface.co",
    "evil.example",
];

/// A TEST-ONLY Ed25519 key from a fixed, public seed (as the generator's). Never trust it.
fn test_key(label: &str) -> rcgen::KeyPair {
    let seed = Sha256::digest(format!("sylvia-test-only-{label}").as_bytes());
    let mut pkcs8 =
        vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    pkcs8.extend_from_slice(&seed);
    rcgen::KeyPair::try_from(pkcs8.as_slice()).expect("a valid Ed25519 PKCS#8 key")
}

struct Pki {
    folder: PathBuf,
    ca: PathBuf,
    resolver: Arc<rustls::server::ResolvesServerCertUsingSni>,
    by_host: Vec<(String, Arc<rustls::sign::CertifiedKey>)>,
}

fn pki(label: &str) -> Pki {
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyUsagePurpose,
    };
    let folder =
        std::env::temp_dir().join(format!("sylvia-transport-vectors-{}-{label}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let start = rcgen::date_time_ymd(2026, 1, 1);
    let end = rcgen::date_time_ymd(2036, 1, 1);
    let ca_key = test_key("ca");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
    ca_params.distinguished_name.push(DnType::CommonName, "Sylvia test-only CA");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca_params.not_before = start;
    ca_params.not_after = end;
    let ca = ca_params.self_signed(&ca_key).unwrap();
    let ca_path = folder.join("ca.pem");
    std::fs::write(&ca_path, ca.pem()).unwrap();
    let issuer = Issuer::new(ca_params, ca_key);
    let mut resolver = rustls::server::ResolvesServerCertUsingSni::new();
    let mut by_host = Vec::new();
    for host in HOSTS {
        let key = test_key(host);
        let mut params = CertificateParams::new(vec![host.to_string()]).unwrap();
        params.distinguished_name.push(DnType::CommonName, host);
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.not_before = start;
        params.not_after = end;
        let leaf = params.signed_by(&key, &issuer).unwrap();
        let signing = rustls::crypto::ring::sign::any_supported_type(
            &rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()),
        )
        .unwrap();
        let certified = Arc::new(rustls::sign::CertifiedKey::new(vec![leaf.der().clone()], signing));
        resolver.add(host, (*certified).clone()).unwrap();
        by_host.push((host.to_string(), certified));
    }
    // A self-signed `github.com` certificate, issued by nobody (`"certificate": "self-signed"`).
    let key = test_key("self-signed");
    let mut params = CertificateParams::new(vec!["github.com".to_string()]).unwrap();
    params.distinguished_name.push(DnType::CommonName, "github.com");
    params.not_before = start;
    params.not_after = end;
    let leaf = params.self_signed(&key).unwrap();
    let signing = rustls::crypto::ring::sign::any_supported_type(&rustls::pki_types::PrivateKeyDer::Pkcs8(
        key.serialize_der().into(),
    ))
    .unwrap();
    by_host.push((
        "self-signed".into(),
        Arc::new(rustls::sign::CertifiedKey::new(vec![leaf.der().clone()], signing)),
    ));
    Pki { folder, ca: ca_path, resolver: Arc::new(resolver), by_host }
}

/// Reads until the blank line, one byte at a time (as the generator's server).
async fn head<S: tokio::io::AsyncRead + Unpin>(stream: &mut S) -> Vec<u8> {
    let mut data = Vec::new();
    while !data.ends_with(b"\r\n\r\n") {
        let mut byte = [0_u8; 1];
        match stream.read(&mut byte).await {
            Ok(1) => data.push(byte[0]),
            _ => break,
        }
    }
    data
}

fn latin1(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| char::from(*byte)).collect()
}

fn encode(text: &str) -> Vec<u8> {
    text.chars().map(|c| u32::from(c) as u8).collect()
}

#[derive(Debug)]
struct ForHost(Arc<rustls::sign::CertifiedKey>);

impl rustls::server::ResolvesServerCert for ForHost {
    fn resolve(&self, _hello: rustls::server::ClientHello<'_>) -> Option<Arc<rustls::sign::CertifiedKey>> {
        Some(Arc::clone(&self.0))
    }
}

/// The scripted CONNECT proxy and TLS server; returns its port and what it saw.
fn serve(
    runtime: &tokio::runtime::Runtime,
    pki: &Pki,
    steps: &J,
    cancel: Cancel,
) -> (u16, Arc<Mutex<Vec<J>>>) {
    let listener = runtime.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let steps: VecDeque<J> = steps.as_array().unwrap().iter().cloned().collect();
    let (resolver, by_host, record) = (Arc::clone(&pki.resolver), pki.by_host.clone(), Arc::clone(&seen));
    runtime.spawn(async move {
        let mut steps = steps;
        while let Some(step) = steps.pop_front() {
            let Ok((mut connection, _)) = listener.accept().await else { return };
            let first = latin1(&head(&mut connection).await);
            if !first.starts_with("CONNECT ") {
                record.lock().unwrap().push(json!({"plain": first}));
                for part in step["response"].as_array().unwrap() {
                    let _ = connection.write_all(&encode(part.as_str().unwrap())).await;
                }
                continue;
            }
            let mut entry = serde_json::Map::new();
            entry.insert("connect".into(), J::String(first.clone()));
            let reply = step
                .get("connect")
                .and_then(J::as_str)
                .unwrap_or("HTTP/1.1 200 Connection established\r\n\r\n");
            let _ = connection.write_all(&encode(reply)).await;
            if !reply.starts_with("HTTP/1.1 200") {
                record.lock().unwrap().push(J::Object(entry));
                continue;
            }
            let config = match step.get("certificate").and_then(J::as_str) {
                Some(host) => {
                    let key = by_host.iter().find(|(name, _)| name == host).unwrap().1.clone();
                    rustls::ServerConfig::builder()
                        .with_no_client_auth()
                        .with_cert_resolver(Arc::new(ForHost(key)))
                }
                None => rustls::ServerConfig::builder()
                    .with_no_client_auth()
                    .with_cert_resolver(Arc::clone(&resolver) as _),
            };
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
            let mut tls = match acceptor.accept(connection).await {
                Ok(tls) => tls,
                Err(_) => {
                    entry.insert("tls".into(), J::String("failed".into()));
                    record.lock().unwrap().push(J::Object(entry));
                    continue;
                }
            };
            entry.insert("request".into(), J::String(latin1(&head(&mut tls).await)));
            record.lock().unwrap().push(J::Object(entry));
            for part in step["response"].as_array().unwrap() {
                match part.as_str().unwrap() {
                    "cancel" => {
                        cancel.set();
                        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                    }
                    text => {
                        let _ = tls.write_all(&encode(text)).await;
                        let _ = tls.flush().await;
                    }
                }
            }
            let _ = tls.shutdown().await;
        }
    });
    (port, seen)
}

fn proxies(port: u16, credentials: &str) -> SystemProxies {
    let url = format!("http://{credentials}127.0.0.1:{port}");
    let source = ProxySource {
        environment: vec![("https_proxy".into(), url.clone()), ("http_proxy".into(), url)],
        windows: cfg!(windows),
        registry: None,
    };
    SystemProxies::from_source(&source, None)
}

/// A header's value in a request head, by name without case.
fn header_value(head: &str, name: &str) -> Option<String> {
    head.split("\r\n").skip(1).find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_owned())
    })
}

/// What a connection is compared by: the `CONNECT` line and its proxy credentials, the request
/// line inside the tunnel (or sent to the proxy) and, when `updater`, the updater's own headers.
fn connection(entry: &J, updater: bool) -> J {
    let line = |text: &str| text.split("\r\n").next().unwrap_or_default().to_owned();
    let mut out = serde_json::Map::new();
    if let Some(connect) = entry.get("connect").and_then(J::as_str) {
        out.insert("connect".into(), J::String(line(connect)));
        out.insert("proxy-authorization".into(), json!(header_value(connect, "proxy-authorization")));
    }
    for key in ["request", "plain"] {
        if let Some(head) = entry.get(key).and_then(J::as_str) {
            out.insert(key.into(), J::String(line(head)));
            if updater {
                for name in ["user-agent", "accept", "accept-encoding"] {
                    out.insert(name.into(), json!(header_value(head, name)));
                }
            }
        }
    }
    if let Some(tls) = entry.get("tls") {
        out.insert("tls".into(), tls.clone());
    }
    J::Object(out)
}

struct NoModel;
impl ModelFactory for NoModel {
    fn load(&mut self, _directory: &Path) -> Result<Box<dyn Model>, Raised> {
        Err(Raised)
    }
}

struct DownloadRuntime {
    fetch: ModelDownload,
    model: NoModel,
}

impl Runtime for DownloadRuntime {
    fn sound(&mut self) -> Option<&mut dyn Sound> {
        None
    }
    fn languages(&self) -> Option<&'static [&'static str]> {
        None
    }
    fn model_factory(&mut self) -> &mut dyn ModelFactory {
        &mut self.model
    }
    fn fetch(&mut self) -> &mut dyn Fetch {
        &mut self.fetch
    }
    fn disk_free(&mut self, _path: &Path) -> std::io::Result<u64> {
        Ok(1_000_000_000_000)
    }
}

#[test]
fn proxy_rules_match_python() {
    let v = vectors();
    let mut failures = Vec::new();
    for case in v["bypass_environment"].as_array().unwrap() {
        let (host, no_proxy) = (case["host"].as_str().unwrap(), case["no_proxy"].as_str().unwrap());
        let proxies: Vec<(String, String)> =
            if no_proxy.is_empty() { Vec::new() } else { vec![("no".into(), no_proxy.into())] };
        if bypass_environment(host, &proxies) != case["bypass"].as_bool().unwrap() {
            failures.push(format!("bypass_environment {case}"));
        }
    }
    for case in v["bypass_override"].as_array().unwrap() {
        if bypass_override(case["host"].as_str().unwrap(), case["override"].as_str().unwrap())
            != case["bypass"].as_bool().unwrap()
        {
            failures.push(format!("override {case}"));
        }
    }
    for case in v["fnmatch"].as_array().unwrap() {
        if wildcard(case["name"].as_str().unwrap(), case["pattern"].as_str().unwrap())
            != case["match"].as_bool().unwrap()
        {
            failures.push(format!("wildcard {case}"));
        }
    }
    for case in v["parse_proxy"].as_array().unwrap() {
        // Python's `_parse_proxy` also gave the proxy's scheme, which no route uses.
        let got = match parse_proxy(case["proxy"].as_str().unwrap()) {
            Ok((user, password, hostport)) => json!({"ok": [user, password, hostport]}),
            Err(message) => json!({"error": message}),
        };
        let expected = match (case.get("ok"), case.get("error")) {
            (Some(ok), _) => json!({"ok": [ok[1], ok[2], ok[3]]}),
            (None, Some(_)) => {
                json!({"error": format!("proxy URL with no authority: {:?}", case["proxy"].as_str().unwrap())})
            }
            (None, None) => unreachable!(),
        };
        if got != expected {
            failures.push(format!("parse_proxy {case}: {got}"));
        }
    }
    assert!(failures.is_empty(), "{} differ:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn every_scenario_ends_and_connects_as_pythons_urllib_did() {
    let pki = pki("scenarios");
    let server_runtime =
        tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let trust = Trust::Only(pki.ca.clone());
    let mut failures = Vec::new();
    for scenario in vectors()["scenarios"].as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let cancel = Cancel::default();
        let (port, seen) = serve(&server_runtime, &pki, &scenario["steps"], cancel.clone());
        let credentials = scenario.get("credentials").and_then(J::as_str).unwrap_or("").to_string();
        let updater = scenario["kind"] == "update";
        let outcome = if updater {
            let transport =
                HttpsTransport::with_settings(trust.clone(), Box::new(move || proxies(port, &credentials)));
            match metadata_bytes(&transport, scenario["url"].as_str().unwrap(), &cancel) {
                Ok(bytes) => json!({"ok": latin1(&bytes)}),
                Err(error) => json!({"error": error.code}),
            }
        } else {
            let fetch = ModelDownload::with_settings(trust.clone(), Box::new(move || proxies(port, "")));
            let mut runtime = DownloadRuntime { fetch, model: NoModel };
            let target = pki.folder.join(name.replace(' ', "-"));
            std::fs::create_dir_all(&target).unwrap();
            let payload = b"controlled model bytes";
            let spec = ModelSpec {
                files: vec![("model.bin".into(), payload.len() as u64, hex::encode(Sha256::digest(payload)))],
            };
            match prepare_model(&target, &spec, &mut runtime) {
                Ok(()) => json!({"ok": "ready"}),
                Err(SpeechFailure::Speech(code)) => json!({"error": code}),
                Err(SpeechFailure::Other) => json!({"escaped": "BadStatusLine"}),
            }
        };
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut expected = scenario["expect"].clone();
        let mut python_seen: Vec<J> = expected["seen"].as_array().unwrap().clone();
        // differences.md row U1 (#638): the release index asks for GitHub's JSON media type.
        if scenario["url"] == OFFICIAL_RELEASES {
            for entry in &mut python_seen {
                if let Some(J::String(request)) = entry.get_mut("request") {
                    *request = request
                        .replace("Accept: application/octet-stream", "Accept: application/vnd.github+json");
                }
            }
        }
        let map = expected.as_object_mut().unwrap();
        map.remove("seen");
        // Python's transport let a malformed response escape; the controller reports update_failed.
        if updater && map.remove("escaped").is_some() {
            map.insert("error".into(), J::String("update_failed".into()));
        }
        let mut connections = python_seen.len();
        if let Some((_, code, count)) = CHANGED.iter().find(|(changed, _, _)| *changed == name) {
            expected = json!({"error": code});
            connections = *count;
        }
        let ours: Vec<J> = seen.lock().unwrap().iter().map(|entry| connection(entry, updater)).collect();
        let theirs: Vec<J> =
            python_seen.iter().take(connections).map(|entry| connection(entry, updater)).collect();
        if outcome != expected || ours != theirs {
            failures.push(format!(
                "{name}:\n  got      {outcome} {}\n  expected {expected} {}",
                J::Array(ours),
                J::Array(theirs)
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&pki.folder);
    assert!(failures.is_empty(), "{} scenarios differ:\n{}", failures.len(), failures.join("\n"));
}

/// The downloads trust this machine: on Windows (and macOS) the operating system's own verifier,
/// with every root installed on the machine (antivirus HTTPS scanning included); on Linux the
/// system store, with the bundled roots only when the system has none.
#[test]
fn system_trust_is_this_machines() {
    let kind = system_verifier();
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(kind, SystemVerifier::Platform);
    } else {
        assert!(matches!(kind, SystemVerifier::SystemStore | SystemVerifier::Bundled), "{kind:?}");
        // A Linux machine with a CA bundle (every check machine has one) uses it.
        if std::path::Path::new("/etc/ssl/certs/ca-certificates.crt").exists() {
            assert_eq!(kind, SystemVerifier::SystemStore);
        }
    }
}

/// Under this machine's trust, a server certificate is refused when it is self-signed, or when it
/// chains to a root this machine does not hold (the test's own certificate authority). The same
/// self-signed certificate is refused under the test authority too.
#[test]
fn unknown_and_self_signed_certificates_are_refused() {
    let pki = pki("refused");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let url = "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.2/manifest.json";
    for (certificate, trust) in [
        (None, Trust::System),
        (Some("self-signed"), Trust::System),
        (Some("self-signed"), Trust::Only(pki.ca.clone())),
    ] {
        let mut step = json!({"response": ["HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]"]});
        if let Some(certificate) = certificate {
            step["certificate"] = json!(certificate);
        }
        let cancel = Cancel::default();
        let (port, seen) = serve(&runtime, &pki, &json!([step]), cancel.clone());
        let transport = HttpsTransport::with_settings(trust.clone(), Box::new(move || proxies(port, "")));
        let error = metadata_bytes(&transport, url, &cancel).unwrap_err();
        assert_eq!(error.code, "network_unavailable", "{certificate:?} {trust:?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(seen.lock().unwrap()[0]["tls"], json!("failed"), "{certificate:?} {trust:?}");
    }
    let _ = std::fs::remove_dir_all(&pki.folder);
}

/// The Windows registry proxy (`ProxyEnable`, `ProxyServer`) with its `ProxyOverride` list, read
/// as data so the test runs on every platform: an overridden host goes direct, any other through
/// the proxy, which then sees the `CONNECT`.
#[test]
fn the_registry_proxy_and_its_override_list_route_requests() {
    let pki = pki("registry");
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let steps = json!([{"response": ["HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n[]"]}]);
    let cancel = Cancel::default();
    let (port, seen) = serve(&runtime, &pki, &steps, cancel.clone());
    let registry = move || {
        let source = ProxySource {
            environment: Vec::new(),
            windows: true,
            registry: Some((1, format!("127.0.0.1:{port}"))),
        };
        SystemProxies::from_source(&source, Some((true, "<local>;*.githubusercontent.com".into())))
    };
    let proxies = registry();
    let through = |host: &str| proxies.route("https", host).unwrap().map(|route| route.url);
    assert_eq!(through("api.github.com"), Some(format!("http://127.0.0.1:{port}")));
    assert_eq!(through("release-assets.githubusercontent.com"), None);
    assert_eq!(through("localhost"), None);
    let transport = HttpsTransport::with_settings(Trust::Only(pki.ca.clone()), Box::new(registry));
    let url = "https://api.github.com/repos/pneuma-io/sylvia-gm/releases?per_page=30";
    assert_eq!(metadata_bytes(&transport, url, &cancel).unwrap(), b"[]");
    std::thread::sleep(std::time::Duration::from_millis(100));
    let first = seen.lock().unwrap()[0]["connect"].as_str().unwrap().to_owned();
    assert!(first.starts_with("CONNECT api.github.com:443 HTTP/1.1\r\n"), "{first}");
    let _ = std::fs::remove_dir_all(&pki.folder);
}

/// The real release service, through this machine's trust and proxies: the release index
/// answers with JSON (#638), and a small asset arrives through GitHub's redirect to
/// `release-assets.githubusercontent.com`, with its signed query, which must pass the exact-form
/// redirect rule. Opt in: `cargo test -p sylvia-owner --test transport_vectors -- --ignored`.
#[test]
#[ignore = "reaches github.com"]
fn the_real_release_service_answers_through_the_checked_redirects() {
    let transport = HttpsTransport::new();
    let cancel = Cancel::default();
    let index: J =
        serde_json::from_slice(&metadata_bytes(&transport, OFFICIAL_RELEASES, &cancel).unwrap()).unwrap();
    assert!(index
        .as_array()
        .is_some_and(|releases| releases.iter().any(|release| release["tag_name"] == "v0.4.1")));
    let asset = "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.1/SHA256SUMS.txt";
    let sums = metadata_bytes(&transport, asset, &cancel).unwrap();
    assert!(String::from_utf8(sums).unwrap().contains("sylvia-gm-0.4.1"));
}
