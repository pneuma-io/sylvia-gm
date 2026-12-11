//! Shared pieces of the release build: versions, the release layout, archives and the portable
//! ZIP. The layout (format 4): the artifacts, LICENSE, licenses/dependency-notices.txt with its companions,
//! UNSIGNED.txt, release-manifest.json and SHA256SUMS.txt, every byte listed and nothing else
//! present.

use crate::fail;
use crate::util::{
    self, canonical_json, error, parse_json, read, read_json, read_text, regular_file, sha256, sha256_file,
    Context, Result,
};
use regex::Regex;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use sylvia_domain::package_archive::zipfile::{ZipArchive, ZIP_DEFLATED, ZIP_STORED};
use sylvia_domain::package_archive::zipfile_write::{ZipMember, ZipWriter};

pub(crate) const FORMAT_VERSION: u64 = 4;
pub(crate) const NOTICES_SOURCE: &str = "dependency-notices.txt";
pub(crate) const NOTICES_PATH: &str = "licenses/dependency-notices.txt";
/// The notice's companions: the Rust standard library's texts and the MPL-2.0 source.
pub(crate) const STDLIB_COMPANIONS: [&str; 4] = [
    "licenses/RUST-STDLIB-COPYRIGHT",
    "licenses/RUST-STDLIB-COPYRIGHT-library.html",
    "licenses/RUST-STDLIB-LICENSE-APACHE",
    "licenses/RUST-STDLIB-LICENSE-MIT",
];
pub(crate) const COVERED_COMPANIONS: [&str; 3] =
    ["licenses/COVERED-SOURCE.zip", "licenses/COVERED-SOURCE-MAP.json", "licenses/COVERED-SOURCE-README.md"];
pub(crate) const QUALIFICATION_STATES: [&str; 4] = ["pending", "passed", "failed", "not_available"];
pub(crate) const ZIP_TIME: (u16, u16, u16, u16, u16, u16) = (1980, 1, 1, 0, 0, 0);
const WINDOWS_RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Every companion, in their manifest order.
pub(crate) fn companions() -> Vec<&'static str> {
    STDLIB_COMPANIONS.iter().chain(COVERED_COMPANIONS.iter()).copied().collect()
}

fn version_pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:-alpha\.([1-9][0-9]*))?$").unwrap()
    })
}

// ---------------------------------------------------------------------------------------------
// Versions

/// The release version and channel every source declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    pub version: String,
    pub channel: String,
}

impl Version {
    #[cfg(test)]
    pub(crate) fn new(version: &str, channel: &str) -> Self {
        Self { version: version.into(), channel: channel.into() }
    }

    /// NSIS needs a numeric prerelease: X.Y.Z-alpha.N becomes X.Y.Z-N; X.Y.Z is unchanged.
    pub(crate) fn windows_installer(&self) -> String {
        let captures = version_pattern().captures(&self.version).expect("a checked version");
        let core = format!("{}.{}.{}", &captures[1], &captures[2], &captures[3]);
        match captures.get(4) {
            Some(number) => format!("{core}-{}", number.as_str()),
            None => core,
        }
    }

    pub(crate) fn tag(&self) -> String {
        format!("v{}", self.version)
    }
}

/// The `version = "..."` of a TOML table, read line by line (`[workspace.package]`, `[package]`).
fn toml_table_version(text: &str, table: &str) -> Option<String> {
    let mut inside = false;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            inside = trimmed == format!("[{table}]");
            continue;
        }
        if inside {
            if let Some(value) = toml_string(trimmed, "version") {
                return Some(value);
            }
        }
    }
    None
}

/// `key = "value"` on one line.
fn toml_string(line: &str, key: &str) -> Option<String> {
    let rest = line.strip_prefix(key)?.trim_start().strip_prefix('=')?.trim();
    let value = rest.strip_prefix('"')?.strip_suffix('"')?;
    Some(value.to_owned())
}

/// The versions of every `[[package]]` named `name` in a Cargo.lock.
fn lock_versions(text: &str, name: &str) -> Vec<String> {
    let mut found = Vec::new();
    for block in text.split("[[package]]").skip(1) {
        let mut package_name = None;
        let mut version = None;
        for line in block.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                break;
            }
            if let Some(value) = toml_string(line, "name") {
                package_name = Some(value);
            } else if let Some(value) = toml_string(line, "version") {
                version = Some(value);
            }
        }
        if package_name.as_deref() == Some(name) {
            found.push(version.unwrap_or_default());
        }
    }
    found
}

fn lock_version(root: &Path, lock: &str, name: &str) -> Result<String> {
    let found = lock_versions(&read_text(&root.join(lock))?, name);
    if found.len() != 1 {
        fail!("{lock} has no single {name} package");
    }
    Ok(found[0].clone())
}

