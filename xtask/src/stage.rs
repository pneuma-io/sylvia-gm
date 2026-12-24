//! Build the Rust owner sidecar and stage the files it ships, for Tauri bundling.
//!
//!     cargo xtask stage-owner        (Tauri's beforeBuildCommand, from the repository root)
//!
//! Tauri's `externalBin` takes `binaries/sylvia-gm-owner-<target triple>[.exe]` and installs it
//! beside the Sylvia GM program as `sylvia-gm-owner[.exe]`. Tauri's `resources` takes
//! `owner-resources/` and installs it as `resources/`: beside the programs on Windows, and in
//! `usr/lib/<product>/resources` in the Linux AppImage. The owner finds that folder by its marker
//! file (`sylvia_base::resources`) and reads every shipped file from it at its repository path:
//!
//! - the declared data files of `src-tauri/sidecar-data-files.json` (the bundled rulesets, the
//!   Severed Lands Setting, `app-data/campaign` and the character portraits in
//!   `app-data/portraits`), except the Builder skill documents, which the owner compiles in;
//! - the selected Campaign Plans (`bundled_plan_files`);
//! - `config/config.yaml`, the shipped defaults;
//! - `webui/`, the browser files of `src-tauri/webui-data-files.json`, for `--webui`;
//! - on Windows, `native/`: the speech libraries the `dictation` build loads, staged and
//!   hash-checked by `cargo xtask dictation-natives` (natives.rs).
//!
//! The Windows build needs the MSVC Build Tools. Each run works in a fresh folder under
//! `.owner-build/` and removes it when it succeeds (`SYLVIA_KEEP_OWNER_BUILD=1` keeps it); the
//! pinned speech downloads stay in `.owner-build/downloads` (or `SYLVIA_DICTATION_DOWNLOADS`)
//! so later builds reuse them once their hashes check.

use crate::fail;
use crate::layout::RESOURCES_MARKER;
use crate::natives;
use crate::util::{self, error, read_json, sha256_file, Context, Result};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::Command;
use sylvia_domain::package_library::validate_portable_path;

/// Declared data roots of sidecar-data-files.json. The owner reads each at its repository path.
const DATA_ROOTS: [&str; 6] = [
    "rulesets/srd-lite",
    "rulesets/riichi-mahjong",
    "campaign-settings/severed-lands",
    "app-data/skills",
    "app-data/campaign",
    "app-data/portraits",
];
/// Declared, checked, and not staged: `sylvia-agent` compiles the Builder skill documents in.
const COMPILED_IN_ROOTS: [&str; 1] = ["app-data/skills"];

/// `Path.resolve()`: the real path, without Windows' `\\?\` prefix.
pub(crate) fn resolved(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(real) => {
            let text = real.to_string_lossy();
            if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
                PathBuf::from(format!(r"\\{rest}"))
            } else if let Some(rest) = text.strip_prefix(r"\\?\") {
                PathBuf::from(rest)
            } else {
                real
            }
        }
        Err(_) => util::absolute(path),
    }
}

/// `text` quoted for a POSIX shell: as is when every character is safe, else in single quotes.
pub(crate) fn shell_quote(text: &str) -> String {
    let safe = !text.is_empty()
        && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || "@%+=:,./-".contains(c));
    if safe {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\"'\"'"))
    }
}

fn host_triple() -> Result<String> {
    let listing = util::capture(Command::new("rustc").arg("-vV"))?;
    listing
        .lines()
        .find_map(|line| line.strip_prefix("host: ").map(|s| s.trim().to_owned()))
        .ok_or_else(|| error("rustc did not report its host target triple"))
}

/// A data file inside its declared root, with no alias on the way.
fn contained_data_file(root: &Path, path: &Path) -> Result<PathBuf> {
    let real = resolved(path);
    if real != util::absolute(path) || !real.starts_with(resolved(root)) || !path.is_file() {
        fail!(
            "Sidecar data file is missing or outside its declared root; aliases are not allowed: {}",
            path.display()
        );
    }
    Ok(path.to_path_buf())
}

fn inventory(path: &Path, what: &str) -> Result<Vec<String>> {
    let document = read_json(path)?;
    let keys: BTreeSet<&str> = document.as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
    let files = document["files"].as_array().cloned().unwrap_or_default();
    if keys != BTreeSet::from(["files", "format"]) || document["format"] != json!(1) || files.is_empty() {
        fail!("{what} inventory is invalid");
    }
    let mut names = Vec::new();
    let mut seen = BTreeSet::new();
    for name in files {
        let Some(name) = name.as_str() else { fail!("{what} inventory path is invalid") };
        validate_portable_path(name)
            .map_err(|e| error(format!("{what} inventory path {name}: {}", e.message())))?;
        if !seen.insert(util::casefold(name)) {
            fail!("{what} inventory path is duplicated");
        }
        names.push(name.to_owned());
    }
    Ok(names)
}

