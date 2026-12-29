//! Sylvia GM's maintainer tooling, run as `cargo xtask <command>` from anywhere in the checkout
//! (`.cargo/config.toml` defines the alias). Nothing here ships. See `xtask/README.md` for the
//! whole release flow.

#![warn(unreachable_pub)]

mod affected;
mod audit;
mod browser_check;
mod build;
mod bundled;
mod bzip2;
mod check;
mod cycles;
mod deps;
mod identity;
mod installed;
mod lab;
mod layout;
mod natives;
mod notices;
mod owner_features;
mod public;
mod ratchet;
mod ruleset;
mod ruleset_names;
mod skills;
mod srd_lite;
mod stage;
mod state_draft;
mod update_key;
mod util;
mod whole_reads;

const HELP: &str = "Sylvia GM maintainer tooling (see xtask/README.md for the release flow)

usage: cargo xtask <command> [arguments]

Building
  stage-owner                 build the release owner and stage src-tauri/owner-resources
                              (Tauri's beforeBuildCommand)
  dictation-natives DIR       stage the Windows speech libraries and ct2rs import libraries
                              [--downloads DIR]
  lab --output DIR [--fight DIR] [--package ARCHIVE] [--downloads DIR]
                              build the Combat Lab's page (docs/architecture/combat-lab.md); it
                              fetches its pinned C toolchain once

Releases
  build-release windows|linux --output DIR --forbidden-name-file F [--dictation-model M]
                              build the installer and portable ZIP, or the AppImage, write the
                              release folder and run its checks
  check-release source|windows|linux|public [DIR] [--forbidden-name-file F] [--dictation-model M]
                              check the release inputs in the source, or a release folder
  public-release stage|sign|sums|verify --output DIR [--windows DIR --linux DIR
                              --dictation-supplement ZIP] [--key FILE [--passphrase-file FILE]
                              [--minimum-app-version X.Y.Z]]
                              stage, sign, finish and verify one GitHub release's files
  update-key generate --out FILE | show --key FILE, each [--passphrase-file FILE]
                              make the in-app update signing key, or open one; the passphrase
                              comes from the file (the T3 secret prompt) or the terminal
  notices write|check         write or check dependency-notices.txt and the covered source
  release-identity --forbidden-name-file F [--source DIR]
                              scan the source for private names
  linux-bundled-notices --appdir DIR --output FILE --build-system TEXT [--own-folder NAME]
                              notices for the system libraries an AppImage carries

Packages
  srd-lite record [--check]   regenerate SRD Lite's package records, and the owner's pin of the
                              bundled SRD archive, from their sources
  srd-lite tools NAME...|--all
                              rebuild public tool schemas from their runtime parameters
  srd-lite version X.Y.Z      set SRD Lite's version, then regenerate its records
  srd-lite rebind [--check]   rebind the bundled Lite Plans to the current SRD Lite and re-pin
                              what quotes them (ready campaigns, Builder references)
  srd-lite check              records, tool schemas, Plans and references are all current
  ruleset check [PACKAGE...] [--counts]
                              the ruleset check's findings for package archives or Builder
                              ruleset sources; with none named, for every bundled ruleset

Checks
  cycles [--list]             fail on an import cycle of more than three files that
                              xtask/cycles-allowlist.txt doesn't name; --list shows every cycle
  ratchet [--update | --show MEASURE AREA]
                              fail when a count rises above xtask/ratchet.txt and the changes in
                              xtask/ratchet-changes/, a harness limit is missing from
                              docs/architecture/harness-limits.md, or a difference isn't a file of
                              its own in docs/rust-port/differences/
  whole-reads                 fail when a place that loads a whole campaign or chat isn't in
                              xtask/whole-reads.txt, or a line there matches no place
  owner-features              fail when the shipped owner enables test-only features or crates
  deps                        fail when the dependencies between workspace crates differ from
                              xtask/crate-deps.txt
  browser-check               fail when a crate the browser page runs doesn't compile for the page
                              (no C compiler needed)
  affected [BASE]             the check.sh parts a change since BASE (default origin/main) needs:
                              docs/rust-port/check.sh --part $(cargo xtask affected)

Reports
  audit                       the RustSec advisories for both lockfiles (cargo-audit 0.22.2);
                              findings never fail it, and check.sh doesn't run it

Qualification
  linux-installed-check --appimage FILE --output DIR [--work-dir DIR] [--display N] [--port N]
                              [--keep-work]
                              drive a built AppImage on a hidden display through the installed
                              checklist (docs/operations/linux-release-checklist.md)
  standin --key KEY [--port N] [--log FILE]
                              a local stand-in model service (no real model, no cost)
";

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    if let Some(code) = browser_check::stand_in(&arguments) {
        std::process::exit(code);
    }
    let root = stage::resolved(&util::root());
    let (command, rest) = match arguments.split_first() {
        Some((command, rest)) => (command.as_str(), rest),
        None => ("help", &[][..]),
    };
    let code = match command {
        "stage-owner" => stage::main(&root, rest),
        "dictation-natives" => natives::main(&root, rest),
        "build-release" => build::main(&root, rest),
        "check-release" => check::main(&root, rest),
        "audit" => audit::main(&root, rest),
        "cycles" => cycles::main(&root, rest),
        "ratchet" => ratchet::main(&root, rest),
        "whole-reads" => whole_reads::main(&root, rest),
        "owner-features" => owner_features::main(&root, rest),
        "deps" => deps::main(&root, rest),
        "browser-check" => browser_check::main(&root, rest),
        "lab" => lab::main(&root, rest),
        "affected" => affected::main(&root, rest),
        "public-release" => public::main(&root, rest),
        "notices" => notices::main(&root, rest),
        "release-identity" => identity::main(&root, rest),
        "update-key" => update_key::main(&root, rest),
        "srd-lite" => srd_lite::main(&root, rest),
        "ruleset" => ruleset::main(&root, rest),
        "linux-bundled-notices" => bundled::main(rest),
        "linux-installed-check" => installed::main(rest),
        "standin" => installed::standin::main(rest),
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            0
        }
        other => {
            eprintln!("unknown command {other:?}\n\n{HELP}");
            2
        }
    };
    std::process::exit(code);
}
