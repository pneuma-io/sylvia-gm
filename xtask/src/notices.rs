//! Write or check the third-party notices and the covered-source supplement Sylvia GM ships.
//!
//!     cargo xtask notices write   # rewrite the committed files below
//!     cargo xtask notices check   # exit 1 if a rewrite would change them
//!
//! Written from the locked Rust dependency graphs and the committed texts in licenses/third-party:
//!
//! - dependency-notices.txt: every third-party crate linked into the desktop host and the owner
//!   (Windows x86_64 and Linux x86_64), each with its own licence files; the code the Rust port
//!   translated from other projects (docs/rust-port/third-party-ports.md); the native libraries
//!   the Windows speech runtime loads; and the Microsoft WebView2 loader.
//! - licenses/COVERED-SOURCE.zip, COVERED-SOURCE-MAP.json and COVERED-SOURCE-README.md: the
//!   published source of every MPL-2.0 crate in those graphs, as crates.io serves it.
//!
//! Needs cargo and the crate sources (`cargo fetch` in the repository and in src-tauri). The
//! output does not depend on the machine: paths never appear in it.

use crate::fail;
use crate::layout;
use crate::util::{self, error, pretty_json, read, read_json, sha256, Context, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

/// A program: (platform, target triple, manifest, package, features).
type Program = (&'static str, &'static str, &'static str, &'static str, &'static [&'static str]);

/// The shipped programs.
const SHIPPED: [Program; 4] = [
    ("windows", "x86_64-pc-windows-msvc", "Cargo.toml", "sylvia-owner", &["dictation"]),
    ("linux", "x86_64-unknown-linux-gnu", "Cargo.toml", "sylvia-owner", &[]),
    ("windows", "x86_64-pc-windows-msvc", "src-tauri/Cargo.toml", "sylvia-gm", &[]),
    ("linux", "x86_64-unknown-linux-gnu", "src-tauri/Cargo.toml", "sylvia-gm", &[]),
];
/// The Combat Lab's engine, which its page downloads.
const LAB: [Program; 1] = [("browser", "wasm32-wasip1", "Cargo.toml", "sylvia-lab", &[])];
/// Crates that compile C sources they carry: the licence of that vendored code, inside the crate.
const VENDORED: [(&str, &str); 3] = [
    ("libz-sys", "src/zlib/LICENSE"),
    ("onig_sys", "oniguruma/COPYING"),
    ("ring", "third_party/fiat/LICENSE"),
];
const COPYLEFT_SOURCE: &str = "MPL-2.0";
const RULE: &str = "========================================================================";

#[derive(Debug, Clone)]
pub(crate) struct Crate {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub repository: String,
    pub folder: PathBuf,
    pub platforms: BTreeSet<String>,
}

impl Crate {
    fn key(&self) -> String {
        format!("{} {}", self.name, self.version)
    }
}

fn cargo(root: &Path, arguments: &[&str], manifest: &str) -> Result<String> {
    let output = Command::new("cargo")
        .args(arguments)
        .arg("--manifest-path")
        .arg(root.join(manifest))
        .output()
        .map_err(|e| error(format!("cargo {} failed: {e}", arguments[0])))?;
    if !output.status.success() {
        fail!("cargo {} failed: {}", arguments[0], String::from_utf8_lossy(&output.stderr).trim());
    }
    String::from_utf8(output.stdout).map_err(|_| error(format!("cargo {} wrote non-UTF-8", arguments[0])))
}

/// One part of `re.split(r"[.+-]", version)`: a number or text.
#[derive(Debug, PartialEq, Eq)]
enum Part {
    Number(u64),
    Text(String),
}

fn version_key(version: &str) -> Vec<Part> {
    version
        .split(['.', '+', '-'])
        .map(|part| match part.parse::<u64>() {
            Ok(number) if part.bytes().all(|b| b.is_ascii_digit()) => Part::Number(number),
            _ => Part::Text(part.to_owned()),
        })
        .collect()
}

