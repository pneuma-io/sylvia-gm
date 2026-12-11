//! Build the unsigned Sylvia GM release for this platform from a clean checkout.
//!
//!     cargo xtask build-release windows --output <new folder> --forbidden-name-file F --dictation-model M
//!     cargo xtask build-release linux   --output <new folder> --forbidden-name-file F
//!
//! Windows writes the NSIS installer and the portable ZIP; Linux (Ubuntu 22.04, so the AppImage
//! runs on distributions that old) writes the AppImage and LINUX-BUNDLED-LIBRARIES.txt. Both then
//! write the release layout (layout.rs) and run `check-release` over it; the build fails if any
//! check fails. A Windows build needs `--dictation-model`, the pinned speech model's folder (it
//! does not ship): the checks transcribe a clip with the built owner in its packaged layouts.
//! Tauri's beforeBuildCommand builds the owner and stages its resources
//! (`cargo xtask stage-owner`). The work folder (Cargo target, bundling tools) is kept on
//! failure and removed on success unless --keep-work.
//!
//! Options: --keep-work, --allow-newer-glibc (trial Linux builds only), --qualification STATE
//! (pending, passed, failed or not_available for every qualification field; default pending),
//! --appimage-tools DIR with --appimage-tools-sha256 HEX (a kept copy of the AppImage bundling
//! tools an earlier build recorded).

use crate::fail;
use crate::layout::{self, LayoutInputs, Platform, QUALIFICATION_STATES};
use crate::util::{self, error, read, read_json, Context, Result};
use crate::{bundled, check};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

const WINDOWS_TRIPLE: &str = "x86_64-pc-windows-msvc";
/// An AppImage carries the build machine's libraries and needs a C library at least as new as
/// theirs. Building on Ubuntu 22.04 keeps the result usable on distributions of that age.
const BASELINE_GLIBC: (u32, u32) = (2, 35);
/// The GStreamer plug-ins the web view needs for sound (WebAudio) and nothing else; without a
/// folder of its own the bundler copies every plug-in the build machine has.
const MEDIA_PLUGINS: [&str; 12] = [
    "app",
    "audioconvert",
    "audiomixer",
    "audiorate",
    "audioresample",
    "autodetect",
    "coreelements",
    "interleave",
    "playback",
    "pulseaudio",
    "typefindfunctions",
    "volume",
];

pub(crate) struct Options {
    pub platform: &'static Platform,
    pub output: PathBuf,
    pub name_file: PathBuf,
    pub keep_work: bool,
    pub allow_newer_glibc: bool,
    pub qualification: String,
    pub tools_copy: Option<PathBuf>,
    pub tools_sha256: Option<String>,
    pub dictation_model: Option<PathBuf>,
}

fn toolchain(root: &Path) -> Result<BTreeMap<String, String>> {
    let mut tools = BTreeMap::new();
    tools
        .insert("cargo".to_owned(), util::capture(Command::new("cargo").arg("--version").current_dir(root))?);
    tools
        .insert("rustc".to_owned(), util::capture(Command::new("rustc").arg("--version").current_dir(root))?);
    tools.insert(
        "tauri_cli".to_owned(),
        util::capture(Command::new("cargo").args(["tauri", "--version"]).current_dir(root))?,
    );
    Ok(tools)
}