fn declared_channel(root: &Path, path: &str, prefix: &str) -> Result<String> {
    let text = read_text(&root.join(path))?;
    let pattern = Regex::new(&format!(r#"(?m)^{}"([a-z0-9]+)";\r?$"#, regex::escape(prefix))).unwrap();
    let found: Vec<String> = pattern.captures_iter(&text).map(|c| c[1].to_owned()).collect();
    if found.len() != 1 {
        fail!("{path} must declare RELEASE_CHANNEL exactly once");
    }
    Ok(found[0].clone())
}

/// Every place the release version is stamped, by name, in the order they are reported.
pub(crate) fn version_sources(root: &Path) -> Result<Vec<(String, String)>> {
    let workspace = read_text(&root.join("Cargo.toml"))?;
    let host = read_text(&root.join("src-tauri/Cargo.toml"))?;
    let tauri = read_json(&root.join("src-tauri/tauri.conf.json"))?;
    let config = read_text(&root.join("config/config.yaml"))?;
    let pattern = Regex::new(r#"(?m)^  version: "([^"]*)"\r?$"#).unwrap();
    let config_versions: Vec<String> = pattern.captures_iter(&config).map(|c| c[1].to_owned()).collect();
    let mut sources = vec![
        (
            "Cargo.toml [workspace.package]".to_owned(),
            toml_table_version(&workspace, "workspace.package")
                .ok_or_else(|| error("Cargo.toml has no version"))?,
        ),
        (
            "src-tauri/Cargo.toml".to_owned(),
            toml_table_version(&host, "package")
                .ok_or_else(|| error("src-tauri/Cargo.toml has no version"))?,
        ),
        (
            "src-tauri/tauri.conf.json".to_owned(),
            tauri["version"].as_str().ok_or_else(|| error("tauri.conf.json has no version"))?.to_owned(),
        ),
        (
            "config/config.yaml app.version".to_owned(),
            if config_versions.len() == 1 { config_versions[0].clone() } else { String::new() },
        ),
        (
            "src-tauri/Cargo.lock sylvia-gm".to_owned(),
            lock_version(root, "src-tauri/Cargo.lock", "sylvia-gm")?,
        ),
    ];
    for name in ["sylvia-owner", "sylvia-base", "sylvia-provider", "sylvia-app"] {
        sources.push((format!("Cargo.lock {name}"), lock_version(root, "Cargo.lock", name)?));
    }
    Ok(sources)
}

/// The one version and channel every source agrees on.
pub(crate) fn release_version(root: &Path) -> Result<Version> {
    let sources = version_sources(root)?;
    let values: BTreeSet<&String> = sources.iter().map(|(_, value)| value).collect();
    if values.len() != 1 {
        let detail: Vec<String> = sources.iter().map(|(name, value)| format!("{name}={value}")).collect();
        fail!("Release version sources disagree: {}", detail.join(", "));
    }
    let version = (*values.iter().next().unwrap()).clone();
    let host = declared_channel(root, "src-tauri/src/lib.rs", "const RELEASE_CHANNEL: &str = ")?;
    let owner = declared_channel(
        root,
        "crates/sylvia-owner/src/desktop_update/manifest.rs",
        "pub const RELEASE_CHANNEL: &str = ",
    )?;
    if host != owner {
        fail!("The desktop host and the owner declare different release channels");
    }
    let Some(captures) = version_pattern().captures(&version) else {
        fail!("Release version {version:?} is not X.Y.Z or X.Y.Z-alpha.N");
    };
    if captures.get(4).is_some() && host != "alpha" {
        fail!("A version's prerelease part must match the declared channel");
    }
    Ok(Version { version, channel: host })
}

// ---------------------------------------------------------------------------------------------
// Bytes, names and archives

/// `<sha256>  <name>` lines in case-insensitive name order, LF endings.
pub(crate) fn checksums(directory: &Path, names: &[String]) -> Result<Vec<u8>> {
    let mut names = names.to_vec();
    util::sort_casefold(&mut names);
    let mut lines = Vec::new();
    for name in &names {
        lines.push(format!("{}  {name}", sha256_file(&directory.join(name))?));
    }
    Ok((lines.join("\n") + "\n").into_bytes())
}

/// A file name every platform can hold.
pub(crate) fn safe_leaf(name: &str) -> Result<&str> {
    let stem = name.split('.').next().unwrap_or_default().to_uppercase();
    if name.is_empty()
        || name.chars().count() > 180
        || name.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || name.chars().any(|c| (c as u32) < 32)
        || name.ends_with(' ')
        || name.ends_with('.')
        || WINDOWS_RESERVED.contains(&stem.as_str())
    {
        fail!("{name:?} is not a portable file name");
    }
    Ok(name)
}

/// A relative archive path with no way out of its folder.
pub(crate) fn safe_member(name: &str) -> Result<&str> {
    let parts: Vec<&str> = name.split('/').collect();
    if name.is_empty() || name.contains('\\') || name.starts_with('/') || parts.contains(&"..") {
        fail!("{name:?} is not a safe archive path");
    }
    // `str(PurePosixPath(name)) != name`: an empty or "." part, or a trailing slash.
    if parts.iter().any(|part| part.is_empty() || *part == ".") {
        fail!("{name:?} is not a safe archive path");
    }
    for part in parts {
        safe_leaf(part)?;
    }
    Ok(name)
}

/// A deterministic ZIP: sorted names, fixed times, DEFLATE, no folders, POSIX modes.
pub(crate) fn zip_bytes(
    members: &BTreeMap<String, Vec<u8>>,
    executable: &BTreeSet<String>,
) -> Result<Vec<u8>> {
    let mut writer = ZipWriter::new();
    for (name, raw) in members {
        safe_member(name)?;
        let mode: u32 = if executable.contains(name) { 0o100755 } else { 0o100644 };
        let member = ZipMember {
            filename: name.clone(),
            date_time: ZIP_TIME,
            compress_type: ZIP_DEFLATED,
            create_system: 3,
            external_attr: mode << 16,
        };
        writer.writestr(member, raw).map_err(|e| error(format!("{name}: {}", e.message())))?;
    }
    Ok(writer.finish())
}

/// [`zip_bytes`] with every member stored, not deflated (the covered-source archive).
pub(crate) fn stored_zip_bytes(members: &BTreeMap<String, Vec<u8>>) -> Result<Vec<u8>> {
    let mut writer = ZipWriter::new();
    for (name, raw) in members {
        let member = ZipMember {
            filename: name.clone(),
            date_time: ZIP_TIME,
            compress_type: ZIP_STORED,
            create_system: 3,
            external_attr: 0o100644 << 16,
        };
        writer.writestr(member, raw).map_err(|e| error(format!("{name}: {}", e.message())))?;
    }
    Ok(writer.finish())
}

/// Writes [`zip_bytes`] to a new file.
pub(crate) fn write_zip(
    output: &Path,
    members: &BTreeMap<String, Vec<u8>>,
    executable: &BTreeSet<String>,
) -> Result<()> {
    util::write_new(output, &zip_bytes(members, executable)?)
}

/// Every member of an archive, with its name as written (no safety check).
pub(crate) fn zip_members(raw: &[u8], label: &str) -> Result<Vec<(String, Vec<u8>)>> {
    let archive = ZipArchive::open(raw).map_err(|e| error(format!("{label}: {}", e.message())))?;
    let mut out = Vec::new();
    for info in archive.infos() {
        if info.is_dir() {
            continue;
        }
        if info.compress_type == ZIP_BZIP2 {
            out.push((info.filename.clone(), bzip2_member(raw, info, label)?));
            continue;
        }
        let mut data = Vec::with_capacity(info.file_size as usize);
        archive
            .read_chunks(info, 1 << 20, |chunk| -> std::result::Result<(), ()> {
                data.extend_from_slice(chunk);
                Ok(())
            })
            .map_err(|e| match e {
                sylvia_domain::package_archive::zipfile::ReadError::Zip(e) => {
                    error(format!("{label} fails its CRC check: {}", e.message()))
                }
                sylvia_domain::package_archive::zipfile::ReadError::Caller(()) => error(label.to_owned()),
            })?;
        out.push((info.filename.clone(), data));
    }
    Ok(out)
}

/// bzip2 compression: the package archive reader refuses it, but the tools that scan or open
/// release archives read it.
const ZIP_BZIP2: u16 = 12;

/// A bzip2 member's bytes, from its local header, with its CRC-32 checked.
fn bzip2_member(
    raw: &[u8],
    info: &sylvia_domain::package_archive::zipfile::ZipInfo,
    label: &str,
) -> Result<Vec<u8>> {
    let start =
        usize::try_from(info.header_offset).map_err(|_| error(format!("{label}: bad member offset")))?;
    let header =
        raw.get(start..start + 30).ok_or_else(|| error(format!("{label}: truncated member header")))?;
    if &header[..4] != b"PK\x03\x04" {
        fail!("{label}: bad member header");
    }
    let name = u16::from_le_bytes([header[26], header[27]]) as usize;
    let extra = u16::from_le_bytes([header[28], header[29]]) as usize;
    let begin = start + 30 + name + extra;
    let compressed = raw
        .get(begin..begin + info.compress_size as usize)
        .ok_or_else(|| error(format!("{label}: truncated member data")))?;
    let data = crate::bzip2::decompress(compressed).map_err(|e| error(format!("{label}: {e}")))?;
    let mut crc = flate2::Crc::new();
    crc.update(&data);
    if crc.sum() != info.crc || data.len() as u64 != info.file_size {
        fail!("{label} fails its CRC check: {}", info.filename);
    }
    Ok(data)
}

/// Every member, refusing duplicates, unsafe paths and CRC errors.
pub(crate) fn read_zip_bytes(raw: &[u8], label: &str) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for (name, data) in zip_members(raw, label)? {
        safe_member(&name)?;
        if files.insert(name, data).is_some() {
            fail!("{label} repeats a member");
        }
    }
    Ok(files)
}

pub(crate) fn read_zip(path: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let label = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    read_zip_bytes(&read(path)?, &label)
}

// ---------------------------------------------------------------------------------------------
// Source identity

pub(crate) fn require_clean_tree(root: &Path) -> Result<()> {
    if !util::git(root, &["status", "--porcelain=v1", "--untracked-files=all"])?.trim().is_empty() {
        fail!("Release builds need a clean committed checkout");
    }
    Ok(())
}

/// The commit, its tree and its committer time in UTC (`%cI` turned into `...Z`).
pub(crate) fn provenance(root: &Path) -> Result<Value> {
    let stamp = util::git(root, &["show", "-s", "--format=%ct", "HEAD"])?;
    let seconds: i64 = stamp.trim().parse().map_err(|_| error("git gave no commit time"))?;
    Ok(json!({
        "source_commit": util::git(root, &["rev-parse", "HEAD"])?.trim(),
        "source_tree": util::git(root, &["rev-parse", "HEAD^{tree}"])?.trim(),
        "source_timestamp_utc": utc_stamp(seconds),
    }))
}

/// `YYYY-MM-DDTHH:MM:SSZ` for Unix seconds.
pub(crate) fn utc_stamp(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    // Howard Hinnant's civil-from-days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rest / 3600, rest % 3600 / 60, rest % 60)
}

/// SHA-256 of every tracked file, which must equal what git stores (`* -text`).
pub(crate) fn source_inputs(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut inputs = BTreeMap::new();
    for relative in util::git(root, &["ls-files", "-z"])?.split('\0').filter(|s| !s.is_empty()) {
        let path = regular_file(&root.join(relative), relative)?;
        inputs.insert(relative.to_owned(), sha256_file(&path)?);
    }
    if inputs.is_empty() {
        fail!("The source has no tracked files");
    }
    Ok(inputs)
}

/// The covered-source archive of the whole repository at HEAD, from the checkout's bytes.
pub(crate) fn source_zip(root: &Path, output: &Path) -> Result<Value> {
    require_clean_tree(root)?;
    let mut members = BTreeMap::new();
    let mut executable = BTreeSet::new();
    for row in util::git(root, &["ls-tree", "-r", "-z", "HEAD"])?.split('\0').filter(|s| !s.is_empty()) {
        let (meta, name) = row.split_once('\t').ok_or_else(|| error("git ls-tree gave an odd row"))?;
        let fields: Vec<&str> = meta.split_whitespace().collect();
        if fields.len() != 3 || fields[1] != "blob" || !["100644", "100755"].contains(&fields[0]) {
            fail!("{name} is not a regular file in git");
        }
        members.insert(name.to_owned(), read(&root.join(name))?);
        if fields[0] == "100755" {
            executable.insert(name.to_owned());
        }
    }
    let count = members.len();
    write_zip(output, &members, &executable)?;
    Ok(json!({
        "entries": count,
        "sha256": sha256_file(output)?,
        "size_bytes": std::fs::metadata(output).context(output.display())?.len(),
    }))
}

// ---------------------------------------------------------------------------------------------
// The release layout

#[derive(Debug, Clone)]
pub(crate) struct Platform {
    pub name: &'static str,
    pub format_id: &'static str,
    pub artifact_suffix: &'static [(&'static str, &'static str)],
    pub required_kinds: &'static [&'static str],
    pub qualification_keys: &'static [&'static str],
    pub toolchain_keys: &'static [&'static str],
    pub disclosure: &'static str,
    pub bundled_notices: Option<&'static str>,
    pub executable_kinds: &'static [&'static str],
}

