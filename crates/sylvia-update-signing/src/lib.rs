//! In-app update signing (#615): the release signing key's file, the trust list a build pins,
//! and signed update manifests. Maintainer tooling only: `cargo xtask` uses it to make the key and
//! sign a release, and the owner's tests use it to sign test releases. Nothing here ships, and
//! the shipped owner never depends on it (check.sh refuses a shipped graph that does).
//!
//! - **Signature:** Ed25519 over the canonical JSON (`sylvia_base::json::canonical_bytes`) of a
//!   manifest's `signed` object, base64 in the envelope `{"key_id", "signature", "signed"}`. That
//!   is the scheme the updater (`sylvia-owner`'s `desktop_update::manifest`) verifies.
//! - **Key id:** derived from the public key, never chosen: `sylvia-update-` and the first 16 hex
//!   digits of SHA-256 of the 32-byte key, so a trust-list row cannot pair a key with the wrong id.
//! - **Key file:** an encrypted PKCS#8 PEM (`ENCRYPTED PRIVATE KEY`; PBES2 with scrypt and
//!   AES-256-CBC), which OpenSSL also reads (`openssl pkey -in FILE`). The inner key is the
//!   version 1 form, the seed alone: OpenSSL 3.0 (Ubuntu 24.04) refuses the version 2 form that
//!   also carries the public key. An unencrypted key file is refused.
//! - **Trust list:** `crates/sylvia-owner/trusted-update-keys.json`, the keys a build accepts.

use ed25519_dalek::{Signer, SigningKey, Verifier, VerifyingKey};
use pkcs8::pkcs5::{pbes2, scrypt};
use pkcs8::{DecodePrivateKey, EncodePrivateKey, EncryptedPrivateKeyInfoRef, LineEnding, PrivateKeyInfoRef};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fmt;
use zeroize::Zeroizing;

/// A key file, passphrase, trust list or manifest that is not usable, with the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn error(text: impl Into<String>) -> Error {
    Error(text.into())
}

/// The prefix of every derived key id.
pub const KEY_ID_PREFIX: &str = "sylvia-update-";
/// The PEM label of a passphrase-protected PKCS#8 key.
pub const PEM_LABEL: &str = "ENCRYPTED PRIVATE KEY";
/// The shortest passphrase a new key file accepts, in characters.
pub const MIN_PASSPHRASE: usize = 12;
/// The one target in-app updates support.
pub const TARGET: &str = "windows-x86_64";
/// The two Windows distributions, each with its own manifest.
pub const DISTRIBUTIONS: [&str; 2] = ["installed", "portable"];
/// The updater's limit on release notes, in bytes.
pub const NOTES_LIMIT: usize = 64 * 1024;
/// The release download prefix the updater accepts.
pub const DOWNLOADS: &str = "https://github.com/pneuma-io/sylvia-gm/releases/download";
/// The most keys a trust list may hold (a rotation needs two).
pub const TRUST_LIMIT: usize = 8;

/// scrypt's cost for a new key file: N = 2^14, r = 8, p = 1 (16 MiB), scrypt's interactive
/// setting. N = 2^15 (`pkcs8`'s default) needs just over OpenSSL 3's default 32 MiB scrypt
/// limit, so `openssl pkey` refuses it; `openssl_reads_a_key_file` holds this.
const SCRYPT_LOG_N: u8 = 14;

/// `sylvia-update-` and the first 16 hex digits of SHA-256 of the public key.
pub fn key_id(public_key: &[u8; 32]) -> String {
    format!("{KEY_ID_PREFIX}{}", &hex::encode(Sha256::digest(public_key))[..16])
}

/// The release signing key, in memory only while a command needs it. It prints as its key id.
pub struct ReleaseKey {
    key: SigningKey,
}

impl fmt::Debug for ReleaseKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ReleaseKey({})", self.key_id())
    }
}

fn random<const N: usize>() -> Result<Zeroizing<[u8; N]>> {
    let mut bytes = Zeroizing::new([0u8; N]);
    getrandom::getrandom(bytes.as_mut())
        .map_err(|e| error(format!("The system random source failed: {e}")))?;
    Ok(bytes)
}

