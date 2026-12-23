//! The native libraries the Windows speech runtime loads, staged exactly as the product ships
//! them, and the import libraries the `dictation` build links against.
//!
//!     cargo xtask dictation-natives <new or empty folder> [--downloads <folder>]
//!
//! It writes `<folder>/native/` (the eight files `dictation::speech::verify` checks, which the
//! owner loads from `SYLVIA_DICTATION_NATIVE_DIR` in development and from `resources/native` when
//! packaged) and `<folder>/ct2-lib/` (`LIBRARY_PATH` for the `dictation` build). Every input is
//! pinned by SHA-256 before anything is written from it:
//!
//! - the FFmpeg 8.1.2 LGPL `swresample-6.dll` and `avutil-60.dll`: recovered from the public
//!   v0.3.0-alpha.2 portable release, whose owner carried the project's own LGPL build of all
//!   seven FFmpeg libraries, after its source supplement and codec notices are checked against
//!   `licenses/dictation` (the old owner is read as an archive and never run);
//! - NumPy's OpenBLAS, CTranslate2 (with Intel's OpenMP runtime), ONNX Runtime and Silero VAD:
//!   copied out of the exact cp312 Windows wheels 0.4.1 shipped (their files differ by
//!   interpreter version), downloaded from PyPI;
//! - `ctranslate2.lib`: generated from the DLL's exports with MSVC's `dumpbin` and `lib`, with
//!   empty `cpu_features`, `cublas` and `cublasLt` libraries for the names ct2rs 0.10.2's `system`
//!   link step always emits (build.rs `link_system_libraries`; nothing references them).
//!
//! Windows only (curl.exe and the MSVC Build Tools). `--downloads` keeps the downloads in a
//! folder of their own, so a second staging reuses them once their hashes check.

use crate::fail;
use crate::layout::zip_members;
use crate::util::{self, error, parse_json, read, sha256, Context, Result};
use flate2::read::ZlibDecoder;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The files the Windows speech runtime loads, by SHA-256 (docs/rust-port/third-party-ports.md).
pub(crate) const SPEECH_NATIVES: [(&str, &str); 8] = [
    ("swresample-6.dll", "3d950dfb94a55fc3b25fdd55ea4c49aa0361506d0c304d2615d3fa49a21634ad"),
    ("avutil-60.dll", "4afe3a74c43b9860d64ebdbdaef30b8758d907a1d3128ff8fc0e28d3b7227008"),
    (
        "libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll",
        "ed4f167a5330424524f45258e7ca2c8d7f03c0cba1f30ee4985553ac1f88ecf8",
    ),
    ("ctranslate2.dll", "ca1127837d032bf8217d0cbcd68e8cef1f93bda3111eff00ced98795d9e51160"),
    ("libiomp5md.dll", "982233366b0afcda1e0f55a0b134097e35b779613f54ddb69e685e6cd06b755f"),
    ("onnxruntime.dll", "aa7737cc5c987286f09f6f12304fa786ea697b11b4ca7ab59a027ff4ce343a9c"),
    ("onnxruntime_providers_shared.dll", "029af27204cff24103c5837a0eb507e4a31ef269116f400c6b25c5457ddc9a32"),
    ("silero_vad_v6.onnx", "4cbf549b8326f60f80f2536d9eefeb450a9abe83365a098031c89719f1be17d2"),
];

/// A pinned download: its address, file name and SHA-256.
pub(crate) struct Download {
    pub url: &'static str,
    pub name: &'static str,
    pub sha256: &'static str,
}

