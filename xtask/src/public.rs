//! Stage the files of one GitHub release from the Windows and Linux release folders.
//!
//!     cargo xtask public-release stage --windows <folder> --linux <folder> \
//!         --dictation-supplement <DICTATION-CODEC-SOURCE.zip> --output <new folder>
//!     cargo xtask public-release sums --output <folder>
//!     cargo xtask public-release verify --output <folder>
//!
//! Local staging only: nothing is uploaded, tagged or published. `stage` copies each artifact
//! under its public name (GitHub turns spaces into dots, so none has one), builds the notices ZIP
//! and the source ZIP from this checkout at the release commit, writes INSTALL.md, and starts
//! QUALIFICATION.md and PUBLIC-RELEASE.json with "[TO FILL" where only the qualification can say.
//! RELEASE-NOTES.md is written by hand. `sums` refuses while a text is missing or still has a
//! marker; then it refreshes PUBLIC-RELEASE.json's assets and writes SHA256SUMS.txt (every file
//! but the Linux set) and SHA256SUMS-linux.txt (the Linux set). `verify` checks the finished
//! folder.

use crate::fail;
use crate::layout::{self, Version};
use crate::natives::CODEC_SOURCE;
use crate::util::{self, error, parse_json, read, read_json, sha256_file, Context, Result};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const DICTATION: &str = "DICTATION-CODEC-SOURCE.zip";
const MARKER: &str = "[TO FILL";
const TEXTS: [&str; 4] = ["RELEASE-NOTES.md", "INSTALL.md", "QUALIFICATION.md", "PUBLIC-RELEASE.json"];
const LINUX_SET: [&str; 4] = ["appimage", "linux-manifest", "linux-unsigned", "linux-notices"];

/// Public name -> kind, for the files this release publishes.
fn public_names(version: &Version, commit: &str) -> BTreeMap<String, &'static str> {
    let v = &version.version;
    let short: String = commit.chars().take(7).collect();
    let mut names: BTreeMap<String, &'static str> = [
        (format!("Sylvia-GM_{}_x64-setup.exe", version.windows_installer()), "installer"),
        (format!("sylvia-gm-{v}-windows-x86_64-portable.zip"), "portable"),
        ("release-manifest.json".to_owned(), "windows-manifest"),
        ("UNSIGNED.txt".to_owned(), "windows-unsigned"),
        (format!("sylvia-gm-{v}-notices.zip"), "notices"),
        (format!("sylvia-gm-{v}-source-{short}.zip"), "source"),
        (DICTATION.to_owned(), "dictation"),
        (format!("sylvia-gm-{v}-linux-x86_64.AppImage"), "appimage"),
        (format!("sylvia-gm-{v}-linux-release-manifest.json"), "linux-manifest"),
        (format!("sylvia-gm-{v}-linux-UNSIGNED.txt"), "linux-unsigned"),
        ("LINUX-BUNDLED-LIBRARIES.txt".to_owned(), "linux-notices"),
    ]
    .into_iter()
    .collect();
    for text in TEXTS {
        names.insert(text.to_owned(), "text");
    }
    names
}

