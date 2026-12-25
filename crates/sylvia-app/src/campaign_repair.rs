//! Builder's repair of a damaged saved campaign, on a copy (`docs/design/campaign-repair.md`).
//!
//! - Unpacking: a portable export becomes the repair folder Builder edits
//!   ([`unpack_campaign_archive`]): `manifest.json`, one `authority/<table>.jsonl` per table with
//!   its JSON columns nested where that is lossless, and each package's files under `packages/` to
//!   read. The GM's private records go to a file outside the folder, and the GM's own provider
//!   records and request journal, saved among a chat's messages, show there as stubs.
//! - Packing: the folder back into a portable archive ([`pack_repair_folder`]), every row in its
//!   table's canonical form, its derived manifest fields recomputed, its package blobs taken
//!   from the original export and the stubbed messages put back from it. An unchanged folder made from a valid archive packs into that
//!   archive's exact bytes.
//! - Checking: the packed copy admitted into a disposable store and opened there as the app opens
//!   a campaign ([`check_repair_folder`]). A refusal that names the saved record it is about
//!   ([`sylvia_base::RecordDiagnostic`]) is placed at that record's file, line and column in the
//!   folder.

use crate::context_markers::JOURNAL_KIND;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;
use sylvia_base::{json, CodedError, Json, RecordDiagnostic};
use sylvia_domain::package_archive::zipfile::{ZipArchive, ZipInfo, ZIP_STORED};
use sylvia_domain::package_archive::zipfile_write::{StreamingZipWriter, ZipMember, ZipWriteError};
use sylvia_domain::package_library::{canonical_json_bytes, validate_portable_path};
use sylvia_domain::session::SessionMessageKind;
use sylvia_store::archive_row::{remade_manifest_bytes, ArchiveMember, ArchiveRow};
use sylvia_store::campaign_archive::{CapturedRows, PRIVATE_MEMBER_NAME, TABLES};
use sylvia_store::export::EXPORT_STUBBED_EVIDENCE_KINDS;
use sylvia_store::{private_records, AuthorityStore, StoreHandle};

pub(crate) const MANIFEST: &str = "manifest.json";
/// The folders a repair's copy of a campaign is unpacked into, beside [`MANIFEST`].
pub(crate) const COPY_FOLDERS: [&str; 2] = ["authority", "packages"];
const AUTHORITY: &str = "authority.jsonl";
const BLOB_PREFIX: &str = "blobs/";
/// Rows the unpack could not place in a table, kept in archive order and packed last.
pub const UNSORTED_FILE: &str = "authority/unsorted.jsonl";
const READ_CHUNK: usize = 65_536;

/// A failure to read or write the repair copy itself, as opposed to a problem the check finds in
/// its contents.
#[derive(Debug)]
pub enum RepairCopyError {
    /// The repair was applied or cancelled, so its copy is gone; the text says so.
    Over(String),
    Unreadable(String),
    Io(std::io::Error),
}

impl std::fmt::Display for RepairCopyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Over(reason) => f.write_str(reason),
            Self::Unreadable(detail) => {
                write!(f, "The campaign archive can't be read as a ZIP file: {detail}")
            }
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl From<ZipWriteError> for RepairCopyError {
    fn from(error: ZipWriteError) -> Self {
        match error {
            ZipWriteError::Io(error) => Self::Io(error),
            ZipWriteError::Runtime(detail) => Self::Unreadable(detail.to_owned()),
        }
    }
}

impl From<std::io::Error> for RepairCopyError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}

/// What the unpack wrote: the archive members it could not represent and whether it kept GM
/// private records outside the folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnpackedCopy {
    pub skipped_members: Vec<String>,
    pub private_records: bool,
}

/// What the pack wrote, and the folder files it did not use.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackedCopy {
    pub unused_files: Vec<String>,
    pub missing_blobs: Vec<String>,
    /// Where each line of the packed `authority.jsonl` came from, in order.
    pub lines: Vec<PackedLine>,
}

/// One packed authority line: the folder file and line it came from, and its table and key when
/// it reads as a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackedLine {
    pub file: String,
    pub line: u64,
    pub table: Option<&'static str>,
    pub key: Vec<Json>,
}

impl PackedCopy {
    /// The folder line a refusal's record points at: by its archive line when it has one,
    /// otherwise by its table and key.
    fn locate(&self, record: &RecordDiagnostic) -> Option<&PackedLine> {
        if let Some(line) = record.line {
            return usize::try_from(line).ok().and_then(|line| self.lines.get(line.checked_sub(1)?));
        }
        let table = record.table.as_deref()?;
        self.lines.iter().find(|packed| packed.table == Some(table) && packed.key == record.key)
    }
}

fn unreadable(error: impl std::fmt::Display) -> RepairCopyError {
    RepairCopyError::Unreadable(error.to_string())
}

/// The member, chunk by chunk, into `sink`.
fn stream_member(
    archive: &ZipArchive<'_>,
    info: &ZipInfo,
    sink: impl FnMut(&[u8]) -> std::io::Result<()>,
) -> Result<(), RepairCopyError> {
    archive.read_chunks(info, READ_CHUNK, sink).map_err(|error| match error {
        sylvia_domain::package_archive::zipfile::ReadError::Zip(error) => unreadable(error.message()),
        sylvia_domain::package_archive::zipfile::ReadError::Caller(error) => RepairCopyError::Io(error),
    })
}

/// `read`, or `None` when the archive's own bytes there can't be read.
fn if_readable<T>(read: Result<T, RepairCopyError>) -> Result<Option<T>, RepairCopyError> {
    match read {
        Ok(value) => Ok(Some(value)),
        Err(RepairCopyError::Unreadable(_)) => Ok(None),
        Err(error) => Err(error),
    }
}

/// The package files `zip` holds whole: each member whose bytes read and are the ones its name
/// promises, by hash.
fn whole_blobs<'z>(zip: &'z ZipArchive<'_>) -> Result<BTreeMap<String, &'z ZipInfo>, RepairCopyError> {
    let mut whole = BTreeMap::new();
    for info in zip.infos() {
        let Some(sha256) = info.filename.strip_prefix(BLOB_PREFIX).filter(|sha| is_hex64(sha)) else {
            continue;
        };
        let mut hash = Sha256::new();
        let read = stream_member(zip, info, |chunk| {
            hash.update(chunk);
            Ok(())
        });
        if if_readable(read)?.is_some() && format!("{:x}", hash.finalize()) == sha256 {
            whole.insert(sha256.to_owned(), info);
        }
    }
    Ok(whole)
}

/// The folder beside a repair's original copy for the package files that copy lacks and Sylvia's
/// own library holds, each named by its hash. The pack uses them, and Builder never edits them.
pub const PACKAGE_FILES: &str = "package-files";