pub(crate) const TOOLCHAIN_KEYS: [&str; 3] = ["cargo", "rustc", "tauri_cli"];

pub(crate) const WINDOWS: Platform = Platform {
    name: "windows",
    format_id: "sylvia-gm-windows-release-manifest",
    artifact_suffix: &[("nsis-installer", ".exe"), ("portable-exe-zip", ".zip")],
    required_kinds: &["nsis-installer", "portable-exe-zip"],
    qualification_keys: &["windows_10", "windows_11"],
    toolchain_keys: &TOOLCHAIN_KEYS,
    disclosure: "This Sylvia GM Alpha prerelease is unsigned. Windows may show an unfamiliar-publisher \
warning. Verify the installer SHA-256 against release-manifest.json or SHA256SUMS.txt \
before running it.",
    bundled_notices: None,
    executable_kinds: &[],
};

pub(crate) const LINUX: Platform = Platform {
    name: "linux",
    format_id: "sylvia-gm-linux-release-manifest",
    artifact_suffix: &[("appimage", ".appimage")],
    required_kinds: &["appimage"],
    qualification_keys: &["ubuntu_22_04", "ubuntu_24_04"],
    toolchain_keys: &[
        "cargo",
        "rustc",
        "tauri_cli",
        "appimage_tools_sha256",
        "appimage_tools_source",
        "build_system",
        "glibc",
    ],
    disclosure: "This Sylvia GM Alpha prerelease is unsigned. Verify the AppImage SHA-256 against \
release-manifest.json or SHA256SUMS.txt before running it.",
    bundled_notices: Some("licenses/LINUX-BUNDLED-LIBRARIES.txt"),
    executable_kinds: &["appimage"],
};

pub(crate) fn platform(name: &str) -> Result<&'static Platform> {
    match name {
        "windows" => Ok(&WINDOWS),
        "linux" => Ok(&LINUX),
        other => fail!("unknown platform {other}"),
    }
}

impl Platform {
    pub(crate) fn product(&self, version: &Version) -> Value {
        let mut product = json!({
            "architecture": "x86_64",
            "channel": version.channel,
            "name": "Sylvia GM",
            "platform": self.name,
            "version": version.version,
        });
        if self.name == "windows" {
            product["windows_installer_version"] = json!(version.windows_installer());
        }
        product
    }

    pub(crate) fn signing(&self) -> Value {
        json!({"disclosure": self.disclosure, "status": "unsigned"})
    }

    fn suffix(&self, kind: &str) -> Option<&'static str> {
        self.artifact_suffix.iter().find(|(k, _)| *k == kind).map(|(_, s)| *s)
    }
}

fn key_set(map: &Map<String, Value>) -> BTreeSet<String> {
    map.keys().cloned().collect()
}

fn str_set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|s| (*s).to_owned()).collect()
}

/// licenses/dependency-notices.txt and its companions, checked against each other.
pub(crate) fn notice_files(root: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    files.insert(NOTICES_PATH.to_owned(), read(&regular_file(&root.join(NOTICES_SOURCE), NOTICES_SOURCE)?)?);
    for name in companions() {
        files.insert(name.to_owned(), read(&regular_file(&root.join(name), name)?)?);
    }
    check_notice_files(&files)?;
    Ok(files)
}

