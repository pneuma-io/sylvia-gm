//! Application manifests (Windows, MSVC).
//!
//! - The executables (`sylvia-gm-owner`, whose `--desktop-update-helper` mode is the update
//!   helper, and `sylvia-gm`) embed `sylvia-gm-owner.manifest`: `longPathAware`, and the
//!   common-controls 6 dependency the helper's task dialog needs.
//! - Test binaries embed `tests/common-controls-6.manifest`, so the update status window's task
//!   dialog can be tested (`tests/progress_dialog.rs`).
//!
//! It also collects the sentences of Sylvia's own source and of the rulesets it ships for the
//! problem report (`build_sentences.rs`).

#[path = "build_sentences.rs"]
mod sentences;

/// The crates whose errors reach the owner's replies, and the desktop host.
const SPOKEN: [&str; 10] = [
    "crates/sylvia-agent/src",
    "crates/sylvia-app/src",
    "crates/sylvia-base/src",
    "crates/sylvia-commands/src",
    "crates/sylvia-domain/src",
    "crates/sylvia-engine/src",
    "crates/sylvia-owner/src",
    "crates/sylvia-provider/src",
    "crates/sylvia-store/src",
    "src-tauri/src",
];

fn collect_sentences() {
    let crate_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
    let root = crate_dir.join("../..");
    let mut found = sentences::Collected::default();
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=build_sentences.rs");
    for folder in SPOKEN {
        let folder = root.join(folder);
        println!("cargo:rerun-if-changed={}", folder.display());
        let mut files = Vec::new();
        rust_files(&folder, &mut files);
        files.sort();
        for path in files {
            let name = path.strip_prefix(&root).expect("under the root").to_string_lossy().replace('\\', "/");
            // A module of tests in a file of its own.
            if name
                .split(['/', '.'])
                .any(|part| part == "tests" || part.starts_with("tests_") || part.ends_with("_tests"))
            {
                continue;
            }
            found.read(&name, &std::fs::read_to_string(&path).expect("a readable source file"));
        }
    }
    for rules in sentences::rules_files(&root) {
        let path = root.join(&rules.name);
        println!("cargo:rerun-if-changed={}", path.display());
        found.read_rules(&rules, &std::fs::read_to_string(&path).expect("a readable rules file"));
    }
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("set by cargo"));
    std::fs::write(out.join("sentences.rs"), found.to_rust()).expect("the build folder is writable");
}

fn rust_files(folder: &std::path::Path, files: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("a source folder") {
        let path = entry.expect("a source file").path();
        if path.is_dir() {
            rust_files(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}

fn main() {
    collect_sentences();
    println!("cargo:rerun-if-changed=tests/common-controls-6.manifest");
    println!("cargo:rerun-if-changed=sylvia-gm-owner.manifest");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let crate_dir = std::path::PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo"));
        let tests = crate_dir.join("tests").join("common-controls-6.manifest");
        println!("cargo:rustc-link-arg-tests=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-tests=/MANIFESTINPUT:{}", tests.display());
        let executables = crate_dir.join("sylvia-gm-owner.manifest");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{}", executables.display());
        // Dictation: the shipped `ctranslate2.dll` is loaded at its first use, not at start, so
        // the worker checks the file beside the owner before anything calls it, and an owner
        // without it still starts (`dictation::engine`).
        if std::env::var_os("CARGO_FEATURE_DICTATION").is_some() {
            println!("cargo:rustc-link-arg=/DELAYLOAD:ctranslate2.dll");
            println!("cargo:rustc-link-lib=delayimp");
            // LNK4199: binaries that never call the engine (most test binaries) have nothing to
            // delay-load.
            println!("cargo:rustc-link-arg=/IGNORE:4199");
        }
    }
}
