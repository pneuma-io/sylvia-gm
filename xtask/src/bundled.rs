//! Write the notices for the system libraries a Linux AppImage carries.
//!
//! An AppImage is built from the build machine's own packages: the web view, GTK and everything
//! they need are copied into it. This lists every shared library in the bundle with the Debian
//! package it came from, that package's version and source package, and the package's copyright
//! file, so the notices describe exactly what one build carries.
//!
//! The build machine must be Debian or Ubuntu: the packages are found with dpkg-query.
//!
//!     cargo xtask linux-bundled-notices --appdir DIR --output FILE --build-system TEXT [--own-folder NAME]

use crate::fail;
use crate::util::{self, error, Result};
use regex::Regex;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub(crate) const NOTICES_NAME: &str = "LINUX-BUNDLED-LIBRARIES.txt";
const RULE: &str = "========================================================================";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BundledPackage {
    pub name: String,
    pub version: String,
    pub source: String,
    pub source_version: String,
    pub files: Vec<String>,
    pub copyright: String,
}

/// What the collection asks of the system, so tests can answer for it.
pub(crate) trait System {
    /// Standard output of a query, or an empty string when it finds nothing.
    fn run(&self, command: &[&str]) -> String;
    fn realpath(&self, path: &str) -> String;
    fn read(&self, path: &Path) -> Option<String>;
}

pub(crate) struct RealSystem;

impl System for RealSystem {
    fn run(&self, command: &[&str]) -> String {
        match Command::new(command[0]).args(&command[1..]).stdin(Stdio::null()).stderr(Stdio::null()).output()
        {
            Ok(output) if output.status.success() => String::from_utf8_lossy(&output.stdout).into_owned(),
            _ => String::new(),
        }
    }

    fn realpath(&self, path: &str) -> String {
        std::fs::canonicalize(path)
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_else(|_| path.to_owned())
    }

    fn read(&self, path: &Path) -> Option<String> {
        std::fs::read(path).ok().map(|raw| String::from_utf8_lossy(&raw).into_owned())
    }
}

fn shared_object(name: &str) -> bool {
    Regex::new(r"\.so(\.[0-9]+)*$").unwrap().is_match(name)
}

/// (package, path) pairs from dpkg-query -S output; one line may name several packages.
fn owners(output: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in output.lines() {
        let Some((names, path)) = line.split_once(": ") else { continue };
        if !path.starts_with('/') {
            continue;
        }
        for name in names.split(',') {
            let package = name.trim().split(':').next().unwrap_or_default().to_owned();
            pairs.push((package, path.trim().to_owned()));
        }
    }
    pairs
}

/// Every regular file under the bundle's library and shared-data folders, except the
/// application's own resources.
pub(crate) fn bundled_files(appdir: &Path, own_folder: &str) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let own = appdir.join("usr/lib").join(own_folder);
    for root in [appdir.join("usr/lib"), appdir.join("usr/share/glib-2.0")] {
        if !root.is_dir() {
            continue;
        }
        for relative in util::files_under(&root)? {
            let path = root.join(&relative);
            if path.starts_with(&own) {
                continue;
            }
            files.push(path);
        }
    }
    if files.is_empty() {
        fail!("The bundle folder holds no library files");
    }
    Ok(files)
}

fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The package that ships the real file behind a library name. A bundle often holds a library
/// under its unversioned name, which a development package owns as a link; following the link
/// finds the package that ships the library itself.
pub(crate) fn owning_package(name: &str, system: &dyn System) -> Option<String> {
    let mut candidates = BTreeSet::new();
    for (_package, path) in owners(&system.run(&["dpkg-query", "-S", &format!("*/{name}")])) {
        if leaf(&path) != name {
            continue;
        }
        let real = system.realpath(&path);
        let mut found: Vec<String> = owners(&system.run(&["dpkg-query", "-S", &real]))
            .into_iter()
            .filter(|(_, owned)| *owned == real)
            .map(|(package, _)| package)
            .collect();
        if found.is_empty() {
            // The package database may record the file under a folder that is itself a link
            // (/lib for /usr/lib), so the real path is not a name it knows. Find the file by
            // name and keep the entries that are the same file.
            found = owners(&system.run(&["dpkg-query", "-S", &format!("*/{}", leaf(&real))]))
                .into_iter()
                .filter(|(_, owned)| system.realpath(owned) == real)
                .map(|(package, _)| package)
                .collect();
        }
        candidates.extend(found);
    }
    candidates.into_iter().next()
}

