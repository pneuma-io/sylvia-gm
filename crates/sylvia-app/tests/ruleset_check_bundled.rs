//! The ruleset check on every ruleset the app bundles: it loses nothing the checks it replaces
//! found. Every diagnostic package admission and the authoring check give for a bundled archive
//! is one of the check's findings, with the same code and message.
//!
//! The bundled rulesets don't pass the check yet; their findings are the backlog for the data
//! work, held by the ratchet (`cargo xtask ruleset check` lists them).

use std::path::Path;
use sylvia_app::bundled_packages::{BundledPackages, BundledSources};
use sylvia_app::package_library::{validate_admitted_package_authoring, validate_admitted_package_runtimes};
use sylvia_app::ruleset_check::check_package;
use sylvia_domain::error::RulesetDiagnostic;
use sylvia_domain::package_archive::admit_package_archive;

fn bundled() -> Vec<Vec<u8>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let packages = BundledPackages::new(BundledSources::from_repository_root(&root));
    vec![
        packages.bundled_srd_archive().expect("the bundled SRD archive"),
        packages.bundled_riichi_archive().expect("the bundled Riichi archive"),
    ]
}

/// What the replaced checks report: admission's diagnostics (or its message), then the
/// authoring check's.
fn replaced_checks(
    admitted: &sylvia_domain::package_archive::AdmittedPackageArchive,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut take = |result: Result<(), sylvia_domain::DomainError>| {
        if let Err(error) = result {
            if error.diagnostics().is_empty() {
                found.push(("package_runtime_invalid".to_owned(), error.message().to_owned()));
            }
            found.extend(error.diagnostics().iter().map(|d| (d.code.clone(), d.message.clone())));
        }
    };
    take(validate_admitted_package_runtimes(admitted));
    take(validate_admitted_package_authoring(admitted));
    found
}

#[test]
fn the_check_keeps_every_finding_of_the_checks_it_replaces() {
    for archive in bundled() {
        let admitted = admit_package_archive(&archive).expect("a bundled archive admits");
        let findings: Vec<RulesetDiagnostic> = check_package(&admitted);
        for (code, message) in replaced_checks(&admitted) {
            assert!(
                findings.iter().any(|finding| finding.code == code && finding.message == message),
                "{code}: {message} is missing from the check's findings"
            );
        }
        for finding in &findings {
            assert!(finding.file.is_some() || finding.phase == "admission", "{finding:?} names its file");
            assert!(finding.guidance.is_some(), "{finding:?} says what to change");
            if finding.path.is_some()
                && finding.file.as_deref() == Some(sylvia_app::package_runtime::PACKAGE_RUNTIME_PATH)
            {
                assert!(finding.line.is_some(), "{finding:?} has its line");
            }
        }
    }
}