/// The bytes of the package file `sha256` from [`PACKAGE_FILES`] beside `original`, if it is there
/// and whole.
fn supplied_blob(original: &Path, sha256: &str) -> Result<Option<Vec<u8>>, RepairCopyError> {
    if !is_hex64(sha256) {
        return Ok(None);
    }
    match std::fs::read(original.with_file_name(PACKAGE_FILES).join(sha256)) {
        Ok(data) => Ok((sha256_hex(&data) == sha256).then_some(data)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

/// The package files the repair copy in `folder` names that neither its `original` nor
/// [`PACKAGE_FILES`] holds whole.
pub fn lacking_package_files(folder: &Path, original: &Path) -> Result<Vec<String>, RepairCopyError> {
    let source = File::open(original)?;
    let zip = ZipArchive::open_file(&source).map_err(|error| unreadable(error.message()))?;
    let whole = whole_blobs(&zip)?;
    let mut lacking = Vec::new();
    for BlobRow { blob_sha256 } in blob_rows(&folder_rows(folder, original)?.rows) {
        if !whole.contains_key(&blob_sha256) && supplied_blob(original, &blob_sha256)?.is_none() {
            lacking.push(blob_sha256);
        }
    }
    Ok(lacking)
}

/// The whole member, read in chunks.
fn read_member(archive: &ZipArchive<'_>, info: &ZipInfo) -> Result<Vec<u8>, RepairCopyError> {
    let mut data = Vec::new();
    stream_member(archive, info, |chunk| {
        data.extend_from_slice(chunk);
        Ok(())
    })?;
    Ok(data)
}

/// The member written to `target`, a chunk at a time.
fn stream_member_to(archive: &ZipArchive<'_>, info: &ZipInfo, target: &Path) -> Result<(), RepairCopyError> {
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut output = std::io::BufWriter::new(File::create(target)?);
    stream_member(archive, info, |chunk| output.write_all(chunk))?;
    output.flush()?;
    Ok(())
}

fn write_file(path: &Path, data: &[u8]) -> Result<(), RepairCopyError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(path, data)?;
    Ok(())
}

/// The text a `*_json` column holds, as nested JSON when it is an object or array that re-encodes
/// to exactly the same bytes. A scalar stays text: `"null"` nested would read as no value at all.
fn nested_if_lossless(text: &str) -> Option<Json> {
    let value = json::loads(text).ok().filter(|value| value.is_object() || value.is_array())?;
    (canonical_json_bytes(&value) == text.as_bytes()).then_some(value)
}

/// One authority line as the folder shows it: its row, and the line to write. A line that is not
/// a canonical record of a known table stays as it was; one that names no table goes to the
/// unsorted rows.
fn folder_line(raw: &[u8]) -> (Option<ArchiveRow>, Vec<u8>) {
    let Some(row) = ArchiveRow::parse_line(raw) else { return (None, raw.to_vec()) };
    let canonical = row.line() == raw;
    let row = without_withheld(row);
    if !canonical {
        let line = if withheld_kind(&row).is_some() { row.line() } else { raw.to_vec() };
        return (Some(row), line);
    }
    let nested = row.clone().map_columns(|column, value| match &value {
        Json::String(text) if column.ends_with("_json") => nested_if_lossless(text).unwrap_or(value),
        _ => value,
    });
    let line = nested.line();
    (Some(row), line)
}

/// The table and column that hold a chat's saved messages.
const MESSAGES: &str = "agent_session_messages";
const CONTENT: &str = "content_json";

/// What the folder shows in place of the GM's own provider records and request journal: the kind,
/// as an export for sharing shows it. Builder may run on another provider, so they stay in the
/// original copy, like the private records file.
fn withheld_stub(kind: &str) -> Json {
    serde_json::json!({"kind": kind, "omitted_from_export": true})
}

/// The value of `text`'s own `kind`, read from content that isn't whole JSON: not one inside a value
/// it holds.
fn kind_of_damaged(text: &str) -> Option<&str> {
    let (mut depth, mut start, mut escaped) = (0_i32, None, false);
    // The last whole string at the top level, and whether it is the `kind` key.
    let (mut last, mut keyed) = ("", false);
    for (index, character) in text.char_indices() {
        if let Some(from) = start {
            match character {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => {
                    start = None;
                    if depth == 1 {
                        last = &text[from..index];
                        if keyed {
                            return Some(last);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        match character {
            '"' => start = Some(index + 1),
            '{' | '[' => depth += 1,
            '}' | ']' => depth -= 1,
            ':' if depth == 1 => keyed = last == "kind",
            ',' if depth == 1 => keyed = false,
            _ => {}
        }
    }
    None
}

/// The withheld kind a message's saved content is, and whether that content reads. Content that
/// doesn't read is withheld when it mentions a withheld kind, or when it is evidence that no longer
/// says what kind it is: a record cut off before its kind still holds what the GM was sent.
fn withheld_kind(row: &ArchiveRow) -> Option<(&'static str, bool)> {
    if row.table().name != MESSAGES {
        return None;
    }
    let evidence = match row.column("kind").and_then(Json::as_str).and_then(SessionMessageKind::parse) {
        Some(kind) => kind == SessionMessageKind::Evidence,
        // A damaged message kind says nothing either way.
        None => true,
    };
    if !evidence {
        return None;
    }
    let text = row.column(CONTENT)?.as_str()?;
    match json::loads(text) {
        Ok(content) => {
            let kind = content.get("kind").and_then(Json::as_str)?;
            EXPORT_STUBBED_EVIDENCE_KINDS.into_iter().find(|name| *name == kind).map(|kind| (kind, true))
        }
        Err(_) => EXPORT_STUBBED_EVIDENCE_KINDS
            .into_iter()
            .find(|kind| text.contains(*kind))
            .or_else(|| kind_of_damaged(text).is_none().then_some(JOURNAL_KIND))
            .map(|kind| (kind, false)),
    }
}

/// `row` as the folder may show it: withheld content replaced by its stub.
fn without_withheld(row: ArchiveRow) -> ArchiveRow {
    let Some((kind, _)) = withheld_kind(&row) else { return row };
    let stub = String::from_utf8(canonical_json_bytes(&withheld_stub(kind))).expect("JSON is UTF-8");
    row.map_columns(|column, value| if column == CONTENT { Json::String(stub.clone()) } else { value })
}

/// The withheld content of the original copy, by session and message id. Content that didn't read
/// is not here, so the repair keeps its stub: the campaign loses a damaged journal, not a turn.
struct Withheld(BTreeMap<(String, String), String>);

impl Withheld {
    fn message(row: &ArchiveRow) -> Option<(String, String)> {
        let text = |name: &str| row.column(name).and_then(Json::as_str).map(str::to_owned);
        Some((text("session_id")?, text("message_id")?))
    }

    fn read(original: &Path) -> Result<Self, RepairCopyError> {
        Ok(Self(
            original_rows(original)?
                .into_iter()
                .filter(|(row, _)| matches!(withheld_kind(row), Some((_, true))))
                .filter_map(|(row, _)| {
                    let content = row.column(CONTENT).and_then(Json::as_str)?.to_owned();
                    Some((Self::message(&row)?, content))
                })
                .collect(),
        ))
    }

    /// `row` with its withheld content back, when the folder still holds the stub for it.
    fn put_back(&self, row: ArchiveRow) -> ArchiveRow {
        let content = withheld_kind(&row)
            .filter(|(kind, _)| {
                let stub = canonical_json_bytes(&withheld_stub(kind));
                row.column(CONTENT).and_then(Json::as_str).is_some_and(|text| text.as_bytes() == stub)
            })
            .and_then(|_| self.0.get(&Self::message(&row)?));
        match content {
            Some(content) => {
                let content = content.clone();
                row.map_columns(
                    |column, value| {
                        if column == CONTENT {
                            Json::String(content.clone())
                        } else {
                            value
                        }
                    },
                )
            }
            None => row,
        }
    }
}

/// The `package_manifest_files` columns that place a package file in the folder.
#[derive(serde::Deserialize)]
struct ManifestFileRow {
    package_id: String,
    version: String,
    portable_path: String,
    blob_sha256: String,
}

/// Where unpack puts each package file: its folder path (`packages/<id>@<version>/<path>`) and its
/// blob's hash, for each manifest row whose blob `has_blob` and whose paths are portable.
fn package_targets(rows: &[ManifestFileRow], has_blob: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    rows.iter()
        .filter(|row| has_blob(&row.blob_sha256))
        .filter_map(|row| {
            let path = validate_portable_path(&row.portable_path).ok()?;
            let package = format!("{}@{}", row.package_id, row.version);
            validate_portable_path(&package).ok()?;
            Some((format!("packages/{package}/{path}"), row.blob_sha256.clone()))
        })
        .collect()
}

/// A folder path (`a/b/c`) under `folder`.
fn folder_path(folder: &Path, relative: &str) -> PathBuf {
    relative.split('/').fold(folder.to_path_buf(), |path, part| path.join(part))
}

/// The `package_blobs` column the pack needs.
#[derive(serde::Deserialize)]
struct BlobRow {
    blob_sha256: String,
}

fn blob_rows(rows: &[ArchiveRow]) -> Vec<BlobRow> {
    rows.iter()
        .filter(|row| row.table().name == "package_blobs")
        .filter_map(|row| serde_json::from_value(row.to_value()).ok())
        .collect()
}

/// Export `archive` into `folder` for Builder, and the GM's private records into `private_out`. A
/// member whose bytes can't be read is left out and named, except the campaign's rows: without
/// them there is nothing to repair.
pub fn unpack_campaign_archive(
    archive: &Path,
    folder: &Path,
    private_out: &Path,
) -> Result<UnpackedCopy, RepairCopyError> {
    let file = File::open(archive)?;
    let zip = ZipArchive::open_file(&file).map_err(|error| unreadable(error.message()))?;
    let mut copy = UnpackedCopy::default();
    let blobs = whole_blobs(&zip)?;
    let mut authority = None;
    for info in zip.infos() {
        let name = info.filename.as_str();
        if name == AUTHORITY {
            authority = Some(read_member(&zip, info)?);
            continue;
        }
        let kept = if name == MANIFEST || name == PRIVATE_MEMBER_NAME {
            if_readable(read_member(&zip, info))?
        } else {
            None
        };
        match kept {
            Some(data) if name == MANIFEST => write_file(&folder.join(MANIFEST), &data)?,
            Some(data) => {
                write_file(private_out, &data)?;
                copy.private_records = true;
            }
            None if name.strip_prefix(BLOB_PREFIX).is_some_and(|sha256| blobs.contains_key(sha256)) => {}
            None => copy.skipped_members.push(name.to_owned()),
        }
    }
    let mut tables: BTreeMap<&str, Vec<u8>> = BTreeMap::new();
    let mut unsorted = Vec::new();
    let mut files: Vec<ManifestFileRow> = Vec::new();
    if let Some(authority) = authority {
        for raw in authority.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            let (row, line) = folder_line(raw);
            let table = row.as_ref().map(|row| row.table().name);
            if let Some(file) = row
                .filter(|row| row.table().name == "package_manifest_files")
                .and_then(|row| serde_json::from_value(row.to_value()).ok())
            {
                files.push(file);
            }
            let target = match table {
                Some(table) => tables.entry(table).or_default(),
                None => &mut unsorted,
            };
            target.extend_from_slice(&line);
            target.push(b'\n');
        }
    }
    for (table, lines) in &tables {
        write_file(&folder.join("authority").join(format!("{table}.jsonl")), lines)?;
    }
    if !unsorted.is_empty() {
        write_file(&folder.join(UNSORTED_FILE), &unsorted)?;
    }
    for (path, sha256) in package_targets(&files, |sha256| blobs.contains_key(sha256)) {
        stream_member_to(&zip, blobs[&sha256], &folder_path(folder, &path))?;
    }
    Ok(copy)
}

fn is_hex64(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

/// One folder line as the archive holds it. A line that reads as a row of a known table is
/// written in the table's canonical form, its nested JSON columns encoded back into their text, so
/// Builder's spacing and key order never matter. A line that doesn't read as a row is kept byte for
/// byte, for admission to refuse where it is.
fn archive_line(raw: &[u8], withheld: &Withheld) -> (Option<ArchiveRow>, Vec<u8>) {
    let Some(row) = ArchiveRow::parse_line(raw) else { return (None, raw.to_vec()) };
    let encoded = row
        .map_columns(|column, value| {
            if column.ends_with("_json") && (value.is_object() || value.is_array()) {
                Json::String(String::from_utf8(canonical_json_bytes(&value)).expect("JSON is UTF-8"))
            } else {
                value
            }
        })
        .in_table_order();
    let encoded = withheld.put_back(encoded);
    let line = encoded.line();
    (Some(encoded), line)
}

fn member(name: &str) -> ZipMember {
    ZipMember {
        filename: name.to_owned(),
        date_time: (1980, 1, 1, 0, 0, 0),
        compress_type: ZIP_STORED,
        create_system: 3,
        external_attr: 0o100600 << 16,
    }
}

fn write_member<W: Write + Seek>(
    zip: &mut StreamingZipWriter<W>,
    name: &str,
    data: &[u8],
    members: &mut Vec<ArchiveMember>,
) -> Result<(), RepairCopyError> {
    let mut writer = zip.open_member(member(name), data.len() as u64)?;
    writer.write(data)?;
    writer.close()?;
    members.push(ArchiveMember {
        name: name.to_owned(),
        byte_count: data.len() as i64,
        sha256: sha256_hex(data),
    });
    Ok(())
}

/// The member `info` of `archive` copied into the archive being written as `name`, a chunk at a
/// time.
fn copy_member<W: Write + Seek>(
    zip: &mut StreamingZipWriter<W>,
    archive: &ZipArchive<'_>,
    info: &ZipInfo,
    name: &str,
    members: &mut Vec<ArchiveMember>,
) -> Result<(), RepairCopyError> {
    let mut writer = zip.open_member(member(name), info.file_size)?;
    let (mut hash, mut count) = (Sha256::new(), 0u64);
    stream_member(archive, info, |chunk| {
        hash.update(chunk);
        count += chunk.len() as u64;
        writer.write(chunk)
    })?;
    writer.close()?;
    members.push(ArchiveMember {
        name: name.to_owned(),
        byte_count: count as i64,
        sha256: format!("{:x}", hash.finalize()),
    });
    Ok(())
}

/// `path` under `folder`, as `a/b/c`.
fn relative_path(folder: &Path, path: &Path) -> String {
    path.strip_prefix(folder)
        .map(|relative| {
            relative.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
        })
        .unwrap_or_default()
}

/// The folder's files the pack does not read: anything outside `manifest.json`, the table files
/// and `packages/`.
fn unused_files(folder: &Path) -> Result<Vec<String>, RepairCopyError> {
    let known: BTreeSet<String> = TABLES
        .iter()
        .map(|table| format!("authority/{}.jsonl", table.name))
        .chain([MANIFEST.to_owned(), UNSORTED_FILE.to_owned()])
        .collect();
    let mut unused = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let path = entry?.path();
            let relative = relative_path(folder, &path);
            if relative == "packages" {
                continue;
            }
            if path.is_dir() {
                pending.push(path);
            } else if !known.contains(&relative) {
                unused.push(relative);
            }
        }
    }
    unused.sort();
    Ok(unused)
}

/// The folder's authority lines in pack order (each table's file in table order, then the
/// unsorted file).
struct FolderRows {
    /// Where each line came from.
    lines: Vec<PackedLine>,
    /// The lines that read as rows.
    rows: Vec<ArchiveRow>,
    /// The packed `authority.jsonl` bytes.
    authority: Vec<u8>,
}

fn folder_rows(folder: &Path, original: &Path) -> Result<FolderRows, RepairCopyError> {
    let withheld = Withheld::read(original)?;
    let (mut lines, mut rows, mut authority) = (Vec::new(), Vec::new(), Vec::new());
    let files = TABLES
        .iter()
        .map(|table| format!("authority/{}.jsonl", table.name))
        .chain([UNSORTED_FILE.to_owned()]);
    for file in files {
        let path = file.split('/').fold(folder.to_path_buf(), |path, part| path.join(part));
        let data = match std::fs::read(&path) {
            Ok(data) => data,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for (index, raw) in data.split(|byte| *byte == b'\n').enumerate() {
            let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
            if raw.is_empty() {
                continue;
            }
            let (parsed, line) = archive_line(raw, &withheld);
            lines.push(PackedLine {
                file: file.clone(),
                line: index as u64 + 1,
                table: parsed.as_ref().map(|row| row.table().name),
                key: parsed.as_ref().map(|row| row.key().into_iter().cloned().collect()).unwrap_or_default(),
            });
            rows.extend(parsed);
            authority.extend_from_slice(&line);
            authority.push(b'\n');
        }
    }
    Ok(FolderRows { lines, rows, authority })
}

/// Pack `folder` into a portable archive at `target`. Blobs come from `original`, the export the
/// folder was made from, or from [`PACKAGE_FILES`] beside it; the GM's private records from `private_records` when it exists. The
/// manifest is `manifest.json` with its counts, closure index, members and format version
/// recomputed.
pub fn pack_repair_folder(
    folder: &Path,
    original: &Path,
    private_records: &Path,
    target: &Path,
) -> Result<PackedCopy, RepairCopyError> {
    let FolderRows { lines, rows, authority } = folder_rows(folder, original)?;
    let mut packed = PackedCopy { unused_files: unused_files(folder)?, lines, ..PackedCopy::default() };
    let blob_rows = blob_rows(&rows);
    let rows = CapturedRows::from_rows(rows);
    let source = File::open(original)?;
    let zip = ZipArchive::open_file(&source).map_err(|error| unreadable(error.message()))?;
    let whole = whole_blobs(&zip)?;
    let mut output = File::create(target)?;
    let mut writer = StreamingZipWriter::new(&mut output)?;
    let mut members = Vec::new();
    write_member(&mut writer, AUTHORITY, &authority, &mut members)?;
    for BlobRow { blob_sha256 } in &blob_rows {
        let name = format!("{BLOB_PREFIX}{blob_sha256}");
        if let Some(info) = whole.get(blob_sha256) {
            copy_member(&mut writer, &zip, info, &name, &mut members)?;
        } else if let Some(data) = supplied_blob(original, blob_sha256)? {
            write_member(&mut writer, &name, &data, &mut members)?;
        } else {
            packed.missing_blobs.push(blob_sha256.clone());
        }
    }
    let private = private_records.is_file();
    if private {
        write_member(&mut writer, PRIVATE_MEMBER_NAME, &std::fs::read(private_records)?, &mut members)?;
    }
    let base = std::fs::read(folder.join(MANIFEST))
        .ok()
        .and_then(|data| json::loads(&String::from_utf8_lossy(&data)).ok())
        .unwrap_or(Json::Null);
    let encoded = remade_manifest_bytes(&base, &rows, &members);
    let mut ignored = Vec::new();
    write_member(&mut writer, MANIFEST, &encoded, &mut ignored)?;
    writer.finish()?;
    output.flush()?;
    Ok(packed)
}

/// Which part of the check a problem came from, in the order the check runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStage {
    /// Reading the folder back into an archive.
    Pack,
    /// The archive's admission, as importing a campaign file runs it.
    Admission,
    /// Opening the admitted campaign as the app does.
    Open,
    /// Fitting what is saved to the rules update that refused the campaign.
    Update,
}

/// One problem the check found. `record` is the saved record the refusal named, when the check
/// that refused knew it; `location` is where that record is in the folder, when it is there.
#[derive(Debug, Clone, PartialEq)]
pub struct RepairProblem {
    pub stage: CheckStage,
    pub code: String,
    pub message: String,
    pub diagnostics: Vec<Json>,
    pub record: Option<RecordDiagnostic>,
    pub location: Option<RepairLocation>,
}

/// A place in the repair folder: a file, its line (from 1), and the column and JSON path in that
/// line's row when the refusal named them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairLocation {
    pub file: String,
    pub line: u64,
    pub column: Option<String>,
    pub path: Option<String>,
}

/// The check's verdict: no problems means the copy can be used.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RepairCheck {
    pub problems: Vec<RepairProblem>,
    /// The SHA-256 of the archive the check packed, which names exactly what it checked.
    pub archive_sha256: Option<String>,
    /// The parts that ran, in order: a copy that can't be packed, admitted or opened stops there.
    pub stages: Vec<CheckStage>,
}

impl RepairCheck {
    pub fn passes(&self) -> bool {
        self.problems.is_empty()
    }
}

fn problem(stage: CheckStage, error: CodedError, packed: &PackedCopy) -> RepairProblem {
    let record = error.record.map(|record| *record);
    let location = record.as_ref().and_then(|record| {
        packed.locate(record).map(|line| RepairLocation {
            file: line.file.clone(),
            line: line.line,
            column: record.column.clone(),
            path: record.path.clone(),
        })
    });
    RepairProblem {
        stage,
        code: error.code,
        message: error.message,
        diagnostics: error.diagnostics,
        record,
        location,
    }
}

/// A problem the pack itself found, about the folder as a whole.
fn pack_problem(code: &str, message: String) -> RepairProblem {
    RepairProblem {
        stage: CheckStage::Pack,
        code: code.into(),
        message,
        diagnostics: Vec::new(),
        record: None,
        location: None,
    }
}

fn coded(error: sylvia_store::StoreError) -> CodedError {
    match error {
        sylvia_store::StoreError::Coded(coded) => coded,
        other => CodedError::new("internal_error", other.to_string()),
    }
}

/// A file's SHA-256, read in chunks.
pub fn file_sha256(path: &Path) -> Result<String, RepairCopyError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; READ_CHUNK];
    loop {
        let read = std::io::Read::read(&mut file, &mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Pack `folder`, admit the archive into a disposable store under `scratch` and open it there
/// the way the app opens a campaign. `update` is the package snapshot, as an exported archive, of
/// the rules update that refused the campaign: what is saved has to fit it too. `scratch` is emptied first and removed when the check ends,
/// whether it passes, finds problems or fails; one that can't go yet goes at the next check or
/// start-up.
pub async fn check_repair_folder(
    folder: &Path,
    original: &Path,
    private_records: &Path,
    scratch: &Path,
    update: Option<&[u8]>,
) -> Result<RepairCheck, RepairCopyError> {
    let checked = check_in_scratch(folder, original, private_records, scratch, update).await;
    // The verdict stands whether or not the scratch folder can go now.
    let _ = std::fs::remove_dir_all(scratch);
    checked
}

async fn check_in_scratch(
    folder: &Path,
    original: &Path,
    private_records: &Path,
    scratch: &Path,
    update: Option<&[u8]>,
) -> Result<RepairCheck, RepairCopyError> {
    if scratch.exists() {
        std::fs::remove_dir_all(scratch)?;
    }
    std::fs::create_dir_all(scratch)?;
    let archive = scratch.join("repair.sylvia-gm-campaign");
    let packed = pack_repair_folder(folder, original, private_records, &archive)?;
    let mut check = RepairCheck { archive_sha256: Some(file_sha256(&archive)?), ..RepairCheck::default() };
    for file in &packed.unused_files {
        check.problems.push(pack_problem(
            "repair_file_unused",
            format!("{file} isn't part of the campaign's portable form, so the check didn't use it"),
        ));
    }
    for sha256 in &packed.missing_blobs {
        check.problems.push(pack_problem(
            "repair_blob_missing",
            format!(
                "package_blobs names {sha256}, which the original copy doesn't hold whole and no package \
                 installed here has; importing that package again puts it back"
            ),
        ));
    }
    check.problems.extend(package_edits(folder, original)?);
    let database: PathBuf = scratch.join("authority.sqlite3");
    let opened = database.clone();
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&opened, None))
            .map_err(unreadable)?;
    let result = open_checks(&store, &archive, &packed, update).await;
    drop(store);
    thread.join();
    let reached = match &result {
        Err(found) => found.stage,
        Ok(_) if update.is_some() => CheckStage::Update,
        Ok(_) => CheckStage::Open,
    };
    check.stages = [CheckStage::Pack, CheckStage::Admission, CheckStage::Open, CheckStage::Update]
        .into_iter()
        .filter(|stage| *stage <= reached)
        .collect();
    match result {
        Err(found) if found.code == PRIVATE_RECORDS_INVALID && private_records.is_file() => {
            let rows = private_problems(folder, original, private_records, &found)?;
            check.problems.extend(if rows.is_empty() { vec![found] } else { rows });
        }
        Err(found) => check.problems.push(found),
        Ok(found) => check.problems.extend(found),
    }
    Ok(check)
}

const PRIVATE_RECORDS_INVALID: &str = "portable_export_invalid_private_records";

/// The original export's `package_manifest_files` rows, and which blobs it holds.
fn original_package_files(original: &Path) -> Result<Vec<(String, String)>, RepairCopyError> {
    let source = File::open(original)?;
    let zip = ZipArchive::open_file(&source).map_err(|error| unreadable(error.message()))?;
    let blobs = whole_blobs(&zip)?;
    let authority = original_member(original, AUTHORITY)?.unwrap_or_default();
    let rows: Vec<ManifestFileRow> = authority
        .split(|byte| *byte == b'\n')
        .filter_map(ArchiveRow::parse_line)
        .filter(|row| row.table().name == "package_manifest_files")
        .filter_map(|row| serde_json::from_value(row.to_value()).ok())
        .collect();
    Ok(package_targets(&rows, |sha256| blobs.contains_key(sha256)))
}

/// Each file under `packages/` that differs from what the unpack wrote: changed, added or removed.
/// Packages are fixed by their hash, so the pack uses the original's blobs and such an edit would
/// do nothing; the check says so rather than let it seem to work.
fn package_edits(folder: &Path, original: &Path) -> Result<Vec<RepairProblem>, RepairCopyError> {
    let mut expected: BTreeMap<String, String> = original_package_files(original)?.into_iter().collect();
    let mut edits = Vec::new();
    let mut pending = vec![folder.join("packages")];
    while let Some(directory) = pending.pop() {
        let entries = match std::fs::read_dir(&directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error.into()),
        };
        for entry in entries {
            let path = entry?.path();
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            let relative = relative_path(folder, &path);
            let edit = match expected.remove(&relative) {
                None => "was added",
                Some(sha256) if sha256_hex(std::fs::read(&path)?) != sha256 => "was changed",
                Some(_) => continue,
            };
            edits.push((relative, edit));
        }
    }
    edits.extend(expected.into_keys().map(|relative| (relative, "was removed")));
    edits.sort();
    Ok(edits
        .into_iter()
        .map(|(file, edit)| {
            pack_problem(
                "repair_package_file_changed",
                format!(
                    "{file} {edit}, but package files are read-only in a repair: each package is fixed \
                     by its hash, so the check uses the original. To use a different package, change \
                     the campaign's lock rows (campaign_lock_memberships) instead"
                ),
            )
        })
        .collect())
}

/// The sessions the folder's `agent_sessions` rows hold.
fn folder_sessions(
    folder: &Path,
    original: &Path,
) -> Result<std::collections::HashSet<String>, RepairCopyError> {
    Ok(folder_rows(folder, original)?
        .rows
        .iter()
        .filter(|row| row.table().name == "agent_sessions")
        .filter_map(|row| row.column("session_id").and_then(Json::as_str).map(str::to_owned))
        .collect())
}

/// Admission stops at the first private row it refuses; Builder is shown every one, each as its
/// own problem with the same refusal.
fn private_problems(
    folder: &Path,
    original: &Path,
    private_records: &Path,
    found: &RepairProblem,
) -> Result<Vec<RepairProblem>, RepairCopyError> {
    let sessions = folder_sessions(folder, original)?;
    let rows = private_records::invalid_rows(&std::fs::read(private_records)?, &sessions);
    Ok(rows
        .into_iter()
        .map(|record| RepairProblem { record: Some(record), location: None, ..found.clone() })
        .collect())
}

/// One private row [`drop_private_records`] removed: its line before the drop, and its identity
/// when the row could be read.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DroppedRecord {
    pub line: u64,
    pub key: Vec<Json>,
}

