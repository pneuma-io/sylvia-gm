//! `cargo xtask lab`: the Combat Lab's page, as a folder a web server can serve.
//!
//! The page is the desktop app's play page (`src-tauri/frontend/app.html` and what it loads) with
//! the Lab's own script, style and body parts from `lab/page` put in; the engine is `sylvia-lab`
//! compiled for the browser; the fight is made from its folder and its Ruleset package, and from
//! nothing else.
//!
//! SQLite and zlib are C, so this build needs a C compiler for the browser's target. It is pinned
//! below, fetched once into the target folder, and nothing else in the repository uses it.

use crate::fail;
use crate::natives::{fetch, Download};
use crate::notices::lab_notices;
use crate::util::{copy_file, error, files_under, git, read, read_text, run, sha256, write, Context, Result};
use flate2::{write::GzEncoder, Compression};
use serde_json::json;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_lab::fight::Fight;
use sylvia_lab::make::{make, RULES, SAVED};

const TARGET: &str = "wasm32-wasip1";
/// The engine's memory at the start. Growing it while the rules load takes seconds in some browsers.
const MEMORY: &str = "-Clink-arg=--initial-memory=536870912";
/// SQLite keeps its temporary data in memory. Its own temporary files need a folder it may write to,
/// and the in-memory one grants no rights: a large change late in a fight failed with "disk I/O error".
const TEMPORARY: &str = "-DSQLITE_TEMP_STORE=3";

/// The C compiler and library for the browser's target.
#[cfg(windows)]
const TOOLCHAIN: Download = Download {
    url: "https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-x86_64-windows.tar.gz",
    name: "wasi-sdk-35.0-x86_64-windows.tar.gz",
    sha256: "1b7b1a913800d15a033e70ec0d2ea5809023e683e08d0d57fd88c752545935ab",
};
#[cfg(not(windows))]
const TOOLCHAIN: Download = Download {
    url: "https://github.com/WebAssembly/wasi-sdk/releases/download/wasi-sdk-35/wasi-sdk-35.0-x86_64-linux.tar.gz",
    name: "wasi-sdk-35.0-x86_64-linux.tar.gz",
    sha256: "92848e3c1e3ba924d88489232ab916af7e7ff143ae9dd5f0e437ee0ba4e88d72",
};
/// The system interface the engine calls, over files kept in memory (MIT or Apache-2.0).
const INTERFACE: Download = Download {
    url: "https://registry.npmjs.org/@bjorn3/browser_wasi_shim/-/browser_wasi_shim-0.4.2.tgz",
    name: "browser_wasi_shim-0.4.2.tgz",
    sha256: "9c0281520d0e99f027ec7c1c79b4036c0f8168ed9bf98aba19db4737a1333782",
};

/// Where the page sends a visitor who wants the app.
const DOWNLOAD_PAGE: &str = "https://pneuma-io.dev/";
/// The source of one commit, at this address and the commit's hash.
const SOURCE: &str = "https://github.com/pneuma-io/sylvia-gm/tree/";
/// What a control that needs a Game Master says here.
const NOTE: &str = "The desktop app's Game Master decides this. This fight has none.";

struct Options {
    output: PathBuf,
    fight: PathBuf,
    package: Option<PathBuf>,
    downloads: PathBuf,
}

fn options(root: &Path, arguments: &[String]) -> Option<Options> {
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    let (mut output, mut package) = (None, None);
    let (mut fight, mut downloads) = (root.join("lab/fights/wolves"), target.join("lab-tools"));
    let mut rest = arguments.iter();
    while let Some(name) = rest.next() {
        let value = PathBuf::from(rest.next()?);
        match name.as_str() {
            "--output" => output = Some(value),
            "--fight" => fight = value,
            "--package" => package = Some(value),
            "--downloads" => downloads = value,
            _ => return None,
        }
    }
    Some(Options { output: output?, fight, package, downloads })
}

