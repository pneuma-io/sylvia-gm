//! The repository is public, so no tracked package may carry the owner's private rules or
//! setting: `tests/test_public_fixture_packages.py`'s check, kept without Python. Every tracked
//! `*.sylvia-gm-package` that is a package archive must hold no `/references/canon/` member and
//! no `pneuma-io.siren-protocol` package or dependency. A tracked file under that suffix that is
//! not an archive is allowed only as a deliberately invalid test fixture under `tests/vectors/`.

use serde_json::Value as J;
use std::path::Path;
use sylvia_domain::package_archive::zipfile::ZipArchive;

const PRIVATE_PACKAGE: &str = "pneuma-io.siren-protocol";

fn tracked_packages(root: &Path) -> Vec<String> {
    let output = std::process::Command::new("git")
        .args(["ls-files", "-z", "--", "*.sylvia-gm-package"])
        .current_dir(root)
        .output()
        .expect("git lists the tracked packages");
    assert!(output.status.success(), "git ls-files failed");
    String::from_utf8(output.stdout)
        .unwrap()
        .split('\0')
        .filter(|name| !name.is_empty() && root.join(name).is_file())
        .map(str::to_string)
        .collect()
}

fn member(archive: &ZipArchive<'_>, name: &str) -> Option<Vec<u8>> {
    let info = archive.infos().iter().find(|info| info.filename == name)?;
    let mut data = Vec::new();
    archive
        .read_chunks::<()>(info, 1 << 16, |chunk| {
            data.extend_from_slice(chunk);
            Ok(())
        })
        .ok()?;
    Some(data)
}

#[test]
fn tracked_packages_exclude_private_content() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let names = tracked_packages(&root);
    assert!(!names.is_empty(), "the privacy check must inspect the actual public package inventory");
    let mut archives = 0;
    for name in &names {
        let bytes = std::fs::read(root.join(name)).unwrap();
        let Ok(archive) = ZipArchive::open(&bytes) else {
            assert!(
                name.contains("/tests/vectors/"),
                "{name} is not a package archive and is not a test fixture under tests/vectors/"
            );
            continue;
        };
        archives += 1;
        assert!(
            !archive.infos().iter().any(|info| info.filename.contains("/references/canon/")),
            "{name} holds a private canon reference"
        );
        let manifest =
            member(&archive, "manifest.json").unwrap_or_else(|| panic!("{name} has no manifest.json"));
        let manifest: J = serde_json::from_slice(&manifest).unwrap();
        for row in manifest["packages"].as_array().unwrap_or_else(|| panic!("{name}: manifest packages")) {
            assert_ne!(row["id"], PRIVATE_PACKAGE, "{name} carries the private setting");
            for dependency in row.get("dependencies").and_then(J::as_array).into_iter().flatten() {
                assert_ne!(dependency["id"], PRIVATE_PACKAGE, "{name} depends on the private setting");
            }
        }
    }
    assert!(archives > 0, "no package archive was inspected");
}
