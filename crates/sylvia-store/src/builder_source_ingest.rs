//! Bounded local source ingestion for Builder sessions, from `builder_source_ingestion.py`:
//! `ingest_builder_sources` and `rollback_builder_source_batch`, with `_read_regular_source`,
//! `_extract_pdf`, `_extract_source` and `_source_identity`. The purge half of the same module is
//! `crate::builder_sources`.
//!
//! Selected host paths are read only here. The workspace keeps the extracted text under opaque
//! source identities (`.builder-sources/batch-<id>/source-<id>.txt`), so original paths and
//! names never reach provider context. A batch is published all at once (staged, then renamed);
//! the same batch again is a replay, checked byte for byte.
//!
//! PDF text comes from `pdf-extract` on `lopdf` where Python uses `pypdf` (differences row NEXT):
//! the extracted text can differ, but the same files are accepted and refused. Before the text
//! is read, a PDF is refused, in `pypdf`'s order and with its messages, when it is encrypted (an
//! `/Encrypt` trailer, even one the empty password opens), outside 1 to 512 pages, or malformed:
//! what `lopdf`'s strict load refuses (among it every stream declaring more than
//! [`MAX_PDF_STREAM_BYTES`], which `pypdf` refuses too: no file within the byte limit holds one,
//! so its length is wrong) or objects nested [`MAX_PDF_NESTING`] or more deep (deeper than `lopdf`
//! reads; past `pypdf`'s `RecursionError`, which it reports as a read error, Python refuses them
//! too). A FlateDecode stream
//! inflating past that size is never inflated: where a page's text would read it (its contents,
//! fonts or non-image XObjects, on a page with resources), the PDF exceeds the parsing limits, as
//! `pypdf`'s `LimitReachedError` there does; anywhere else it is emptied, as `pypdf` never reads
//! it. The extraction runs on its own thread with a large stack, and a panic in it is a malformed
//! PDF, so no file can bring the owner down.

use crate::builder_sources::SOURCE_DIRECTORY;
use crate::error::{command_rejected, StoreError, StoreResult};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use sylvia_base::hash::sha256_hex;

/// `MAX_SOURCE_FILES`.
pub const MAX_SOURCE_FILES: usize = 8;
/// `MAX_SOURCE_BYTES`.
pub const MAX_SOURCE_BYTES: u64 = 32 * 1024 * 1024;
/// `MAX_EXTRACTED_CHARS`.
pub const MAX_EXTRACTED_CHARS: usize = 2_000_000;
/// `MAX_PDF_PAGES`.
pub const MAX_PDF_PAGES: usize = 512;
/// `pypdf`'s per-stream limits (`MAX_DECLARED_STREAM_LENGTH`, `ZLIB_MAX_OUTPUT_LENGTH`, ...).
pub const MAX_PDF_STREAM_BYTES: u64 = 75_000_000;
/// The nesting (arrays and dictionaries, counted from the outermost) refused as malformed.
/// `lopdf` reads at most 99 levels (its `MAX_NESTING_DEPTH` of 100 parsed objects) and drops an
/// object nested deeper, so 100 or more is refused before it loads. `pypdf` reads deeper, up to
/// its `RecursionError` (reported as malformed), which counts its callers' frames too: called
/// straight into the ingestion it reads 493 levels and refuses 494. A file nested from 100 to
/// that depth is refused here though Python reads it (differences row).
pub const MAX_PDF_NESTING: usize = 100;

const TEXT_EXTENSIONS: [&str; 6] = [".txt", ".md", ".json", ".yaml", ".yml", ".csv"];

/// `IngestedBuilderSource`: one path-free source projection backed by an opaque workspace file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestedBuilderSource {
    pub source_id: String,
    pub media_type: String,
    pub content_sha256: String,
    pub byte_count: u64,
    pub char_count: usize,
    pub page_count: Option<usize>,
    pub workspace_path: String,
}