pub(crate) fn main(root: &Path, arguments: &[String]) -> i32 {
    let Some(options) = options(root, arguments) else {
        eprintln!("usage: cargo xtask lab --output DIR [--fight DIR] [--package ARCHIVE] [--downloads DIR]");
        return 2;
    };
    match build(root, &options) {
        Ok(()) => {
            println!("lab: {}", options.output.display());
            0
        }
        Err(problem) => {
            eprintln!("lab: {problem}");
            1
        }
    }
}

fn build(root: &Path, options: &Options) -> Result<()> {
    let output = &options.output;
    if output.is_dir() && std::fs::read_dir(output).context(output.display())?.next().is_some() {
        fail!("{} isn't empty", output.display());
    }
    std::fs::create_dir_all(output).context(output.display())?;
    let fight_file = read(&options.fight.join("fight.json"))?;
    let fight = Fight::read(&fight_file).map_err(error)?;
    let archive = match &options.package {
        Some(path) => read(path)?,
        None => BundledPackages::new(BundledSources::from_repository_root(root))
            .bundled_ruleset_update_archive(&fight.package)
            .map_err(|problem| error(problem.message()))?
            .ok_or_else(|| {
                error(format!("{} isn't bundled: give its archive with --package", fight.package))
            })?,
    };
    make(&fight, &options.fight, &archive, output).map_err(error)?;
    write(&output.join("fight.json"), &fight_file)?;
    let engine = engine(root, &options.downloads)?;
    copy_file(&engine, &output.join("engine.wasm"))?;
    interface(&options.downloads, output)?;
    page(root, &options.fight, &fight, output)?;
    licences(root, &options.fight, &fight, output)?;
    manifest(output, &fight)
}

/// `licences.txt`: the page's own terms and the commit it was built from, the fight's credits, and
/// every third-party notice; and beside it the texts it names.
fn licences(root: &Path, folder: &Path, fight: &Fight, output: &Path) -> Result<()> {
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let mut text = format!(
        "Sylvia Combat Lab\n\n{}\nThe licence is in LICENSE.txt, with the additional permission in \
         SYLVIA-ADDITIONAL-PERMISSIONS.txt.\nThis page's source: {SOURCE}{}\n\n",
        read_text(&root.join("COPYRIGHT"))?.replace("\r\n", "\n"),
        commit.trim(),
    );
    for credit in &fight.credits {
        text.push_str(&read_text(&folder.join(credit))?.replace("\r\n", "\n"));
        text.push('\n');
    }
    text.push_str(
        "Third-party software in this page. The Rust standard library's notices are the RUST-STDLIB files \
         beside this one.\n\n",
    );
    text.push_str(&lab_notices(root)?);
    write(&output.join("licences.txt"), text)?;
    copy_file(&root.join("LICENSE"), &output.join("LICENSE.txt"))?;
    copy_file(
        &root.join("SYLVIA-ADDITIONAL-PERMISSIONS.md"),
        &output.join("SYLVIA-ADDITIONAL-PERMISSIONS.txt"),
    )?;
    for name in ["COPYRIGHT-library.html", "COPYRIGHT", "LICENSE-APACHE", "LICENSE-MIT"] {
        let name = format!("RUST-STDLIB-{name}");
        let shown = if name.ends_with(".html") { name.clone() } else { format!("{name}.txt") };
        copy_file(&root.join("licenses").join(&name), &output.join(shown))?;
    }
    Ok(())
}

/// Unpack a pinned `.tar.gz` beside its download, once: the folder is named when it is whole.
fn unpacked(download: &Download, downloads: &Path) -> Result<PathBuf> {
    let folder = downloads.join(&download.sha256[..16]);
    if folder.is_dir() {
        return Ok(folder);
    }
    fetch(download, downloads)?;
    let partial = downloads.join(format!("{}.part", &download.sha256[..16]));
    let _ = std::fs::remove_dir_all(&partial);
    std::fs::create_dir_all(&partial).context(partial.display())?;
    // Windows has its own `tar`; another one first on the path can't read a drive's letter.
    let tar = std::env::var_os("SystemRoot")
        .map(|system| PathBuf::from(system).join("System32").join("tar.exe"))
        .filter(|path| path.is_file())
        .unwrap_or_else(|| "tar".into());
    run(Command::new(tar).current_dir(&partial).arg("-xzf").arg(Path::new("..").join(download.name)))?;
    std::fs::rename(&partial, &folder).context(folder.display())?;
    std::fs::remove_file(downloads.join(download.name)).context(download.name)?;
    Ok(folder)
}