fn compare_versions(left: &str, right: &str) -> Ordering {
    let (left, right) = (version_key(left), version_key(right));
    for (a, b) in left.iter().zip(&right) {
        let order = match (a, b) {
            (Part::Number(a), Part::Number(b)) => a.cmp(b),
            (Part::Text(a), Part::Text(b)) => a.cmp(b),
            // No locked pair of one crate's versions mixes a number and text here.
            (Part::Number(_), Part::Text(_)) => Ordering::Less,
            (Part::Text(_), Part::Number(_)) => Ordering::Greater,
        };
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

/// Third-party crates linked into the shipped programs.
pub(crate) fn shipped_crates(root: &Path) -> Result<Vec<Crate>> {
    crates_of(root, &SHIPPED)
}

/// Third-party crates linked into `programs`: their normal dependency graphs without
/// build, dev or proc-macro dependencies. Proc-macros run only while compiling, and cargo
/// resolves their dependencies for the build machine, so including them would make the list
/// depend on where it was written.
fn crates_of(root: &Path, programs: &[Program]) -> Result<Vec<Crate>> {
    let mut packages: HashMap<(String, String), Value> = HashMap::new();
    let manifests: BTreeSet<&str> = programs.iter().map(|row| row.2).collect();
    for manifest in manifests {
        let metadata: Value = serde_json::from_str(&cargo(
            root,
            &["metadata", "--format-version", "1", "--locked", "--all-features"],
            manifest,
        )?)
        .context("cargo metadata")?;
        for package in metadata["packages"].as_array().into_iter().flatten() {
            let key = (
                package["name"].as_str().unwrap_or_default().to_owned(),
                package["version"].as_str().unwrap_or_default().to_owned(),
            );
            packages.insert(key, package.clone());
        }
    }
    let mut crates: BTreeMap<(String, String), Crate> = BTreeMap::new();
    for (platform, target, manifest, package, features) in programs.iter().copied() {
        let mut arguments =
            vec!["tree", "--locked", "-e", "normal,no-proc-macro", "--target", target, "-p", package];
        arguments.extend(["--prefix", "none", "--format", "{p}"]);
        let joined = features.join(",");
        if !features.is_empty() {
            arguments.extend(["--features", joined.as_str()]);
        }
        for line in cargo(root, &arguments, manifest)?.lines() {
            let words: Vec<&str> = line.split_whitespace().collect();
            if words.len() < 2 || !words[1].starts_with('v') {
                continue;
            }
            let (name, version) = (words[0].to_owned(), words[1][1..].to_owned());
            let Some(record) = packages.get(&(name.clone(), version.clone())) else {
                fail!("{name} {version} is not in cargo metadata");
            };
            if record["source"].is_null() {
                continue; // Sylvia GM's own crates: covered by LICENSE.
            }
            let entry = crates.entry((name.clone(), version.clone())).or_insert_with(|| Crate {
                name: name.clone(),
                version: version.clone(),
                licence: record["license"].as_str().unwrap_or_default().to_owned(),
                repository: record["repository"].as_str().unwrap_or_default().to_owned(),
                folder: Path::new(record["manifest_path"].as_str().unwrap_or_default())
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_default(),
                platforms: BTreeSet::new(),
            });
            entry.platforms.insert(platform.to_owned());
        }
    }
    let mut list: Vec<Crate> = crates.into_values().collect();
    list.sort_by(|a, b| a.name.cmp(&b.name).then_with(|| compare_versions(&a.version, &b.version)));
    Ok(list)
}

/// Strict Windows-1252: the five undefined bytes are refused.
fn decode_cp1252(raw: &[u8]) -> Option<String> {
    const HIGH: [u32; 32] = [
        0x20AC, 0, 0x201A, 0x0192, 0x201E, 0x2026, 0x2020, 0x2021, 0x02C6, 0x2030, 0x0160, 0x2039, 0x0152, 0,
        0x017D, 0, 0, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2013, 0x2014, 0x02DC, 0x2122, 0x0161, 0x203A,
        0x0153, 0, 0x017E, 0x0178,
    ];
    raw.iter()
        .map(|&byte| match byte {
            0x80..=0x9F => match HIGH[(byte - 0x80) as usize] {
                0 => None,
                code => char::from_u32(code),
            },
            other => Some(other as char),
        })
        .collect()
}

/// `str.isspace()` for the characters that end text files.
fn python_space(c: char) -> bool {
    c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c)
}

fn text(raw: &[u8], label: &str) -> Result<String> {
    let decoded = match std::str::from_utf8(raw.strip_prefix(b"\xef\xbb\xbf").unwrap_or(raw)) {
        Ok(text) => text.to_owned(),
        // Intel's licence files.
        Err(_) => decode_cp1252(raw).ok_or_else(|| error(format!("{label} is neither UTF-8 nor cp1252")))?,
    };
    let normalised = decoded.replace("\r\n", "\n").replace('\r', "\n");
    let text = normalised.trim_end_matches(python_space).to_owned() + "\n";
    if text.trim_matches(python_space).is_empty() {
        fail!("{label} is empty");
    }
    Ok(text)
}

fn licence_name(name: &str) -> bool {
    Regex::new(r"(?i)^(licen[cs]e|copying|copyright|notice|unlicense)").unwrap().is_match(name)
}

/// (name, text) of each licence file the crate carries, or its recorded upstream copy.
fn licence_files(root: &Path, krate: &Crate, fallbacks: &Value) -> Result<Vec<(String, String)>> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(&krate.folder)
        .context(krate.folder.display())?
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.is_file() && licence_name(&path.file_name().unwrap().to_string_lossy()))
        .collect();
    files.sort_by_cached_key(|path| util::casefold(&path.file_name().unwrap().to_string_lossy()));
    let mut found = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let body = text(&read(&path)?, &format!("{} {name}", krate.key()))?;
        found.push((name, body));
    }
    for (crate_name, relative) in VENDORED {
        if crate_name != krate.name {
            continue;
        }
        let path = krate.folder.join(relative);
        if !path.is_file() {
            fail!("{} lacks its vendored licence {relative}", krate.key());
        }
        found.push((relative.to_owned(), text(&read(&path)?, &format!("{} {relative}", krate.key()))?));
    }
    if !found.is_empty() {
        return Ok(found);
    }
    // An entry's "version" is one version or a list of them, for a crate locked at several.
    let entry = &fallbacks[&krate.name];
    let version = json!(krate.version);
    let listed = entry["version"] == version
        || entry["version"].as_array().is_some_and(|versions| versions.contains(&version));
    if !listed {
        fail!(
            "{} ({}) carries no licence file; add its upstream licence to licenses/third-party/crates and crate-licences.json",
            krate.key(),
            krate.licence
        );
    }
    let mut result = Vec::new();
    for relative in entry["files"].as_array().into_iter().flatten() {
        let relative = relative.as_str().unwrap_or_default();
        let path = root.join("licenses/third-party/crates").join(relative);
        let leaf = Path::new(relative).file_name().unwrap().to_string_lossy().into_owned();
        result.push((
            format!("{leaf} (upstream, {})", entry["source"].as_str().unwrap_or_default()),
            text(&read(&path)?, relative)?,
        ));
    }
    Ok(result)
}

