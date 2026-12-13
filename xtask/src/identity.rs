//! Scan release source and archive bytes using an explicit external literal-name list.
//!
//!     cargo xtask release-identity --forbidden-name-file F [--source DIR]

use crate::fail;
use crate::layout;
use crate::util::{self, error, read, read_text, sha256, Result};
use regex::Regex;
use serde_json::{json, Value};
use std::path::Path;
use sylvia_domain::package_archive::zipfile::ZipArchive;

// Guards the scan against an archive that unpacks without end. It is not a limit on a release's
// size, so it sits well above the portable ZIP's unpacked size.
const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024;
const ARCHIVE_SUFFIXES: [&str; 4] = [".zip", ".sylvia-gm-package", ".sylvia-gm-plan", ".sylvia-gm-campaign"];

/// The list's names, lower case, each once: it must live outside the release source.
pub(crate) fn load_names(path: &Path, root: &Path) -> Result<Vec<String>> {
    let resolved = std::fs::canonicalize(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
    let source = std::fs::canonicalize(root).map_err(|e| error(format!("{}: {e}", root.display())))?;
    if resolved.starts_with(&source) {
        fail!("The literal-name list must remain outside release source");
    }
    let mut names: Vec<String> = Vec::new();
    for line in read_text(path)?.lines() {
        let name = util::casefold(line.trim());
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    let pattern = Regex::new(r"^[a-z][a-z0-9_-]*$").unwrap();
    if names.is_empty() || names.iter().any(|name| !pattern.is_match(name)) {
        fail!("The external literal-name list is empty or invalid");
    }
    Ok(names)
}

fn suffix(name: &str) -> String {
    let leaf = name.rsplit('/').next().unwrap_or(name);
    match leaf.rfind('.') {
        Some(index) if index > 0 => leaf[index..].to_owned(),
        _ => String::new(),
    }
}

fn is_archive_name(name: &str) -> bool {
    ARCHIVE_SUFFIXES.contains(&suffix(name).as_str())
}

/// `zipfile.is_zipfile`: an end-of-central-directory record that opens.
fn is_zip(raw: &[u8]) -> bool {
    raw.len() >= 22 && ZipArchive::open(raw).is_ok()
}

struct Scan<'a> {
    names: &'a [String],
    needles: Vec<Vec<u8>>,
    violations: Vec<String>,
    archives: usize,
}

impl Scan<'_> {
    fn inspect(&mut self, label: &str, raw: &[u8], archive: bool, depth: usize) -> Result<()> {
        let folded = util::casefold(label);
        if self.names.iter().any(|name| folded.contains(name.as_str())) {
            self.violations.push(format!("path: {label}"));
        }
        let lowercase = raw.to_ascii_lowercase();
        if self.needles.iter().any(|needle| contains(&lowercase, needle)) {
            self.violations.push(format!("content: {label}"));
        }
        // A file named like an archive that is not one (a deliberately invalid test fixture) is
        // scanned as the raw bytes above.
        if archive && is_zip(raw) {
            if depth > 3 {
                fail!("Archive nesting exceeds the release identity scan bound");
            }
            let opened = ZipArchive::open(raw).map_err(|e| error(e.message().to_owned()))?;
            if opened.infos().iter().map(|info| info.file_size).sum::<u64>() > MAX_ARCHIVE_BYTES {
                fail!("Archive exceeds the release identity scan bound");
            }
            self.archives += 1;
            for (member, data) in layout::zip_members(raw, label)? {
                let child = format!("{label}!/{member}");
                self.inspect(&child, &data, is_archive_name(&member), depth + 1)?;
            }
        }
        Ok(())
    }
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|window| window == needle)
}

/// Scans the files at `paths` (relative to `root`), opening archives they hold.
pub(crate) fn scan_paths(root: &Path, paths: &[String], names: &[String]) -> Result<Value> {
    if names.is_empty() {
        fail!("Exact identity qualification requires explicit literal names");
    }
    let mut needles = Vec::new();
    for name in names {
        needles.push(name.as_bytes().to_vec());
        needles.push(name.encode_utf16().flat_map(|unit| unit.to_le_bytes()).collect());
    }
    let mut scan = Scan { names, needles, violations: Vec::new(), archives: 0 };
    let root = std::fs::canonicalize(root).map_err(|e| error(format!("{}: {e}", root.display())))?;
    for relative in paths {
        let path = util::regular_file(&root.join(relative), relative)
            .map_err(|_| error("Release identity source must contain only real contained files"))?;
        if !path.starts_with(&root) {
            fail!("Release identity path escapes source");
        }
        scan.inspect(relative, &read(&path)?, is_archive_name(relative), 0)?;
    }
    Ok(json!({
        "passed": scan.violations.is_empty(),
        "files_scanned": paths.len(),
        "archives_scanned": scan.archives,
        "violations": scan.violations,
        "literal_names_supplied_externally": true,
    }))
}