/// `sylvia-lab` compiled for the browser.
fn engine(root: &Path, downloads: &Path) -> Result<PathBuf> {
    let folder = unpacked(&TOOLCHAIN, downloads)?.join(TOOLCHAIN.name.trim_end_matches(".tar.gz"));
    let sysroot = ["share/wasi-sysroot", "wasi-sysroot"]
        .iter()
        .map(|place| folder.join(place))
        .find(|path| path.is_dir())
        .ok_or_else(|| error("the C toolchain has no system folder"))?;
    let program = |name: &str| folder.join("bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let target = std::env::var_os("CARGO_TARGET_DIR").map_or_else(|| root.join("target"), PathBuf::from);
    run(Command::new("cargo")
        .current_dir(root)
        .args(["rustc", "--locked", "--release", "--target", TARGET, "-p", "sylvia-lab"])
        .args(["--crate-type", "cdylib", "--", MEMORY])
        .env("CARGO_TARGET_DIR", &target)
        .env("CC_wasm32_wasip1", program("clang"))
        .env("AR_wasm32_wasip1", program("llvm-ar"))
        .env("CC_SHELL_ESCAPED_FLAGS", "1")
        .env("LIBSQLITE3_FLAGS", TEMPORARY)
        .env("CFLAGS_wasm32_wasip1", format!("--sysroot=\"{}\"", sysroot.display())))?;
    Ok(target.join(TARGET).join("release").join("sylvia_lab.wasm"))
}

/// The system interface's scripts and licences.
fn interface(downloads: &Path, output: &Path) -> Result<()> {
    let package = unpacked(&INTERFACE, downloads)?.join("package");
    for name in files_under(&package.join("dist"))?.iter().filter(|name| name.ends_with(".js")) {
        copy_file(&package.join("dist").join(name), &output.join("wasi").join(name))?;
    }
    for name in ["LICENSE-MIT", "LICENSE-APACHE"] {
        copy_file(&package.join(name), &output.join("wasi").join(name))?;
    }
    Ok(())
}

/// The app's page with the Lab's parts put in, and every file it loads.
fn page(root: &Path, folder: &Path, fight: &Fight, output: &Path) -> Result<()> {
    let app = root.join("src-tauri/frontend");
    let lab = root.join("lab/page");
    let html = read_text(&app.join("app.html"))?.replace("\r\n", "\n");
    for name in loaded_files(&html) {
        if !name.starts_with("assets/") {
            copy_file(&app.join(&name), &output.join(&name))?;
        }
    }
    for name in files_under(&app.join("assets"))? {
        copy_file(&app.join("assets").join(&name), &output.join("assets").join(&name))?;
    }
    for name in ["can-run.js", "lab.js", "lab.css", "worker.js"] {
        copy_file(&lab.join(name), &output.join(name))?;
    }
    copy_file(&folder.join(&fight.picture.file), &output.join("fight.jpg"))?;
    let shows = fight.picture.shows.replace('&', "&amp;").replace('"', "&quot;");
    let body = read_text(&lab.join("body.html"))?
        .replace("\r\n", "\n")
        .replace("{download}", DOWNLOAD_PAGE)
        .replace("{picture}", &shows);
    write(&output.join("index.html"), with_the_lab(&html, &body)?)
}

/// The scripts, styles and images `html` names.
fn loaded_files(html: &str) -> Vec<String> {
    let mut files: Vec<String> = ["src=\"", "href=\""]
        .iter()
        .flat_map(|attribute| html.split(attribute).skip(1))
        .filter_map(|rest| rest.split('"').next())
        .filter(|name| [".js", ".css", ".png"].iter().any(|kind| name.ends_with(kind)) && !name.contains(':'))
        .map(str::to_owned)
        .collect();
    files.sort();
    files.dedup();
    files
}

fn with_the_lab(html: &str, body: &str) -> Result<String> {
    let mut page = html.to_owned();
    for (place, put) in [
        ("  </head>\n", "    <link rel=\"stylesheet\" href=\"lab.css\" />\n  </head>\n".to_owned()),
        (
            "  <body data-theme=\"slate\">\n",
            format!("  <body data-theme=\"slate\" class=\"lab lab-starting\">\n{body}"),
        ),
        (
            "    <script src=\"host-commands.js\"></script>\n",
            "    <script src=\"lab.js\"></script>\n    <script src=\"host-commands.js\"></script>\n"
                .to_owned(),
        ),
    ] {
        if page.matches(place).count() != 1 {
            fail!("app.html doesn't have {} exactly once, where the Lab's part goes", place.trim());
        }
        page = page.replacen(place, &put, 1);
    }
    let (Some(from), Some(to)) = (page.find("<title>"), page.find("</title>")) else {
        fail!("app.html has no title");
    };
    page.replace_range(from..to, "<title>Sylvia Combat Lab");
    Ok(page)
}

/// `lab.json`: what the page's script reads first. A file the worker downloads is named by its
/// content, so a browser never plays one build's fight on another's engine. The ones a web server
/// sends as they are travel compressed, and the worker opens them.
fn manifest(output: &Path, fight: &Fight) -> Result<()> {
    let mut files = Vec::new();
    for (name, file, kind) in [
        ("engine", "engine.wasm", "wasm"),
        ("saved", SAVED, "bin"),
        ("rules", RULES, "bin"),
        ("fight", "fight.json", "json"),
    ] {
        let mut bytes = read(&output.join(file))?;
        std::fs::remove_file(output.join(file)).context(file)?;
        let packed = kind == "bin";
        if packed {
            let mut packer = GzEncoder::new(Vec::new(), Compression::best());
            packer.write_all(&bytes).context(file)?;
            bytes = packer.finish().context(file)?;
        }
        let url = format!("{name}-{}.{kind}", &sha256(&bytes)[..16]);
        write(&output.join(&url), &bytes)?;
        files.push(json!({"name": name, "url": url, "bytes": bytes.len(), "packed": packed}));
    }
    let mut endings = json!({});
    for ending in &fight.endings {
        endings[&ending.name] = json!({"title": ending.title, "text": ending.text});
    }
    let manifest = json!({
        "version": sylvia_lab::VERSION,
        "title": fight.title,
        "note": NOTE,
        "endings": endings,
        "files": files,
    });
    write(&output.join("lab.json"), format!("{manifest:#}\n"))
}

#[cfg(test)]
mod tests {
    use super::{loaded_files, with_the_lab};

    const PAGE: &str = "<html>\n  <head>\n    <title>App</title>\n    <link rel=\"stylesheet\" href=\"app.css\" />\n  </head>\n  <body data-theme=\"slate\">\n    <img src=\"assets/a.png\" />\n    <a href=\"https://example.org/x.js\">x</a>\n    <script src=\"host-commands.js\"></script>\n  </body>\n</html>\n";

    #[test]
    fn the_labs_parts_go_into_the_apps_page() {
        let page = with_the_lab(PAGE, "    <header></header>\n").unwrap();
        assert!(page.contains("<title>Sylvia Combat Lab</title>"));
        assert!(page.contains("class=\"lab lab-starting\">\n    <header></header>"));
        assert!(page.find("lab.js").unwrap() < page.find("host-commands.js").unwrap());
        assert!(page.find("app.css").unwrap() < page.find("lab.css").unwrap());
        assert!(
            with_the_lab(&PAGE.replace("host-commands", "other"), "").is_err(),
            "a moved place is refused"
        );
    }

    #[test]
    fn the_pages_own_files_are_found() {
        assert_eq!(loaded_files(PAGE), ["app.css", "assets/a.png", "host-commands.js"]);
    }
}