/// The notice claims the covered source, and the source archive matches its maps.
pub(crate) fn check_notice_files(files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    let get = |name: &str| files.get(name).ok_or_else(|| error(format!("{name} is missing")));
    let notices =
        String::from_utf8(get(NOTICES_PATH)?.clone()).map_err(|_| error("notices are not UTF-8"))?;
    if !notices.contains("licenses/COVERED-SOURCE.zip") || notices.trim().is_empty() {
        fail!("The dependency notices do not name the covered-source archive");
    }
    let source_map = parse_json(get("licenses/COVERED-SOURCE-MAP.json")?, "COVERED-SOURCE-MAP.json")?;
    let blob = get("licenses/COVERED-SOURCE.zip")?;
    if source_map.get("archive") != Some(&json!({"size_bytes": blob.len(), "sha256": sha256(blob)})) {
        fail!("COVERED-SOURCE.zip does not match COVERED-SOURCE-MAP.json");
    }
    let mut archive: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for (name, data) in zip_members(blob, "COVERED-SOURCE.zip")? {
        archive.insert(name, data);
    }
    let inner_raw =
        archive.get("SOURCE-MAP.json").ok_or_else(|| error("COVERED-SOURCE.zip has no SOURCE-MAP.json"))?;
    let inner = parse_json(inner_raw, "SOURCE-MAP.json")?;
    if archive.get("README.md") != Some(get("licenses/COVERED-SOURCE-README.md")?) {
        fail!("COVERED-SOURCE.zip carries a different README");
    }
    let rows =
        inner["source_files"].as_array().ok_or_else(|| error("SOURCE-MAP.json has no source_files"))?;
    let mut listed: BTreeSet<String> =
        rows.iter().filter_map(|row| row["path"].as_str().map(str::to_owned)).collect();
    listed.insert("README.md".into());
    listed.insert("SOURCE-MAP.json".into());
    if archive.keys().cloned().collect::<BTreeSet<_>>() != listed {
        fail!("COVERED-SOURCE.zip holds files its map does not list");
    }
    for row in rows {
        let path = row["path"].as_str().unwrap_or_default();
        let raw = &archive[path];
        if json!(raw.len()) != row["size_bytes"] || json!(sha256(raw)) != row["sha256"] {
            fail!("COVERED-SOURCE.zip {path} does not match its map");
        }
    }
    let mut outer = source_map.as_object().cloned().unwrap_or_default();
    outer.remove("archive");
    outer.remove("recipient_readme");
    if Value::Object(outer) != inner {
        fail!("COVERED-SOURCE-MAP.json and the archive's own map differ");
    }
    Ok(())
}

fn record(directory: &Path, name: &str) -> Result<Value> {
    let path = directory.join(name);
    Ok(json!({
        "path": name,
        "sha256": sha256_file(&path)?,
        "size_bytes": std::fs::metadata(&path).context(path.display())?.len(),
    }))
}

/// What a release folder is assembled from.
pub(crate) struct LayoutInputs<'a> {
    pub output: &'a Path,
    pub platform: &'static Platform,
    pub version: &'a Version,
    pub artifacts: Vec<(PathBuf, &'static str)>,
    pub source: &'a Value,
    pub toolchain: &'a BTreeMap<String, String>,
    pub qualification: &'a BTreeMap<String, String>,
    pub notices: &'a BTreeMap<String, Vec<u8>>,
    pub license_bytes: &'a [u8],
    pub bundled_notices: Option<&'a [u8]>,
}

/// Write one canonical unsigned release folder atomically, then verify it.
pub(crate) fn assemble_layout(inputs: LayoutInputs<'_>) -> Result<Value> {
    let platform = inputs.platform;
    if inputs.bundled_notices.is_some() != platform.bundled_notices.is_some() {
        fail!("Bundled library notices are required on Linux and refused on Windows");
    }
    let kinds: Vec<&str> = inputs.artifacts.iter().map(|(_, kind)| *kind).collect();
    let kind_set: BTreeSet<String> = kinds.iter().map(|k| (*k).to_owned()).collect();
    if kind_set.len() != kinds.len() || kind_set != str_set(platform.required_kinds) {
        fail!("A {} release needs exactly: {:?}", platform.name, platform.required_kinds);
    }
    if inputs.toolchain.keys().cloned().collect::<BTreeSet<_>>() != str_set(platform.toolchain_keys)
        || inputs.qualification.keys().cloned().collect::<BTreeSet<_>>()
            != str_set(platform.qualification_keys)
    {
        fail!("Release toolchain or qualification fields are incomplete or unknown");
    }
    if inputs.qualification.values().any(|state| !QUALIFICATION_STATES.contains(&state.as_str())) {
        fail!("Release qualification state is invalid");
    }
    check_notice_files(inputs.notices)?;
    let output = util::absolute(inputs.output);
    safe_leaf(&output.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())?;
    if output.exists() {
        fail!("{} already exists", output.display());
    }
    let parent = output.parent().ok_or_else(|| error("the output has no parent folder"))?;
    let name = output.file_name().unwrap().to_string_lossy().into_owned();
    let staging = util::temporary_folder(parent, &format!(".{name}-"))?;
    let assembled = (|| -> Result<Value> {
        let mut artifacts = inputs.artifacts.clone();
        artifacts
            .sort_by_cached_key(|(path, _)| util::casefold(&path.file_name().unwrap().to_string_lossy()));
        let mut records = Vec::new();
        for (path, kind) in &artifacts {
            let source_path = regular_file(path, &format!("{kind} artifact"))?;
            let name = source_path.file_name().unwrap().to_string_lossy().into_owned();
            safe_leaf(&name)?;
            let suffix = std::path::Path::new(&name)
                .extension()
                .map(|e| format!(".{}", util::casefold(&e.to_string_lossy())))
                .unwrap_or_default();
            if Some(suffix.as_str()) != platform.suffix(kind) {
                fail!("{name} does not have the extension of a {kind}");
            }
            std::fs::copy(&source_path, staging.join(&name)).context(&name)?;
            if platform.executable_kinds.contains(kind) {
                util::set_mode(&staging.join(&name), 0o755)?;
            }
            records.push(json!({
                "kind": kind,
                "name": name,
                "sha256": sha256_file(&staging.join(&name))?,
                "size_bytes": std::fs::metadata(staging.join(&name)).context(&name)?.len(),
            }));
        }
        util::write(&staging.join("LICENSE"), inputs.license_bytes)?;
        std::fs::create_dir(staging.join("licenses")).context("licenses")?;
        for (name, raw) in inputs.notices {
            util::write(&staging.join(name), raw)?;
        }
        if let (Some(raw), Some(path)) = (inputs.bundled_notices, platform.bundled_notices) {
            util::write(&staging.join(path), raw)?;
        }
        util::write(&staging.join("UNSIGNED.txt"), format!("{}\n", platform.disclosure))?;
        let mut dependency = record(&staging, NOTICES_PATH)?;
        dependency["companions"] =
            Value::Array(companions().into_iter().map(|name| record(&staging, name)).collect::<Result<_>>()?);
        let mut manifest = json!({
            "artifacts": records,
            "dependency_notices": dependency,
            "format_id": platform.format_id,
            "format_version": FORMAT_VERSION,
            "product": platform.product(inputs.version),
            "provenance": inputs.source,
            "qualification": inputs.qualification,
            "signing": platform.signing(),
            "toolchain": inputs.toolchain,
        });
        if let Some(path) = platform.bundled_notices {
            manifest["bundled_library_notices"] = record(&staging, path)?;
        }
        util::write(&staging.join("release-manifest.json"), canonical_json(&manifest))?;
        let listed: Vec<String> =
            layout_names(&manifest, platform).into_iter().filter(|n| n != "SHA256SUMS.txt").collect();
        util::write(&staging.join("SHA256SUMS.txt"), checksums(&staging, &listed)?)?;
        std::fs::rename(&staging, &output).context(output.display())?;
        Ok(manifest)
    })();
    let manifest = match assembled {
        Ok(manifest) => manifest,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(e);
        }
    };
    // Compare as stored: the manifest was written canonically, so read it back the same way.
    if util::sorted(&verify_layout(&output, platform, inputs.version)?) != util::sorted(&manifest) {
        fail!("The assembled release did not verify");
    }
    Ok(manifest)
}