/// Why [`drop_private_records`] dropped nothing.
#[derive(Debug)]
pub enum DropRefused {
    /// These lines aren't in the private records file.
    NoSuchLines(Vec<u64>),
    Copy(RepairCopyError),
}

impl From<std::io::Error> for DropRefused {
    fn from(error: std::io::Error) -> Self {
        Self::Copy(error.into())
    }
}

/// The identity a private record line holds, when it reads as a row.
fn private_key(line: &[u8]) -> Vec<Json> {
    let row: Option<Json> =
        std::str::from_utf8(line).ok().and_then(|text| serde_json::from_str(text.trim_end()).ok());
    row.map(|row| {
        ["session_id", "attempt_id", "source_order"]
            .iter()
            .map(|name| row.get(*name).cloned().unwrap_or(Json::Null))
            .collect()
    })
    .unwrap_or_default()
}

/// Remove `lines` (from 1, as the check numbers them) from the repair's copy of the GM's private
/// records, all or none, and say what went. The original export keeps every record.
pub fn drop_private_records(
    private_records: &Path,
    lines: &[u64],
) -> Result<Vec<DroppedRecord>, DropRefused> {
    let data = match std::fs::read(private_records) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let members = private_records::member_lines(&data);
    let wanted: BTreeSet<u64> = lines.iter().copied().collect();
    let missing: Vec<u64> =
        wanted.iter().copied().filter(|line| *line == 0 || *line > members.len() as u64).collect();
    if !missing.is_empty() {
        return Err(DropRefused::NoSuchLines(missing));
    }
    let (mut kept, mut dropped) = (Vec::new(), Vec::new());
    for (index, line) in members.into_iter().enumerate() {
        let number = index as u64 + 1;
        if wanted.contains(&number) {
            dropped.push(DroppedRecord { line: number, key: private_key(line) });
        } else {
            kept.extend_from_slice(line);
        }
    }
    let staged = private_records.with_extension("jsonl.dropping");
    std::fs::write(&staged, &kept)?;
    std::fs::rename(&staged, private_records)?;
    Ok(dropped)
}

