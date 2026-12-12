//! Check what a Sylvia GM release ships: its inputs in the source, and the built artifacts.
//!
//!     cargo xtask check-release source [--forbidden-name-file F]
//!     cargo xtask check-release windows <release folder> [--forbidden-name-file F] [--dictation-model M]
//!     cargo xtask check-release linux <release folder> [--forbidden-name-file F]
//!     cargo xtask check-release public <staged GitHub release folder>
//!
//! `source` needs only the checkout, cargo and the crate sources; check.sh runs it. `windows`
//! and `linux` check a release folder the build wrote (`build-release` runs them before it
//! finishes): the layout and its hashes, the portable ZIP or the AppImage's contents, the
//! payload beside the owner, notices, and no private names or build-machine paths in what ships.
//! `--dictation-model` (a folder with the pinned speech model, which does not ship) also
//! transcribes a synthesised clip with the shipped owner in the portable and installed layouts.
//! A Windows release must also trust an update key, carried by its owner. `public` checks
//! a staged GitHub release (`public-release verify`): its files and sums, and its two signed
//! update manifests, which must be present, verify under the trust list and match the release's
//! files. Each check prints one line; the command exits 1 if any fails.
//! docs/rust-port/release-build.md maps each check to the test it replaces.

use crate::fail;
use crate::layout::{
    self, Version, LEGAL_FILES, PORTABLE_DESKTOP, PORTABLE_MARKER, PORTABLE_METADATA, PORTABLE_OWNER,
};
use crate::natives::SPEECH_NATIVES;
use crate::util::{self, error, parse_json, read, read_json, read_text, sha256, Context, Result, TempDir};
use crate::{identity, notices, public, skills, update_key};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

/// Shipped text that must never present WebView2 as a requirement (Windows 11 has it).
const NO_WEBVIEW2_REQUIREMENT: [&str; 1] = ["README.md"];

/// One check's name, whether it passed, and its detail.
pub(crate) type Results = Vec<(String, bool, String)>;

pub(crate) fn run(results: &mut Results, name: &str, check: impl FnOnce() -> Result<String>) {
    match check() {
        Ok(detail) => results.push((name.to_owned(), true, detail)),
        Err(e) => results.push((name.to_owned(), false, e.0)),
    }
}

pub(crate) fn print(results: &Results) {
    for (name, passed, detail) in results {
        let separator = if detail.is_empty() { String::new() } else { format!(": {detail}") };
        println!("{} {name}{separator}", if *passed { "ok  " } else { "FAIL" });
    }
}

// ---------------------------------------------------------------------------------------------
// Source checks

fn check_versions(root: &Path) -> Result<String> {
    let version = layout::release_version(root)?;
    Ok(format!(
        "{} on the {} channel; installer {}",
        version.version,
        version.channel,
        version.windows_installer()
    ))
}

fn check_notices(root: &Path) -> Result<String> {
    let stale = notices::stale(&notices::outputs(root)?);
    if !stale.is_empty() {
        let names: Vec<String> =
            stale.iter().map(|p| util::posix(p.strip_prefix(root).unwrap_or(p))).collect();
        fail!("out of date (run cargo xtask notices write): {}", names.join(", "));
    }
    layout::notice_files(root)?;
    Ok("dependency-notices.txt and the covered source match the locked crates".into())
}

/// The Rust standard library's notice is the one the pinned toolchain carries.
fn check_stdlib_notice(root: &Path) -> Result<String> {
    let sysroot = util::capture(Command::new("rustc").args(["--print", "sysroot"]).current_dir(root))?;
    let shipped = read(&root.join("licenses/RUST-STDLIB-COPYRIGHT-library.html"))?;
    let toolchain = Path::new(&sysroot).join("share/doc/rust/COPYRIGHT-library.html");
    if !toolchain.is_file() {
        return Ok("skipped: this toolchain has no share/doc/rust/COPYRIGHT-library.html".into());
    }
    if read(&toolchain)? != shipped {
        fail!("licenses/RUST-STDLIB-COPYRIGHT-library.html is not the pinned toolchain's");
    }
    Ok(format!("matches {}", Path::new(&sysroot).file_name().unwrap_or_default().to_string_lossy()))
}