pub(crate) fn layout_names(manifest: &Value, platform: &Platform) -> BTreeSet<String> {
    let mut names: BTreeSet<String> =
        ["LICENSE", "SHA256SUMS.txt", "UNSIGNED.txt", "release-manifest.json", NOTICES_PATH]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
    names.extend(companions().iter().map(|s| (*s).to_owned()));
    for record in manifest["artifacts"].as_array().into_iter().flatten() {
        if let Some(name) = record["name"].as_str() {
            names.insert(name.to_owned());
        }
    }
    if let Some(path) = platform.bundled_notices {
        names.insert(path.to_owned());
    }
    names
}

fn is_git_id(value: &Value) -> bool {
    value.as_str().is_some_and(|s| util::is_hex(s, 40))
}

fn is_utc(value: &Value) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN
        .get_or_init(|| Regex::new(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$").unwrap());
    value.as_str().is_some_and(|s| pattern.is_match(s))
}

/// Check every declared byte, and that nothing undeclared is present.
pub(crate) fn verify_layout(directory: &Path, platform: &Platform, version: &Version) -> Result<Value> {
    let directory = std::fs::canonicalize(directory).context(directory.display())?;
    let raw = read(&directory.join("release-manifest.json"))?;
    let manifest = parse_json(&raw, "release-manifest.json")?;
    if raw != canonical_json(&manifest) {
        fail!("release-manifest.json is not canonical");
    }
    let object = manifest.as_object().ok_or_else(|| error("release-manifest.json is not an object"))?;
    let mut expected_keys = str_set(&[
        "artifacts",
        "dependency_notices",
        "format_id",
        "format_version",
        "product",
        "provenance",
        "qualification",
        "signing",
        "toolchain",
    ]);
    if platform.bundled_notices.is_some() {
        expected_keys.insert("bundled_library_notices".into());
    }
    if key_set(object) != expected_keys {
        fail!("release-manifest.json fields are incomplete or unknown");
    }
    if manifest["format_id"] != json!(platform.format_id)
        || manifest["format_version"] != json!(FORMAT_VERSION)
    {
        fail!("Not a format {FORMAT_VERSION} {} release", platform.name);
    }
    if util::sorted(&manifest["product"]) != util::sorted(&platform.product(version)) {
        fail!("The release's product record does not match this source's version");
    }
    if util::sorted(&manifest["signing"]) != util::sorted(&platform.signing()) {
        fail!("The unsigned disclosure is not the expected text");
    }
    let source = manifest["provenance"].as_object().cloned().unwrap_or_default();
    if key_set(&source) != str_set(&["source_commit", "source_tree", "source_timestamp_utc"])
        || !is_git_id(&source["source_commit"])
        || !is_git_id(&source["source_tree"])
        || !is_utc(&source["source_timestamp_utc"])
    {
        fail!("The release's source identity is invalid");
    }
    let toolchain = manifest["toolchain"].as_object().cloned().unwrap_or_default();
    let qualification = manifest["qualification"].as_object().cloned().unwrap_or_default();
    if key_set(&toolchain) != str_set(platform.toolchain_keys)
        || key_set(&qualification) != str_set(platform.qualification_keys)
    {
        fail!("The release's toolchain or qualification fields are wrong");
    }
    if qualification.values().any(|state| !state.as_str().is_some_and(|s| QUALIFICATION_STATES.contains(&s)))
    {
        fail!("The release's qualification state is invalid");
    }
    let records = manifest["artifacts"].as_array().cloned().unwrap_or_default();
    let names: Vec<String> =
        records.iter().map(|r| r["name"].as_str().unwrap_or_default().to_owned()).collect();
    let mut sorted_names = names.clone();
    util::sort_casefold(&mut sorted_names);
    if names != sorted_names {
        fail!("Artifact records are not sorted");
    }
    let kinds: BTreeSet<String> =
        records.iter().map(|r| r["kind"].as_str().unwrap_or_default().to_owned()).collect();
    if kinds != str_set(platform.required_kinds) || records.len() != platform.required_kinds.len() {
        fail!("A {} release needs exactly: {:?}", platform.name, platform.required_kinds);
    }
    let notices = &manifest["dependency_notices"];
    let mut declared: Vec<Value> = records.clone();
    declared.push(notices.clone());
    declared.extend(notices["companions"].as_array().cloned().unwrap_or_default());
    if platform.bundled_notices.is_some() {
        declared.push(manifest["bundled_library_notices"].clone());
    }
    for record in &declared {
        let name = record["name"].as_str().or_else(|| record["path"].as_str()).unwrap_or_default();
        let path = directory.join(name);
        let metadata = std::fs::symlink_metadata(&path);
        if !metadata.as_ref().is_ok_and(|m| m.is_file() && !m.file_type().is_symlink()) {
            fail!("{name} is missing");
        }
        if json!(metadata.unwrap().len()) != record["size_bytes"]
            || json!(sha256_file(&path)?) != record["sha256"]
        {
            fail!("{name} does not match the manifest");
        }
        if let Some(kind) = record["kind"].as_str() {
            let suffix = Path::new(name)
                .extension()
                .map(|e| format!(".{}", util::casefold(&e.to_string_lossy())))
                .unwrap_or_default();
            if platform.suffix(kind) != Some(suffix.as_str()) {
                fail!("{name} has the wrong extension for a {kind}");
            }
        }
    }
    let companion_paths: Vec<String> = notices["companions"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| row["path"].as_str().unwrap_or_default().to_owned())
        .collect();
    if companion_paths != companions() || notices["path"] != json!(NOTICES_PATH) {
        fail!("The notice records are not the expected files");
    }
    let mut notice_bytes = BTreeMap::new();
    for name in std::iter::once(NOTICES_PATH).chain(companions()) {
        notice_bytes.insert(name.to_owned(), read(&directory.join(name))?);
    }
    check_notice_files(&notice_bytes)?;
    let expected = layout_names(&manifest, platform);
    let mut actual = BTreeSet::new();
    let mut pending = vec![directory.clone()];
    while let Some(folder) = pending.pop() {
        for entry in std::fs::read_dir(&folder).context(folder.display())? {
            let entry = entry.context(folder.display())?;
            let path = entry.path();
            let relative = util::posix(path.strip_prefix(&directory).unwrap());
            let kind = entry.file_type().context(path.display())?;
            if kind.is_symlink() || (kind.is_dir() && relative != "licenses") {
                fail!("Undeclared folder or link: {relative}");
            }
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                actual.insert(relative);
            }
        }
    }
    if actual != expected {
        let difference: BTreeSet<&String> = actual.symmetric_difference(&expected).collect();
        fail!("Layout files differ from the manifest: {difference:?}");
    }
    if read(&directory.join("UNSIGNED.txt"))? != format!("{}\n", platform.disclosure).into_bytes() {
        fail!("UNSIGNED.txt is not the disclosure");
    }
    let listed: Vec<String> = expected.iter().filter(|n| *n != "SHA256SUMS.txt").cloned().collect();
    if read(&directory.join("SHA256SUMS.txt"))? != checksums(&directory, &listed)? {
        fail!("SHA256SUMS.txt does not match the layout");
    }
    if cfg!(unix) {
        for record in &records {
            let kind = record["kind"].as_str().unwrap_or_default();
            let name = record["name"].as_str().unwrap_or_default();
            if platform.executable_kinds.contains(&kind) && !util::is_executable(&directory.join(name)) {
                fail!("{name} is not executable");
            }
        }
    }
    Ok(manifest)
}