/// Whether the campaign archive `archive` is admitted and opens as it is, by the checks a repaired
/// copy must pass, in a disposable store under `scratch`. What its rules would refuse in a rules
/// update doesn't count: the campaign was played with it. An error is the check's own.
pub(crate) async fn archive_opens(archive: &Path, scratch: &Path) -> Result<bool, RepairCopyError> {
    let opened = opens_in_scratch(archive, scratch).await;
    let _ = std::fs::remove_dir_all(scratch);
    opened
}

async fn opens_in_scratch(archive: &Path, scratch: &Path) -> Result<bool, RepairCopyError> {
    if scratch.exists() {
        std::fs::remove_dir_all(scratch)?;
    }
    std::fs::create_dir_all(scratch)?;
    let database = scratch.join("authority.sqlite3");
    let (store, thread) =
        StoreHandle::spawn(move || AuthorityStore::open_for_application_owner(&database, None))
            .map_err(unreadable)?;
    let result = open_checks(&store, archive, &PackedCopy::default(), None).await;
    drop(store);
    thread.join();
    match result {
        Ok(_) => Ok(true),
        Err(found) if found.code == "internal_error" => Err(unreadable(found.message)),
        Err(_) => Ok(false),
    }
}

/// Admission, then the campaign library's read, then (for a campaign with a Ruleset) the desktop
/// snapshot, the player view, the tool catalog, what a Game Master's turn reads, and everything
/// saved against the Ruleset's declarations. A copy that can't be opened stops at its first
/// refusal; one that opens has every saved thing its packages don't accept named together.
async fn open_checks(
    store: &StoreHandle,
    archive: &Path,
    packed: &PackedCopy,
    update: Option<&[u8]>,
) -> Result<Vec<RepairProblem>, RepairProblem> {
    let recovered = crate::authority::portable::recover_campaign(store, "campaign-repair-check", archive)
        .await
        .map_err(|error| problem(CheckStage::Admission, coded(error), packed))?;
    let campaign_id = recovered.campaign_id;
    // A draft Builder is still making has no Ruleset, so no package lock: the app lists it and
    // opens it in Builder's interview, never in the play view, so its check ends with the listing.
    let has_ruleset = {
        let campaign_id = campaign_id.clone();
        store
            .call(move |store| {
                Ok(store
                    .campaign_index()?
                    .into_iter()
                    .find(|record| record.campaign.campaign_id == campaign_id)
                    .map(|record| record.package_lock.is_some()))
            })
            .await
            .map_err(|error| problem(CheckStage::Open, coded(error), packed))?
    };
    if has_ruleset == Some(false) {
        return Ok(Vec::new());
    }
    crate::authority::snapshots::desktop_snapshot(store, &campaign_id, false)
        .await
        .map_err(|error| problem(CheckStage::Open, coded(error), packed))?;
    crate::authority::player_projection::player_projection(store, &campaign_id)
        .await
        .map_err(|error| problem(CheckStage::Open, error.into_coded(), packed))?;
    crate::authority::content_reads::catalog(store, &campaign_id, false)
        .await
        .map_err(|error| problem(CheckStage::Open, coded(error), packed))?;
    game_master_reads(store, &campaign_id)
        .await
        .map_err(|error| problem(CheckStage::Open, coded(error), packed))?;
    let mut problems = saved_problems(store, &campaign_id, None, packed).await?;
    if let Some(update) = update {
        let update = update.to_vec();
        let candidate = store
            .call(move |store| {
                crate::package_library::install_package_archive(store, &update, "campaign-repair-update")
            })
            .await
            .map_err(|error| problem(CheckStage::Update, coded(error), packed))?;
        for found in saved_problems(store, &campaign_id, Some(candidate.candidate_id()), packed).await? {
            // What the campaign's own packages refuse too is already listed.
            if !problems.iter().any(|own| own.record == found.record && own.message == found.message) {
                problems.push(found);
            }
        }
    }
    Ok(problems)
}