impl ReleaseKey {
    /// A new key from the operating system's random source.
    pub fn generate() -> Result<Self> {
        let seed = random::<32>()?;
        Ok(Self { key: SigningKey::from_bytes(&seed) })
    }

    /// A key from a fixed seed. Tests only: their keys are made inside the test, never committed.
    #[doc(hidden)]
    pub fn from_seed(seed: [u8; 32]) -> Self {
        Self { key: SigningKey::from_bytes(&seed) }
    }

    /// The 32-byte public key.
    pub fn public_key(&self) -> [u8; 32] {
        self.key.verifying_key().to_bytes()
    }

    /// The derived key id.
    pub fn key_id(&self) -> String {
        key_id(&self.public_key())
    }

    /// The trust-list row for this key.
    pub fn trusted(&self, added_in: &str) -> TrustedKey {
        TrustedKey { key_id: self.key_id(), public_key: self.public_key(), added_in: added_in.to_owned() }
    }

    /// The key as a passphrase-protected PEM file's text.
    pub fn to_encrypted_pem(&self, passphrase: &str) -> Result<Zeroizing<String>> {
        if passphrase.chars().count() < MIN_PASSPHRASE {
            return Err(error(format!("The passphrase must have at least {MIN_PASSPHRASE} characters")));
        }
        let failed = |e: &dyn fmt::Display| error(format!("The key file could not be encrypted: {e}"));
        let der = ed25519_dalek::pkcs8::KeypairBytes { secret_key: self.key.to_bytes(), public_key: None }
            .to_pkcs8_der()
            .map_err(|e| failed(&e))?;
        let info = PrivateKeyInfoRef::try_from(der.as_bytes()).map_err(|e| failed(&e))?;
        let salt = random::<16>()?;
        let iv = random::<16>()?;
        let cost = scrypt::Params::new(SCRYPT_LOG_N, 8, 1).map_err(|e| failed(&e))?;
        let parameters =
            pbes2::Parameters::generate_scrypt_aes256cbc(cost, salt.as_ref(), *iv).map_err(|e| failed(&e))?;
        let document = info.encrypt_with_params(parameters, passphrase.as_bytes()).map_err(|e| failed(&e))?;
        document.to_pem(PEM_LABEL, LineEnding::LF).map_err(|e| failed(&e))
    }

    /// The key from a passphrase-protected PEM file's text.
    pub fn from_encrypted_pem(text: &str, passphrase: &str) -> Result<Self> {
        let (label, document) = pkcs8::SecretDocument::from_pem(text)
            .map_err(|_| error("The key file is not a PEM private key file"))?;
        if label != PEM_LABEL {
            return Err(error(format!(
                "The key file is not passphrase-protected: its label is {label:?}, not {PEM_LABEL:?}"
            )));
        }
        let encrypted = EncryptedPrivateKeyInfoRef::try_from(document.as_bytes())
            .map_err(|_| error("The key file is damaged"))?;
        let plain = encrypted
            .decrypt(passphrase.as_bytes())
            .map_err(|_| error("The passphrase is wrong, or the key file is damaged"))?;
        let key = SigningKey::from_pkcs8_der(plain.as_bytes())
            .map_err(|_| error("The key file does not hold an Ed25519 key"))?;
        Ok(Self { key })
    }

    /// The Ed25519 signature of `message`.
    pub fn sign(&self, message: &[u8]) -> [u8; 64] {
        self.key.sign(message).to_bytes()
    }
}

/// One trusted key: a row of the trust list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustedKey {
    pub key_id: String,
    pub public_key: [u8; 32],
    pub added_in: String,
}

impl TrustedKey {
    /// The row as the trust list writes it, on one line.
    pub fn row(&self) -> String {
        format!(
            "{{\"key_id\": \"{}\", \"public_key\": \"{}\", \"added_in\": \"{}\"}}",
            self.key_id,
            hex::encode(self.public_key),
            self.added_in
        )
    }
}