/// The packages behind the bundle's files. A shared library that no package ships, or a package
/// without a copyright file, stops the build: the notices would be incomplete.
pub(crate) fn collect(
    appdir: &Path,
    own_folder: &str,
    system: &dyn System,
    documents: &Path,
) -> Result<Vec<BundledPackage>> {
    let mut by_package: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut unaccounted = Vec::new();
    for path in bundled_files(appdir, own_folder)? {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        match owning_package(&name, system) {
            Some(package) => {
                by_package.entry(package).or_default().insert(name);
            }
            None if shared_object(&name) => {
                unaccounted.push(util::posix(path.strip_prefix(appdir).unwrap_or(&path)));
            }
            None => {}
        }
    }
    if !unaccounted.is_empty() {
        fail!("No installed package ships these bundled libraries: {}", unaccounted.join(", "));
    }
    let mut packages = Vec::new();
    for (name, files) in by_package {
        let reply = system.run(&[
            "dpkg-query",
            "-W",
            "-f",
            "${Version}\t${source:Package}\t${source:Version}",
            &name,
        ]);
        let fields: Vec<&str> = reply.split('\t').collect();
        if fields.len() != 3 || fields.iter().any(|field| field.trim().is_empty()) {
            fail!("The package {name} does not report its version");
        }
        let Some(text) =
            system.read(&documents.join(&name).join("copyright")).filter(|t| !t.trim().is_empty())
        else {
            fail!("The package {name} has no copyright file");
        };
        packages.push(BundledPackage {
            name,
            version: fields[0].trim().to_owned(),
            source: fields[1].trim().to_owned(),
            source_version: fields[2].trim().to_owned(),
            files: files.into_iter().collect(),
            copyright: text.trim_end().to_owned() + "\n",
        });
    }
    if packages.is_empty() {
        fail!("No bundled library could be traced to a package");
    }
    Ok(packages)
}

/// The notices file: what it covers, where the source is, then each package in full.
pub(crate) fn render(packages: &[BundledPackage], build_system: &str) -> String {
    let mut lines: Vec<String> = [
        "Sylvia GM for Linux: notices for the bundled system libraries",
        "",
        "The Sylvia GM AppImage carries the system libraries it needs to run: the web view",
        "(WebKitGTK), GTK and the libraries they depend on. They were copied from the packages",
    ]
    .iter()
    .map(|s| (*s).to_owned())
    .collect();
    lines.push(format!("of the system the AppImage was built on, {build_system}. The bundling tool changes"));
    lines.extend(
        [
            "them only so that they load from inside the AppImage: it removes debugging symbols and",
            "sets where each library looks for the others.",
            "",
            "This file lists every one of those packages with its version, the bundled files that",
            "came from it and its copyright file as the distribution ships it. Sylvia GM's own",
            "licence and the notices for its Rust components are in LICENSE and",
            "dependency-notices.txt beside this file. The parts of dependency-notices.txt about the",
            "Windows speech runtime and the Microsoft WebView2 loader describe the Windows build",
            "and do not apply to the Linux build.",
            "",
            "Source code. Each package below names its Ubuntu source package and version. The",
            "source is available from the Ubuntu archive, for example with",
            "\"apt-get source <source package>=<version>\" on that Ubuntu release, or from",
            "https://launchpad.net/ubuntu/+source/<source package>/<version>.",
            "",
            "Replacing a library. The libraries are separate shared objects inside the AppImage,",
            "under usr/lib. Run the AppImage with --appimage-extract to unpack it, replace a",
            "library with a compatible build of your own, and start the unpacked AppRun.",
            "",
        ]
        .iter()
        .map(|s| (*s).to_owned()),
    );
    lines.push(format!("Packages: {}", packages.len()));
    lines.push(String::new());
    let width = packages.iter().map(|p| p.name.chars().count()).max().unwrap_or(0);
    for package in packages {
        lines.push(format!(
            "  {:<width$}  {}  (source: {} {})",
            package.name, package.version, package.source, package.source_version
        ));
    }
    for package in packages {
        lines.extend([
            String::new(),
            RULE.to_owned(),
            format!("{} {}", package.name, package.version),
            format!("Source package: {} {}", package.source, package.source_version),
            format!("Bundled files: {}", package.files.join(", ")),
            RULE.to_owned(),
            String::new(),
            package.copyright.trim_end().to_owned(),
        ]);
    }
    lines.join("\n") + "\n"
}

pub(crate) fn write_notices(
    appdir: &Path,
    output: &Path,
    own_folder: &str,
    build_system: &str,
) -> Result<Vec<BundledPackage>> {
    let packages = collect(appdir, own_folder, &RealSystem, Path::new("/usr/share/doc"))?;
    util::write(output, render(&packages, build_system))?;
    Ok(packages)
}