/// The cp312 Windows wheels 0.4.1's `uv.lock` pinned, and the members taken from each.
const WHEELS: [(Download, &[&str]); 4] = [
    (
        Download {
            url: "https://files.pythonhosted.org/packages/12/33/fefe62073dc8acfd0f2b9ed7c003af2f50aa61555e113e6db02b8f79f145/numpy-2.5.4-cp312-cp312-win_amd64.whl",
            name: "numpy-2.5.4-cp312-cp312-win_amd64.whl",
            sha256: "a7b1b6353e36a7e50de2973a38d705c88ee93adcf120673cee7f45a4a3fa223a",
        },
        &["numpy.libs/libscipy_openblas64_-ed4f167a5330424524f45258e7ca2c8d.dll"],
    ),
    (
        Download {
            url: "https://files.pythonhosted.org/packages/db/f8/1aec2aaf0e8a09987085dd2e4a876619fee6026f20ed28a2c2efc6235bec/ctranslate2-4.8.3-cp312-cp312-win_amd64.whl",
            name: "ctranslate2-4.8.3-cp312-cp312-win_amd64.whl",
            sha256: "b5daf0758d522a422c76e53eb02ce9f42465a9aba938a86b27249fb5db2571b9",
        },
        &["ctranslate2/ctranslate2.dll", "ctranslate2/libiomp5md.dll"],
    ),
    (
        Download {
            url: "https://files.pythonhosted.org/packages/be/ed/b12cea136ccd7b03d924f46b8393faf7ceac21115c0c50e729faa248cf23/onnxruntime-1.31.0-cp312-cp312-win_amd64.whl",
            name: "onnxruntime-1.31.0-cp312-cp312-win_amd64.whl",
            sha256: "09d56445c1753e66e0912de69d3f0184016ad9a191dcd6925bf5dd570d2bfbe5",
        },
        &["onnxruntime/capi/onnxruntime.dll", "onnxruntime/capi/onnxruntime_providers_shared.dll"],
    ),
    (
        Download {
            url: "https://files.pythonhosted.org/packages/05/99/49ee85903dee060d9f08297b4a342e5e0bcfca2f027a07b4ee0a38ab13f9/faster_whisper-1.2.1-py3-none-any.whl",
            name: "faster_whisper-1.2.1-py3-none-any.whl",
            sha256: "79a66ad50688c0b794dd501dc340a736992a6342f7f95e5811be60b5224a26a7",
        },
        &["faster_whisper/assets/silero_vad_v6.onnx"],
    ),
];

const PORTABLE: Download = Download {
    url: "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.3.0-alpha.2/sylvia-gm-0.3.0-alpha.2-windows-x86_64-portable.zip",
    name: "sylvia-gm-0.3.0-alpha.2-windows-x86_64-portable.zip",
    sha256: "521fbbfd8660422fa3b3afcde5321266be0c158500c53ff99edc905ece513362",
};
/// The FFmpeg 8.1.2 source supplement shipped unchanged since v0.3.0-alpha.2.
pub(crate) const CODEC_SOURCE: Download = Download {
    url: "https://github.com/pneuma-io/sylvia-gm/releases/download/v0.3.0-alpha.2/DICTATION-CODEC-SOURCE.zip",
    name: "DICTATION-CODEC-SOURCE.zip",
    sha256: "21bd6c785f4f7f2bdf4167e8157d39c261fb5becd467ca701fe69e78b141807b",
};
const CODEC_NOTICES: [&str; 4] =
    ["PYAV-LGPL-BUILD.json", "FFMPEG-LGPLv2.1.txt", "FFMPEG-LGPLv3.txt", "GPLv3.txt"];
/// The seven FFmpeg libraries the old owner carried (`av.libs\`); the runtime loads two.
const CODECS: [&str; 7] = [
    "avcodec-62.dll",
    "avdevice-62.dll",
    "avfilter-11.dll",
    "avformat-62.dll",
    "avutil-60.dll",
    "swresample-6.dll",
    "swscale-9.dll",
];

/// The download, from `cache` when it holds the pinned bytes, else fetched with curl.
pub(crate) fn fetch(download: &Download, cache: &Path) -> Result<Vec<u8>> {
    std::fs::create_dir_all(cache).context(cache.display())?;
    let path = cache.join(download.name);
    if path.is_file() && util::sha256_file(&path)? == download.sha256 {
        return read(&path);
    }
    let partial = cache.join(format!("{}.part", download.name));
    let _ = std::fs::remove_file(&partial);
    util::run(
        Command::new(curl())
            .args(["--fail", "--location", "--silent", "--show-error", "--retry", "3", "--output"])
            .arg(&partial)
            .arg(download.url),
    )?;
    let raw = read(&partial)?;
    if sha256(&raw) != download.sha256 {
        let _ = std::fs::remove_file(&partial);
        fail!("{} differs from its pinned SHA-256", download.name);
    }
    std::fs::rename(&partial, &path).context(path.display())?;
    Ok(raw)
}