/// A plain `X.Y.Z` version.
pub fn is_plain_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            !part.is_empty()
                && part.len() <= 9
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
}

fn exact_fields(object: &Map<String, Value>, fields: &[&str]) -> bool {
    object.len() == fields.len() && fields.iter().all(|field| object.contains_key(*field))
}

/// The trust list file: `{"format_version": 1, "keys": [{"key_id", "public_key", "added_in"}]}`,
/// each key a valid Ed25519 point under its derived id, no key twice, at most [`TRUST_LIMIT`].
pub fn parse_trust_list(raw: &[u8]) -> Result<Vec<TrustedKey>> {
    let invalid = |why: &str| error(format!("The update trust list is invalid: {why}"));
    let value: Value = serde_json::from_slice(raw).map_err(|e| invalid(&e.to_string()))?;
    let Value::Object(top) = &value else {
        return Err(invalid("not an object"));
    };
    if !exact_fields(top, &["format_version", "keys"]) || top["format_version"] != json!(1) {
        return Err(invalid("it needs exactly format_version 1 and keys"));
    }
    let Value::Array(rows) = &top["keys"] else {
        return Err(invalid("keys is not a list"));
    };
    if rows.len() > TRUST_LIMIT {
        return Err(invalid("too many keys"));
    }
    let mut keys: Vec<TrustedKey> = Vec::new();
    for row in rows {
        let Value::Object(row) = row else {
            return Err(invalid("a key row is not an object"));
        };
        if !exact_fields(row, &["key_id", "public_key", "added_in"]) {
            return Err(invalid("a key row needs exactly key_id, public_key and added_in"));
        }
        let (Value::String(id), Value::String(public), Value::String(added_in)) =
            (&row["key_id"], &row["public_key"], &row["added_in"])
        else {
            return Err(invalid("a key row's fields must be strings"));
        };
        if public.len() != 64 || !public.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return Err(invalid(&format!("{id}: public_key must be 64 lowercase hex digits")));
        }
        let public_key: [u8; 32] = hex::decode(public).expect("checked hex").try_into().expect("32 bytes");
        if VerifyingKey::from_bytes(&public_key).is_err() {
            return Err(invalid(&format!("{id}: public_key is not an Ed25519 key")));
        }
        if *id != key_id(&public_key) {
            return Err(invalid(&format!("{id}: the key id must be {}", key_id(&public_key))));
        }
        if !is_plain_version(added_in) {
            return Err(invalid(&format!("{id}: added_in must be a plain X.Y.Z version")));
        }
        if keys.iter().any(|key| key.public_key == public_key) {
            return Err(invalid(&format!("{id} is listed twice")));
        }
        keys.push(TrustedKey { key_id: id.clone(), public_key, added_in: added_in.clone() });
    }
    Ok(keys)
}

/// The trust list file's text for `keys`, one row per line.
pub fn trust_list_text(keys: &[TrustedKey]) -> String {
    if keys.is_empty() {
        return "{\n  \"format_version\": 1,\n  \"keys\": []\n}\n".to_owned();
    }
    let rows: Vec<String> = keys.iter().map(|key| format!("    {}", key.row())).collect();
    format!("{{\n  \"format_version\": 1,\n  \"keys\": [\n{}\n  ]\n}}\n", rows.join(",\n"))
}

/// One application file of a manifest's inventory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

impl FileRow {
    /// The row for a file's bytes.
    pub fn of(path: &str, raw: &[u8]) -> Self {
        Self { path: path.to_owned(), size: raw.len() as u64, sha256: hex::encode(Sha256::digest(raw)) }
    }
}

/// The facts both manifests of one release share.
#[derive(Debug, Clone)]
pub struct ReleaseFacts {
    pub version: String,
    pub channel: String,
    pub minimum_app_version: String,
    pub notes: String,
}

/// The public download address of a release file.
pub fn download_url(version: &str, public_name: &str) -> String {
    format!("{DOWNLOADS}/v{version}/{public_name}")
}

