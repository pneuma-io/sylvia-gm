//! Where a packaged build keeps the files Sylvia ships beside its programs.
//!
//! Python's frozen owner carried these files inside its one-file bundle (PyInstaller's
//! `--add-data`), at the same paths they have in the repository. The Rust programs ship them in
//! a `resources` folder instead, staged by `src-tauri/scripts/build_owner_sidecar.py` with the
//! repository's relative paths (`rulesets/srd-lite/...`, `campaign-plans/...`,
//! `src/sylvia_gm/campaign/...`, `config/config.yaml`, `webui/...`) and a marker file,
//! [`MARKER`], at its top.
//!
//! [`packaged_root`] finds that folder. A development build, which has no such folder, reads
//! the same files from its source checkout instead; each caller supplies that fallback.

use std::path::{Path, PathBuf};

/// The file at the top of a staged resources folder. Its presence, not its contents, is what
/// marks the folder; the stage writes its file list into it for people reading the folder.
pub const MARKER: &str = "sylvia-gm-resources.json";

/// Names an explicit resources folder, for a launch that keeps it somewhere else.
pub const ROOT_VARIABLE: &str = "SYLVIA_GM_RESOURCE_ROOT";

/// The staged resources folder of a packaged build, if this program has one.
///
/// In order: the folder [`ROOT_VARIABLE`] names (it must hold [`MARKER`]); then, beside the
/// running program, `resources` (Windows, where Tauri installs resources next to the program,
/// and the portable folder); then `../lib/<name>/resources` (Linux, where Tauri's AppImage keeps
/// resources in `usr/lib/<product name>` and the programs in `usr/bin`).
pub fn packaged_root() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    packaged_root_for(std::env::var_os(ROOT_VARIABLE).map(PathBuf::from), program.parent()?)
}

/// [`packaged_root`] for an explicit variable value and program folder.
pub fn packaged_root_for(explicit: Option<PathBuf>, program_folder: &Path) -> Option<PathBuf> {
    if let Some(root) = explicit {
        return is_staged(&root).then_some(root);
    }
    let beside = program_folder.join("resources");
    if is_staged(&beside) {
        return Some(beside);
    }
    let libraries = program_folder.parent()?.join("lib");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&libraries)
        .ok()?
        .filter_map(|entry| Some(entry.ok()?.path().join("resources")))
        .filter(|candidate| is_staged(candidate))
        .collect();
    // One product folder is the normal case; if a system holds several, take the first by name
    // so the choice never depends on the order the file system lists them in.
    found.sort();
    found.into_iter().next()
}

/// Where a packaged build's resources belong when [`packaged_root`] finds none: `resources`
/// beside the running program. A release build reads from here instead of a source checkout, so
/// a missing stage shows up as missing files at their packaged paths, and no build-machine path
/// is compiled into a shipped program.
pub fn expected_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|program| Some(program.parent()?.join("resources")))
        .unwrap_or_else(|| PathBuf::from("resources"))
}

fn is_staged(folder: &Path) -> bool {
    folder.join(MARKER).is_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("sylvia-resources-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    fn stage(at: &Path) {
        std::fs::create_dir_all(at).unwrap();
        std::fs::write(at.join(MARKER), b"{}").unwrap();
    }

    #[test]
    fn a_development_build_has_no_packaged_root() {
        let root = folder("none");
        std::fs::create_dir_all(root.join("bin")).unwrap();
        assert_eq!(packaged_root_for(None, &root.join("bin")), None);
        // A folder named `resources` without the marker is not a staged root.
        std::fs::create_dir_all(root.join("bin").join("resources")).unwrap();
        assert_eq!(packaged_root_for(None, &root.join("bin")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn resources_beside_the_program_are_found_first() {
        let root = folder("beside");
        stage(&root.join("app").join("resources"));
        stage(&root.join("lib").join("Sylvia GM").join("resources"));
        assert_eq!(packaged_root_for(None, &root.join("app")), Some(root.join("app").join("resources")));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_appimage_keeps_resources_under_lib() {
        let root = folder("appimage");
        std::fs::create_dir_all(root.join("usr").join("bin")).unwrap();
        stage(&root.join("usr").join("lib").join("Sylvia GM").join("resources"));
        assert_eq!(
            packaged_root_for(None, &root.join("usr").join("bin")),
            Some(root.join("usr").join("lib").join("Sylvia GM").join("resources"))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_variable_wins_and_must_name_a_staged_folder() {
        let root = folder("variable");
        stage(&root.join("app").join("resources"));
        stage(&root.join("elsewhere"));
        assert_eq!(
            packaged_root_for(Some(root.join("elsewhere")), &root.join("app")),
            Some(root.join("elsewhere"))
        );
        // An unstaged folder named by the variable is refused rather than silently replaced.
        assert_eq!(packaged_root_for(Some(root.join("missing")), &root.join("app")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