fn curl() -> PathBuf {
    let system = std::env::var_os("SYSTEMROOT").map(PathBuf::from).unwrap_or_else(|| r"C:\Windows".into());
    let windows = system.join("System32").join("curl.exe");
    if cfg!(windows) && windows.is_file() {
        windows
    } else {
        "curl".into()
    }
}

/// Every member of a ZIP by name, refusing repeated names (`verified_archive`).
fn archive(raw: &[u8], label: &str) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut members = BTreeMap::new();
    for (name, data) in zip_members(raw, label)? {
        if members.insert(name, data).is_some() {
            fail!("Duplicate public archive entry in {label}");
        }
    }
    Ok(members)
}

/// One entry of a PyInstaller CArchive's table of contents.
#[derive(Debug, Clone)]
pub(crate) struct TocEntry {
    pub offset: u64,
    pub length: u64,
    pub uncompressed: u64,
    pub compressed: bool,
    pub typecode: u8,
}

const COOKIE_MAGIC: &[u8; 8] = b"MEI\x0c\x0b\x0a\x0b\x0e";
const COOKIE_SIZE: usize = 88;

fn be32(raw: &[u8], at: usize) -> Result<u32> {
    raw.get(at..at + 4)
        .map(|b| u32::from_be_bytes(b.try_into().unwrap()))
        .ok_or_else(|| error("truncated archive"))
}

/// A PyInstaller one-file program's embedded CArchive: the table of contents and the data,
/// read as PyInstaller's own `CArchiveReader` reads them (the program is never run).
pub(crate) struct CArchive<'a> {
    raw: &'a [u8],
    start: usize,
    pub toc: BTreeMap<String, TocEntry>,
}

impl<'a> CArchive<'a> {
    pub(crate) fn open(raw: &'a [u8]) -> Result<Self> {
        let cookie = raw
            .windows(COOKIE_MAGIC.len())
            .rposition(|window| window == COOKIE_MAGIC)
            .ok_or_else(|| error("no PyInstaller archive cookie"))?;
        if cookie + COOKIE_SIZE > raw.len() {
            fail!("truncated PyInstaller archive cookie");
        }
        let length = be32(raw, cookie + 8)? as usize;
        let toc_offset = be32(raw, cookie + 12)? as usize;
        let toc_length = be32(raw, cookie + 16)? as usize;
        let start = (cookie + COOKIE_SIZE).checked_sub(length).ok_or_else(|| error("bad archive length"))?;
        let toc_raw = raw
            .get(start + toc_offset..start + toc_offset + toc_length)
            .ok_or_else(|| error("truncated table of contents"))?;
        let mut toc = BTreeMap::new();
        let mut position = 0;
        while position < toc_raw.len() {
            let entry_length = be32(toc_raw, position)? as usize;
            if entry_length < 18 || position + entry_length > toc_raw.len() {
                fail!("bad table of contents entry");
            }
            let name_raw = &toc_raw[position + 18..position + entry_length];
            let name = String::from_utf8_lossy(name_raw).trim_end_matches('\0').to_owned();
            toc.insert(
                name,
                TocEntry {
                    offset: be32(toc_raw, position + 4)? as u64,
                    length: be32(toc_raw, position + 8)? as u64,
                    uncompressed: be32(toc_raw, position + 12)? as u64,
                    compressed: toc_raw[position + 16] != 0,
                    typecode: toc_raw[position + 17],
                },
            );
            position += entry_length;
        }
        Ok(Self { raw, start, toc })
    }

    pub(crate) fn extract(&self, name: &str) -> Result<Vec<u8>> {
        let entry = self.toc.get(name).ok_or_else(|| error(format!("no {name} in the archive")))?;
        let begin = self.start + entry.offset as usize;
        let data = self
            .raw
            .get(begin..begin + entry.length as usize)
            .ok_or_else(|| error(format!("{name} is truncated")))?;
        if !entry.compressed {
            return Ok(data.to_vec());
        }
        let mut out = Vec::with_capacity(entry.uncompressed as usize);
        ZlibDecoder::new(data).read_to_end(&mut out).map_err(|e| error(format!("{name}: {e}")))?;
        Ok(out)
    }
}

