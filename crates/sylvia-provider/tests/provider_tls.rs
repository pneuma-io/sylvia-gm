//! The model API connections' trust (#673): this machine's, as the downloads' (#627).
//!
//! Without `SSL_CERT_FILE` or `SSL_CERT_DIR`, a connection trusts this machine: the operating
//! system's verifier on Windows and macOS (every root installed on the machine, so antivirus that
//! scans HTTPS with its own root keeps working), and the system store on Linux. A local TLS
//! server with a self-signed certificate made here from a fixed, public, test-only seed is
//! refused under that trust, and accepted only when `SSL_CERT_FILE` names its certificate.

use sha2::{Digest, Sha256};
use std::sync::Arc;
use sylvia_provider::http::{HttpRequest, HttpTransport};
use sylvia_provider::net::{ClientSettings, NetworkTransport, TrustSource};
use sylvia_provider::proxy::ProxySource;
use sylvia_provider::tls::{system_verifier, SystemVerifier};
use sylvia_provider::types::TimeoutConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A TEST-ONLY Ed25519 key from a fixed, public seed. Never trust it.
fn test_key() -> rcgen::KeyPair {
    let seed = Sha256::digest(b"sylvia-test-only-provider-tls");
    let mut pkcs8 =
        vec![0x30, 0x2e, 0x02, 0x01, 0x00, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x04, 0x22, 0x04, 0x20];
    pkcs8.extend_from_slice(&seed);
    rcgen::KeyPair::try_from(pkcs8.as_slice()).expect("a valid Ed25519 PKCS#8 key")
}

/// A TLS server for `localhost` with a self-signed certificate, answering every request with
/// `200 OK`. Returns its port and the certificate's PEM.
async fn self_signed_server() -> (u16, String) {
    let key = test_key();
    let mut params = rcgen::CertificateParams::new(vec!["localhost".to_string()]).unwrap();
    params.not_before = rcgen::date_time_ymd(2026, 1, 1);
    params.not_after = rcgen::date_time_ymd(2036, 1, 1);
    let certificate = params.self_signed(&key).unwrap();
    let config =
        rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![certificate.der().clone()],
                rustls::pki_types::PrivateKeyDer::Pkcs8(key.serialize_der().into()),
            )
            .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((connection, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(connection).await else { return };
                let mut buffer = [0_u8; 4096];
                let _ = tls.read(&mut buffer).await;
                let _ = tls
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                    .await;
                let _ = tls.shutdown().await;
            });
        }
    });
    (port, certificate.pem())
}

fn transport(trust: TrustSource) -> NetworkTransport {
    NetworkTransport::new(ClientSettings {
        timeouts: TimeoutConfig::default(),
        proxies: ProxySource { environment: Vec::new(), windows: false, registry: None },
        trust,
        follow_redirects: false,
    })
    .expect("the client builds")
}

fn get(port: u16) -> HttpRequest {
    HttpRequest {
        method: "GET".into(),
        url: format!("https://localhost:{port}/v1/models"),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

#[test]
fn model_connections_trust_this_machine_by_default() {
    let unset = |name: &str| std::env::var_os(name).is_none_or(|value| value.is_empty());
    if unset("SSL_CERT_FILE") && unset("SSL_CERT_DIR") {
        assert_eq!(TrustSource::from_environment(), TrustSource::System);
    }
    if cfg!(any(windows, target_os = "macos")) {
        assert_eq!(system_verifier(), SystemVerifier::Platform);
    } else {
        assert!(matches!(system_verifier(), SystemVerifier::SystemStore | SystemVerifier::Bundled));
    }
}

#[tokio::test]
async fn a_self_signed_server_is_refused_unless_ssl_cert_file_names_it() {
    let (port, pem) = self_signed_server().await;
    let refused = transport(TrustSource::System).send(get(port)).await;
    assert!(refused.is_err(), "this machine's trust accepted a self-signed certificate");

    let folder = std::env::temp_dir().join(format!("sylvia-provider-tls-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("localhost.pem");
    std::fs::write(&file, pem).unwrap();
    let accepted = transport(TrustSource::File(file)).send(get(port)).await;
    let _ = std::fs::remove_dir_all(&folder);
    assert_eq!(accepted.expect("SSL_CERT_FILE trusts the named certificate").status, 200);
}

/// The real model API hosts answer through this machine's trust. No API key is sent, so each
/// answers with an HTTP error (401, 403 or 404); any HTTP answer means the TLS handshake passed
/// this machine's verifier. Opt in:
/// `cargo test -p sylvia-provider --test provider_tls -- --ignored`.
#[tokio::test]
#[ignore = "reaches the OpenAI, Anthropic and Gemini API hosts"]
async fn real_model_apis_answer_through_this_machines_trust() {
    let client = transport(TrustSource::System);
    for url in [
        "https://api.openai.com/v1/models",
        "https://api.anthropic.com/v1/models",
        "https://generativelanguage.googleapis.com/v1beta/models",
    ] {
        let request =
            HttpRequest { method: "GET".into(), url: url.into(), headers: Vec::new(), body: Vec::new() };
        let response = client.send(request).await.unwrap_or_else(|error| panic!("{url}: {error:?}"));
        assert!((100..600).contains(&response.status), "{url}: status {}", response.status);
        println!("{url}: HTTP {}", response.status);
    }
}