/// What every Game Master's turn in the campaign reads before the model is asked: the sessions'
/// messages, the campaign's state, whose decision it is, the player's unanswered actions, the
/// story so far and the Ruleset's guide.
async fn game_master_reads(store: &StoreHandle, campaign_id: &str) -> sylvia_store::StoreResult<()> {
    use crate::authority::{content_reads, player_reads, snapshots};
    let id = campaign_id.to_owned();
    store.call(move |store| store.campaign_session_contexts(&id, &[]).map(drop)).await?;
    snapshots::model_context_snapshot(store, campaign_id).await?;
    content_reads::model_context_owner(store, campaign_id).await?;
    player_reads::player_action_context(store, campaign_id).await?;
    player_reads::canonical_replay(store, store.narration(), campaign_id, 0).await?;
    content_reads::ruleset_gm_operating_guide(store, campaign_id).await?;
    Ok(())
}

/// Each saved character, rules value or Plan the campaign's own packages don't accept or, given
/// one, that the update's don't.
async fn saved_problems(
    store: &StoreHandle,
    campaign_id: &str,
    update: Option<&str>,
    packed: &PackedCopy,
) -> Result<Vec<RepairProblem>, RepairProblem> {
    let (stage, code) = match update {
        None => (CheckStage::Open, "repair_saved_data_invalid"),
        Some(_) => (CheckStage::Update, "repair_update_conflict"),
    };
    let conflicts = crate::authority::campaign_rules_update::saved_data_conflicts(store, campaign_id, update)
        .await
        .map_err(|error| problem(stage, error.into_coded(), packed))?;
    Ok(conflicts
        .into_iter()
        .map(|conflict| {
            let message = match conflict.detail {
                Some(detail) => format!("{}: {detail}", conflict.path),
                None => format!("{}: {}", conflict.path, conflict.message),
            };
            let mut error = CodedError::new(code, message);
            error.record = conflict.record.map(Box::new);
            problem(stage, error, packed)
        })
        .collect())
}