/// An unsigned x64 PE image: machine AMD64 and no security (Authenticode) directory.
fn unsigned_x64_image(raw: &[u8]) -> bool {
    let pe = match raw.get(0x3c..0x40) {
        Some(b) => u32::from_le_bytes(b.try_into().unwrap()) as usize,
        None => return false,
    };
    if raw.get(pe..pe + 4) != Some(b"PE\0\0") {
        return false;
    }
    let machine = raw.get(pe + 4..pe + 6).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let optional = pe + 24;
    let directories = match raw.get(optional..optional + 2).map(|b| u16::from_le_bytes([b[0], b[1]])) {
        Some(0x20b) => optional + 112,
        Some(0x10b) => optional + 96,
        _ => return false,
    };
    let security_size =
        raw.get(directories + 36..directories + 40).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
    machine == Some(0x8664) && security_size == Some(0)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}

/// Verify the complete codec selection before returning any bytes for staging.
fn read_codecs(
    owner: &CArchive<'_>,
    manifest: &serde_json::Value,
    notices: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, Vec<u8>>> {
    if manifest["ffmpeg_licence"] != "LGPL-2.1-or-later" || manifest["pyav_version"] != "18.0.0" {
        fail!("Unsupported release codec manifest");
    }
    let libraries = manifest["libraries"].as_array().cloned().unwrap_or_default();
    let listed: std::collections::BTreeSet<&str> =
        libraries.iter().filter_map(|i| i["path"].as_str()).collect();
    if libraries.len() != 7 || listed != CODECS.into_iter().collect() {
        fail!("Codec manifest must bind exactly the seven selected DLLs");
    }
    let expected: std::collections::BTreeSet<String> =
        CODECS.iter().map(|n| format!("av.libs\\{n}")).collect();
    let actual: std::collections::BTreeSet<String> =
        owner.toc.keys().filter(|name| name.replace('/', "\\").starts_with("av.libs\\")).cloned().collect();
    if actual != expected {
        fail!("Owner must contain exactly the seven approved codec entries");
    }
    for (name, content) in notices {
        if owner.extract(&format!("licenses\\dictation\\{name}"))? != *content {
            fail!("Embedded codec notice differs from current source: {name}");
        }
    }
    let mut verified = BTreeMap::new();
    for item in &libraries {
        let name = item["path"].as_str().unwrap_or_default();
        let entry_name = format!("av.libs\\{name}");
        let entry = &owner.toc[&entry_name];
        if entry.typecode != b'b' || serde_json::json!(entry.uncompressed) != item["bytes"] {
            fail!("Invalid codec archive entry");
        }
        let content = owner.extract(&entry_name)?;
        if serde_json::json!(content.len()) != item["bytes"]
            || serde_json::json!(sha256(&content)) != item["sha256"]
        {
            fail!("FFmpeg DLL differs from the approved build manifest: {name}");
        }
        if !unsigned_x64_image(&content) {
            fail!("Expected the approved unsigned x64 codec image");
        }
        if ![b"LGPL version 2.1 or later".as_slice(), b"--disable-gpl", b"--disable-nonfree"]
            .iter()
            .all(|text| contains(&content, text))
        {
            fail!("Approved LGPL codec configuration is missing");
        }
        verified.insert(name.to_owned(), content);
    }
    Ok(verified)
}

/// The project's LGPL FFmpeg libraries, recovered from the pinned public alpha.2 release.
fn recover_codecs(root: &Path, downloads: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut notices = BTreeMap::new();
    for name in CODEC_NOTICES {
        notices.insert(name.to_owned(), read(&root.join("licenses/dictation").join(name))?);
    }
    let manifest = parse_json(&notices["PYAV-LGPL-BUILD.json"], "PYAV-LGPL-BUILD.json")?;
    let source = archive(&fetch(&CODEC_SOURCE, downloads)?, CODEC_SOURCE.name)?;
    if source.get("PYAV-LGPL-BUILD.json") != Some(&notices["PYAV-LGPL-BUILD.json"]) {
        fail!("Source supplement codec manifest differs from current source");
    }
    if source.get("FFMPEG-LGPLv2.1.txt") != Some(&notices["FFMPEG-LGPLv2.1.txt"]) {
        fail!("Source supplement LGPL notice differs from current source");
    }
    let tarball = format!("ffmpeg-{}.tar.xz", manifest["ffmpeg_version"].as_str().unwrap_or_default());
    let source_bytes = source.get(&tarball).ok_or_else(|| error(format!("{tarball} is missing")))?;
    if serde_json::json!(sha256(source_bytes)) != manifest["ffmpeg_source_sha256"] {
        fail!("FFmpeg source differs from the approved build manifest");
    }
    let portable = archive(&fetch(&PORTABLE, downloads)?, PORTABLE.name)?;
    for (name, content) in &notices {
        if portable.get(&format!("licenses/dictation/{name}")) != Some(content) {
            fail!("Portable codec notice differs from current source: {name}");
        }
    }
    let owner =
        portable.get("sylvia-gm-owner.exe").ok_or_else(|| error("the alpha.2 portable has no owner"))?;
    read_codecs(&CArchive::open(owner)?, &manifest, &notices)
}

/// MSVC's x64 tool folder, through vswhere.
fn msvc_tools() -> Result<PathBuf> {
    let programs = std::env::var_os("ProgramFiles(x86)")
        .map(PathBuf::from)
        .unwrap_or_else(|| r"C:\Program Files (x86)".into());
    let vswhere = programs.join(r"Microsoft Visual Studio\Installer\vswhere.exe");
    let install = util::capture(Command::new(&vswhere).args([
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
        "installationPath",
    ]))?;
    let install = PathBuf::from(install.lines().next().unwrap_or_default().trim());
    let version = util::read_text(&install.join(r"VC\Auxiliary\Build\Microsoft.VCToolsVersion.default.txt"))?;
    let tools = install.join(r"VC\Tools\MSVC").join(version.trim()).join(r"bin\Hostx64\x64");
    if !tools.join("dumpbin.exe").is_file() || !tools.join("lib.exe").is_file() {
        fail!("MSVC dumpbin/lib not found under {}", tools.display());
    }
    Ok(tools)
}

/// The export names of `dumpbin /exports`: "ordinal hint RVA name" rows between the table
/// header and "Summary".
pub(crate) fn dumpbin_exports(listing: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut table = false;
    for line in listing.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() >= 4 && fields[..4] == ["ordinal", "hint", "RVA", "name"] {
            table = true;
            continue;
        }
        if line.trim_start().starts_with("Summary") {
            table = false;
        }
        if table && fields.len() >= 4 && fields[0].bytes().all(|b| b.is_ascii_digit()) {
            names.push(fields[3].to_owned());
        }
    }
    names
}

