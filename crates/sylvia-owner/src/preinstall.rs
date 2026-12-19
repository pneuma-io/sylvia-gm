//! The owner's startup installs of the bundled packages, run after storage preparation and
//! before the owner reports ready. Each is idempotent: it installs only when no admitted
//! candidate already holds the bundled packages at their versions, so installed content and
//! same-version edits are kept.
//!
//! The bundled SRD's archive is built from the shipped files, the same bytes on every machine.
//! Re-validating its 14.5 MB runtime took most of a new profile's first start, so the owner
//! carries a pin: the SHA-256 of the archive the pin's test (and `cargo xtask srd-lite check`)
//! ran through the full validation. An archive that hashes to the pin is installed without
//! validating it again; any other archive is validated in full. Either way the install admits,
//! stages and publishes the same bytes, so the stored result is the same.

use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};
use sylvia_app::bundled_packages::{BundledPackages, BUNDLED_RIICHI_PACKAGES};
use sylvia_app::package_library::{install_package_archive, validate_admitted_package_runtimes};
use sylvia_app::package_runtime::{trust_validated_runtime_sha256, PACKAGE_RUNTIME_PATH};
use sylvia_domain::package_archive::{admit_package_archive, AdmittedPackageArchive};
use sylvia_domain::package_library::PackageCandidate;
use sylvia_store::{AuthorityStore, StoreResult};

/// `RIFT_RULESET_ID`: the bundled SRD's package id.
pub const SRD_PACKAGE_ID: &str = "sylvia.srd-lite.bg3";

/// The pin file, compiled in: the bundled SRD archive that passed the full validation, and its
/// runtime's hash. Only a build sets it; nothing on disk at run time does.
pub const SRD_PIN_PATH: &str = "crates/sylvia-owner/bundled-srd-validated.json";
const SRD_PIN_JSON: &str = include_str!("../bundled-srd-validated.json");

/// The bundled SRD archive whose full validation the pin records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrdPin {
    /// Always [`SRD_PACKAGE_ID`].
    pub package_id: String,
    /// The SRD package record's version.
    pub version: String,
    /// The SHA-256 of the whole archive, as `bundled_srd_archive()` builds it.
    pub archive_sha256: String,
    /// The SHA-256 of that archive's SRD runtime (`runtime/ruleset.yaml`), whose bytes passed the
    /// full validation. `None` in a pin an older `record` wrote: no runtime is then trusted.
    pub runtime_sha256: Option<String>,
}

impl SrdPin {
    /// The pin for `archive`, the bundled SRD at `version`, without a runtime hash.
    pub fn of(version: &str, archive: &[u8]) -> Self {
        Self {
            package_id: SRD_PACKAGE_ID.into(),
            version: version.into(),
            archive_sha256: sha256_hex(archive),
            runtime_sha256: None,
        }
    }

    /// This pin with the hash of `runtime`, the archive's SRD runtime ([`srd_runtime`]).
    pub fn with_runtime(self, runtime: &[u8]) -> Self {
        Self { runtime_sha256: Some(sha256_hex(runtime)), ..self }
    }

    /// Whether this pin names `archive`, the bundled SRD at `version`.
    pub fn names_archive(&self, version: &str, archive: &[u8]) -> bool {
        self.package_id == SRD_PACKAGE_ID
            && self.version == version
            && self.archive_sha256 == sha256_hex(archive)
    }

    /// The pin file's exact bytes, which `cargo xtask srd-lite record` writes too: these keys in
    /// this order (`runtime_sha256` only when there is one), two-space indent, lower-case hex, one
    /// final newline.
    pub fn to_json(&self) -> String {
        let text = |value: &str| serde_json::Value::String(value.to_owned()).to_string();
        let runtime = self
            .runtime_sha256
            .as_deref()
            .map(|runtime| format!(",\n  \"runtime_sha256\": {}", text(runtime)))
            .unwrap_or_default();
        format!(
            "{{\n  \"package_id\": {},\n  \"version\": {},\n  \"archive_sha256\": {}{runtime}\n}}\n",
            text(&self.package_id),
            text(&self.version),
            text(&self.archive_sha256)
        )
    }

    /// A pin file's text as a pin; `None` if it isn't one. A missing `runtime_sha256` is a pin
    /// without a runtime hash.
    pub fn from_json(text: &str) -> Option<Self> {
        let value: serde_json::Value = serde_json::from_str(text).ok()?;
        let field = |key: &str| value.get(key)?.as_str().map(str::to_owned);
        Some(Self {
            package_id: field("package_id")?,
            version: field("version")?,
            archive_sha256: field("archive_sha256")?,
            runtime_sha256: field("runtime_sha256"),
        })
    }
}

/// The compiled-in pin; `None` if the file cannot be read as one (then every install validates).
pub fn srd_pin() -> Option<SrdPin> {
    SrdPin::from_json(SRD_PIN_JSON)
}