/// The public name of a release's manifest for one distribution, as the updater looks it up.
pub fn manifest_name(version: &str, distribution: &str) -> String {
    format!("sylvia-gm-{version}-{TARGET}-{distribution}-update.json")
}

/// The `signed` object of one distribution's manifest. `artifact` is the public file name of
/// the installer or the portable ZIP, with its bytes' size and SHA-256.
pub fn signed_body(
    facts: &ReleaseFacts,
    distribution: &str,
    artifact: &FileRow,
    files: &[FileRow],
) -> Result<Value> {
    if !DISTRIBUTIONS.contains(&distribution) {
        return Err(error(format!("{distribution:?} is not an update distribution")));
    }
    if facts.notes.len() > NOTES_LIMIT {
        return Err(error(format!(
            "The release notes are {} bytes; the updater takes at most {NOTES_LIMIT}",
            facts.notes.len()
        )));
    }
    let mut rows: Vec<&FileRow> = files.iter().collect();
    rows.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(json!({
        "format_version": 1,
        "version": facts.version,
        "owner_version": facts.version,
        "minimum_app_version": facts.minimum_app_version,
        "channel": facts.channel,
        "target": TARGET,
        "distribution": distribution,
        "notes": facts.notes,
        "artifact": {
            "url": download_url(&facts.version, &artifact.path),
            "size": artifact.size,
            "sha256": artifact.sha256,
        },
        "files": rows
            .iter()
            .map(|row| json!({"path": row.path, "size": row.size, "sha256": row.sha256}))
            .collect::<Vec<_>>(),
    }))
}

/// The bytes the signature covers.
pub fn signed_message(signed: &Value) -> Vec<u8> {
    sylvia_base::json::canonical_bytes(signed)
}

/// The envelope file's bytes: `signed`, signed by `key`, in canonical JSON and a newline.
pub fn sign_manifest(signed: &Value, key: &ReleaseKey) -> Vec<u8> {
    let signature = key.sign(&signed_message(signed));
    let envelope = json!({
        "key_id": key.key_id(),
        "signature": sylvia_base::b64::b64encode(&signature),
        "signed": signed,
    });
    let mut raw = sylvia_base::json::canonical_bytes(&envelope);
    raw.push(b'\n');
    raw
}