impl IngestedBuilderSource {
    /// `safe_projection()`.
    pub fn safe_projection(&self) -> sylvia_base::JsonMap {
        let mut projection = sylvia_base::JsonMap::new();
        projection.insert("source_id".into(), self.source_id.as_str().into());
        projection.insert("media_type".into(), self.media_type.as_str().into());
        projection.insert("content_sha256".into(), self.content_sha256.as_str().into());
        projection.insert("byte_count".into(), self.byte_count.into());
        projection.insert("char_count".into(), self.char_count.into());
        projection.insert("page_count".into(), self.page_count.map_or(sylvia_base::Json::Null, Into::into));
        projection.insert("workspace_path".into(), self.workspace_path.as_str().into());
        projection
    }
}

/// `IngestedBuilderSourceBatch`: one atomically published, rollback-capable batch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IngestedBuilderSourceBatch {
    pub sources: Vec<IngestedBuilderSource>,
    pub batch_path: PathBuf,
    /// Whether this call published it (a replay did not).
    pub created: bool,
}

/// `_is_link_or_reparse(path)`, with its refusal for a path it cannot read.
fn is_link_or_reparse(path: &Path) -> StoreResult<bool> {
    let details = std::fs::symlink_metadata(path)
        .map_err(|_| command_rejected("Selected Builder source is unavailable"))?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
        Ok(details.file_type().is_symlink() || details.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    #[cfg(not(windows))]
    {
        Ok(details.file_type().is_symlink())
    }
}

/// `Path(source).expanduser()`: a leading `~` is the user's home folder.
fn expand_user(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    if text == "~" || text.starts_with("~/") || text.starts_with("~\\") {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
        if let Some(home) = home {
            return PathBuf::from(home).join(text[1..].trim_start_matches(['/', '\\']));
        }
    }
    path.to_path_buf()
}

/// `Path.resolve(strict=False)`: absolute, with every existing link resolved, in Python's
/// spelling (no `\\?\` prefix on Windows).
fn resolve(path: &Path) -> PathBuf {
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    match std::fs::canonicalize(&absolute) {
        Ok(canonical) => {
            let text = canonical.to_string_lossy();
            match text.strip_prefix(r"\\?\UNC\") {
                Some(rest) => PathBuf::from(format!(r"\\{rest}")),
                None => text.strip_prefix(r"\\?\").map_or(canonical.clone(), PathBuf::from),
            }
        }
        Err(_) => absolute,
    }
}

/// `_read_regular_source(path, remaining_bytes)`.
fn read_regular_source(path: &Path, remaining: u64) -> StoreResult<Vec<u8>> {
    if is_link_or_reparse(path)? {
        return Err(command_rejected("Selected Builder source cannot be a link or reparse point"));
    }
    let unavailable = || command_rejected("Selected Builder source is unavailable");
    let mut file = std::fs::File::open(path).map_err(|_| unavailable())?;
    let details = file.metadata().map_err(|_| unavailable())?;
    // Python's `path.open("rb")` fails on a directory everywhere (`IsADirectoryError` on Linux,
    // `PermissionError` on Windows), so it is unavailable; `File::open` opens one on Linux.
    if details.is_dir() {
        return Err(unavailable());
    }
    if !details.is_file() {
        return Err(command_rejected("Selected Builder source is not a regular file"));
    }
    let too_large = || command_rejected("Selected Builder sources exceed the import byte limit");
    if details.len() > remaining {
        return Err(too_large());
    }
    let mut payload = Vec::new();
    (&mut file).take(remaining + 1).read_to_end(&mut payload).map_err(|_| unavailable())?;
    let mut extra = [0u8; 1];
    if payload.len() as u64 > remaining || file.read(&mut extra).map_err(|_| unavailable())? != 0 {
        return Err(too_large());
    }
    Ok(payload)
}

/// One PDF refusal, in the words `_extract_pdf` uses.
enum PdfRefusal {
    Encrypted,
    PageBounds,
    TextLimit,
    ParsingLimits,
    Malformed,
    NoTextLayer,
}

impl PdfRefusal {
    fn error(self) -> StoreError {
        command_rejected(match self {
            Self::Encrypted => "Encrypted PDF sources are not supported",
            Self::PageBounds => "PDF source exceeds the supported page bounds",
            Self::TextLimit => "Builder sources exceed the extracted-text limit",
            Self::ParsingLimits => "PDF source exceeds the supported parsing limits",
            Self::Malformed => "Selected PDF source is malformed or unsupported",
            Self::NoTextLayer => "PDF source has no extractable text layer",
        })
    }
}

/// The deepest array (`[`) or dictionary (`<<`) nesting in a PDF's objects, skipping strings,
/// comments and stream bodies. `pypdf` reads nested objects recursively; this bounds the same.
fn pdf_nesting(payload: &[u8]) -> usize {
    let (mut depth, mut deepest, mut at) = (0usize, 0usize, 0usize);
    while at < payload.len() {
        match payload[at] {
            b'%' => {
                while at < payload.len() && payload[at] != b'\n' && payload[at] != b'\r' {
                    at += 1;
                }
            }
            b'(' => {
                let mut level = 1;
                at += 1;
                while at < payload.len() && level > 0 {
                    match payload[at] {
                        b'\\' => at += 1,
                        b'(' => level += 1,
                        b')' => level -= 1,
                        _ => {}
                    }
                    at += 1;
                }
                continue;
            }
            b'[' => {
                depth += 1;
                deepest = deepest.max(depth);
            }
            b']' => depth = depth.saturating_sub(1),
            b'<' if payload.get(at + 1) == Some(&b'<') => {
                depth += 1;
                deepest = deepest.max(depth);
                at += 1;
            }
            b'>' if payload.get(at + 1) == Some(&b'>') => {
                depth = depth.saturating_sub(1);
                at += 1;
            }
            b's' if payload[at..].starts_with(b"stream")
                && (at == 0 || !payload[at - 1].is_ascii_alphabetic()) =>
            {
                match payload[at..].windows(9).position(|window| window == b"endstream") {
                    Some(end) => at += end + 9,
                    None => at = payload.len(),
                }
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    deepest
}

/// `pypdf`'s decompression limit: a FlateDecode stream inflating past [`MAX_PDF_STREAM_BYTES`] is
/// emptied, never inflated in full, and its identity returned, for [`page_read_refusal`].
fn apply_stream_limits(document: &mut lopdf::Document) -> std::collections::HashSet<lopdf::ObjectId> {
    let mut over_limit = std::collections::HashSet::new();
    for (id, object) in document.objects.iter_mut() {
        let lopdf::Object::Stream(stream) = object else { continue };
        let filters: Vec<Vec<u8>> = match stream.dict.get(b"Filter") {
            Ok(lopdf::Object::Name(name)) => vec![name.clone()],
            Ok(lopdf::Object::Array(items)) => {
                items.iter().filter_map(|item| item.as_name().ok().map(<[u8]>::to_vec)).collect()
            }
            _ => Vec::new(),
        };
        if filters.first().is_some_and(|first| first == b"FlateDecode") {
            let mut inflated =
                flate2::read::ZlibDecoder::new(stream.content.as_slice()).take(MAX_PDF_STREAM_BYTES + 1);
            let mut counted = 0u64;
            let mut buffer = [0u8; 64 * 1024];
            while let Ok(read) = inflated.read(&mut buffer) {
                if read == 0 {
                    break;
                }
                counted += read as u64;
            }
            if counted > MAX_PDF_STREAM_BYTES {
                stream.dict.remove(b"Filter");
                stream.dict.remove(b"DecodeParms");
                stream.set_content(Vec::new());
                over_limit.insert(*id);
            }
        }
    }
    over_limit
}

fn resolved<'a>(document: &'a lopdf::Document, object: &'a lopdf::Object) -> &'a lopdf::Object {
    document.dereference(object).map_or(object, |(_, target)| target)
}

/// `page.get_inherited("/Resources")`: the page's own entry, or the nearest ancestor's.
fn inherited_resources<'a>(
    document: &'a lopdf::Document,
    page: &'a lopdf::Dictionary,
) -> Option<&'a lopdf::Object> {
    let mut node = page;
    let mut seen = std::collections::HashSet::new();
    loop {
        if let Ok(resources) = node.get(b"Resources") {
            return Some(resolved(document, resources));
        }
        let parent = node.get(b"Parent").and_then(lopdf::Object::as_reference).ok()?;
        if !seen.insert(parent) {
            return None;
        }
        node = document.get_dictionary(parent).ok()?;
    }
}

/// Whether `lopdf` read this object as a bare dictionary where the file has a stream: when a
/// stream's `/Length` does not end at `endstream`, its parser falls back to the dictionary alone.
/// `pypdf`'s strict reader refuses that stream when it reads it.
fn is_unread_stream(
    payload: &[u8],
    document: &lopdf::Document,
    id: lopdf::ObjectId,
    object: &lopdf::Object,
) -> bool {
    if !matches!(object, lopdf::Object::Dictionary(_)) {
        return false;
    }
    let Some(lopdf::xref::XrefEntry::Normal { offset, .. }) = document.reference_table.get(id.0) else {
        return false;
    };
    let Some(body) = payload.get(*offset as usize..) else { return false };
    let body = &body[..body.windows(6).position(|window| window == b"endobj").unwrap_or(body.len())];
    body.windows(2).enumerate().any(|(at, window)| {
        if window != b">>" {
            return false;
        }
        let rest = &body[at + 2..];
        let start = rest.iter().position(|byte| !b" \t\r\n\x0c\0".contains(byte)).unwrap_or(rest.len());
        rest[start..].starts_with(b"stream") && matches!(rest.get(start + 6), Some(b'\r' | b'\n'))
    })
}

/// What `pypdf`'s `extract_text` for this page raises from the objects it reads, which it reads
/// only then: nothing on a page without resources (it returns ""), else whatever its contents,
/// fonts or non-image XObjects reach. A stream inflating past the limit is its
/// `LimitReachedError` (the parsing limits); an object in the cross-reference table that `lopdf`
/// could not read, or a stream it read as a bare dictionary (one whose `/Length` does not end at
/// `endstream`), is its read error (malformed). (`pypdf` reads a form XObject only where the
/// contents invoke it; this counts every one listed.)
fn page_read_refusal(
    payload: &[u8],
    document: &lopdf::Document,
    page_id: lopdf::ObjectId,
    over_limit: &std::collections::HashSet<lopdf::ObjectId>,
) -> Option<PdfRefusal> {
    let page = document.get_dictionary(page_id).ok()?;
    let Some(lopdf::Object::Dictionary(resources)) = inherited_resources(document, page) else { return None };
    if resources.is_empty() {
        return None;
    }
    let mut pending: Vec<&lopdf::Object> = Vec::new();
    if let Ok(contents) = page.get(b"Contents") {
        pending.push(contents);
    }
    if let Ok(fonts) = resources.get(b"Font") {
        pending.push(fonts);
    }
    if let Ok(lopdf::Object::Dictionary(xobjects)) =
        resources.get(b"XObject").map(|object| resolved(document, object))
    {
        for (_, xobject) in xobjects.iter() {
            let image = matches!(resolved(document, xobject), lopdf::Object::Stream(stream)
                if stream.dict.get(b"Subtype").and_then(lopdf::Object::as_name).is_ok_and(|name| name == b"Image"));
            if !image {
                pending.push(xobject);
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    while let Some(object) = pending.pop() {
        match object {
            lopdf::Object::Reference(id) => {
                if over_limit.contains(id) {
                    return Some(PdfRefusal::ParsingLimits);
                }
                if seen.insert(*id) {
                    match document.objects.get(id) {
                        Some(target) if is_unread_stream(payload, document, *id, target) => {
                            return Some(PdfRefusal::Malformed)
                        }
                        Some(target) => pending.push(target),
                        None if matches!(
                            document.reference_table.get(id.0),
                            Some(
                                lopdf::xref::XrefEntry::Normal { .. }
                                    | lopdf::xref::XrefEntry::Compressed { .. }
                            )
                        ) =>
                        {
                            return Some(PdfRefusal::Malformed)
                        }
                        None => {}
                    }
                }
            }
            lopdf::Object::Array(items) => pending.extend(items.iter()),
            lopdf::Object::Dictionary(entries) => {
                pending.extend(
                    entries.iter().filter(|(key, _)| key.as_slice() != b"Parent").map(|(_, value)| value),
                );
            }
            lopdf::Object::Stream(stream) => {
                pending.extend(
                    stream.dict.iter().filter(|(key, _)| key.as_slice() != b"Parent").map(|(_, value)| value),
                );
            }
            _ => {}
        }
    }
    None
}

fn extract_pdf_on_this_thread(payload: &[u8]) -> Result<(String, usize), PdfRefusal> {
    if pdf_nesting(payload) >= MAX_PDF_NESTING {
        return Err(PdfRefusal::Malformed);
    }
    let options = lopdf::LoadOptions { strict: true, ..lopdf::LoadOptions::default() };
    let mut document =
        lopdf::Document::load_mem_with_options(payload, options).map_err(|_| PdfRefusal::Malformed)?;
    if document.is_encrypted() || document.was_encrypted() || document.trailer.has(b"Encrypt") {
        return Err(PdfRefusal::Encrypted);
    }
    let page_count = document.get_pages().len();
    if page_count == 0 || page_count > MAX_PDF_PAGES {
        return Err(PdfRefusal::PageBounds);
    }
    let over_limit = apply_stream_limits(&mut document);
    // `page.extract_text() or ""` for each page: a page `pdf-extract` cannot read gives no text,
    // as one `pypdf` cannot read does.
    let mut pages = Vec::with_capacity(page_count);
    let mut extracted_chars = 0usize;
    for (page_number, page_id) in document.get_pages() {
        if let Some(refusal) = page_read_refusal(payload, &document, page_id, &over_limit) {
            return Err(refusal);
        }
        let mut text = String::new();
        {
            let mut output = pdf_extract::PlainTextOutput::new(&mut text);
            if pdf_extract::output_doc_page(&document, &mut output, page_number).is_err() {
                text.clear();
            }
        }
        extracted_chars += text.chars().count();
        if extracted_chars > MAX_EXTRACTED_CHARS {
            return Err(PdfRefusal::TextLimit);
        }
        pages.push(text);
    }
    let extracted = pages.join("\n\n");
    if sylvia_base::text::strip(&extracted).is_empty() {
        return Err(PdfRefusal::NoTextLayer);
    }
    Ok((extracted, page_count))
}

/// `_extract_pdf(payload)`: the text layer of an unencrypted 1-to-512-page PDF.
fn extract_pdf(payload: &[u8]) -> StoreResult<(String, usize)> {
    let data = payload.to_vec();
    let worker = std::thread::Builder::new()
        .name("builder-pdf-source".into())
        .stack_size(256 * 1024 * 1024)
        .spawn(move || std::panic::catch_unwind(|| extract_pdf_on_this_thread(&data)))
        .map_err(|error| StoreError::Other(error.to_string()))?;
    match worker.join() {
        Ok(Ok(result)) => result.map_err(PdfRefusal::error),
        _ => Err(PdfRefusal::Malformed.error()),
    }
}

/// `path.suffix.casefold()`.
fn suffix(path: &Path) -> String {
    let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    let trimmed = name.trim_start_matches('.');
    match trimmed.rfind('.') {
        Some(at) if at + 1 < trimmed.len() => sylvia_base::text::casefold(&trimmed[at..]),
        _ => String::new(),
    }
}

/// `_extract_source(path, payload)`: the text, its media type and a PDF's page count.
fn extract_source(path: &Path, payload: &[u8]) -> StoreResult<(String, &'static str, Option<usize>)> {
    let extension = suffix(path);
    if TEXT_EXTENSIONS.contains(&extension.as_str()) {
        let text = String::from_utf8(payload.to_vec())
            .map_err(|_| command_rejected("Text Builder source is not valid UTF-8"))?;
        if sylvia_base::text::strip(&text).is_empty() {
            return Err(command_rejected("Text Builder source is empty or unusable"));
        }
        return Ok((text, "text/plain; charset=utf-8", None));
    }
    if extension == ".pdf" {
        let (text, pages) = extract_pdf(payload)?;
        return Ok((text, "application/pdf", Some(pages)));
    }
    Err(command_rejected("Selected Builder source type is not supported"))
}

/// `_source_identity(media_type, payload)`: `source-<24 hex>` and the content's SHA-256.
fn source_identity(media_type: &str, payload: &[u8]) -> (String, String) {
    let content_sha256 = sha256_hex(payload);
    let mut keyed = media_type.as_bytes().to_vec();
    keyed.push(0);
    keyed.extend_from_slice(&hex::decode(&content_sha256).expect("hex"));
    (format!("source-{}", &sha256_hex(&keyed)[..24]), content_sha256)
}

/// `tempfile.mkdtemp(dir=parent, prefix=prefix)`: a new directory with a random name.
fn make_temporary_directory(parent: &Path, prefix: &str) -> std::io::Result<PathBuf> {
    for _ in 0..100 {
        let mut random = [0u8; 6];
        getrandom::getrandom(&mut random).map_err(|error| std::io::Error::other(error.to_string()))?;
        let path = parent.join(format!("{prefix}{}", hex::encode(random)));
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut builder = std::fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        match builder.create(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, "No usable temporary directory name found"))
}

/// `ingest_builder_sources(workspace, source_paths, batch_id=...)`: one all-or-nothing bounded
/// batch extracted into an opaque workspace subtree.
pub fn ingest_builder_sources(
    workspace: &Path,
    source_paths: &[PathBuf],
    batch_id: Option<&str>,
) -> StoreResult<IngestedBuilderSourceBatch> {
    if !(1..=MAX_SOURCE_FILES).contains(&source_paths.len()) {
        return Err(command_rejected("Select between one and eight Builder source files"));
    }
    let mut resolved_inputs = Vec::new();
    let mut seen_inputs = std::collections::HashSet::new();
    for source in source_paths {
        let selected = expand_user(source);
        if is_link_or_reparse(&selected)? {
            return Err(command_rejected("Selected Builder source cannot be a link or reparse point"));
        }
        let resolved = resolve(&selected);
        if !seen_inputs.insert(sylvia_base::text::casefold(&resolved.to_string_lossy())) {
            return Err(command_rejected("Builder source selection contains a duplicate path"));
        }
        resolved_inputs.push(resolved);
    }
    struct Extracted {
        source_id: String,
        media_type: &'static str,
        content_sha256: String,
        byte_count: u64,
        char_count: usize,
        page_count: Option<usize>,
        text: String,
    }
    let mut extracted_sources: Vec<Extracted> = Vec::new();
    let (mut consumed, mut extracted_chars) = (0u64, 0usize);
    let mut seen_source_ids = std::collections::HashSet::new();
    for source in &resolved_inputs {
        let payload = read_regular_source(source, MAX_SOURCE_BYTES - consumed)?;
        consumed += payload.len() as u64;
        let (text, media_type, page_count) = extract_source(source, &payload)?;
        let char_count = text.chars().count();
        extracted_chars += char_count;
        if extracted_chars > MAX_EXTRACTED_CHARS {
            return Err(command_rejected("Builder sources exceed the extracted-text limit"));
        }
        let (source_id, content_sha256) = source_identity(media_type, &payload);
        if !seen_source_ids.insert(source_id.clone()) {
            return Err(command_rejected("Builder source selection contains duplicate content"));
        }
        extracted_sources.push(Extracted {
            source_id,
            media_type,
            content_sha256,
            byte_count: payload.len() as u64,
            char_count,
            page_count,
            text,
        });
    }
    let batch_identity = match batch_id {
        None => {
            let mut ordered: Vec<&Extracted> = extracted_sources.iter().collect();
            ordered.sort_by(|left, right| left.source_id.cmp(&right.source_id));
            let joined: Vec<&[u8]> = ordered.iter().map(|item| item.content_sha256.as_bytes()).collect();
            sha256_hex(joined.join(&0u8))[..24].to_owned()
        }
        Some(batch_id) => sha256_hex(batch_id.as_bytes())[..24].to_owned(),
    };
    let batch_name = format!("batch-{batch_identity}");
    let prepared: Vec<(IngestedBuilderSource, String)> = extracted_sources
        .into_iter()
        .map(|item| {
            let workspace_path = format!("{SOURCE_DIRECTORY}/{batch_name}/{}.txt", item.source_id);
            (
                IngestedBuilderSource {
                    source_id: item.source_id,
                    media_type: item.media_type.to_owned(),
                    content_sha256: item.content_sha256,
                    byte_count: item.byte_count,
                    char_count: item.char_count,
                    page_count: item.page_count,
                    workspace_path,
                },
                item.text,
            )
        })
        .collect();
    let sources = || prepared.iter().map(|(source, _)| source.clone()).collect::<Vec<_>>();
    let unavailable = || command_rejected("Builder source workspace is unavailable");
    std::fs::create_dir_all(workspace).map_err(|_| unavailable())?;
    if is_link_or_reparse(workspace)? {
        return Err(command_rejected("Builder workspace cannot be a link or reparse point"));
    }
    let workspace_root = resolve(workspace);
    let source_root = workspace_root.join(SOURCE_DIRECTORY);
    let destination_root = source_root.join(&batch_name);
    let mut staging: Option<PathBuf> = None;
    let published = (|| -> StoreResult<bool> {
        std::fs::create_dir_all(&source_root).map_err(|_| unavailable())?;
        if is_link_or_reparse(&source_root)? {
            return Err(command_rejected("Builder source workspace cannot be a link or reparse point"));
        }
        if destination_root.exists() {
            if is_link_or_reparse(&destination_root)? || !destination_root.is_dir() {
                return Err(command_rejected("Builder source batch identity is unsafe"));
            }
            let expected: std::collections::BTreeMap<String, &[u8]> = prepared
                .iter()
                .map(|(source, text)| (format!("{}.txt", source.source_id), text.as_bytes()))
                .collect();
            let entries: Vec<PathBuf> = std::fs::read_dir(&destination_root)
                .map_err(|_| unavailable())?
                .map(|entry| entry.map(|entry| entry.path()))
                .collect::<Result<_, _>>()
                .map_err(|_| unavailable())?;
            let names: std::collections::BTreeSet<String> = entries
                .iter()
                .map(|entry| entry.file_name().unwrap_or_default().to_string_lossy().into_owned())
                .collect();
            let mut differs = names != expected.keys().cloned().collect();
            for entry in &entries {
                if differs {
                    break;
                }
                if !entry.is_file() || is_link_or_reparse(entry)? {
                    differs = true;
                    break;
                }
            }
            if !differs {
                for entry in &entries {
                    let name = entry.file_name().unwrap_or_default().to_string_lossy().into_owned();
                    if std::fs::read(entry).map_err(|_| unavailable())? != expected[&name] {
                        differs = true;
                        break;
                    }
                }
            }
            if differs {
                return Err(command_rejected("Builder source ingestion identity was reused differently"));
            }
            return Ok(false);
        }
        let staged =
            make_temporary_directory(&source_root, &format!(".{batch_name}-")).map_err(|_| unavailable())?;
        staging = Some(staged.clone());
        for (source, text) in &prepared {
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(staged.join(format!("{}.txt", source.source_id)))
                .map_err(|_| unavailable())?;
            file.write_all(text.as_bytes()).map_err(|_| unavailable())?;
            file.flush().map_err(|_| unavailable())?;
            file.sync_all().map_err(|_| unavailable())?;
        }
        crate::builder_sources::replace(&staged, &destination_root).map_err(|_| unavailable())?;
        staging = None;
        Ok(true)
    })();
    if let Some(staged) = staging {
        let _ = std::fs::remove_dir_all(staged);
    }
    let created = published?;
    Ok(IngestedBuilderSourceBatch { sources: sources(), batch_path: destination_root, created })
}

/// `rollback_builder_source_batch(batch)`: remove only a batch this failed command published.
pub fn rollback_builder_source_batch(batch: &IngestedBuilderSourceBatch) -> StoreResult<()> {
    if !batch.created || !batch.batch_path.exists() {
        return Ok(());
    }
    if is_link_or_reparse(&batch.batch_path)? {
        return Err(command_rejected("Builder source batch could not be rolled back safely"));
    }
    let failed = || command_rejected("Builder source batch could not be rolled back");
    std::fs::remove_dir_all(&batch.batch_path).map_err(|_| failed())?;
    if let Some(source_root) = batch.batch_path.parent() {
        if source_root.exists() && std::fs::read_dir(source_root).map_err(|_| failed())?.next().is_none() {
            std::fs::remove_dir(source_root).map_err(|_| failed())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flate_stream(inflated: usize) -> lopdf::Object {
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        let chunk = vec![b' '; 1 << 20];
        let mut left = inflated;
        while left > 0 {
            let take = left.min(chunk.len());
            encoder.write_all(&chunk[..take]).unwrap();
            left -= take;
        }
        let mut dict = lopdf::Dictionary::new();
        dict.set("Filter", lopdf::Object::Name(b"FlateDecode".to_vec()));
        lopdf::Object::Stream(lopdf::Stream::new(dict, encoder.finish().unwrap()))
    }

    /// A selected folder is unavailable, as Python's `path.open("rb")` refuses it on every
    /// platform; on Linux `File::open` opens a directory, so this is where the check matters.
    #[test]
    fn a_directory_is_unavailable() {
        let folder =
            std::env::temp_dir().join(format!("sylvia-builder-source-folder-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let answer = read_regular_source(&folder, MAX_SOURCE_BYTES);
        let _ = std::fs::remove_dir(&folder);
        let message = answer.err().and_then(|error| error.rejection()).map(|coded| coded.message);
        assert_eq!(message.as_deref(), Some("Selected Builder source is unavailable"));
    }

    /// The paired run cannot see it (an emptied stream and an inflated one of spaces give the same
    /// answers): a stream inflating past the limit is emptied and named, one at it is untouched.
    #[test]
    fn a_stream_past_the_limit_is_emptied() {
        let mut document = lopdf::Document::with_version("1.7");
        let at_limit = document.add_object(flate_stream(MAX_PDF_STREAM_BYTES as usize));
        let past_limit = document.add_object(flate_stream(MAX_PDF_STREAM_BYTES as usize + 1));
        let kept = document.get_object(at_limit).unwrap().as_stream().unwrap().content.clone();
        let over_limit = apply_stream_limits(&mut document);
        assert_eq!(over_limit, std::collections::HashSet::from([past_limit]));
        let emptied = document.get_object(past_limit).unwrap().as_stream().unwrap();
        assert!(emptied.content.is_empty() && !emptied.dict.has(b"Filter"));
        assert_eq!(document.get_object(at_limit).unwrap().as_stream().unwrap().content, kept);
    }
}