fn by_kind(names: &BTreeMap<String, &'static str>) -> BTreeMap<&'static str, String> {
    names.iter().map(|(name, kind)| (*kind, name.clone())).collect()
}

fn copy(source: &Path, target: &Path) -> Result<()> {
    if target.exists() {
        fail!("{} already exists", target.file_name().unwrap().to_string_lossy());
    }
    let source = util::regular_file(source, &source.file_name().unwrap().to_string_lossy())?;
    std::fs::copy(&source, target).context(target.display())?;
    if sha256_file(target)? != sha256_file(&source)? {
        fail!("{} changed while it was copied", target.file_name().unwrap().to_string_lossy());
    }
    Ok(())
}

pub fn install_text(version: &Version, names: &BTreeMap<String, &'static str>) -> String {
    let kinds = by_kind(names);
    let v = &version.version;
    format!(
        "# Sylvia GM {v}

Sylvia GM {v} is an unsigned alpha prerelease for Windows x64 and x86_64 Linux.
Check each download against `SHA256SUMS.txt` (Windows files) or `SHA256SUMS-linux.txt`
(the Linux files) before running it.

## Windows

For an installed copy, run `{installer}`. When an earlier Sylvia is installed, the
installer offers **Uninstall before installing**; your campaigns and settings are kept, because
the uninstaller's **Delete the application data** box is unticked by default.

For a portable copy, extract the whole `{portable}` to a writable folder and open
`Sylvia GM.exe`. Keep the programs, the `resources` and `licenses` folders and the other files
together. Campaigns and settings live in the adjacent `isolated-data` folder. Close Sylvia
normally before moving or updating that folder.

## Linux

Download `{appimage}`, make it executable (`chmod +x` on the file), then run it. It
needs glibc 2.35 or newer (Ubuntu 22.04, Debian 12, Fedora 36 or later) and FUSE 2 (`libfuse2`
on Ubuntu and Debian); without FUSE 2, run it with `--appimage-extract-and-run`.

## Existing campaigns

Before installing over an earlier alpha, close Sylvia normally and back up its complete data
folder. Existing campaigns open on the rules version they were created with.

## Notices and source

`{notices}` holds Sylvia GM's licence and the third-party notices. The source of this
build is `{source}`; `{DICTATION}` holds the source of the FFmpeg libraries the Windows
speech runtime uses.
",
        installer = kinds["installer"],
        portable = kinds["portable"],
        appimage = kinds["appimage"],
        notices = kinds["notices"],
        source = kinds["source"],
    )
}

pub fn stage(root: &Path, windows: &Path, linux: &Path, supplement: &Path, output: &Path) -> Result<()> {
    let version = layout::release_version(root)?;
    let win = layout::verify_layout(windows, &layout::WINDOWS, &version)?;
    let lin = layout::verify_layout(linux, &layout::LINUX, &version)?;
    let commit = win["provenance"]["source_commit"].as_str().unwrap_or_default().to_owned();
    if util::sorted(&lin["provenance"]) != util::sorted(&win["provenance"]) {
        fail!("The Windows and Linux builds come from different commits");
    }
    layout::require_clean_tree(root)?;
    if util::git(root, &["rev-parse", "HEAD"])?.trim() != commit {
        fail!("Check out the release commit before staging its source ZIP");
    }
    if sha256_file(supplement)? != CODEC_SOURCE.sha256 {
        fail!("{DICTATION} is not the pinned FFmpeg source supplement");
    }
    let names = public_names(&version, &commit);
    let kinds = by_kind(&names);
    std::fs::create_dir_all(output.parent().unwrap_or(Path::new("."))).context(output.display())?;
    std::fs::create_dir(output).context(output.display())?;
    let artifacts: BTreeMap<String, PathBuf> = win["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|r| {
            (
                r["kind"].as_str().unwrap_or_default().to_owned(),
                windows.join(r["name"].as_str().unwrap_or_default()),
            )
        })
        .collect();
    let appimage_name = lin["artifacts"][0]["name"].as_str().unwrap_or_default().to_owned();
    copy(&artifacts["nsis-installer"], &output.join(&kinds["installer"]))?;
    copy(&artifacts["portable-exe-zip"], &output.join(&kinds["portable"]))?;
    copy(&windows.join("release-manifest.json"), &output.join(&kinds["windows-manifest"]))?;
    copy(&windows.join("UNSIGNED.txt"), &output.join(&kinds["windows-unsigned"]))?;
    copy(supplement, &output.join(DICTATION))?;
    copy(&linux.join(&appimage_name), &output.join(&kinds["appimage"]))?;
    copy(&linux.join("release-manifest.json"), &output.join(&kinds["linux-manifest"]))?;
    copy(&linux.join("UNSIGNED.txt"), &output.join(&kinds["linux-unsigned"]))?;
    copy(&linux.join("licenses/LINUX-BUNDLED-LIBRARIES.txt"), &output.join(&kinds["linux-notices"]))?;
    let mut notices = BTreeMap::new();
    notices.insert("LICENSE".to_owned(), read(&windows.join("LICENSE"))?);
    for name in std::iter::once(layout::NOTICES_PATH).chain(layout::companions()) {
        notices.insert(name.to_owned(), read(&windows.join(name))?);
    }
    layout::write_zip(&output.join(&kinds["notices"]), &notices, &BTreeSet::new())?;
    layout::source_zip(root, &output.join(&kinds["source"]))?;
    util::write(&output.join("INSTALL.md"), install_text(&version, &names))?;
    let portable = layout::read_zip(&output.join(&kinds["portable"]))?;
    let identity = parse_json(&portable["BUILD-IDENTITY.json"], "BUILD-IDENTITY.json")?;
    let record = read_json(&root.join("rulesets/srd-lite/package-record.json"))?;
    let source_tree = win["provenance"]["source_tree"].as_str().unwrap_or_default().to_owned();
    let facts = json!({
        "product": "Sylvia GM",
        "version": version.version,
        "tag": version.tag(),
        "channel": version.channel,
        "publication": "public alpha prerelease (GitHub Pre-release)",
        "binary_source": commit,
        "binary_source_tree": source_tree,
        "binary_ruleset_version": record["version"],
        "binary_ruleset_content_sha256": record["content_sha256"],
        "portable_desktop_sha256": identity["desktop_sha256"],
        "owner_sha256": identity["owner_sha256"],
        "appimage_sha256": lin["artifacts"][0]["sha256"],
        "qualification": format!("{MARKER}: the installed and portable checks, and both Ubuntu checks]"),
        "installer_filename_mapping": {
            "built": artifacts["nsis-installer"].file_name().unwrap().to_string_lossy(),
            "public": kinds["installer"],
        },
        "appimage_filename_mapping": {"built": appimage_name, "public": kinds["appimage"]},
        "assets": [],
    });
    util::write(&output.join("PUBLIC-RELEASE.json"), util::pretty_json_ascii(&facts))?;
    util::write(
        &output.join("QUALIFICATION.md"),
        format!(
            "# Sylvia GM {} qualification\n\nExact binary source `{commit}` (tree `{source_tree}`). The bundled Ruleset is SRD Lite {}, content `{}`. The release payload checks (`cargo xtask check-release`) passed on both release folders when they were built.\n\n{MARKER}: installed, portable and Ubuntu results, what was not checked]\n",
            version.version,
            record["version"].as_str().unwrap_or_default(),
            record["content_sha256"].as_str().unwrap_or_default(),
        ),
    )?;
    println!("staged {}; write RELEASE-NOTES.md and fill the markers, then run sums", output.display());
    Ok(())
}