pub(crate) fn main(arguments: &[String]) -> i32 {
    let (mut appdir, mut output, mut own, mut system) = (None, None, "Sylvia GM".to_owned(), None);
    let mut iter = arguments.iter();
    while let Some(argument) = iter.next() {
        let value = iter.next().cloned();
        match argument.as_str() {
            "--appdir" => appdir = value.map(PathBuf::from),
            "--output" => output = value.map(PathBuf::from),
            "--own-folder" => own = value.unwrap_or(own),
            "--build-system" => system = value,
            _ => appdir = None,
        }
    }
    let (Some(appdir), Some(output), Some(system)) = (appdir, output, system) else {
        eprintln!("usage: cargo xtask linux-bundled-notices --appdir DIR --output FILE --build-system TEXT [--own-folder NAME]");
        return 2;
    };
    match write_notices(&appdir, &output, &own, &system) {
        Ok(packages) => {
            println!("{} packages written to {}", packages.len(), output.display());
            0
        }
        Err(e) => {
            eprintln!("{}", error(e.0));
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::TempDir;
    use std::collections::HashMap;

    struct Fake {
        answers: HashMap<String, String>,
        links: HashMap<String, String>,
        documents: HashMap<String, String>,
    }

    impl System for Fake {
        fn run(&self, command: &[&str]) -> String {
            self.answers.get(&command.join(" ")).cloned().unwrap_or_default()
        }
        fn realpath(&self, path: &str) -> String {
            self.links.get(path).cloned().unwrap_or_else(|| path.to_owned())
        }
        fn read(&self, path: &Path) -> Option<String> {
            self.documents.get(&util::posix(path)).cloned()
        }
    }

    fn make_appdir(work: &Path, names: &[&str]) -> PathBuf {
        let appdir = work.join("AppDir");
        for name in names {
            let path = appdir.join("usr/lib").join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        appdir
    }

    fn fake() -> Fake {
        let answers: HashMap<String, String> = [
            ("dpkg-query -S */libfoo.so", "libfoo-dev:amd64: /usr/lib/x86_64-linux-gnu/libfoo.so"),
            (
                "dpkg-query -S /usr/lib/x86_64-linux-gnu/libfoo.so.1.2",
                "libfoo1:amd64: /usr/lib/x86_64-linux-gnu/libfoo.so.1.2",
            ),
            ("dpkg-query -S */libbar.so.3", "libbar3: /lib/x86_64-linux-gnu/libbar.so.3"),
            ("dpkg-query -S /usr/lib/x86_64-linux-gnu/libbar.so.3", ""),
            (
                "dpkg-query -W -f ${Version}\t${source:Package}\t${source:Version} libfoo1",
                "1.2-1\tfoo\t1.2-1",
            ),
            ("dpkg-query -W -f ${Version}\t${source:Package}\t${source:Version} libbar3", "3.0\tbar\t3.0"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let links: HashMap<String, String> = [
            ("/usr/lib/x86_64-linux-gnu/libfoo.so", "/usr/lib/x86_64-linux-gnu/libfoo.so.1.2"),
            ("/lib/x86_64-linux-gnu/libbar.so.3", "/usr/lib/x86_64-linux-gnu/libbar.so.3"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        let documents: HashMap<String, String> = [
            ("usr/share/doc/libfoo1/copyright", "Foo licence\n\n"),
            ("usr/share/doc/libbar3/copyright", "Bar licence"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        Fake { answers, links, documents }
    }

    #[test]
    fn libraries_are_traced_through_links_to_their_packages() {
        let work = TempDir::new("xtask-bundled-").unwrap();
        let appdir = make_appdir(
            work.path(),
            &["x86_64-linux-gnu/libfoo.so", "libbar.so.3", "Sylvia GM/resources/a.so"],
        );
        let packages = collect(&appdir, "Sylvia GM", &fake(), Path::new("/usr/share/doc")).unwrap();
        assert_eq!(packages.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["libbar3", "libfoo1"]);
        assert_eq!(packages[1].files, ["libfoo.so"]);
        assert_eq!(packages[1].copyright, "Foo licence\n");
        let text = render(&packages, "Ubuntu 22.04.5 LTS");
        assert!(text.contains("of the system the AppImage was built on, Ubuntu 22.04.5 LTS."));
        assert!(text.contains("  libbar3  3.0  (source: bar 3.0)\n  libfoo1  1.2-1  (source: foo 1.2-1)\n"));
        assert!(text.ends_with("Foo licence\n"));
    }

    #[test]
    fn an_unowned_library_or_missing_copyright_stops_the_build() {
        let work = TempDir::new("xtask-bundled-").unwrap();
        let appdir = make_appdir(work.path(), &["libunknown.so.9"]);
        assert!(collect(&appdir, "Sylvia GM", &fake(), Path::new("/usr/share/doc")).is_err());
        let work = TempDir::new("xtask-bundled-").unwrap();
        let appdir = make_appdir(work.path(), &["libbar.so.3"]);
        let mut system = fake();
        system.documents.clear();
        assert!(collect(&appdir, "Sylvia GM", &system, Path::new("/usr/share/doc")).is_err());
    }
}