// ---------------------------------------------------------------------------------------------
// Resources and the portable ZIP

pub(crate) const PORTABLE_DESKTOP: &str = "Sylvia GM.exe";
pub(crate) const PORTABLE_OWNER: &str = "sylvia-gm-owner.exe";
pub(crate) const PORTABLE_MARKER: &str = "sylvia-portable.json";
pub(crate) const PORTABLE_MARKER_BYTES: &[u8] = b"{\"version\":1}\n";
pub(crate) const PORTABLE_METADATA: [&str; 3] =
    ["ENTRY-HASHES.json", "BUILD-IDENTITY.json", "SOURCE-INPUTS.json"];
pub(crate) const LEGAL_FILES: [&str; 4] =
    ["LICENSE", "COPYRIGHT", "LICENSING-STATUS.md", "SYLVIA-ADDITIONAL-PERMISSIONS.md"];
pub(crate) const PORTABLE_README: &[u8] = b"Sylvia GM portable for Windows 11

Extract the complete ZIP into a writable local folder, then open Sylvia GM.exe.
No installer is required. This build is unsigned; verify its release hashes.

Keep the program, the owner, the resources and licenses folders, the portable
marker and the notices together. The marker selects the adjacent isolated-data
folder for campaigns, settings, web view data and temporary files. The ZIP
contains no personal data or credentials.

Close Sylvia before moving or replacing it. Move the complete folder, including
isolated-data, to keep your campaigns. For an update, keep isolated-data and
replace only the supplied application files. Keep live data on a local disk.

Installed and portable copies use different data and may run side by side.
Opening the same data twice is refused; close the other copy first.

Provider credentials protected by Windows stay tied to the Windows user. On
another Windows account, enter them again.

ChatGPT account connections need a separately installed Codex runtime.
";

/// The owner's resources folder, which the beforeBuildCommand stages (git-ignored).
pub(crate) const STAGED_RESOURCES: &str = "owner-resources";
pub(crate) const RESOURCES_MARKER: &str = "sylvia-gm-resources.json";

/// Names a release never carries: a player's data, credentials or a build machine's state.
pub(crate) fn mutable_name(name: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN
        .get_or_init(|| {
            Regex::new(
                r"(?i)^data/|(^|/)(isolated-data|\.env[^/]*|[^/]*\.sqlite3(-wal|-shm)?|[^/]*\.db|[^/]*\.jsonl|credentials[^/]*|__pycache__|[^/]*\.pyc)(/|$)",
            )
            .unwrap()
        })
        .is_match(name)
}

/// Install-folder path -> source file for every resource the Tauri bundle maps. The staged
/// owner resources exist only after a build, for the platform built last; `include_staged`
/// false leaves them out (the source checks).
pub(crate) fn tauri_resources(
    root: &Path,
    platform: &str,
    include_staged: bool,
) -> Result<BTreeMap<String, PathBuf>> {
    let config = read_json(&root.join("src-tauri/tauri.conf.json"))?;
    let mut resources: Vec<(String, String)> = config["bundle"]["resources"]
        .as_object()
        .ok_or_else(|| error("tauri.conf.json maps no resources"))?
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_owned()))
        .collect();
    if platform == "linux" {
        let overlay = read_json(&root.join("src-tauri/tauri.linux.conf.json"))?;
        for (source, target) in overlay["bundle"]["resources"].as_object().into_iter().flatten() {
            match target.as_str() {
                None => resources.retain(|(k, _)| k != source),
                Some(target) => match resources.iter_mut().find(|(k, _)| k == source) {
                    Some(entry) => entry.1 = target.to_owned(),
                    None => resources.push((source.clone(), target.to_owned())),
                },
            }
        }
    }
    let base = root.join("src-tauri");
    let root_abs = util::absolute(root);
    let mut files = BTreeMap::new();
    for (source, target) in &resources {
        let path = util::absolute(&base.join(source));
        if source.trim_end_matches('/') == STAGED_RESOURCES {
            if !include_staged {
                continue;
            }
            if !path.is_dir() {
                fail!("src-tauri/owner-resources is not staged (cargo xtask stage-owner)");
            }
        }
        if !path.starts_with(&root_abs) {
            fail!("Resource {source} is outside the repository");
        }
        if path.is_dir() {
            for relative in util::files_under(&path)? {
                files.insert(format!("{}/{relative}", target.trim_end_matches('/')), path.join(&relative));
            }
        } else {
            files.insert(target.clone(), regular_file(&path, &format!("resource {source}"))?);
        }
    }
    for name in files.keys() {
        safe_member(name)?;
        if mutable_name(name) {
            fail!("Resource {name} looks like personal or build-machine data");
        }
    }
    Ok(files)
}

/// The portable payload: the installed folder's files plus the marker and its README.
pub(crate) fn portable_members(
    root: &Path,
    desktop: &Path,
    owner: &Path,
) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut members = BTreeMap::new();
    members.insert(PORTABLE_DESKTOP.to_owned(), read(&regular_file(desktop, "desktop program")?)?);
    members.insert(PORTABLE_OWNER.to_owned(), read(&regular_file(owner, "owner program")?)?);
    members.insert(PORTABLE_MARKER.to_owned(), PORTABLE_MARKER_BYTES.to_vec());
    members.insert("README-PORTABLE.txt".to_owned(), PORTABLE_README.to_vec());
    for name in [PORTABLE_DESKTOP, PORTABLE_OWNER] {
        if !members[name].starts_with(b"MZ") {
            fail!("Portable programs must be Windows executables");
        }
    }
    for (name, path) in tauri_resources(root, "windows", true)? {
        if members.contains_key(&name) {
            fail!("Resource {name} collides with a portable file");
        }
        members.insert(name, read(&path)?);
    }
    for name in LEGAL_FILES {
        let raw = read(&regular_file(&root.join(name), name)?)?;
        if members.get(&format!("licenses/{name}")) != Some(&raw) {
            fail!("licenses/{name} is missing or differs from {name}");
        }
        members.insert(name.to_owned(), raw);
    }
    Ok(members)
}