fn section(title: &str) -> String {
    format!("{RULE}\n{title}\n{RULE}\n")
}

/// The crates' table and every licence text it names, and how many texts there are.
fn crate_notices(root: &Path, crates: &[Crate]) -> Result<(String, usize)> {
    let fallbacks = read_json(&root.join("licenses/third-party/crate-licences.json"))?["crates"].clone();
    let mut texts: HashMap<String, usize> = HashMap::new();
    let mut bodies: Vec<(usize, String, Vec<String>)> = Vec::new();
    let mut table = Vec::new();
    for krate in crates {
        let mut refs = Vec::new();
        for (name, body) in licence_files(root, krate, &fallbacks)? {
            let digest = sha256(body.as_bytes());
            let number = *texts.entry(digest).or_insert_with(|| {
                bodies.push((bodies.len() + 1, body.clone(), Vec::new()));
                bodies.len()
            });
            bodies[number - 1].2.push(format!("{} ({name})", krate.key()));
            refs.push(format!("T{number}"));
        }
        let platforms: Vec<&str> = krate.platforms.iter().map(String::as_str).collect();
        // A crate that names only a licence file (`license-file`, as libyaml-safer does): its
        // text is still among the numbered texts it points to.
        let licence = if krate.licence.is_empty() { "licence file only" } else { &krate.licence };
        table.push(format!("{} | {licence} | {} | {}", krate.key(), platforms.join(", "), refs.join(" ")));
    }
    let mut out = section("1. Rust crates");
    out.push_str(
        "\nEach crate: name and version | licence as the crate declares it | platforms it ships on |\n\
the licence texts below that it carries (T<n>). Each distinct text is printed once.\n\n",
    );
    out.push_str(&(table.join("\n") + "\n\n"));
    for (number, body, users) in &bodies {
        out.push_str(&section(&format!("T{number}")));
        out.push_str(&(util::fill(&format!("Carried by: {}", users.join("; ")), 96) + "\n\n"));
        out.push_str(&(body.clone() + "\n"));
    }
    Ok((out, bodies.len()))
}