/// The declared data files to stage, as (source, path under resources/).
pub(crate) fn sidecar_data_files(root: &Path) -> Result<Vec<(PathBuf, String)>> {
    let list = contained_data_file(root, &root.join("src-tauri/sidecar-data-files.json"))?;
    let mut selected = Vec::new();
    let mut covered = BTreeSet::new();
    for name in inventory(&list, "Sidecar data")? {
        let Some(source_root) = DATA_ROOTS.iter().find(|r| name.starts_with(&format!("{r}/"))) else {
            fail!("Sidecar data inventory path has no declared data root: {name}");
        };
        covered.insert(*source_root);
        let declared = root.join(source_root);
        if !resolved(&declared).starts_with(resolved(root)) {
            fail!("Sidecar data root is outside the repository");
        }
        let source = contained_data_file(&declared, &root.join(&name))?;
        if !COMPILED_IN_ROOTS.contains(source_root) {
            selected.push((source, name));
        }
    }
    if covered != DATA_ROOTS.into_iter().collect() {
        fail!("Sidecar data inventory must cover every declared data root");
    }
    Ok(selected)
}

/// The selected public Plans, never unrelated drafts or working directories.
pub(crate) fn campaign_plan_files(root: &Path) -> Result<Vec<(PathBuf, String)>> {
    let plans = root.join("campaign-plans");
    let files = sylvia_app::bundled_campaign_plans::bundled_plan_files(&plans)
        .map_err(|e| error(format!("bundled Plans: {}", e.message())))?;
    Ok(files
        .into_iter()
        .map(|path| {
            let relative = util::posix(path.strip_prefix(&plans).expect("a Plan file under campaign-plans"));
            (path, format!("campaign-plans/{relative}"))
        })
        .collect())
}

/// The declared browser assets, with containment checked before reads.
pub(crate) fn webui_files(root: &Path) -> Result<Vec<(PathBuf, String)>> {
    let list = contained_data_file(root, &root.join("src-tauri/webui-data-files.json"))?;
    let names = inventory(&list, "WebUI data")?;
    if !names.iter().any(|n| util::casefold(n) == "app.html") {
        fail!("WebUI data inventory must include app.html");
    }
    let frontend = root.join("src-tauri/frontend");
    names
        .into_iter()
        .map(|name| Ok((contained_data_file(&frontend, &frontend.join(&name))?, format!("webui/{name}"))))
        .collect()
}

/// JSON indented by one, with a final newline.
fn json_indent_one(value: &Value) -> Vec<u8> {
    use serde::Serialize;
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b" ");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    value.serialize(&mut serializer).expect("JSON values serialise");
    out.push(b'\n');
    out
}

/// Copy each file to its path under a fresh staging folder and write the marker.
pub(crate) fn stage_resources(staging: &Path, files: &[(PathBuf, String)]) -> Result<Vec<String>> {
    std::fs::create_dir(staging).context(staging.display())?;
    let mut staged = Vec::new();
    let mut seen = BTreeSet::new();
    for (source, name) in files {
        validate_portable_path(name).map_err(|e| error(format!("{name}: {}", e.message())))?;
        if !seen.insert(util::casefold(name)) || name == RESOURCES_MARKER {
            fail!("Owner resource path is duplicated: {name}");
        }
        util::copy_file(source, &staging.join(name))?;
        staged.push(name.clone());
    }
    staged.sort();
    util::write(&staging.join(RESOURCES_MARKER), json_indent_one(&json!({"format": 1, "files": staged})))?;
    Ok(staged)
}