fn public_files(root: &Path, output: &Path) -> Result<BTreeMap<String, &'static str>> {
    let version = layout::release_version(root)?;
    let facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let names = public_names(&version, facts["binary_source"].as_str().unwrap_or_default());
    let mut present = BTreeSet::new();
    for entry in std::fs::read_dir(output).context(output.display())? {
        let path = entry.context(output.display())?.path();
        if path.is_file() {
            present.insert(path.file_name().unwrap().to_string_lossy().into_owned());
        }
    }
    present.remove("SHA256SUMS.txt");
    present.remove("SHA256SUMS-linux.txt");
    let expected: BTreeSet<String> = names.keys().cloned().collect();
    if present != expected {
        let odd: Vec<&String> = present.symmetric_difference(&expected).collect();
        fail!("Files differ from the release set: {odd:?}");
    }
    Ok(names)
}

pub fn sums(root: &Path, output: &Path) -> Result<()> {
    let missing: Vec<&str> = TEXTS.iter().copied().filter(|t| !output.join(t).is_file()).collect();
    if !missing.is_empty() {
        fail!("Write {} first", missing.join(", "));
    }
    let names = public_files(root, output)?;
    for text in TEXTS {
        if String::from_utf8_lossy(&read(&output.join(text))?).contains(MARKER) {
            fail!("{text} still has a {MARKER} marker");
        }
    }
    let mut facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let mut ordered: Vec<String> = names.keys().filter(|n| *n != "PUBLIC-RELEASE.json").cloned().collect();
    util::sort_casefold(&mut ordered);
    let mut assets = Vec::new();
    for name in &ordered {
        let path = output.join(name);
        assets.push(json!({
            "name": name,
            "size_bytes": std::fs::metadata(&path).context(path.display())?.len(),
            "sha256": sha256_file(&path)?,
        }));
    }
    facts["assets"] = Value::Array(assets);
    util::write(&output.join("PUBLIC-RELEASE.json"), util::pretty_json_ascii(&facts))?;
    let mut linux: Vec<String> = names
        .iter()
        .filter(|(_, kind)| LINUX_SET.contains(kind) && **kind != "linux-notices")
        .map(|(name, _)| name.clone())
        .collect();
    linux.push("LINUX-BUNDLED-LIBRARIES.txt".into());
    let windows: Vec<String> = names.keys().filter(|n| !linux.contains(n)).cloned().collect();
    util::write(&output.join("SHA256SUMS.txt"), layout::checksums(output, &windows)?)?;
    util::write(&output.join("SHA256SUMS-linux.txt"), layout::checksums(output, &linux)?)?;
    println!(
        "wrote PUBLIC-RELEASE.json assets, SHA256SUMS.txt ({}) and SHA256SUMS-linux.txt ({})",
        windows.len(),
        linux.len()
    );
    verify(root, output)
}