/// Each component `list` names, with its licence texts, and how many there are.
fn component_notices(root: &Path, list: &str) -> Result<(String, usize)> {
    let components = read_json(&root.join(list))?["components"].as_array().cloned().unwrap_or_default();
    let mut out = section("2. Other components");
    out.push('\n');
    for component in &components {
        let heading = format!(
            "{} {} | {}",
            component["name"].as_str().unwrap_or_default(),
            component["version"].as_str().unwrap_or_default(),
            component["licence"].as_str().unwrap_or_default()
        );
        out.push_str(&section(&heading));
        out.push_str(
            &(component["about"].as_str().unwrap_or_default().trim_end_matches(python_space).to_owned()
                + "\n\n"),
        );
        for relative in component["files"].as_array().into_iter().flatten() {
            let relative = relative.as_str().unwrap_or_default();
            let leaf = Path::new(relative).file_name().unwrap().to_string_lossy().into_owned();
            out.push_str(&format!("--- {leaf} ---\n"));
            out.push_str(&(text(&read(&root.join(relative))?, relative)? + "\n"));
        }
    }
    Ok((out, components.len()))
}

pub(crate) fn render_notices(root: &Path, crates: &[Crate]) -> Result<String> {
    let (crate_part, texts) = crate_notices(root, crates)?;
    let (component_part, components) = component_notices(root, "licenses/third-party/components.json")?;
    let mut out = String::new();
    out.push_str("Sylvia GM: third-party notices\n\n");
    out.push_str(&format!(
        "Sylvia GM's own terms are in LICENSE. This file covers the third-party software in the\n\
desktop program and the owner program that Sylvia GM ships for Windows x86_64 and Linux\n\
x86_64. A Linux AppImage also carries libraries copied from the system it was built on;\n\
LINUX-BUNDLED-LIBRARIES.txt beside it lists them with their own notices. The Rust standard\n\
library's notices are in the licenses folder (RUST-STDLIB-*), and the source of the\n\
MPL-2.0 crates is in licenses/COVERED-SOURCE.zip.\n\n\
Parts:\n  1. Rust crates ({} crates, {texts} distinct licence texts)\n  2. Other components ({components} entries): code translated from other\n     projects, the native libraries the Windows speech runtime loads, and the Microsoft\n     WebView2 loader\n\n",
        crates.len(),
    ));
    out.push_str(&crate_part);
    out.push_str(&component_part);
    Ok(out)
}

/// The third-party software in the Combat Lab's page.
pub(crate) fn lab_notices(root: &Path) -> Result<String> {
    let crates = crates_of(root, &LAB)?;
    Ok(crate_notices(root, &crates)?.0
        + &component_notices(root, "licenses/third-party/lab-components.json")?.0)
}