/// How one row differs between the original export and the repaired copy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "change", rename_all = "snake_case")]
pub enum RowChange {
    Added,
    Removed,
    /// The columns whose values differ.
    Changed {
        columns: Vec<String>,
    },
}

/// One row the repair changes, by table and key.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepairChange {
    pub table: &'static str,
    pub key: Vec<Json>,
    #[serde(flatten)]
    pub change: RowChange,
}

/// `original`'s member `name`, if it has one.
fn original_member(original: &Path, name: &str) -> Result<Option<Vec<u8>>, RepairCopyError> {
    let source = File::open(original)?;
    let zip = ZipArchive::open_file(&source).map_err(|error| unreadable(error.message()))?;
    match zip.infos().iter().find(|info| info.filename == name) {
        Some(info) => read_member(&zip, info).map(Some),
        None => Ok(None),
    }
}

/// The campaign a campaign file holds, from its own rows; `None` when its campaign row can't be
/// read. A file whose rows can't be read at all is [`RepairCopyError::Unreadable`].
pub fn original_campaign_id(original: &Path) -> Result<Option<String>, RepairCopyError> {
    Ok(original_rows(original)?
        .iter()
        .find(|(row, _)| row.table().name == "campaigns")
        .and_then(|(row, _)| row.column("campaign_id")?.as_str().map(str::to_owned)))
}