/// Cargo's target in the work folder, and no build-machine path in panic locations.
fn build_environment(root: &Path, work: &Path, platform: &str, command: &mut Command) -> Result<()> {
    command.env("CARGO_TARGET_DIR", work.join("target")).env("CARGO_INCREMENTAL", "0");
    if !std::env::var("RUSTFLAGS").unwrap_or_default().trim().is_empty() {
        fail!("Pass extra Rust flags through CARGO_ENCODED_RUSTFLAGS, not RUSTFLAGS");
    }
    let home = util::home();
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(home.join(".cargo"));
    let rustup_home = std::env::var_os("RUSTUP_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(home.join(".rustup"));
    let remaps = [
        (root.to_path_buf(), "/sylvia/source"),
        (cargo_home.clone(), "/cargo"),
        (rustup_home, "/rustup"),
        (home, "/build-home"),
    ];
    let mut flags: Vec<String> = std::env::var("CARGO_ENCODED_RUSTFLAGS")
        .unwrap_or_default()
        .split('\x1f')
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    for (path, replacement) in &remaps {
        let native = path.to_string_lossy().into_owned();
        let posix = native.replace('\\', "/");
        let mut spellings = vec![native.clone()];
        if posix != native {
            spellings.push(posix);
        }
        for spelling in spellings {
            flags.push(format!("--remap-path-prefix={spelling}={replacement}"));
        }
    }
    if platform == "windows" {
        // No build path in the program's debug record.
        flags.extend(["-C".to_owned(), "link-arg=/PDBALTPATH:%_PDB%".to_owned()]);
        // C and C++ that crates compile with cl.exe (CTranslate2's cxx bridge) keep __FILE__ in
        // assertions; trim the build folders off it as --remap-path-prefix does for Rust. The
        // folders can hold spaces, so the flags are shell-quoted and cc is told to read them so.
        let trims: Vec<String> = [work.join("target"), root.to_path_buf(), cargo_home]
            .iter()
            .map(|path| crate::stage::shell_quote(&format!("/d1trimfile:{}\\", path.display())))
            .collect();
        command.env("CC_SHELL_ESCAPED_FLAGS", "1");
        for name in ["CFLAGS", "CXXFLAGS"] {
            let variable = format!("{name}_x86_64_pc_windows_msvc");
            let existing = std::env::var(&variable).unwrap_or_default();
            let joined: Vec<String> =
                std::iter::once(existing).chain(trims.iter().cloned()).filter(|s| !s.is_empty()).collect();
            command.env(&variable, joined.join(" "));
        }
    }
    command.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
    Ok(())
}

#[cfg(target_os = "linux")]
fn glibc() -> Result<(u32, u32)> {
    let text = util::capture(Command::new("getconf").arg("GNU_LIBC_VERSION"))?;
    let (name, version) = text.split_once(' ').ok_or_else(|| error("getconf gave no C library version"))?;
    if name != "glibc" {
        fail!("The build machine's C library is not glibc");
    }
    let mut parts = version.trim().split('.');
    let major = parts.next().and_then(|p| p.parse().ok()).ok_or_else(|| error("bad glibc version"))?;
    let minor = parts.next().and_then(|p| p.parse().ok()).ok_or_else(|| error("bad glibc version"))?;
    Ok((major, minor))
}

#[cfg(not(target_os = "linux"))]
fn glibc() -> Result<(u32, u32)> {
    fail!("glibc is a Linux build's question")
}

fn os_release() -> Result<String> {
    for line in util::read_text(Path::new("/etc/os-release"))?.lines() {
        if let Some(value) = line.strip_prefix("PRETTY_NAME=") {
            return Ok(value.trim().trim_matches('"').to_owned());
        }
    }
    fail!("The build machine does not describe its system")
}

/// One digest over the bundling tools: each file's name and SHA-256, in name order.
fn tools_digest(folder: &Path) -> Result<String> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(folder)
        .context(folder.display())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| std::fs::symlink_metadata(p).map(|m| m.is_file()).unwrap_or(false))
        .collect();
    entries.sort();
    let mut digest = Sha256::new();
    for path in entries {
        digest.update(path.file_name().unwrap().to_string_lossy().as_bytes());
        digest.update([0u8]);
        digest.update(Sha256::digest(read(&path)?));
    }
    Ok(hex::encode(digest.finalize()))
}