/// Writes the portable ZIP with its identity files, then verifies it.
pub(crate) fn assemble_portable(
    output: &Path,
    members: &BTreeMap<String, Vec<u8>>,
    source: &Value,
    toolchain: &BTreeMap<String, String>,
    inputs: &BTreeMap<String, String>,
) -> Result<Value> {
    let mut files = members.clone();
    files.insert("SOURCE-INPUTS.json".into(), canonical_json(&json!(inputs)));
    let identity = json!({
        "format": 2,
        "product": "Sylvia GM",
        "entry_point": PORTABLE_DESKTOP,
        "portable_marker": PORTABLE_MARKER,
        "data_directory": "isolated-data",
        "mutable_data_packaged": false,
        "source": source,
        "source_manifest_sha256": sha256(&files["SOURCE-INPUTS.json"]),
        "source_inputs": inputs.len(),
        "toolchain": toolchain,
        "shipping_profile": "Cargo release profile",
        "desktop_sha256": sha256(&files[PORTABLE_DESKTOP]),
        "owner_sha256": sha256(&files[PORTABLE_OWNER]),
    });
    files.insert("BUILD-IDENTITY.json".into(), canonical_json(&identity));
    let entries: Map<String, Value> = files
        .iter()
        .map(|(name, raw)| (name.clone(), json!({"bytes": raw.len(), "sha256": sha256(raw)})))
        .collect();
    files.insert("ENTRY-HASHES.json".into(), canonical_json(&Value::Object(entries)));
    write_zip(output, &files, &BTreeSet::new())?;
    if util::sorted(&verify_portable(output)?) != util::sorted(&identity) {
        fail!("The portable ZIP did not verify");
    }
    Ok(identity)
}

/// Inventory, hashes, identity and marker of a portable ZIP; no personal data inside.
pub(crate) fn verify_portable(path: &Path) -> Result<Value> {
    verify_portable_files(&read_zip(path)?)
}