/// The rows of `original`'s `authority.jsonl`, each with its line as the archive holds it.
fn original_rows(original: &Path) -> Result<Vec<(ArchiveRow, Vec<u8>)>, RepairCopyError> {
    let data = original_member(original, AUTHORITY)?
        .ok_or_else(|| unreadable("the original export has no authority.jsonl"))?;
    Ok(data
        .split(|byte| *byte == b'\n')
        .filter_map(|line| ArchiveRow::parse_line(line).map(|row| (row, line.to_vec())))
        .collect())
}

/// The GM's private records the repair dropped: each line of the original export's private member
/// that the repair's copy lacks, in the original's order. A member that can't be read has no lines
/// to name; [`RepairChanges::private_records_unreadable`] says it is gone.
fn dropped_private_records(
    original: &Path,
    private_records: &Path,
) -> Result<Vec<RepairChange>, RepairCopyError> {
    let before = if_readable(original_member(original, PRIVATE_MEMBER_NAME))?.flatten().unwrap_or_default();
    let after = match std::fs::read(private_records) {
        Ok(data) => data,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(error.into()),
    };
    let mut remaining: BTreeMap<&[u8], usize> = BTreeMap::new();
    for line in private_records::member_lines(&after) {
        *remaining.entry(line).or_default() += 1;
    }
    let mut changes = Vec::new();
    for line in private_records::member_lines(&before) {
        match remaining.get_mut(line) {
            Some(count) if *count > 0 => *count -= 1,
            _ => changes.push(RepairChange {
                table: private_records::TABLE,
                key: private_key(line),
                change: RowChange::Removed,
            }),
        }
    }
    Ok(changes)
}

/// What a repair changes: the rows whose contents differ, and how many rows only the pack's
/// canonical form rewrote.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RepairChanges {
    pub rows: Vec<RepairChange>,
    /// Saved records whose line the pack rewrote in the standard form without changing what they
    /// hold.
    pub rewritten: usize,
    /// The original has the GM's private records but they can't be read, so the repaired campaign
    /// goes on without them.
    pub private_records_unreadable: bool,
}

impl RepairChanges {
    /// The plain line the review shows for the rewritten records, so a repair that fixed only
    /// their form never reads as no change.
    pub fn rewritten_note(&self) -> Option<String> {
        match self.rewritten {
            0 => None,
            1 => Some("1 saved record was rewritten in the standard form; its contents are the same".into()),
            count => Some(format!(
                "{count} saved records were rewritten in the standard form; their contents are the same"
            )),
        }
    }
}

/// The rows that differ between an original copy and Builder's.
pub(crate) struct ChangedRows {
    /// Each row before and after: copy rows in pack order, then removed rows in archive order.
    pub(crate) changed: Vec<(Option<ArchiveRow>, Option<ArchiveRow>)>,
    /// Rows whose contents are the same but whose packed line differs from the original's.
    pub(crate) rewritten: usize,
    /// Every row of Builder's copy.
    pub(crate) all: Vec<ArchiveRow>,
}