pub(crate) fn build(root: &Path, options: &Options) -> Result<()> {
    let platform = options.platform;
    let version = layout::release_version(root)?;
    if platform.name == "windows" && options.dictation_model.is_none() {
        fail!("A Windows build needs --dictation-model for the dictation check");
    }
    layout::require_clean_tree(root)?;
    let output = util::absolute(&options.output);
    if output.exists() {
        fail!("{} already exists", output.display());
    }
    if platform.name == "linux" {
        if !cfg!(target_os = "linux") {
            fail!("Build the Linux release on Linux");
        }
        if glibc()? > BASELINE_GLIBC && !options.allow_newer_glibc {
            fail!("Build Linux releases on Ubuntu 22.04 (glibc 2.35) so they run on older systems");
        }
    } else if !cfg!(windows) {
        fail!("Build the Windows release on Windows");
    }
    let failures: Vec<String> = check::source_checks(root, Some(&options.name_file))
        .into_iter()
        .filter(|(_, passed, _)| !passed)
        .map(|(name, _, detail)| format!("{name}: {detail}"))
        .collect();
    if !failures.is_empty() {
        fail!("Source checks failed: {failures:?}");
    }
    let inputs = layout::source_inputs(root)?;
    let notices = layout::notice_files(root)?;
    let source = layout::provenance(root)?;
    let tools = toolchain(root)?;
    let parent = output.parent().ok_or_else(|| error("the output has no parent folder"))?;
    let work = parent.join(format!(".{}-work", output.file_name().unwrap().to_string_lossy()));
    std::fs::create_dir_all(parent).context(parent.display())?;
    std::fs::create_dir(&work).context(work.display())?;
    eprintln!("work folder (kept on failure): {}", work.display());
    let mut command = Command::new("cargo");
    command.args(["tauri", "build", "--ci", "--no-sign", "--bundles"]).current_dir(root.join("src-tauri"));
    build_environment(root, &work, platform.name, &mut command)?;
    if platform.name == "windows" {
        command
            .arg("nsis")
            .arg("--config")
            .arg(format!("{{\"version\":\"{}\"}}", version.windows_installer()));
    } else {
        command.env("XDG_CACHE_HOME", work.join("cache"));
        if let Some(copy) = &options.tools_copy {
            // A kept copy of the bundling tools an earlier build ran; the bundler downloads them
            // (one from a moving "continuous" release) only when its cache lacks them.
            if Some(tools_digest(copy)?) != options.tools_sha256 {
                fail!("The kept AppImage tools do not match their recorded SHA-256");
            }
            let cache = work.join("cache/tauri");
            std::fs::create_dir_all(&cache).context(cache.display())?;
            for relative in util::files_under(copy)? {
                if relative.contains('/') {
                    continue;
                }
                std::fs::copy(copy.join(&relative), cache.join(&relative)).context(&relative)?;
                util::set_mode(&cache.join(&relative), 0o755)?;
            }
        }
        command.env("APPIMAGE_EXTRACT_AND_RUN", "1");
        let plugins = work.join("media-plugins");
        std::fs::create_dir(&plugins).context(plugins.display())?;
        let machine = util::capture(Command::new("uname").arg("-m"))?;
        let system = PathBuf::from(format!("/usr/lib/{machine}-linux-gnu/gstreamer-1.0"));
        for name in MEDIA_PLUGINS {
            let file = format!("libgst{name}.so");
            let source = util::regular_file(&system.join(&file), &format!("GStreamer plug-in {name}"))?;
            std::fs::copy(source, plugins.join(&file)).context(&file)?;
        }
        command.env("GSTREAMER_PLUGINS_DIR", &plugins).env_remove("GSTREAMER_INCLUDE_BAD_PLUGINS");
        command.arg("appimage");
    }
    util::run(&mut command)?;
    if layout::source_inputs(root)? != inputs || layout::notice_files(root)? != notices {
        fail!("The source changed during the build");
    }
    let bundle = work.join("target/release/bundle");
    let license = read(&root.join("LICENSE"))?;
    let qualification: BTreeMap<String, String> = platform
        .qualification_keys
        .iter()
        .map(|k| ((*k).to_owned(), options.qualification.clone()))
        .collect();
    let results = if platform.name == "windows" {
        let installers: Vec<PathBuf> = util::files_under(&bundle.join("nsis"))?
            .into_iter()
            .filter(|n| !n.contains('/') && n.ends_with(".exe"))
            .map(|n| bundle.join("nsis").join(n))
            .collect();
        if installers.len() != 1 {
            fail!("Tauri must produce exactly one NSIS installer");
        }
        let portable = work.join(format!("sylvia-gm-{}-windows-x86_64-portable.zip", version.version));
        let owner = root.join(format!("src-tauri/binaries/sylvia-gm-owner-{WINDOWS_TRIPLE}.exe"));
        let members = layout::portable_members(root, &work.join("target/release/sylvia-gm.exe"), &owner)?;
        layout::assemble_portable(&portable, &members, &source, &tools, &inputs)?;
        layout::assemble_layout(LayoutInputs {
            output: &output,
            platform,
            version: &version,
            artifacts: vec![(installers[0].clone(), "nsis-installer"), (portable, "portable-exe-zip")],
            source: &source,
            toolchain: &tools,
            qualification: &qualification,
            notices: &notices,
            license_bytes: &license,
            bundled_notices: None,
        })?;
        check::check_windows(root, &output, Some(&options.name_file), options.dictation_model.as_deref())?
    } else {
        let folder = bundle.join("appimage");
        let mut images = Vec::new();
        let mut appdirs = Vec::new();
        for entry in std::fs::read_dir(&folder).context(folder.display())? {
            let path = entry.context(folder.display())?.path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if name.ends_with(".AppImage") && path.is_file() {
                images.push(path);
            } else if name.ends_with(".AppDir") && path.is_dir() {
                appdirs.push(path);
            }
        }
        if images.len() != 1 || appdirs.len() != 1 {
            fail!("Tauri must produce exactly one AppImage and its AppDir");
        }
        let product = read_json(&root.join("src-tauri/tauri.conf.json"))?["productName"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let system = os_release()?;
        let notice_path = work.join(bundled::NOTICES_NAME);
        bundled::write_notices(&appdirs[0], &notice_path, &product, &system)?;
        let (major, minor) = glibc()?;
        let digest = tools_digest(&work.join("cache/tauri"))?;
        if options.tools_sha256.as_ref().is_some_and(|recorded| *recorded != digest) {
            fail!("The bundler replaced or added to the kept AppImage tools");
        }
        let mut toolchain = tools.clone();
        toolchain.insert("appimage_tools_sha256".into(), digest);
        toolchain.insert(
            "appimage_tools_source".into(),
            if options.tools_copy.is_some() { "kept copy" } else { "downloaded by the bundler" }.into(),
        );
        toolchain.insert("build_system".into(), system);
        toolchain.insert("glibc".into(), format!("{major}.{minor}"));
        let bundled_notices = read(&notice_path)?;
        layout::assemble_layout(LayoutInputs {
            output: &output,
            platform,
            version: &version,
            artifacts: vec![(images[0].clone(), "appimage")],
            source: &source,
            toolchain: &toolchain,
            qualification: &qualification,
            notices: &notices,
            license_bytes: &license,
            bundled_notices: Some(&bundled_notices),
        })?;
        check::check_linux(root, &output, Some(&options.name_file))?
    };
    check::print(&results);
    if !results.iter().all(|(_, passed, _)| *passed) {
        fail!("The release checks failed; the release folder is {}", output.display());
    }
    if !options.keep_work {
        let _ = std::fs::remove_dir_all(&work);
    }
    println!("built {}", output.display());
    Ok(())
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let usage = "usage: cargo xtask build-release windows|linux --output DIR --forbidden-name-file F [--dictation-model M] \
[--keep-work] [--allow-newer-glibc] [--qualification STATE] [--appimage-tools DIR --appimage-tools-sha256 HEX]";
    let mut platform = None;
    let (mut output, mut name_file, mut model, mut tools_copy, mut tools_sha256) =
        (None, None, None, None, None);
    let (mut keep_work, mut allow_newer_glibc) = (false, false);
    let mut qualification = "pending".to_owned();
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--output" => output = iter.next().map(PathBuf::from),
            "--forbidden-name-file" => name_file = iter.next().map(PathBuf::from),
            "--dictation-model" => model = iter.next().map(PathBuf::from),
            "--appimage-tools" => tools_copy = iter.next().map(PathBuf::from),
            "--appimage-tools-sha256" => tools_sha256 = iter.next().cloned(),
            "--qualification" => qualification = iter.next().cloned().unwrap_or_default(),
            "--keep-work" => keep_work = true,
            "--allow-newer-glibc" => allow_newer_glibc = true,
            "windows" | "linux" if platform.is_none() => platform = layout::platform(argument).ok(),
            _ => {
                eprintln!("{usage}");
                return 2;
            }
        }
    }
    let (Some(platform), Some(output), Some(name_file)) = (platform, output, name_file) else {
        eprintln!("{usage}");
        return 2;
    };
    if tools_copy.is_some() != tools_sha256.is_some()
        || !QUALIFICATION_STATES.contains(&qualification.as_str())
    {
        eprintln!("{usage}\n--appimage-tools and --appimage-tools-sha256 go together");
        return 2;
    }
    let options = Options {
        platform,
        output,
        name_file,
        keep_work,
        allow_newer_glibc,
        qualification,
        tools_copy,
        tools_sha256,
        dictation_model: model,
    };
    match build(root, &options) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("release build: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_tools_digest_covers_names_and_bytes() {
        let work = util::TempDir::new("xtask-tools-").unwrap();
        std::fs::write(work.path().join("b"), b"2").unwrap();
        std::fs::write(work.path().join("a"), b"1").unwrap();
        let mut expected = Sha256::new();
        for (name, raw) in [("a", b"1"), ("b", b"2")] {
            expected.update(name.as_bytes());
            expected.update([0u8]);
            expected.update(Sha256::digest(raw));
        }
        assert_eq!(tools_digest(work.path()).unwrap(), hex::encode(expected.finalize()));
    }
}
