//! The one TLS client configuration of every HTTPS connection Sylvia makes: the model API
//! connections ([`crate::net`]) and the downloads ([`crate::download`]: the desktop updater and
//! the dictation model).
//!
//! By default it trusts this machine ([`Roots::System`]):
//! - **Windows and macOS:** the operating system verifies each chain
//!   (`rustls-platform-verifier`), with its own chain building and every root installed on the
//!   machine. Antivirus that scans HTTPS with its own root keeps working.
//! - **Linux:** the system certificate store (`rustls-native-certs`), with the bundled webpki
//!   roots only when the system has none.
//!
//! [`Roots::Only`] trusts exactly the given certificates. The model connections use it when
//! `SSL_CERT_FILE` or `SSL_CERT_DIR` names them; tests use it for their own certificate authority.
//! Every configuration is TLS 1.2 or 1.3 on the ring provider, with ALPN `http/1.1`.

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use std::sync::Arc;

/// Which roots a configuration trusts.
#[derive(Debug, Clone)]
pub enum Roots {
    /// This machine's trust ([`system_verifier`] says which kind).
    System,
    /// Exactly these certificates (none: every handshake fails).
    Only(Vec<CertificateDer<'static>>),
}

/// The verifier [`Roots::System`] uses on this machine.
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

fn builder() -> Result<rustls::ConfigBuilder<rustls::ClientConfig, rustls::WantsVerifier>, String> {
    rustls::ClientConfig::builder_with_provider(crypto())
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .map_err(|error| error.to_string())
}

/// Which verifier [`Roots::System`] uses here.
pub fn system_verifier() -> SystemVerifier {
    system_config().map_or(SystemVerifier::Bundled, |(_, kind)| kind)
}

#[cfg(any(windows, target_os = "macos"))]
fn system_config() -> Result<(rustls::ClientConfig, SystemVerifier), String> {
    let verifier = rustls_platform_verifier::Verifier::new(crypto()).map_err(|error| error.to_string())?;
    let config =
        builder()?.dangerous().with_custom_certificate_verifier(Arc::new(verifier)).with_no_client_auth();
    Ok((config, SystemVerifier::Platform))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system_config() -> Result<(rustls::ClientConfig, SystemVerifier), String> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    let kind = if roots.is_empty() {
        roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        SystemVerifier::Bundled
    } else {
        SystemVerifier::SystemStore
    };
    Ok((builder()?.with_root_certificates(roots).with_no_client_auth(), kind))
}

/// The client configuration trusting `roots`.
pub fn client_config(roots: Roots) -> Result<rustls::ClientConfig, String> {
    let mut config = match roots {
        Roots::System => system_config()?.0,
        Roots::Only(certificates) => {
            let mut store = rustls::RootCertStore::empty();
            store.add_parsable_certificates(certificates);
            builder()?.with_root_certificates(store).with_no_client_auth()
        }
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(config)
}

/// The certificates of a PEM bundle; ones that don't parse are skipped.
pub fn pem_certificates(bytes: &[u8]) -> Vec<CertificateDer<'static>> {
    CertificateDer::pem_slice_iter(bytes).filter_map(Result::ok).collect()
}