/// `cargo build --release` of the owner for the target, with speech on Windows.
fn build_owner(root: &Path, triple: &str, link_path: Option<&Path>) -> Result<PathBuf> {
    let windows = triple.ends_with("windows-msvc");
    let mut command = Command::new("cargo");
    command.args([
        "build",
        "--release",
        "--locked",
        "-p",
        "sylvia-owner",
        "--bin",
        "sylvia-gm-owner",
        "--target",
        triple,
    ]);
    command.current_dir(root);
    if windows {
        command.args(["--features", "dictation"]);
        command.env("LIBRARY_PATH", link_path.expect("a Windows build has import libraries"));
    }
    // Source paths compiled into the program (panic locations) name no folder on this machine.
    let home = util::home();
    let cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(home.join(".cargo"));
    let rustup_home = std::env::var_os("RUSTUP_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(home.join(".rustup"));
    let remaps =
        [(resolved(root), "sylvia-gm"), (resolved(&cargo_home), "cargo"), (resolved(&rustup_home), "rustup")];
    // CARGO_ENCODED_RUSTFLAGS separates flags with 0x1F, so paths with spaces stay whole.
    let mut flags: Vec<String> =
        std::env::var("RUSTFLAGS").unwrap_or_default().split_whitespace().map(str::to_owned).collect();
    command.env_remove("RUSTFLAGS");
    for (source, alias) in &remaps {
        flags.push(format!("--remap-path-prefix={}={alias}", source.display()));
    }
    command.env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
    let target_dir = std::env::var_os("CARGO_TARGET_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or(root.join("target"));
    // C and C++ compiled by build scripts (ct2rs's cxx bridge on Windows) keep `__FILE__`, which
    // --remap-path-prefix doesn't reach: MSVC trims the same folders with /d1trimfile, GCC and
    // Clang with -ffile-prefix-map. CC_SHELL_ESCAPED_FLAGS lets the quoted paths keep their spaces.
    let mut folders = vec![resolved(&target_dir)];
    folders.extend(remaps.iter().map(|(path, _)| path.clone()));
    let c_flags: Vec<String> = folders
        .iter()
        .map(|folder| {
            if windows {
                format!("/d1trimfile:{}\\", folder.display())
            } else {
                format!("-ffile-prefix-map={}=.", folder.display())
            }
        })
        .collect();
    let variable_triple = triple.replace('-', "_");
    for name in [format!("CFLAGS_{variable_triple}"), format!("CXXFLAGS_{variable_triple}")] {
        let existing = std::env::var(&name).unwrap_or_default();
        let mut parts: Vec<String> = Vec::new();
        if !existing.trim().is_empty() {
            parts.push(existing.trim().to_owned());
        }
        parts.extend(c_flags.iter().map(|flag| shell_quote(flag)));
        command.env(&name, parts.join(" "));
    }
    command.env("CC_SHELL_ESCAPED_FLAGS", "1");
    util::run(&mut command)?;
    let built = target_dir
        .join(triple)
        .join("release")
        .join(format!("sylvia-gm-owner{}", if windows { ".exe" } else { "" }));
    if std::fs::metadata(&built).map(|m| m.len()).unwrap_or(0) == 0 {
        fail!("cargo did not create {}", built.display());
    }
    Ok(built)
}

/// A fresh work folder under `.owner-build`, owned by this run.
struct Workspace {
    parent: PathBuf,
    path: PathBuf,
    token: String,
}

impl Workspace {
    fn create(parent: &Path) -> Result<Self> {
        std::fs::create_dir_all(parent).context(parent.display())?;
        let parent = resolved(parent);
        let path = util::temporary_folder(&parent, "build-")?;
        let token = util::random_hex(16);
        util::write(
            &path.join(".invocation.json"),
            serde_json::to_vec(&json!({"token": token, "pid": std::process::id()})).unwrap(),
        )?;
        Ok(Self { parent, path, token })
    }

    /// Records the copied output and removes the work folder unless asked to keep it.
    fn finish(&self, output: &Path, keep: bool) -> Result<Value> {
        let marker = read_json(&self.path.join(".invocation.json"))?;
        if self.path.parent() != Some(self.parent.as_path())
            || !self.path.file_name().unwrap_or_default().to_string_lossy().starts_with("build-")
            || marker["token"] != json!(self.token)
        {
            fail!("Build cleanup target is not this invocation's own workspace");
        }
        let output = resolved(output);
        if output.starts_with(&self.path) {
            fail!("Final output must be copied outside disposable build work");
        }
        let mut record = json!({
            "format": 1,
            "build_id": self.path.file_name().unwrap().to_string_lossy(),
            "output_name": output.file_name().unwrap().to_string_lossy(),
            "output_sha256": sha256_file(&output)?,
            "output_bytes": std::fs::metadata(&output).context(output.display())?.len(),
            "cleanup": "retained",
        });
        if !keep {
            record["cleanup"] = match std::fs::remove_dir_all(&self.path) {
                Ok(()) => json!("completed"),
                Err(_) => json!("unavailable; workspace retained for inspection"),
            };
        }
        let receipt =
            self.parent.join(format!("{}.receipt.json", self.path.file_name().unwrap().to_string_lossy()));
        util::write_new(&receipt, &util::pretty_json(&record))?;
        Ok(record)
    }
}

pub(crate) fn stage_owner(root: &Path) -> Result<()> {
    let tauri_root = root.join("src-tauri");
    let triple = match std::env::var("TAURI_ENV_TARGET_TRIPLE") {
        Ok(value) if !value.is_empty() => value,
        _ => host_triple()?,
    };
    let windows = triple.ends_with("windows-msvc");
    // Each build owns a fresh directory under its source checkout. Never clean a global build
    // root that may belong to another live task.
    let owned = root.join(".owner-build");
    let workspace = Workspace::create(&owned)?;
    let mut files = sidecar_data_files(root)?;
    files.extend(campaign_plan_files(root)?);
    files.push((contained_data_file(root, &root.join("config/config.yaml"))?, "config/config.yaml".into()));
    files.extend(webui_files(root)?);
    let mut link_path = None;
    if windows {
        let downloads = std::env::var_os("SYLVIA_DICTATION_DOWNLOADS")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| owned.join("downloads"));
        let (native, libraries) = natives::stage(root, &workspace.path.join("dictation"), &downloads)?;
        for (name, _) in natives::SPEECH_NATIVES {
            files.push((native.join(name), format!("native/{name}")));
        }
        link_path = Some(libraries);
    }
    let built = build_owner(root, &triple, link_path.as_deref())?;
    // Tauri bundles owner-resources/ as resources/; a fresh folder keeps stale files out.
    let resources = tauri_root.join("owner-resources");
    if resources.exists() {
        std::fs::remove_dir_all(&resources).context(resources.display())?;
    }
    let staged = stage_resources(&resources, &files)?;
    println!("Staged {} owner resources in {}", staged.len(), resources.display());
    let binaries = tauri_root.join("binaries");
    std::fs::create_dir_all(&binaries).context(binaries.display())?;
    let destination = binaries.join(format!("sylvia-gm-owner-{triple}{}", if windows { ".exe" } else { "" }));
    std::fs::copy(&built, &destination).context(destination.display())?;
    println!(
        "Built {} ({} bytes, sha256={})",
        destination.display(),
        std::fs::metadata(&destination).context(destination.display())?.len(),
        sha256_file(&destination)?
    );
    let receipt =
        workspace.finish(&destination, std::env::var("SYLVIA_KEEP_OWNER_BUILD").as_deref() == Ok("1"))?;
    println!("Invocation build work: {}", receipt["cleanup"].as_str().unwrap_or_default());
    Ok(())
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    if !arguments.is_empty() {
        eprintln!("usage: cargo xtask stage-owner");
        return 2;
    }
    match stage_owner(root) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("stage-owner: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_quoting_matches_shlex() {
        assert_eq!(shell_quote("/d1trimfile:C:/x/"), "/d1trimfile:C:/x/");
        assert_eq!(shell_quote(r"/d1trimfile:D:\Code Work\x\"), r"'/d1trimfile:D:\Code Work\x\'");
        assert_eq!(shell_quote("it's"), "'it'\"'\"'s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn the_marker_is_written_with_one_space_indents() {
        assert_eq!(
            json_indent_one(&json!({"format": 1, "files": ["a", "b"]})),
            b"{\n \"format\": 1,\n \"files\": [\n  \"a\",\n  \"b\"\n ]\n}\n"
        );
    }

    #[test]
    fn the_declared_inventories_resolve_and_cover_their_roots() {
        let root = util::root();
        let data = sidecar_data_files(&root).unwrap();
        assert!(data.iter().any(|(_, name)| name == "app-data/campaign/ready-campaigns.json"));
        assert!(data.iter().any(|(_, name)| name == "app-data/portraits/catalogue.json"));
        assert!(!data.iter().any(|(_, name)| name.starts_with("app-data/skills/")));
        assert!(campaign_plan_files(&root)
            .unwrap()
            .iter()
            .any(|(_, name)| name == "campaign-plans/catalogue.json"));
        assert!(webui_files(&root).unwrap().iter().any(|(_, name)| name == "webui/app.html"));
    }

    /// The installed app builds its bundled packages from the declared files alone.
    #[test]
    fn every_file_of_a_bundled_package_is_declared_and_no_other() {
        use sylvia_app::bundled_packages::{package_files, BundledSources};
        let root = util::root();
        let sources = BundledSources::from_repository_root(&root);
        let named = |path: &Path| util::posix(path.strip_prefix(&root).expect("a repository file"));
        let data = sidecar_data_files(&root).unwrap();
        for package in [&sources.srd_root, &sources.setting_root] {
            let folder = format!("{}/", named(package));
            let declared: BTreeSet<&str> =
                data.iter().filter_map(|(_, name)| name.strip_prefix(&folder)).collect();
            let files = package_files(package).unwrap();
            let mut read: BTreeSet<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
            read.insert("package-record.json");
            let missing: Vec<_> = read.difference(&declared).collect();
            assert!(
                missing.is_empty(),
                "add to src-tauri/sidecar-data-files.json, from {folder}: {missing:?}"
            );
            let unread: Vec<_> = declared.difference(&read).collect();
            assert!(unread.is_empty(), "no package reads these files of {folder}: {unread:?}");
        }
        for file in [&sources.riichi_archive, &sources.rift_party_template] {
            let file = named(file);
            assert!(data.iter().any(|(_, name)| *name == file), "add {file} to the declared files");
        }
    }
}