pub fn verify(root: &Path, output: &Path) -> Result<()> {
    let names = public_files(root, output)?;
    let facts = read_json(&output.join("PUBLIC-RELEASE.json"))?;
    let assets: BTreeMap<String, Value> = facts["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| (row["name"].as_str().unwrap_or_default().to_owned(), row.clone()))
        .collect();
    let expected: BTreeSet<String> = names.keys().filter(|n| *n != "PUBLIC-RELEASE.json").cloned().collect();
    if assets.keys().cloned().collect::<BTreeSet<_>>() != expected {
        fail!("PUBLIC-RELEASE.json's assets are not the release's files");
    }
    for (name, row) in &assets {
        let path = output.join(name);
        let size = std::fs::metadata(&path).context(path.display())?.len();
        if row["size_bytes"] != json!(size) || row["sha256"] != json!(sha256_file(&path)?) {
            fail!("{name} does not match PUBLIC-RELEASE.json");
        }
    }
    let linux: Vec<String> =
        names.iter().filter(|(_, kind)| LINUX_SET.contains(kind)).map(|(name, _)| name.clone()).collect();
    let windows: Vec<String> = names.keys().filter(|n| !linux.contains(n)).cloned().collect();
    if read(&output.join("SHA256SUMS.txt"))? != layout::checksums(output, &windows)?
        || read(&output.join("SHA256SUMS-linux.txt"))? != layout::checksums(output, &linux)?
    {
        fail!("The SHA256SUMS files do not match");
    }
    let version = layout::release_version(root)?;
    if facts["version"] != json!(version.version)
        || facts["tag"] != json!(version.tag())
        || names.keys().any(|name| name.contains(' '))
    {
        fail!("The release's version, tag or file names are wrong");
    }
    println!("verified {} files of {}", names.len(), version.tag());
    Ok(())
}

pub fn main(root: &Path, arguments: &[String]) -> i32 {
    let usage = "usage: cargo xtask public-release stage|sums|verify --output DIR \
[--windows DIR --linux DIR --dictation-supplement ZIP]";
    let mut action = None;
    let (mut output, mut windows, mut linux, mut supplement) = (None, None, None, None);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--output" => output = iter.next().map(PathBuf::from),
            "--windows" => windows = iter.next().map(PathBuf::from),
            "--linux" => linux = iter.next().map(PathBuf::from),
            "--dictation-supplement" => supplement = iter.next().map(PathBuf::from),
            "stage" | "sums" | "verify" if action.is_none() => action = Some(argument.clone()),
            _ => {
                eprintln!("{usage}");
                return 2;
            }
        }
    }
    let (Some(action), Some(output)) = (action, output) else {
        eprintln!("{usage}");
        return 2;
    };
    let output = util::absolute(&output);
    let result = match action.as_str() {
        "stage" => match (windows, linux, supplement) {
            (Some(w), Some(l), Some(s)) => stage(root, &util::absolute(&w), &util::absolute(&l), &s, &output),
            _ => Err(error("stage needs --windows, --linux and --dictation-supplement")),
        },
        "sums" => sums(root, &output),
        _ => verify(root, &output),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("public release: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn public_names_have_no_spaces_and_install_text_names_them() {
        let version = Version::new("0.4.2", "alpha");
        let names = public_names(&version, &"c".repeat(40));
        assert_eq!(names.len(), 15);
        assert!(names.keys().all(|n| !n.contains(' ')));
        assert!(names.contains_key("sylvia-gm-0.4.2-source-ccccccc.zip"));
        let text = install_text(&version, &names);
        assert!(text.contains("run `Sylvia-GM_0.4.2_x64-setup.exe`"));
        assert!(text.contains("`sylvia-gm-0.4.2-linux-x86_64.AppImage`"));
    }
}