/// `ctranslate2.lib` and the three empty libraries, with the two DLLs beside them.
fn import_libraries(native: &Path, out: &Path) -> Result<usize> {
    std::fs::create_dir_all(out).context(out.display())?;
    let tools = msvc_tools()?;
    let listing = util::capture(
        Command::new(tools.join("dumpbin.exe"))
            .arg("-nologo")
            .arg("-exports")
            .arg(native.join("ctranslate2.dll")),
    )?;
    let exports = dumpbin_exports(&listing);
    if exports.len() <= 1000 {
        fail!("only {} exports parsed", exports.len());
    }
    let mut definition = String::from("LIBRARY ctranslate2.dll\nEXPORTS\n");
    for name in &exports {
        definition.push_str(&format!("    {name}\n"));
    }
    let mut libraries = vec![("ctranslate2", definition)];
    for name in ["cpu_features", "cublas", "cublasLt"] {
        libraries.push((name, format!("LIBRARY {name}\nEXPORTS\n")));
    }
    for (name, definition) in libraries {
        let def = out.join(format!("{name}.def"));
        util::write(&def, definition)?;
        util::capture(
            Command::new(tools.join("lib.exe"))
                .args(["-nologo", "-machine:x64"])
                .arg(format!("-def:{}", def.display()))
                .arg(format!("-out:{}", out.join(format!("{name}.lib")).display())),
        )?;
    }
    for name in ["ctranslate2.dll", "libiomp5md.dll"] {
        std::fs::copy(native.join(name), out.join(name)).context(name)?;
    }
    Ok(exports.len())
}