/// The SRD runtime's bytes in an admitted archive; `None` without an SRD manifest or runtime, or
/// when the file can't be read.
pub fn srd_runtime(admitted: &AdmittedPackageArchive) -> Option<Vec<u8>> {
    let index = admitted.manifests.iter().position(|manifest| manifest.package_id == SRD_PACKAGE_ID)?;
    let runtime = admitted
        .files
        .iter()
        .find(|file| file.manifest == index && file.file.path() == PACKAGE_RUNTIME_PATH)?;
    admitted.read_file(runtime).ok()
}

/// How a bundled SRD install was validated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SrdValidation {
    /// The archive matched the pin, so its full validation was not repeated.
    Pinned,
    /// The archive was validated in full.
    Full,
}

/// A bundled SRD install that ran: how it was validated, and how long validating took.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SrdInstall {
    /// Pinned or full.
    pub validation: SrdValidation,
    /// The validation's duration (zero when pinned).
    pub validating: Duration,
}

fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn holds(candidate: &PackageCandidate, package_id: &str, version: &str) -> bool {
    candidate
        .package_lock()
        .entries()
        .iter()
        .any(|entry| entry.package_id() == package_id && entry.version() == version)
}

/// Installs the bundled SRD unless a candidate already holds it at the bundled version. `None`
/// when nothing was installed.
pub fn preinstall_bundled_srd(
    store: &mut AuthorityStore,
    bundled: &BundledPackages,
) -> StoreResult<Option<SrdInstall>> {
    preinstall_bundled_srd_with(store, bundled, srd_pin().as_ref())
}

/// [`preinstall_bundled_srd`] with an explicit pin (`None` validates in full).
pub fn preinstall_bundled_srd_with(
    store: &mut AuthorityStore,
    bundled: &BundledPackages,
    pin: Option<&SrdPin>,
) -> StoreResult<Option<SrdInstall>> {
    let version = bundled.bundled_srd_version()?;
    if store.package_candidates()?.iter().any(|candidate| holds(candidate, SRD_PACKAGE_ID, &version)) {
        return Ok(None);
    }
    let archive = bundled.bundled_srd_archive()?;
    let seed = sha256_hex(format!("{SRD_PACKAGE_ID}\0{version}").as_bytes());
    let install_id = format!("install-bundled-srd-{}", &seed[..24]);
    // `install_package_archive`'s admit, validate, stage and publish, with the validation
    // skipped only for the pinned archive.
    let admitted = admit_package_archive(&archive)?;
    let validating = Instant::now();
    let validation = if pin.is_some_and(|pin| pin.names_archive(&version, &archive)) {
        SrdValidation::Pinned
    } else {
        validate_admitted_package_runtimes(&admitted)?;
        SrdValidation::Full
    };
    let validating = validating.elapsed();
    store.stage_package_archive(&admitted, &install_id)?;
    store.publish_package_archive(&admitted, &install_id)?;
    Ok(Some(SrdInstall { validation, validating }))
}

/// Trusts the runtime hash in `pin` for execution parses
/// (`sylvia_app::package_runtime::trust_validated_runtime_sha256`): `cargo xtask srd-lite record`
/// wrote it from the bundled archive's SRD runtime after that runtime passed the full validation,
/// and `srd-lite check` fails the build when it differs from the bundled runtime's. A parse of
/// bytes with that hash then skips the acceptance checks. The pin is the compiled-in one
/// ([`srd_pin`]), so only a build can trust a runtime. Without a pin, with another package's, or
/// with no runtime hash (a pin an older `record` wrote), nothing is trusted and every parse is
/// checked in full. Returns whether a hash was trusted.
pub fn trust_pinned_srd_runtime(pin: Option<&SrdPin>) -> bool {
    let Some(pin) = pin.filter(|pin| pin.package_id == SRD_PACKAGE_ID) else { return false };
    pin.runtime_sha256.as_deref().is_some_and(trust_validated_runtime_sha256)
}

/// Adds the shipped Riichi closure once, unless one candidate already holds every package of it
/// at its version.
pub fn preinstall_bundled_riichi(store: &mut AuthorityStore, bundled: &BundledPackages) -> StoreResult<()> {
    let installed = store.package_candidates()?.iter().any(|candidate| {
        BUNDLED_RIICHI_PACKAGES.iter().all(|(package_id, version)| holds(candidate, package_id, version))
    });
    if installed {
        return Ok(());
    }
    let archive = bundled.bundled_riichi_archive()?;
    let digest = sha256_hex(&archive);
    install_package_archive(&*store, &archive, &format!("install-bundled-riichi-{}", &digest[..24]))?;
    Ok(())
}

/// The SRD, then Riichi.
pub fn preinstall_bundled(store: &mut AuthorityStore, bundled: &BundledPackages) -> StoreResult<()> {
    preinstall_bundled_srd(store, bundled)?;
    preinstall_bundled_riichi(store, bundled)
}