fn png_size(raw: &[u8]) -> Result<Value> {
    if raw.len() < 26 || &raw[..8] != b"\x89PNG\r\n\x1a\n" || raw[25] != 6 {
        fail!("not an RGBA PNG");
    }
    let width = u32::from_be_bytes(raw[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(raw[20..24].try_into().unwrap());
    Ok(json!([width, height]))
}

/// The tutorial artwork and every runtime crop keep their recorded bytes and sizes.
fn check_tutorial_assets(root: &Path) -> Result<String> {
    let manifest = read_json(&root.join("branding/sprites/provenance.json"))?;
    let inventory: BTreeSet<String> = webui_inventory(root)?.into_iter().collect();
    let sheets = manifest["sheets"].as_array().cloned().unwrap_or_default();
    let sprites = manifest["sprites"].as_array().cloned().unwrap_or_default();
    for sheet in &sheets {
        let file = sheet["file"].as_str().unwrap_or_default();
        let raw = read(&root.join(file))?;
        if json!(sha256(&raw)) != sheet["sha256"] || png_size(&raw)? != sheet["size"] {
            fail!("{file} differs from its record");
        }
    }
    for sprite in &sprites {
        let file = sprite["file"].as_str().unwrap_or_default();
        let raw = read(&root.join(file))?;
        if json!(sha256(&raw)) != sprite["sha256"] || png_size(&raw)? != sprite["size"] {
            fail!("{file} differs from its record");
        }
        let bounds: Vec<i64> =
            sprite["source_bounds"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        let [left, top, right, bottom] = bounds[..] else { fail!("{file} has no source bounds") };
        if sprite["size"] != json!([right - left + 12, bottom - top + 12]) {
            fail!("{file} is not its source crop");
        }
        let Some(runtime) = file.strip_prefix("src-tauri/frontend/") else {
            fail!("{file} is not under src-tauri/frontend");
        };
        if !inventory.contains(runtime) {
            fail!("{runtime} is not in the WebUI inventory");
        }
    }
    Ok(format!("{} sheets, {} crops", sheets.len(), sprites.len()))
}

pub(crate) fn webui_inventory(root: &Path) -> Result<Vec<String>> {
    let inventory = read_json(&root.join("src-tauri/webui-data-files.json"))?;
    let keys: BTreeSet<&str> = inventory.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
    if inventory["format"] != json!(1) || keys != BTreeSet::from(["files", "format"]) {
        fail!("webui-data-files.json is not format 1");
    }
    let files: Vec<String> = inventory["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let unique: BTreeSet<&String> = files.iter().collect();
    if files.iter().collect::<Vec<_>>() != unique.into_iter().collect::<Vec<_>>() {
        fail!("webui-data-files.json must list each file once, sorted");
    }
    for name in &files {
        layout::safe_member(name)?;
    }
    Ok(files)
}

/// Explicit and complete: listed files exist, and every local file a page uses is listed.
fn check_webui_inventory(root: &Path) -> Result<String> {
    let files = webui_inventory(root)?;
    let frontend = root.join("src-tauri/frontend");
    for name in &files {
        util::regular_file(&frontend.join(name), &format!("frontend/{name}"))?;
    }
    let listed: BTreeSet<&String> = files.iter().collect();
    let reference = Regex::new(r##"(?:src|href)="([^"#?:]+)"|url\(\s*['"]?([^'")#?:]+)['"]?\s*\)"##).unwrap();
    for page in files.iter().filter(|n| n.ends_with(".html") || n.ends_with(".css")) {
        let text = read_text(&frontend.join(page))?;
        for captures in reference.captures_iter(&text) {
            let target = captures.get(1).or_else(|| captures.get(2)).unwrap().as_str();
            if target.starts_with("data") || target.starts_with('/') || target.starts_with("asset") {
                continue;
            }
            let parent = Path::new(page).parent().map(util::posix).unwrap_or_default();
            let joined = if parent.is_empty() { target.to_owned() } else { format!("{parent}/{target}") };
            let joined = util::posix(Path::new(&joined));
            if !listed.contains(&joined) {
                fail!("{page} uses {joined}, which the inventory leaves out");
            }
        }
    }
    Ok(format!("{} files; every page reference listed", files.len()))
}

/// The Tauri bundle maps only contained files, with the legal texts and notices.
fn check_resources(root: &Path) -> Result<String> {
    let mut total = 0;
    for platform in ["windows", "linux"] {
        let files = layout::tauri_resources(root, platform, false)?;
        total = total.max(files.len());
        let mut required: Vec<String> = vec![layout::NOTICES_PATH.to_owned()];
        required.extend(layout::companions().iter().map(|s| (*s).to_owned()));
        required.extend(LEGAL_FILES.iter().map(|n| format!("licenses/{n}")));
        for name in required {
            if !files.contains_key(&name) {
                fail!("the {platform} bundle does not map {name}");
            }
        }
        if platform == "linux" && files.keys().any(|n| n.starts_with("resources/native/")) {
            fail!("the Linux bundle maps the Windows speech runtime");
        }
    }
    Ok(format!("{total} mapped files besides the owner's staged resources"))
}

/// The staging table and the port's table pin the same eight files.
fn check_speech_natives_pinned(root: &Path) -> Result<String> {
    let table = read_text(&root.join("docs/rust-port/third-party-ports.md"))?;
    for (name, digest) in SPEECH_NATIVES {
        if !table.contains(digest) {
            fail!("third-party-ports.md does not pin {name}");
        }
    }
    Ok(format!("{} files", SPEECH_NATIVES.len()))
}

fn check_no_webview2_requirement(root: &Path) -> Result<String> {
    let pattern = Regex::new(r"(?i)WebView2[^.\n]*(required|must)|(requires?|need)[^.\n]*WebView2").unwrap();
    for name in NO_WEBVIEW2_REQUIREMENT {
        if pattern.is_match(&read_text(&root.join(name))?) {
            fail!("{name} presents WebView2 as a requirement");
        }
    }
    if String::from_utf8_lossy(layout::PORTABLE_README).contains("WebView2") {
        fail!("README-PORTABLE.txt mentions WebView2");
    }
    Ok("none".into())
}

/// Where an identity scan looks: the checkout's own files, or every file under a folder.
pub(crate) enum Scanned {
    Source,
    Files(PathBuf),
}

/// No private literal name in the scanned files, archives included (external list).
fn identity_check(root: &Path, name_file: Option<&Path>, scans: &[Scanned]) -> Result<String> {
    let Some(name_file) = name_file else {
        return Ok("skipped: no --forbidden-name-file".into());
    };
    let names = identity::load_names(name_file, root)?;
    let mut violations: Vec<Value> = Vec::new();
    let mut scanned = 0u64;
    for scan in scans {
        let result = match scan {
            Scanned::Source => identity::check_source(root, name_file)?,
            // Links (an AppImage holds library links) point at files scanned in their own right.
            Scanned::Files(base) => identity::scan_paths(base, &util::files_under(base)?, &names)?,
        };
        violations.extend(result["violations"].as_array().cloned().unwrap_or_default());
        scanned += result["files_scanned"].as_u64().unwrap_or(0);
    }
    if !violations.is_empty() {
        let first: Vec<&Value> = violations.iter().take(5).collect();
        fail!("{} private name(s): {first:?}", violations.len());
    }
    Ok(format!("{scanned} files"))
}

/// Builder skill documents: the copies `sylvia-agent` compiles in are the tracked files.
fn check_builder_skills(root: &Path) -> Result<String> {
    let count = skills::check(root)?;
    Ok(format!("{count} files match app-data/skills"))
}

/// The update trust list parses: format, derived key ids, no key twice. An empty list
/// passes here; a release build refuses it (`check_trusts_update_key`).
fn check_trust_list(root: &Path) -> Result<String> {
    let keys = update_key::trust_list(root)?;
    Ok(match keys.len() {
        0 => format!(
            "no trusted key yet in {}; release builds refuse until one is added",
            update_key::TRUST_LIST
        ),
        n => {
            format!("{n} trusted: {}", keys.iter().map(|k| k.key_id.as_str()).collect::<Vec<_>>().join(", "))
        }
    })
}

/// A release's owner trusts at least one update key, and its program carries each key of the
/// trust list (the owner compiles the list in), so an update signed for this release verifies.
fn check_trusts_update_key(root: &Path, owner: &[u8]) -> Result<String> {
    let keys = update_key::trust_list(root)?;
    if keys.is_empty() {
        fail!(
            "{} is empty: this build could never verify an in-app update. Add the release key first \
             (docs/operations/update-signing-key.md)",
            update_key::TRUST_LIST
        );
    }
    for key in &keys {
        if !contains(owner, hex::encode(key.public_key).as_bytes()) {
            fail!("the owner program does not carry the trusted key {}", key.key_id);
        }
    }
    Ok(format!("{} trusted key(s), carried by the owner", keys.len()))
}

/// Whether `needle` occurs in `haystack`.
pub(crate) fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

pub(crate) fn source_checks(root: &Path, name_file: Option<&Path>) -> Results {
    let mut results = Results::new();
    run(&mut results, "update trust list is well formed", || check_trust_list(root));
    run(&mut results, "version sources agree", || check_versions(root));
    run(&mut results, "notices and covered source are current", || check_notices(root));
    run(&mut results, "Rust standard library notice matches the toolchain", || check_stdlib_notice(root));
    run(&mut results, "tutorial artwork and crops keep their bytes", || check_tutorial_assets(root));
    run(&mut results, "WebUI asset inventory is explicit and complete", || check_webui_inventory(root));
    run(&mut results, "bundle resources are contained and carry the notices", || check_resources(root));
    run(&mut results, "speech runtime files are pinned alike", || check_speech_natives_pinned(root));
    run(&mut results, "no WebView2 requirement in shipped text", || check_no_webview2_requirement(root));
    run(&mut results, "Builder skill documents match the compiled-in texts", || check_builder_skills(root));
    run(&mut results, "SRD Lite records, tool schemas and bound Plans are current", || {
        crate::srd_lite::check(root).map(|()| "srd-lite check".to_owned())
    });
    run(&mut results, "no private names in the source", || {
        identity_check(root, name_file, &[Scanned::Source])
    });
    results
}

// ---------------------------------------------------------------------------------------------
// Artifact checks

/// Strings that would leak the build machine: the checkout, home, cargo and rustup paths.
pub(crate) fn build_path_needles(root: &Path) -> Vec<Vec<u8>> {
    let home = util::home();
    let mut texts: BTreeSet<String> = BTreeSet::new();
    for path in [root.to_path_buf(), home.clone()] {
        texts.insert(path.to_string_lossy().into_owned());
        texts.insert(path.to_string_lossy().replace('\\', "/"));
    }
    texts.insert("CodexWork".into());
    for variable in ["CARGO_HOME", "RUSTUP_HOME"] {
        if let Some(value) = std::env::var_os(variable).filter(|v| !v.is_empty()) {
            let value = value.to_string_lossy().into_owned();
            texts.insert(value.replace('\\', "/"));
            texts.insert(value);
        }
    }
    for folder in [".cargo", ".rustup"] {
        let path = home.join(folder);
        texts.insert(path.to_string_lossy().into_owned());
        texts.insert(path.to_string_lossy().replace('\\', "/"));
    }
    let mut needles = Vec::new();
    for text in texts {
        if text.chars().count() >= 6 {
            needles.push(text.to_lowercase().into_bytes());
            needles.push(
                text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect::<Vec<u8>>().to_ascii_lowercase(),
            );
        }
    }
    needles
}

fn scan_build_paths(root: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<String> {
    let needles = build_path_needles(root);
    let found: Vec<&String> = files
        .iter()
        .filter(|(_, raw)| {
            let lower = raw.to_ascii_lowercase();
            needles.iter().any(|needle| lower.windows(needle.len()).any(|w| w == needle.as_slice()))
        })
        .map(|(name, _)| name)
        .take(5)
        .collect();
    if !found.is_empty() {
        fail!("build-machine paths in: {found:?}");
    }
    Ok(format!("{} programs clean", files.len()))
}

/// The shipped resources are exactly this build's stage, and the WebUI and natives complete.
/// `files` are the shipped files by install-folder path (`resources/...`, `licenses/...`).
pub(crate) fn check_payload(
    root: &Path,
    files: &BTreeMap<String, Vec<u8>>,
    platform: &str,
) -> Result<String> {
    let expected = layout::tauri_resources(root, platform, true)?;
    for (name, path) in &expected {
        let Some(shipped) = files.get(name) else { fail!("{name} is missing") };
        if *shipped != read(path)? {
            fail!("{name} differs from the source's");
        }
    }
    let staged: BTreeSet<String> =
        expected.keys().filter_map(|name| name.strip_prefix("resources/").map(str::to_owned)).collect();
    let marker_raw = files
        .get(&format!("resources/{}", layout::RESOURCES_MARKER))
        .ok_or_else(|| error("the resources marker is missing"))?;
    let marker = parse_json(marker_raw, layout::RESOURCES_MARKER)?;
    let listed: BTreeSet<String> = marker["files"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let mut without_marker = staged.clone();
    without_marker.remove(layout::RESOURCES_MARKER);
    if marker["format"] != json!(1) || listed != without_marker {
        fail!("the resources marker does not list exactly the staged files");
    }
    let shipped: BTreeSet<String> =
        files.keys().filter_map(|name| name.strip_prefix("resources/").map(str::to_owned)).collect();
    if shipped != staged {
        let odd: Vec<&String> = shipped.symmetric_difference(&staged).take(5).collect();
        fail!("shipped resources differ from the stage: {odd:?}");
    }
    let webui: BTreeSet<String> =
        staged.iter().filter_map(|n| n.strip_prefix("webui/").map(str::to_owned)).collect();
    if webui != webui_inventory(root)?.into_iter().collect() {
        fail!("resources/webui is not exactly the WebUI inventory");
    }
    let native: BTreeMap<String, &Vec<u8>> = staged
        .iter()
        .filter_map(|n| {
            n.strip_prefix("native/").map(|leaf| (leaf.to_owned(), &files[&format!("resources/{n}")]))
        })
        .collect();
    if platform == "windows" {
        let pinned: BTreeSet<String> = SPEECH_NATIVES.iter().map(|(n, _)| (*n).to_owned()).collect();
        let present: BTreeSet<String> = native.keys().cloned().collect();
        if present != pinned {
            let odd: Vec<&String> = present.symmetric_difference(&pinned).collect();
            fail!("resources/native is not the eight speech files: {odd:?}");
        }
        for (name, digest) in SPEECH_NATIVES {
            if sha256(native[name]) != digest {
                fail!("speech runtime {name} changed");
            }
        }
    } else if !native.is_empty() {
        fail!("the Linux build carries the Windows speech runtime");
    }
    for required in
        ["config/config.yaml", "rulesets/srd-lite", "campaign-plans", "campaign-settings/severed-lands"]
    {
        if !staged.iter().any(|n| n == required || n.starts_with(&format!("{required}/"))) {
            fail!("resources/{required} is missing");
        }
    }
    Ok(format!(
        "{} files, {} resources ({} WebUI, {} speech)",
        expected.len(),
        staged.len(),
        webui.len(),
        native.len()
    ))
}

/// The dictation check's clip: one sentence from Windows' own speech synthesiser (never a
/// recording of a person), and words the pinned model must hear in it.
const DICTATION_SENTENCE: &str = "The ranger draws her bow and aims at the goblin by the bridge.";
const DICTATION_WORDS: [&str; 3] = ["ranger", "goblin", "bridge"];
const SAPI_CLIP: &str = r"param([string]$Path, [string]$Text)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Speech
$speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer
$english = $speaker.GetInstalledVoices() |
  Where-Object { $_.Enabled -and $_.VoiceInfo.Culture.Name -like 'en-*' } | Select-Object -First 1
if ($english) { $speaker.SelectVoice($english.VoiceInfo.Name) }
$format = New-Object System.Speech.AudioFormat.SpeechAudioFormatInfo(16000,
  [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen,
  [System.Speech.AudioFormat.AudioChannel]::Mono)
$speaker.SetOutputToWaveFile($Path, $format)
$speaker.Speak($Text)
$speaker.Dispose()
";

/// A WAV's `fmt ` fields and samples, rewritten with the 16-byte `fmt ` chunk the speech worker
/// reads (SAPI writes WAVEFORMATEX's 18 bytes).
pub(crate) fn plain_wav(raw: &[u8]) -> Result<Vec<u8>> {
    if raw.len() < 12 || &raw[..4] != b"RIFF" || &raw[8..12] != b"WAVE" {
        fail!("not a RIFF WAVE file");
    }
    let mut position = 12;
    let mut format: Option<&[u8]> = None;
    let mut data: Option<&[u8]> = None;
    while position + 8 <= raw.len() {
        let id = &raw[position..position + 4];
        let size = u32::from_le_bytes(raw[position + 4..position + 8].try_into().unwrap()) as usize;
        let body = &raw[position + 8..(position + 8 + size).min(raw.len())];
        match id {
            b"fmt " => format = Some(body),
            b"data" => data = Some(body),
            _ => {}
        }
        position += 8 + size + (size & 1);
    }
    let (Some(format), Some(data)) = (format, data) else { fail!("the WAV has no fmt or data chunk") };
    if format.len() < 16 || u16::from_le_bytes([format[0], format[1]]) != 1 {
        fail!("the WAV is not PCM");
    }
    let frame = u16::from_le_bytes([format[12], format[13]]) as usize;
    let data = &data[..data.len() - data.len() % frame.max(1)];
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&format[..16]);
    out.extend_from_slice(b"data");
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(data);
    Ok(out)
}

/// Runs a command with a time limit; `None` when it ran over and was stopped.
fn output_within(command: &mut Command, limit: Duration) -> Result<Option<std::process::Output>> {
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| {
            error(format!("{} could not start: {e}", command.get_program().to_string_lossy()))
        })?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = std::io::Read::read_to_end(&mut { stdout }, &mut buffer);
        buffer
    });
    let err_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = std::io::Read::read_to_end(&mut { stderr }, &mut buffer);
        buffer
    });
    let started = std::time::Instant::now();
    loop {
        if let Some(status) = child.try_wait().context("waiting")? {
            return Ok(Some(std::process::Output {
                status,
                stdout: out_thread.join().unwrap_or_default(),
                stderr: err_thread.join().unwrap_or_default(),
            }));
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The shipped owner transcribes a clip in the packaged layout. `files` are one layout's
/// files by install-folder path. They are written to a fresh folder and the owner runs
/// `--dictation-check` there with the environment the desktop gives its speech worker, except
/// that `PATH` holds only Windows' own folders and nothing else is passed: no `SYLVIA_*`
/// override, so the owner finds `resources\native` itself, as an installed copy does.
fn dictation_check(files: &BTreeMap<String, Vec<u8>>, model: Option<&Path>) -> Result<String> {
    let Some(model) = model else { return Ok("skipped: no --dictation-model".into()) };
    if !cfg!(windows) {
        fail!("the Windows speech runtime can only run on Windows");
    }
    let work = TempDir::new("xtask-dictation-")?;
    let base = work.path();
    let layout_folder = base.join("layout");
    for (name, raw) in files {
        if name == PORTABLE_OWNER || name.starts_with("resources/") {
            let path = layout_folder.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).context(path.display())?;
            util::write(&path, raw)?;
        }
    }
    let (script, spoken, clip) = (base.join("clip.ps1"), base.join("spoken.wav"), base.join("clip.wav"));
    util::write(&script, SAPI_CLIP)?;
    let synthesised = output_within(
        Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(&script)
            .arg(&spoken)
            .arg(DICTATION_SENTENCE),
        Duration::from_secs(120),
    )?;
    let written = match synthesised {
        Some(output) if output.status.success() => read(&spoken).and_then(|raw| plain_wav(&raw)),
        Some(output) => Err(error(String::from_utf8_lossy(&output.stderr).trim().to_owned())),
        None => Err(error("timed out")),
    };
    match written {
        Ok(raw) => util::write(&clip, raw)?,
        Err(e) => fail!("Windows' speech synthesiser wrote no clip: {e}"),
    }
    let system = std::env::var("SYSTEMROOT").unwrap_or_else(|_| r"C:\Windows".into());
    let mut command = Command::new(layout_folder.join(PORTABLE_OWNER));
    if !model.is_dir() {
        fail!("{} is not a folder", model.display());
    }
    command.arg("--dictation-check").arg(crate::stage::resolved(model)).arg(&clip);
    command.current_dir(base).env_clear();
    for key in ["SYSTEMROOT", "WINDIR", "TEMP", "TMP", "LOCALAPPDATA"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command.env("PATH", format!("{system}\\System32;{system}"));
    command.env("OMP_NUM_THREADS", "2").env("MKL_NUM_THREADS", "2");
    // An owner without the mode reads its protocol from stdin: give it none.
    let Some(done) = output_within(&mut command, Duration::from_secs(600))? else {
        fail!("the owner did not finish within 10 minutes");
    };
    let code = done.status.code().unwrap_or(-1) as u32;
    if code != 0 {
        let text = String::from_utf8_lossy(&done.stdout);
        let shown: String = text.trim().chars().take(200).collect();
        fail!("the owner exited with 0x{code:08X}: {}", if shown.is_empty() { "no output" } else { &shown });
    }
    let reply = parse_json(&done.stdout, "the owner's dictation check")?;
    let text = reply["text"].as_str().unwrap_or_default().to_owned();
    let heard = text.to_lowercase();
    let missing: Vec<&str> = DICTATION_WORDS.iter().copied().filter(|w| !heard.contains(w)).collect();
    if !missing.is_empty() {
        fail!("the transcript {text:?} lacks {missing:?}");
    }
    Ok(format!("heard {text:?}"))
}

/// 7-Zip, on PATH or in its usual folder.
/// The files an NSIS installer installs, as 7-Zip opens it: paths relative to the install folder,
/// without NSIS's own `$PLUGINSDIR` and other `$` folders. The uninstaller is written at install
/// time, so it is not among them.
pub(crate) fn installer_payload(installer: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let Some(seven) = seven_zip() else {
        fail!("7-Zip is needed to open the installer's payload");
    };
    let work = TempDir::new("xtask-installer-")?;
    let mut command = Command::new(seven);
    command.arg("x").arg("-y").arg(format!("-o{}", work.path().display())).arg(installer);
    util::capture(&mut command)?;
    read_tree(work.path(), |relative| relative.starts_with('$'))
}

fn seven_zip() -> Option<PathBuf> {
    util::which("7z").or_else(|| {
        let folder =
            std::env::var_os("PROGRAMFILES").map(PathBuf::from).unwrap_or_else(|| "C:/Program Files".into());
        let path = folder.join("7-Zip/7z.exe");
        path.is_file().then_some(path)
    })
}

fn read_tree(base: &Path, skip: impl Fn(&str) -> bool) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for relative in util::files_under(base)? {
        if !skip(&relative) {
            files.insert(relative.clone(), read(&base.join(&relative))?);
        }
    }
    Ok(files)
}

fn write_tree(base: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<()> {
    for (name, raw) in files {
        let path = base.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).context(path.display())?;
        util::write(&path, raw)?;
    }
    Ok(())
}

fn is_checkout_at(root: &Path, commit: &str) -> bool {
    root.join(".git").exists()
        && util::git(root, &["rev-parse", "HEAD"]).is_ok_and(|head| head.trim() == commit)
}

pub(crate) fn check_windows(
    root: &Path,
    folder: &Path,
    name_file: Option<&Path>,
    model: Option<&Path>,
) -> Result<Results> {
    let mut results = Results::new();
    let version: Version = layout::release_version(root)?;
    let mut manifest = Value::Null;
    run(&mut results, "release layout, hashes and SHA256SUMS", || {
        manifest = layout::verify_layout(folder, &layout::WINDOWS, &version)?;
        Ok(format!(
            "{} artifacts, format {}",
            manifest["artifacts"].as_array().map_or(0, Vec::len),
            manifest["format_version"]
        ))
    });
    if manifest.is_null() {
        return Ok(results);
    }
    let names: BTreeMap<String, PathBuf> = manifest["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            (
                r["kind"].as_str().unwrap_or_default().to_owned(),
                folder.join(r["name"].as_str().unwrap_or_default()),
            )
        })
        .collect();
    let mut portable: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    run(&mut results, "portable ZIP recipe", || {
        let raw = read(&names["portable-exe-zip"])?;
        let files = layout::read_zip_bytes(&raw, "the portable ZIP")?;
        layout::verify_portable_files(&files)?;
        let identity = parse_json(&files["BUILD-IDENTITY.json"], "BUILD-IDENTITY.json")?;
        if util::sorted(&identity["source"]) != util::sorted(&manifest["provenance"]) {
            fail!("the portable ZIP was built from another commit");
        }
        let inputs = parse_json(&files["SOURCE-INPUTS.json"], "SOURCE-INPUTS.json")?;
        if is_checkout_at(root, identity["source"]["source_commit"].as_str().unwrap_or_default())
            && util::sorted(&inputs) != util::sorted(&json!(layout::source_inputs(root)?))
        {
            fail!("SOURCE-INPUTS.json differs from this checkout");
        }
        if layout::zip_bytes(&files, &BTreeSet::new())? != raw {
            fail!("the portable ZIP is not reproducible from its own members");
        }
        portable = files;
        Ok(format!("{} files; deterministic; marker and identity verified", portable.len()))
    });
    if !portable.is_empty() {
        run(&mut results, "portable payload matches the source", || {
            check_payload(root, &portable, "windows")
        });
        run(&mut results, "the build trusts an update key", || {
            check_trusts_update_key(root, &portable[PORTABLE_OWNER])
        });
        run(&mut results, "no build-machine paths in the programs", || {
            let programs: BTreeMap<String, Vec<u8>> = [PORTABLE_DESKTOP, PORTABLE_OWNER]
                .iter()
                .map(|n| ((*n).to_owned(), portable[*n].clone()))
                .collect();
            scan_build_paths(root, &programs)
        });
    }
    let mut installed: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    run(&mut results, "installer payload", || {
        if seven_zip().is_none() {
            return Ok("skipped: 7-Zip is not installed, so the installer's payload was not opened".into());
        }
        installed = installer_payload(&names["nsis-installer"])?;
        let mut excluded: BTreeSet<&str> =
            [PORTABLE_MARKER, "README-PORTABLE.txt", "ENTRY-HASHES.json", PORTABLE_DESKTOP]
                .into_iter()
                .collect();
        excluded.extend(LEGAL_FILES);
        excluded.extend(PORTABLE_METADATA);
        let expected: Vec<&String> = portable.keys().filter(|n| !excluded.contains(n.as_str())).collect();
        let missing: Vec<&&String> =
            expected.iter().filter(|n| !installed.contains_key(**n)).take(5).collect();
        if !missing.is_empty() {
            fail!("the installer lacks {missing:?}");
        }
        for name in &expected {
            if name.as_str() != PORTABLE_OWNER && installed[*name] != portable[*name] {
                fail!("the installer's {name} differs from the portable's");
            }
        }
        if installed[PORTABLE_OWNER] != portable[PORTABLE_OWNER] {
            fail!("the installed owner differs from the portable owner");
        }
        Ok(format!("{} files; payload equals the portable's", installed.len()))
    });
    if !portable.is_empty() {
        run(&mut results, "portable dictation transcribes", || dictation_check(&portable, model));
    }
    if !installed.is_empty() {
        run(&mut results, "installed dictation transcribes", || dictation_check(&installed, model));
    }
    let work = TempDir::new("xtask-release-files-")?;
    write_tree(work.path(), &portable)?;
    let prefixed: BTreeMap<String, Vec<u8>> =
        installed.iter().map(|(k, v)| (format!("installer/{k}"), v.clone())).collect();
    write_tree(work.path(), &prefixed)?;
    run(&mut results, "no private names in the release", || {
        identity_check(
            root,
            name_file,
            &[Scanned::Files(folder.to_path_buf()), Scanned::Files(work.path().to_path_buf())],
        )
    });
    Ok(results)
}

pub(crate) fn check_linux(root: &Path, folder: &Path, name_file: Option<&Path>) -> Result<Results> {
    let mut results = Results::new();
    let version = layout::release_version(root)?;
    let mut manifest = Value::Null;
    run(&mut results, "release layout, hashes and SHA256SUMS", || {
        manifest = layout::verify_layout(folder, &layout::LINUX, &version)?;
        Ok(format!(
            "{} artifact, format {}",
            manifest["artifacts"].as_array().map_or(0, Vec::len),
            manifest["format_version"]
        ))
    });
    if manifest.is_null() {
        return Ok(results);
    }
    let appimage =
        std::fs::canonicalize(folder.join(manifest["artifacts"][0]["name"].as_str().unwrap_or_default()))
            .context("the AppImage")?;
    let work = TempDir::new("xtask-appimage-")?;
    let mut files: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    run(&mut results, "AppImage opens", || {
        if !cfg!(target_os = "linux") {
            fail!("the AppImage can only be opened on Linux");
        }
        util::capture(
            Command::new(&appimage)
                .arg("--appimage-extract")
                .current_dir(work.path())
                .env("APPIMAGE_EXTRACT_AND_RUN", "1"),
        )?;
        files = read_tree(&work.path().join("squashfs-root"), |_| false)?;
        for name in ["usr/bin/sylvia-gm", "usr/bin/sylvia-gm-owner"] {
            if !files.contains_key(name) {
                fail!("the AppImage lacks {name}");
            }
        }
        Ok(format!("{} files", files.len()))
    });
    if !files.is_empty() {
        let prefix = "usr/lib/Sylvia GM/";
        run(&mut results, "AppImage payload matches the source", || {
            let payload: BTreeMap<String, Vec<u8>> = files
                .iter()
                .filter_map(|(name, raw)| {
                    name.strip_prefix(prefix).map(|rest| (rest.to_owned(), raw.clone()))
                })
                .collect();
            check_payload(root, &payload, "linux")
        });
        run(&mut results, "no build-machine paths in the programs", || {
            let programs: BTreeMap<String, Vec<u8>> = ["usr/bin/sylvia-gm", "usr/bin/sylvia-gm-owner"]
                .iter()
                .map(|n| ((*n).to_owned(), files[*n].clone()))
                .collect();
            scan_build_paths(root, &programs)
        });
        run(&mut results, "every bundled library has its notice", || {
            let notices = read_text(&folder.join("licenses/LINUX-BUNDLED-LIBRARIES.txt"))?;
            let shared = Regex::new(r"\.so(\.[0-9]+)*$").unwrap();
            let libraries: BTreeSet<String> = files
                .keys()
                .filter(|name| shared.is_match(name) && !name.starts_with(prefix))
                .map(|name| name.rsplit('/').next().unwrap_or(name).to_owned())
                .collect();
            let missing: Vec<&String> =
                libraries.iter().filter(|n| !notices.contains(n.as_str())).take(5).collect();
            if !missing.is_empty() {
                fail!("libraries without notices: {missing:?}");
            }
            Ok(format!("{} bundled libraries named", libraries.len()))
        });
        run(&mut results, "no private names in the release", || {
            identity_check(
                root,
                name_file,
                &[Scanned::Files(folder.to_path_buf()), Scanned::Files(work.path().join("squashfs-root"))],
            )
        });
    }
    Ok(results)
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let usage = "usage: cargo xtask check-release source|windows|linux|public [FOLDER] [--forbidden-name-file F] [--dictation-model M]";
    // Re-recording rewrites the vectors the tests compare against; a release check never does it.
    if std::env::var_os("SYLVIA_RERECORD_VECTORS").is_some_and(|value| !value.is_empty()) {
        eprintln!("SYLVIA_RERECORD_VECTORS is set: unset it. A release check never re-records its own expectations.");
        return 2;
    }
    let mut what = None;
    let mut folder = None;
    let mut name_file = None;
    let mut model = None;
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--forbidden-name-file" => name_file = iter.next().map(PathBuf::from),
            "--dictation-model" => model = iter.next().map(PathBuf::from),
            other if what.is_none() => what = Some(other.to_owned()),
            other if folder.is_none() => folder = Some(PathBuf::from(other)),
            _ => {
                eprintln!("{usage}");
                return 2;
            }
        }
    }
    let results = match (what.as_deref(), folder) {
        (Some("source"), None) => Ok(source_checks(root, name_file.as_deref())),
        (Some("windows"), Some(folder)) => {
            check_windows(root, &util::absolute(&folder), name_file.as_deref(), model.as_deref())
        }
        (Some("linux"), Some(folder)) => check_linux(root, &util::absolute(&folder), name_file.as_deref()),
        (Some("public"), Some(folder)) => {
            let mut results = Results::new();
            run(&mut results, "the GitHub release's files, sums and signed update manifests", || {
                public::verify(root, &util::absolute(&folder)).map(|()| String::new())
            });
            Ok(results)
        }
        _ => {
            eprintln!("{usage}");
            return 2;
        }
    };
    match results {
        Ok(results) => {
            print(&results);
            i32::from(!results.iter().all(|(_, passed, _)| *passed))
        }
        Err(e) => {
            eprintln!("check-release: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sapi_wavs_are_rewritten_with_a_plain_format_chunk() {
        let mut raw = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        raw.extend_from_slice(&18u32.to_le_bytes());
        raw.extend_from_slice(&[1, 0, 1, 0, 0x80, 0x3e, 0, 0, 0, 0x7d, 0, 0, 2, 0, 16, 0, 0, 0]);
        raw.extend_from_slice(b"data");
        raw.extend_from_slice(&5u32.to_le_bytes());
        raw.extend_from_slice(&[1, 2, 3, 4, 5, 0]);
        let plain = plain_wav(&raw).unwrap();
        assert_eq!(plain.len(), 44 + 4);
        assert_eq!(&plain[16..20], &16u32.to_le_bytes());
        assert_eq!(&plain[40..44], &4u32.to_le_bytes());
        assert_eq!(&plain[44..], &[1, 2, 3, 4]);
    }

    #[test]
    fn build_path_needles_name_the_checkout_in_both_encodings() {
        let needles = build_path_needles(Path::new("/work/some-checkout"));
        assert!(needles.contains(&b"/work/some-checkout".to_vec()));
        assert!(
            needles.contains(&"/work/some-checkout".encode_utf16().flat_map(|u| u.to_le_bytes()).collect())
        );
    }

    #[test]
    fn the_source_checks_pass_on_this_checkout_except_what_needs_the_network() {
        let root = util::root();
        for (name, check) in [
            ("versions", check_versions(&root)),
            ("tutorial", check_tutorial_assets(&root)),
            ("webui", check_webui_inventory(&root)),
            ("resources", check_resources(&root)),
            ("natives", check_speech_natives_pinned(&root)),
            ("webview2", check_no_webview2_requirement(&root)),
            ("skills", check_builder_skills(&root)),
        ] {
            assert!(check.is_ok(), "{name}: {check:?}");
        }
    }
}