/// A signed manifest's key id and `signed` object, once its signature verifies under a key of
/// `trusted`. Only the envelope and the signature are checked here; the updater's own rules
/// check the rest.
pub fn open_manifest(raw: &[u8], trusted: &[TrustedKey]) -> Result<(String, Value)> {
    let value: Value =
        serde_json::from_slice(raw).map_err(|e| error(format!("The manifest is not JSON: {e}")))?;
    let Value::Object(envelope) = value else {
        return Err(error("The manifest is not an object"));
    };
    if !exact_fields(&envelope, &["key_id", "signature", "signed"]) {
        return Err(error("The manifest needs exactly key_id, signature and signed"));
    }
    let (Value::String(id), Value::String(encoded), Value::Object(_)) =
        (&envelope["key_id"], &envelope["signature"], &envelope["signed"])
    else {
        return Err(error("The manifest's key_id, signature or signed has the wrong type"));
    };
    let key = trusted.iter().find(|key| key.key_id == *id).ok_or_else(|| {
        error(format!("The manifest is signed by {id}, which the trust list does not hold"))
    })?;
    let signature: [u8; 64] = sylvia_base::b64::a2b_base64(encoded.as_bytes(), true)
        .ok()
        .and_then(|raw| raw.try_into().ok())
        .ok_or_else(|| error("The manifest's signature is malformed"))?;
    let verifying =
        VerifyingKey::from_bytes(&key.public_key).map_err(|_| error("A trusted key is invalid"))?;
    let signed = envelope["signed"].clone();
    verifying
        .verify(&signed_message(&signed), &ed25519_dalek::Signature::from_bytes(&signature))
        .map_err(|_| error(format!("The manifest's signature does not verify under {id}")))?;
    Ok((id.clone(), signed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_key(byte: u8) -> ReleaseKey {
        ReleaseKey::from_seed([byte; 32])
    }

    #[test]
    fn key_ids_are_derived_from_the_public_key() {
        let key = test_key(7);
        let id = key.key_id();
        assert!(id.starts_with(KEY_ID_PREFIX));
        assert_eq!(id.len(), KEY_ID_PREFIX.len() + 16);
        assert_eq!(id, key_id(&key.public_key()));
        assert_ne!(id, test_key(8).key_id());
        // The updater's key-id rule: 1 to 64 of [A-Za-z0-9_-].
        assert!(id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'));
    }

    #[test]
    fn a_key_file_round_trips_only_with_its_passphrase() {
        let key = ReleaseKey::generate().unwrap();
        let pem = key.to_encrypted_pem("correct horse battery").unwrap();
        assert!(pem.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----\n"));
        assert!(!pem.contains(&hex::encode(key.public_key())));
        let back = ReleaseKey::from_encrypted_pem(&pem, "correct horse battery").unwrap();
        assert_eq!(back.public_key(), key.public_key());
        let wrong = ReleaseKey::from_encrypted_pem(&pem, "correct horse battery!").unwrap_err();
        assert!(wrong.0.contains("passphrase is wrong"), "{wrong}");
        // Two files of the same key differ: fresh salt and IV each time.
        assert_ne!(*key.to_encrypted_pem("correct horse battery").unwrap(), *pem);
    }

    /// A key file written with pkcs8 0.10 (seed 7) opens, as the release key's file must.
    #[test]
    fn an_earlier_key_file_still_opens() {
        const EARLIER: &str = "-----BEGIN ENCRYPTED PRIVATE KEY-----
MIGbMFcGCSqGSIb3DQEFDTBKMCkGCSsGAQQB2kcECzAcBBANZtMZ0YHZp9jRtMrV
2uwUAgJAAAIBCAIBATAdBglghkgBZQMEASoEEHObLBl154V3Zmm0m7rPiLAEQLWA
RCRfPbh3U67S4q/6hEwguS7cSt5Rxu3RUZrG+TOK8zRIwo6pXjdCPLvkStV9tz+m
6k+XLfXWn4FRWFSkFGQ=
-----END ENCRYPTED PRIVATE KEY-----
";
        let key = ReleaseKey::from_encrypted_pem(EARLIER, "pkcs8 0.10 test passphrase").unwrap();
        assert_eq!(key.public_key(), test_key(7).public_key());
    }

    /// OpenSSL reads the key file, so the key outlives this tooling. Skipped where `openssl` is
    /// not installed.
    #[test]
    fn openssl_reads_a_key_file() {
        let Ok(found) = std::process::Command::new("openssl").arg("version").output() else {
            eprintln!("skipped: openssl is not installed");
            return;
        };
        assert!(found.status.success());
        let key = ReleaseKey::generate().unwrap();
        let folder = std::env::temp_dir()
            .join(format!("sylvia-update-signing-{}", hex::encode(*random::<8>().unwrap())));
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("key.pem");
        std::fs::write(&file, key.to_encrypted_pem("throwaway passphrase").unwrap().as_bytes()).unwrap();
        let output = std::process::Command::new("openssl")
            .args(["pkey", "-pubout", "-outform", "DER", "-passin", "pass:throwaway passphrase", "-in"])
            .arg(&file)
            .output()
            .unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        // An Ed25519 SubjectPublicKeyInfo ends with the 32-byte key.
        assert!(output.stdout.ends_with(&key.public_key()));
    }

    #[test]
    fn short_passphrases_and_plain_key_files_are_refused() {
        let key = test_key(1);
        assert!(key.to_encrypted_pem("eleven char").unwrap_err().0.contains("at least 12"));
        let plain = key.key.to_pkcs8_pem(LineEnding::LF).unwrap();
        let refused = ReleaseKey::from_encrypted_pem(&plain, "whatever passphrase").unwrap_err();
        assert!(refused.0.contains("not passphrase-protected"), "{refused}");
        assert!(ReleaseKey::from_encrypted_pem("not a key", "whatever passphrase").is_err());
    }

    #[test]
    fn trust_lists_parse_strictly() {
        let first = test_key(1).trusted("0.4.2");
        let second = test_key(2).trusted("0.5.0");
        let text = trust_list_text(&[first.clone(), second.clone()]);
        assert_eq!(parse_trust_list(text.as_bytes()).unwrap(), vec![first.clone(), second]);
        assert_eq!(parse_trust_list(trust_list_text(&[]).as_bytes()).unwrap(), vec![]);
        let refuse = |raw: String, why: &str| {
            let got = parse_trust_list(raw.as_bytes()).unwrap_err();
            assert!(got.0.contains(why), "{got} lacks {why}");
        };
        refuse(text.replace(&first.key_id, &test_key(3).key_id()), "the key id must be");
        refuse(trust_list_text(&[first.clone(), first.clone()]), "listed twice");
        refuse(text.replace("\"0.4.2\"", "\"0.4\""), "plain X.Y.Z");
        refuse(text.replace("\"format_version\": 1", "\"format_version\": 2"), "format_version 1");
        refuse(text.replace("\"added_in\"", "\"added\""), "exactly key_id");
        let upper = hex::encode(first.public_key).to_uppercase();
        refuse(text.replace(&hex::encode(first.public_key), &upper), "lowercase hex");
    }

    fn facts() -> ReleaseFacts {
        ReleaseFacts {
            version: "0.4.3".into(),
            channel: "alpha".into(),
            minimum_app_version: "0.4.2".into(),
            notes: "Notes.".into(),
        }
    }

    #[test]
    fn manifests_sign_and_open_under_a_trusted_key_only() {
        let key = test_key(5);
        let artifact = FileRow::of("sylvia-gm-0.4.3-windows-x86_64-portable.zip", b"zip");
        let files = [FileRow::of("b.txt", b"b"), FileRow::of("a.txt", b"a")];
        let body = signed_body(&facts(), "portable", &artifact, &files).unwrap();
        assert_eq!(body["files"][0]["path"], "a.txt");
        assert_eq!(
            body["artifact"]["url"],
            "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.4.3/sylvia-gm-0.4.3-windows-x86_64-portable.zip"
        );
        let raw = sign_manifest(&body, &key);
        let trusted = [key.trusted("0.4.2")];
        let (id, signed) = open_manifest(&raw, &trusted).unwrap();
        assert_eq!((id, signed), (key.key_id(), body.clone()));

        let other = [test_key(6).trusted("0.4.2")];
        assert!(open_manifest(&raw, &other).unwrap_err().0.contains("does not hold"));
        let tampered = String::from_utf8(raw.clone()).unwrap().replace("Notes.", "Notes!");
        assert!(open_manifest(tampered.as_bytes(), &trusted).unwrap_err().0.contains("does not verify"));
        // The same key id with another key's signature.
        let mut forged: Value = serde_json::from_slice(&sign_manifest(&body, &test_key(6))).unwrap();
        forged["key_id"] = json!(key.key_id());
        let forged = serde_json::to_vec(&forged).unwrap();
        assert!(open_manifest(&forged, &trusted).unwrap_err().0.contains("does not verify"));
    }

    #[test]
    fn oversized_notes_and_unknown_distributions_are_refused() {
        let artifact = FileRow::of("x-setup.exe", b"x");
        let mut long = facts();
        long.notes = "n".repeat(NOTES_LIMIT + 1);
        assert!(signed_body(&long, "installed", &artifact, &[]).unwrap_err().0.contains("at most"));
        assert!(signed_body(&facts(), "appimage", &artifact, &[]).is_err());
    }

    #[test]
    fn plain_versions() {
        assert!(is_plain_version("0.4.2") && is_plain_version("10.0.11"));
        assert!(!is_plain_version("0.4") && !is_plain_version("0.04.2") && !is_plain_version("0.4.2-alpha"));
    }
}