pub(crate) fn verify_portable_files(files: &BTreeMap<String, Vec<u8>>) -> Result<Value> {
    let entries_raw =
        files.get("ENTRY-HASHES.json").ok_or_else(|| error("The portable ZIP has no ENTRY-HASHES.json"))?;
    let entries = parse_json(entries_raw, "ENTRY-HASHES.json")?;
    let entries = entries.as_object().ok_or_else(|| error("ENTRY-HASHES.json is not an object"))?;
    let mut listed: BTreeSet<String> = entries.keys().cloned().collect();
    listed.insert("ENTRY-HASHES.json".into());
    if files.keys().cloned().collect::<BTreeSet<_>>() != listed {
        fail!("The portable ZIP's files differ from ENTRY-HASHES.json");
    }
    for (name, record) in entries {
        if *record != json!({"bytes": files[name].len(), "sha256": sha256(&files[name])}) {
            fail!("Portable {name} does not match ENTRY-HASHES.json");
        }
    }
    let mut allowed: BTreeSet<&str> = [
        PORTABLE_DESKTOP,
        PORTABLE_OWNER,
        PORTABLE_MARKER,
        "README-PORTABLE.txt",
        "ENTRY-HASHES.json",
        "licenses",
        "resources",
    ]
    .into_iter()
    .collect();
    allowed.extend(LEGAL_FILES);
    allowed.extend(PORTABLE_METADATA);
    for name in files.keys() {
        let top = name.split('/').next().unwrap_or_default();
        if !allowed.contains(top) || mutable_name(name) {
            fail!("The portable ZIP carries an unexpected file: {name}");
        }
    }
    if files.get(PORTABLE_MARKER).map(Vec::as_slice) != Some(PORTABLE_MARKER_BYTES) {
        fail!("The portable marker is missing or changed");
    }
    let identity = parse_json(
        files
            .get("BUILD-IDENTITY.json")
            .ok_or_else(|| error("The portable ZIP has no BUILD-IDENTITY.json"))?,
        "BUILD-IDENTITY.json",
    )?;
    let digest = |name: &str| files.get(name).map(|raw| json!(sha256(raw)));
    if Some(identity["desktop_sha256"].clone()) != digest(PORTABLE_DESKTOP)
        || Some(identity["owner_sha256"].clone()) != digest(PORTABLE_OWNER)
        || Some(identity["source_manifest_sha256"].clone()) != digest("SOURCE-INPUTS.json")
    {
        fail!("The portable identity is stale");
    }
    let mut notices = BTreeMap::new();
    for name in std::iter::once(NOTICES_PATH).chain(companions()) {
        notices.insert(name.to_owned(), files.get(name).cloned().unwrap_or_default());
    }
    check_notice_files(&notices)?;
    Ok(identity)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TempDir;

    fn version() -> Version {
        Version::new("0.4.2", "alpha")
    }

    fn source() -> Value {
        json!({
            "source_commit": "a".repeat(40),
            "source_tree": "b".repeat(40),
            "source_timestamp_utc": "2026-12-01T00:00:00Z",
        })
    }

    fn tools() -> BTreeMap<String, String> {
        [("cargo", "cargo 1.100.0"), ("rustc", "rustc 1.100.0"), ("tauri_cli", "tauri-cli 2.11.0")]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    fn windows_qualification() -> BTreeMap<String, String> {
        [("windows_10", "pending"), ("windows_11", "pending")]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    struct Layouts {
        work: TempDir,
        notices: BTreeMap<String, Vec<u8>>,
        installer: PathBuf,
        portable: PathBuf,
    }

    impl Layouts {
        fn new() -> Self {
            let work = TempDir::new("xtask-layout-").unwrap();
            let installer = work.path().join("Sylvia GM_0.4.2_x64-setup.exe");
            std::fs::write(&installer, b"MZ installer").unwrap();
            let portable = work.path().join("sylvia-gm-0.4.2-windows-x86_64-portable.zip");
            std::fs::write(&portable, b"PK portable").unwrap();
            Self { notices: notice_files(&util::root()).unwrap(), work, installer, portable }
        }

        fn windows_with(
            &self,
            name: &str,
            artifacts: Vec<(PathBuf, &'static str)>,
            bundled: Option<&[u8]>,
        ) -> Result<PathBuf> {
            let output = self.work.path().join(name);
            let version = version();
            let source = source();
            let tools = tools();
            let qualification = windows_qualification();
            assemble_layout(LayoutInputs {
                output: &output,
                platform: &WINDOWS,
                version: &version,
                artifacts,
                source: &source,
                toolchain: &tools,
                qualification: &qualification,
                notices: &self.notices,
                license_bytes: b"licence\n",
                bundled_notices: bundled,
            })?;
            Ok(output)
        }

        fn windows(&self, name: &str) -> PathBuf {
            let artifacts =
                vec![(self.installer.clone(), "nsis-installer"), (self.portable.clone(), "portable-exe-zip")];
            self.windows_with(name, artifacts, None).unwrap()
        }
    }

    #[test]
    fn a_built_layout_verifies_and_lists_every_byte() {
        let layouts = Layouts::new();
        let folder = layouts.windows("release");
        let manifest = verify_layout(&folder, &WINDOWS, &version()).unwrap();
        assert_eq!(manifest["format_version"], 4);
        assert_eq!(manifest["product"]["windows_installer_version"], "0.4.2");
        let sums = std::fs::read_to_string(folder.join("SHA256SUMS.txt")).unwrap();
        assert_eq!(sums.lines().count(), 2 + 1 + companions().len() + 3);
    }

    #[test]
    fn an_added_changed_or_missing_file_fails() {
        let layouts = Layouts::new();
        for damage in ["add", "change", "remove", "notice"] {
            let folder = layouts.windows(damage);
            match damage {
                "add" => std::fs::write(folder.join("extra.txt"), "x").unwrap(),
                "change" => {
                    std::fs::write(folder.join(layouts.installer.file_name().unwrap()), b"MZ other").unwrap()
                }
                "remove" => std::fs::remove_file(folder.join("licenses/RUST-STDLIB-LICENSE-MIT")).unwrap(),
                _ => std::fs::write(folder.join(NOTICES_PATH), b"other notices").unwrap(),
            }
            assert!(verify_layout(&folder, &WINDOWS, &version()).is_err(), "{damage}");
        }
    }

    #[test]
    fn a_windows_layout_is_not_a_linux_one_and_needs_both_artifacts() {
        let layouts = Layouts::new();
        let folder = layouts.windows("release");
        assert!(verify_layout(&folder, &LINUX, &version()).is_err());
        assert!(layouts
            .windows_with("one", vec![(layouts.installer.clone(), "nsis-installer")], None)
            .is_err());
        let both = vec![
            (layouts.installer.clone(), "nsis-installer"),
            (layouts.portable.clone(), "portable-exe-zip"),
        ];
        assert!(layouts.windows_with("bundled", both, Some(b"x")).is_err());
        assert!(verify_layout(&folder, &WINDOWS, &Version::new("0.4.3", "alpha")).is_err());
    }

    #[test]
    fn covered_source_must_match_its_maps() {
        let notices = notice_files(&util::root()).unwrap();
        let mut damaged = notices.clone();
        damaged.insert("licenses/COVERED-SOURCE-README.md".into(), b"other readme".to_vec());
        assert!(check_notice_files(&damaged).is_err());
        let mut damaged = notices;
        damaged.insert(NOTICES_PATH.into(), b"notices without the source claim".to_vec());
        assert!(check_notice_files(&damaged).is_err());
    }

    fn portable_members_for_test() -> BTreeMap<String, Vec<u8>> {
        let mut members = BTreeMap::new();
        members.insert(PORTABLE_DESKTOP.to_owned(), b"MZ desktop".to_vec());
        members.insert(PORTABLE_OWNER.to_owned(), b"MZ owner".to_vec());
        members.insert(PORTABLE_MARKER.to_owned(), PORTABLE_MARKER_BYTES.to_vec());
        members.insert("README-PORTABLE.txt".to_owned(), PORTABLE_README.to_vec());
        members.insert("resources/config/config.yaml".to_owned(), b"app: {}\n".to_vec());
        members.extend(notice_files(&util::root()).unwrap());
        members
    }

    fn build_portable(work: &Path, name: &str, members: &BTreeMap<String, Vec<u8>>) -> Result<PathBuf> {
        let path = work.join(name);
        let inputs: BTreeMap<String, String> = [("LICENSE".to_owned(), "0".repeat(64))].into_iter().collect();
        assemble_portable(&path, members, &source(), &tools(), &inputs)?;
        Ok(path)
    }

    #[test]
    fn the_portable_recipe_is_deterministic() {
        let work = TempDir::new("xtask-portable-").unwrap();
        let members = portable_members_for_test();
        let first = build_portable(work.path(), "a.zip", &members).unwrap();
        let second = build_portable(work.path(), "b.zip", &members).unwrap();
        assert_eq!(std::fs::read(first).unwrap(), std::fs::read(second).unwrap());
    }

    #[test]
    fn personal_data_and_undeclared_files_are_refused() {
        let work = TempDir::new("xtask-portable-").unwrap();
        for name in ["isolated-data/authority.sqlite3", "resources/campaign.sqlite3", "notes.txt", ".env"] {
            let mut members = portable_members_for_test();
            members.insert(name.to_owned(), b"x".to_vec());
            let file = format!("{}.zip", name.replace('/', "_"));
            assert!(build_portable(work.path(), &file, &members).is_err(), "{name}");
        }
    }

    #[test]
    fn a_stale_member_or_marker_fails() {
        let work = TempDir::new("xtask-portable-").unwrap();
        let good = build_portable(work.path(), "good.zip", &portable_members_for_test()).unwrap();
        let files = read_zip(&good).unwrap();
        for damage in ["owner", "marker"] {
            let mut changed = files.clone();
            if damage == "owner" {
                changed.insert(PORTABLE_OWNER.into(), b"MZ other owner".to_vec());
            } else {
                changed.insert(PORTABLE_MARKER.into(), b"{\"version\":2}\n".to_vec());
            }
            let path = work.path().join(format!("{damage}.zip"));
            write_zip(&path, &changed, &BTreeSet::new()).unwrap();
            assert!(verify_portable(&path).is_err(), "{damage}");
        }
    }

    #[test]
    fn unsafe_member_names_are_refused() {
        for name in ["../x", "/abs", "a\\b", "con.txt", "a/./b", ""] {
            assert!(safe_member(name).is_err(), "{name}");
        }
        assert!(safe_member("resources/webui/app.html").is_ok());
    }

    #[test]
    fn zips_keep_fixed_times_and_modes() {
        let members: BTreeMap<String, Vec<u8>> =
            [("b".to_owned(), b"2".to_vec()), ("a/run".to_owned(), b"1".to_vec())].into_iter().collect();
        let executable: BTreeSet<String> = ["a/run".to_owned()].into_iter().collect();
        let raw = zip_bytes(&members, &executable).unwrap();
        let archive = ZipArchive::open(&raw).unwrap();
        let infos = archive.infos();
        assert_eq!(infos.iter().map(|i| i.filename.as_str()).collect::<Vec<_>>(), ["a/run", "b"]);
        assert!(infos.iter().all(|i| i.date_time == (1980, 1, 1, 0, 0, 0)));
        assert_eq!(infos[0].external_attr >> 16, 0o100755);
        assert_eq!(read_zip_bytes(&raw, "x").unwrap(), members);
    }

    #[test]
    fn this_checkout_agrees_with_itself() {
        let version = release_version(&util::root()).unwrap();
        assert_eq!(version.channel, "alpha");
        assert_eq!(version.tag(), format!("v{}", version.version));
    }

    #[test]
    fn installer_versions() {
        assert_eq!(Version::new("0.4.2", "alpha").windows_installer(), "0.4.2");
        assert_eq!(Version::new("0.4.0-alpha.3", "alpha").windows_installer(), "0.4.0-3");
    }

    #[test]
    fn a_disagreeing_stamp_is_refused() {
        let work = TempDir::new("xtask-version-").unwrap();
        let root = util::root();
        for name in [
            "Cargo.toml",
            "Cargo.lock",
            "config/config.yaml",
            "src-tauri/Cargo.toml",
            "src-tauri/Cargo.lock",
            "src-tauri/tauri.conf.json",
            "src-tauri/src/lib.rs",
            "crates/sylvia-owner/src/desktop_update/manifest.rs",
        ] {
            util::copy_file(&root.join(name), &work.path().join(name)).unwrap();
        }
        assert!(release_version(work.path()).is_ok());
        let path = work.path().join("src-tauri/tauri.conf.json");
        let mut config = read_json(&path).unwrap();
        config["version"] = json!("9.9.9");
        std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        assert!(release_version(work.path()).is_err());
    }

    #[test]
    fn utc_stamps_match_the_calendar() {
        assert_eq!(utc_stamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc_stamp(1_764_547_200), "2025-12-01T00:00:00Z");
        assert_eq!(utc_stamp(951_782_400), "2000-02-29T00:00:00Z");
    }
}