/// Stage `native/` and `ct2-lib/` under `out`; returns the two folders.
pub(crate) fn stage(root: &Path, out: &Path, downloads: &Path) -> Result<(PathBuf, PathBuf)> {
    if out.exists() && std::fs::read_dir(out).context(out.display())?.next().is_some() {
        fail!("{} must be new or empty", out.display());
    }
    let native = out.join("native");
    std::fs::create_dir_all(&native).context(native.display())?;
    let mut staged: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    let codecs = recover_codecs(root, downloads)?;
    for name in ["swresample-6.dll", "avutil-60.dll"] {
        staged.insert(name.to_owned(), codecs[name].clone());
    }
    for (download, members) in WHEELS {
        let wheel = archive(&fetch(&download, downloads)?, download.name)?;
        for member in members {
            let leaf = member.rsplit('/').next().unwrap();
            let raw = wheel.get(*member).ok_or_else(|| error(format!("{} lacks {member}", download.name)))?;
            staged.insert(leaf.to_owned(), raw.clone());
        }
    }
    for (name, digest) in SPEECH_NATIVES {
        let raw = staged.get(name).ok_or_else(|| error(format!("{name} was not staged")))?;
        if sha256(raw) != digest {
            fail!("{name} differs from its pinned SHA-256");
        }
        util::write(&native.join(name), raw)?;
    }
    if staged.len() != SPEECH_NATIVES.len() {
        fail!("staged files other than the eight pinned ones");
    }
    let libraries = out.join("ct2-lib");
    let exports = import_libraries(&native, &libraries)?;
    eprintln!("staged {} ({exports} ctranslate2 exports in {})", native.display(), libraries.display());
    Ok((native, libraries))
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let mut out = None;
    let mut downloads = None;
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--downloads" => downloads = iter.next().map(PathBuf::from),
            other if out.is_none() && !other.starts_with("--") => out = Some(PathBuf::from(other)),
            _ => out = None,
        }
    }
    let Some(out) = out else {
        eprintln!("usage: cargo xtask dictation-natives <new or empty folder> [--downloads <folder>]");
        return 2;
    };
    let downloads = downloads.unwrap_or_else(|| out.join("downloads"));
    match stage(root, &out, &downloads) {
        Ok(_) => 0,
        Err(e) => {
            eprintln!("dictation-natives: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dumpbin_rows_become_export_names() {
        let listing = "Dump of file x.dll\n\n    ordinal hint RVA      name\n\n          1    0 00001000 ??0Foo@@QEAA@XZ\n          2    1 00002000 bar\n\n  Summary\n\n        1000 .data\n";
        assert_eq!(dumpbin_exports(listing), ["??0Foo@@QEAA@XZ", "bar"]);
    }

    #[test]
    fn a_carchive_table_of_contents_and_its_entries_are_read() {
        // Two entries, one stored and one compressed, then the cookie.
        let stored = b"plain bytes".to_vec();
        let mut compressor = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut compressor, b"packed bytes").unwrap();
        let packed = compressor.finish().unwrap();
        let mut data = Vec::new();
        data.extend_from_slice(&stored);
        data.extend_from_slice(&packed);
        let entry = |offset: usize, length: usize, raw: usize, compressed: u8, name: &str| {
            let mut name = name.as_bytes().to_vec();
            while !(18 + name.len()).is_multiple_of(16) {
                name.push(0);
            }
            let mut out = ((18 + name.len()) as u32).to_be_bytes().to_vec();
            for value in [offset, length, raw] {
                out.extend_from_slice(&(value as u32).to_be_bytes());
            }
            out.push(compressed);
            out.push(b'b');
            out.extend_from_slice(&name);
            out
        };
        let mut toc = entry(0, stored.len(), stored.len(), 0, "av.libs\\one.dll");
        toc.extend(entry(stored.len(), packed.len(), 12, 1, "licenses\\two.txt"));
        let mut archive = data.clone();
        let toc_offset = archive.len();
        archive.extend_from_slice(&toc);
        let length = archive.len() + COOKIE_SIZE;
        archive.extend_from_slice(COOKIE_MAGIC);
        for value in [length, toc_offset, toc.len(), 312] {
            archive.extend_from_slice(&(value as u32).to_be_bytes());
        }
        archive.extend_from_slice(&[0u8; 64]);
        let mut program = b"MZ program before the archive".to_vec();
        program.extend_from_slice(&archive);
        let reader = CArchive::open(&program).unwrap();
        assert_eq!(reader.toc.len(), 2);
        assert_eq!(reader.extract("av.libs\\one.dll").unwrap(), b"plain bytes");
        assert_eq!(reader.extract("licenses\\two.txt").unwrap(), b"packed bytes");
        assert_eq!(reader.toc["av.libs\\one.dll"].typecode, b'b');
    }
}