/// Compare the repaired `folder` with the `original` export it was made from, by the rows
/// themselves rather than the files' bytes.
pub(crate) fn changed_rows(original: &Path, folder: &Path) -> Result<ChangedRows, RepairCopyError> {
    let identity = |row: &ArchiveRow| {
        (row.table().name, Json::Array(row.key().into_iter().cloned().collect()).to_string())
    };
    let before = original_rows(original)?;
    let mut unmatched: BTreeMap<(&'static str, String), &(ArchiveRow, Vec<u8>)> =
        before.iter().map(|pair| (identity(&pair.0), pair)).collect();
    let all = folder_rows(folder, original)?.rows;
    let mut changed = Vec::new();
    let mut rewritten = 0;
    for row in &all {
        match unmatched.remove(&identity(row)) {
            None => changed.push((None, Some(row.clone()))),
            Some((old, old_line)) if changed_columns(old, row).is_empty() => {
                rewritten += usize::from(row.line() != *old_line);
            }
            Some((old, _)) => changed.push((Some(old.clone()), Some(row.clone()))),
        }
    }
    for (old, _) in &before {
        if unmatched.contains_key(&identity(old)) {
            changed.push((Some(old.clone()), None));
        }
    }
    Ok(ChangedRows { changed, rewritten, all })
}

/// The columns whose values differ.
fn changed_columns(before: &ArchiveRow, after: &ArchiveRow) -> Vec<String> {
    let changed = after.columns().filter(|(name, value)| before.column(name) != Some(value));
    let lost = before.columns().filter(|(name, _)| after.column(name).is_none());
    changed.chain(lost).map(|(name, _)| name.to_owned()).collect()
}

/// Every row the repaired `folder` adds, removes or changes against the `original` export it was
/// made from ([`changed_rows`]), then the GM's private records dropped from `private_records`.
pub fn repair_changes(
    original: &Path,
    folder: &Path,
    private_records: &Path,
) -> Result<RepairChanges, RepairCopyError> {
    let ChangedRows { changed, rewritten, .. } = changed_rows(original, folder)?;
    let mut rows = Vec::new();
    for (before, after) in &changed {
        let Some(row) = after.as_ref().or(before.as_ref()) else { continue };
        rows.push(RepairChange {
            table: row.table().name,
            key: row.key().into_iter().cloned().collect(),
            change: match (before, after) {
                (Some(before), Some(after)) => RowChange::Changed { columns: changed_columns(before, after) },
                (None, _) => RowChange::Added,
                (_, None) => RowChange::Removed,
            },
        });
    }
    rows.extend(dropped_private_records(original, private_records)?);
    let private_records_unreadable = if_readable(original_member(original, PRIVATE_MEMBER_NAME))?.is_none();
    Ok(RepairChanges { rows, rewritten, private_records_unreadable })
}

/// Whether the copy can be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Passes,
    Fails,
}

/// One problem as Builder's tools report it: where it is in the folder and what refused it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReportedProblem {
    pub stage: CheckStage,
    pub code: String,
    pub message: String,
    pub file: Option<String>,
    pub line: Option<u64>,
    pub column: Option<String>,
    pub path: Option<String>,
    /// The table and key the refusal named, when it isn't placed at a line.
    pub table: Option<String>,
    pub key: Vec<Json>,
    pub diagnostics: Vec<Json>,
    /// The one fix Sylvia offers, when the problem has one.
    pub remedy: Option<Remedy>,
}

/// A fix Sylvia offers for a problem Builder can't edit its way out of.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum Remedy {
    /// The GM's private records sit outside the workspace and can't be edited: the damaged row,
    /// at this line of that file, can only be dropped.
    DropPrivateRecords { line: u64 },
}

impl From<&RepairProblem> for ReportedProblem {
    fn from(problem: &RepairProblem) -> Self {
        let location = problem.location.as_ref();
        let record = problem.record.as_ref();
        let remedy = record
            .filter(|record| record.table.as_deref() == Some(private_records::TABLE))
            .and_then(|record| record.line)
            .map(|line| Remedy::DropPrivateRecords { line });
        Self {
            stage: problem.stage,
            code: problem.code.clone(),
            message: problem.message.clone(),
            file: location.map(|location| location.file.clone()),
            line: location.map(|location| location.line),
            column: location.and_then(|location| location.column.clone()),
            path: location.and_then(|location| location.path.clone()),
            table: record.and_then(|record| record.table.clone()),
            key: record.map(|record| record.key.clone()).unwrap_or_default(),
            diagnostics: problem.diagnostics.clone(),
            remedy,
        }
    }
}

/// `check_campaign_repair`'s reply.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct CampaignRepairCheck {
    pub status: CheckStatus,
    pub problems: Vec<ReportedProblem>,
    /// The parts of the check that ran, in order.
    pub checks_run: Vec<CheckStage>,
}

impl From<&RepairCheck> for CampaignRepairCheck {
    fn from(check: &RepairCheck) -> Self {
        Self {
            status: if check.passes() { CheckStatus::Passes } else { CheckStatus::Fails },
            problems: check.problems.iter().map(ReportedProblem::from).collect(),
            checks_run: check.stages.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{kind_of_damaged, withheld_kind};
    use sylvia_store::archive_row::ArchiveRow;

    #[test]
    fn a_damaged_records_own_kind_is_read_and_never_one_it_holds() {
        for (text, kind) in [
            (r#"{"action_id":"a","kind":"dice_roll","total":"#, Some("dice_roll")),
            (r#"{"note":"a \"kind\": \"x\", b","kind":"note","text":"cu"#, Some("note")),
            (r#"{"entries":[{"kind":"talk","text":"hel"#, None),
            (r#"{"entries":[{"kind":"talk"}],"epoch":"1"#, None),
            (r#"{"entries":[],"kind":"gm_wi"#, None),
            (r#"{"kind":7,"entries":["#, None),
            ("", None),
        ] {
            assert_eq!(kind_of_damaged(text), kind, "{text}");
        }
    }

    #[test]
    fn a_damaged_record_is_withheld_unless_it_says_it_is_something_else() {
        let withheld = |kind: &str, content: &str| {
            let row = serde_json::json!({
                "table": "agent_session_messages",
                "row": {"session_id": "s", "message_id": "m", "kind": kind, "content_json": content},
            });
            withheld_kind(&ArchiveRow::parse_line(row.to_string().as_bytes()).unwrap())
        };
        // A journal is saved with its keys in order, so what the GM was sent comes before its kind.
        let cut_early = r#"{"entries":[{"kind":"talk","text":"The vault is"#;
        assert_eq!(withheld("evidence", cut_early), Some(("gm_wire_journal", false)));
        assert_eq!(withheld("evid", cut_early), Some(("gm_wire_journal", false)));
        assert_eq!(
            withheld("evidence", r#"{"kind":"gm_native_records","records":["#),
            Some(("gm_native_records", false))
        );
        assert_eq!(withheld("evidence", r#"{"kind":"dice_roll","total":"#), None);
        assert_eq!(withheld("talk", r#"{"text":"The door op"#), None);
    }
}