/// Every tracked and untracked (not ignored) file of the checkout.
pub(crate) fn check_source(root: &Path, name_file: &Path) -> Result<Value> {
    let names = load_names(name_file, root)?;
    let mut paths: Vec<String> = Vec::new();
    for listing in [
        util::git(root, &["ls-files", "-z"])?,
        util::git(root, &["ls-files", "--others", "--exclude-standard", "-z"])?,
    ] {
        paths.extend(listing.split('\0').filter(|s| !s.is_empty()).map(str::to_owned));
    }
    paths.sort();
    paths.dedup();
    if paths.is_empty() {
        fail!("Release identity qualification cannot scan an empty source");
    }
    let mut result = scan_paths(root, &paths, &names)?;
    result["external_list_sha256"] = json!(sha256(&read(name_file)?));
    Ok(result)
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let mut source = root.to_path_buf();
    let mut name_file = None;
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        match argument.as_str() {
            "--source" => source = iter.next().map(Into::into).unwrap_or(source),
            "--forbidden-name-file" => name_file = iter.next().map(std::path::PathBuf::from),
            _ => {
                eprintln!("usage: cargo xtask release-identity --forbidden-name-file F [--source DIR]");
                return 2;
            }
        }
    }
    let Some(name_file) = name_file else {
        eprintln!("usage: cargo xtask release-identity --forbidden-name-file F [--source DIR]");
        return 2;
    };
    match check_source(&source, &name_file) {
        Ok(result) => {
            println!("{}", String::from_utf8_lossy(&util::pretty_json(&result)).trim_end());
            i32::from(result["passed"] != json!(true))
        }
        Err(e) => {
            eprintln!("release identity: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TempDir;
    use std::collections::{BTreeMap, BTreeSet};

    #[test]
    fn names_are_found_in_paths_content_utf16_and_nested_archives() {
        let work = TempDir::new("xtask-identity-").unwrap();
        let inner: BTreeMap<String, Vec<u8>> =
            [("deep/note.txt".to_owned(), b"mentions SECRETNAME here".to_vec())].into_iter().collect();
        let inner_zip = layout::zip_bytes(&inner, &BTreeSet::new()).unwrap();
        let outer: BTreeMap<String, Vec<u8>> =
            [("pack.sylvia-gm-package".to_owned(), inner_zip)].into_iter().collect();
        std::fs::write(work.path().join("bundle.zip"), layout::zip_bytes(&outer, &BTreeSet::new()).unwrap())
            .unwrap();
        let wide: Vec<u8> = "xSecretNamex".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        std::fs::write(work.path().join("wide.bin"), wide).unwrap();
        std::fs::write(work.path().join("secretname.txt"), b"clean").unwrap();
        std::fs::write(work.path().join("clean.txt"), b"nothing here").unwrap();
        std::fs::write(work.path().join("broken.zip"), b"not a zip").unwrap();
        let names = vec!["secretname".to_owned()];
        let paths: Vec<String> = ["broken.zip", "bundle.zip", "clean.txt", "secretname.txt", "wide.bin"]
            .map(String::from)
            .to_vec();
        let result = scan_paths(work.path(), &paths, &names).unwrap();
        assert_eq!(
            result["violations"],
            json!([
                "content: bundle.zip!/pack.sylvia-gm-package!/deep/note.txt",
                "path: secretname.txt",
                "content: wide.bin"
            ])
        );
        assert_eq!(result["archives_scanned"], 2);
    }

    #[test]
    fn the_list_must_be_outside_the_source_and_valid() {
        let work = TempDir::new("xtask-identity-").unwrap();
        let list = work.path().join("names.txt");
        std::fs::write(&list, "Alpha\nalpha\n\nbeta-2\n").unwrap();
        assert_eq!(load_names(&list, &util::root()).unwrap(), ["alpha", "beta-2"]);
        std::fs::write(&list, "two words\n").unwrap();
        assert!(load_names(&list, &util::root()).is_err());
        assert!(load_names(&util::root().join("LICENSE"), &util::root()).is_err());
    }
}