/// COVERED-SOURCE.zip, its map and its README: each MPL-2.0 crate's published archive.
pub(crate) fn covered_source(root: &Path, crates: &[Crate]) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>)> {
    let readme = read(&root.join("licenses/third-party/COVERED-SOURCE-README.md"))?;
    let mut records = Vec::new();
    let mut members: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    members.insert("README.md".into(), readme.clone());
    for krate in crates.iter().filter(|c| c.licence.contains(COPYLEFT_SOURCE)) {
        // <cargo home>/registry/src/<index>/<crate>  ->  <cargo home>/registry/cache/<index>/<crate>.crate
        let index = krate.folder.parent().ok_or_else(|| error("a crate folder has no index"))?;
        let registry =
            index.parent().and_then(Path::parent).ok_or_else(|| error("a crate is not in a registry"))?;
        let folder_name = krate.folder.file_name().unwrap().to_string_lossy().into_owned();
        let archive =
            registry.join("cache").join(index.file_name().unwrap()).join(format!("{folder_name}.crate"));
        if !archive.is_file() {
            fail!("{}: {folder_name}.crate is not in the cargo cache (cargo fetch)", krate.key());
        }
        let raw = read(&archive)?;
        let name = format!("crates/{folder_name}.crate");
        records.push(json!({
            "path": name,
            "crate": krate.name,
            "version": krate.version,
            "licence": krate.licence,
            "platforms": krate.platforms.iter().collect::<Vec<_>>(),
            "repository": krate.repository,
            "size_bytes": raw.len(),
            "sha256": sha256(&raw),
        }));
        members.insert(name, raw);
    }
    let source_map = json!({"format": 2, "source_files": records});
    members.insert("SOURCE-MAP.json".into(), pretty_json(&source_map));
    // Stored, not deflated: the crate archives are gzip already, and DEFLATE output depends on
    // the zlib build, so the committed bytes must not.
    let blob = layout::stored_zip_bytes(&members)?;
    let mut outer = source_map;
    outer["archive"] = json!({"size_bytes": blob.len(), "sha256": sha256(&blob)});
    outer["recipient_readme"] = json!("COVERED-SOURCE-README.md");
    Ok((blob, pretty_json(&outer), readme))
}

/// Every file the notices write, with the bytes it should hold.
pub(crate) fn outputs(root: &Path) -> Result<Vec<(PathBuf, Vec<u8>)>> {
    let crates = shipped_crates(root)?;
    let (blob, source_map, readme) = covered_source(root, &crates)?;
    Ok(vec![
        (root.join("dependency-notices.txt"), render_notices(root, &crates)?.into_bytes()),
        (root.join("licenses/COVERED-SOURCE.zip"), blob),
        (root.join("licenses/COVERED-SOURCE-MAP.json"), source_map),
        (root.join("licenses/COVERED-SOURCE-README.md"), readme),
    ])
}

/// The outputs whose file is missing or differs.
pub(crate) fn stale(expected: &[(PathBuf, Vec<u8>)]) -> Vec<PathBuf> {
    expected
        .iter()
        .filter(|(path, raw)| std::fs::read(path).ok().as_ref() != Some(raw))
        .map(|(path, _)| path.clone())
        .collect()
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let action = arguments.first().map(String::as_str).unwrap_or_default();
    if !["write", "check"].contains(&action) {
        eprintln!("usage: cargo xtask notices write|check");
        return 2;
    }
    let expected = match outputs(root) {
        Ok(expected) => expected,
        Err(e) => {
            eprintln!("notices: {e}");
            return 2;
        }
    };
    let stale = stale(&expected);
    let relative = |path: &Path| util::posix(path.strip_prefix(root).unwrap_or(path));
    if action == "write" {
        for (path, raw) in &expected {
            if stale.contains(path) {
                if let Err(e) = util::write(path, raw) {
                    eprintln!("notices: {e}");
                    return 2;
                }
            }
            println!("{} {}", if stale.contains(path) { "wrote" } else { "unchanged" }, relative(path));
        }
        return 0;
    }
    for path in &stale {
        println!("notices: {} is out of date (cargo xtask notices write)", relative(path));
    }
    i32::from(!stale.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_sort_numerically_by_part() {
        let mut versions = vec!["0.61.2", "0.52.0", "0.9.10", "0.9.9", "1.0.0"];
        versions.sort_by(|a, b| compare_versions(a, b));
        assert_eq!(versions, ["0.9.9", "0.9.10", "0.52.0", "0.61.2", "1.0.0"]);
    }

    #[test]
    fn licence_texts_are_normalised_like_python() {
        assert_eq!(text(b"\xef\xbb\xbfA\r\nB\rC  \n\n", "x").unwrap(), "A\nB\nC\n");
        assert_eq!(
            text(b"Copyright \xa9 Intel \x93x\x94", "x").unwrap(),
            "Copyright \u{a9} Intel \u{201c}x\u{201d}\n"
        );
        assert!(text(b" \n", "x").is_err());
        assert!(licence_name("LICENSE-MIT") && licence_name("copying") && !licence_name("README.md"));
    }
}
